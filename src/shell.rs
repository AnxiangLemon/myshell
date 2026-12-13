//! Discover locally installed profiles without launching wsl.exe or starting a distro.
use std::collections::HashSet;
use std::env;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
use windows_sys::core::w;

use crate::workspace::Id;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shell {
    Pwsh,
    #[default]
    #[serde(rename = "PowerShell")]
    PowerShell51,
    Cmd,
    GitBash,
    Wsl(String),
}

#[derive(Debug)]
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub directory: PathBuf,
    pub env: Vec<(String, String)>,
    pub warning: Option<String>,
}

pub fn home() -> String {
    env::var("USERPROFILE").unwrap_or_else(|_| system32().to_string_lossy().into_owned())
}

fn system32() -> PathBuf {
    PathBuf::from(env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()))
        .join("System32")
}

/// DrvFS locations must be opened on the Windows drive. The WSL file share
/// often won't traverse a mount, even when the distro itself is available.
fn mounted_drive(path: &str) -> Option<String> {
    let mounted = path.strip_prefix("/mnt/")?;
    let (drive, tail) = mounted.split_once('/').unwrap_or((mounted, ""));
    if drive.len() != 1 || !drive.as_bytes()[0].is_ascii_alphabetic() || tail.contains('\\') {
        return None;
    }
    Some(format!(
        r"{}:\{}",
        drive.to_ascii_uppercase(),
        tail.trim_start_matches('/').replace('/', "\\")
    ))
}

fn path_executable(file: &str) -> Option<PathBuf> {
    let paths = env::var_os("PATH")?;
    env::split_paths(&paths)
        .filter(|p| p.is_absolute())
        .map(|p| p.join(file))
        .find(|p| p.is_file())
}

/// The wslpath fallback has no interactive input. Drain its pipe as it runs
/// so a long path cannot fill it. Never wait indefinitely on a stopped distro.
fn path_output(cmd: &mut Command, timeout: Duration) -> Option<Vec<u8>> {
    use std::io::Read;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;
    let mut child = cmd
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + timeout;
    let mut out = Vec::new();
    let mut finished = false;
    while Instant::now() < deadline {
        let pipe = child.stdout.as_mut().unwrap();
        let mut available = 0;
        // SAFETY: the stdout handle remains owned throughout the peek/read.
        unsafe {
            PeekNamedPipe(
                pipe.as_raw_handle(),
                null_mut(),
                0,
                null_mut(),
                &mut available,
                null_mut(),
            );
        }
        if available > 0 {
            let start = out.len();
            if start + available as usize > 128 * 1024 {
                break;
            }
            out.resize(start + available as usize, 0);
            if pipe.read_exact(&mut out[start..]).is_err() {
                break;
            }
            continue;
        }
        if finished {
            return Some(out);
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => finished = true,
            Ok(Some(_)) => return None,
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(_) => break,
        }
    }
    if child.kill().is_ok() {
        let _ = child.wait();
    }
    None
}

fn git_bash() -> Option<PathBuf> {
    let git = path_executable("git.exe")
        .and_then(|p| p.parent()?.parent().map(|d| d.join("bin/bash.exe")));
    git.into_iter()
        .chain(
            ["ProgramFiles", "LOCALAPPDATA"]
                .into_iter()
                .filter_map(|key| {
                    let base = PathBuf::from(env::var_os(key)?);
                    Some(base.join(if key == "LOCALAPPDATA" {
                        "Programs/Git/bin/bash.exe"
                    } else {
                        "Git/bin/bash.exe"
                    }))
                }),
        )
        .find(|p| p.is_file())
}

fn wsl_distros() -> Vec<String> {
    let mut names = Vec::new();
    let mut key = null_mut();
    // SAFETY: all buffers are caller-owned, lengths match the UTF-16 arrays, key is closed below.
    unsafe {
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Lxss"),
            0,
            KEY_READ,
            &mut key,
        ) != ERROR_SUCCESS
        {
            return names;
        }
        for index in 0..256 {
            let mut subkey = [0u16; 256];
            let mut len = subkey.len() as u32;
            if RegEnumKeyExW(
                key,
                index,
                subkey.as_mut_ptr(),
                &mut len,
                null(),
                null_mut(),
                null_mut(),
                null_mut(),
            ) != ERROR_SUCCESS
            {
                break;
            }
            let mut name = [0u16; 256];
            let mut size = size_of_val(&name) as u32;
            if RegGetValueW(
                key,
                subkey.as_ptr(),
                w!("DistributionName"),
                RRF_RT_REG_SZ,
                null_mut(),
                name.as_mut_ptr().cast(),
                &mut size,
            ) == ERROR_SUCCESS
            {
                let end = name.iter().position(|&n| n == 0).unwrap_or(name.len());
                let name = String::from_utf16_lossy(&name[..end]);
                if !name.is_empty() && !name.starts_with("docker-desktop") {
                    names.push(name);
                }
            }
        }
        RegCloseKey(key);
    }
    names.sort();
    names
}

pub fn wsl_job_running(distro: &str, jobs: &[u32]) -> bool {
    if distro.is_empty() {
        return true;
    }
    let root = PathBuf::from(r"\\wsl.localhost").join(distro).join("proc");
    jobs.iter()
        .any(|pid| root.join(pid.to_string()).try_exists().unwrap_or(true))
}

/// Only Bash jobs reported by an already running distro need a Linux PID
/// check. Bound the entire lookup so an unavailable WSL share can't hang exit.
pub fn busy_wsl_panes(panes: Vec<(Id, String, Vec<u32>)>) -> HashSet<Id> {
    // Remove confirmed idle panes as results arrive. A timeout or failed
    // lookup leaves only busy and still unverified panes in the set.
    let mut busy: HashSet<_> = panes.iter().map(|p| p.0).collect();
    if panes.is_empty() {
        return busy;
    }
    let deadline = Instant::now() + Duration::from_millis(120);
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("wsl-jobs".into())
        .spawn(move || {
            for (id, distro, jobs) in panes {
                if Instant::now() >= deadline {
                    break;
                }
                if !wsl_job_running(&distro, &jobs) && tx.send(id).is_err() {
                    break;
                }
            }
        });
    while let Ok(id) = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        busy.remove(&id);
    }
    busy
}

impl Shell {
    pub fn installed() -> Vec<Self> {
        let mut shells = vec![Self::Pwsh, Self::PowerShell51, Self::Cmd, Self::GitBash];
        shells.retain(|s| s.program().is_some());
        if system32().join("wsl.exe").is_file() {
            shells.extend(wsl_distros().into_iter().map(Self::Wsl));
        }
        if shells.is_empty() {
            shells.push(Self::Cmd);
        }
        shells
    }

    pub fn label(&self) -> String {
        match self {
            Self::Pwsh => "PowerShell 7".to_owned(),
            Self::PowerShell51 => "Windows PowerShell".to_owned(),
            Self::Cmd => "CMD".to_owned(),
            Self::GitBash => "Git Bash".to_owned(),
            Self::Wsl(name) if name.is_empty() => "WSL".to_owned(),
            Self::Wsl(name) => format!("WSL · {name}"),
        }
    }

    pub fn validate(&self) -> Result<()> {
        if let Self::Wsl(name) = self {
            ensure!(
                name.len() < 256
                    && !name.starts_with('-')
                    && !matches!(name.as_str(), "." | "..")
                    && !name.contains(['"', '\0', '\n', '\r', '/', '\\', ':']),
                "Invalid WSL distribution"
            );
        }
        Ok(())
    }

    fn program(&self) -> Option<PathBuf> {
        let file = match self {
            Self::Pwsh => {
                let installed = env::var_os("ProgramFiles")
                    .map(|dir| PathBuf::from(dir).join("PowerShell/7/pwsh.exe"));
                let alias = env::var_os("LOCALAPPDATA")
                    .map(|dir| PathBuf::from(dir).join("Microsoft/WindowsApps/pwsh.exe"));
                return installed
                    .filter(|p| p.is_file())
                    .or_else(|| alias.filter(|p| p.is_file()))
                    .or_else(|| path_executable("pwsh.exe"));
            }
            Self::PowerShell51 => system32().join("WindowsPowerShell/v1.0/powershell.exe"),
            Self::Cmd => system32().join("cmd.exe"),
            Self::GitBash => return git_bash(),
            Self::Wsl(_) => system32().join("wsl.exe"),
        };
        file.is_file().then_some(file)
    }

    pub fn launch(&self, cwd: &str) -> Result<Launch> {
        self.validate()?;
        let program = self
            .program()
            .with_context(|| format!("找不到 {}，可从菜单切换 Shell", self.label()))?;
        let mut args = Vec::new();
        let mut env = vec![
            ("TERM_PROGRAM".to_owned(), "myshell".to_owned()),
            ("COLORTERM".to_owned(), "truecolor".to_owned()),
        ];
        let mut directory = PathBuf::from(home());
        let mut warning = None;
        let unix = matches!(self, Self::Wsl(_)) && cwd.starts_with('/');
        if !cwd.is_empty() && cwd != "~" && !unix {
            let path = Path::new(cwd);
            if path.is_absolute() && path.is_dir() {
                directory = path.to_owned();
            } else {
                warning = Some(format!(
                    "目录暂不可用，本次使用主目录，下次启动会重试 · {cwd}"
                ));
            }
        }
        match self {
            Self::Pwsh | Self::PowerShell51 => {
                args.extend([
                    "-NoLogo".into(),
                    "-NoExit".into(),
                    "-Command".into(),
                    include_str!("prompt.ps1").into(),
                ]);
            }
            Self::Cmd => {
                // $E is ESC, $P expands to the current path at each prompt.
                env.push((
                    "PROMPT".into(),
                    r"$E]9;9;$P$E\$E[36m$P$E[0m$S$E[32m$G$E[0m$S".into(),
                ));
            }
            Self::GitBash | Self::Wsl(_) => {
                env.push(("TERM".into(), "xterm-256color".into()));
                // MSYS can reparent background jobs, and WSL processes aren't
                // in the Windows process tree. Report job IDs before each prompt.
                let (directory_marker, job_pid) = if matches!(self, Self::Wsl(_)) {
                    ("$PWD", "$__myshell_job")
                } else {
                    ("$(pwd -W)", "$(</proc/$__myshell_job/winpid)")
                };
                env.push((
                    "PROMPT_COMMAND".into(),
                    format!(
                        r#"if [[ ${{PS0-}} != $'\033]9;9;myshell-exec\007'* ]]; then
    PS0=$'\033]9;9;myshell-exec\007'"${{PS0-}}"
fi
if [[ -n ${{!:-}} ]]; then
    for __myshell_job in $(jobs -pr); do
        printf '\033]9;9;myshell-job;%s\007' "{job_pid}"
    done 2>/dev/null
    unset __myshell_job
fi
printf '\033]9;9;%s\007' "{directory_marker}""#
                    ),
                ));
                if let Self::Wsl(name) = self {
                    if !name.is_empty() {
                        args.extend(["--distribution".into(), name.clone()]);
                    }
                    args.extend([
                        "--cd".into(),
                        if unix {
                            cwd.to_owned()
                        } else if cwd.is_empty() || cwd == "~" || warning.is_some() {
                            "~".into()
                        } else {
                            directory.to_string_lossy().into_owned()
                        },
                    ]);
                    let mut wslenv = env::var("WSLENV").unwrap_or_default();
                    if !wslenv.is_empty() {
                        wslenv.push(':');
                    }
                    wslenv.push_str("PROMPT_COMMAND/u:TERM_PROGRAM/u:COLORTERM/u");
                    env.push(("WSLENV".into(), wslenv));
                } else {
                    env.push(("CHERE_INVOKING".into(), "1".into()));
                    args.extend(["--login".into(), "-i".into()]);
                }
            }
        }
        Ok(Launch {
            program,
            args,
            directory,
            env,
            warning,
        })
    }

    /// Keep a Windows project open when switching out of WSL. A native
    /// Linux path has no general Windows equivalent (especially for CMD).
    pub fn directory_for(&self, target: &Self, path: &str, default: &str) -> String {
        if !matches!(self, Self::Wsl(_)) || matches!(target, Self::Wsl(_)) || !path.starts_with('/')
        {
            return path.to_owned();
        }
        mounted_drive(path).unwrap_or_else(|| default.to_owned())
    }

    /// Translate only for Explorer. Keep the POSIX path in the workspace,
    /// prompt, clipboard and WSL launch arguments.
    pub fn explorer_directory(&self, path: &str) -> Option<PathBuf> {
        self.for_explorer(path, false)
    }

    /// Resolve against the clicked pane, never the GUI's working directory.
    /// Relative paths, including WSL paths, are data and never Shell input.
    pub fn explorer_link(&self, cwd: &str, value: &str) -> Option<PathBuf> {
        if !crate::links::valid_path(value) {
            return None;
        }
        let path = if matches!(self, Self::Wsl(_))
            && !Path::new(value).is_absolute()
            && (cwd.starts_with('/') || cwd == "~" || value.starts_with(['/', '~']))
        {
            let value = value.replace('\\', "/");
            let absolute = if value.starts_with('/') || value == "~" || value.starts_with("~/") {
                value
            } else {
                format!("{}/{value}", cwd.trim_end_matches('/'))
            };
            let mut parts = Vec::new();
            for segment in absolute.split('/') {
                match segment {
                    "" | "." => {}
                    ".." if parts.last() == Some(&"~") || parts.last() == Some(&"..") => {
                        parts.push("..")
                    }
                    ".." => {
                        parts.pop();
                    }
                    s => parts.push(s),
                }
            }
            let lead = if absolute.starts_with('~') { "" } else { "/" };
            format!("{lead}{}", parts.join("/"))
        } else {
            let path = if matches!(self, Self::GitBash) && value.starts_with('/') {
                if let Some(win) = mounted_drive(&format!("/mnt{value}")) {
                    PathBuf::from(win)
                } else {
                    let exe = self.program()?;
                    exe.parent()?.parent()?.join(value.trim_start_matches('/'))
                }
            } else if value == "~" || value.starts_with("~/") || value.starts_with(r"~\") {
                PathBuf::from(home()).join(value[1..].trim_start_matches(['/', '\\']))
            } else {
                Path::new(cwd).join(value)
            };
            if !path.is_absolute() {
                return None;
            }
            std::path::absolute(path).ok()?.to_str()?.to_owned()
        };
        self.for_explorer(&path, true)
    }

    fn for_explorer(&self, path: &str, files: bool) -> Option<PathBuf> {
        let exists = |p: &Path| {
            p.metadata()
                .is_ok_and(|m| m.is_dir() || (files && m.is_file()))
        };
        if path.chars().any(char::is_control) || self.validate().is_err() {
            return None;
        }
        // Bash may preserve a second leading slash. This is a Linux path,
        // never a request to contact an arbitrary Windows UNC server.
        let normalized;
        let path = if matches!(self, Self::Wsl(_)) && path.starts_with("//") {
            normalized = format!("/{}", path.trim_start_matches('/'));
            normalized.as_str()
        } else {
            path
        };
        let raw = Path::new(path);
        if !path.starts_with('/') && raw.is_absolute() {
            return exists(raw).then(|| raw.to_owned());
        }
        let Self::Wsl(name) = self else { return None };
        if !path.starts_with('/') && path != "~" && !path.starts_with("~/") {
            return None;
        }
        if path.starts_with('/') && !path.contains('\\') && !path.split('/').any(|c| c == "..") {
            if let Some(win) = mounted_drive(path).map(PathBuf::from)
                && exists(&win)
            {
                return Some(win);
            }
            if !name.is_empty() {
                let dir = path.replace('/', "\\");
                for host in ["wsl.localhost", "wsl$"] {
                    let unc = PathBuf::from(format!(r"\\{host}\{name}{dir}"));
                    if exists(&unc) {
                        return Some(unc);
                    }
                }
            }
        }
        // Only a fallback for a default distro, ~ before the first prompt,
        // custom automount roots or a symlink crossing a mount boundary.
        // Use a fixed program and separate arguments, never a shell command.
        let mut cmd = Command::new(system32().join("wsl.exe"));
        if !name.is_empty() {
            cmd.args(["--distribution", name]);
        }
        let relative;
        let input = if let Some(tail) = path.strip_prefix('~') {
            cmd.args(["--cd", "~"]);
            relative = format!(".{tail}");
            relative.as_str()
        } else {
            path
        };
        cmd.args(["--exec", "/usr/bin/wslpath", "-w", input]);
        let output = path_output(&mut cmd, Duration::from_secs(6))?;
        let result = std::str::from_utf8(&output)
            .ok()?
            .trim_end_matches(['\n', '\r']);
        if result.chars().any(char::is_control) {
            return None;
        }
        let folder = PathBuf::from(result);
        (folder.is_absolute() && exists(&folder)).then_some(folder)
    }

    /// Accept absolute working directories from an OSC 9;9 notification.
    pub fn reported_directory(&self, path: &str) -> Option<String> {
        if path.len() > 32768 || path.chars().any(char::is_control) {
            return None;
        }
        let bytes = path.as_bytes();
        match self {
            Self::Wsl(_) if path.starts_with('/') => Some(path.to_owned()),
            Self::GitBash
                if bytes.len() >= 2
                    && bytes[0] == b'/'
                    && bytes[1].is_ascii_alphabetic()
                    && (bytes.len() == 2 || bytes[2] == b'/') =>
            {
                Some(format!(
                    "{}:\\{}",
                    (bytes[1] as char).to_ascii_uppercase(),
                    path.get(3..).unwrap_or("").replace('/', "\\")
                ))
            }
            _ if bytes.len() >= 3
                && bytes[0].is_ascii_alphabetic()
                && bytes[1] == b':'
                && matches!(bytes[2], b'\\' | b'/') =>
            {
                Some(path.replace('/', "\\"))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "shell_tests.rs"]
mod tests;
