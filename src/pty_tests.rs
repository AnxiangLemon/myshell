use super::*;

#[test]
fn escapes_empty_arguments_spaces_trailing_slashes_and_quotes() {
    assert_eq!(quote(""), "\"\"");
    assert_eq!(quote("--distribution"), "--distribution");
    assert_eq!(quote(r#"C:\Tools X\"#), r#""C:\Tools X\\""#);
    assert_eq!(quote(r#"echo "ok""#), r#""echo \"ok\"""#);
}

#[test]
fn environment_is_unique_and_double_terminated() {
    let block = environment(&[
        ("Path".to_owned(), "a".to_owned()),
        ("PATH".to_owned(), "b".to_owned()),
    ]);
    let text = String::from_utf16_lossy(&block);
    assert!(text.ends_with("\0\0"));
    let vars = text
        .split('\0')
        .filter(|s| s.to_uppercase().starts_with("PATH="))
        .collect::<Vec<_>>();
    assert_eq!(vars, ["PATH=b"]);
}

#[test]
fn cancelled_before_launch_never_starts_a_child() {
    let control = Control::new(80, 24).unwrap();
    let launch = crate::shell::Shell::Cmd.launch("").unwrap();
    let (tx, rx) = mpsc::channel();
    control.stop();
    assert_eq!(
        run(
            launch,
            control,
            tx.into(),
            rx,
            |_| panic!("cancelled pane started"),
            |_| {},
            || None
        )
        .unwrap(),
        0
    );
}

#[test]
fn failed_launch_joins_both_pipes_before_returning() {
    let tmp = tempfile::tempdir().unwrap();
    let control = Control::new(80, 24).unwrap();
    let mut launch = crate::shell::Shell::Cmd.launch("").unwrap();
    launch.program = tmp.path().join("missing.exe");
    let (tx, rx) = mpsc::channel();
    let tx = Input::from(tx);
    let reader = Arc::new(());
    let guard = reader.clone();
    assert!(
        run(
            launch,
            control.clone(),
            tx.clone(),
            rx,
            |_| panic!("failed launch reported ready"),
            move |_| {
                let _ = &guard;
            },
            || None
        )
        .is_err()
    );
    assert_eq!(control.shell_pid(), 0);
    assert_eq!(Arc::strong_count(&reader), 1);
    assert_eq!(Arc::strong_count(&control), 1);
    assert!(!tx.reserve(1).unwrap().send(vec![0]));
}

#[test]
fn reservations_bound_bytes_and_packets_until_the_write_completes() {
    let (tx, rx) = mpsc::channel();
    let queue = Input::from(tx);
    assert!(queue.reserve(usize::MAX).is_none());
    let held = queue.reserve(INPUT_BUDGET - PACKET_COST).unwrap();
    assert!(queue.reserve(1).is_none());
    drop(held);
    queue.reserve(3).unwrap().send(b"abc".to_vec());
    assert_eq!(rx.recv().unwrap().unwrap(), b"abc");
    assert!(queue.reserve(INPUT_BUDGET - PACKET_COST).is_none());
    queue.written(3);
    drop(rx);
    queue.reserve(2).unwrap().send(b"ab".to_vec());
    assert_eq!(queue.pending.load(Ordering::Relaxed), 0);
}

#[test]
fn incomplete_snapshot_does_not_mark_jobs_idle() {
    assert!(Processes::default().has_children(1));
    assert!(Processes::default().running(1));
    assert!(Processes::snapshot().running(std::process::id()));
}
