use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::contracts::{MediaType, SemanticSnapshot, SymbolId};
use crate::schema::escape_xml_attribute;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ShotSourceKind {
    AdoptedVideo,
    AnimaticKeyframe,
    Placeholder,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoughCutShot {
    pub order: usize,
    pub node_id: String,
    pub title: String,
    pub source_kind: ShotSourceKind,
    pub visual_path: Option<String>,
    pub scratch_audio_path: Option<String>,
    pub duration_ms: u64,
    pub in_point_ms: u64,
    pub out_point_ms: u64,
    pub start_on_timeline_ms: u64,
    pub subtitle_text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CutPointPair {
    pub cut_index: usize,
    pub cut_time_ms: u64,
    pub left_node_id: String,
    pub left_tail_ref: String,
    pub right_node_id: String,
    pub right_head_ref: String,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoughCutTimeline {
    pub title: String,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
    pub shots: Vec<RoughCutShot>,
    pub cut_points: Vec<CutPointPair>,
    pub total_duration_ms: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShotMediaOverlay {
    pub visual_path: Option<String>,
    pub is_video: bool,
    pub scratch_audio_path: Option<String>,
    pub duration_ms: Option<u64>,
    pub in_point_ms: Option<u64>,
    pub out_point_ms: Option<u64>,
    pub subtitle_text: Option<String>,
}

impl RoughCutTimeline {
    pub fn project(
        title: impl Into<String>,
        snapshot: &SemanticSnapshot,
        ordered_shots: &[SymbolId],
        overlays: &BTreeMap<String, ShotMediaOverlay>,
        default_shot_duration_ms: u64,
    ) -> Self {
        let defaults = snapshot.creative_defaults();
        let fps = defaults.fps().max(1);
        let (width, height) = parse_resolution_dimensions(defaults.resolution());

        let mut shots = Vec::with_capacity(ordered_shots.len());
        let mut cursor_ms = 0u64;

        for (order, shot_id) in ordered_shots.iter().enumerate() {
            let id_str = shot_id.as_str().to_string();
            let row = snapshot.row(&id_str);
            let shot_title = row
                .map(|r| r.display_name().to_string())
                .unwrap_or_else(|| id_str.clone());
            let overlay = overlays.get(&id_str);

            let (source_kind, visual_path) = match overlay.and_then(|o| o.visual_path.clone()) {
                Some(path) if overlay.is_some_and(|o| o.is_video) => {
                    (ShotSourceKind::AdoptedVideo, Some(path))
                }
                Some(path) => (ShotSourceKind::AnimaticKeyframe, Some(path)),
                None => match snapshot.output_media(shot_id) {
                    Some((path, MediaType::Video)) => {
                        (ShotSourceKind::AdoptedVideo, Some(path.to_string()))
                    }
                    Some((path, _)) => (ShotSourceKind::AnimaticKeyframe, Some(path.to_string())),
                    None => match row.and_then(|r| {
                        r.media_source()
                            .map(|path| (path.to_string(), r.media_type()))
                    }) {
                        Some((path, Some(MediaType::Video))) => {
                            (ShotSourceKind::AdoptedVideo, Some(path))
                        }
                        Some((path, _)) => (ShotSourceKind::AnimaticKeyframe, Some(path)),
                        None => (ShotSourceKind::Placeholder, None),
                    },
                },
            };

            let raw_duration = overlay
                .and_then(|o| o.duration_ms)
                .unwrap_or(default_shot_duration_ms)
                .max(100);
            let in_point_ms = overlay
                .and_then(|o| o.in_point_ms)
                .unwrap_or(0)
                .min(raw_duration.saturating_sub(1));
            let out_point_ms = overlay
                .and_then(|o| o.out_point_ms)
                .unwrap_or(raw_duration)
                .clamp(in_point_ms.saturating_add(1), raw_duration);
            let effective_duration = out_point_ms.saturating_sub(in_point_ms).max(1);

            shots.push(RoughCutShot {
                order,
                node_id: id_str,
                title: shot_title,
                source_kind,
                visual_path,
                scratch_audio_path: overlay.and_then(|o| o.scratch_audio_path.clone()),
                duration_ms: effective_duration,
                in_point_ms,
                out_point_ms,
                start_on_timeline_ms: cursor_ms,
                subtitle_text: overlay.and_then(|o| o.subtitle_text.clone()),
            });

            cursor_ms = cursor_ms.saturating_add(effective_duration);
        }

        let mut cut_points = Vec::new();
        for pair in shots.windows(2) {
            let left = &pair[0];
            let right = &pair[1];
            let mut warnings = Vec::new();
            if left.source_kind == ShotSourceKind::Placeholder
                || right.source_kind == ShotSourceKind::Placeholder
            {
                warnings.push("cut_has_placeholder_shot".to_string());
            }
            if left.source_kind != right.source_kind
                && left.source_kind != ShotSourceKind::Placeholder
                && right.source_kind != ShotSourceKind::Placeholder
            {
                warnings.push("mixed_video_and_animatic_cut".to_string());
            }
            cut_points.push(CutPointPair {
                cut_index: left.order,
                cut_time_ms: right.start_on_timeline_ms,
                left_node_id: left.node_id.clone(),
                left_tail_ref: format!("@{{{}#last}}", left.node_id),
                right_node_id: right.node_id.clone(),
                right_head_ref: format!("@{{{}#first}}", right.node_id),
                warnings,
            });
        }

        Self {
            title: title.into(),
            fps,
            width,
            height,
            shots,
            cut_points,
            total_duration_ms: cursor_ms,
        }
    }

    pub fn adopted_video_coverage(&self) -> f32 {
        if self.total_duration_ms == 0 {
            return 0.0;
        }
        let adopted_ms: u64 = self
            .shots
            .iter()
            .filter(|s| s.source_kind == ShotSourceKind::AdoptedVideo)
            .map(|s| s.duration_ms)
            .fold(0u64, u64::saturating_add);
        ((adopted_ms as f32) / (self.total_duration_ms as f32)).clamp(0.0, 1.0)
    }

    pub fn shot_at_ms(&self, playhead_ms: u64) -> Option<&RoughCutShot> {
        self.shots.iter().find(|shot| {
            let end = shot.start_on_timeline_ms.saturating_add(shot.duration_ms);
            playhead_ms >= shot.start_on_timeline_ms && playhead_ms < end
        })
    }
}

pub fn export_otio_json(timeline: &RoughCutTimeline) -> String {
    let fps = timeline.fps.max(1) as f64;
    let video_children: Vec<serde_json::Value> = timeline
        .shots
        .iter()
        .map(|shot| {
            let start_frames = ms_to_frames(shot.in_point_ms, timeline.fps);
            let dur_frames = ms_to_frames(shot.duration_ms, timeline.fps).max(1);
            let media_ref = match shot.visual_path.as_deref() {
                Some(path) => json!({
                    "OTIO_SCHEMA": "ExternalReference.1",
                    "target_url": path,
                }),
                None => json!({
                    "OTIO_SCHEMA": "MissingReference.1",
                }),
            };
            json!({
                "OTIO_SCHEMA": "Clip.2",
                "name": shot.title,
                "metadata": {
                    "openflow_node_id": shot.node_id,
                    "source_kind": shot.source_kind,
                },
                "media_reference": media_ref,
                "source_range": {
                    "OTIO_SCHEMA": "TimeRange.1",
                    "start_time": {
                        "OTIO_SCHEMA": "RationalTime.1",
                        "value": start_frames,
                        "rate": fps,
                    },
                    "duration": {
                        "OTIO_SCHEMA": "RationalTime.1",
                        "value": dur_frames,
                        "rate": fps,
                    }
                }
            })
        })
        .collect();

    let mut tracks = vec![json!({
        "OTIO_SCHEMA": "Track.1",
        "name": "V1",
        "kind": "Video",
        "children": video_children,
    })];

    let has_audio = timeline
        .shots
        .iter()
        .any(|s| s.scratch_audio_path.is_some());
    if has_audio {
        let audio_children: Vec<serde_json::Value> = timeline
            .shots
            .iter()
            .map(|shot| {
                let dur_frames = ms_to_frames(shot.duration_ms, timeline.fps).max(1);
                match shot.scratch_audio_path.as_deref() {
                    Some(path) => json!({
                        "OTIO_SCHEMA": "Clip.2",
                        "name": format!("{} (Audio)", shot.title),
                        "media_reference": {
                            "OTIO_SCHEMA": "ExternalReference.1",
                            "target_url": path,
                        },
                        "source_range": {
                            "OTIO_SCHEMA": "TimeRange.1",
                            "start_time": { "OTIO_SCHEMA": "RationalTime.1", "value": 0, "rate": fps },
                            "duration": { "OTIO_SCHEMA": "RationalTime.1", "value": dur_frames, "rate": fps }
                        }
                    }),
                    None => json!({
                        "OTIO_SCHEMA": "Gap.1",
                        "source_range": {
                            "OTIO_SCHEMA": "TimeRange.1",
                            "start_time": { "OTIO_SCHEMA": "RationalTime.1", "value": 0, "rate": fps },
                            "duration": { "OTIO_SCHEMA": "RationalTime.1", "value": dur_frames, "rate": fps }
                        }
                    }),
                }
            })
            .collect();
        tracks.push(json!({
            "OTIO_SCHEMA": "Track.1",
            "name": "A1",
            "kind": "Audio",
            "children": audio_children,
        }));
    }

    let doc = json!({
        "OTIO_SCHEMA": "Timeline.1",
        "name": timeline.title,
        "tracks": {
            "OTIO_SCHEMA": "Stack.1",
            "name": "tracks",
            "children": tracks,
        }
    });

    serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".to_string())
}

pub fn export_fcpxml(timeline: &RoughCutTimeline) -> String {
    let fps = timeline.fps.max(1);
    let total_frames = timeline
        .shots
        .iter()
        .map(|shot| ms_to_frames(shot.duration_ms, fps).max(1))
        .fold(0u64, u64::saturating_add)
        .max(1);
    let mut xml = String::new();
    xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str("<!DOCTYPE fcpxml>\n");
    xml.push_str("<fcpxml version=\"1.10\">\n");
    xml.push_str("  <resources>\n");
    xml.push_str(&format!(
        "    <format id=\"r1\" name=\"FFVideoFormat{}p{}\" frameDuration=\"1/{}s\" width=\"{}\" height=\"{}\"/>\n",
        timeline.height, fps, fps, timeline.width, timeline.height
    ));

    for (idx, shot) in timeline.shots.iter().enumerate() {
        let in_frames = ms_to_frames(shot.in_point_ms, fps);
        let dur_frames = ms_to_frames(shot.duration_ms, fps).max(1);
        if let Some(path) = shot.visual_path.as_deref() {
            let asset_dur_frames =
                ms_to_frames(shot.out_point_ms, fps).max(in_frames.saturating_add(dur_frames));
            xml.push_str(&format!(
                "    <asset id=\"r{}\" name=\"{}\" src=\"{}\" start=\"0s\" duration=\"{}/{}s\" hasVideo=\"1\" format=\"r1\"/>\n",
                idx + 2,
                escape_xml_attribute(&shot.title),
                escape_xml_attribute(path),
                asset_dur_frames,
                fps
            ));
        }
        if let Some(audio_path) = shot.scratch_audio_path.as_deref() {
            xml.push_str(&format!(
                "    <asset id=\"r{}\" name=\"{}\" src=\"{}\" start=\"0s\" duration=\"{}/{}s\" hasVideo=\"0\" hasAudio=\"1\"/>\n",
                timeline.shots.len() + idx + 2,
                escape_xml_attribute(&format!("{} (Audio)", shot.title)),
                escape_xml_attribute(audio_path),
                dur_frames,
                fps
            ));
        }
    }

    xml.push_str("  </resources>\n");
    xml.push_str("  <library>\n");
    xml.push_str(&format!(
        "    <event name=\"{}\">\n",
        escape_xml_attribute(&timeline.title)
    ));
    xml.push_str(&format!(
        "      <project name=\"{}\">\n",
        escape_xml_attribute(&timeline.title)
    ));
    xml.push_str(&format!(
        "        <sequence format=\"r1\" duration=\"{}/{}s\" tcStart=\"0s\" tcFormat=\"NDF\">\n",
        total_frames, fps
    ));
    xml.push_str("          <spine>\n");

    let mut spine_cursor_frames = 0u64;
    for (idx, shot) in timeline.shots.iter().enumerate() {
        let offset_frames = spine_cursor_frames;
        let in_frames = ms_to_frames(shot.in_point_ms, fps);
        let dur_frames = ms_to_frames(shot.duration_ms, fps).max(1);
        if shot.visual_path.is_some() {
            xml.push_str(&format!(
                "            <asset-clip ref=\"r{}\" name=\"{}\" offset=\"{}/{}s\" start=\"{}/{}s\" duration=\"{}/{}s\"/>\n",
                idx + 2,
                escape_xml_attribute(&shot.title),
                offset_frames,
                fps,
                in_frames,
                fps,
                dur_frames,
                fps
            ));
        } else {
            xml.push_str(&format!(
                "            <gap name=\"{}\" offset=\"{}/{}s\" duration=\"{}/{}s\"/>\n",
                escape_xml_attribute(&shot.title),
                offset_frames,
                fps,
                dur_frames,
                fps
            ));
        }
        if shot.scratch_audio_path.is_some() {
            xml.push_str(&format!(
                "            <asset-clip ref=\"r{}\" lane=\"1\" name=\"{}\" offset=\"{}/{}s\" start=\"0s\" duration=\"{}/{}s\" audioRole=\"dialogue\"/>\n",
                timeline.shots.len() + idx + 2,
                escape_xml_attribute(&format!("{} (Audio)", shot.title)),
                offset_frames,
                fps,
                dur_frames,
                fps
            ));
        }
        spine_cursor_frames = spine_cursor_frames.saturating_add(dur_frames);
    }

    xml.push_str("          </spine>\n");
    xml.push_str("        </sequence>\n");
    xml.push_str("      </project>\n");
    xml.push_str("    </event>\n");
    xml.push_str("  </library>\n");
    xml.push_str("</fcpxml>\n");
    xml
}

pub fn export_capcut_draft_json(timeline: &RoughCutTimeline) -> String {
    let mut videos = Vec::new();
    let mut audios = Vec::new();
    let mut texts = Vec::new();
    let mut video_segments = Vec::new();
    let mut audio_segments = Vec::new();
    let mut text_segments = Vec::new();

    for (idx, shot) in timeline.shots.iter().enumerate() {
        let start_us = shot.start_on_timeline_ms.saturating_mul(1000);
        let dur_us = shot.duration_ms.saturating_mul(1000);
        let in_us = shot.in_point_ms.saturating_mul(1000);

        if let Some(path) = shot.visual_path.as_deref() {
            let mat_id = format!("openflow-video-{idx}");
            let material_dur_us = shot
                .out_point_ms
                .max(shot.in_point_ms.saturating_add(shot.duration_ms))
                .saturating_mul(1000);
            videos.push(json!({
                "id": mat_id,
                "material_name": shot.title,
                "path": path,
                "type": if shot.source_kind == ShotSourceKind::AdoptedVideo { "video" } else { "photo" },
                "duration": material_dur_us,
                "width": timeline.width,
                "height": timeline.height,
            }));
            video_segments.push(json!({
                "id": format!("seg-v-{idx}"),
                "material_id": format!("openflow-video-{idx}"),
                "source_timerange": { "start": in_us, "duration": dur_us },
                "target_timerange": { "start": start_us, "duration": dur_us },
            }));
        }

        if let Some(audio_path) = shot.scratch_audio_path.as_deref() {
            let mat_id = format!("openflow-audio-{idx}");
            audios.push(json!({
                "id": mat_id,
                "name": format!("{} (Audio)", shot.title),
                "path": audio_path,
                "duration": dur_us,
                "type": "extract_music",
            }));
            audio_segments.push(json!({
                "id": format!("seg-a-{idx}"),
                "material_id": format!("openflow-audio-{idx}"),
                "source_timerange": { "start": 0, "duration": dur_us },
                "target_timerange": { "start": start_us, "duration": dur_us },
            }));
        }

        if let Some(sub) = shot.subtitle_text.as_deref() {
            let trimmed = sub.trim();
            if !trimmed.is_empty() {
                let mat_id = format!("openflow-text-{idx}");
                texts.push(json!({
                    "id": mat_id,
                    "content": trimmed,
                    "type": "subtitle",
                }));
                text_segments.push(json!({
                    "id": format!("seg-t-{idx}"),
                    "material_id": format!("openflow-text-{idx}"),
                    "target_timerange": { "start": start_us, "duration": dur_us },
                }));
            }
        }
    }

    let mut tracks = vec![json!({
        "id": "track-video-1",
        "type": "video",
        "segments": video_segments,
    })];
    if !audio_segments.is_empty() {
        tracks.push(json!({
            "id": "track-audio-1",
            "type": "audio",
            "segments": audio_segments,
        }));
    }
    if !text_segments.is_empty() {
        tracks.push(json!({
            "id": "track-text-1",
            "type": "text",
            "segments": text_segments,
        }));
    }

    let doc = json!({
        "name": timeline.title,
        "fps": timeline.fps,
        "duration": timeline.total_duration_ms.saturating_mul(1000),
        "canvas_config": {
            "width": timeline.width,
            "height": timeline.height,
        },
        "materials": {
            "videos": videos,
            "audios": audios,
            "texts": texts,
        },
        "tracks": tracks,
    });

    serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".to_string())
}

fn ms_to_frames(ms: u64, fps: u32) -> u64 {
    let fps = fps.max(1) as u128;
    let frames = (ms as u128) * fps / 1000u128;
    u64::try_from(frames).unwrap_or(u64::MAX)
}

fn parse_resolution_dimensions(resolution: &str) -> (u32, u32) {
    let lower = resolution.to_ascii_lowercase();
    if let Some((w, h)) = lower.split_once('x')
        && let (Ok(w), Ok(h)) = (w.trim().parse::<u32>(), h.trim().parse::<u32>())
        && w > 0
        && h > 0
    {
        return (w, h);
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
    use super::*;

    fn sample_timeline() -> RoughCutTimeline {
        let snapshot = SemanticSnapshot::empty();
        let s1 = SymbolId::parse("shot_01").expect("valid");
        let s2 = SymbolId::parse("shot_02").expect("valid");
        let mut overlays = BTreeMap::new();
        overlays.insert(
            "shot_01".to_string(),
            ShotMediaOverlay {
                visual_path: Some("results/shot_01.mp4".into()),
                is_video: true,
                scratch_audio_path: Some("media/imports/line_01.wav".into()),
                duration_ms: Some(3000),
                subtitle_text: Some("雨夜街头，主角停下脚步。".into()),
                ..Default::default()
            },
        );
        overlays.insert(
            "shot_02".to_string(),
            ShotMediaOverlay {
                visual_path: Some("media/imports/shot_02_key.png".into()),
                is_video: false,
                duration_ms: Some(2000),
                ..Default::default()
            },
        );
        RoughCutTimeline::project("Ep01 Rough Cut", &snapshot, &[s1, s2], &overlays, 4000)
    }

    #[test]
    fn rough_cut_projects_timeline_and_cut_points() {
        let tl = sample_timeline();
        assert_eq!(tl.shots.len(), 2);
        assert_eq!(tl.total_duration_ms, 5000);
        assert_eq!(tl.cut_points.len(), 1);
        assert_eq!(tl.cut_points[0].left_tail_ref, "@{shot_01#last}");
        assert_eq!(tl.cut_points[0].right_head_ref, "@{shot_02#first}");
        assert!((tl.adopted_video_coverage() - 0.6).abs() < 0.01);
        assert_eq!(
            tl.shot_at_ms(3500).map(|s| s.node_id.as_str()),
            Some("shot_02")
        );
    }

    #[test]
    fn exporters_produce_valid_otio_fcpxml_and_capcut() {
        let tl = sample_timeline();

        let otio = export_otio_json(&tl);
        let parsed_otio: serde_json::Value = serde_json::from_str(&otio).expect("valid otio json");
        assert_eq!(parsed_otio["OTIO_SCHEMA"], "Timeline.1");

        let fcpxml = export_fcpxml(&tl);
        assert!(fcpxml.contains("<fcpxml version=\"1.10\">"));
        assert!(fcpxml.contains("results/shot_01.mp4"));
        assert!(fcpxml.contains("hasAudio=\"1\""));
        assert!(fcpxml.contains("lane=\"1\""));
        assert!(fcpxml.contains("line_01.wav"));

        let capcut = export_capcut_draft_json(&tl);
        let parsed_capcut: serde_json::Value =
            serde_json::from_str(&capcut).expect("valid capcut json");
        assert_eq!(parsed_capcut["duration"], 5_000_000);
        assert_eq!(parsed_capcut["tracks"].as_array().map(Vec::len), Some(3));
    }
}
