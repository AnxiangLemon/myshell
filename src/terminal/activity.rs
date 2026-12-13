//! Prompt and alternate-screen changes are immediate. Only background jobs
//! require OS queries, never from the sidebar's paint path.
use std::sync::Weak;

use super::*;

#[cfg(test)]
#[path = "activity_tests.rs"]
mod tests;

pub const WM_TASKS: u32 = WM_APP + 6;

impl Signal {
    // A late command can be waiting in the terminal's input buffer while
    // the previous one is still running. The prompt in between retires the
    // previous submission. Reactivate only on a new execution indication:
    // Enter can also answer 'read' or 'set /p' without starting a command.
    pub(super) fn executing(&self) {
        let mut command = self.command.lock().unwrap();
        if command.prompt_seen && !command.submitted {
            command.submitted = true;
            command.revision += 1;
            drop(command);
            self.changes.lock().unwrap().task_changed = true;
        }
    }

    pub(super) fn cmd_title(&self, title: &str, idle: &mut String) {
        // CMD has no pre-execution hook. During a command, including a
        // blocking built-in, it appends " - <command>" to its current title.
        // Respect custom TITLE values. ConPTY can coalesce the initial title
        // into the first command, so also recognize the executable itself.
        let running = (!idle.is_empty()
            && title
                .strip_prefix(idle.as_str())
                .is_some_and(|tail| tail.starts_with(" - ")))
            || title.split_once(" - ").is_some_and(|(base, _)| {
                base.rsplit(['/', '\\'])
                    .next()
                    .is_some_and(|name| name.eq_ignore_ascii_case("cmd.exe"))
            });
        let mut command = self.command.lock().unwrap();
        if (!running || (!command.cmd_typeahead && !command.submitted)) && title != idle.as_str() {
            title.clone_into(idle);
        }
        let running = running && command.cmd_typeahead;
        if command.prompt_seen && command.cmd_running != running {
            command.cmd_running = running;
            drop(command);
            self.changes.lock().unwrap().task_changed = true;
        }
    }
}

impl Command {
    pub(super) fn prompt(&mut self, shell: &Shell, jobs: Vec<u32>) {
        // A command queued during startup runs after the first prompt.
        if self.prompt_seen {
            self.submitted = false;
        }
        self.cmd_running = false;
        self.revision += 1;
        self.prompt_seen = true;
        let bash = matches!(shell, Shell::GitBash | Shell::Wsl(_));
        self.check_background = !bash || !jobs.is_empty();
        if bash {
            self.background = !jobs.is_empty();
        }
        self.bash_jobs = jobs;
    }

    fn foreground(&self) -> bool {
        self.alternate || self.cmd_running || (self.prompt_seen && self.submitted)
    }

    fn job(&self, shell: &Shell, pid: u32) -> Option<Job> {
        match shell {
            Shell::GitBash | Shell::Wsl(_) if self.bash_jobs.is_empty() => None,
            Shell::GitBash => Some(Job::Git(self.bash_jobs.clone())),
            Shell::Wsl(name) => Some(Job::Wsl(name.clone(), self.bash_jobs.clone())),
            _ if self.prompt_seen || self.submitted => Some(Job::Children(pid)),
            _ => None,
        }
    }
}

enum Job {
    Children(u32),
    Git(Vec<u32>),
    Wsl(String, Vec<u32>),
}

impl Job {
    fn running(&self, processes: &mut Option<pty::Processes>) -> bool {
        match self {
            Self::Wsl(name, jobs) => shell::wsl_job_running(name, jobs),
            Self::Children(pid) => processes
                .get_or_insert_with(pty::Processes::snapshot)
                .has_children(*pid),
            Self::Git(ids) => {
                let processes = processes.get_or_insert_with(pty::Processes::snapshot);
                ids.iter().any(|&pid| processes.running(pid))
            }
        }
    }
}

impl Session {
    pub fn has_task(&self) -> bool {
        if self.status.ended() || self.control.shell_pid() == 0 {
            return false;
        }
        let command = self.signal.command.lock().unwrap();
        command.foreground() || command.background
    }

    /// Exit always checks fresh process state, independently of sidebar timing.
    pub fn busy_panes<'a>(sessions: impl IntoIterator<Item = &'a Self>) -> HashSet<Id> {
        let mut processes = None;
        let mut busy = HashSet::new();
        let mut wsl = Vec::new();
        for session in sessions {
            let pid = session.control.shell_pid();
            if pid == 0 || session.status.ended() {
                continue;
            }
            let id = session.signal.id;
            let command = session.signal.command.lock().unwrap();
            if command.foreground() {
                busy.insert(id);
                continue;
            }
            let job = command.job(&session.signal.shell, pid);
            drop(command);
            match job {
                Some(Job::Wsl(name, jobs)) => wsl.push((id, name, jobs)),
                Some(job) if job.running(&mut processes) => {
                    busy.insert(id);
                }
                _ => {}
            }
        }
        busy.extend(shell::busy_wsl_panes(wsl));
        busy
    }
}

struct Check {
    signal: Weak<Signal>,
    revision: u64,
    job: Job,
}

#[derive(Default)]
pub struct TaskMonitor {
    windows: Option<thread::JoinHandle<()>>,
    wsl: Option<thread::JoinHandle<()>>,
}

impl TaskMonitor {
    /// Check once after a prompt, then only while a background job remains.
    pub fn refresh<'a>(&mut self, sessions: impl Iterator<Item = &'a Session>) -> bool {
        let mut windows = Vec::new();
        let mut wsl = Vec::new();
        for session in sessions {
            let pid = session.control.shell_pid();
            if pid == 0 || session.status.ended() {
                continue;
            }
            let signal = &session.signal;
            let mut command = signal.command.lock().unwrap();
            if command.foreground() || !command.check_background {
                continue;
            }
            let Some(job) = command.job(&signal.shell, pid) else {
                command.check_background = false;
                continue;
            };
            let batch = if matches!(job, Job::Wsl(..)) {
                &mut wsl
            } else {
                &mut windows
            };
            batch.push(Check {
                signal: Arc::downgrade(signal),
                revision: command.revision,
                job,
            });
        }
        let pending = !windows.is_empty() || !wsl.is_empty();
        // A stalled WSL share must neither delay local jobs nor accumulate workers.
        Self::start(&mut self.windows, windows);
        Self::start(&mut self.wsl, wsl);
        pending
    }

    fn start(worker: &mut Option<thread::JoinHandle<()>>, checks: Vec<Check>) {
        if checks.is_empty() || worker.as_ref().is_some_and(|w| !w.is_finished()) {
            return;
        }
        *worker = thread::Builder::new()
            .name("task-check".into())
            .spawn(move || {
                let mut processes = None;
                for check in checks {
                    let running = check.job.running(&mut processes);
                    let Some(signal) = check.signal.upgrade() else {
                        continue;
                    };
                    let mut command = signal.command.lock().unwrap();
                    // Ignore results for a superseded prompt or replaced shell.
                    if command.revision != check.revision {
                        continue;
                    }
                    command.check_background = running;
                    if command.background != running {
                        command.background = running;
                        // This isn't terminal output and mustn't set the unread dot.
                        if signal.hwnd != 0 {
                            unsafe {
                                PostMessageW(signal.hwnd as _, WM_TASKS, 0, 0);
                            }
                        }
                    }
                }
            })
            .ok();
    }
}
