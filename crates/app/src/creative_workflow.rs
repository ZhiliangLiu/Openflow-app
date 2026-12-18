use std::path::{Component, Path, PathBuf};

use chrono::{DateTime, Local};
use media::probe::{ConcatAudio, ConcatSegment, FfmpegRenderer, MediaProbeError};
use project_model::{CanvasSelectionPrompt, Diagnostic, FilmTimeline, SemanticSnapshot};
use types::CancellationToken;
use uuid::Uuid;
use workspace::{Workspace, WorkspaceError, WorkspacePath};

use crate::{AppError, AppHandle, app_error};

#[derive(Clone, Debug, Default)]
pub struct CreativeWorkflowService;

impl CreativeWorkflowService {
    pub fn compile_canvas_inline_prompt(
        prompt: &CanvasSelectionPrompt,
        snapshot: &SemanticSnapshot,
    ) -> Result<String, Diagnostic> {
        prompt.compile_agent_prompt(snapshot)
    }
}

pub fn sanitize_film_file_stem(project_name: &str) -> String {
    let mut stem = String::new();
    let mut pending_separator = false;
    for character in project_name.trim().chars() {
        if character.is_alphanumeric() || character == '_' || character == '-' {
            if pending_separator && !stem.is_empty() {
                stem.push('-');
            }
            pending_separator = false;
            stem.push(character);
        } else if !stem.is_empty() {
            pending_separator = true;
        }
    }
    let stem = stem.trim_matches(|character| character == '-' || character == '_');
    if stem.is_empty() {
        return "film".to_owned();
    }
    let bounded = stem.chars().take(80).collect::<String>();
    let bounded = bounded.trim_end_matches(|character| character == '-' || character == '_');
    if bounded.is_empty() {
        "film".to_owned()
    } else {
        bounded.to_owned()
    }
}

pub fn assemble_film_timestamp(now: DateTime<Local>) -> String {
    now.format("%Y%m%d-%H%M%S").to_string()
}

pub fn assemble_film_output_relative_path(project_name: &str, timestamp: &str) -> String {
    assemble_film_output_relative_path_with_suffix(project_name, timestamp, 1)
}

fn assemble_film_output_relative_path_with_suffix(
    project_name: &str,
    timestamp: &str,
    suffix: u32,
) -> String {
    let stem = sanitize_film_file_stem(project_name);
    if suffix <= 1 {
        format!("media/outputs/{stem}-{timestamp}.mp4")
    } else {
        format!("media/outputs/{stem}-{timestamp}-{suffix}.mp4")
    }
}

impl AppHandle {
    pub async fn render_assembled_film(
        &self,
        timeline: &FilmTimeline,
        cancel: &CancellationToken,
    ) -> Result<WorkspacePath, AppError> {
        let (workspace, root) = self.current_project()?;
        let project_name = self.semantic_snapshot()?.manifest().name().to_owned();
        let root_path = root.path().to_path_buf();
        let segments = assemble_concat_segments(&root_path, timeline)?;
        if segments.is_empty() {
            return Err(app_error("media.render_failed"));
        }
        let settings = self.settings().await.ok();
        let tools = crate::media_generation::resolve_ffmpeg_tools(
            settings.as_ref().map(crate::Settings::values),
        )
        .ok_or_else(|| app_error("media.capability_unavailable"))?;

        let outputs_directory = WorkspacePath::parse("media/outputs")?;
        match workspace.create_directory(&outputs_directory).await {
            Ok(()) => {}
            Err(WorkspaceError::AlreadyExists) => {}
            Err(error) => return Err(error.into()),
        }

        let timestamp = assemble_film_timestamp(Local::now());
        let batch = new_batch_id();
        let temp_relative = format!("media/outputs/.assemble-film-{batch}.tmp.mp4");
        let temp_workspace_path = WorkspacePath::parse(&temp_relative)?;
        let temp_path = validate_project_output_path(&root_path, Path::new(&temp_relative))?;
        let width = timeline.width;
        let height = timeline.height;
        let fps = timeline.fps;
        let clip_durations = timeline
            .clips
            .iter()
            .map(|clip| clip.duration_ms)
            .collect::<Vec<_>>();
        let render_cancel = cancel.clone();
        let rendered = self
            .on_runtime(async move {
                tokio::task::spawn_blocking(move || {
                    let renderer = FfmpegRenderer::new(tools.ffmpeg, tools.ffprobe);
                    let mut resolved = segments;
                    for (index, segment) in resolved.iter_mut().enumerate() {
                        if render_cancel.is_cancelled() {
                            return Err(app_error("app.cancelled"));
                        }
                        let duration = match clip_durations.get(index).copied().flatten() {
                            Some(duration) => duration,
                            None => renderer
                                .probe_duration_ms(&segment.visual_path)
                                .map_err(render_error)?,
                        };
                        segment.duration_ms = duration.max(100);
                    }
                    renderer
                        .render_assembled_film(
                            &resolved,
                            width,
                            height,
                            fps,
                            &temp_path,
                            &render_cancel,
                        )
                        .map_err(render_error)
                })
                .await
                .map_err(|_| app_error("media.render_failed"))?
            })
            .await;
        if let Err(error) = rendered {
            discard_render_temp(&workspace, &temp_relative).await;
            return Err(error);
        }
        let mut suffix = 1u32;
        loop {
            let final_relative =
                assemble_film_output_relative_path_with_suffix(&project_name, &timestamp, suffix);
            let final_workspace_path = match WorkspacePath::parse(&final_relative) {
                Ok(path) => path,
                Err(error) => {
                    discard_render_temp(&workspace, &temp_relative).await;
                    return Err(error.into());
                }
            };
            if let Err(error) =
                validate_project_output_path(&root_path, Path::new(&final_relative))
            {
                discard_render_temp(&workspace, &temp_relative).await;
                return Err(error);
            }
            match workspace
                .rename(&temp_workspace_path, &final_workspace_path)
                .await
            {
                Ok(()) => return Ok(final_workspace_path),
                Err(WorkspaceError::AlreadyExists) => {
                    let Some(next) = suffix.checked_add(1) else {
                        discard_render_temp(&workspace, &temp_relative).await;
                        return Err(app_error("media.render_failed"));
                    };
                    suffix = next;
                }
                Err(error) => {
                    discard_render_temp(&workspace, &temp_relative).await;
                    return Err(error.into());
                }
            }
        }
    }
}

fn new_batch_id() -> String {
    Uuid::new_v4()
        .simple()
        .to_string()
        .chars()
        .take(8)
        .collect()
}

fn assemble_concat_segments(
    root: &Path,
    timeline: &FilmTimeline,
) -> Result<Vec<ConcatSegment>, AppError> {
    let mut segments = Vec::with_capacity(timeline.clips.len());
    for clip in &timeline.clips {
        let visual_path = resolve_project_media_path(root, Path::new(&clip.visual_path))?;
        segments.push(ConcatSegment {
            visual_path,
            duration_ms: clip.duration_ms.unwrap_or(100).max(100),
            audio: ConcatAudio::Source,
        });
    }
    Ok(segments)
}

async fn discard_render_temp(workspace: &Workspace, relative: &str) {
    let Ok(path) = WorkspacePath::parse(relative) else {
        logging::warn!(
            state = "degraded",
            "app.assemble_film_temporary_path_is_invalid"
        );
        return;
    };
    match workspace.prepare_deletion(&path, false).await {
        Ok(target) => {
            if let Err(error) = workspace.remove(target.confirmed_by_user()).await {
                logging::warn!(
                    state = "degraded",
                    reason = ?error,
                    "app.assemble_film_temporary_cleanup_failed"
                );
            }
        }
        Err(WorkspaceError::NotFound) => {}
        Err(error) => {
            logging::warn!(
                state = "degraded",
                reason = ?error,
                "app.assemble_film_temporary_inspection_failed"
            );
        }
    }
}

fn render_error(error: MediaProbeError) -> AppError {
    match error {
        MediaProbeError::Cancelled => app_error("app.cancelled"),
        MediaProbeError::TimedOut => app_error("media.render_failed"),
        MediaProbeError::ToolUnavailable(_) => app_error("media.capability_unavailable"),
        MediaProbeError::IoFailure(_) | MediaProbeError::CommandFailed { .. } => {
            app_error("media.render_failed")
        }
        _ => app_error("media.render_failed"),
    }
}

fn resolve_project_media_path(root: &Path, candidate: &Path) -> Result<PathBuf, AppError> {
    let canonical_root =
        std::fs::canonicalize(root).map_err(|_| app_error("media.render_failed"))?;
    let relative = project_relative_path(root, &canonical_root, candidate)?;
    let mut current = canonical_root.clone();
    let mut has_segment = false;
    for component in relative.components() {
        match component {
            Component::Normal(segment) => {
                has_segment = true;
                current.push(segment);
                let metadata = std::fs::symlink_metadata(&current)
                    .map_err(|_| app_error("media.render_failed"))?;
                if metadata.file_type().is_symlink() {
                    return Err(app_error("media.render_failed"));
                }
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(app_error("media.render_failed"));
            }
        }
    }
    if !has_segment {
        return Err(app_error("media.render_failed"));
    }
    let canonical_target =
        std::fs::canonicalize(&current).map_err(|_| app_error("media.render_failed"))?;
    if !canonical_target.starts_with(&canonical_root) || canonical_target == canonical_root {
        return Err(app_error("media.render_failed"));
    }
    let metadata = std::fs::symlink_metadata(&canonical_target)
        .map_err(|_| app_error("media.render_failed"))?;
    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
        return Err(app_error("media.render_failed"));
    }
    Ok(canonical_target)
}

fn validate_project_output_path(root: &Path, relative: &Path) -> Result<PathBuf, AppError> {
    if relative.is_absolute() {
        return Err(app_error("media.render_failed"));
    }
    let canonical_root =
        std::fs::canonicalize(root).map_err(|_| app_error("media.render_failed"))?;
    let Some(file_name) = relative.file_name() else {
        return Err(app_error("media.render_failed"));
    };
    let parent = relative.parent().unwrap_or_else(|| Path::new(""));
    let mut current = canonical_root.clone();
    for component in parent.components() {
        match component {
            Component::Normal(segment) => {
                current.push(segment);
                let metadata = std::fs::symlink_metadata(&current)
                    .map_err(|_| app_error("media.render_failed"))?;
                if metadata.file_type().is_symlink() || !metadata.file_type().is_dir() {
                    return Err(app_error("media.render_failed"));
                }
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(app_error("media.render_failed"));
            }
        }
    }
    let canonical_parent =
        std::fs::canonicalize(&current).map_err(|_| app_error("media.render_failed"))?;
    if !canonical_parent.starts_with(&canonical_root) {
        return Err(app_error("media.render_failed"));
    }
    let target = canonical_parent.join(file_name);
    match std::fs::symlink_metadata(&target) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
                return Err(app_error("media.render_failed"));
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err(app_error("media.render_failed")),
    }
    Ok(target)
}

fn project_relative_path<'a>(
    root: &Path,
    canonical_root: &Path,
    candidate: &'a Path,
) -> Result<&'a Path, AppError> {
    if candidate
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(app_error("media.render_failed"));
    }
    if candidate.is_absolute() {
        candidate
            .strip_prefix(canonical_root)
            .or_else(|_| candidate.strip_prefix(root))
            .map_err(|_| app_error("media.render_failed"))
    } else {
        Ok(candidate)
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone as _;
    use project_model::{FilmClip, SemanticSnapshot};

    use super::*;

    #[test]
    fn film_output_name_sanitizes_project_names_and_formats_timestamps() {
        assert_eq!(
            sanitize_film_file_stem("  Night / Courier: Part 2  "),
            "Night-Courier-Part-2"
        );
        assert_eq!(sanitize_film_file_stem("..."), "film");
        assert_eq!(sanitize_film_file_stem("___"), "film");
        assert_eq!(sanitize_film_file_stem("My_Film-01"), "My_Film-01");
        assert_eq!(sanitize_film_file_stem("雨夜 / 客栈"), "雨夜-客栈");

        let now = Local
            .with_ymd_and_hms(2026, 3, 4, 5, 6, 7)
            .single()
            .expect("local timestamp");
        assert_eq!(assemble_film_timestamp(now), "20260304-050607");
        assert_eq!(
            assemble_film_output_relative_path("Night / Courier", "20260304-050607"),
            "media/outputs/Night-Courier-20260304-050607.mp4"
        );
        assert_eq!(
            assemble_film_output_relative_path("", "20260304-050607"),
            "media/outputs/film-20260304-050607.mp4"
        );
        assert_eq!(
            assemble_film_output_relative_path_with_suffix(
                "Night / Courier",
                "20260304-050607",
                2
            ),
            "media/outputs/Night-Courier-20260304-050607-2.mp4"
        );
    }

    #[test]
    fn render_destination_is_under_media_outputs() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path();
        std::fs::create_dir_all(root.join("media/outputs")).expect("outputs directory");
        let relative = assemble_film_output_relative_path("My Project", "20260102-030405");
        assert!(relative.starts_with("media/outputs/"));
        let workspace_path = WorkspacePath::parse(&relative).expect("workspace path");
        assert!(workspace_path.as_str().starts_with("media/outputs/"));
        assert!(validate_project_output_path(root, Path::new(&relative)).is_ok());
        assert!(validate_project_output_path(root, Path::new("../outside.mp4")).is_err());
    }

    #[test]
    fn assemble_segments_resolve_adopted_video_clips() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path();
        std::fs::write(root.join("clip.mp4"), b"clip").expect("clip");
        let timeline = FilmTimeline {
            fps: 24,
            width: 1920,
            height: 1080,
            clips: vec![FilmClip {
                order: 0,
                node_id: "shot_01".into(),
                title: "Shot".into(),
                visual_path: "clip.mp4".into(),
                duration_ms: Some(3000),
            }],
            missing_video: Vec::new(),
            total_duration_ms: 3000,
        };
        let segments = assemble_concat_segments(root, &timeline).expect("segments");
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].duration_ms, 3000);
        assert_eq!(segments[0].audio, ConcatAudio::Source);

        let traversal = FilmTimeline {
            fps: timeline.fps,
            width: timeline.width,
            height: timeline.height,
            clips: vec![FilmClip {
                order: timeline.clips[0].order,
                node_id: timeline.clips[0].node_id.clone(),
                title: timeline.clips[0].title.clone(),
                visual_path: "../outside.mp4".into(),
                duration_ms: timeline.clips[0].duration_ms,
            }],
            missing_video: Vec::new(),
            total_duration_ms: timeline.total_duration_ms,
        };
        assert!(assemble_concat_segments(root, &traversal).is_err());
    }

    #[test]
    fn inline_prompt_compiles_against_the_snapshot() {
        let prompt = CanvasSelectionPrompt {
            selected_nodes: vec!["shot_01".into()],
            instruction: "Add rain".into(),
            respect_locked_nodes: true,
        };
        let compiled = CreativeWorkflowService::compile_canvas_inline_prompt(
            &prompt,
            &SemanticSnapshot::empty(),
        )
        .expect("compiled prompt");
        assert!(compiled.contains("@{shot_01}"));
    }
}
