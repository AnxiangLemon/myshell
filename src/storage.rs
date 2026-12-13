//! Persist the workspace as an atomic snapshot. Only one process may write
//! to a given data directory at a time.
use std::env;
use std::fs::{self, File, OpenOptions};
use std::path::PathBuf;

use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, params};

use crate::shell::Shell;
use crate::workspace::Workspace;

const FORMAT: u32 = 2;
const SNAPSHOT_LIMIT: i64 = 4;

pub struct Store {
    conn: Connection,
    _owner: File,
    previous: String,
    pub root: PathBuf,
}

pub fn data_root(explicit: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(path) = explicit {
        return Ok(std::path::absolute(path)?);
    }
    let exe = env::current_exe()?;
    let portable = exe.parent().context("应用目录不可用")?.join("data");
    let state = portable.join("state");
    // A read-only existing workspace must report an error instead of appearing empty.
    if state.join("workspace.sqlite3").exists()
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

    pub fn load(&mut self, profiles: &[Shell]) -> Result<(Workspace, Option<String>)> {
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
            let body: String = row.get(1)?;
            if let Ok(mut workspace) = serde_json::from_str::<Workspace>(&body)
                && workspace.validate().is_ok()
            {
                if damaged {
                    // The next save repairs the head even if the user edits nothing.
                    self.previous.clear();
                    return Ok((workspace, Some("上次保存不完整，已恢复较早的工作区".into())));
                }
                self.previous = body;
                return Ok((workspace, None));
            }
            damaged = true;
        }
        if damaged {
            bail!(
                "无法读取工作区，未覆盖原文件。数据保存在 {}",
                self.root.display()
            );
        }

        // Only populate installed profiles when no workspace has been saved.
        let mut ws = Workspace::new(profiles.first().cloned().unwrap_or_default());
        let active = ws.active;
        let group = ws.groups[0].id;
        for profile in profiles.iter().skip(1) {
            ws.add_tab(group, profile.clone(), String::new());
        }
        ws.active = active;
        Ok((ws, None))
    }

    pub fn save(&mut self, workspace: &Workspace) -> Result<()> {
        let body = serde_json::to_string(workspace)?;
        if body == self.previous {
            return Ok(());
        }
        let transaction = self.conn.transaction()?;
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
