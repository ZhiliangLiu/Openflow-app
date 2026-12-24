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
        std::fs::create_dir_all(root.path().join("canvases/main")).expect("canvas directory");
        std::fs::write(root.path().join("canvases/main/canvas.json"), "{}").expect("canvas");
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
            vec![
                self.root.path().join(".agent"),
                self.root.path().join("canvases/main/canvas.json"),
            ],
            temporary,
        )
        .with_unreadable_paths(vec![self.outside.path().join("credentials.json")]);
        self.run_in(&environment, shell, read_only, script)
    }

    fn run_in(
        &self,
        environment: &ExecutionEnvironment,
        shell: &str,
        read_only: bool,
        script: &str,
    ) -> Output {
        Command::new("/usr/bin/sandbox-exec")
            .arg("-p")
            .arg(sandbox_profile(environment, read_only))
            .arg("--")
            .arg(shell)
            .arg("-c")
            .arg(script)
            .env("TMPDIR", &environment.temporary_directory)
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
fn credential_temporary_files_are_unreadable() {
    let fixture = Fixture::new();
    let secret = fixture.outside.path().join(".credentials.1234.tmp");
    std::fs::write(&secret, "secret").expect("temporary credentials");
    for read_only in [true, false] {
        let output = fixture.run(read_only, &format!("cat '{}'", secret.display()));
        assert!(!output.status.success(), "{output:?}");
        assert!(!String::from_utf8_lossy(&output.stdout).contains("secret"));
    }
}

#[test]
fn unreadable_personal_directories_keep_tool_files_readable() {
    let fixture = Fixture::new();
    let home = fixture.outside.path().join("home");
    let files = [
        (".config/git/config", true),
        (".config/git/credentials", false),
        (".config/settings.json", false),
        ("Library/pnpm/tool", true),
        ("Library/Python/tool", true),
        ("Library/Containers/data", false),
    ];
    for (name, _) in files {
        let path = home.join(name);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("directory");
        std::fs::write(path, "content").expect("file");
    }
    let environment = ExecutionEnvironment::new(
        fixture.root.path().to_path_buf(),
        Vec::new(),
        fixture.outside.path().join("tmp"),
    )
    .with_unreadable_paths(vec![home.join(".config"), home.join("Library")]);
    for read_only in [true, false] {
        for (name, readable) in files {
            let output = fixture.run_in(
                &environment,
                "/bin/sh",
                read_only,
                &format!("cat '{}'", home.join(name).display()),
            );
            assert_eq!(output.status.success(), readable, "{name}: {output:?}");
        }
    }
}

#[test]
fn temporary_directory_works_inside_an_unreadable_directory() {
    let fixture = Fixture::new();
    let environment = ExecutionEnvironment::new(
        fixture.root.path().to_path_buf(),
        Vec::new(),
        fixture.outside.path().join("tmp"),
    )
    .with_unreadable_paths(vec![fixture.outside.path().to_path_buf()]);
    for read_only in [true, false] {
        let output = fixture.run_in(
            &environment,
            "/bin/sh",
            read_only,
            "mkdir -p \"$TMPDIR/nested\" && printf hello > \"$TMPDIR/nested/file\" && cat \"$TMPDIR/nested/file\"",
        );
        assert!(output.status.success(), "{output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), "hello");
        let output = fixture.run_in(
            &environment,
            "/bin/sh",
            read_only,
            "cat \"$TMPDIR/../credentials.json\"",
        );
        assert!(!output.status.success(), "{output:?}");
    }
}

#[test]
fn parent_directories_of_protected_files_cannot_be_renamed() {
    let fixture = Fixture::new();
    let canvas = fixture.root.path().join("canvases/main/canvas.json");
    for script in [
        "mv canvases moved",
        "mv canvases/main canvases/moved",
        "mv \"$PWD\" \"$TMPDIR/moved\"",
    ] {
        let output = fixture.run(false, script);
        assert!(!output.status.success(), "{script}: {output:?}");
        assert!(canvas.exists(), "{script}");
    }
    let output = fixture.run(
        false,
        "printf hello > canvases/main/draft.txt && mv canvases/main/draft.txt canvases/main/notes.txt && rm canvases/main/notes.txt",
    );
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn network_is_denied() {
    let fixture = Fixture::new();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
    let port = listener.local_addr().expect("address").port();
    let output = fixture.run(false, &format!("/usr/bin/nc -z -w 2 127.0.0.1 {port}"));
    assert!(!output.status.success(), "{output:?}");
}
