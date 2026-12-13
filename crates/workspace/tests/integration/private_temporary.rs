use std::fs::File;
use std::fs::OpenOptions;
use std::path::Path;
use std::process::Command;
use std::process::Stdio;
use std::time::Duration;
use std::time::Instant;

use types::CancellationToken;
use workspace::PrivateTemporaryRoot;
use workspace::WorkspaceRoot;

const CHILD_MODE: &str = "OPENFLOW_PRIVATE_TEMP_CHILD";
const CHILD_DATA: &str = "OPENFLOW_PRIVATE_TEMP_DATA";

async fn temporary_root() -> (tempfile::TempDir, PrivateTemporaryRoot) {
    let directory = tempfile::tempdir().expect("tempdir");
    let data = WorkspaceRoot::open(directory.path()).await.expect("data");
    let root = PrivateTemporaryRoot::open(&data).await.expect("root");
    (directory, root)
}

#[tokio::test]
async fn create_directory_holds_owner_lock() {
    let (_directory, root) = temporary_root().await;
    let child = root.create_directory("browser").await.expect("create");
    let name = child
        .path()
        .file_name()
        .and_then(|name| name.to_str())
        .expect("name");
    assert!(name.starts_with("browser-"));
    let owner = OpenOptions::new()
        .read(true)
        .write(true)
        .open(child.path().join(".owner"))
        .expect("owner");
    assert!(matches!(
        owner.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    let child_path = child.path().to_path_buf();
    child.remove().await.expect("remove");
    assert!(!child_path.exists());
}

#[tokio::test]
async fn sweep_skips_directory_locked_by_live_holder() {
    let (_directory, root) = temporary_root().await;
    let child = root.create_directory("live").await.expect("create");
    let removed = root
        .sweep_abandoned(&CancellationToken::new())
        .await
        .expect("sweep");
    assert_eq!(removed, 0);
    assert!(child.path().exists());
    child.remove().await.expect("remove");
}

#[tokio::test]
async fn sweep_removes_directory_of_exited_holder() {
    let (directory, _root) = temporary_root().await;
    let executable = std::env::current_exe().expect("current executable");
    let mut child = Command::new(executable)
        .args([
            "--exact",
            "private_temporary::private_temporary_child_process",
            "--nocapture",
        ])
        .env(CHILD_MODE, "1")
        .env(CHILD_DATA, directory.path())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn");
    let marker = wait_for_child_directory(directory.path()).expect("child directory");
    child.kill().expect("kill");
    child.wait().expect("wait");
    assert!(marker.exists());
    drop(marker);
    let data = WorkspaceRoot::open(directory.path()).await.expect("data");
    let root = PrivateTemporaryRoot::open(&data).await.expect("root");
    let removed = root
        .sweep_abandoned(&CancellationToken::new())
        .await
        .expect("sweep");
    assert_eq!(removed, 1);
    assert!(
        std::fs::read_dir(directory.path().join("tmp"))
            .expect("tmp")
            .next()
            .is_none()
    );
}

fn wait_for_child_directory(data: &Path) -> Option<std::path::PathBuf> {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let tmp = data.join("tmp");
        if let Ok(entries) = std::fs::read_dir(&tmp) {
            for entry in entries.flatten() {
                let marker = entry.path().join("marker");
                if marker.exists() {
                    return Some(marker);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    None
}

#[test]
fn private_temporary_child_process() {
    if std::env::var_os(CHILD_MODE).is_none() {
        return;
    }
    let data = std::env::var_os(CHILD_DATA).expect("data directory");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    runtime.block_on(async {
        let data = WorkspaceRoot::open(Path::new(&data)).await.expect("data");
        let root = PrivateTemporaryRoot::open(&data).await.expect("root");
        let child = root.create_directory("child").await.expect("create");
        std::fs::write(child.path().join("marker"), b"ready").expect("marker");
        loop {
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}

#[tokio::test]
async fn sweep_removes_symlinks_and_sockets_inside() {
    let (directory, root) = temporary_root().await;
    let outside = tempfile::tempdir().expect("outside");
    std::fs::write(outside.path().join("keep.txt"), b"keep").expect("keep");
    let abandoned = directory.path().join("tmp/browser-abandoned");
    std::fs::create_dir(&abandoned).expect("dir");
    File::create(abandoned.join(".owner")).expect("owner");
    std::os::unix::fs::symlink(outside.path(), abandoned.join("link")).expect("link");
    let listener =
        std::os::unix::net::UnixListener::bind(abandoned.join("socket")).expect("socket");
    let removed = root
        .sweep_abandoned(&CancellationToken::new())
        .await
        .expect("sweep");
    assert_eq!(removed, 1);
    assert!(!abandoned.exists());
    assert!(outside.path().join("keep.txt").exists());
    drop(listener);
}

#[tokio::test]
async fn sweep_keeps_young_directory_without_owner_file() {
    let (directory, root) = temporary_root().await;
    let young = directory.path().join("tmp/browser-young");
    std::fs::create_dir(&young).expect("dir");
    let removed = root
        .sweep_abandoned(&CancellationToken::new())
        .await
        .expect("sweep");
    assert_eq!(removed, 0);
    assert!(young.exists());
    drop(young);
}

#[tokio::test]
async fn private_directory_path_is_under_temporary_root() {
    let (directory, root) = temporary_root().await;
    let child = root.create_directory("profile").await.expect("create");
    let temporary = directory
        .path()
        .canonicalize()
        .expect("canonical")
        .join("tmp");
    assert!(child.path().starts_with(&temporary));
    assert_eq!(
        child.path(),
        temporary.join(child.path().file_name().expect("file name"))
    );
    child.remove().await.expect("remove");
}
