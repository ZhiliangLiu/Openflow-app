use std::path::{Path, PathBuf};

use crate::*;

pub use media::playback::{
    AudioMetadata, ExtractionId, ExtractionRequest, ExtractionResult, FakePlaybackBackend,
    FrameStep, OpenRequest, PixelSize, PlaybackArbiter, PlaybackBackend, PlaybackError,
    PlaybackEvent, PlaybackEventSink, PlaybackMetadata, PlaybackRate, PlaybackSnapshot,
    PlaybackStatus, PlaybackWork, SeekMode, SessionId, VideoMetadata, VideoPixels, native_backend,
};

const PLAYBACK_CACHE_DIRECTORY: &str = "playback";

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
            .join(project.id.to_string()))
    }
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
