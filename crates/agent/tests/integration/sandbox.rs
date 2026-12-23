#![cfg(target_os = "macos")]

use std::path::Path;
use std::process::{Command, Output};

use agent::contracts::ExecutionEnvironment;
use agent::test_support::sandbox_profile;

struct Fixture {
    root: tempfile::TempDir,
    outside: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(root.path().join(".agent")).expect("agent directory");
        let outside = tempfile::tempdir().expect("outside");
        std::fs::create_dir_all(outside.path().join("tmp")).expect("temporary directory");
        std::fs::write(outside.path().join("credentials.json"), "secret").expect("credentials");
        Self { root, outside }
    }

    fn run(&self, read_only: bool, script: &str) -> Output {
        self.run_with("/bin/sh", read_only, script)
    }

    fn run_with(&self, shell: &str, read_only: bool, script: &str) -> Output {
        let temporary = self.outside.path().join("tmp");
        let environment = ExecutionEnvironment::new(
            self.root.path().to_path_buf(),
            vec![self.root.path().join(".agent")],
            temporary.clone(),
        )
        .with_unreadable_paths(vec![self.outside.path().join("credentials.json")]);
        Command::new("/usr/bin/sandbox-exec")
            .arg("-p")
            .arg(sandbox_profile(&environment, read_only))
            .arg("--")
            .arg(shell)
            .arg("-c")
            .arg(script)
            .env("TMPDIR", temporary)
            .current_dir(self.root.path())
            .output()
            .expect("sandbox-exec")
    }

    fn assert_write_denied(&self, read_only: bool, target: &Path) {
        let output = self.run(read_only, &format!("printf hello > '{}'", target.display()));
        assert!(!output.status.success(), "{output:?}");
        assert!(!target.exists());
    }
}

#[test]
fn writes_stay_inside_the_root_and_outside_protected_paths() {
    let fixture = Fixture::new();
    let output = fixture.run(false, "printf hello > inside.txt");
    assert!(output.status.success(), "{output:?}");
    assert!(fixture.root.path().join("inside.txt").exists());
    fixture.assert_write_denied(false, &fixture.outside.path().join("escaped.txt"));
    fixture.assert_write_denied(false, &fixture.root.path().join(".agent/session.jsonl"));
}

#[test]
fn read_only_commands_can_use_here_documents_but_not_write_the_project() {
    let fixture = Fixture::new();
    for shell in ["/bin/sh", "/bin/bash", "/bin/zsh"] {
        let output = fixture.run_with(shell, true, "cat <<'EOF'\nhello\nEOF");
        assert!(output.status.success(), "{shell}: {output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), "hello\n");
    }
    fixture.assert_write_denied(true, &fixture.root.path().join("read-only.txt"));
}

#[test]
fn unreadable_paths_are_denied_in_both_modes() {
    let fixture = Fixture::new();
    let secret = fixture.outside.path().join("credentials.json");
    for read_only in [true, false] {
        let output = fixture.run(read_only, &format!("cat '{}'", secret.display()));
        assert!(!output.status.success(), "{output:?}");
        assert!(!String::from_utf8_lossy(&output.stdout).contains("secret"));
    }
}

#[test]
fn network_is_denied() {
    let fixture = Fixture::new();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
    let port = listener.local_addr().expect("address").port();
    let output = fixture.run(false, &format!("/usr/bin/nc -z -w 2 127.0.0.1 {port}"));
    assert!(!output.status.success(), "{output:?}");
}
