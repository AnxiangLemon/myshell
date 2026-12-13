use super::*;

#[test]
fn path_helper_reads_a_full_pipe_and_stops_at_its_deadline() {
    let mut cmd = Command::new(system32().join("cmd.exe"));
    cmd.args(["/d", "/c", "for /l %i in (1,1,1000) do @echo item-%i"]);
    let out = path_output(&mut cmd, Duration::from_secs(5)).unwrap();
    assert!(out.starts_with(b"item-1\r\n"));
    assert!(out.ends_with(b"item-1000\r\n"));
    let mut slow = Command::new(Shell::PowerShell51.program().unwrap());
    slow.args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "Start-Sleep 10",
    ]);
    let start = Instant::now();
    assert!(path_output(&mut slow, Duration::from_millis(100)).is_none());
    assert!(start.elapsed() < Duration::from_secs(4));
}

#[test]
fn directory_markers_require_absolute_paths() {
    assert_eq!(
        Shell::Cmd.reported_directory(r"D:\My\项目"),
        Some(r"D:\My\项目".to_owned())
    );
    assert_eq!(
        Shell::Pwsh.reported_directory(r"C:\data"),
        Some(r"C:\data".into())
    );
    assert_eq!(Shell::PowerShell51.reported_directory("relative"), None);
    assert_eq!(
        Shell::GitBash.reported_directory("/d/开发 tools"),
        Some(r"D:\开发 tools".to_owned())
    );
    assert_eq!(
        Shell::GitBash.reported_directory("/x"),
        Some(r"X:\".to_owned())
    );
    assert_eq!(
        Shell::Wsl("Ubuntu".into()).reported_directory("/tmp/a"),
        Some("/tmp/a".to_owned())
    );
    assert_eq!(Shell::Pwsh.reported_directory("C:\\foo\nbar"), None);
    assert_eq!(Shell::Pwsh.reported_directory(r"\\server\share"), None);
}

#[test]
fn missing_directory_is_reported() {
    let launch = Shell::Cmd
        .launch(r"C:\__myshell_no_such_folder_054ff37")
        .unwrap();
    assert_eq!(launch.directory, PathBuf::from(home()));
    assert!(launch.warning.is_some());
}

#[test]
fn wsl_distro_is_a_value_never_a_switch() {
    assert!(Shell::Wsl("--exec".into()).validate().is_err());
    assert!(Shell::Wsl("Ubuntu-24.04".into()).validate().is_ok());
    for invalid in ["..", r"Ubuntu\..\tmp", "x/y", "C:"] {
        assert!(Shell::Wsl(invalid.into()).validate().is_err());
    }
}

#[test]
fn wsl_windows_drives_go_to_explorer_without_a_network_share() {
    let shell = Shell::Wsl("Ubuntu-24.04".into());
    assert_eq!(
        mounted_drive("/mnt/c/Users/anxia").as_deref(),
        Some(r"C:\Users\anxia")
    );
    assert_eq!(
        mounted_drive("/mnt/D/我的项目/a & b").as_deref(),
        Some(r"D:\我的项目\a & b")
    );
    assert_eq!(mounted_drive("/mnt/disk"), None);
    assert_eq!(mounted_drive("/mnt/"), None);
    assert_eq!(mounted_drive("/tmp"), None);
    assert_eq!(shell.explorer_directory("relative"), None);
    assert_eq!(shell.explorer_directory("/mnt/c/foo\n"), None);
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("目录 & [test] (x)");
    std::fs::create_dir(&folder).unwrap();
    let win = folder.to_str().unwrap();
    let drive = win[..1].to_ascii_lowercase();
    let linux = format!("/mnt/{drive}{}", win[2..].replace('\\', "/"));
    assert_eq!(
        shell.explorer_directory(&linux).as_deref(),
        Some(folder.as_path())
    );
    assert_eq!(
        shell.explorer_directory(&format!("/{linux}")).as_deref(),
        Some(folder.as_path())
    );
    assert_eq!(
        Shell::Cmd.explorer_directory(win).as_deref(),
        Some(folder.as_path())
    );
    assert_eq!(
        Shell::Wsl(String::new())
            .explorer_directory(&linux)
            .as_deref(),
        Some(folder.as_path())
    );
}

#[test]
#[ignore = "requires an installed WSL distro with /tmp"]
fn wsl_native_directory_opens_with_installed_distro() {
    let name = wsl_distros().into_iter().next().expect("WSL distribution");
    let shell = Shell::Wsl(name.clone());
    for path in ["/tmp", "/", "~"] {
        let folder = shell.explorer_directory(path).unwrap();
        assert!(folder.is_dir());
        assert!(
            folder.starts_with(format!(r"\\wsl.localhost\{name}"))
                || folder.starts_with(format!(r"\\wsl$\{name}"))
        );
    }
    assert!(
        Shell::Wsl(String::new())
            .explorer_directory("/tmp")
            .unwrap()
            .is_dir()
    );
}

#[test]
fn wsl_mounted_projects_are_preserved_in_windows_splits() {
    let wsl = Shell::Wsl("Ubuntu".into());
    for (path, expected) in [
        ("/mnt/d/My/新 项目", r"D:\My\新 项目"),
        ("/mnt/c", r"C:\"),
        ("/mnt/c/", r"C:\"),
        ("/mnt/data", r"C:\Work"),
        ("/mnt/文", r"C:\Work"),
        ("/var/tmp", r"C:\Work"),
    ] {
        assert_eq!(wsl.directory_for(&Shell::Pwsh, path, r"C:\Work"), expected);
        assert_eq!(wsl.directory_for(&wsl, path, ""), path);
    }
}

#[test]
fn clicked_paths_use_the_pane_not_the_launcher_directory() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("中文 project");
    let cache = root.join(r"data\1084666420");
    std::fs::create_dir_all(&cache).unwrap();
    let file = cache.join("catalog.json");
    std::fs::write(&file, b"{}").unwrap();
    let cwd = root.to_str().unwrap();
    let posix = format!(
        "/mnt/{}{}",
        cwd[..1].to_ascii_lowercase(),
        cwd[2..].replace('\\', "/")
    );
    for shell in [
        Shell::Pwsh,
        Shell::PowerShell51,
        Shell::Cmd,
        Shell::GitBash,
        Shell::Wsl("Ubuntu".into()),
    ] {
        let dir = if matches!(shell, Shell::Wsl(_)) {
            &posix
        } else {
            cwd
        };
        for name in [
            "data/1084666420/catalog.json",
            r".\data\1084666420\catalog.json",
            file.to_str().unwrap(),
        ] {
            assert_eq!(
                shell.explorer_link(dir, name).as_deref(),
                Some(file.as_path()),
                "{shell:?} {name}"
            );
        }
        assert_eq!(
            shell
                .explorer_link(dir, "./data/1084666420/../1084666420/")
                .as_deref(),
            Some(cache.as_path())
        );
        assert_eq!(
            shell.explorer_link(dir, ".").as_deref(),
            Some(root.as_path())
        );
        assert!(shell.explorer_directory(file.to_str().unwrap()).is_none());
        for invalid in [
            r"\\server\share",
            r"\\?\C:\Windows",
            r"\\.\C:\Windows",
            "file:///x",
            "data:ads",
            "javascript:evil",
            "bad\nline",
        ] {
            assert_eq!(shell.explorer_link(dir, invalid), None);
        }
    }
    let git = format!(
        "/{}{}",
        cwd[..1].to_ascii_lowercase(),
        cwd[2..].replace('\\', "/")
    );
    assert_eq!(
        Shell::GitBash.explorer_link(cwd, &git).as_deref(),
        Some(root.as_path())
    );
}

#[test]
#[ignore = "requires an installed WSL distro with /tmp and /etc/hosts"]
fn wsl_clicked_linux_files_support_relative_and_home_paths() {
    let shell = Shell::installed()
        .into_iter()
        .find(|s| matches!(s, Shell::Wsl(_)))
        .unwrap();
    let path = shell.explorer_link("/tmp", "../etc/hosts").unwrap();
    assert!(path.is_file() && path.ends_with(r"etc\hosts"));
    assert_eq!(shell.explorer_link("/", "/etc/hosts"), Some(path));
    assert_eq!(
        shell.explorer_link("/tmp", "~/."),
        shell.explorer_directory("~")
    );
    assert_eq!(
        shell.explorer_link("/", "tmp"),
        shell.explorer_directory("/tmp")
    );
}
