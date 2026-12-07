use std::time::{Duration, Instant};

use connectors::DownloadLimits;
use types::CancellationToken;
use workspace::{WriteMode, WriteOptions};

use super::attachment_store::sha256_hex;
use super::project_clone::FileDownloader;
use crate::*;

const MAX_IMAGE_BYTES: usize = 20 * 1024 * 1024;
const MAX_IMAGE_URL_BYTES: usize = 16_384;
const IMAGE_TIMEOUT: Duration = Duration::from_secs(30);
const IMAGE_DIRECTORY: &str = "assets/chatImages";
const IMAGE_ACCEPT: &str = "image/avif,image/webp,image/png,image/jpeg,image/gif,image/bmp";
const IMAGE_FORMATS: [(&str, &str); 6] = [
    ("image/png", "png"),
    ("image/jpeg", "jpg"),
    ("image/webp", "webp"),
    ("image/gif", "gif"),
    ("image/avif", "avif"),
    ("image/bmp", "bmp"),
];

pub(crate) async fn import(
    workspace: &Workspace,
    downloader: &dyn FileDownloader,
    url: &str,
) -> Result<ImportedImage, AppError> {
    super::url_opener::validate_http_url_limited(url, MAX_IMAGE_URL_BYTES)?;
    let key = url.split('#').next().unwrap_or(url);
    let hash = sha256_hex(key.as_bytes());
    for (mime_type, extension) in IMAGE_FORMATS {
        let path = image_path(&hash, extension)?;
        let info = match workspace.stat(&path).await {
            Ok(info) => info,
            Err(WorkspaceError::NotFound) => None,
            Err(error) => return Err(error.into()),
        };
        let Some(info) = info else {
            continue;
        };
        if info.entry_type() != EntryType::File
            || info.size() == 0
            || info.size() > MAX_IMAGE_BYTES as u64
        {
            continue;
        }
        return Ok(ImportedImage {
            path,
            size: info.size(),
            mime_type: mime_type.to_owned(),
        });
    }
    let limits = DownloadLimits::new(MAX_IMAGE_BYTES)?.with_accept(IMAGE_ACCEPT)?;
    let deadline = Instant::now() + IMAGE_TIMEOUT;
    let cancel = CancellationToken::new();
    let file = downloader
        .download(url, limits, deadline, cancel.clone())
        .await
        .map_err(AppError::from)?;
    let (mime_type, extension) = detect_format(&file.bytes)?;
    let path = image_path(&hash, extension)?;
    workspace.create_directory(&image_directory()?).await?;
    workspace
        .write_with_options(
            &path,
            &file.bytes,
            WriteMode::Overwrite { expected: None },
            WriteOptions::default().with_cancel(cancel),
        )
        .await?;
    Ok(ImportedImage {
        path,
        size: file.bytes.len() as u64,
        mime_type: mime_type.to_owned(),
    })
}

fn image_directory() -> Result<WorkspacePath, AppError> {
    WorkspacePath::parse(IMAGE_DIRECTORY).map_err(AppError::from)
}

fn image_path(hash: &str, extension: &str) -> Result<WorkspacePath, AppError> {
    WorkspacePath::parse(&format!("{IMAGE_DIRECTORY}/{hash}.{extension}")).map_err(AppError::from)
}

fn detect_format(bytes: &[u8]) -> Result<(&'static str, &'static str), AppError> {
    if is_png(bytes) {
        return Ok(("image/png", "png"));
    }
    if bytes.len() >= 4 && bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Ok(("image/jpeg", "jpg"));
    }
    if is_gif(bytes) {
        return Ok(("image/gif", "gif"));
    }
    if is_webp(bytes) {
        return Ok(("image/webp", "webp"));
    }
    if bytes.len() >= 26 && bytes.starts_with(b"BM") {
        return Ok(("image/bmp", "bmp"));
    }
    if is_avif(bytes) {
        return Ok(("image/avif", "avif"));
    }
    Err(app_error("app.invalid_chat_image"))
}

fn is_png(bytes: &[u8]) -> bool {
    bytes.len() >= 24
        && bytes.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10])
        && bytes.get(12..16).is_some_and(|marker| marker == b"IHDR")
}

fn is_gif(bytes: &[u8]) -> bool {
    bytes.len() >= 13 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"))
}

fn is_webp(bytes: &[u8]) -> bool {
    bytes.len() >= 16
        && bytes.starts_with(b"RIFF")
        && bytes.get(8..12).is_some_and(|marker| marker == b"WEBP")
        && bytes
            .get(12..16)
            .is_some_and(|marker| matches!(marker, b"VP8 " | b"VP8L" | b"VP8X"))
}

fn is_avif(bytes: &[u8]) -> bool {
    if bytes.len() < 16 || !bytes.get(4..8).is_some_and(|marker| marker == b"ftyp") {
        return false;
    }
    let Some(length) = bytes.get(0..4) else {
        return false;
    };
    let end = u32::from_be_bytes(<[u8; 4]>::try_from(length).unwrap_or([0; 4])) as usize;
    if end < 16 || end > bytes.len() {
        return false;
    }
    let mut offset = 8;
    while offset + 4 <= end {
        if bytes
            .get(offset..offset + 4)
            .is_some_and(|marker| marker == b"avif" || marker == b"avis")
        {
            return true;
        }
        offset += 4;
    }
    false
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use connectors::ConnectorError;

    use super::*;
    use crate::adapters::project_clone::Downloaded;

    struct FakeDownloader {
        bytes: Vec<u8>,
        calls: AtomicUsize,
        deadline: Mutex<Option<Instant>>,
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

    struct FailingDownloader {
        calls: AtomicUsize,
    }

    impl FailingDownloader {
        fn new() -> Self {
            Self {
                calls: AtomicUsize::new(0),
            }
        }
    }

    impl FileDownloader for FailingDownloader {
        fn download<'a>(
            &'a self,
            _url: &'a str,
            _limits: DownloadLimits,
            _deadline: Instant,
            _cancel: CancellationToken,
        ) -> PortFuture<'a, Result<Downloaded, ConnectorError>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move { Err(ConnectorError::connection_failed()) })
        }
    }

    async fn workspace(root: &std::path::Path) -> Workspace {
        Workspace::new(WorkspaceRoot::open(root).await.expect("workspace root"))
    }

    fn png() -> Vec<u8> {
        let mut bytes = vec![0u8; 33];
        bytes[..8].copy_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
        bytes[12..16].copy_from_slice(b"IHDR");
        bytes
    }

    #[tokio::test]
    async fn downloads_and_caches_by_url_hash() {
        let root = tempfile::tempdir().expect("root");
        let workspace = workspace(root.path()).await;
        let downloader = FakeDownloader::new(png());
        let url = "https://example.com/chat/image.png";
        let before = Instant::now();
        let image = import(&workspace, &downloader, url)
            .await
            .expect("imported image");
        let deadline = downloader
            .deadline
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .expect("deadline");
        assert!(deadline > before);
        assert!(deadline <= before + IMAGE_TIMEOUT + Duration::from_secs(1));
        assert_eq!(image.mime_type(), "image/png");
        assert_eq!(image.size(), 33);
        assert_eq!(
            image.path().as_str(),
            format!("assets/chatImages/{}.png", sha256_hex(url.as_bytes()))
        );
        assert_eq!(
            fs::read(root.path().join(image.path().as_str())).expect("cached bytes"),
            png()
        );
        assert_eq!(downloader.calls.load(Ordering::SeqCst), 1);

        let failing = FailingDownloader::new();
        let cached = import(&workspace, &failing, url)
            .await
            .expect("cached image");
        assert_eq!(cached.path(), image.path());
        assert_eq!(failing.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn rejects_svg_and_unknown_formats() {
        let root = tempfile::tempdir().expect("root");
        let workspace = workspace(root.path()).await;
        for bytes in [
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>".to_vec(),
            b"<html><body>login</body></html>".to_vec(),
        ] {
            let downloader = FakeDownloader::new(bytes);
            let error = import(&workspace, &downloader, "https://example.com/chat/invalid")
                .await
                .expect_err("unsupported image");
            assert_eq!(error.code().as_str(), "app.invalid_chat_image");
            assert_eq!(downloader.calls.load(Ordering::SeqCst), 1);
        }
        assert!(!root.path().join(IMAGE_DIRECTORY).exists());
    }

    #[tokio::test]
    async fn rejects_non_http_urls_before_downloading() {
        let root = tempfile::tempdir().expect("root");
        let workspace = workspace(root.path()).await;
        let downloader = FakeDownloader::new(png());
        let error = import(&workspace, &downloader, "file:///etc/passwd")
            .await
            .expect_err("invalid url");
        assert_eq!(error.code().as_str(), "app.invalid_url");
        assert_eq!(downloader.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn ignores_oversized_and_empty_cache_files() {
        let root = tempfile::tempdir().expect("root");
        let workspace = workspace(root.path()).await;
        let url = "https://example.com/chat/empty.png";
        let path = root.path().join(format!(
            "assets/chatImages/{}.png",
            sha256_hex(url.as_bytes())
        ));
        fs::create_dir_all(path.parent().expect("cache directory")).expect("cache directory");
        fs::write(&path, []).expect("empty cache");
        let downloader = FakeDownloader::new(png());
        let image = import(&workspace, &downloader, url)
            .await
            .expect("downloaded image");
        assert_eq!(downloader.calls.load(Ordering::SeqCst), 1);
        assert_eq!(image.size(), 33);
        assert_eq!(fs::read(path).expect("repaired bytes"), png());
    }

    #[test]
    fn hashes_match_sha256_test_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"https://example.com/cached.png"),
            "c386b5f916061228251c198ee13542366b8d234222c94e0957f76f8380f08265"
        );
    }

    #[test]
    fn detects_supported_magic_bytes() {
        assert_eq!(detect_format(&png()).expect("png").0, "image/png");
        assert_eq!(
            detect_format(&[0xFF, 0xD8, 0xFF, 0xE0]).expect("jpeg").0,
            "image/jpeg"
        );
        assert_eq!(
            detect_format(b"GIF89a0000000000").expect("gif").0,
            "image/gif"
        );
        let mut webp = b"RIFF0000WEBPVP8 ".to_vec();
        webp.extend_from_slice(&[0u8; 4]);
        assert_eq!(detect_format(&webp).expect("webp").0, "image/webp");
        let mut bmp = b"BM".to_vec();
        bmp.extend_from_slice(&[0u8; 24]);
        assert_eq!(detect_format(&bmp).expect("bmp").0, "image/bmp");
        let mut avif = b"0000ftypavif0000".to_vec();
        avif[..4].copy_from_slice(&16u32.to_be_bytes());
        assert_eq!(detect_format(&avif).expect("avif").0, "image/avif");
    }
}
