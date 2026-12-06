use app::App;
use app::AppConfig;
use app::PlatformPorts;
use app::ProjectLocation;
use logging::LogConfig;

fn error_code<T: std::fmt::Debug>(result: Result<T, app::AppError>) -> String {
    result
        .expect_err("operation must fail")
        .code()
        .as_str()
        .to_owned()
}

#[tokio::test]
async fn ancestors_of_application_directories_are_rejected() {
    let root = tempfile::tempdir().expect("root");
    let data = root.path().join("data");
    let installation = root.path().join("installation");
    std::fs::create_dir_all(&data).expect("data");
    std::fs::create_dir_all(&installation).expect("installation");
    let project = installation.join("project");
    std::fs::create_dir_all(&project).expect("project");
    let app = App::start(
        AppConfig::new(
            data,
            installation,
            LogConfig::new(root.path().join("logs"), "test").with_stderr(false),
        ),
        PlatformPorts::default(),
    )
    .await
    .expect("app");
    let handle = app.handle();
    assert_eq!(
        error_code(
            handle
                .open_project(ProjectLocation::new(root.path().to_path_buf()))
                .await
        ),
        "app.project_contains_application_directory"
    );
    assert_eq!(
        error_code(handle.open_project(ProjectLocation::new(project)).await),
        "app.project_in_installation"
    );
    assert_eq!(
        error_code(
            handle
                .open_project(ProjectLocation::new(root.path().join("data")))
                .await
        ),
        "app.project_contains_application_directory"
    );
}
