use std::collections::{HashSet, VecDeque};

use project_model::{FilmTimeline, SemanticSnapshot, SymbolId};

pub fn order_shot_symbols(
    mut symbols: Vec<SymbolId>,
    edges: &[(SymbolId, SymbolId)],
) -> Vec<SymbolId> {
    let filtered = edges
        .iter()
        .filter(|(source, target)| {
            source != target && symbols.contains(source) && symbols.contains(target)
        })
        .cloned()
        .collect::<Vec<_>>();
    if filtered.is_empty() {
        return symbols;
    }
    let mut ordered = Vec::with_capacity(symbols.len());
    let mut preferred = VecDeque::new();
    while !symbols.is_empty() {
        let ready = |symbol: &SymbolId, remaining: &[SymbolId]| {
            !filtered
                .iter()
                .any(|(source, target)| target == symbol && remaining.contains(source))
        };
        let preferred_index = preferred.iter().find_map(|candidate| {
            symbols
                .iter()
                .position(|symbol| symbol == candidate && ready(symbol, &symbols))
        });
        let index = preferred_index
            .or_else(|| symbols.iter().position(|symbol| ready(symbol, &symbols)))
            .unwrap_or(0);
        let chosen = symbols.remove(index);
        preferred.retain(|symbol| symbol != &chosen);
        ordered.push(chosen.clone());
        let mut successors = Vec::new();
        for (source, target) in &filtered {
            if source == &chosen
                && symbols.contains(target)
                && !preferred.contains(target)
                && !successors.contains(target)
            {
                successors.push(target.clone());
            }
        }
        successors.sort_by_key(|target| {
            symbols
                .iter()
                .position(|symbol| symbol == target)
                .unwrap_or(usize::MAX)
        });
        for successor in successors.into_iter().rev() {
            preferred.push_front(successor);
        }
    }
    ordered
}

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

    #[test]
    fn order_shot_symbols_places_sequence_successor_right_after_its_clip() {
        let symbols = ["shot_a", "shot_b", "shot_c"]
            .into_iter()
            .map(|id| SymbolId::parse(id).expect("symbol"))
            .collect::<Vec<_>>();
        let shot_a = SymbolId::parse("shot_a").expect("shot_a");
        let card = SymbolId::parse("title_card").expect("title card");
        let ordered = super::order_shot_symbols(vec![shot_a.clone(), symbols[1].clone(), symbols[2].clone(), card.clone()], &[(shot_a.clone(), card.clone())]);
        assert_eq!(
            ordered,
            vec![shot_a, card, symbols[1].clone(), symbols[2].clone()]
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
}
