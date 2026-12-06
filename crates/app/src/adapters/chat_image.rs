use std::time::{Duration, Instant};

use connectors::DownloadLimits;
use types::CancellationToken;
use workspace::{WriteMode, WriteOptions};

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

fn sha256_hex(bytes: &[u8]) -> String {
    const INITIAL: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    const ROUND: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut state = INITIAL;
    let bit_length = (bytes.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(bytes.len() + 72);
    padded.extend_from_slice(bytes);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_length.to_be_bytes());
    for chunk in padded.as_chunks::<64>().0 {
        let mut words = [0u32; 64];
        for (word, quad) in words.iter_mut().take(16).zip(chunk.as_chunks::<4>().0) {
            *word = u32::from_be_bytes(*quad);
        }
        for index in 16..64 {
            let first = words[index - 15];
            let second = words[index - 2];
            let small_zero = first.rotate_right(7) ^ first.rotate_right(18) ^ (first >> 3);
            let small_one = second.rotate_right(17) ^ second.rotate_right(19) ^ (second >> 10);
            words[index] = words[index - 16]
                .wrapping_add(small_zero)
                .wrapping_add(words[index - 7])
                .wrapping_add(small_one);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for index in 0..64 {
            let big_one = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choose = (e & f) ^ (!e & g);
            let first = h
                .wrapping_add(big_one)
                .wrapping_add(choose)
                .wrapping_add(ROUND[index])
                .wrapping_add(words[index]);
            let big_zero = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            let second = big_zero.wrapping_add(majority);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(first);
            d = c;
            c = b;
            b = a;
            a = first.wrapping_add(second);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }
    state.iter().map(|word| format!("{word:08x}")).collect()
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
