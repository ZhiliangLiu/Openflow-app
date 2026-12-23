use std::collections::{HashSet, VecDeque};
use std::str::FromStr;

use roxmltree::{Document, Node};
use serde::{Deserialize, Serialize};

use crate::compiler::MediaFactEntry;
use crate::contracts::{
    MediaType, NodeKey, SemanticSnapshot, SymbolId, SymbolRow, UsageOrigin,
};
use crate::schema::{GenerationKind, escape_xml_attribute};
use crate::syntax::{SelectorValue, TimeMilliseconds};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilmClip {
    pub order: usize,
    pub node_id: String,
    pub title: String,
    pub visual_path: String,
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub trim_start_ms: u64,
    #[serde(default)]
    pub trim_end_ms: Option<u64>,
    #[serde(default)]
    pub suggested_head_trim_frames: u32,
    #[serde(default)]
    pub freeze_pad_ms: u64,
}

impl FilmClip {
    pub fn effective_duration_ms(&self) -> Option<u64> {
        self.trim_end_ms
            .or(self.duration_ms)
            .map(|end| end.saturating_sub(self.trim_start_ms))
    }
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
        let (width, height) = film_dimensions(defaults.resolution(), defaults.aspect_ratio());

        let mut clips = Vec::new();
        let mut preceding: Option<&SymbolRow> = None;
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
            let facts = snapshot.facts().get(&visual_path);
            let duration_ms = facts
                .and_then(|entry| entry.duration())
                .map(TimeMilliseconds::get);
            let freeze_pad_ms = facts.map_or(0, |entry| freeze_pad_ms(entry, fps));
            let continues_preceding =
                preceding.is_some_and(|preceding| starts_on_last_frame(snapshot, row, preceding));
            preceding = Some(row);
            clips.push(FilmClip {
                order: clips.len(),
                node_id: shot_id.as_str().to_owned(),
                title,
                visual_path,
                duration_ms,
                trim_start_ms: 0,
                trim_end_ms: None,
                suggested_head_trim_frames: u32::from(continues_preceding),
                freeze_pad_ms,
            });
        }
        let total_duration_ms = clips
            .iter()
            .filter_map(FilmClip::effective_duration_ms)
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

pub const FILM_DOCUMENT_VERSION: u32 = 1;
const LOUDNESS_TARGET_OFF: &str = "off";

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FilmDocument {
    pub version: u32,
    pub clip_order: Vec<String>,
    pub excluded_nodes: Vec<String>,
    pub clip_trims: Vec<PersistedClipTrim>,
    pub tracks: FilmAudioTracks,
    pub mix: FilmMixSettings,
}

impl Default for FilmDocument {
    fn default() -> Self {
        Self {
            version: FILM_DOCUMENT_VERSION,
            clip_order: Vec::new(),
            excluded_nodes: Vec::new(),
            clip_trims: Vec::new(),
            tracks: FilmAudioTracks::default(),
            mix: FilmMixSettings::default(),
        }
    }
}

impl FilmDocument {
    pub fn audible(&self) -> Self {
        let mut tracks = self.tracks.clone();
        for track in FilmAudioTrack::ALL {
            for clip in tracks.clips_mut(track) {
                clip.title.clear();
                clip.duration_ms = None;
                clip.subtitle_text = None;
            }
        }
        Self {
            tracks,
            mix: FilmMixSettings {
                burn_subtitles: false,
                ..self.mix.clone()
            },
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct PersistedClipTrim {
    pub node_id: String,
    pub visual_path: String,
    pub trim_start_ms: u64,
    pub trim_end_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum FilmAudioTrack {
    #[default]
    Dialogue,
    Sfx,
    Bgm,
}

impl FilmAudioTrack {
    pub const ALL: [Self; 3] = [Self::Dialogue, Self::Sfx, Self::Bgm];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dialogue => "dialogue",
            Self::Sfx => "sfx",
            Self::Bgm => "bgm",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FilmAudioTracks {
    pub source_gain_tenths_db: i32,
    pub source_muted: bool,
    pub dialogue: Vec<FilmAudioClip>,
    pub sfx: Vec<FilmAudioClip>,
    pub bgm: Vec<FilmAudioClip>,
}

impl FilmAudioTracks {
    pub fn clips(&self, track: FilmAudioTrack) -> &Vec<FilmAudioClip> {
        match track {
            FilmAudioTrack::Dialogue => &self.dialogue,
            FilmAudioTrack::Sfx => &self.sfx,
            FilmAudioTrack::Bgm => &self.bgm,
        }
    }

    pub fn clips_mut(&mut self, track: FilmAudioTrack) -> &mut Vec<FilmAudioClip> {
        match track {
            FilmAudioTrack::Dialogue => &mut self.dialogue,
            FilmAudioTrack::Sfx => &mut self.sfx,
            FilmAudioTrack::Bgm => &mut self.bgm,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FilmAudioClip {
    pub id: String,
    pub node_id: Option<String>,
    pub audio_path: String,
    pub title: String,
    pub start_ms: u64,
    pub trim_start_ms: u64,
    pub trim_end_ms: Option<u64>,
    pub duration_ms: Option<u64>,
    pub gain_tenths_db: i32,
    pub fade_in_ms: u64,
    pub fade_out_ms: u64,
    pub subtitle_text: Option<String>,
}

impl FilmAudioClip {
    pub fn effective_duration_ms(&self) -> Option<u64> {
        self.trim_end_ms
            .into_iter()
            .chain(self.duration_ms)
            .min()
            .map(|end| end.saturating_sub(self.trim_start_ms))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FilmMixSettings {
    pub bgm_ducking_enabled: bool,
    pub bgm_ducking_tenths_db: i32,
    pub target_loudness_tenths_lufs: Option<i32>,
    pub burn_subtitles: bool,
}

impl Default for FilmMixSettings {
    fn default() -> Self {
        Self {
            bgm_ducking_enabled: true,
            bgm_ducking_tenths_db: -120,
            target_loudness_tenths_lufs: Some(-140),
            burn_subtitles: false,
        }
    }
}

pub fn parse_film_document(xml: &str) -> Result<FilmDocument, String> {
    let xml = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    let parsed = Document::parse(xml).map_err(|error| error.to_string())?;
    let film = parsed.root_element();
    if !film.has_tag_name("film") {
        return Err("expected a <film> root element".to_owned());
    }
    let version = required_attribute(film, "version")?;
    if version != FILM_DOCUMENT_VERSION.to_string() {
        return Err(format!("unsupported film version \"{version}\""));
    }
    let mut document = FilmDocument {
        clip_order: film_node_ids(film, "clip-order")?,
        excluded_nodes: film_node_ids(film, "excluded")?,
        ..FilmDocument::default()
    };
    for trim in film_section(film, "trims", "trim") {
        document.clip_trims.push(PersistedClipTrim {
            node_id: required_attribute(trim, "node")?.to_owned(),
            visual_path: required_attribute(trim, "path")?.to_owned(),
            trim_start_ms: attribute_or(trim, "start-ms", 0)?,
            trim_end_ms: optional_attribute(trim, "end-ms")?,
        });
    }
    if let Some(tracks) = film_child(film, "tracks") {
        document.tracks.source_gain_tenths_db = attribute_or(tracks, "source-gain-tenths-db", 0)?;
        document.tracks.source_muted = attribute_or(tracks, "source-muted", false)?;
        let mut clip_ids = HashSet::new();
        for track in FilmAudioTrack::ALL {
            for audio in film_section(tracks, track.as_str(), "audio") {
                let clip = parse_film_audio_clip(audio)?;
                if !clip_ids.insert(clip.id.clone()) {
                    return Err(format!("duplicate audio clip id \"{}\"", clip.id));
                }
                document.tracks.clips_mut(track).push(clip);
            }
        }
    }
    if let Some(mix) = film_child(film, "mix") {
        document.mix = parse_film_mix(mix)?;
    }
    Ok(document)
}

fn parse_film_audio_clip(audio: Node<'_, '_>) -> Result<FilmAudioClip, String> {
    Ok(FilmAudioClip {
        id: required_attribute(audio, "id")?.to_owned(),
        node_id: audio.attribute("node").map(str::to_owned),
        audio_path: required_attribute(audio, "path")?.to_owned(),
        title: audio.attribute("title").unwrap_or_default().to_owned(),
        start_ms: attribute_or(audio, "start-ms", 0)?,
        trim_start_ms: attribute_or(audio, "trim-start-ms", 0)?,
        trim_end_ms: optional_attribute(audio, "trim-end-ms")?,
        duration_ms: optional_attribute(audio, "duration-ms")?,
        gain_tenths_db: attribute_or(audio, "gain-tenths-db", 0)?,
        fade_in_ms: attribute_or(audio, "fade-in-ms", 0)?,
        fade_out_ms: attribute_or(audio, "fade-out-ms", 0)?,
        subtitle_text: audio.attribute("subtitle").map(str::to_owned),
    })
}

fn parse_film_mix(mix: Node<'_, '_>) -> Result<FilmMixSettings, String> {
    let defaults = FilmMixSettings::default();
    let target_loudness_tenths_lufs = match mix.attribute("target-loudness-tenths-lufs") {
        Some(LOUDNESS_TARGET_OFF) => None,
        Some(_) | None => optional_attribute(mix, "target-loudness-tenths-lufs")?
            .or(defaults.target_loudness_tenths_lufs),
    };
    if target_loudness_tenths_lufs.is_some_and(|target| !(-700..=-50).contains(&target)) {
        return Err("the loudness target must be between -70 and -5 LUFS".to_owned());
    }
    Ok(FilmMixSettings {
        bgm_ducking_enabled: attribute_or(mix, "bgm-ducking", defaults.bgm_ducking_enabled)?,
        bgm_ducking_tenths_db: attribute_or(
            mix,
            "bgm-ducking-tenths-db",
            defaults.bgm_ducking_tenths_db,
        )?,
        target_loudness_tenths_lufs,
        burn_subtitles: attribute_or(mix, "burn-subtitles", defaults.burn_subtitles)?,
    })
}

fn film_child<'a, 'input>(parent: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    parent.children().find(|child| child.has_tag_name(name))
}

fn film_section<'a, 'input>(
    parent: Node<'a, 'input>,
    section: &str,
    item: &str,
) -> Vec<Node<'a, 'input>> {
    film_child(parent, section)
        .map(|section| {
            section
                .children()
                .filter(|child| child.has_tag_name(item))
                .collect()
        })
        .unwrap_or_default()
}

fn film_node_ids(film: Node<'_, '_>, section: &str) -> Result<Vec<String>, String> {
    film_section(film, section, "clip")
        .into_iter()
        .map(|clip| required_attribute(clip, "node").map(str::to_owned))
        .collect()
}

fn required_attribute<'a>(node: Node<'a, '_>, name: &str) -> Result<&'a str, String> {
    node.attribute(name)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("<{}> requires \"{name}\"", node.tag_name().name()))
}

fn optional_attribute<T: FromStr>(node: Node<'_, '_>, name: &str) -> Result<Option<T>, String> {
    node.attribute(name)
        .map(|value| {
            value.parse::<T>().map_err(|_| {
                format!(
                    "<{}> has an invalid \"{name}\" value \"{value}\"",
                    node.tag_name().name()
                )
            })
        })
        .transpose()
}

fn attribute_or<T: FromStr>(node: Node<'_, '_>, name: &str, default: T) -> Result<T, String> {
    optional_attribute(node, name).map(|value| value.unwrap_or(default))
}

pub fn serialize_film_document(document: &FilmDocument) -> String {
    let mut xml = format!("<film version=\"{}\">\n", document.version);
    for (section, nodes) in [
        ("clip-order", &document.clip_order),
        ("excluded", &document.excluded_nodes),
    ] {
        xml.push_str(&format!("  <{section}>\n"));
        for node in nodes {
            xml.push_str("    <clip");
            push_attribute(&mut xml, "node", node);
            xml.push_str(" />\n");
        }
        xml.push_str(&format!("  </{section}>\n"));
    }
    xml.push_str("  <trims>\n");
    for trim in &document.clip_trims {
        xml.push_str("    <trim");
        push_attribute(&mut xml, "node", &trim.node_id);
        push_attribute(&mut xml, "path", &trim.visual_path);
        push_attribute(&mut xml, "start-ms", &trim.trim_start_ms.to_string());
        if let Some(end) = trim.trim_end_ms {
            push_attribute(&mut xml, "end-ms", &end.to_string());
        }
        xml.push_str(" />\n");
    }
    xml.push_str("  </trims>\n  <tracks");
    push_attribute(
        &mut xml,
        "source-gain-tenths-db",
        &document.tracks.source_gain_tenths_db.to_string(),
    );
    push_attribute(&mut xml, "source-muted", &document.tracks.source_muted.to_string());
    xml.push_str(">\n");
    for track in FilmAudioTrack::ALL {
        xml.push_str(&format!("    <{}>\n", track.as_str()));
        for clip in document.tracks.clips(track) {
            push_film_audio_clip(&mut xml, clip);
        }
        xml.push_str(&format!("    </{}>\n", track.as_str()));
    }
    xml.push_str("  </tracks>\n  <mix");
    push_attribute(
        &mut xml,
        "bgm-ducking",
        &document.mix.bgm_ducking_enabled.to_string(),
    );
    push_attribute(
        &mut xml,
        "bgm-ducking-tenths-db",
        &document.mix.bgm_ducking_tenths_db.to_string(),
    );
    push_attribute(
        &mut xml,
        "target-loudness-tenths-lufs",
        &document.mix
            .target_loudness_tenths_lufs
            .map_or_else(|| LOUDNESS_TARGET_OFF.to_owned(), |target| target.to_string()),
    );
    push_attribute(
        &mut xml,
        "burn-subtitles",
        &document.mix.burn_subtitles.to_string(),
    );
    xml.push_str(" />\n</film>\n");
    xml
}

fn push_film_audio_clip(xml: &mut String, clip: &FilmAudioClip) {
    xml.push_str("      <audio");
    push_attribute(xml, "id", &clip.id);
    if let Some(node_id) = &clip.node_id {
        push_attribute(xml, "node", node_id);
    }
    push_attribute(xml, "path", &clip.audio_path);
    push_attribute(xml, "title", &clip.title);
    push_attribute(xml, "start-ms", &clip.start_ms.to_string());
    push_attribute(xml, "trim-start-ms", &clip.trim_start_ms.to_string());
    if let Some(end) = clip.trim_end_ms {
        push_attribute(xml, "trim-end-ms", &end.to_string());
    }
    if let Some(duration) = clip.duration_ms {
        push_attribute(xml, "duration-ms", &duration.to_string());
    }
    push_attribute(xml, "gain-tenths-db", &clip.gain_tenths_db.to_string());
    push_attribute(xml, "fade-in-ms", &clip.fade_in_ms.to_string());
    push_attribute(xml, "fade-out-ms", &clip.fade_out_ms.to_string());
    if let Some(subtitle) = &clip.subtitle_text {
        push_attribute(xml, "subtitle", subtitle);
    }
    xml.push_str(" />\n");
}

fn push_attribute(xml: &mut String, name: &str, value: &str) {
    let printable = value
        .chars()
        .filter(|character| !character.is_control() || matches!(character, '\n' | '\r' | '\t'))
        .collect::<String>();
    let escaped = escape_xml_attribute(&printable)
        .replace('\n', "&#10;")
        .replace('\r', "&#13;")
        .replace('\t', "&#9;");
    xml.push_str(&format!(" {name}=\"{escaped}\""));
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

fn starts_on_last_frame(
    snapshot: &SemanticSnapshot,
    row: &SymbolRow,
    preceding: &SymbolRow,
) -> bool {
    snapshot.file_usages.get(row.file()).is_some_and(|usages| {
        usages.iter().any(|usage| {
            usage.origin() == UsageOrigin::Input
                && usage.role() == Some("first-frame")
                && usage.target().selector() == Some(SelectorValue::Last)
                && usage.target().members().is_empty()
                && usage.target().root() == Some(preceding.root())
                && usage.scope() == preceding.scope()
        })
    })
}

fn freeze_pad_ms(entry: &MediaFactEntry, fps: u32) -> u64 {
    let (Some(duration), Some(times)) = (entry.duration(), entry.frame_times()) else {
        return 0;
    };
    let [first, middle @ .., last] = times else {
        return 0;
    };
    let span = last.get().saturating_sub(first.get());
    let pictures_ms = span.saturating_add(span / (middle.len() as u64 + 1));
    let pad = duration.get().saturating_sub(pictures_ms);
    if pad.saturating_mul(u64::from(fps)) < 500 {
        0
    } else {
        pad
    }
}

fn film_dimensions(resolution: &str, aspect_ratio: &str) -> (u32, u32) {
    let resolution = resolution.trim().to_ascii_lowercase();
    if let Some(dimensions) = positive_pair(&resolution, 'x') {
        return dimensions;
    }
    let short_side = match resolution.as_str() {
        "4k" => 2160,
        "2k" => 1440,
        tier => tier
            .strip_suffix('p')
            .and_then(|digits| digits.parse::<u32>().ok())
            .filter(|short_side| *short_side > 0)
            .unwrap_or(1080),
    };
    let (ratio_width, ratio_height) = positive_pair(aspect_ratio, ':').unwrap_or((16, 9));
    let scale = f64::from(short_side) / f64::from(ratio_width.min(ratio_height));
    let even = |ratio_side: u32| ((f64::from(ratio_side) * scale / 2.0).round() as u32).max(1).saturating_mul(2);
    (even(ratio_width), even(ratio_height))
}

fn positive_pair(value: &str, separator: char) -> Option<(u32, u32)> {
    let (width, height) = value.split_once(separator)?;
    let width = width.trim().parse::<u32>().ok()?;
    let height = height.trim().parse::<u32>().ok()?;
    (width > 0 && height > 0).then_some((width, height))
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

    #[test]
    fn film_dimensions_follow_the_tier_and_the_aspect_ratio() {
        for (resolution, aspect_ratio, expected) in [
            ("1080p", "16:9", (1920, 1080)),
            ("1080p", "9:16", (1080, 1920)),
            ("720p", "9:16", (720, 1280)),
            ("1080p", "1:1", (1080, 1080)),
            ("1080p", "4:3", (1440, 1080)),
            ("1080p", "3:4", (1080, 1440)),
            ("1080p", "21:9", (2520, 1080)),
            ("2k", "9:16", (1440, 2560)),
            ("4K", "16:9", (3840, 2160)),
            ("480p", "16:9", (854, 480)),
            ("1080x1920", "16:9", (1080, 1920)),
            ("1080p", "adaptive", (1920, 1080)),
            ("unknown", "", (1920, 1080)),
        ] {
            assert_eq!(
                film_dimensions(resolution, aspect_ratio),
                expected,
                "{resolution} {aspect_ratio}"
            );
        }
    }

    #[test]
    fn film_timeline_projects_portrait_project_defaults() {
        let snapshot = update_snapshot(
            None,
            SemanticUpdate::new().with_defaults(
                CreativeDefaults::new("9:16", "1080p", 24, "en").expect("defaults"),
            ),
        );
        let timeline = FilmTimeline::project(&snapshot, &[]);
        assert_eq!((timeline.width, timeline.height), (1080, 1920));
    }

    fn joined_shots(second_inputs: &str) -> SemanticSnapshot {
        let mut update = SemanticUpdate::new().with_defaults(CreativeDefaults::default());
        for (id, inputs) in [("first", ""), ("second", second_inputs), ("third", "")] {
            update = update
                .with_file(file_delta(
                    &format!("canvases/main/nodes/{id}.xml"),
                    &format!("<video-gen id=\"{id}\" name=\"{id}\"><params provider=\"studio\" model=\"video-preview\" />{inputs}<prompt>clip</prompt></video-gen>"),
                ))
                .with_file(file_delta(
                    &format!("canvases/main/results/{id}.json"),
                    &format!("{{\"version\":2,\"node\":\"{id}\",\"src\":\"media/outputs/{id}.mp4\"}}"),
                ));
        }
        update_snapshot(None, update)
    }

    fn suggested_trims(snapshot: &SemanticSnapshot, order: &[&str]) -> Vec<u32> {
        let ordered = order
            .iter()
            .map(|id| SymbolId::parse(id).expect("symbol"))
            .collect::<Vec<_>>();
        FilmTimeline::project(snapshot, &ordered)
            .clips
            .iter()
            .map(|clip| clip.suggested_head_trim_frames)
            .collect()
    }

    #[test]
    fn head_trim_is_suggested_only_after_the_clip_whose_last_frame_starts_the_shot() {
        let joined =
            joined_shots("<inputs><ref role=\"first-frame\" target=\"first#last\" /></inputs>");
        assert_eq!(
            suggested_trims(&joined, &["first", "second", "third"]),
            vec![0, 1, 0]
        );
        assert_eq!(
            suggested_trims(&joined, &["first", "third", "second"]),
            vec![0, 0, 0]
        );
        for inputs in [
            "<inputs><ref role=\"first-frame\" target=\"first#first\" /></inputs>",
            "<inputs><ref role=\"reference-image\" target=\"first#last\" /></inputs>",
            "<inputs><ref role=\"sequence\" target=\"first\" /></inputs>",
        ] {
            assert_eq!(
                suggested_trims(&joined_shots(inputs), &["first", "second", "third"]),
                vec![0, 0, 0],
                "{inputs}"
            );
        }
    }

    #[test]
    fn effective_duration_subtracts_both_trim_points() {
        let mut clip = FilmClip {
            duration_ms: Some(3_000),
            ..FilmClip::default()
        };
        assert_eq!(clip.effective_duration_ms(), Some(3_000));
        clip.trim_start_ms = 500;
        assert_eq!(clip.effective_duration_ms(), Some(2_500));
        clip.trim_end_ms = Some(2_000);
        assert_eq!(clip.effective_duration_ms(), Some(1_500));
        clip.trim_start_ms = 4_000;
        assert_eq!(clip.effective_duration_ms(), Some(0));
        clip.trim_end_ms = None;
        clip.duration_ms = None;
        assert_eq!(clip.effective_duration_ms(), None);
    }

    #[test]
    fn stored_clips_without_trim_fields_still_load() {
        let clip: FilmClip = serde_json::from_str(
            "{\"order\":0,\"node_id\":\"a\",\"title\":\"A\",\"visual_path\":\"a.mp4\",\"duration_ms\":900}",
        )
        .expect("clip");
        assert_eq!(clip.trim_start_ms, 0);
        assert_eq!(clip.trim_end_ms, None);
        assert_eq!(clip.effective_duration_ms(), Some(900));
    }

    #[test]
    fn film_document_round_trips_every_field_with_escaped_text() {
        let document = FilmDocument {
            clip_order: vec!["shot_b".to_owned(), "shot_a".to_owned()],
            excluded_nodes: vec!["shot_a".to_owned()],
            clip_trims: vec![PersistedClipTrim {
                node_id: "shot_b".to_owned(),
                visual_path: "media/outputs/a & \"b\" <c>'s.mp4".to_owned(),
                trim_start_ms: 42,
                trim_end_ms: Some(1_900),
            }],
            tracks: FilmAudioTracks {
                source_gain_tenths_db: -60,
                source_muted: true,
                dialogue: vec![FilmAudioClip {
                    id: "voice-1".to_owned(),
                    node_id: Some("voice".to_owned()),
                    audio_path: "media/outputs/voice.wav".to_owned(),
                    title: "林月 <旁白>".to_owned(),
                    start_ms: 500,
                    trim_start_ms: 20,
                    trim_end_ms: Some(1_200),
                    duration_ms: Some(1_500),
                    gain_tenths_db: 15,
                    fade_in_ms: 10,
                    fade_out_ms: 30,
                    subtitle_text: Some("别走了\n\t\"留下来\" & 'wait'".to_owned()),
                }],
                sfx: vec![FilmAudioClip {
                    id: "rain-1".to_owned(),
                    audio_path: "media/outputs/rain.wav".to_owned(),
                    ..FilmAudioClip::default()
                }],
                bgm: Vec::new(),
            },
            mix: FilmMixSettings {
                bgm_ducking_enabled: false,
                bgm_ducking_tenths_db: -90,
                target_loudness_tenths_lufs: None,
                burn_subtitles: true,
            },
            ..FilmDocument::default()
        };
        let xml = serialize_film_document(&document);
        assert!(xml.starts_with("<film version=\"1\">"), "{xml}");
        assert_eq!(parse_film_document(&xml), Ok(document));
        assert_eq!(
            parse_film_document(&serialize_film_document(&FilmDocument::default())),
            Ok(FilmDocument::default())
        );
    }

    #[test]
    fn film_document_fills_missing_sections_with_defaults() {
        assert_eq!(
            parse_film_document("<film version=\"1\" />"),
            Ok(FilmDocument::default())
        );
        let mix = FilmMixSettings::default();
        assert!(mix.bgm_ducking_enabled && !mix.burn_subtitles);
        assert_eq!(mix.bgm_ducking_tenths_db, -120);
        assert_eq!(mix.target_loudness_tenths_lufs, Some(-140));
    }

    #[test]
    fn film_document_refuses_what_it_cannot_represent() {
        for xml in [
            "",
            "<timeline version=\"1\" />",
            "<film />",
            "<film version=\"2\" />",
            "<film version=\"1\"><trims><trim node=\"a\" path=\"a.mp4\" start-ms=\"-1\" /></trims></film>",
            "<film version=\"1\"><tracks><sfx><audio id=\"a\" /></sfx></tracks></film>",
            "<film version=\"1\"><tracks><sfx><audio id=\"a\" path=\"a.wav\" /></sfx><bgm><audio id=\"a\" path=\"b.wav\" /></bgm></tracks></film>",
            "<film version=\"1\"><mix target-loudness-tenths-lufs=\"0\" /></film>",
        ] {
            assert!(parse_film_document(xml).is_err(), "{xml}");
        }
    }

    #[test]
    fn audible_film_keeps_only_what_changes_the_sound() {
        let mut document = FilmDocument {
            clip_order: vec!["shot_a".to_owned()],
            ..FilmDocument::default()
        };
        document.mix.burn_subtitles = true;
        document.tracks.dialogue = vec![FilmAudioClip {
            id: "voice-1".to_owned(),
            audio_path: "voice.wav".to_owned(),
            title: "Voice".to_owned(),
            duration_ms: Some(900),
            subtitle_text: Some("Wait".to_owned()),
            ..FilmAudioClip::default()
        }];
        let audible = document.audible();
        assert!(audible.clip_order.is_empty() && !audible.mix.burn_subtitles);
        let mut relabelled = document.clone();
        relabelled.tracks.dialogue[0].duration_ms = None;
        relabelled.tracks.dialogue[0].subtitle_text = None;
        relabelled.tracks.dialogue[0].title.clear();
        assert_eq!(relabelled.audible(), audible);
        relabelled.tracks.dialogue[0].start_ms = 10;
        assert_ne!(relabelled.audible(), audible);
    }

    #[test]
    fn audio_clip_duration_never_exceeds_the_file() {
        let mut clip = FilmAudioClip {
            trim_start_ms: 200,
            trim_end_ms: Some(5_000),
            ..FilmAudioClip::default()
        };
        assert_eq!(clip.effective_duration_ms(), Some(4_800));
        clip.duration_ms = Some(1_000);
        assert_eq!(clip.effective_duration_ms(), Some(800));
        clip.trim_end_ms = None;
        clip.duration_ms = None;
        assert_eq!(clip.effective_duration_ms(), None);
    }

    #[test]
    fn freeze_padding_is_the_time_after_the_last_picture_frame() {
        let entry = |duration: u64, frames: &[u64]| {
            MediaFactEntry::new()
                .with_duration(TimeMilliseconds::new(duration))
                .with_frame_times(frames.iter().copied().map(TimeMilliseconds::new).collect())
        };
        assert_eq!(freeze_pad_ms(&entry(160, &[0, 40, 80, 120]), 25), 0);
        assert_eq!(freeze_pad_ms(&entry(170, &[0, 40, 80, 120]), 25), 0);
        assert_eq!(freeze_pad_ms(&entry(400, &[0, 40, 80, 120]), 25), 240);
        assert_eq!(freeze_pad_ms(&entry(400, &[0]), 25), 0);
        assert_eq!(
            freeze_pad_ms(
                &MediaFactEntry::new().with_duration(TimeMilliseconds::new(400)),
                25
            ),
            0
        );
    }
}
