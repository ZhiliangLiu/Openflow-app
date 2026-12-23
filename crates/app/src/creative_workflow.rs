use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local};
use media::probe::{
    AssembledFilmProfile, ConcatAudio, ConcatSegment, FfmpegRenderer, MediaProbeError,
};
use project_model::{CanvasSelectionPrompt, Diagnostic, FilmTimeline, SemanticSnapshot};
use types::CancellationToken;
use uuid::Uuid;
use workspace::{Workspace, WorkspaceError, WorkspacePath, WorkspaceRoot, WriteMode};

use crate::{AppError, AppHandle, ErrorCode, app_error};

const FILM_PREVIEW_PROFILE_VERSION: u32 = 2;
const FILM_PREVIEW_CACHE_KEEP: usize = 3;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FilmPreviewFile {
    pub path: PathBuf,
    pub clip_starts_ms: Vec<u64>,
    pub total_ms: u64,
}

impl FilmPreviewFile {
    pub fn new(path: impl Into<PathBuf>, clip_starts_ms: Vec<u64>, total_ms: u64) -> Self {
        Self {
            path: path.into(),
            clip_starts_ms,
            total_ms,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FilmPreviewClipFingerprint {
    visual_path: String,
    size_bytes: u64,
    modified_seconds: u64,
    modified_nanos: u32,
    duration_ms: Option<u64>,
    trim_start_ms: u64,
    trim_end_ms: Option<u64>,
}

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
    assemble_film_output_relative_path_with_suffix(project_name, timestamp, 1, "mp4")
}

fn assemble_film_output_relative_path_with_suffix(
    project_name: &str,
    timestamp: &str,
    suffix: u32,
    extension: &str,
) -> String {
    let stem = sanitize_film_file_stem(project_name);
    if suffix <= 1 {
        format!("media/outputs/{stem}-{timestamp}.{extension}")
    } else {
        format!("media/outputs/{stem}-{timestamp}-{suffix}.{extension}")
    }
}

const STORYBOARD_COLUMN_COUNT: usize = 11;
const SOUND_LABELS: [&str; 10] = [
    "音效", "声效", "音乐", "配乐", "环境", "bgm", "sfx", "sound", "music", "ambien",
];
const NO_DIALOGUE: [&str; 4] = ["无", "无台词", "无对白", "none"];
const SIGN_CUES: [&str; 5] = ["reading", "reads", "labeled", "写着", "印着"];
const QUOTE_PAIRS: [(char, char); 4] = [('"', '"'), ('“', '”'), ('「', '」'), ('『', '』')];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct DialogueBeat {
    duration_ms: Option<u64>,
    lines: Vec<String>,
}

pub fn build_srt_from_timeline_and_storyboard<'a>(
    timeline: &FilmTimeline,
    documents: &[&str],
    prompt_for_node: impl Fn(&str) -> Option<&'a str>,
) -> String {
    let mut storyboards = documents
        .iter()
        .map(|document| storyboard_beats(document))
        .collect::<Vec<_>>();
    storyboards.sort_by_key(|beats| {
        std::cmp::Reverse(
            timeline
                .clips
                .iter()
                .filter(|clip| beats.contains_key(&clip.node_id))
                .count(),
        )
    });
    let mut film_start = 0u64;
    let mut cues = Vec::new();
    for clip in &timeline.clips {
        let effective = clip.effective_duration_ms().unwrap_or_default();
        let window_end = clip.trim_start_ms.saturating_add(effective);
        let source_duration = clip.duration_ms.unwrap_or(window_end);
        let beats = storyboards
            .iter()
            .find_map(|beats| beats.get(&clip.node_id).cloned())
            .unwrap_or_else(|| {
                vec![DialogueBeat {
                    duration_ms: None,
                    lines: prompt_for_node(&clip.node_id)
                        .map(prompt_dialogue)
                        .unwrap_or_default(),
                }]
            });
        for (start, end, line) in timed_lines(&beats, source_duration) {
            let start = start.max(clip.trim_start_ms);
            let end = end.min(window_end);
            if start < end {
                let offset = |at: u64| film_start.saturating_add(at - clip.trim_start_ms);
                cues.push(format!(
                    "{}\n{} --> {}\n{line}\n",
                    cues.len() + 1,
                    srt_timestamp(offset(start)),
                    srt_timestamp(offset(end)),
                ));
            }
        }
        film_start = film_start.saturating_add(effective);
    }
    cues.join("\n")
}

fn timed_lines(beats: &[DialogueBeat], source_duration: u64) -> Vec<(u64, u64, &str)> {
    let durations = beats
        .iter()
        .map(|beat| beat.duration_ms)
        .collect::<Option<Vec<_>>>()
        .unwrap_or_else(|| vec![1; beats.len()]);
    let spans = weighted_spans(0, source_duration, &durations);
    beats
        .iter()
        .zip(spans)
        .flat_map(|(beat, (start, end))| {
            let lengths = beat
                .lines
                .iter()
                .map(|line| line.chars().count() as u64)
                .collect::<Vec<_>>();
            weighted_spans(start, end, &lengths)
                .into_iter()
                .zip(&beat.lines)
                .map(|((start, end), line)| (start, end, line.as_str()))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn weighted_spans(start: u64, end: u64, weights: &[u64]) -> Vec<(u64, u64)> {
    let total = weights
        .iter()
        .fold(0u64, |total, weight| total.saturating_add(*weight))
        .max(1);
    let length = end.saturating_sub(start);
    let mut passed = 0u64;
    weights
        .iter()
        .map(|weight| {
            let from = start + length.saturating_mul(passed) / total;
            passed = passed.saturating_add(*weight);
            (from, start + length.saturating_mul(passed) / total)
        })
        .collect()
}

fn srt_timestamp(milliseconds: u64) -> String {
    let seconds = milliseconds / 1000;
    format!(
        "{:02}:{:02}:{:02},{:03}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60,
        milliseconds % 1000
    )
}

fn storyboard_beats(document: &str) -> HashMap<String, Vec<DialogueBeat>> {
    let mut beats = HashMap::<String, Vec<DialogueBeat>>::new();
    let mut columns = None;
    for line in document.lines() {
        let cells = table_cells(line);
        if cells.is_empty() {
            columns = None;
            continue;
        }
        let column = |name: &str| cells.iter().position(|cell| cell == name);
        if let (Some(node), Some(dialogue)) = (column("片段/生成方式"), column("台词/声音")) {
            columns = Some((node, column("时长"), dialogue));
            continue;
        }
        let standard = (cells.len() == STORYBOARD_COLUMN_COUNT).then_some((1, Some(2), 9));
        let Some((node, duration, dialogue)) = columns.or(standard) else {
            continue;
        };
        let (Some(node), Some(dialogue)) = (cells.get(node), cells.get(dialogue)) else {
            continue;
        };
        let node = node
            .split(['/', '／'])
            .next()
            .unwrap_or_default()
            .trim_matches(|character: char| character == '`' || character.is_whitespace());
        if node.is_empty() {
            continue;
        }
        beats
            .entry(node.to_owned())
            .or_default()
            .push(DialogueBeat {
                duration_ms: duration
                    .and_then(|index| cells.get(index))
                    .and_then(|cell| storyboard_duration_ms(cell)),
                lines: storyboard_dialogue(dialogue),
            });
    }
    beats
}

fn table_cells(line: &str) -> Vec<String> {
    let Some(row) = line.trim().strip_prefix('|') else {
        return Vec::new();
    };
    let mut cells = vec![String::new()];
    let mut characters = row.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\\' if characters.peek() == Some(&'|') => {
                characters.next();
                if let Some(cell) = cells.last_mut() {
                    cell.push('|');
                }
            }
            '|' => cells.push(String::new()),
            _ => {
                if let Some(cell) = cells.last_mut() {
                    cell.push(character);
                }
            }
        }
    }
    if cells.last().is_some_and(|cell| cell.trim().is_empty()) {
        cells.pop();
    }
    cells.iter().map(|cell| cell.trim().to_owned()).collect()
}

fn storyboard_duration_ms(cell: &str) -> Option<u64> {
    let seconds = cell
        .trim_end_matches(|character: char| {
            matches!(character, 's' | 'S' | '秒') || character.is_whitespace()
        })
        .parse::<f64>()
        .ok()?;
    let milliseconds = (seconds * 1000.0).round();
    (milliseconds.is_finite() && milliseconds >= 1.0).then_some(milliseconds as u64)
}

fn storyboard_dialogue(cell: &str) -> Vec<String> {
    let mut lines = Vec::<String>::new();
    for part in cell.split("<br").enumerate().map(|(index, part)| {
        if index == 0 {
            part
        } else {
            part.trim_start_matches([' ', '/', '>'])
        }
    }) {
        let mut speaking = false;
        for segment in dialogue_segments(part) {
            let labelled = segment.split_once(['：', ':']).filter(|(label, _)| {
                let label = label.trim();
                !label.is_empty()
                    && label.chars().count() <= 24
                    && !label.chars().all(|character| character.is_ascii_digit())
            });
            if labelled.is_some_and(|(label, _)| is_sound_label(label)) {
                speaking = false;
                continue;
            }
            let quoted = quoted_lines(segment);
            if !quoted.is_empty() {
                lines.extend(quoted);
                speaking = false;
            } else if let Some((_, spoken)) = labelled {
                speaking = !is_no_dialogue(spoken);
                if speaking {
                    lines.push(spoken.to_owned());
                }
            } else if speaking
                && !segment.contains('声')
                && !is_sound_label(segment)
                && let Some(line) = lines.last_mut()
            {
                line.push_str(segment);
            } else {
                speaking = false;
            }
        }
    }
    lines.iter().filter_map(|line| spoken_line(line)).collect()
}

fn dialogue_segments(part: &str) -> Vec<&str> {
    let mut segments = Vec::new();
    let mut start = 0;
    let mut closing: Option<char> = None;
    for (index, character) in part.char_indices() {
        match closing {
            Some(close) if character == close => closing = None,
            Some(_) => {}
            None if matches!(character, '；' | ';') => {
                let end = index + character.len_utf8();
                segments.push(&part[start..end]);
                start = end;
            }
            None => {
                closing = QUOTE_PAIRS
                    .iter()
                    .find(|(open, _)| *open == character)
                    .map(|(_, close)| *close);
            }
        }
    }
    segments.push(&part[start..]);
    segments
}

fn is_no_dialogue(spoken: &str) -> bool {
    let spoken = spoken
        .trim_matches(|character: char| {
            matches!(character, '；' | ';' | '。' | '.') || character.is_whitespace()
        })
        .to_lowercase();
    NO_DIALOGUE.contains(&spoken.as_str())
}

fn is_sound_label(label: &str) -> bool {
    let label = label.to_lowercase();
    SOUND_LABELS.iter().any(|sound| label.contains(sound))
}

fn spoken_line(spoken: &str) -> Option<String> {
    let kept = spoken.trim().trim_end_matches(['；', ';']);
    let line = match kept.strip_prefix(['（', '(']) {
        Some(rest) => rest.split_once(['）', ')']).map_or(kept, |(_, line)| line),
        None => kept,
    };
    subtitle_line(line)
}

fn prompt_dialogue(prompt: &str) -> Vec<String> {
    let tagged = prompt
        .split("<d>")
        .skip(1)
        .filter_map(|rest| rest.split_once("</d>"))
        .filter_map(|(line, _)| {
            let line = line.trim();
            let line = match line.strip_prefix('[') {
                Some(rest) => rest.split_once(']').map_or(line, |(_, line)| line),
                None => line,
            };
            subtitle_line(line)
        })
        .collect::<Vec<_>>();
    if tagged.is_empty() {
        quoted_lines(prompt)
    } else {
        tagged
    }
}

fn quoted_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut rest = text;
    while let Some((index, open, close)) = rest.char_indices().find_map(|(index, character)| {
        QUOTE_PAIRS
            .iter()
            .find(|(open, _)| *open == character)
            .map(|(open, close)| (index, *open, *close))
    }) {
        let before = rest[..index].trim_end().to_lowercase();
        let quoted = &rest[index + open.len_utf8()..];
        let Some((line, after)) = quoted.split_once(close) else {
            break;
        };
        if !SIGN_CUES.iter().any(|cue| before.ends_with(cue)) {
            lines.extend(subtitle_line(line));
        }
        rest = after;
    }
    lines
}

fn subtitle_line(line: &str) -> Option<String> {
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    (!line.is_empty()).then_some(line)
}

impl AppHandle {
    pub async fn render_assembled_film(
        &self,
        timeline: &FilmTimeline,
        cancel: &CancellationToken,
    ) -> Result<WorkspacePath, AppError> {
        let handle = self.clone();
        let timeline = timeline.clone();
        let cancel = cancel.clone();
        self.on_runtime(async move {
            handle
                .render_assembled_film_in_runtime(&timeline, &cancel)
                .await
        })
        .await
    }

    async fn render_assembled_film_in_runtime(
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
        let render_cancel = cancel.clone();
        let rendered = self
            .on_runtime(async move {
                tokio::task::spawn_blocking(move || {
                    let renderer = FfmpegRenderer::new(tools.ffmpeg, tools.ffprobe);
                    let resolved =
                        resolve_segment_durations(Some(&renderer), segments, &render_cancel)?;
                    renderer
                        .render_assembled_film(
                            &resolved,
                            width,
                            height,
                            fps,
                            &temp_path,
                            AssembledFilmProfile::Export,
                            &render_cancel,
                            Arc::new(|_: f32| {}),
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
                assemble_film_output_relative_path_with_suffix(
                    &project_name,
                    &timestamp,
                    suffix,
                    "mp4",
                );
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

    pub async fn export_assembled_film_srt(
        &self,
        timeline: &FilmTimeline,
    ) -> Result<Option<WorkspacePath>, AppError> {
        let handle = self.clone();
        let timeline = timeline.clone();
        self.on_runtime(async move { handle.export_assembled_film_srt_in_runtime(timeline).await })
            .await
    }

    async fn export_assembled_film_srt_in_runtime(
        &self,
        mut timeline: FilmTimeline,
    ) -> Result<Option<WorkspacePath>, AppError> {
        let (workspace, root) = self.current_project()?;
        let snapshot = self.semantic_snapshot()?;
        let segments = assemble_concat_segments(root.path(), &timeline)?;
        let settings = self.settings().await.ok();
        let tools = crate::media_generation::resolve_ffmpeg_tools(
            settings.as_ref().map(crate::Settings::values),
        );
        let segments = tokio::task::spawn_blocking(move || {
            let renderer = tools.map(|tools| FfmpegRenderer::new(tools.ffmpeg, tools.ffprobe));
            resolve_segment_durations(renderer.as_ref(), segments, &CancellationToken::new())
        })
        .await
        .map_err(|_| app_error("media.probe_failed"))??;
        for (clip, segment) in timeline.clips.iter_mut().zip(&segments) {
            clip.duration_ms = Some(segment.duration_ms);
            clip.trim_end_ms = clip.trim_end_ms.map(|_| segment.end_ms());
        }

        let core = snapshot.core();
        let documents = core
            .symbols()
            .map(|row| row.file())
            .filter(|file| file.starts_with("docs/") && file.ends_with(".md"))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .filter_map(|file| core.text(file))
            .collect::<Vec<_>>();
        let subtitles = build_srt_from_timeline_and_storyboard(&timeline, &documents, |node| {
            core.resolve_row(node)
                .and_then(|row| row.generation_prompt())
        });
        if subtitles.is_empty() {
            return Ok(None);
        }

        match workspace
            .create_directory(&WorkspacePath::parse("media/outputs")?)
            .await
        {
            Ok(()) | Err(WorkspaceError::AlreadyExists) => {}
            Err(error) => return Err(error.into()),
        }
        let timestamp = assemble_film_timestamp(Local::now());
        let mut suffix = 1u32;
        loop {
            let path = WorkspacePath::parse(&assemble_film_output_relative_path_with_suffix(
                snapshot.manifest().name(),
                &timestamp,
                suffix,
                "srt",
            ))?;
            match workspace
                .write(&path, subtitles.as_bytes(), WriteMode::CreateNew)
                .await
            {
                Ok(_) => return Ok(Some(path)),
                Err(WorkspaceError::AlreadyExists) if suffix < u32::MAX => suffix += 1,
                Err(error) => return Err(error.into()),
            }
        }
    }

    pub async fn render_film_preview(
        &self,
        timeline: &FilmTimeline,
        progress: Arc<dyn Fn(f32) + Send + Sync>,
        cancel: &CancellationToken,
    ) -> Result<FilmPreviewFile, AppError> {
        let handle = self.clone();
        let timeline = timeline.clone();
        let cancel = cancel.clone();
        self.on_runtime(async move {
            handle
                .render_film_preview_in_runtime(&timeline, progress, &cancel)
                .await
        })
        .await
    }

    async fn render_film_preview_in_runtime(
        &self,
        timeline: &FilmTimeline,
        progress: Arc<dyn Fn(f32) + Send + Sync>,
        cancel: &CancellationToken,
    ) -> Result<FilmPreviewFile, AppError> {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        let (_workspace, root) = self.current_project()?;
        let root_path = root.path().to_path_buf();
        let segments = assemble_concat_segments(&root_path, timeline)?;
        if segments.is_empty() {
            return Err(app_error("media.render_failed"));
        }
        let key = film_preview_key(&root_path, timeline)?;
        let cache_directory = self.playback_cache_directory()?.join("film-preview");
        let cache_workspace_root = WorkspaceRoot::open_or_create(&cache_directory).await?;
        let cache_directory = cache_workspace_root.path().to_path_buf();
        let workspace = Workspace::new(cache_workspace_root);
        let final_name = format!("{key}.mp4");
        let final_workspace_path = WorkspacePath::parse(&final_name)?;
        let final_path = cache_directory.join(&final_name);

        if film_preview_cached_path(&cache_directory, &key).is_some() {
            if cancel.is_cancelled() {
                return Err(app_error("app.cancelled"));
            }
            let resolved = if segments.iter().any(|segment| segment.duration_ms == 0) {
                let settings = self.settings().await.ok();
                match crate::media_generation::resolve_ffmpeg_tools(
                    settings.as_ref().map(crate::Settings::values),
                ) {
                    Some(tools) => {
                        let probe_cancel = cancel.clone();
                        let probe = self
                            .on_runtime(async move {
                                tokio::task::spawn_blocking(move || {
                                    let renderer =
                                        FfmpegRenderer::new(tools.ffmpeg, tools.ffprobe);
                                    resolve_segment_durations(
                                        Some(&renderer),
                                        segments,
                                        &probe_cancel,
                                    )
                                })
                                .await
                                .map_err(|_| app_error("media.render_failed"))?
                            })
                            .await;
                        match probe {
                            Ok(resolved) => Some(resolved),
                            Err(error) if error.code().as_str() == "app.cancelled" => {
                                return Err(error);
                            }
                            Err(_) => None,
                        }
                    }
                    None => None,
                }
            } else {
                Some(resolve_segment_durations(None, segments, cancel)?)
            };
            if cancel.is_cancelled() {
                return Err(app_error("app.cancelled"));
            }
            let Some(path) = film_preview_cached_path(&cache_directory, &key) else {
                return Err(app_error("media.render_failed"));
            };
            mark_film_preview_used(&path);
            return Ok(match resolved {
                Some(resolved) => {
                    cached_film_preview_result(path, &effective_durations(&resolved), &progress)
                }
                None => {
                    logging::debug!(state = "degraded", "film preview markers unavailable");
                    cached_film_preview_without_markers(path, timeline.total_duration_ms, &progress)
                }
            });
        }

        let settings = self.settings().await.ok();
        let tools = crate::media_generation::resolve_ffmpeg_tools(
            settings.as_ref().map(crate::Settings::values),
        )
        .ok_or_else(|| app_error("media.capability_unavailable"))?;
        let temp_name = format!(".assemble-preview-{}.tmp.mp4", new_batch_id());
        let temp_workspace_path = WorkspacePath::parse(&temp_name)?;
        let temp_path = cache_directory.join(&temp_name);
        let width = timeline.width;
        let height = timeline.height;
        let fps = timeline.fps;
        let render_cancel = cancel.clone();
        let render_progress = progress.clone();
        let rendered = self
            .on_runtime(async move {
                tokio::task::spawn_blocking(move || {
                    let renderer = FfmpegRenderer::new(tools.ffmpeg, tools.ffprobe);
                    let resolved =
                        resolve_segment_durations(Some(&renderer), segments, &render_cancel)?;
                    renderer
                        .render_assembled_film(
                            &resolved,
                            width,
                            height,
                            fps,
                            &temp_path,
                            AssembledFilmProfile::Preview,
                            &render_cancel,
                            render_progress,
                        )
                        .map_err(render_error)?;
                    Ok::<_, AppError>(effective_durations(&resolved))
                })
                .await
                .map_err(|_| app_error("media.render_failed"))?
            })
            .await;
        let durations = match rendered {
            Ok(durations) => durations,
            Err(error) => {
                discard_render_temp(&workspace, &temp_name).await;
                return Err(error);
            }
        };
        if cancel.is_cancelled() {
            discard_render_temp(&workspace, &temp_name).await;
            return Err(app_error("app.cancelled"));
        }
        match workspace
            .rename(&temp_workspace_path, &final_workspace_path)
            .await
        {
            Ok(()) => {}
            Err(WorkspaceError::AlreadyExists) => {
                discard_render_temp(&workspace, &temp_name).await;
            }
            Err(error) => {
                discard_render_temp(&workspace, &temp_name).await;
                return Err(error.into());
            }
        }
        if let Err(error) = evict_film_previews(
            &cache_directory,
            &workspace,
            FILM_PREVIEW_CACHE_KEEP,
            Some(&final_name),
        )
        .await
        {
            logging::warn!(
                error.code = %error.code(),
                "app.film_preview_cache_eviction_failed"
            );
        }
        progress(1.0);
        Ok(film_preview_file(final_path, &durations))
    }
}

fn film_preview_key(root: &Path, timeline: &FilmTimeline) -> Result<String, AppError> {
    let mut clips = Vec::with_capacity(timeline.clips.len());
    for clip in &timeline.clips {
        let resolved = resolve_project_media_path(root, Path::new(&clip.visual_path))?;
        let metadata = std::fs::metadata(&resolved).map_err(|_| app_error("media.render_failed"))?;
        let modified = metadata
            .modified()
            .map_err(|_| app_error("media.render_failed"))?
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        clips.push(FilmPreviewClipFingerprint {
            visual_path: resolved.to_string_lossy().into_owned(),
            size_bytes: metadata.len(),
            modified_seconds: modified.as_secs(),
            modified_nanos: modified.subsec_nanos(),
            duration_ms: clip.duration_ms,
            trim_start_ms: clip.trim_start_ms,
            trim_end_ms: clip.trim_end_ms,
        });
    }
    Ok(film_preview_cache_key(
        timeline.width,
        timeline.height,
        timeline.fps,
        &clips,
    ))
}

fn film_preview_cache_key(
    width: u32,
    height: u32,
    fps: u32,
    clips: &[FilmPreviewClipFingerprint],
) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&FILM_PREVIEW_PROFILE_VERSION.to_le_bytes());
    hasher.update(&width.to_le_bytes());
    hasher.update(&height.to_le_bytes());
    hasher.update(&fps.to_le_bytes());
    hasher.update(&(clips.len() as u64).to_le_bytes());
    for clip in clips {
        update_preview_hash_text(&mut hasher, &clip.visual_path);
        hasher.update(&clip.size_bytes.to_le_bytes());
        hasher.update(&clip.modified_seconds.to_le_bytes());
        hasher.update(&clip.modified_nanos.to_le_bytes());
        update_preview_hash_milliseconds(&mut hasher, clip.duration_ms);
        hasher.update(&clip.trim_start_ms.to_le_bytes());
        update_preview_hash_milliseconds(&mut hasher, clip.trim_end_ms);
    }
    hasher.finalize().to_hex().to_string()
}

fn update_preview_hash_milliseconds(hasher: &mut blake3::Hasher, value: Option<u64>) {
    match value {
        Some(value) => {
            hasher.update(&[1]);
            hasher.update(&value.to_le_bytes());
        }
        None => {
            hasher.update(&[0]);
        }
    }
}

fn update_preview_hash_text(hasher: &mut blake3::Hasher, value: &str) {
    hasher.update(&(value.len() as u64).to_le_bytes());
    hasher.update(value.as_bytes());
}

fn film_preview_cached_path(directory: &Path, key: &str) -> Option<PathBuf> {
    let path = directory.join(format!("{key}.mp4"));
    std::fs::symlink_metadata(&path)
        .ok()
        .filter(|metadata| metadata.file_type().is_file())
        .map(|_| path)
}

fn film_preview_file(path: PathBuf, durations_ms: &[u64]) -> FilmPreviewFile {
    let mut clip_starts_ms = Vec::with_capacity(durations_ms.len());
    let mut total_ms = 0u64;
    for duration in durations_ms {
        clip_starts_ms.push(total_ms);
        total_ms = total_ms.saturating_add(*duration);
    }
    FilmPreviewFile::new(path, clip_starts_ms, total_ms)
}

fn cached_film_preview_result(
    path: PathBuf,
    durations_ms: &[u64],
    progress: &Arc<dyn Fn(f32) + Send + Sync>,
) -> FilmPreviewFile {
    progress(1.0);
    film_preview_file(path, durations_ms)
}

fn cached_film_preview_without_markers(
    path: PathBuf,
    total_ms: u64,
    progress: &Arc<dyn Fn(f32) + Send + Sync>,
) -> FilmPreviewFile {
    progress(1.0);
    FilmPreviewFile::new(path, Vec::new(), total_ms)
}

fn mark_film_preview_used(path: &Path) {
    let touched = std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(SystemTime::now()));
    if let Err(error) = touched {
        logging::debug!(
            state = "degraded",
            reason = %error,
            "film preview cache touch failed"
        );
    }
}

fn resolve_segment_durations(
    renderer: Option<&FfmpegRenderer>,
    mut segments: Vec<ConcatSegment>,
    cancel: &CancellationToken,
) -> Result<Vec<ConcatSegment>, AppError> {
    for segment in &mut segments {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        if segment.duration_ms == 0 {
            let renderer = renderer.ok_or_else(|| app_error("media.capability_unavailable"))?;
            segment.duration_ms = renderer
                .probe_duration_ms(&segment.visual_path)
                .map_err(probe_error)?;
        }
        if segment.duration_ms == 0 {
            return Err(app_error("media.probe_failed"));
        }
        if segment.trim_start_ms >= segment.end_ms() {
            return Err(app_error("media.clip_invalid_input"));
        }
    }
    Ok(segments)
}

fn effective_durations(segments: &[ConcatSegment]) -> Vec<u64> {
    segments
        .iter()
        .map(ConcatSegment::effective_duration_ms)
        .collect()
}

fn film_preview_evictions(
    entries: &[(String, u128)],
    keep: usize,
    protected: Option<&str>,
) -> Vec<String> {
    let mut ordered = entries.to_vec();
    ordered.sort_by(|left, right| {
        right
            .1
            .cmp(&left.1)
            .then_with(|| left.0.cmp(&right.0))
    });
    ordered
        .into_iter()
        .skip(keep)
        .map(|(name, _)| name)
        .filter(|name| Some(name.as_str()) != protected)
        .collect()
}

async fn evict_film_previews(
    directory: &Path,
    workspace: &Workspace,
    keep: usize,
    protected: Option<&str>,
) -> Result<usize, AppError> {
    let mut entries = Vec::new();
    let mut reader = tokio::fs::read_dir(directory)
        .await
        .map_err(preview_io_error)?;
    while let Some(entry) = reader.next_entry().await.map_err(preview_io_error)? {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || !name.ends_with(".mp4") {
            continue;
        }
        let metadata = match tokio::fs::symlink_metadata(entry.path()).await {
            Ok(metadata) => metadata,
            Err(_) => {
                logging::warn!(
                    state = "degraded",
                    "app.film_preview_cache_entry_metadata_failed"
                );
                continue;
            }
        };
        if !metadata.file_type().is_file() {
            continue;
        }
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_nanos())
            .unwrap_or_default();
        entries.push((name, modified));
    }
    let stale = film_preview_evictions(&entries, keep, protected);
    let mut removed = 0usize;
    for name in stale {
        let Ok(path) = WorkspacePath::parse(&name) else {
            logging::warn!("app.film_preview_cache_entry_ignored");
            continue;
        };
        let target = match workspace.prepare_deletion(&path, false).await {
            Ok(target) => target,
            Err(WorkspaceError::NotFound) => continue,
            Err(error) => {
                logging::warn!(
                    error.code = %error.code(),
                    "app.film_preview_cache_entry_removal_failed"
                );
                continue;
            }
        };
        match workspace.remove(target.confirmed_by_user()).await {
            Ok(()) => removed += 1,
            Err(WorkspaceError::NotFound) => {}
            Err(error) => {
                logging::warn!(
                    error.code = %error.code(),
                    "app.film_preview_cache_entry_removal_failed"
                );
            }
        }
    }
    Ok(removed)
}

fn preview_io_error(error: std::io::Error) -> AppError {
    AppError::builder(ErrorCode::from_static("app.io"))
        .source(error)
        .build()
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
            duration_ms: clip.duration_ms.unwrap_or_default(),
            audio: ConcatAudio::Source,
            trim_start_ms: clip.trim_start_ms,
            trim_end_ms: clip.trim_end_ms,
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
                    error.code = %error.code(),
                    "app.assemble_film_temporary_cleanup_failed"
                );
            }
        }
        Err(WorkspaceError::NotFound) => {}
        Err(error) => {
            logging::warn!(
                state = "degraded",
                error.code = %error.code(),
                "app.assemble_film_temporary_inspection_failed"
            );
        }
    }
}

fn probe_error(error: MediaProbeError) -> AppError {
    match error {
        MediaProbeError::Cancelled | MediaProbeError::ToolUnavailable(_) => render_error(error),
        _ => app_error("media.probe_failed"),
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
                2,
                "mp4"
            ),
            "media/outputs/Night-Courier-20260304-050607-2.mp4"
        );
        assert_eq!(
            assemble_film_output_relative_path_with_suffix(
                "Night / Courier",
                "20260304-050607",
                1,
                "srt"
            ),
            "media/outputs/Night-Courier-20260304-050607.srt"
        );
    }

    fn subtitle_timeline(clips: &[(&str, u64, u64, Option<u64>)]) -> FilmTimeline {
        FilmTimeline {
            fps: 24,
            width: 1920,
            height: 1080,
            clips: clips
                .iter()
                .enumerate()
                .map(|(order, (node, duration, trim_start_ms, trim_end_ms))| FilmClip {
                    order,
                    node_id: (*node).to_owned(),
                    duration_ms: Some(*duration),
                    trim_start_ms: *trim_start_ms,
                    trim_end_ms: *trim_end_ms,
                    ..Default::default()
                })
                .collect(),
            missing_video: Vec::new(),
            total_duration_ms: 0,
        }
    }

    const STORYBOARD: &str = "\
| 镜号 | 片段/生成方式 | 时长 | 接上一镜 | 画面任务 | 镜头 | 开始状态 | 画面与动作 | 结束状态 | 台词/声音 | 关联资产 |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| S01 | shot01 / 参考图 | 6s | 开场 | 任务 | 全景 | 站 | 走 | 停 | 列车远去声 | @{linyue} |
| S02 | shot02 / 参考图 | 4s | 切镜头 | 任务 | 中景 | 站 | 走 | 停 | 陈浩（低声）：别走了；留下来。 | @{chenhao} |
| S03 | shot02 / 参考图 | 2s | 切镜头 | 任务 | 近景 | 站 | 走 | 停 | 林月：“好。”<br>音效：雨声 | @{linyue} |
";

    #[test]
    fn subtitles_follow_trimmed_clip_durations_and_skip_ambience() {
        let timeline = subtitle_timeline(&[
            ("shot01", 6000, 500, Some(5500)),
            ("shot02", 6000, 1000, None),
        ]);
        assert_eq!(
            build_srt_from_timeline_and_storyboard(&timeline, &["", STORYBOARD], |_| {
                Some("<d>[Chinese] 不应出现</d>")
            }),
            "1\n00:00:05,000 --> 00:00:08,000\n别走了；留下来。\n\n\
             2\n00:00:08,000 --> 00:00:10,000\n好。\n"
        );
        let trimmed = subtitle_timeline(&[("shot02", 6000, 0, Some(4000))]);
        assert_eq!(
            build_srt_from_timeline_and_storyboard(&trimmed, &[STORYBOARD], |_| None),
            "1\n00:00:00,000 --> 00:00:04,000\n别走了；留下来。\n"
        );
    }

    #[test]
    fn storyboard_cells_keep_every_spoken_line_and_drop_sound_notes() {
        for (cell, expected) in [
            ("音效：雨声；陈浩：别走了。", vec!["别走了。"]),
            ("台词：无；环境音：雨声", vec![]),
            ("Dialogue: none", vec![]),
            ("陈浩：别走了；林月：好。", vec!["别走了", "好。"]),
            ("陈浩：“别走了；留下来。”；音乐：渐弱", vec!["别走了；留下来。"]),
            ("陈浩：（低声；犹豫）别走；远处钟声", vec!["别走"]),
            ("列车远去声", vec![]),
        ] {
            assert_eq!(storyboard_dialogue(cell), expected, "{cell}");
        }
    }

    #[test]
    fn subtitles_fall_back_to_the_prompt_without_a_storyboard_row() {
        let timeline = subtitle_timeline(&[("shot08", 5000, 0, None), ("shot09", 2000, 0, None)]);
        let prompts = |node: &str| match node {
            "shot08" => Some(
                "The man (S1) says, <d>[Chinese] 走吧</d> under a sign reading \"营业中\". \
                 The woman (S2) says, <d>[English] Not yet</d>",
            ),
            _ => Some("A red sign reading \"OPEN\". She says: \"Is this all?\""),
        };
        assert_eq!(
            build_srt_from_timeline_and_storyboard(&timeline, &[STORYBOARD], prompts),
            "1\n00:00:00,000 --> 00:00:01,111\n走吧\n\n\
             2\n00:00:01,111 --> 00:00:05,000\nNot yet\n\n\
             3\n00:00:05,000 --> 00:00:07,000\nIs this all?\n"
        );
        assert!(
            build_srt_from_timeline_and_storyboard(&timeline, &[], |_| None).is_empty()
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
                trim_start_ms: 500,
                trim_end_ms: Some(2500),
                ..Default::default()
            }],
            missing_video: Vec::new(),
            total_duration_ms: 3000,
        };
        let segments = assemble_concat_segments(root, &timeline).expect("segments");
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].duration_ms, 3000);
        assert_eq!(segments[0].audio, ConcatAudio::Source);
        assert_eq!(segments[0].trim_start_ms, 500);
        assert_eq!(segments[0].trim_end_ms, Some(2500));
        assert_eq!(effective_durations(&segments), vec![2000]);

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
                ..Default::default()
            }],
            missing_video: Vec::new(),
            total_duration_ms: timeline.total_duration_ms,
        };
        assert!(assemble_concat_segments(root, &traversal).is_err());
    }

    fn preview_fingerprint(
        visual_path: &str,
        size_bytes: u64,
        modified_seconds: u64,
        duration_ms: Option<u64>,
    ) -> FilmPreviewClipFingerprint {
        FilmPreviewClipFingerprint {
            visual_path: visual_path.to_owned(),
            size_bytes,
            modified_seconds,
            modified_nanos: 0,
            duration_ms,
            trim_start_ms: 0,
            trim_end_ms: None,
        }
    }

    #[test]
    fn film_preview_key_is_stable_and_sensitive_to_order_selection_and_files() {
        let first = preview_fingerprint("media/a.mp4", 10, 100, Some(1000));
        let second = preview_fingerprint("media/b.mp4", 20, 200, Some(2000));
        let base = film_preview_cache_key(1920, 1080, 24, &[first.clone(), second.clone()]);
        assert_eq!(
            base,
            film_preview_cache_key(1920, 1080, 24, &[first.clone(), second.clone()])
        );
        assert_ne!(
            base,
            film_preview_cache_key(1920, 1080, 24, &[second.clone(), first.clone()])
        );
        assert_ne!(
            base,
            film_preview_cache_key(1920, 1080, 24, &[first.clone()])
        );
        assert_ne!(
            base,
            film_preview_cache_key(
                1280,
                720,
                24,
                &[first.clone(), second.clone()]
            )
        );
        assert_ne!(
            base,
            film_preview_cache_key(1920, 1080, 30, &[first.clone(), second.clone()])
        );
        let changed_path = preview_fingerprint("media/c.mp4", 20, 200, Some(2000));
        assert_ne!(
            base,
            film_preview_cache_key(1920, 1080, 24, &[first.clone(), changed_path])
        );
        let changed_size = preview_fingerprint("media/b.mp4", 21, 200, Some(2000));
        assert_ne!(
            base,
            film_preview_cache_key(1920, 1080, 24, &[first.clone(), changed_size])
        );
        let changed_modified = preview_fingerprint("media/b.mp4", 20, 201, Some(2000));
        assert_ne!(
            base,
            film_preview_cache_key(1920, 1080, 24, &[first.clone(), changed_modified])
        );
        let changed_duration = preview_fingerprint("media/b.mp4", 20, 200, Some(2001));
        assert_ne!(
            base,
            film_preview_cache_key(1920, 1080, 24, &[first.clone(), changed_duration])
        );
        let mut trimmed_start = second.clone();
        trimmed_start.trim_start_ms = 42;
        let mut trimmed_end = second.clone();
        trimmed_end.trim_end_ms = Some(42);
        let trimmed_start = film_preview_cache_key(1920, 1080, 24, &[first.clone(), trimmed_start]);
        let trimmed_end = film_preview_cache_key(1920, 1080, 24, &[first.clone(), trimmed_end]);
        assert_ne!(base, trimmed_start);
        assert_ne!(base, trimmed_end);
        assert_ne!(trimmed_start, trimmed_end);
        let unknown_duration = preview_fingerprint("media/b.mp4", 20, 200, None);
        assert_ne!(
            base,
            film_preview_cache_key(1920, 1080, 24, &[first.clone(), unknown_duration])
        );
    }

    #[test]
    fn film_preview_key_tracks_project_clip_file_changes() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path();
        let clip_path = root.join("clip.mp4");
        std::fs::write(&clip_path, b"first").expect("clip");
        let mut timeline = FilmTimeline {
            fps: 24,
            width: 1920,
            height: 1080,
            clips: vec![FilmClip {
                order: 0,
                node_id: "shot_01".into(),
                title: "Shot".into(),
                visual_path: "clip.mp4".into(),
                duration_ms: Some(2000),
                ..Default::default()
            }],
            missing_video: Vec::new(),
            total_duration_ms: 2000,
        };
        let first = film_preview_key(root, &timeline).expect("key");
        std::fs::write(&clip_path, b"second-clip-bytes").expect("clip changed");
        let second = film_preview_key(root, &timeline).expect("key");
        assert_ne!(first, second);
        timeline.clips[0].trim_start_ms = 42;
        let trimmed = film_preview_key(root, &timeline).expect("key");
        assert_ne!(second, trimmed);
    }

    #[test]
    fn film_preview_cache_lookup_reuses_existing_file_and_builds_starts() {
        let directory = tempfile::tempdir().expect("tempdir");
        let key = "preview-key";
        assert!(film_preview_cached_path(directory.path(), key).is_none());
        let path = directory.path().join("preview-key.mp4");
        std::fs::write(&path, b"preview").expect("preview");
        assert_eq!(
            film_preview_cached_path(directory.path(), key),
            Some(path.clone())
        );
        let reported = Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorder = reported.clone();
        let progress: Arc<dyn Fn(f32) + Send + Sync> = Arc::new(move |fraction| {
            recorder
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(fraction);
        });
        let preview = cached_film_preview_result(path, &[1200, 800, 40], &progress);
        assert_eq!(preview.clip_starts_ms, vec![0, 1200, 2000]);
        assert_eq!(preview.total_ms, 2040);
        assert_eq!(
            *reported
                .lock()
                .unwrap_or_else(|error| error.into_inner()),
            vec![1.0]
        );
    }

    #[test]
    fn film_preview_eviction_keeps_the_three_most_recent_files() {
        let entries = vec![
            ("oldest.mp4".to_owned(), 10),
            ("third.mp4".to_owned(), 30),
            ("newest.mp4".to_owned(), 50),
            ("second.mp4".to_owned(), 40),
            ("older.mp4".to_owned(), 20),
        ];
        let stale = film_preview_evictions(&entries, 3, None);
        assert_eq!(stale, vec!["older.mp4".to_owned(), "oldest.mp4".to_owned()]);
        let protected = film_preview_evictions(&entries, 3, Some("oldest.mp4"));
        assert_eq!(protected, vec!["older.mp4".to_owned()]);
        let newest_protected = film_preview_evictions(&entries, 3, Some("newest.mp4"));
        assert_eq!(
            newest_protected,
            vec!["older.mp4".to_owned(), "oldest.mp4".to_owned()]
        );
    }

    #[test]
    fn cached_preview_without_markers_still_reports_progress() {
        let reported = Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorder = reported.clone();
        let progress: Arc<dyn Fn(f32) + Send + Sync> = Arc::new(move |fraction| {
            recorder
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(fraction);
        });
        let preview = cached_film_preview_without_markers(
            PathBuf::from("cached.mp4"),
            4_200,
            &progress,
        );
        assert!(preview.clip_starts_ms.is_empty());
        assert_eq!(preview.total_ms, 4_200);
        assert_eq!(
            *reported
                .lock()
                .unwrap_or_else(|error| error.into_inner()),
            vec![1.0]
        );
    }

    #[test]
    fn film_preview_cache_touch_marks_the_file_recently_used() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("preview.mp4");
        std::fs::write(&path, b"preview").expect("preview");
        let old_time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000);
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .expect("open preview")
            .set_modified(old_time)
            .expect("old modified time");
        mark_film_preview_used(&path);
        let modified = std::fs::metadata(&path)
            .expect("preview metadata")
            .modified()
            .expect("preview modified time");
        assert!(modified > old_time);
    }

    fn segment(duration_ms: u64, trim_start_ms: u64, trim_end_ms: Option<u64>) -> ConcatSegment {
        ConcatSegment {
            visual_path: PathBuf::from("clip.mp4"),
            duration_ms,
            audio: ConcatAudio::Source,
            trim_start_ms,
            trim_end_ms,
        }
    }

    #[test]
    fn known_durations_resolve_without_a_renderer_and_unknown_ones_require_it() {
        let cancel = CancellationToken::new();
        let resolved = resolve_segment_durations(
            None,
            vec![segment(40, 0, None), segment(1500, 200, Some(1000))],
            &cancel,
        )
        .expect("durations");
        assert_eq!(effective_durations(&resolved), vec![40, 800]);
        let error = resolve_segment_durations(None, vec![segment(0, 0, None)], &cancel)
            .expect_err("missing renderer");
        assert_eq!(error.code().as_str(), "media.capability_unavailable");
    }

    #[test]
    fn unknown_duration_probe_failure_is_an_error_instead_of_a_short_clip() {
        let renderer = FfmpegRenderer::new(
            PathBuf::from("missing-ffmpeg"),
            PathBuf::from("missing-ffprobe"),
        );
        let error = resolve_segment_durations(
            Some(&renderer),
            vec![segment(0, 0, None)],
            &CancellationToken::new(),
        )
        .expect_err("probe failure");
        assert_eq!(error.code().as_str(), "media.probe_failed");
    }

    #[test]
    fn empty_trim_ranges_are_rejected() {
        for (trim_start_ms, trim_end_ms) in [(1000, None), (500, Some(500)), (600, Some(500))] {
            let error = resolve_segment_durations(
                None,
                vec![segment(1000, trim_start_ms, trim_end_ms)],
                &CancellationToken::new(),
            )
            .expect_err("empty range");
            assert_eq!(error.code().as_str(), "media.clip_invalid_input");
        }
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
