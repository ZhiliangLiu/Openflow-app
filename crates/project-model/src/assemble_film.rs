use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::contracts::{MediaType, NodeKey, SemanticSnapshot, SymbolId};
use crate::schema::GenerationKind;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilmClip {
    pub order: usize,
    pub node_id: String,
    pub title: String,
    pub visual_path: String,
    pub duration_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingVideoShot {
    pub node_id: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilmTimeline {
    pub fps: u32,
    pub width: u32,
    pub height: u32,
    pub clips: Vec<FilmClip>,
    pub missing_video: Vec<MissingVideoShot>,
    pub total_duration_ms: u64,
}

impl FilmTimeline {
    pub fn project(snapshot: &SemanticSnapshot, ordered_shots: &[SymbolId]) -> Self {
        let defaults = snapshot.creative_defaults();
        let fps = defaults.fps().max(1);
        let (width, height) = parse_resolution_dimensions(defaults.resolution());

        let mut clips = Vec::new();
        let mut missing_video = Vec::new();
        for shot_id in ordered_shots {
            let Some(row) = snapshot.resolve_row(shot_id.as_str()) else {
                continue;
            };
            if row.generation_kind() != Some(GenerationKind::Video) {
                continue;
            }
            let title = row.display_name().to_owned();
            let key = NodeKey::new(row.scope().clone(), row.root().clone());
            let adopted_video = snapshot
                .output_media_in(&key)
                .filter(|(_, media_type)| *media_type == MediaType::Video)
                .map(|(path, _)| path.to_owned());
            let Some(visual_path) = adopted_video else {
                missing_video.push(MissingVideoShot {
                    node_id: shot_id.as_str().to_owned(),
                    title,
                });
                continue;
            };
            let duration_ms = snapshot
                .facts()
                .get(&visual_path)
                .and_then(|entry| entry.duration())
                .map(crate::syntax::TimeMilliseconds::get);
            clips.push(FilmClip {
                order: clips.len(),
                node_id: shot_id.as_str().to_owned(),
                title,
                visual_path,
                duration_ms,
            });
        }
        let total_duration_ms = clips
            .iter()
            .filter_map(|clip| clip.duration_ms)
            .fold(0u64, u64::saturating_add);
        Self {
            fps,
            width,
            height,
            clips,
            missing_video,
            total_duration_ms,
        }
    }
}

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

fn parse_resolution_dimensions(resolution: &str) -> (u32, u32) {
    let lower = resolution.to_ascii_lowercase();
    if let Some((width, height)) = lower.split_once('x')
        && let (Ok(width), Ok(height)) = (
            width.trim().parse::<u32>(),
            height.trim().parse::<u32>(),
        )
        && width > 0
        && height > 0
    {
        return (width, height);
    }
    match lower.trim() {
        "4k" | "2160p" => (3840, 2160),
        "2k" | "1440p" => (2560, 1440),
        "720p" => (1280, 720),
        _ => (1920, 1080),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::compiler::update_snapshot;
    use crate::contracts::{
        CreativeDefaults, FileDelta, SemanticUpdate, SourceFile, SymbolScope,
    };

    fn source(path: &str, text: &str) -> SourceFile {
        SourceFile::new(
            path.to_owned(),
            "rev-1".to_owned(),
            Arc::from(text.as_bytes()),
        )
    }

    fn file_delta(path: &str, text: &str) -> FileDelta {
        crate::compiler::parse_source_in_scope(source(path, text), None, SymbolScope::Global)
    }

    fn snapshot() -> SemanticSnapshot {
        update_snapshot(
            None,
            SemanticUpdate::new()
                .with_defaults(CreativeDefaults::default())
                .with_file(file_delta(
                    "canvases/main/nodes/shot_video.xml",
                    "<video-gen id=\"shot_video\" name=\"Video Shot\"><params provider=\"studio\" model=\"video-preview\" /><prompt>clip</prompt></video-gen>",
                ))
                .with_file(file_delta(
                    "canvases/main/nodes/shot_missing.xml",
                    "<video-gen id=\"shot_missing\" name=\"Missing Shot\"><params provider=\"studio\" model=\"video-preview\" /><prompt>clip</prompt></video-gen>",
                ))
                .with_file(file_delta(
                    "canvases/main/nodes/shot_image.xml",
                    "<image-gen id=\"shot_image\" name=\"Keyframe\"><params provider=\"studio\" model=\"image-preview\" /><prompt>frame</prompt></image-gen>",
                ))
                .with_file(file_delta(
                    "canvases/main/results/shot_video.json",
                    "{\"version\":2,\"node\":\"shot_video\",\"src\":\"media/outputs/shot_video.mp4\"}",
                ))
                .with_file(file_delta(
                    "canvases/main/results/shot_image.json",
                    "{\"version\":2,\"node\":\"shot_image\",\"src\":\"media/outputs/shot_image.png\"}",
                )),
        )
    }

    #[test]
    fn order_shot_symbols_places_sequence_successor_right_after_its_clip() {
        let symbols = ["shot_a", "shot_b", "shot_c"]
            .into_iter()
            .map(|id| SymbolId::parse(id).expect("symbol"))
            .collect::<Vec<_>>();
        let shot_a = SymbolId::parse("shot_a").expect("shot_a");
        let card = SymbolId::parse("title_card").expect("title card");
        let ordered = order_shot_symbols(vec![shot_a.clone(), symbols[1].clone(), symbols[2].clone(), card.clone()], &[(shot_a.clone(), card.clone())]);
        assert_eq!(
            ordered,
            vec![shot_a, card, symbols[1].clone(), symbols[2].clone()]
        );
    }

    #[test]
    fn film_timeline_keeps_only_video_shots_in_order_and_lists_missing_video() {
        let snapshot = snapshot();
        let ordered = [
            SymbolId::parse("shot_image").expect("image"),
            SymbolId::parse("shot_missing").expect("missing"),
            SymbolId::parse("shot_video").expect("video"),
        ];
        let timeline = FilmTimeline::project(&snapshot, &ordered);
        assert_eq!(
            timeline
                .clips
                .iter()
                .map(|clip| clip.node_id.as_str())
                .collect::<Vec<_>>(),
            vec!["shot_video"]
        );
        assert_eq!(timeline.clips[0].visual_path, "media/outputs/shot_video.mp4");
        assert_eq!(
            timeline
                .missing_video
                .iter()
                .map(|shot| shot.node_id.as_str())
                .collect::<Vec<_>>(),
            vec!["shot_missing"]
        );
        assert_eq!(timeline.fps, 24);
        assert_eq!((timeline.width, timeline.height), (1920, 1080));
    }

    #[test]
    fn film_timeline_orders_clips_by_the_supplied_canvas_order() {
        let snapshot = update_snapshot(
            None,
            SemanticUpdate::new()
                .with_defaults(CreativeDefaults::default())
                .with_file(file_delta(
                    "canvases/main/nodes/first.xml",
                    "<video-gen id=\"first\" name=\"First\"><params provider=\"studio\" model=\"video-preview\" /><prompt>a</prompt></video-gen>",
                ))
                .with_file(file_delta(
                    "canvases/main/nodes/second.xml",
                    "<video-gen id=\"second\" name=\"Second\"><params provider=\"studio\" model=\"video-preview\" /><prompt>b</prompt></video-gen>",
                ))
                .with_file(file_delta(
                    "canvases/main/results/first.json",
                    "{\"version\":2,\"node\":\"first\",\"src\":\"media/outputs/first.mp4\"}",
                ))
                .with_file(file_delta(
                    "canvases/main/results/second.json",
                    "{\"version\":2,\"node\":\"second\",\"src\":\"media/outputs/second.mp4\"}",
                )),
        );
        let ordered = [
            SymbolId::parse("second").expect("second"),
            SymbolId::parse("first").expect("first"),
        ];
        let timeline = FilmTimeline::project(&snapshot, &ordered);
        assert_eq!(
            timeline
                .clips
                .iter()
                .map(|clip| clip.node_id.as_str())
                .collect::<Vec<_>>(),
            vec!["second", "first"]
        );
        assert_eq!(timeline.clips[0].order, 0);
        assert_eq!(timeline.clips[1].order, 1);
    }
}
