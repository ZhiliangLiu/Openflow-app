#![cfg(target_os = "macos")]

use std::path::Path;
use std::process::Command;

const BASE: &str = include_str!("../../src/codex/sandboxing/seatbelt_base_policy.sbpl");
const PREFERENCES: &str =
    include_str!("../../src/codex/sandboxing/seatbelt_preferences_policy.sbpl");

fn profile(root: &Path, writable: bool, protected: &[&Path]) -> String {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let root = root.as_path();
    let mut profile = String::from(BASE);
    profile.push('\n');
    profile.push_str(PREFERENCES);
    profile.push_str("\n(allow file-read*)\n(deny network*)\n");
    if writable {
        profile.push_str(&format!(
            "(allow file-write* (subpath \"{}\"))\n",
            root.display()
        ));
        for path in protected {
            let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
            profile.push_str(&format!(
                "(deny file-write* (subpath \"{}\"))\n",
                path.display()
            ));
        }
    } else {
        profile.push_str("(deny file-write*)\n");
    }
    profile
}

fn sandbox(profile: &str, root: &Path, script: &str) -> std::process::Output {
    Command::new("/usr/bin/sandbox-exec")
        .arg("-p")
        .arg(profile)
        .arg("--")
        .arg("/bin/sh")
        .arg("-c")
        .arg(script)
        .current_dir(root)
        .output()
        .expect("sandbox-exec")
}

fn fixture() -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(root.path().join(".agent")).expect("agent directory");
    root
}

#[test]
fn writable_root_allows_file_creation() {
    let root = fixture();
    let output = sandbox(
        &profile(root.path(), true, &[]),
        root.path(),
        "printf hello > inside.txt",
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        std::fs::read_to_string(root.path().join("inside.txt")).expect("read"),
        "hello"
    );
}

#[test]
fn outside_root_write_is_denied() {
    let root = fixture();
    let outside = tempfile::tempdir().expect("outside");
    let target = outside.path().join("escaped.txt");
    let output = sandbox(
        &profile(root.path(), true, &[]),
        root.path(),
        &format!("printf hello > '{}'", target.display()),
    );
    assert!(!output.status.success(), "{output:?}");
    assert!(!target.exists());
}

#[test]
fn protected_path_write_is_denied() {
    let root = fixture();
    let protected = root.path().join(".agent");
    let target = protected.join("session.jsonl");
    let output = sandbox(
        &profile(root.path(), true, &[&protected]),
        root.path(),
        &format!("printf hello > '{}'", target.display()),
    );
    assert!(!output.status.success(), "{output:?}");
    assert!(!target.exists());
}

#[test]
fn read_only_profile_denies_all_writes() {
    let root = fixture();
    let target = root.path().join("read-only.txt");
    let output = sandbox(
        &profile(root.path(), false, &[]),
        root.path(),
        &format!("printf hello > '{}'", target.display()),
    );
    assert!(!output.status.success(), "{output:?}");
    assert!(!target.exists());
}

#[test]
fn network_is_denied() {
    let root = fixture();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
    let port = listener.local_addr().expect("address").port();
    let output = sandbox(
        &profile(root.path(), true, &[]),
        root.path(),
        &format!("/usr/bin/nc -z -w 2 127.0.0.1 {port}"),
    );
    assert!(!output.status.success(), "{output:?}");
}
