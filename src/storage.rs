//! Persist the workspace as an atomic snapshot. Only one process may write
//! to a given data directory at a time.
use std::env;
use std::fs::{self, File, OpenOptions};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, ErrorCode, TransactionBehavior, params};

use crate::workspace::Workspace;

const FORMAT: u32 = 2;
const SNAPSHOT_LIMIT: i64 = 4;

pub struct Store {
    conn: Connection,
    _owner: File,
    previous: String,
    pub root: PathBuf,
}

/// Only the background job and the final synchronous save touch SQLite. While
/// a job runs, another edit costs one bit, never a queue of stale snapshots.
pub struct Autosave {
    store: Arc<Mutex<Store>>,
    job: Option<JoinHandle<Result<()>>>,
    dirty: bool,
    retry: Retry,
    pub root: PathBuf,
}

#[derive(Default)]
enum Retry {
    #[default]
    Idle,
    Waiting(Instant),
    Warned(Instant),
}

impl Autosave {
    pub fn new(store: Store) -> Self {
        Self {
            root: store.root.clone(),
            store: Arc::new(Mutex::new(store)),
            job: None,
            dirty: false,
            retry: Retry::Idle,
        }
    }

    /// Edits during contention coalesce without resetting the retry timer.
    pub fn request(&mut self) -> bool {
        self.dirty = true;
        matches!(self.retry, Retry::Idle)
    }

    pub fn poll_after_ms(&self) -> Option<u32> {
        if !self.dirty && self.job.is_none() {
            return None;
        }
        Some(match self.retry {
            Retry::Warned(t) if t.elapsed() >= Duration::from_secs(30) => 5000,
            Retry::Warned(_) => 1000,
            _ => 500,
        })
    }

    fn started(&mut self, task: std::io::Result<JoinHandle<Result<()>>>) -> Result<()> {
        match task {
            Ok(job) => {
                self.job = Some(job);
                self.dirty = false;
            }
            Err(_) if matches!(self.retry, Retry::Warned(_)) => {}
            Err(err) => {
                self.retry = Retry::Warned(Instant::now());
                bail!("保存任务未启动，正在自动重试 · {err}");
            }
        }
        Ok(())
    }

    /// Called on a debounced timer. Never wait for the database on this path.
    /// Return true once per extended lock to warn about unsaved changes.
    pub fn poll(&mut self, workspace: &Workspace) -> Result<bool> {
        if self.job.as_ref().is_some_and(|job| !job.is_finished()) {
            return Ok(false);
        }
        let mut notify = false;
        if let Some(job) = self.job.take() {
            let previous = std::mem::take(&mut self.retry);
            if let Err(err) = job
                .join()
                .map_err(|_| anyhow::anyhow!("保存任务意外终止"))?
            {
                let code = err
                    .downcast_ref::<rusqlite::Error>()
                    .and_then(rusqlite::Error::sqlite_error_code);
                if !matches!(
                    code,
                    Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
                ) {
                    return Err(err);
                }
                self.dirty = true;
                self.retry = match previous {
                    Retry::Idle => Retry::Waiting(Instant::now()),
                    Retry::Waiting(t) if t.elapsed() >= Duration::from_secs(5) => {
                        notify = true;
                        Retry::Warned(t)
                    }
                    other => other,
                };
            }
        }
        if self.dirty {
            let store = self.store.clone();
            let snapshot = workspace.clone();
            self.started(
                thread::Builder::new()
                    .name("workspace-save".into())
                    .spawn(move || {
                        store
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .write(&snapshot, true)
                    }),
            )?;
        }
        Ok(notify)
    }

    pub fn save(&mut self, workspace: &Workspace) -> Result<()> {
        // Even if a previous attempt failed, the result that matters when
        // closing is whether the *current* workspace can be committed.
        if let Some(job) = self.job.take() {
            let _ = job.join();
        }
        let result = self
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .save(workspace);
        // Cancelling a failed close must keep retrying without another notice.
        self.dirty = result.is_err();
        if result.is_ok() {
            self.retry = Retry::Idle;
        }
        result
    }
}

pub fn data_root(explicit: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(path) = explicit {
        return Ok(std::path::absolute(path)?);
    }
    let exe = env::current_exe()?;
    let portable = exe.parent().context("应用目录不可用")?.join("data");
    let state = portable.join("state");
    // A read-only existing workspace must report an error instead of appearing empty.
    if state
        .join("workspace.sqlite3")
        .try_exists()
        .context("无法检查便携工作区，已保留原文件")?
        || fs::create_dir_all(&state)
            .and_then(|_| {
                let probe = state.join(format!(".write-test-{}", std::process::id()));
                drop(File::create_new(&probe)?);
                fs::remove_file(probe)
            })
            .is_ok()
    {
        return Ok(portable);
    }
    let local = PathBuf::from(env::var_os("LOCALAPPDATA").context("找不到可写目录")?);
    Ok(local.join("myshell"))
}

impl Store {
    pub fn open(root: PathBuf) -> Result<Self> {
        let path = root.join("state");
        fs::create_dir_all(&path)?;
        let owner = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path.join("workspace.lock"))?;
        owner.try_lock().context("此工作区已在另一个窗口中打开")?;
        let conn = Connection::open(path.join("workspace.sqlite3"))?;
        conn.execute_batch(
            "PRAGMA trusted_schema=OFF;
             PRAGMA synchronous=FULL;
             CREATE TABLE IF NOT EXISTS snapshots (
                 revision INTEGER PRIMARY KEY,
                 format INTEGER NOT NULL,
                 body TEXT NOT NULL
             );",
        )?;
        Ok(Self {
            conn,
            _owner: owner,
            previous: String::new(),
            root,
        })
    }

    /// Only an empty database is a first run. Never replace a damaged or
    /// unsupported workspace with a new set of tabs.
    pub fn restore(&mut self) -> Result<Option<(Workspace, Option<String>)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT format, body FROM snapshots ORDER BY revision DESC LIMIT ?1")?;
        let mut rows = stmt.query([SNAPSHOT_LIMIT])?;
        let mut damaged = false;
        while let Some(row) = rows.next()? {
            ensure!(
                row.get::<_, u32>(0)? == FORMAT,
                "工作区格式不受支持，已保留原文件"
            );
            // Corrupt TEXT and unexpected SQLite value types are damaged
            // snapshots too. Propagate errors reading the database itself.
            if let Ok(body) = row.get_ref(1)?.as_str()
                && let Ok(mut workspace) = serde_json::from_str::<Workspace>(body)
                && workspace.validate().is_ok()
            {
                if damaged {
                    // The next save repairs the head even if the user edits nothing.
                    self.previous.clear();
                    return Ok(Some((
                        workspace,
                        Some("上次保存不完整，已恢复较早的工作区".into()),
                    )));
                }
                body.clone_into(&mut self.previous);
                return Ok(Some((workspace, None)));
            }
            damaged = true;
        }
        if damaged {
            bail!(
                "无法读取工作区，未覆盖原文件。数据保存在 {}",
                self.root.display()
            );
        }

        Ok(None)
    }

    pub fn save(&mut self, workspace: &Workspace) -> Result<()> {
        self.write(workspace, false)
    }

    fn write(&mut self, workspace: &Workspace, background: bool) -> Result<()> {
        let body = serde_json::to_string(workspace)?;
        if body == self.previous {
            return Ok(());
        }
        // Check for other readers before dirtying any pages. A short timeout
        // lets a final save supersede a background retry without waiting twice.
        let transaction = if background {
            self.conn.busy_timeout(Duration::from_millis(100))?;
            self.conn
                .transaction_with_behavior(TransactionBehavior::Exclusive)?
        } else {
            self.conn.busy_timeout(Duration::from_secs(5))?;
            self.conn.transaction()?
        };
        transaction.execute(
            "INSERT INTO snapshots(format, body) VALUES (?1, ?2)",
            params![FORMAT, body],
        )?;
        transaction.execute(
            "DELETE FROM snapshots WHERE revision <= (SELECT MAX(revision) - ?1 FROM snapshots)",
            [SNAPSHOT_LIMIT],
        )?;
        transaction.commit()?;
        self.previous = body;
        Ok(())
    }
}

#[cfg(test)]
#[path = "storage_tests.rs"]
mod tests;
