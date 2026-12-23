use std::collections::{HashMap, HashSet};
use std::future::Future;

use project_model::{FilmClip, FilmTimeline, SemanticSnapshot, SymbolId};

pub fn title_card_placement(
    clip_position: (f64, f64),
    clip_size: (f64, f64),
    existing: &[(f64, f64, f64, f64)],
) -> (f64, f64) {
    const NEW_CARD_WIDTH: f64 = 320.0;
    const NEW_CARD_HEIGHT: f64 = 240.0;
    const GAP: f64 = 160.0;
    const STEP: f64 = 360.0;
    let y = clip_position.1;
    let mut x = clip_position.0 + clip_size.0 + GAP;
    for _ in 0..64 {
        let overlaps = existing.iter().any(|(other_x, other_y, width, height)| {
            x < other_x + width
                && x + NEW_CARD_WIDTH > *other_x
                && y < other_y + height
                && y + NEW_CARD_HEIGHT > *other_y
        });
        if !overlaps {
            break;
        }
        x += STEP;
    }
    (x, y)
}

pub async fn relink_sequence_successors(
    handle: &app::AppHandle,
    successors: &[(app::NodeKey, String)],
    new_address: &str,
) -> Result<(), app::AppError> {
    if successors.is_empty() {
        return Ok(());
    }
    let bindings = successors
        .iter()
        .map(|(key, _)| {
            app::SemanticInputBindingRequest::new(
                key.clone(),
                "sequence".to_owned(),
                new_address.to_owned(),
            )
        })
        .collect::<Vec<_>>();
    let removals = successors
        .iter()
        .map(|(key, old_target)| {
            app::SemanticInputRemoval::new(
                key.clone(),
                vec!["sequence".to_owned()],
                old_target.clone(),
            )
        })
        .collect::<Vec<_>>();
    let rollback = successors
        .iter()
        .map(|(key, _)| {
            app::SemanticInputRemoval::new(
                key.clone(),
                vec!["sequence".to_owned()],
                new_address.to_owned(),
            )
        })
        .collect::<Vec<_>>();
    let bind_handle = handle.clone();
    let remove_handle = handle.clone();
    relink_sequence_steps(
        bindings,
        removals,
        rollback,
        move |bindings| {
            let handle = bind_handle.clone();
            async move {
                handle
                    .bind_semantic_generation_inputs(bindings, Default::default())
                    .await
                    .map(|_| ())
            }
        },
        move |removals| {
            let handle = remove_handle.clone();
            async move {
                handle
                    .remove_semantic_generation_inputs(removals, Default::default())
                    .await
                    .map(|_| ())
            }
        },
    )
    .await
}

async fn relink_sequence_steps<Bind, BindFuture, Remove, RemoveFuture>(
    bindings: Vec<app::SemanticInputBindingRequest>,
    removals: Vec<app::SemanticInputRemoval>,
    rollback: Vec<app::SemanticInputRemoval>,
    bind: Bind,
    mut remove: Remove,
) -> Result<(), app::AppError>
where
    Bind: FnOnce(Vec<app::SemanticInputBindingRequest>) -> BindFuture,
    BindFuture: Future<Output = Result<(), app::AppError>>,
    Remove: FnMut(Vec<app::SemanticInputRemoval>) -> RemoveFuture,
    RemoveFuture: Future<Output = Result<(), app::AppError>>,
{
    bind(bindings).await?;
    match remove(removals).await {
        Ok(()) => Ok(()),
        Err(error) => {
            if let Err(rollback_error) = remove(rollback).await {
                logging::debug!(
                    error.code = %rollback_error.code().as_str(),
                    "assemble film title card relink rollback failed"
                );
            }
            Err(error)
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClipTrimOverride {
    pub trim_start_ms: u64,
    pub trim_end_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrimEdge {
    Start,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrimStep {
    Frames(i64),
    Milliseconds(i64),
}

fn frames_to_ms(frames: u64, fps: u32) -> u64 {
    let fps = u64::from(fps.max(1));
    (frames.saturating_mul(1000) + fps / 2) / fps
}

impl TrimStep {
    fn apply(self, position_ms: u64, fps: u32) -> u64 {
        match self {
            Self::Frames(delta) => {
                let frame = (position_ms.saturating_mul(u64::from(fps.max(1))) + 500) / 1000;
                frames_to_ms(frame.saturating_add_signed(delta), fps)
            }
            Self::Milliseconds(delta) => position_ms.saturating_add_signed(delta),
        }
    }
}

impl ClipTrimOverride {
    pub fn stepped(self, edge: TrimEdge, step: TrimStep, full_ms: u64, fps: u32) -> Self {
        let one_frame = 1000u64.div_ceil(u64::from(fps.max(1)));
        let end = self.trim_end_ms.unwrap_or(full_ms).min(full_ms);
        match edge {
            TrimEdge::Start => Self {
                trim_start_ms: step
                    .apply(self.trim_start_ms, fps)
                    .min(end.saturating_sub(one_frame)),
                ..self
            },
            TrimEdge::End => Self {
                trim_end_ms: Some(
                    step.apply(end, fps)
                        .max(self.trim_start_ms.saturating_add(one_frame)),
                )
                .filter(|end| *end < full_ms),
                ..self
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct TrimmedSource {
    node_id: String,
    visual_path: String,
}

impl TrimmedSource {
    fn new(clip: &FilmClip) -> Self {
        Self {
            node_id: clip.node_id.clone(),
            visual_path: clip.visual_path.clone(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct AssembleFilmState {
    pub open: bool,
    pub timeline: Option<FilmTimeline>,
    pub rendering: bool,
    pub last_output: Option<String>,
    pub excluded: HashSet<String>,
    trims: HashMap<TrimmedSource, ClipTrimOverride>,
}

impl AssembleFilmState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn is_clip_selected(&self, node_id: &str) -> bool {
        !self.excluded.contains(node_id)
    }

    pub fn set_clip_selected(&mut self, node_id: &str, selected: bool) -> bool {
        if selected {
            self.excluded.remove(node_id)
        } else {
            self.excluded.insert(node_id.to_owned())
        }
    }

    pub fn clip_trim(&self, clip: &FilmClip) -> ClipTrimOverride {
        self.trims
            .get(&TrimmedSource::new(clip))
            .copied()
            .unwrap_or_default()
    }

    pub fn set_clip_trim(&mut self, clip: &FilmClip, trim: ClipTrimOverride) -> bool {
        let source = TrimmedSource::new(clip);
        let previous = if trim == ClipTrimOverride::default() {
            self.trims.remove(&source)
        } else {
            self.trims.insert(source, trim)
        };
        previous.unwrap_or_default() != trim
    }

    pub fn trimmed_clips(&self) -> Vec<FilmClip> {
        let mut preceding_plays_to_its_end = false;
        let mut trimmed = Vec::new();
        for clip in self.timeline.iter().flat_map(|timeline| &timeline.clips) {
            let trim = self.clip_trim(clip);
            let mut clip = clip.clone();
            clip.trim_start_ms = trim.trim_start_ms;
            clip.trim_end_ms = trim.trim_end_ms;
            if let (Some(full_ms), Some(end)) = (clip.duration_ms, clip.trim_end_ms) {
                clip.freeze_pad_ms = clip
                    .freeze_pad_ms
                    .saturating_sub(full_ms.saturating_sub(end));
            }
            if let Some(effective) = clip.effective_duration_ms() {
                clip.freeze_pad_ms = clip.freeze_pad_ms.min(effective);
            }
            if !preceding_plays_to_its_end {
                clip.suggested_head_trim_frames = 0;
            }
            preceding_plays_to_its_end =
                self.is_clip_selected(&clip.node_id) && clip.trim_end_ms.is_none();
            trimmed.push(clip);
        }
        trimmed
    }

    pub fn selected_timeline(&self) -> Option<FilmTimeline> {
        let timeline = self.timeline.as_ref()?;
        let mut clips = self.trimmed_clips();
        clips.retain(|clip| self.is_clip_selected(&clip.node_id));
        let total_duration_ms = clips
            .iter()
            .filter_map(FilmClip::effective_duration_ms)
            .fold(0u64, u64::saturating_add);
        Some(FilmTimeline {
            fps: timeline.fps,
            width: timeline.width,
            height: timeline.height,
            clips,
            missing_video: timeline.missing_video.clone(),
            total_duration_ms,
        })
    }

    pub fn refresh_timeline(&mut self, snapshot: &SemanticSnapshot, ordered_shots: &[SymbolId]) {
        let timeline = FilmTimeline::project(snapshot, ordered_shots);
        self.excluded
            .retain(|node_id| timeline.clips.iter().any(|clip| clip.node_id == *node_id));
        self.timeline = Some(timeline);
    }
}

#[cfg(test)]
mod tests {
    use super::{AssembleFilmState, ClipTrimOverride, TrimEdge, TrimStep};
    use project_model::{FilmClip, FilmTimeline, MissingVideoShot, SemanticSnapshot};

    #[test]
    fn selected_timeline_filters_excluded_clips_and_recomputes_duration() {
        let timeline = FilmTimeline {
            fps: 24,
            width: 1920,
            height: 1080,
            clips: vec![
                FilmClip {
                    order: 0,
                    node_id: "first".to_owned(),
                    title: "First".to_owned(),
                    visual_path: "media/outputs/first.mp4".to_owned(),
                    duration_ms: Some(1_200),
                    ..Default::default()
                },
                FilmClip {
                    order: 1,
                    node_id: "second".to_owned(),
                    title: "Second".to_owned(),
                    visual_path: "media/outputs/second.mp4".to_owned(),
                    duration_ms: None,
                    ..Default::default()
                },
                FilmClip {
                    order: 2,
                    node_id: "third".to_owned(),
                    title: "Third".to_owned(),
                    visual_path: "media/outputs/third.mp4".to_owned(),
                    duration_ms: Some(800),
                    ..Default::default()
                },
            ],
            missing_video: vec![MissingVideoShot {
                node_id: "missing".to_owned(),
                title: "Missing".to_owned(),
            }],
            total_duration_ms: 2_000,
        };
        let mut state = AssembleFilmState::new();
        state.timeline = Some(timeline);
        assert!(state.set_clip_selected("third", false));
        let selected = state.selected_timeline().expect("selected timeline");
        assert_eq!(
            selected
                .clips
                .iter()
                .map(|clip| clip.node_id.as_str())
                .collect::<Vec<_>>(),
            vec!["first", "second"]
        );
        assert_eq!(selected.total_duration_ms, 1_200);
        assert_eq!(selected.missing_video.len(), 1);
        assert!(state.set_clip_selected("second", false));
        assert_eq!(
            state
                .selected_timeline()
                .expect("selected timeline")
                .total_duration_ms,
            1_200
        );
        assert!(state.set_clip_selected("first", false));
        let empty = state.selected_timeline().expect("selected timeline");
        assert!(empty.clips.is_empty());
        assert_eq!(empty.total_duration_ms, 0);
    }

    fn joined_timeline() -> FilmTimeline {
        let clip = |order: usize, node_id: &str| FilmClip {
            order,
            node_id: node_id.to_owned(),
            title: node_id.to_owned(),
            visual_path: format!("media/outputs/{node_id}.mp4"),
            duration_ms: Some(2_000),
            suggested_head_trim_frames: u32::from(order == 1),
            freeze_pad_ms: 300,
            ..Default::default()
        };
        FilmTimeline {
            fps: 24,
            width: 1920,
            height: 1080,
            clips: vec![clip(0, "first"), clip(1, "second")],
            missing_video: Vec::new(),
            total_duration_ms: 4_000,
        }
    }

    #[test]
    fn trims_apply_to_the_selection_and_reset_without_touching_the_timeline() {
        let mut state = AssembleFilmState::new();
        state.timeline = Some(joined_timeline());
        let second = joined_timeline().clips.remove(1);
        let trim = ClipTrimOverride {
            trim_start_ms: 42,
            trim_end_ms: Some(1_900),
        };
        assert!(state.set_clip_trim(&second, trim));
        assert!(!state.set_clip_trim(&second, trim));
        let selected = state.selected_timeline().expect("selected timeline");
        assert_eq!(selected.clips[1].trim_start_ms, 42);
        assert_eq!(selected.clips[1].trim_end_ms, Some(1_900));
        assert_eq!(selected.clips[1].freeze_pad_ms, 200);
        assert_eq!(selected.total_duration_ms, 3_858);
        assert_eq!(state.timeline, Some(joined_timeline()));
        assert!(state.set_clip_trim(&second, ClipTrimOverride::default()));
        assert!(state.trims.is_empty());
        assert_eq!(state.selected_timeline(), Some(joined_timeline()));
    }

    #[test]
    fn trims_survive_leaving_the_canvas_but_not_a_different_take() {
        let mut state = AssembleFilmState::new();
        state.timeline = Some(joined_timeline());
        let second = joined_timeline().clips.remove(1);
        let trim = ClipTrimOverride {
            trim_start_ms: 42,
            trim_end_ms: None,
        };
        state.set_clip_trim(&second, trim);
        state.refresh_timeline(&SemanticSnapshot::empty(), &[]);
        assert!(state.trimmed_clips().is_empty());
        state.timeline = Some(joined_timeline());
        assert_eq!(state.trimmed_clips()[1].trim_start_ms, 42);
        let mut retaken = joined_timeline();
        retaken.clips[1].visual_path = "media/outputs/second-take-2.mp4".to_owned();
        state.timeline = Some(retaken);
        assert_eq!(state.trimmed_clips()[1].trim_start_ms, 0);
    }

    #[test]
    fn head_trim_suggestion_disappears_when_the_shared_frame_is_not_played() {
        let mut state = AssembleFilmState::new();
        state.timeline = Some(joined_timeline());
        let suggested = |state: &AssembleFilmState| {
            state
                .trimmed_clips()
                .last()
                .map(|clip| clip.suggested_head_trim_frames)
        };
        assert_eq!(suggested(&state), Some(1));
        state.set_clip_selected("first", false);
        assert_eq!(suggested(&state), Some(0));
        state.set_clip_selected("first", true);
        state.set_clip_trim(
            &joined_timeline().clips[0],
            ClipTrimOverride {
                trim_start_ms: 0,
                trim_end_ms: Some(1_958),
            },
        );
        assert_eq!(suggested(&state), Some(0));
    }

    #[test]
    fn trim_steps_stay_on_frames_and_leave_at_least_one_frame() {
        let mut trim = ClipTrimOverride::default();
        for expected in [42, 83, 125] {
            trim = trim.stepped(TrimEdge::Start, TrimStep::Frames(1), 1_000, 24);
            assert_eq!(trim.trim_start_ms, expected);
        }
        trim = trim.stepped(TrimEdge::Start, TrimStep::Frames(-9), 1_000, 24);
        assert_eq!(trim, ClipTrimOverride::default());
        trim = trim.stepped(TrimEdge::End, TrimStep::Milliseconds(-100), 1_000, 24);
        assert_eq!(trim.trim_end_ms, Some(900));
        trim = trim.stepped(TrimEdge::Start, TrimStep::Milliseconds(5_000), 1_000, 24);
        assert_eq!(trim.trim_start_ms, 858);
        trim = trim.stepped(TrimEdge::End, TrimStep::Milliseconds(-100), 1_000, 24);
        assert_eq!(trim.trim_end_ms, Some(900));
        trim = trim.stepped(TrimEdge::End, TrimStep::Milliseconds(100), 1_000, 24);
        assert_eq!(trim.trim_end_ms, None);
    }

    #[test]
    fn trim_limits_keep_a_whole_frame_when_frame_times_round_down() {
        let five_frames =
            ClipTrimOverride::default().stepped(TrimEdge::End, TrimStep::Frames(-25), 1_000, 30);
        assert_eq!(five_frames.trim_end_ms, Some(167));
        let last_frame =
            five_frames.stepped(TrimEdge::Start, TrimStep::Milliseconds(5_000), 1_000, 30);
        assert_eq!(last_frame.trim_start_ms, 133);
        let one_frame = ClipTrimOverride {
            trim_start_ms: 0,
            trim_end_ms: Some(42),
        };
        assert_eq!(
            one_frame.stepped(TrimEdge::Start, TrimStep::Frames(1), u64::MAX, 24),
            one_frame
        );
    }

    #[test]
    fn title_card_placement_avoids_existing_cards() {
        let placed = super::title_card_placement(
            (80.0, 80.0),
            (320.0, 240.0),
            &[(80.0, 80.0, 320.0, 240.0), (560.0, 80.0, 320.0, 240.0)],
        );
        assert_eq!(placed, (920.0, 80.0));
    }

    fn sequence_successor() -> app::NodeKey {
        app::NodeKey::new(
            app::SymbolScope::Canvas(app::SymbolId::parse("main").expect("canvas")),
            app::SymbolId::parse("shot_b").expect("node"),
        )
    }

    fn relink_error() -> app::AppError {
        app::AppError::builder(app::ErrorCode::from_static("media.render_failed")).build()
    }

    #[test]
    fn relink_rolls_back_new_sequence_links_when_old_removal_fails() {
        use std::cell::RefCell;
        use std::future::ready;
        use std::rc::Rc;
        let calls = Rc::new(RefCell::new(Vec::new()));
        let bind_calls = calls.clone();
        let remove_calls = calls.clone();
        let mut remove_attempts = 0usize;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        let result = runtime.block_on(super::relink_sequence_steps(
            vec![app::SemanticInputBindingRequest::new(
                sequence_successor(),
                "sequence",
                "title_card",
            )],
            vec![app::SemanticInputRemoval::new(
                sequence_successor(),
                vec!["sequence".to_owned()],
                "shot_a",
            )],
            vec![app::SemanticInputRemoval::new(
                sequence_successor(),
                vec!["sequence".to_owned()],
                "title_card",
            )],
            move |_| {
                bind_calls.borrow_mut().push("bind");
                ready(Ok::<(), app::AppError>(()))
            },
            move |_| {
                remove_attempts += 1;
                remove_calls.borrow_mut().push(if remove_attempts == 1 {
                    "remove-old"
                } else {
                    "rollback-new"
                });
                if remove_attempts == 1 {
                    ready(Err::<(), app::AppError>(relink_error()))
                } else {
                    ready(Ok::<(), app::AppError>(()))
                }
            },
        ));
        assert!(result.is_err());
        assert_eq!(*calls.borrow(), vec!["bind", "remove-old", "rollback-new"]);
    }

    #[test]
    fn relink_bind_failure_leaves_existing_links_untouched() {
        use std::cell::Cell;
        use std::future::ready;
        use std::rc::Rc;
        let removed = Rc::new(Cell::new(false));
        let remove_flag = removed.clone();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        let result = runtime.block_on(super::relink_sequence_steps(
            vec![app::SemanticInputBindingRequest::new(
                sequence_successor(),
                "sequence",
                "missing_card",
            )],
            vec![app::SemanticInputRemoval::new(
                sequence_successor(),
                vec!["sequence".to_owned()],
                "shot_a",
            )],
            vec![app::SemanticInputRemoval::new(
                sequence_successor(),
                vec!["sequence".to_owned()],
                "missing_card",
            )],
            move |_| ready(Err::<(), app::AppError>(relink_error())),
            move |_| {
                remove_flag.set(true);
                ready(Ok::<(), app::AppError>(()))
            },
        ));
        assert!(result.is_err());
        assert!(!removed.get());
    }
}
