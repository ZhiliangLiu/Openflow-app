use std::time::{Duration, Instant};

use connectors::{ConnectorError, DownloadLimits, RequestContext, WebClient};
use types::CancellationToken;
use workspace::{ArchiveLimits, StagedProject};

use crate::*;

const MAX_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 20_000;
const MAX_CANVAS_BYTES: u64 = 20 * 1024 * 1024;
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
    match has_canvas(staged.workspace(), &cancel).await {
        Ok(true) => {}
        Ok(false) => {
            discard(staged).await;
            return Err(app_error("app.invalid_project_archive"));
        }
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

async fn has_canvas(workspace: &Workspace, cancel: &CancellationToken) -> Result<bool, AppError> {
    let mut pending = vec![WorkspacePath::parse("").map_err(AppError::from)?];
    while let Some(directory) = pending.pop() {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        for entry in workspace.list(&directory).await? {
            let path = entry.path();
            if has_assets_segment(path) {
                continue;
            }
            if entry.entry_type() == EntryType::Directory {
                pending.push(path.clone());
                continue;
            }
            if !is_canvas_candidate(path) {
                continue;
            }
            let Some(info) = workspace.stat(path).await? else {
                continue;
            };
            if info.entry_type() != EntryType::File || info.size() > MAX_CANVAS_BYTES {
                continue;
            }
            let content = workspace
                .read_limited(path, MAX_CANVAS_BYTES, cancel)
                .await?;
            let (bytes, _) = content.into_parts();
            let parsed = tokio::task::spawn_blocking(move || CanvasDocument::parse(&bytes)).await;
            if parsed.map_err(join_error)?.is_ok() {
                return Ok(true);
            }
        }
    }
    Ok(false)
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

fn has_assets_segment(path: &WorkspacePath) -> bool {
    path.as_str()
        .split('/')
        .any(|segment| segment.eq_ignore_ascii_case("assets"))
}

fn is_canvas_candidate(path: &WorkspacePath) -> bool {
    path.as_str().to_ascii_lowercase().ends_with(".json")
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

    use workspace::ExportOptions;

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

    async fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let source = tempfile::tempdir().expect("source");
        for (name, bytes) in entries {
            let path = source.path().join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("fixture directory");
            }
            fs::write(path, bytes).expect("fixture");
        }
        let output = tempfile::tempdir().expect("output");
        let root = WorkspaceRoot::open(output.path())
            .await
            .expect("output root");
        workspace(source.path())
            .await
            .export_project_archive(
                &root,
                &WorkspacePath::parse("project.zip").expect("archive name"),
                ExportOptions::new(),
                &CancellationToken::new(),
            )
            .await
            .expect("archive");
        fs::read(output.path().join("project.zip")).expect("archive bytes")
    }

    fn canvas() -> Vec<u8> {
        CanvasDocument::new().to_bytes().expect("canvas bytes")
    }

    #[tokio::test]
    async fn publishes_a_project_archive_with_a_canvas() {
        let parent = tempfile::tempdir().expect("parent");
        let bytes = archive(&[("Canvas.json", &canvas())]).await;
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
        assert!(summary.directory().join("Canvas.json").is_file());
    }

    #[tokio::test]
    async fn rejects_an_archive_without_a_canvas() {
        let parent = tempfile::tempdir().expect("parent");
        let bytes = archive(&[("notes.txt", b"hello")]).await;
        let downloader = FakeDownloader::new(bytes);
        let parent_root = WorkspaceRoot::open(parent.path())
            .await
            .expect("parent root");
        let request = CloneProjectRequest::new("https://example.com/project.zip");
        let error = clone(&downloader, parent_root, &request, CancellationToken::new())
            .await
            .expect_err("no canvas");
        assert_eq!(error.code().as_str(), "app.invalid_project_archive");
        assert_eq!(
            fs::read_dir(parent.path()).expect("parent entries").count(),
            0
        );
    }

    #[tokio::test]
    async fn ignores_canvases_inside_assets_and_malformed_json() {
        let parent = tempfile::tempdir().expect("parent");
        let bytes = archive(&[
            ("Assets/Canvas.json", &canvas()),
            ("broken.json", b"not json"),
        ])
        .await;
        let downloader = FakeDownloader::new(bytes);
        let parent_root = WorkspaceRoot::open(parent.path())
            .await
            .expect("parent root");
        let request = CloneProjectRequest::new("https://example.com/project.zip");
        let error = clone(&downloader, parent_root, &request, CancellationToken::new())
            .await
            .expect_err("no valid canvas");
        assert_eq!(error.code().as_str(), "app.invalid_project_archive");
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
