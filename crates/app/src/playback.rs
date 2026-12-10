use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use types::CancellationToken;

use crate::*;

pub use media::playback::{
    AudioMetadata, BgraFrame, ExtractionId, ExtractionRequest, ExtractionResult,
    FakePlaybackBackend, FrameStep, OpenRequest, PixelSize, PlaybackArbiter, PlaybackBackend,
    PlaybackError, PlaybackEvent, PlaybackEventSink, PlaybackMetadata, PlaybackRate,
    PlaybackSnapshot, PlaybackStatus, PlaybackWork, SeekMode, SessionId, VideoMetadata,
    VideoPixels, native_backend,
};

const PLAYBACK_CACHE_DIRECTORY: &str = "playback";
const PLAYBACK_CACHE_SCHEMA: &str = "v1";
pub const PLAYBACK_DISK_CACHE_BUDGET: u64 = 128 << 20;
const CACHE_KEY_MAX_BYTES: usize = 128;
const CACHE_FILE_SUFFIX: &str = ".bin";

impl AppHandle {
    pub async fn open_asset_external(&self, path: &AssetPath) -> Result<(), AppError> {
        let source = self.asset_file_source(path).await?;
        self.open_media_path(source.absolute_path().to_path_buf())
            .await
    }

    pub async fn open_project_external(&self, path: &WorkspacePath) -> Result<(), AppError> {
        let source = self.project_file_source(path).await?;
        self.open_media_path(source.absolute_path().to_path_buf())
            .await
    }

    pub async fn open_media_path(&self, path: PathBuf) -> Result<(), AppError> {
        validated_media_file(&path)?;
        let port = self.0.ports.file_manager().cloned();
        let manager = port.ok_or_else(|| app_error("app.port_unavailable"))?;
        manager.open(path).await
    }

    pub fn playback_cache_directory(&self) -> Result<PathBuf, AppError> {
        let state = self.state();
        let project = state.project()?;
        Ok(self
            .storage_paths()
            .data()
            .join(PLAYBACK_CACHE_DIRECTORY)
            .join(project.id.to_string())
            .join(PLAYBACK_CACHE_SCHEMA))
    }

    pub async fn playback_cache_read(&self, key: &str) -> Result<Option<Vec<u8>>, AppError> {
        let file = cache_file_name(key)?;
        let handle = self.clone();
        self.on_runtime(async move {
            let directory = handle.playback_cache_directory()?;
            let root = workspace::WorkspaceRoot::open_or_create(&directory).await?;
            let workspace = workspace::Workspace::new(root);
            let path = WorkspacePath::parse(&file)?;
            match workspace.read(&path, &CancellationToken::new()).await {
                Ok(content) => Ok(Some(content.into_parts().0)),
                Err(workspace::WorkspaceError::NotFound) => Ok(None),
                Err(error) => Err(error.into()),
            }
        })
        .await
    }

    pub async fn playback_cache_write(&self, key: &str, bytes: &[u8]) -> Result<(), AppError> {
        let file = cache_file_name(key)?;
        let bytes = bytes.to_vec();
        let handle = self.clone();
        self.on_runtime(async move {
            let directory = handle.playback_cache_directory()?;
            let root = workspace::WorkspaceRoot::open_or_create(&directory).await?;
            let workspace = workspace::Workspace::new(root);
            let path = WorkspacePath::parse(&file)?;
            let mode = workspace::WriteMode::Overwrite { expected: None };
            workspace.write(&path, &bytes, mode).await?;
            Ok(())
        })
        .await
    }

    pub async fn playback_cache_evict(&self, budget: u64) -> Result<usize, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.playback_cache_evict_in_runtime(budget).await })
            .await
    }

    async fn playback_cache_evict_in_runtime(&self, budget: u64) -> Result<usize, AppError> {
        let directory = self.playback_cache_directory()?;
        let mut entries = Vec::new();
        let mut reader = match tokio::fs::read_dir(&directory).await {
            Ok(reader) => reader,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(error) => {
                return Err(AppError::builder(ErrorCode::from_static("app.io"))
                    .source(error)
                    .build());
            }
        };
        while let Some(entry) = reader.next_entry().await.map_err(|error| {
            AppError::builder(ErrorCode::from_static("app.io"))
                .source(error)
                .build()
        })? {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.ends_with(CACHE_FILE_SUFFIX) {
                continue;
            }
            let Ok(metadata) = entry.metadata().await else {
                continue;
            };
            if !metadata.is_file() {
                continue;
            }
            let modified = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|duration| duration.as_millis() as u64)
                .unwrap_or_default();
            entries.push((name, metadata.len(), modified));
        }
        let stale = cache_evictions(&entries, budget);
        let mut removed = 0;
        for name in stale {
            let path = directory.join(name);
            if tokio::fs::remove_file(&path).await.is_ok() {
                removed += 1;
            }
        }
        Ok(removed)
    }
}

fn cache_file_name(key: &str) -> Result<String, AppError> {
    let valid = !key.is_empty()
        && key.len() <= CACHE_KEY_MAX_BYTES
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
    if !valid {
        return Err(app_error("app.invalid_path"));
    }
    Ok(format!("{key}{CACHE_FILE_SUFFIX}"))
}

fn cache_evictions(entries: &[(String, u64, u64)], budget: u64) -> Vec<String> {
    let mut ordered = entries.to_vec();
    ordered.sort_by_key(|(_, _, modified)| *modified);
    let mut total: u64 = ordered.iter().map(|(_, size, _)| *size).sum();
    let mut stale = Vec::new();
    for (name, size, _) in ordered {
        if total <= budget {
            break;
        }
        total = total.saturating_sub(size);
        stale.push(name);
    }
    stale
}

fn validated_media_file(path: &Path) -> Result<(), AppError> {
    let metadata = std::fs::metadata(path).map_err(|_| app_error("app.not_found"))?;
    if !metadata.is_file() {
        return Err(app_error("app.invalid_path"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_keys_reject_traversal_and_extra_paths() {
        assert_eq!(
            cache_file_name("poster-abc_123").expect("key"),
            "poster-abc_123.bin"
        );
        for key in ["", "../escape", "a/b", "a\\b", "key.bin", "ünïcode"] {
            assert_eq!(
                cache_file_name(key).expect_err(key).code().as_str(),
                "app.invalid_path"
            );
        }
    }

    #[test]
    fn cache_eviction_removes_oldest_entries_until_under_budget() {
        let entries = vec![
            ("new".to_owned(), 40, 3),
            ("old".to_owned(), 40, 1),
            ("middle".to_owned(), 40, 2),
        ];
        assert_eq!(cache_evictions(&entries, 120), Vec::<String>::new());
        assert_eq!(cache_evictions(&entries, 80), vec!["old".to_owned()]);
        assert_eq!(
            cache_evictions(&entries, 40),
            vec!["old".to_owned(), "middle".to_owned()]
        );
        assert_eq!(
            cache_evictions(&entries, 0),
            vec!["old".to_owned(), "middle".to_owned(), "new".to_owned()]
        );
    }

    #[test]
    fn accepts_existing_regular_files_only() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let file = directory.path().join("clip.webm");
        std::fs::write(&file, b"fixture").expect("fixture file");
        validated_media_file(&file).expect("regular file");
        assert_eq!(
            validated_media_file(directory.path())
                .expect_err("directory")
                .code()
                .as_str(),
            "app.invalid_path"
        );
        assert_eq!(
            validated_media_file(&directory.path().join("absent.webm"))
                .expect_err("missing")
                .code()
                .as_str(),
            "app.not_found"
        );
    }
}
