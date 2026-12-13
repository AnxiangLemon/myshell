use std::os::windows::process::CommandExt;
use std::time::Duration;

use super::*;
use crate::theme::Theme;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

fn start(shell: Shell) -> (Session, thread::JoinHandle<()>) {
    let pane = Pane {
        id: 91,
        shell,
        cwd: String::new(),
    };
    let size = Size {
        cols: 100,
        rows: 24,
        cell_width: 9,
        cell_height: 20,
    };
    Session::start(0, &pane, size, Theme::Ayu.palette()).unwrap()
}

fn wait(s: &mut Session, mut ready: impl FnMut(&Session, &Changes) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let changes = s.take_changes();
        if ready(s, &changes) {
            return;
        }
        assert!(
            !s.status.ended() && Instant::now() < deadline,
            "shell={:?} status={:?} busy={}",
            s.signal.shell,
            s.status,
            s.has_task()
        );
        thread::sleep(Duration::from_millis(15));
    }
}

fn has_line(s: &Session, start: &str) -> bool {
    let frame = s.frame();
    frame.cells.chunks(frame.cols).any(|row| {
        row.iter()
            .take(start.len())
            .map(|cell| cell.c)
            .eq(start.chars())
    })
}

fn answer_and_exit(mut s: Session, worker: thread::JoinHandle<()>) {
    wait(&mut s, |s, _| has_line(s, "QUEUED_WAIT") && s.has_task());
    assert_eq!(Session::busy_panes([&s]), HashSet::from([91]));
    // The Enter consumed by a blocking read must not count as another command.
    s.type_input("\r");
    wait(&mut s, |_, ch| ch.cwd.is_some());
    assert!(!s.has_task());
    assert!(Session::busy_panes([&s]).is_empty());
    s.type_input("exit 0\r");
    wait(&mut s, |s, _| s.status.ended());
    drop(s);
    worker.join().unwrap();
}

#[test]
fn cmd_paste_before_start_tracks_waiting_builtin_after_first_prompt() {
    let (s, worker) = start(Shell::Cmd);
    s.paste("@echo done\nset /p answer=QUEUED_\nWAIT");
    answer_and_exit(s, worker);
}

#[test]
fn cmd_typeahead_during_external_command_keeps_exit_confirmation() {
    let (mut s, worker) = start(Shell::Cmd);
    wait(&mut s, |_, ch| ch.cwd.is_some());
    s.type_input("title MyShell test - custom title\r");
    wait(&mut s, |_, ch| ch.cwd.is_some());
    s.type_input("@echo STARTED& powershell.exe -NoProfile -NonInteractive -Command \"Start-Sleep -Milliseconds 500\"\r");
    wait(&mut s, |s, _| has_line(s, "STARTED"));
    s.type_input("set /p answer=QUEUED_\rWAIT");
    answer_and_exit(s, worker);
}

#[test]
#[ignore = "starts installed PowerShell and Bash profiles"]
fn shell_execution_markers_reactivate_the_next_queued_command() {
    for shell in Shell::installed() {
        let (first, next) = match shell {
            Shell::PowerShell51 | Shell::Pwsh => (
                "Write-Output ('START'+'ED'); Start-Sleep -Milliseconds 700\r",
                "$null = Read-Host ('QUEUED'+'_WAIT')\r",
            ),
            Shell::GitBash | Shell::Wsl(_) => (
                " echo START'ED'; sleep 0.7\r",
                " read -r -p 'QUEUED''_WAIT' answer\r",
            ),
            Shell::Cmd => continue,
        };
        let (mut s, worker) = start(shell);
        wait(&mut s, |_, ch| ch.cwd.is_some());
        s.type_input(first);
        wait(&mut s, |s, _| has_line(s, "STARTED"));
        s.type_input(next);
        answer_and_exit(s, worker);
    }
}

#[test]
fn powershell_custom_prompt_preserves_success_and_native_exit_code() {
    for shell in [Shell::PowerShell51, Shell::Pwsh] {
        let Ok(launch) = shell.launch("") else {
            continue;
        };
        let script = [
            r#"$global:LASTEXITCODE = 23
function global:prompt { "status=$? code=$global:LASTEXITCODE"; $global:LASTEXITCODE = 42 }"#,
            include_str!("../prompt.ps1"),
            r#"Write-Error 'expected test failure' -ErrorAction SilentlyContinue
prompt
$true | Out-Null
prompt"#,
        ]
        .join("\n");
        let out = std::process::Command::new(launch.program)
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .unwrap();
        let output = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{shell:?} command failed");
        assert!(
            output.contains("status=False code=23"),
            "{shell:?} failed status"
        );
        assert!(
            output.contains("status=True code=23"),
            "{shell:?} successful status"
        );
    }
}
