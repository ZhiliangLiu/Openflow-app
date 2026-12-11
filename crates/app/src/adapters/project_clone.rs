use std::time::{Duration, Instant};

use connectors::{ConnectorError, DownloadLimits, RequestContext, WebClient};
use types::CancellationToken;
use workspace::{ArchiveLimits, StagedProject};

use crate::*;

const MAX_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 20_000;
const CLONE_TIMEOUT: Duration = Duration::from_secs(300);
const MAX_CLONE_URL_BYTES: usize = 16_384;

pub(crate) struct Downloaded {
    pub(crate) bytes: Vec<u8>,
}

pub(crate) trait FileDownloader: Send + Sync {
    fn download<'a>(
        &'a self,
        url: &'a str,
        limits: DownloadLimits,
        deadline: Instant,
        cancel: CancellationToken,
    ) -> PortFuture<'a, Result<Downloaded, ConnectorError>>;
}

impl FileDownloader for WebClient {
    fn download<'a>(
        &'a self,
        url: &'a str,
        limits: DownloadLimits,
        deadline: Instant,
        cancel: CancellationToken,
    ) -> PortFuture<'a, Result<Downloaded, ConnectorError>> {
        Box::pin(async move {
            let context = RequestContext::new(deadline, cancel);
            let file = WebClient::download(self, url, limits, context).await?;
            Ok(Downloaded {
                bytes: file.bytes().to_vec(),
            })
        })
    }
}

pub(crate) fn validate_request(request: &CloneProjectRequest) -> Result<(), AppError> {
    let url = request.url();
    super::url_opener::validate_http_url_limited(url, MAX_CLONE_URL_BYTES)?;
    if !url.to_ascii_lowercase().starts_with("https://") {
        return Err(app_error("app.invalid_url"));
    }
    Ok(())
}

pub(crate) async fn clone(
    downloader: &dyn FileDownloader,
    parent: WorkspaceRoot,
    request: &CloneProjectRequest,
    cancel: CancellationToken,
) -> Result<ProjectSummary, AppError> {
    validate_request(request)?;
    if cancel.is_cancelled() {
        return Err(app_error("app.cancelled"));
    }
    let limits = DownloadLimits::new(MAX_ARCHIVE_BYTES as usize)?.with_https_only(true);
    let deadline = Instant::now() + CLONE_TIMEOUT;
    let file = downloader
        .download(request.url(), limits, deadline, cancel.clone())
        .await
        .map_err(AppError::from)?;
    if cancel.is_cancelled() {
        return Err(app_error("app.cancelled"));
    }
    let name = request
        .name()
        .map(str::to_owned)
        .unwrap_or_else(|| name_from_url(request.url()));
    let target = workspace::project_directory_name(&name);
    let workspace = Workspace::new(parent.clone());
    let staged = workspace
        .stage_project_archive(
            &file.bytes,
            &target,
            ArchiveLimits::new(MAX_ARCHIVE_BYTES, MAX_ARCHIVE_BYTES, MAX_ARCHIVE_ENTRIES),
            &cancel,
        )
        .await?;
    match crate::semantic::validate_semantic_package(staged.workspace(), &cancel).await {
        Ok(()) => {}
        Err(error) => {
            discard(staged).await;
            return Err(error);
        }
    }
    if cancel.is_cancelled() {
        discard(staged).await;
        return Err(app_error("app.cancelled"));
    }
    staged.publish(&cancel).await?;
    Ok(ProjectSummary::new(
        parent.path().join(target.as_str()),
        target.as_str().to_owned(),
        None,
    ))
}

async fn discard(staged: StagedProject) {
    if let Err(error) = staged.discard().await {
        logging::warn!(
            state = "degraded",
            "error.code" = %error.code(),
            "project archive cleanup failed"
        );
    }
}

fn name_from_url(url: &str) -> String {
    let without_fragment = url.split('#').next().unwrap_or(url);
    let without_query = without_fragment
        .split('?')
        .next()
        .unwrap_or(without_fragment);
    let leaf = without_query
        .split('/')
        .rfind(|segment| !segment.is_empty())
        .unwrap_or("Openflow");
    let stem = if leaf
        .get(leaf.len().saturating_sub(4)..)
        .is_some_and(|suffix| suffix.eq_ignore_ascii_case(".zip"))
    {
        &leaf[..leaf.len() - 4]
    } else {
        leaf
    };
    if stem.is_empty() {
        "Openflow".to_owned()
    } else {
        stem.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use project_model::ManifestDraft;
    use workspace::ExportOptions;
    use workspace::{PROJECT_GITIGNORE, RepositoryInit, WriteMode};

    use super::*;

    struct FakeDownloader {
        bytes: Vec<u8>,
        calls: AtomicUsize,
        deadline: Mutex<Option<Instant>>,
    }

    struct ErrorDownloader;

    impl FileDownloader for ErrorDownloader {
        fn download<'a>(
            &'a self,
            _url: &'a str,
            _limits: DownloadLimits,
            _deadline: Instant,
            _cancel: CancellationToken,
        ) -> PortFuture<'a, Result<Downloaded, ConnectorError>> {
            Box::pin(async move { Err(ConnectorError::connection_failed()) })
        }
    }

    impl FakeDownloader {
        fn new(bytes: Vec<u8>) -> Self {
            Self {
                bytes,
                calls: AtomicUsize::new(0),
                deadline: Mutex::new(None),
            }
        }
    }

    impl FileDownloader for FakeDownloader {
        fn download<'a>(
            &'a self,
            _url: &'a str,
            _limits: DownloadLimits,
            deadline: Instant,
            _cancel: CancellationToken,
        ) -> PortFuture<'a, Result<Downloaded, ConnectorError>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            *self
                .deadline
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = Some(deadline);
            let bytes = self.bytes.clone();
            Box::pin(async move { Ok(Downloaded { bytes }) })
        }
    }

    async fn workspace(root: &std::path::Path) -> Workspace {
        Workspace::new(WorkspaceRoot::open(root).await.expect("workspace root"))
    }

    fn path(text: &str) -> WorkspacePath {
        WorkspacePath::parse(text).expect("workspace path")
    }

    async fn semantic_archive() -> Vec<u8> {
        let source = tempfile::tempdir().expect("source");
        let root = WorkspaceRoot::open(source.path())
            .await
            .expect("source root");
        let workspace = Workspace::new(root);
        for directory in [
            "entities",
            "nodes",
            "docs",
            "results",
            "canvases",
            "scenes",
            "media/imports",
            "media/outputs",
            ".agent",
            ".openflow/cache",
            ".openflow/tasks",
            ".openflow/sessions",
            ".openflow/attachments",
            ".openflow/journal",
            ".openflow/trash",
        ] {
            workspace
                .create_directory(&path(directory))
                .await
                .expect("project directory");
        }
        let manifest = ProjectManifest::create(
            ManifestDraft::new("Imported", CreativeDefaults::default()),
            ProjectId::new(),
            "2026-01-01T00:00:00Z",
            "0.1.0",
        )
        .expect("manifest");
        let manifest_path = path("openflow.toml");
        let gitignore_path = path(".gitignore");
        let canvas_path = path("canvases/main.json");
        workspace
            .write(
                &manifest_path,
                manifest.to_toml().as_bytes(),
                WriteMode::CreateNew,
            )
            .await
            .expect("manifest write");
        workspace
            .write(
                &gitignore_path,
                PROJECT_GITIGNORE.as_bytes(),
                WriteMode::CreateNew,
            )
            .await
            .expect("gitignore write");
        let canvas =
            CanvasDocumentV2::new("main".to_owned(), "Main".to_owned()).expect("canvas document");
        workspace
            .write(
                &canvas_path,
                &canvas.to_bytes().expect("canvas bytes"),
                WriteMode::CreateNew,
            )
            .await
            .expect("canvas write");
        workspace
            .init_repository(
                RepositoryInit::new().with_entries([manifest_path, gitignore_path, canvas_path]),
                &CancellationToken::new(),
            )
            .await
            .expect("repository");
        archive_directory(source.path()).await
    }

    async fn archive_directory(source: &std::path::Path) -> Vec<u8> {
        let output = tempfile::tempdir().expect("output");
        let root = WorkspaceRoot::open(output.path())
            .await
            .expect("output root");
        workspace(source)
            .await
            .export_project_archive(
                &root,
                &path("project.zip"),
                ExportOptions::new(),
                &CancellationToken::new(),
            )
            .await
            .expect("archive");
        fs::read(output.path().join("project.zip")).expect("archive bytes")
    }

    #[tokio::test]
    async fn publishes_a_semantic_project_archive() {
        let parent = tempfile::tempdir().expect("parent");
        let bytes = semantic_archive().await;
        let downloader = FakeDownloader::new(bytes);
        let parent_root = WorkspaceRoot::open(parent.path())
            .await
            .expect("parent root");
        let request =
            CloneProjectRequest::new("https://example.com/project.zip").with_name("Imported");
        let before = Instant::now();
        let summary = clone(
            &downloader,
            parent_root.clone(),
            &request,
            CancellationToken::new(),
        )
        .await
        .expect("cloned project");
        assert_eq!(downloader.calls.load(Ordering::SeqCst), 1);
        let deadline = downloader
            .deadline
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .expect("deadline");
        assert!(deadline > before);
        assert!(deadline <= before + CLONE_TIMEOUT + Duration::from_secs(1));
        assert!(summary.name().starts_with("Imported-"));
        assert_eq!(summary.directory(), parent_root.path().join(summary.name()));
        assert!(summary.directory().join("openflow.toml").is_file());
        assert!(summary.directory().join("canvases/main.json").is_file());
        assert!(summary.directory().join(".git").is_dir());
    }

    #[tokio::test]
    async fn rejects_an_archive_without_a_semantic_project() {
        let parent = tempfile::tempdir().expect("parent");
        let source = tempfile::tempdir().expect("source");
        fs::write(source.path().join("notes.txt"), b"hello").expect("notes");
        let bytes = archive_directory(source.path()).await;
        let downloader = FakeDownloader::new(bytes);
        let parent_root = WorkspaceRoot::open(parent.path())
            .await
            .expect("parent root");
        let request = CloneProjectRequest::new("https://example.com/project.zip");
        let error = clone(&downloader, parent_root, &request, CancellationToken::new())
            .await
            .expect_err("no semantic project");
        assert_eq!(error.code().as_str(), "project_model.unsupported_project");
        assert_eq!(
            fs::read_dir(parent.path()).expect("parent entries").count(),
            0
        );
    }

    #[tokio::test]
    async fn rejects_a_legacy_project_archive() {
        let parent = tempfile::tempdir().expect("parent");
        let source = tempfile::tempdir().expect("source");
        fs::create_dir_all(source.path().join("canvases")).expect("canvases");
        fs::write(
            source.path().join("canvases/Canvas.json"),
            br#"{"toonflowCanvas":true,"nodes":[],"edges":[]}"#,
        )
        .expect("legacy canvas");
        let bytes = archive_directory(source.path()).await;
        let downloader = FakeDownloader::new(bytes);
        let parent_root = WorkspaceRoot::open(parent.path())
            .await
            .expect("parent root");
        let request = CloneProjectRequest::new("https://example.com/project.zip");
        let error = clone(&downloader, parent_root, &request, CancellationToken::new())
            .await
            .expect_err("legacy project");
        assert_eq!(error.code().as_str(), "project_model.legacy_project");
    }

    #[tokio::test]
    async fn cancels_before_downloading() {
        let parent = tempfile::tempdir().expect("parent");
        let downloader = FakeDownloader::new(Vec::new());
        let parent_root = WorkspaceRoot::open(parent.path())
            .await
            .expect("parent root");
        let request = CloneProjectRequest::new("https://example.com/project.zip");
        let cancel = CancellationToken::new();
        cancel.cancel();
        let error = clone(&downloader, parent_root, &request, cancel)
            .await
            .expect_err("cancelled");
        assert_eq!(error.code().as_str(), "app.cancelled");
        assert_eq!(downloader.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn reports_download_failures() {
        let parent = tempfile::tempdir().expect("parent");
        let parent_root = WorkspaceRoot::open(parent.path())
            .await
            .expect("parent root");
        let request = CloneProjectRequest::new("https://example.com/project.zip");
        let error = clone(
            &ErrorDownloader,
            parent_root,
            &request,
            CancellationToken::new(),
        )
        .await
        .expect_err("download failed");
        assert_eq!(error.code().as_str(), "connectors.connection_failed");
    }

    #[tokio::test]
    async fn rejects_a_non_zip_download() {
        let parent = tempfile::tempdir().expect("parent");
        let downloader = FakeDownloader::new(b"not a zip".to_vec());
        let parent_root = WorkspaceRoot::open(parent.path())
            .await
            .expect("parent root");
        let request = CloneProjectRequest::new("https://example.com/project.zip");
        let error = clone(&downloader, parent_root, &request, CancellationToken::new())
            .await
            .expect_err("invalid archive");
        assert_eq!(error.code().as_str(), "workspace.invalid_archive");
        assert_eq!(
            fs::read_dir(parent.path()).expect("parent entries").count(),
            0
        );
    }

    #[test]
    fn requires_https_without_credentials() {
        validate_request(&CloneProjectRequest::new("https://example.com/project.zip"))
            .expect("valid");
        for url in [
            "http://example.com/project.zip",
            "https://user:secret@example.com/project.zip",
            "file:///project.zip",
        ] {
            assert_eq!(
                validate_request(&CloneProjectRequest::new(url))
                    .expect_err(url)
                    .code()
                    .as_str(),
                "app.invalid_url"
            );
        }
    }

    #[test]
    fn derives_a_name_from_the_download_url() {
        assert_eq!(
            name_from_url("https://example.com/files/Storyboard.zip?token=1#top"),
            "Storyboard"
        );
        assert_eq!(
            name_from_url("https://example.com/files/Storyboard.ZIP"),
            "Storyboard"
        );
        assert_eq!(name_from_url("https://example.com/"), "example.com");
    }
}
