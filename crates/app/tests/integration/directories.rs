#[path = "../../src/directories.rs"]
#[expect(
    dead_code,
    reason = "this test crate asserts on a subset of the platform directory helpers"
)]
#[expect(
    clippy::module_inception,
    reason = "the test module mirrors the source module it includes"
)]
mod directories;

use std::path::{Path, PathBuf};

use directories::{DirectoryEnvironment, Platform, lock_directory, startup_directory};

const UNAVAILABLE: &str = "app.lock_directory_unavailable";

fn empty(platform: Platform) -> DirectoryEnvironment {
    DirectoryEnvironment {
        platform: Some(platform),
        home: None,
        local_app_data: None,
        xdg_data_home: None,
        xdg_state_home: None,
    }
}

fn complete(platform: Platform, root: &Path) -> DirectoryEnvironment {
    DirectoryEnvironment {
        platform: Some(platform),
        home: Some(root.join("home")),
        local_app_data: Some(root.join("local")),
        xdg_data_home: None,
        xdg_state_home: Some(root.join("state")),
    }
}

fn unavailable(result: Result<PathBuf, types::AppError>) -> bool {
    result
        .expect_err("directory must be unavailable")
        .code()
        .as_str()
        == UNAVAILABLE
}

#[test]
fn lock_directory_per_platform() {
    let root = tempfile::tempdir().expect("root");
    assert_eq!(
        lock_directory(&complete(Platform::Macos, root.path())).expect("macOS lock directory"),
        root.path()
            .join("home")
            .join("Library/Application Support")
            .join("Openflow Locks")
            .join("projects")
    );
    assert_eq!(
        lock_directory(&complete(Platform::Windows, root.path())).expect("Windows lock directory"),
        root.path()
            .join("local")
            .join("Openflow")
            .join("locks")
            .join("projects")
    );
    assert_eq!(
        lock_directory(&complete(Platform::Linux, root.path())).expect("Linux lock directory"),
        root.path()
            .join("state")
            .join("openflow")
            .join("locks")
            .join("projects")
    );
    let mut fallback = empty(Platform::Linux);
    fallback.home = Some(root.path().join("home"));
    fallback.xdg_state_home = Some(PathBuf::from("relative/state"));
    assert_eq!(
        lock_directory(&fallback).expect("Linux fallback lock directory"),
        root.path()
            .join("home")
            .join(".local")
            .join("state")
            .join("openflow")
            .join("locks")
            .join("projects")
    );
    let mut missing_xdg = complete(Platform::Linux, root.path());
    missing_xdg.xdg_state_home = None;
    assert_eq!(
        lock_directory(&missing_xdg).expect("Linux missing state variable lock directory"),
        root.path()
            .join("home")
            .join(".local")
            .join("state")
            .join("openflow")
            .join("locks")
            .join("projects")
    );
    let mut empty_xdg = fallback;
    empty_xdg.xdg_state_home = Some(PathBuf::new());
    assert_eq!(
        lock_directory(&empty_xdg).expect("Linux empty state variable lock directory"),
        root.path()
            .join("home")
            .join(".local")
            .join("state")
            .join("openflow")
            .join("locks")
            .join("projects")
    );
}

#[test]
fn lock_directory_reports_unavailable_environment() {
    assert!(unavailable(lock_directory(&empty(Platform::Macos))));
    let mut empty_home = empty(Platform::Macos);
    empty_home.home = Some(PathBuf::new());
    assert!(unavailable(lock_directory(&empty_home)));
    let mut relative_home = empty(Platform::Macos);
    relative_home.home = Some(PathBuf::from("relative/home"));
    assert!(unavailable(lock_directory(&relative_home)));
    assert!(unavailable(lock_directory(&empty(Platform::Windows))));
    let mut empty_local = empty(Platform::Windows);
    empty_local.local_app_data = Some(PathBuf::new());
    assert!(unavailable(lock_directory(&empty_local)));
    let mut relative_local = empty(Platform::Windows);
    relative_local.local_app_data = Some(PathBuf::from("relative/local"));
    assert!(unavailable(lock_directory(&relative_local)));
    assert!(unavailable(lock_directory(&empty(Platform::Linux))));
    let mut relative = empty(Platform::Linux);
    relative.home = Some(PathBuf::from("relative/home"));
    relative.xdg_state_home = Some(PathBuf::from("relative/state"));
    assert!(unavailable(lock_directory(&relative)));
    assert!(unavailable(lock_directory(&DirectoryEnvironment {
        platform: None,
        home: None,
        local_app_data: None,
        xdg_data_home: None,
        xdg_state_home: None,
    })));
}

#[test]
fn startup_directory_per_platform() {
    let root = tempfile::tempdir().expect("root");
    assert_eq!(
        startup_directory(&complete(Platform::Macos, root.path()))
            .expect("macOS startup directory"),
        root.path()
            .join("home")
            .join("Library/Application Support")
            .join("Openflow Startup")
    );
    assert_eq!(
        startup_directory(&complete(Platform::Windows, root.path()))
            .expect("Windows startup directory"),
        root.path().join("local").join("Openflow").join("startup")
    );
    assert_eq!(
        startup_directory(&complete(Platform::Linux, root.path()))
            .expect("Linux startup directory"),
        root.path().join("state").join("openflow").join("startup")
    );
    let mut fallback = empty(Platform::Linux);
    fallback.home = Some(root.path().join("home"));
    fallback.xdg_state_home = Some(PathBuf::from("relative/state"));
    assert_eq!(
        startup_directory(&fallback).expect("Linux fallback startup directory"),
        root.path()
            .join("home")
            .join(".local")
            .join("state")
            .join("openflow")
            .join("startup")
    );
    let mut missing_xdg = complete(Platform::Linux, root.path());
    missing_xdg.xdg_state_home = None;
    assert_eq!(
        startup_directory(&missing_xdg).expect("Linux missing state variable startup directory"),
        root.path()
            .join("home")
            .join(".local")
            .join("state")
            .join("openflow")
            .join("startup")
    );
}

#[test]
fn startup_directory_reports_unavailable_environment() {
    assert!(unavailable(startup_directory(&empty(Platform::Macos))));
    let mut relative_home = empty(Platform::Macos);
    relative_home.home = Some(PathBuf::from("relative/home"));
    assert!(unavailable(startup_directory(&relative_home)));
    assert!(unavailable(startup_directory(&empty(Platform::Windows))));
    let mut relative_local = empty(Platform::Windows);
    relative_local.local_app_data = Some(PathBuf::from("relative/local"));
    assert!(unavailable(startup_directory(&relative_local)));
    assert!(unavailable(startup_directory(&empty(Platform::Linux))));
    let mut relative = empty(Platform::Linux);
    relative.home = Some(PathBuf::from("relative/home"));
    relative.xdg_state_home = Some(PathBuf::from("relative/state"));
    assert!(unavailable(startup_directory(&relative)));
    assert!(unavailable(startup_directory(&DirectoryEnvironment {
        platform: None,
        home: None,
        local_app_data: None,
        xdg_data_home: None,
        xdg_state_home: None,
    })));
}

#[test]
fn current_environment_uses_the_host_platform() {
    assert_eq!(
        DirectoryEnvironment::current().platform,
        Platform::current()
    );
}
