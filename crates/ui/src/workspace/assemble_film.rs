use std::future::Future;

use app::creative_workflow::standalone_dialogue_text;
use project_model::{
    FilmAudioClip, FilmAudioTrack, FilmClip, FilmDocument, FilmTimeline, GenerationKind, MediaType,
    NodeKey, PersistedClipTrim, SemanticSnapshot, SymbolId, SymbolScope, TimeMilliseconds,
};

const MIN_GAIN_TENTHS_DB: i32 = -400;
const MAX_GAIN_TENTHS_DB: i32 = 120;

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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FilmAudioSource {
    pub node_id: String,
    pub title: String,
    pub audio_path: String,
    pub duration_ms: Option<u64>,
    pub spoken_text: Option<String>,
}

impl FilmAudioSource {
    pub fn on_canvas(snapshot: &SemanticSnapshot, canvas: &SymbolId) -> Vec<Self> {
        snapshot
            .rows_in_scope(&SymbolScope::Canvas(canvas.clone()))
            .filter(|row| {
                row.members().is_empty() && row.generation_kind() == Some(GenerationKind::Audio)
            })
            .filter_map(|row| {
                let key = NodeKey::new(row.scope().clone(), row.root().clone());
                let (audio_path, media_type) = snapshot.output_media_in(&key)?;
                (media_type == MediaType::Audio).then(|| Self {
                    node_id: row.root().as_str().to_owned(),
                    title: row.display_name().to_owned(),
                    audio_path: audio_path.to_owned(),
                    duration_ms: snapshot
                        .facts()
                        .get(audio_path)
                        .and_then(|facts| facts.duration())
                        .map(TimeMilliseconds::get),
                    spoken_text: row.generation_prompt().and_then(standalone_dialogue_text),
                })
            })
            .collect()
    }

    fn apply_take(&self, track: FilmAudioTrack, clip: &mut FilmAudioClip) {
        clip.audio_path = self.audio_path.clone();
        clip.duration_ms = self.duration_ms;
        clip.trim_start_ms = 0;
        clip.trim_end_ms = None;
        clip.subtitle_text = (track == FilmAudioTrack::Dialogue)
            .then(|| self.spoken_text.clone())
            .flatten();
    }
}

pub(crate) fn shifted_gain(gain_tenths_db: i32, delta: i32) -> i32 {
    gain_tenths_db
        .saturating_add(delta)
        .clamp(MIN_GAIN_TENTHS_DB, MAX_GAIN_TENTHS_DB)
}

fn arranged_shots(shots: &[SymbolId], clip_order: &[String]) -> Vec<SymbolId> {
    let mut arranged = Vec::<&SymbolId>::new();
    for node_id in clip_order {
        if let Some(shot) = shots.iter().find(|shot| shot.as_str() == node_id)
            && !arranged.contains(&shot)
        {
            arranged.push(shot);
        }
    }
    let mut remaining = arranged.clone().into_iter();
    shots
        .iter()
        .map(|shot| {
            if arranged.contains(&shot) {
                remaining.next().unwrap_or(shot).clone()
            } else {
                shot.clone()
            }
        })
        .collect()
}

#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct AssembleFilmState {
    pub open: bool,
    pub timeline: Option<FilmTimeline>,
    pub rendering: bool,
    pub last_output: Option<String>,
    pub document: FilmDocument,
    pub audio_sources: Vec<FilmAudioSource>,
}

impl AssembleFilmState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn is_clip_selected(&self, node_id: &str) -> bool {
        !self
            .document
            .excluded_nodes
            .iter()
            .any(|excluded| excluded == node_id)
    }

    pub fn set_clip_selected(&mut self, node_id: &str, selected: bool) -> bool {
        if self.is_clip_selected(node_id) == selected {
            return false;
        }
        if selected {
            self.document
                .excluded_nodes
                .retain(|excluded| excluded != node_id);
        } else {
            self.document.excluded_nodes.push(node_id.to_owned());
        }
        true
    }

    pub fn clip_trim(&self, clip: &FilmClip) -> ClipTrimOverride {
        self.document
            .clip_trims
            .iter()
            .find(|trim| trim.node_id == clip.node_id && trim.visual_path == clip.visual_path)
            .map(|trim| ClipTrimOverride {
                trim_start_ms: trim.trim_start_ms,
                trim_end_ms: trim.trim_end_ms,
            })
            .unwrap_or_default()
    }

    pub fn set_clip_trim(&mut self, clip: &FilmClip, trim: ClipTrimOverride) -> bool {
        if self.clip_trim(clip) == trim {
            return false;
        }
        let trims = &mut self.document.clip_trims;
        trims.retain(|stored| {
            stored.node_id != clip.node_id || stored.visual_path != clip.visual_path
        });
        if trim != ClipTrimOverride::default() {
            let mut stored = PersistedClipTrim::default();
            stored.node_id = clip.node_id.clone();
            stored.visual_path = clip.visual_path.clone();
            stored.trim_start_ms = trim.trim_start_ms;
            stored.trim_end_ms = trim.trim_end_ms;
            trims.push(stored);
        }
        true
    }

    fn audio_clips(&self) -> impl Iterator<Item = &FilmAudioClip> {
        FilmAudioTrack::ALL
            .into_iter()
            .flat_map(move |track| self.document.tracks.clips(track))
    }

    pub fn attach_audio(&mut self, track: FilmAudioTrack, source: &FilmAudioSource) -> bool {
        let mut number = 1usize;
        let mut id = format!("{}-{number}", source.node_id);
        while self.audio_clips().any(|clip| clip.id == id) {
            number += 1;
            id = format!("{}-{number}", source.node_id);
        }
        let mut clip = FilmAudioClip::default();
        clip.id = id;
        clip.node_id = Some(source.node_id.clone());
        clip.title = source.title.clone();
        clip.start_ms = self
            .document
            .tracks
            .clips(track)
            .iter()
            .map(|clip| {
                clip.start_ms
                    .saturating_add(clip.effective_duration_ms().unwrap_or_default())
            })
            .max()
            .unwrap_or_default();
        source.apply_take(track, &mut clip);
        self.document.tracks.clips_mut(track).push(clip);
        true
    }

    pub fn detach_audio(&mut self, clip_id: &str) -> bool {
        let before = self.audio_clips().count();
        for track in FilmAudioTrack::ALL {
            self.document
                .tracks
                .clips_mut(track)
                .retain(|clip| clip.id != clip_id);
        }
        self.audio_clips().count() != before
    }

    fn edit_audio(&mut self, clip_id: &str, edit: impl FnOnce(&mut FilmAudioClip)) -> bool {
        for track in FilmAudioTrack::ALL {
            if let Some(clip) = self
                .document
                .tracks
                .clips_mut(track)
                .iter_mut()
                .find(|clip| clip.id == clip_id)
            {
                let previous = clip.clone();
                edit(clip);
                return *clip != previous;
            }
        }
        false
    }

    pub fn shift_audio_start(&mut self, clip_id: &str, delta_ms: i64) -> bool {
        self.edit_audio(clip_id, |clip| {
            clip.start_ms = clip.start_ms.saturating_add_signed(delta_ms);
        })
    }

    pub fn set_audio_start(&mut self, clip_id: &str, start_ms: u64) -> bool {
        self.edit_audio(clip_id, |clip| clip.start_ms = start_ms)
    }

    pub fn shift_audio_gain(&mut self, clip_id: &str, delta_tenths_db: i32) -> bool {
        self.edit_audio(clip_id, |clip| {
            clip.gain_tenths_db = shifted_gain(clip.gain_tenths_db, delta_tenths_db);
        })
    }

    pub fn shift_source_gain(&mut self, delta_tenths_db: i32) -> bool {
        let tracks = &mut self.document.tracks;
        let next = shifted_gain(tracks.source_gain_tenths_db, delta_tenths_db);
        std::mem::replace(&mut tracks.source_gain_tenths_db, next) != next
    }

    pub fn unmeasured_audio_paths(&self) -> Vec<String> {
        let mut paths = self
            .audio_clips()
            .filter(|clip| clip.duration_ms.is_none())
            .map(|clip| clip.audio_path.clone())
            .collect::<Vec<_>>();
        paths.sort();
        paths.dedup();
        paths
    }

    pub fn set_audio_duration(&mut self, audio_path: &str, duration_ms: u64) -> bool {
        let mut changed = false;
        for track in FilmAudioTrack::ALL {
            for clip in self.document.tracks.clips_mut(track) {
                if clip.duration_ms.is_none() && clip.audio_path == audio_path {
                    clip.duration_ms = Some(duration_ms);
                    changed = true;
                }
            }
        }
        changed
    }

    pub fn follow_adopted_audio(&mut self) -> bool {
        let mut changed = false;
        for track in FilmAudioTrack::ALL {
            for clip in self.document.tracks.clips_mut(track) {
                let adopted = self
                    .audio_sources
                    .iter()
                    .find(|source| clip.node_id.as_deref() == Some(source.node_id.as_str()));
                if let Some(source) = adopted
                    && source.audio_path != clip.audio_path
                {
                    source.apply_take(track, clip);
                    changed = true;
                }
            }
        }
        changed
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

    pub fn shot_starts(&self) -> Vec<(String, u64)> {
        let mut starts = Vec::new();
        let mut start_ms = 0u64;
        for clip in self
            .selected_timeline()
            .into_iter()
            .flat_map(|timeline| timeline.clips)
        {
            let duration_ms = clip.effective_duration_ms();
            starts.push((clip.title, start_ms));
            let Some(duration_ms) = duration_ms else {
                break;
            };
            start_ms = start_ms.saturating_add(duration_ms);
        }
        starts
    }

    pub fn refresh_timeline(&mut self, snapshot: &SemanticSnapshot, ordered_shots: &[SymbolId]) {
        let arranged = arranged_shots(ordered_shots, &self.document.clip_order);
        self.timeline = Some(FilmTimeline::project(snapshot, &arranged));
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AssembleFilmState, ClipTrimOverride, FilmAudioSource, TrimEdge, TrimStep, arranged_shots,
    };
    use project_model::{
        FilmAudioTrack, FilmClip, FilmTimeline, MissingVideoShot, SemanticSnapshot, SymbolId,
    };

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
        assert!(state.document.clip_trims.is_empty());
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
    fn excluded_clips_stay_excluded_after_the_canvas_reloads() {
        let mut state = AssembleFilmState::new();
        state.timeline = Some(joined_timeline());
        state.set_clip_selected("second", false);
        state.refresh_timeline(&SemanticSnapshot::empty(), &[]);
        state.timeline = Some(joined_timeline());
        assert!(!state.is_clip_selected("second"));
    }

    #[test]
    fn stored_clip_order_rearranges_only_the_shots_it_lists() {
        let shots = ["a", "card", "b", "c"].map(|id| SymbolId::parse(id).expect("shot"));
        let arranged = |order: &[&str]| {
            let order = order.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
            arranged_shots(&shots, &order)
                .iter()
                .map(|shot| shot.as_str().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(arranged(&[]), ["a", "card", "b", "c"]);
        assert_eq!(arranged(&["c", "gone", "a", "c", "b"]), ["c", "card", "a", "b"]);
    }

    fn voice(audio_path: &str, duration_ms: Option<u64>) -> FilmAudioSource {
        FilmAudioSource {
            node_id: "voice".to_owned(),
            title: "Voice".to_owned(),
            audio_path: audio_path.to_owned(),
            duration_ms,
            spoken_text: Some("Wait".to_owned()),
        }
    }

    #[test]
    fn attached_audio_queues_on_its_track_and_carries_subtitles_only_for_dialogue() {
        let mut state = AssembleFilmState::new();
        let source = voice("voice.wav", Some(900));
        state.attach_audio(FilmAudioTrack::Dialogue, &source);
        state.attach_audio(FilmAudioTrack::Dialogue, &source);
        state.attach_audio(FilmAudioTrack::Bgm, &source);
        let tracks = &state.document.tracks;
        assert_eq!(tracks.dialogue[1].start_ms, 900);
        assert_eq!(tracks.dialogue[0].subtitle_text.as_deref(), Some("Wait"));
        assert_eq!(tracks.bgm[0].start_ms, 0);
        assert_eq!(tracks.bgm[0].subtitle_text, None);
        assert_eq!(tracks.dialogue[0].id, "voice-1");
        assert_eq!(tracks.bgm[0].id, "voice-3");
        assert!(state.detach_audio("voice-1"));
        assert!(!state.detach_audio("voice-1"));
        assert_eq!(state.document.tracks.dialogue.len(), 1);
        assert_eq!(state.document.tracks.bgm.len(), 1);
    }

    #[test]
    fn shot_starts_follow_trims_and_stop_after_an_unknown_duration() {
        let mut state = AssembleFilmState::new();
        let mut timeline = joined_timeline();
        let mut third = timeline.clips[1].clone();
        third.node_id = "third".to_owned();
        third.title = "third".to_owned();
        timeline.clips.push(third);
        state.timeline = Some(timeline);
        let first = joined_timeline().clips.remove(0);
        state.set_clip_trim(
            &first,
            ClipTrimOverride {
                trim_start_ms: 500,
                trim_end_ms: None,
            },
        );
        let starts = |state: &AssembleFilmState| {
            state
                .shot_starts()
                .into_iter()
                .map(|(_, start_ms)| start_ms)
                .collect::<Vec<_>>()
        };
        assert_eq!(starts(&state), [0, 1_500, 3_500]);
        if let Some(timeline) = &mut state.timeline {
            timeline.clips[1].duration_ms = None;
        }
        assert_eq!(starts(&state), [0, 1_500]);
    }

    #[test]
    fn audio_steps_stop_at_zero_and_at_the_gain_limits() {
        let mut state = AssembleFilmState::new();
        state.attach_audio(FilmAudioTrack::Sfx, &voice("voice.wav", None));
        assert!(!state.shift_audio_start("voice-1", -100));
        assert!(state.shift_audio_start("voice-1", 250));
        assert!(state.shift_audio_start("voice-1", -1_000));
        assert_eq!(state.document.tracks.sfx[0].start_ms, 0);
        assert!(state.shift_audio_gain("voice-1", 1_000));
        assert!(!state.shift_audio_gain("voice-1", 10));
        assert_eq!(state.document.tracks.sfx[0].gain_tenths_db, 120);
        assert!(state.shift_source_gain(-1_000));
        assert!(!state.shift_source_gain(-10));
        assert_eq!(state.document.tracks.source_gain_tenths_db, -400);
    }

    #[test]
    fn attached_audio_follows_a_newly_adopted_take_and_is_measured_again() {
        let mut state = AssembleFilmState::new();
        state.attach_audio(FilmAudioTrack::Dialogue, &voice("take-1.wav", Some(900)));
        state.shift_audio_start("voice-1", 500);
        state.audio_sources = vec![voice("take-2.wav", None)];
        assert!(state.follow_adopted_audio());
        assert!(!state.follow_adopted_audio());
        assert_eq!(state.unmeasured_audio_paths(), ["take-2.wav"]);
        assert!(state.set_audio_duration("take-2.wav", 1_100));
        let clip = &state.document.tracks.dialogue[0];
        assert_eq!((clip.start_ms, clip.duration_ms), (500, Some(1_100)));
        state.audio_sources.clear();
        assert!(!state.follow_adopted_audio());
        assert_eq!(state.document.tracks.dialogue[0].audio_path, "take-2.wav");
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
