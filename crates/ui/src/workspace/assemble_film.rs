use std::collections::HashSet;

use project_model::{FilmTimeline, SemanticSnapshot, SymbolId};

#[derive(Clone, Debug, Default)]
pub struct AssembleFilmState {
    pub open: bool,
    pub timeline: Option<FilmTimeline>,
    pub rendering: bool,
    pub last_output: Option<String>,
    pub excluded: HashSet<String>,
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

    pub fn selected_timeline(&self) -> Option<FilmTimeline> {
        let timeline = self.timeline.as_ref()?;
        let clips = timeline
            .clips
            .iter()
            .filter(|clip| !self.excluded.contains(&clip.node_id))
            .cloned()
            .collect::<Vec<_>>();
        let total_duration_ms = clips
            .iter()
            .filter_map(|clip| clip.duration_ms)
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
    use super::AssembleFilmState;
    use project_model::{FilmClip, FilmTimeline, MissingVideoShot};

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
                },
                FilmClip {
                    order: 1,
                    node_id: "second".to_owned(),
                    title: "Second".to_owned(),
                    visual_path: "media/outputs/second.mp4".to_owned(),
                    duration_ms: None,
                },
                FilmClip {
                    order: 2,
                    node_id: "third".to_owned(),
                    title: "Third".to_owned(),
                    visual_path: "media/outputs/third.mp4".to_owned(),
                    duration_ms: Some(800),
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
}
