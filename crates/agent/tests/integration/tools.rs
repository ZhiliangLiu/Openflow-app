#![cfg(target_os = "macos")]

use agent::contracts::ExecutionEnvironment;
use agent::test_support::run_command;

fn environment(root: &std::path::Path) -> ExecutionEnvironment {
    ExecutionEnvironment::new(
        root.to_path_buf(),
        vec![root.join(".agent")],
        root.join("tmp"),
    )
}

#[tokio::test]
async fn exec_command_reports_output_and_exit_code() {
    let root = tempfile::tempdir().expect("tempdir");
    let result = run_command(
        environment(root.path()),
        vec![
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            "printf hello".to_owned(),
        ],
        types::CancellationToken::new(),
    )
    .await
    .expect("command");
    assert_eq!(result.exit_code, Some(0));
    assert_eq!(result.stdout, "hello");
}

#[tokio::test]
async fn exec_command_rejects_writes_outside_the_root() {
    let root = tempfile::tempdir().expect("tempdir");
    let outside = tempfile::tempdir().expect("outside");
    let target = outside.path().join("escaped.txt");
    let result = run_command(
        environment(root.path()),
        vec![
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            format!("printf hello > '{}'", target.display()),
        ],
        types::CancellationToken::new(),
    )
    .await
    .expect("command");
    assert_ne!(result.exit_code, Some(0));
    assert!(!target.exists());
}

#[tokio::test]
async fn exec_command_rejects_protected_paths() {
    let root = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(root.path().join(".agent")).expect("agent dir");
    let target = root.path().join(".agent/session.jsonl");
    let result = run_command(
        environment(root.path()),
        vec![
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            format!("printf hello > '{}'", target.display()),
        ],
        types::CancellationToken::new(),
    )
    .await
    .expect("command");
    assert_ne!(result.exit_code, Some(0));
    assert!(!target.exists());
}
