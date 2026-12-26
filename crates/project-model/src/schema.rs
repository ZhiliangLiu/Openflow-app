use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use deunicode::deunicode;
use pinyin::ToPinyin;
use roxmltree::{Attribute, Document, Node, NodeType, ParsingOptions};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::contracts::{
    Diagnostic, DiagnosticCode, Parsed, RelatedLocation, SemanticSnapshot, Severity,
    SourceLocation, SymbolId, SymbolScope, TextEdit, is_valid_id,
};
use crate::syntax::{TimeMilliseconds, parse_time_literal};

pub const ENTITY_FILE_EXTENSION: &str = "xml";
pub const GENERATION_NODE_FILE_EXTENSION: &str = "xml";
pub const OUTPUT_MEDIA_FILE_EXTENSION: &str = "json";
pub const OUTPUT_RECORD_VERSION: u32 = 2;

pub const ALIAS_LIMIT: usize = 8;
const ALIAS_SCALAR_LIMIT: usize = 64;
const ID_BYTE_LIMIT: usize = 64;
const RANDOM_TOKEN_LENGTH: usize = 8;
const BASE32_ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz234567";
const RESERVED_IDS: [&str; 1] = ["default"];
const RESERVED_FILE_STEMS: [&str; 22] = [
    "aux", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9", "con", "lpt1",
    "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9", "nul", "prn",
];
const CREATIVE_PARAMETERS: [&str; 4] = ["aspect-ratio", "resolution", "fps", "language"];
const AUDIO_MODES: [&str; 3] = ["music", "sfx", "tts"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum EntityKind {
    Character,
    Location,
    Prop,
    Style,
    Voice,
    Other,
}

impl EntityKind {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "character" => Some(EntityKind::Character),
            "location" => Some(EntityKind::Location),
            "prop" => Some(EntityKind::Prop),
            "style" => Some(EntityKind::Style),
            "voice" => Some(EntityKind::Voice),
            "other" => Some(EntityKind::Other),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            EntityKind::Character => "character",
            EntityKind::Location => "location",
            EntityKind::Prop => "prop",
            EntityKind::Style => "style",
            EntityKind::Voice => "voice",
            EntityKind::Other => "other",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum GenerationKind {
    Image,
    Video,
    Audio,
}

impl GenerationKind {
    pub fn parse(tag_name: &str) -> Option<Self> {
        match tag_name {
            "image-gen" => Some(GenerationKind::Image),
            "video-gen" => Some(GenerationKind::Video),
            "audio-gen" => Some(GenerationKind::Audio),
            _ => None,
        }
    }

    pub fn tag_name(self) -> &'static str {
        match self {
            GenerationKind::Image => "image-gen",
            GenerationKind::Video => "video-gen",
            GenerationKind::Audio => "audio-gen",
        }
    }

    pub fn supports_time_markers(self) -> bool {
        match self {
            GenerationKind::Image => false,
            GenerationKind::Video | GenerationKind::Audio => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaBinding {
    id: SymbolId,
    source: String,
    name: Option<String>,
    aliases: Vec<String>,
}

impl MediaBinding {
    pub fn new(id: SymbolId, source: impl Into<String>) -> Self {
        Self {
            id,
            source: source.into(),
            name: None,
            aliases: Vec::new(),
        }
    }

    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn with_aliases(mut self, aliases: Vec<String>) -> Self {
        self.aliases = aliases;
        self
    }

    pub fn id(&self) -> &SymbolId {
        &self.id
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or(self.id.as_str())
    }

    pub fn aliases(&self) -> &[String] {
        &self.aliases
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variant {
    id: SymbolId,
    name: String,
    aliases: Vec<String>,
    description: String,
    anchors: BTreeMap<String, String>,
    media: Vec<MediaBinding>,
}

impl Variant {
    pub fn new(id: SymbolId, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            aliases: Vec::new(),
            description: String::new(),
            anchors: BTreeMap::new(),
            media: Vec::new(),
        }
    }

    pub fn base(name: impl Into<String>) -> Self {
        Self::new(
            SymbolId::from_valid(SymbolId::DEFAULT_VARIANT.to_owned()),
            name,
        )
    }

    pub fn with_aliases(mut self, aliases: Vec<String>) -> Self {
        self.aliases = aliases;
        self
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    pub fn with_anchor(mut self, lang: impl Into<String>, text: impl Into<String>) -> Self {
        self.anchors.insert(lang.into(), text.into());
        self
    }

    pub fn with_media(mut self, media: MediaBinding) -> Self {
        self.media.push(media);
        self
    }

    pub fn id(&self) -> &SymbolId {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn aliases(&self) -> &[String] {
        &self.aliases
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn anchor(&self, lang: &str) -> Option<&str> {
        self.anchors
            .get(lang)
            .map(String::as_str)
            .filter(|text| !text.trim().is_empty())
    }

    pub fn english_anchor(&self) -> Option<&str> {
        self.anchor("en")
    }

    pub fn media(&self) -> &[MediaBinding] {
        &self.media
    }

    pub fn primary_media(&self) -> Option<&MediaBinding> {
        self.media.first()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VoiceBinding {
    pub provider: String,
    pub voice_id: String,
    pub reference_audio: Option<String>,
    pub speech_rate: f32,
    pub pitch_semitones: f32,
    pub emotion_default: Option<String>,
}

impl Default for VoiceBinding {
    fn default() -> Self {
        Self {
            provider: String::new(),
            voice_id: String::new(),
            reference_audio: None,
            speech_rate: 1.0,
            pitch_semitones: 0.0,
            emotion_default: None,
        }
    }
}

impl VoiceBinding {
    pub fn to_xml_tag(&self) -> String {
        let speech_rate = if self.speech_rate.is_finite() {
            self.speech_rate.clamp(0.5, 2.0)
        } else {
            1.0
        };
        let pitch_semitones = if self.pitch_semitones.is_finite() {
            self.pitch_semitones.clamp(-12.0, 12.0)
        } else {
            0.0
        };
        let mut tag = format!(
            "<voice provider=\"{}\" voice-id=\"{}\" speech-rate=\"{:.2}\" pitch-semitones=\"{:.1}\"",
            escape_xml_attribute(&self.provider),
            escape_xml_attribute(&self.voice_id),
            speech_rate,
            pitch_semitones,
        );
        if let Some(ref_audio) = self.reference_audio.as_deref()
            && !ref_audio.is_empty()
        {
            tag.push_str(&format!(
                " reference-audio=\"{}\"",
                escape_xml_attribute(ref_audio)
            ));
        }
        if let Some(emotion) = self.emotion_default.as_deref()
            && !emotion.is_empty()
        {
            tag.push_str(&format!(
                " emotion-default=\"{}\"",
                escape_xml_attribute(emotion)
            ));
        }
        tag.push_str("/>");
        tag
    }

    pub fn parse_from_entity_xml(xml: &str) -> Result<Option<Self>, Diagnostic> {
        let xml = xml.strip_prefix('\u{feff}').unwrap_or(xml);
        let doc = Document::parse(xml).map_err(|_| {
            Diagnostic::new(
                DiagnosticCode::new("project_model.voice.invalid_xml"),
                Severity::Error,
                0..0,
                String::new(),
            )
            .with_field("voice")
            .with_expected("valid XML")
        })?;

        let Some(node) = doc.descendants().find(|node| node.has_tag_name("voice")) else {
            return Ok(None);
        };

        let provider = node.attribute("provider").unwrap_or("").trim().to_string();
        let voice_id = node.attribute("voice-id").unwrap_or("").trim().to_string();
        if provider.is_empty() || voice_id.is_empty() {
            return Err(Diagnostic::new(
                DiagnosticCode::new("project_model.voice.missing_attributes"),
                Severity::Error,
                node.range(),
                String::new(),
            )
            .with_field("voice")
            .with_expected("non-empty provider and voice-id attributes"));
        }

        let speech_rate = node
            .attribute("speech-rate")
            .and_then(|value| value.parse::<f32>().ok())
            .filter(|value| value.is_finite())
            .unwrap_or(1.0)
            .clamp(0.5, 2.0);
        let pitch_semitones = node
            .attribute("pitch-semitones")
            .and_then(|value| value.parse::<f32>().ok())
            .filter(|value| value.is_finite())
            .unwrap_or(0.0)
            .clamp(-12.0, 12.0);

        Ok(Some(Self {
            provider,
            voice_id,
            reference_audio: node
                .attribute("reference-audio")
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty()),
            speech_rate,
            pitch_semitones,
            emotion_default: node
                .attribute("emotion-default")
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty()),
        }))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entity {
    id: SymbolId,
    kind: EntityKind,
    name: String,
    aliases: Vec<String>,
    summary: Option<String>,
    voice: Option<VoiceBinding>,
    variants: Vec<Variant>,
}

impl Entity {
    pub fn new(
        id: SymbolId,
        kind: EntityKind,
        name: impl Into<String>,
        base_variant_name: impl Into<String>,
    ) -> Self {
        Self {
            id,
            kind,
            name: name.into(),
            aliases: Vec::new(),
            summary: None,
            voice: None,
            variants: vec![Variant::base(base_variant_name)],
        }
    }

    pub fn with_aliases(mut self, aliases: Vec<String>) -> Self {
        self.aliases = aliases;
        self
    }

    pub fn with_summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = Some(summary.into());
        self
    }

    pub fn with_voice(mut self, voice: VoiceBinding) -> Self {
        self.voice = Some(voice);
        self
    }

    pub fn voice(&self) -> Option<&VoiceBinding> {
        self.voice.as_ref()
    }

    pub fn with_variant(mut self, variant: Variant) -> Self {
        if variant.id.is_base_variant() {
            self.variants
                .retain(|existing| !existing.id.is_base_variant());
            self.variants.insert(0, variant);
        } else {
            self.variants.push(variant);
        }
        self
    }

    pub fn id(&self) -> &SymbolId {
        &self.id
    }

    pub fn kind(&self) -> EntityKind {
        self.kind
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn aliases(&self) -> &[String] {
        &self.aliases
    }

    pub fn summary(&self) -> Option<&str> {
        self.summary.as_deref()
    }

    pub fn variants(&self) -> &[Variant] {
        &self.variants
    }

    pub fn base_variant(&self) -> Option<&Variant> {
        self.variants
            .iter()
            .find(|variant| variant.id.is_base_variant())
    }

    pub fn to_xml(&self) -> String {
        let mut writer = XmlWriter::new();
        writer.open(
            0,
            "entity",
            &[
                ("id", self.id.as_str()),
                ("kind", self.kind.as_str()),
                ("name", &self.name),
            ],
        );
        for alias in &self.aliases {
            writer.text_element(1, "alias", alias);
        }
        if let Some(summary) = &self.summary {
            writer.text_element(1, "summary", summary);
        }
        if let Some(voice) = &self.voice
            && !voice.provider.trim().is_empty()
            && !voice.voice_id.trim().is_empty()
        {
            let speech_rate_val = if voice.speech_rate.is_finite() {
                voice.speech_rate.clamp(0.5, 2.0)
            } else {
                1.0
            };
            let pitch_val = if voice.pitch_semitones.is_finite() {
                voice.pitch_semitones.clamp(-12.0, 12.0)
            } else {
                0.0
            };
            let speech_rate = format!("{:.2}", speech_rate_val);
            let pitch_semitones = format!("{:.1}", pitch_val);
            let reference_audio = voice.reference_audio.as_deref().unwrap_or("");
            let emotion_default = voice.emotion_default.as_deref().unwrap_or("");
            let mut attributes = vec![
                ("provider", voice.provider.as_str()),
                ("voice-id", voice.voice_id.as_str()),
                ("speech-rate", speech_rate.as_str()),
                ("pitch-semitones", pitch_semitones.as_str()),
            ];
            if !reference_audio.is_empty() {
                attributes.push(("reference-audio", reference_audio));
            }
            if !emotion_default.is_empty() {
                attributes.push(("emotion-default", emotion_default));
            }
            writer.self_closing(1, "voice", &attributes);
        }
        let mut variants = self.base_variant().into_iter().chain(
            self.variants
                .iter()
                .filter(|variant| !variant.id.is_base_variant()),
        );
        if let Some(variant) = variants.next() {
            write_variant(&mut writer, variant);
        }
        for variant in variants {
            write_variant(&mut writer, variant);
        }
        writer.close(0, "entity");
        writer.finish()
    }
}

fn write_variant(writer: &mut XmlWriter, variant: &Variant) {
    writer.open(
        1,
        "variant",
        &[("id", variant.id.as_str()), ("name", &variant.name)],
    );
    for alias in &variant.aliases {
        writer.text_element(2, "alias", alias);
    }
    writer.text_element(2, "desc", &variant.description);
    for lang in variant.anchors.keys() {
        if let Some(text) = variant.anchor(lang) {
            writer.attributed_text_element(2, "anchor", &[("lang", lang.as_str())], text);
        }
    }
    for media in &variant.media {
        let mut attributes = vec![("id", media.id.as_str()), ("src", media.source.as_str())];
        if let Some(name) = &media.name {
            attributes.push(("name", name.as_str()));
        }
        if media.aliases.is_empty() {
            writer.self_closing(2, "media", &attributes);
        } else {
            writer.open(2, "media", &attributes);
            for alias in &media.aliases {
                writer.text_element(3, "alias", alias);
            }
            writer.close(2, "media");
        }
    }
    writer.close(1, "variant");
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenerationParams {
    attributes: BTreeMap<String, String>,
}

impl Default for GenerationParams {
    fn default() -> Self {
        Self::new()
    }
}

impl GenerationParams {
    pub fn new() -> Self {
        Self {
            attributes: BTreeMap::new(),
        }
    }

    pub fn with_attribute(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.attributes.insert(name.into(), value.into());
        self
    }

    pub fn provider(&self) -> Option<&str> {
        self.attributes.get("provider").map(String::as_str)
    }

    pub fn model(&self) -> Option<&str> {
        self.attributes.get("model").map(String::as_str)
    }

    pub fn audio_mode(&self) -> Option<&str> {
        self.attributes.get("mode").map(String::as_str)
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.attributes.get(name).map(String::as_str)
    }

    pub fn attributes(&self) -> &BTreeMap<String, String> {
        &self.attributes
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct GenerationRecipeAttribute {
    name: String,
    value: String,
    value_location: SourceLocation,
    attribute_location: SourceLocation,
}

impl GenerationRecipeAttribute {
    fn new(
        name: String,
        value: String,
        value_location: SourceLocation,
        attribute_location: SourceLocation,
    ) -> Self {
        Self {
            name,
            value,
            value_location,
            attribute_location,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn value_location(&self) -> &SourceLocation {
        &self.value_location
    }

    pub fn attribute_location(&self) -> &SourceLocation {
        &self.attribute_location
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct GenerationRecipeSource {
    params: SourceLocation,
    insertion: SourceLocation,
    attributes: Vec<GenerationRecipeAttribute>,
    prompt: SourceLocation,
    prompt_content: SourceLocation,
    prompt_self_closing: bool,
    prompt_metadata: PromptMetadata,
}

impl GenerationRecipeSource {
    pub fn params(&self) -> &SourceLocation {
        &self.params
    }

    pub fn insertion(&self) -> &SourceLocation {
        &self.insertion
    }

    pub fn attributes(&self) -> &[GenerationRecipeAttribute] {
        &self.attributes
    }

    pub fn prompt(&self) -> &SourceLocation {
        &self.prompt
    }

    pub fn prompt_content(&self) -> &SourceLocation {
        &self.prompt_content
    }

    pub fn prompt_self_closing(&self) -> bool {
        self.prompt_self_closing
    }

    pub fn prompt_metadata(&self) -> &PromptMetadata {
        &self.prompt_metadata
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputBinding {
    role: String,
    target: String,
}

impl InputBinding {
    pub fn new(role: impl Into<String>, target: impl Into<String>) -> Self {
        Self {
            role: role.into(),
            target: target.into(),
        }
    }

    pub fn role(&self) -> &str {
        &self.role
    }

    pub fn target(&self) -> &str {
        &self.target
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MarkerTime {
    Point(TimeMilliseconds),
    Interval {
        start: TimeMilliseconds,
        end: TimeMilliseconds,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimeMarker {
    id: SymbolId,
    name: String,
    aliases: Vec<String>,
    time: MarkerTime,
}

impl TimeMarker {
    pub fn new(id: SymbolId, name: impl Into<String>, time: MarkerTime) -> Self {
        Self {
            id,
            name: name.into(),
            aliases: Vec::new(),
            time,
        }
    }

    pub fn with_aliases(mut self, aliases: Vec<String>) -> Self {
        self.aliases = aliases;
        self
    }

    pub fn id(&self) -> &SymbolId {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn aliases(&self) -> &[String] {
        &self.aliases
    }

    pub fn time(&self) -> &MarkerTime {
        &self.time
    }
}

const PROMPT_CHECKS_ATTRIBUTE: &str = "checks";
const PROMPT_CHECKS_VERSION: &str = "1";
const KEEP_LANGUAGE_ATTRIBUTE: &str = "keep-language-for";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct PromptMetadata {
    checked: bool,
    keep_language_for: Option<String>,
}

impl PromptMetadata {
    pub fn with_checked(mut self) -> Self {
        self.checked = true;
        self
    }

    pub fn with_kept_language(mut self, provider: &str, model: &str) -> Self {
        self.keep_language_for = Some(prompt_model_key(provider, model));
        self
    }

    pub fn without_kept_language(mut self) -> Self {
        self.keep_language_for = None;
        self
    }

    pub fn is_checked(&self) -> bool {
        self.checked
    }

    pub fn keeps_language_for(&self, provider: &str, model: &str) -> bool {
        self.keep_language_for
            .as_deref()
            .is_some_and(|key| key == prompt_model_key(provider, model))
    }

    fn attributes(&self) -> Vec<(&'static str, &str)> {
        let mut attributes = Vec::new();
        if self.checked {
            attributes.push((PROMPT_CHECKS_ATTRIBUTE, PROMPT_CHECKS_VERSION));
        }
        if let Some(key) = &self.keep_language_for {
            attributes.push((KEEP_LANGUAGE_ATTRIBUTE, key.as_str()));
        }
        attributes
    }

    pub fn start_tag(&self) -> String {
        let mut writer = XmlWriter::new();
        writer.text.push_str("<prompt");
        writer.write_attributes(&self.attributes());
        writer.text.push('>');
        writer.finish()
    }
}

fn prompt_model_key(provider: &str, model: &str) -> String {
    format!("{provider}/{model}")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenerationNode {
    id: SymbolId,
    kind: GenerationKind,
    name: String,
    aliases: Vec<String>,
    locked: bool,
    params: GenerationParams,
    inputs: Vec<InputBinding>,
    prompt: String,
    prompt_metadata: PromptMetadata,
    markers: Vec<TimeMarker>,
}

impl GenerationNode {
    pub fn new(
        id: SymbolId,
        kind: GenerationKind,
        name: impl Into<String>,
        params: GenerationParams,
        prompt: impl Into<String>,
    ) -> Self {
        Self {
            id,
            kind,
            name: name.into(),
            aliases: Vec::new(),
            locked: false,
            params,
            inputs: Vec::new(),
            prompt: prompt.into(),
            prompt_metadata: PromptMetadata::default(),
            markers: Vec::new(),
        }
    }

    pub fn with_prompt_metadata(mut self, metadata: PromptMetadata) -> Self {
        self.prompt_metadata = metadata;
        self
    }

    pub fn with_aliases(mut self, aliases: Vec<String>) -> Self {
        self.aliases = aliases;
        self
    }

    pub fn with_locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }

    pub fn with_input(mut self, input: InputBinding) -> Self {
        self.inputs.push(input);
        self
    }

    pub fn with_marker(mut self, marker: TimeMarker) -> Self {
        self.markers.push(marker);
        self
    }

    pub fn id(&self) -> &SymbolId {
        &self.id
    }

    pub fn kind(&self) -> GenerationKind {
        self.kind
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn aliases(&self) -> &[String] {
        &self.aliases
    }

    pub fn locked(&self) -> bool {
        self.locked
    }

    pub fn params(&self) -> &GenerationParams {
        &self.params
    }

    pub fn inputs(&self) -> &[InputBinding] {
        &self.inputs
    }

    pub fn prompt(&self) -> &str {
        &self.prompt
    }

    pub fn prompt_metadata(&self) -> &PromptMetadata {
        &self.prompt_metadata
    }

    pub fn markers(&self) -> &[TimeMarker] {
        &self.markers
    }

    pub fn to_xml(&self) -> String {
        let mut writer = XmlWriter::new();
        let mut attributes = vec![("id", self.id.as_str()), ("name", self.name.as_str())];
        if self.locked {
            attributes.push(("locked", "true"));
        }
        writer.open(0, self.kind.tag_name(), &attributes);
        for alias in &self.aliases {
            writer.text_element(1, "alias", alias);
        }
        let parameters: Vec<(&str, &str)> = self
            .params
            .attributes
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        writer.self_closing(1, "params", &parameters);
        if !self.inputs.is_empty() {
            writer.open(1, "inputs", &[]);
            for input in &self.inputs {
                writer.self_closing(
                    2,
                    "ref",
                    &[("role", &input.role), ("target", &input.target)],
                );
            }
            writer.close(1, "inputs");
        }
        writer.attributed_text_element(
            1,
            "prompt",
            &self.prompt_metadata.attributes(),
            &self.prompt,
        );
        if !self.markers.is_empty() {
            writer.open(1, "markers", &[]);
            for marker in &self.markers {
                write_marker(&mut writer, marker);
            }
            writer.close(1, "markers");
        }
        writer.close(0, self.kind.tag_name());
        writer.finish()
    }
}

fn write_marker(writer: &mut XmlWriter, marker: &TimeMarker) {
    let mut attributes = vec![("id", marker.id.as_str()), ("name", marker.name.as_str())];
    let time_attributes: Vec<(&str, String)> = match &marker.time {
        MarkerTime::Point(point) => vec![("t", format!("{}ms", point.get()))],
        MarkerTime::Interval { start, end } => vec![
            ("start", format!("{}ms", start.get())),
            ("end", format!("{}ms", end.get())),
        ],
    };
    for (name, value) in &time_attributes {
        attributes.push((name, value.as_str()));
    }
    if marker.aliases.is_empty() {
        writer.self_closing(2, "marker", &attributes);
    } else {
        writer.open(2, "marker", &attributes);
        for alias in &marker.aliases {
            writer.text_element(3, "alias", alias);
        }
        writer.close(2, "marker");
    }
}

struct XmlWriter {
    text: String,
}

impl XmlWriter {
    fn new() -> Self {
        Self {
            text: String::new(),
        }
    }

    fn open(&mut self, depth: usize, name: &str, attributes: &[(&str, &str)]) {
        self.indent(depth);
        self.text.push('<');
        self.text.push_str(name);
        self.write_attributes(attributes);
        self.text.push_str(">\n");
    }

    fn self_closing(&mut self, depth: usize, name: &str, attributes: &[(&str, &str)]) {
        self.indent(depth);
        self.text.push('<');
        self.text.push_str(name);
        self.write_attributes(attributes);
        self.text.push_str(" />\n");
    }

    fn text_element(&mut self, depth: usize, name: &str, value: &str) {
        self.indent(depth);
        self.text.push('<');
        self.text.push_str(name);
        self.text.push('>');
        if value.is_empty() {
            self.text.pop();
            self.text.push_str(" />\n");
            return;
        }
        self.text.push_str(&escape_xml_text(value));
        self.text.push_str("</");
        self.text.push_str(name);
        self.text.push_str(">\n");
    }

    fn attributed_text_element(
        &mut self,
        depth: usize,
        name: &str,
        attributes: &[(&str, &str)],
        value: &str,
    ) {
        self.indent(depth);
        self.text.push('<');
        self.text.push_str(name);
        self.write_attributes(attributes);
        self.text.push('>');
        self.text.push_str(&escape_xml_text(value));
        self.text.push_str("</");
        self.text.push_str(name);
        self.text.push_str(">\n");
    }

    fn close(&mut self, depth: usize, name: &str) {
        self.indent(depth);
        self.text.push_str("</");
        self.text.push_str(name);
        self.text.push_str(">\n");
    }

    fn write_attributes(&mut self, attributes: &[(&str, &str)]) {
        for (name, value) in attributes {
            self.text.push(' ');
            self.text.push_str(name);
            self.text.push_str("=\"");
            self.text.push_str(&escape_xml_attribute(value));
            self.text.push('"');
        }
    }

    fn indent(&mut self, depth: usize) {
        for _ in 0..depth {
            self.text.push_str("  ");
        }
    }

    fn finish(self) -> String {
        self.text
    }
}

pub fn escape_xml_text(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            _ => escaped.push(character),
        }
    }
    escaped
}

pub fn escape_xml_attribute(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            _ => escaped.push(character),
        }
    }
    escaped
}

fn escape_json(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            '\u{8}' => escaped.push_str("\\b"),
            '\u{c}' => escaped.push_str("\\f"),
            character if character.is_control() => {
                escaped.push_str(&format!("\\u{:04x}", u32::from(character)));
            }
            character => escaped.push(character),
        }
    }
    escaped
}

pub fn parse_entity(source: &str, revision: &str) -> Parsed<Entity> {
    match parse_entity_inner(source, revision) {
        Ok(entity) => Parsed::valid(entity),
        Err(diagnostics) => Parsed::invalid(diagnostics),
    }
}

pub fn parse_generation_node(source: &str, revision: &str) -> Parsed<GenerationNode> {
    match parse_generation_node_inner(source, revision) {
        Ok(node) => Parsed::valid(node),
        Err(diagnostics) => Parsed::invalid(diagnostics),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct GenerationInputsSlot {
    range: Range<usize>,
    present: bool,
}

impl GenerationInputsSlot {
    pub fn range(&self) -> Range<usize> {
        self.range.clone()
    }

    pub fn present(&self) -> bool {
        self.present
    }
}

pub fn generation_inputs_slot(source: &str, revision: &str) -> Option<GenerationInputsSlot> {
    let (document, context) = parse_document(source, revision).ok()?;
    let root = document.root_element();
    if let Some(inputs) = root
        .children()
        .find(|child| child.is_element() && child.tag_name().name() == "inputs")
    {
        return Some(GenerationInputsSlot {
            range: context.full_range(inputs.range()),
            present: true,
        });
    }
    let prompt = root
        .children()
        .find(|child| child.is_element() && child.tag_name().name() == "prompt")?;
    let start = context
        .full_range(start_tag_range(context.text, prompt))
        .start;
    Some(GenerationInputsSlot {
        range: start..start,
        present: false,
    })
}

pub fn parse_generation_recipe_source(
    path: &str,
    source: &str,
    revision: &str,
) -> Parsed<GenerationRecipeSource> {
    let node = parse_generation_node(source, revision);
    let Some(prompt_metadata) = node.value().map(|node| node.prompt_metadata().clone()) else {
        return Parsed::invalid(node.diagnostics().to_vec());
    };
    let (document, context) = match parse_document(source, revision) {
        Ok(parsed) => parsed,
        Err(diagnostics) => return Parsed::invalid(diagnostics),
    };
    let root = document.root_element();
    let params = root
        .children()
        .find(|child| child.is_element() && child.tag_name().name() == "params");
    let prompt = root
        .children()
        .find(|child| child.is_element() && child.tag_name().name() == "prompt");
    let (Some(params), Some(prompt)) = (params, prompt) else {
        return Parsed::invalid(Vec::new());
    };
    let insertion = insertion_point(context.text, params);
    let start_tag = start_tag_range(context.text, prompt);
    let prompt_self_closing = context
        .text
        .get(start_tag.start..start_tag.end.saturating_sub(1))
        .is_some_and(|tag| tag.trim_end().ends_with('/'));
    let prompt_content = if prompt_self_closing {
        start_tag.end..start_tag.end
    } else {
        let close = context
            .text
            .get(start_tag.end..prompt.range().end)
            .and_then(|text| text.rfind("</prompt"))
            .map(|offset| start_tag.end + offset);
        let Some(close) = close else {
            return Parsed::invalid(Vec::new());
        };
        start_tag.end..close
    };
    let attributes = params
        .attributes()
        .map(|attribute| {
            GenerationRecipeAttribute::new(
                attribute.name().to_owned(),
                attribute.value().to_owned(),
                SourceLocation::new(path, context.full_range(attribute.range_value()), revision),
                SourceLocation::new(path, context.full_range(attribute.range()), revision),
            )
        })
        .collect();
    Parsed::valid(GenerationRecipeSource {
        params: SourceLocation::new(path, context.full_range(params.range()), revision),
        insertion: SourceLocation::new(path, context.full_range(insertion), revision),
        attributes,
        prompt: SourceLocation::new(path, context.full_range(prompt.range()), revision),
        prompt_content: SourceLocation::new(path, context.full_range(prompt_content), revision),
        prompt_self_closing,
        prompt_metadata,
    })
}

struct ParseContext<'a> {
    revision: &'a str,
    text: &'a str,
    offset: usize,
    diagnostics: Vec<Diagnostic>,
}

impl<'a> ParseContext<'a> {
    fn new(revision: &'a str, text: &'a str, offset: usize) -> Self {
        Self {
            revision,
            text,
            offset,
            diagnostics: Vec::new(),
        }
    }

    fn full_range(&self, range: Range<usize>) -> Range<usize> {
        range.start + self.offset..range.end + self.offset
    }

    fn push(
        &mut self,
        code: DiagnosticCode,
        severity: Severity,
        range: Range<usize>,
        field: Option<&str>,
        expected: Option<&str>,
    ) {
        let mut diagnostic = Diagnostic::new(code, severity, self.full_range(range), self.revision);
        if let Some(field) = field {
            diagnostic = diagnostic.with_field(field);
        }
        if let Some(expected) = expected {
            diagnostic = diagnostic.with_expected(expected);
        }
        self.diagnostics.push(diagnostic);
    }

    fn error(
        &mut self,
        code: DiagnosticCode,
        range: Range<usize>,
        field: Option<&str>,
        expected: Option<&str>,
    ) {
        self.push(code, Severity::Error, range, field, expected);
    }

    fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(Diagnostic::has_error)
    }
}

fn strip_bom(source: &str) -> (&str, usize) {
    match source.strip_prefix('\u{feff}') {
        Some(text) => (text, '\u{feff}'.len_utf8()),
        None => (source, 0),
    }
}

fn parse_document<'a>(
    source: &'a str,
    revision: &'a str,
) -> Result<(Document<'a>, ParseContext<'a>), Vec<Diagnostic>> {
    let (text, offset) = strip_bom(source);
    let options = ParsingOptions {
        allow_dtd: false,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(text, options)
        .map_err(|error| vec![syntax_diagnostic(source, text, offset, revision, &error)])?;
    let mut context = ParseContext::new(revision, text, offset);
    for node in document.descendants() {
        match node.node_type() {
            NodeType::Root | NodeType::Text | NodeType::Comment => {}
            NodeType::PI => context.error(
                DiagnosticCode::INVALID_XML,
                node.range(),
                Some("xml"),
                Some("no-processing-instruction"),
            ),
            NodeType::Element => {
                if node.tag_name().namespace().is_some() {
                    context.error(
                        DiagnosticCode::INVALID_XML,
                        node.range(),
                        Some("xml"),
                        Some("no-namespace"),
                    );
                }
                for attribute in node.attributes() {
                    if attribute.namespace().is_some() {
                        context.error(
                            DiagnosticCode::INVALID_XML,
                            attribute.range_qname(),
                            Some("xml"),
                            Some("no-namespace"),
                        );
                    }
                }
            }
        }
    }
    let mut declared_namespaces: BTreeSet<(Option<&str>, &str)> = BTreeSet::new();
    for node in document.descendants().filter(|node| node.is_element()) {
        for namespace in node.namespaces() {
            if namespace.name() == Some("xml")
                && namespace.uri() == "http://www.w3.org/XML/1998/namespace"
            {
                continue;
            }
            if declared_namespaces.insert((namespace.name(), namespace.uri())) {
                context.error(
                    DiagnosticCode::INVALID_XML,
                    start_tag_range(text, node),
                    Some("xml"),
                    Some("no-namespace"),
                );
            }
        }
    }
    if context.has_errors() {
        return Err(context.diagnostics);
    }
    Ok((document, context))
}

fn syntax_diagnostic(
    source: &str,
    text: &str,
    offset: usize,
    revision: &str,
    error: &roxmltree::Error,
) -> Diagnostic {
    let position = offset
        .saturating_add(text_position_offset(text, error.pos()))
        .min(source.len());
    let start = char_boundary_at_or_before(source, position);
    let end = source
        .get(start..)
        .and_then(|rest| rest.chars().next())
        .map_or(start, |character| start + character.len_utf8());
    let mut diagnostic = Diagnostic::new(
        DiagnosticCode::INVALID_XML,
        Severity::Error,
        start..end,
        revision,
    )
    .with_field("xml")
    .with_expected("well-formed-xml");
    let error_position = text_position_offset(text, error.pos());
    if let Some(fix) = unescaped_entity_fix(text, offset, error_position) {
        diagnostic = diagnostic.with_fix(fix);
    }
    diagnostic
}

fn text_position_offset(text: &str, position: roxmltree::TextPos) -> usize {
    let target_row = usize::try_from(position.row.saturating_sub(1)).unwrap_or_default();
    let target_column = usize::try_from(position.col.saturating_sub(1)).unwrap_or_default();
    let mut current_row: usize = 0;
    let mut line_start: usize = 0;
    for (index, byte) in text.bytes().enumerate() {
        if byte == b'\n' {
            if current_row == target_row {
                return line_start.saturating_add(char_column_offset(
                    text,
                    line_start,
                    index,
                    target_column,
                ));
            }
            current_row += 1;
            line_start = index + 1;
        }
    }
    if current_row == target_row {
        line_start.saturating_add(char_column_offset(
            text,
            line_start,
            text.len(),
            target_column,
        ))
    } else {
        text.len()
    }
}

fn char_column_offset(text: &str, start: usize, end: usize, column: usize) -> usize {
    let Some(line) = text.get(start..end) else {
        return 0;
    };
    line.char_indices()
        .nth(column)
        .map_or(line.len(), |(index, _)| index)
}

fn char_boundary_at_or_before(source: &str, position: usize) -> usize {
    let mut boundary = position.min(source.len());
    while boundary > 0 && !source.is_char_boundary(boundary) {
        boundary -= 1;
    }
    boundary
}

fn unescaped_entity_fix(text: &str, offset: usize, position: usize) -> Option<TextEdit> {
    let mut candidates = Vec::new();
    if position < text.len() {
        candidates.push(position);
    }
    for (index, character) in text.char_indices() {
        if candidates.len() >= 9 {
            break;
        }
        if (character == '&' || character == '<') && index != position {
            candidates.push(index);
        }
    }
    for index in candidates {
        let replacement = match text.as_bytes().get(index) {
            Some(b'&') => "&amp;",
            Some(b'<') => "&lt;",
            _ => continue,
        };
        if !inside_text_field(text, index) {
            continue;
        }
        let mut candidate = String::with_capacity(text.len() + replacement.len());
        candidate.push_str(text.get(..index)?);
        candidate.push_str(replacement);
        candidate.push_str(text.get(index + 1..)?);
        if Document::parse_with_options(&candidate, ParsingOptions::default()).is_ok() {
            return Some(TextEdit::new(
                offset + index..offset + index + 1,
                replacement,
            ));
        }
    }
    None
}

fn inside_text_field(text: &str, index: usize) -> bool {
    let Some(prefix) = text.get(..index) else {
        return false;
    };
    let Some(open) = prefix.rfind('<') else {
        return false;
    };
    let Some(tail) = prefix.get(open + 1..) else {
        return false;
    };
    let name: String = tail
        .chars()
        .take_while(|character| character.is_ascii_alphanumeric() || *character == '-')
        .collect();
    matches!(name.as_str(), "prompt" | "desc" | "anchor")
}

fn start_tag_range(source: &str, element: Node<'_, '_>) -> Range<usize> {
    let start = element.range().start;
    let Some(tail) = source.get(start..element.range().end) else {
        return start..start;
    };
    let mut quote = None;
    for (index, character) in tail.char_indices() {
        match character {
            '"' | '\'' => match quote {
                Some(active) if active == character => quote = None,
                Some(_) => {}
                None => quote = Some(character),
            },
            '>' if quote.is_none() => return start..start + index + 1,
            _ => {}
        }
    }
    start..start
}

fn insertion_point(text: &str, element: Node<'_, '_>) -> Range<usize> {
    let range = start_tag_range(text, element);
    let mut point = range.end.saturating_sub(1);
    if point > 0 && text.as_bytes().get(point - 1) == Some(&b'/') {
        point -= 1;
    }
    point..point
}

fn collect_attributes<'a, 'input>(
    element: Node<'a, 'input>,
    allowed: &[&str],
    field_prefix: &str,
    context: &mut ParseContext<'_>,
) -> BTreeMap<String, Attribute<'a, 'input>> {
    let mut attributes = BTreeMap::new();
    for attribute in element.attributes() {
        let name = attribute.name();
        if !allowed.contains(&name) {
            context.error(
                DiagnosticCode::UNKNOWN_ATTRIBUTE,
                attribute.range_qname(),
                Some(format!("{field_prefix}.{name}").as_str()),
                None,
            );
            continue;
        }
        attributes.insert(name.to_owned(), attribute);
    }
    attributes
}

fn required_attribute<'a, 'input>(
    attributes: &BTreeMap<String, Attribute<'a, 'input>>,
    name: &str,
    field: &str,
    text: &str,
    element: Node<'a, 'input>,
    context: &mut ParseContext<'_>,
) -> Option<Attribute<'a, 'input>> {
    match attributes.get(name) {
        Some(attribute) => Some(*attribute),
        None => {
            context.error(
                DiagnosticCode::INVALID_XML,
                insertion_point(text, element),
                Some(field),
                Some(name),
            );
            None
        }
    }
}

fn parse_id_attribute(
    attribute: &Attribute<'_, '_>,
    field: &str,
    allow_default: bool,
    context: &mut ParseContext<'_>,
) -> Option<SymbolId> {
    match SymbolId::parse(attribute.value()) {
        Ok(id) if allow_default || !id.is_base_variant() => Some(id),
        Ok(_) => {
            context.error(
                DiagnosticCode::INVALID_XML,
                attribute.range_value(),
                Some(field),
                Some("non-reserved-id"),
            );
            None
        }
        Err(_) => {
            context.error(
                DiagnosticCode::INVALID_XML,
                attribute.range_value(),
                Some(field),
                Some("id"),
            );
            None
        }
    }
}

fn parse_bool_attribute(
    attribute: &Attribute<'_, '_>,
    field: &str,
    context: &mut ParseContext<'_>,
) -> Option<bool> {
    match attribute.value() {
        "true" => Some(true),
        "false" => Some(false),
        _ => {
            context.error(
                DiagnosticCode::INVALID_XML,
                attribute.range_value(),
                Some(field),
                Some("true|false"),
            );
            None
        }
    }
}

fn parse_required_name(
    attribute: &Attribute<'_, '_>,
    field: &str,
    context: &mut ParseContext<'_>,
) -> Option<String> {
    if let Some(violation) = display_name_violation(attribute.value()) {
        context.error(
            DiagnosticCode::INVALID_XML,
            attribute.range_value(),
            Some(field),
            Some(violation.expected()),
        );
        return None;
    }
    Some(attribute.value().to_owned())
}

fn reject_attributes(element: Node<'_, '_>, field: &str, context: &mut ParseContext<'_>) {
    for attribute in element.attributes() {
        context.error(
            DiagnosticCode::INVALID_XML,
            attribute.range_qname(),
            Some(field),
            Some("no-attributes"),
        );
    }
}

fn reject_unexpected_children(
    element: Node<'_, '_>,
    allowed: &[&str],
    field: &str,
    expected: &str,
    context: &mut ParseContext<'_>,
) {
    for child in element.children().filter(|child| child.is_element()) {
        if !allowed.contains(&child.tag_name().name()) {
            context.error(
                DiagnosticCode::INVALID_XML,
                child.range(),
                Some(field),
                Some(expected),
            );
        }
    }
}

fn reject_stray_text(element: Node<'_, '_>, context: &mut ParseContext<'_>) {
    for child in element.children() {
        if child.is_text() && !child.text().unwrap_or_default().trim().is_empty() {
            context.error(
                DiagnosticCode::INVALID_XML,
                child.range(),
                Some("xml"),
                Some("element"),
            );
        }
    }
}

fn element_text(
    element: Node<'_, '_>,
    field: &str,
    context: &mut ParseContext<'_>,
) -> Option<String> {
    if let Some(attribute) = element.attributes().next() {
        context.error(
            DiagnosticCode::INVALID_XML,
            attribute.range_qname(),
            Some(field),
            Some("plain-text"),
        );
        return None;
    }
    plain_text(element, field, context)
}

fn plain_text(
    element: Node<'_, '_>,
    field: &str,
    context: &mut ParseContext<'_>,
) -> Option<String> {
    let mut value = String::new();
    let mut plain = true;
    for child in element.children() {
        match child.node_type() {
            NodeType::Text => value.push_str(child.text().unwrap_or_default()),
            NodeType::Element => {
                plain = false;
                context.error(
                    DiagnosticCode::INVALID_XML,
                    child.range(),
                    Some(field),
                    Some("plain-text"),
                );
            }
            NodeType::Comment | NodeType::PI | NodeType::Root => {}
        }
    }
    plain.then_some(value)
}

fn read_alias_elements(
    element: Node<'_, '_>,
    context: &mut ParseContext<'_>,
) -> Vec<(String, Range<usize>)> {
    let mut aliases = Vec::new();
    for child in element.children().filter(|child| child.is_element()) {
        if child.tag_name().name() != "alias" {
            continue;
        }
        if let Some(value) = element_text(child, "alias", context) {
            aliases.push((value, text_content_range(child)));
        }
    }
    aliases
}

fn text_content_range(element: Node<'_, '_>) -> Range<usize> {
    let mut start = None;
    let mut end = 0;
    for child in element.children().filter(|child| child.is_text()) {
        let range = child.range();
        if start.is_none() {
            start = Some(range.start);
        }
        end = range.end;
    }
    match start {
        Some(start) => start..end,
        None => element.range(),
    }
}

fn validate_alias_sequence(
    aliases: &[(String, Range<usize>)],
    field_prefix: &str,
    context: &mut ParseContext<'_>,
) {
    for (index, (value, range)) in aliases.iter().enumerate() {
        if let Some(violation) = alias_value_violation(value) {
            context.error(
                DiagnosticCode::INVALID_ALIAS,
                range.clone(),
                Some(format!("{field_prefix}[{}]", index + 1).as_str()),
                Some(violation.expected()),
            );
        }
    }
    if aliases.len() > ALIAS_LIMIT
        && let Some((_, range)) = aliases.get(ALIAS_LIMIT)
    {
        context.error(
            DiagnosticCode::INVALID_ALIAS,
            range.clone(),
            Some(field_prefix),
            Some("at-most-8-aliases"),
        );
    }
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for (index, (value, range)) in aliases.iter().enumerate() {
        let normalized = normalize_search_text(value);
        if seen.insert(normalized, index).is_some() {
            context.error(
                DiagnosticCode::INVALID_ALIAS,
                range.clone(),
                Some(format!("{field_prefix}[{}]", index + 1).as_str()),
                Some("unique-alias"),
            );
        }
    }
}

fn alias_value_violation(value: &str) -> Option<AliasViolation> {
    validate_alias_value(value).err()
}

fn alias_values(aliases: &[(String, Range<usize>)]) -> Vec<String> {
    aliases.iter().map(|(value, _)| value.clone()).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DisplayNameViolation {
    Empty,
    ControlCharacter,
}

impl DisplayNameViolation {
    fn expected(self) -> &'static str {
        match self {
            DisplayNameViolation::Empty => "non-empty-single-line-text",
            DisplayNameViolation::ControlCharacter => "single-line-text-without-control-characters",
        }
    }
}

fn display_name_violation(value: &str) -> Option<DisplayNameViolation> {
    if value.trim().is_empty() {
        return Some(DisplayNameViolation::Empty);
    }
    if value.chars().any(char::is_control) {
        return Some(DisplayNameViolation::ControlCharacter);
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AliasViolation {
    Empty,
    TooLong,
    ControlCharacter,
    TooMany,
    Duplicate,
}

impl AliasViolation {
    pub fn expected(self) -> &'static str {
        match self {
            AliasViolation::Empty => "non-empty-alias",
            AliasViolation::TooLong => "at-most-64-scalars",
            AliasViolation::ControlCharacter => "single-line-text-without-control-characters",
            AliasViolation::TooMany => "at-most-8-aliases",
            AliasViolation::Duplicate => "unique-alias",
        }
    }
}

pub fn validate_alias_value(value: &str) -> Result<(), AliasViolation> {
    let trimmed = value.trim();
    let scalars = trimmed.chars().count();
    if scalars == 0 {
        return Err(AliasViolation::Empty);
    }
    if scalars > ALIAS_SCALAR_LIMIT {
        return Err(AliasViolation::TooLong);
    }
    if value.chars().any(char::is_control) {
        return Err(AliasViolation::ControlCharacter);
    }
    Ok(())
}

pub fn validate_alias_list(values: &[String]) -> Result<(), AliasViolation> {
    if values.len() > ALIAS_LIMIT {
        return Err(AliasViolation::TooMany);
    }
    let mut seen = BTreeSet::new();
    for value in values {
        validate_alias_value(value)?;
        if !seen.insert(normalize_search_text(value)) {
            return Err(AliasViolation::Duplicate);
        }
    }
    Ok(())
}

pub fn normalize_search_text(value: &str) -> String {
    value.trim().nfc().collect::<String>().to_lowercase()
}

pub fn transliterate(name: &str) -> Option<String> {
    let normalized: String = name.nfc().collect();
    let mut words: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut class = None;
    for character in normalized.chars() {
        if let Some(pinyin) = character.to_pinyin() {
            if class != Some(true) {
                push_word(&mut words, &mut current);
            }
            class = Some(true);
            current.push_str(pinyin.plain());
        } else if character.is_alphanumeric() {
            if class != Some(false) {
                push_word(&mut words, &mut current);
            }
            class = Some(false);
            current.push(character);
        } else {
            push_word(&mut words, &mut current);
            class = None;
        }
    }
    push_word(&mut words, &mut current);
    let mut converted = Vec::new();
    for word in words {
        let ascii = if word.is_ascii() {
            word.to_ascii_lowercase()
        } else {
            deunicode(&word).to_lowercase()
        };
        let cleaned: String = ascii
            .chars()
            .filter(|character| character.is_ascii_alphanumeric())
            .collect();
        if !cleaned.is_empty() {
            converted.push(cleaned);
        }
    }
    if converted.is_empty() {
        None
    } else {
        Some(converted.join("-"))
    }
}

fn push_word(words: &mut Vec<String>, current: &mut String) {
    if !current.is_empty() {
        words.push(std::mem::take(current));
    }
}

pub fn generate_id(name: &str, category: &str, occupied: &BTreeSet<SymbolId>) -> SymbolId {
    let prefix = sanitized_category(category);
    let base = truncate_id(&transliterated_base(name, &prefix));
    let candidate = allocate(&base, &prefix, &|value| {
        occupied.iter().any(|id| id.as_str() == value)
    });
    SymbolId::from_valid(candidate)
}

pub fn generate_scoped_id(
    name: &str,
    category: &str,
    scope: &SymbolScope,
    snapshot: &SemanticSnapshot,
) -> SymbolId {
    let occupied = snapshot
        .root_rows
        .keys()
        .filter(|key| match scope {
            SymbolScope::Global => true,
            SymbolScope::Canvas(_) | SymbolScope::Scratch(_) => {
                key.scope() == &SymbolScope::Global || key.scope() == scope
            }
        })
        .map(|key| key.id().clone())
        .collect::<BTreeSet<_>>();
    generate_id(name, category, &occupied)
}

pub fn ascii_short_name(name: &str, occupied: &BTreeSet<String>) -> String {
    let base = truncate_id(&transliterated_base(name, "project"));
    allocate(&base, "project", &|value| occupied.contains(value))
}

fn sanitized_category(category: &str) -> String {
    let cleaned: String = category
        .chars()
        .filter(|character| character.is_ascii_alphanumeric() || *character == '-')
        .map(|character| character.to_ascii_lowercase())
        .collect();
    let cleaned = cleaned.trim_matches('-').to_owned();
    match cleaned.bytes().next() {
        Some(first) if first.is_ascii_lowercase() => cleaned,
        Some(_) => {
            let mut prefixed = String::from("object-");
            prefixed.push_str(&cleaned);
            prefixed
        }
        None => String::from("object"),
    }
}

fn transliterated_base(name: &str, prefix: &str) -> String {
    let Some(words) = transliterate(name) else {
        return format!("{prefix}-{}", random_token());
    };
    let needs_prefix = !words
        .bytes()
        .next()
        .is_some_and(|byte| byte.is_ascii_lowercase())
        || is_reserved_file_stem(&words)
        || RESERVED_IDS.contains(&words.as_str());
    if needs_prefix {
        format!("{prefix}-{words}")
    } else {
        words
    }
}

fn is_reserved_file_stem(value: &str) -> bool {
    RESERVED_FILE_STEMS.contains(&value)
}

fn allocate(base: &str, fallback_prefix: &str, is_occupied: &dyn Fn(&str) -> bool) -> String {
    if is_free(base, is_occupied) {
        return base.to_owned();
    }
    for index in 2..=u32::MAX {
        let suffix = format!("-{index}");
        let candidate = with_suffix(base, &suffix);
        if is_free(&candidate, is_occupied) {
            return candidate;
        }
    }
    loop {
        let candidate = format!("{fallback_prefix}-{}", random_token());
        if is_free(&candidate, is_occupied) {
            return candidate;
        }
    }
}

fn is_free(candidate: &str, is_occupied: &dyn Fn(&str) -> bool) -> bool {
    !RESERVED_IDS.contains(&candidate) && !is_occupied(candidate)
}

fn truncate_id(value: &str) -> String {
    let truncated = value
        .get(..ID_BYTE_LIMIT.min(value.len()))
        .unwrap_or(value)
        .trim_end_matches('-');
    if truncated.is_empty() {
        String::from("object")
    } else {
        truncated.to_owned()
    }
}

fn with_suffix(base: &str, suffix: &str) -> String {
    let available = ID_BYTE_LIMIT.saturating_sub(suffix.len());
    let mut truncated = base
        .get(..available.min(base.len()))
        .unwrap_or(base)
        .trim_end_matches('-');
    if truncated.is_empty() {
        truncated = "object";
    }
    let mut candidate = String::with_capacity(truncated.len() + suffix.len());
    candidate.push_str(truncated);
    candidate.push_str(suffix);
    candidate
}

fn random_token() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let mut hasher = blake3::Hasher::new();
    hasher.update(&counter.to_le_bytes());
    hasher.update(&nanos.to_le_bytes());
    hasher.update(&std::process::id().to_le_bytes());
    let digest = hasher.finalize();
    let mut bits: u64 = 0;
    for byte in digest.as_bytes().iter().take(5) {
        bits = (bits << 8) | u64::from(*byte);
    }
    let mut token = String::with_capacity(RANDOM_TOKEN_LENGTH);
    for index in (0..RANDOM_TOKEN_LENGTH).rev() {
        let shift = index * 5;
        let value = usize::try_from((bits >> shift) & 31).unwrap_or_default();
        token.push(char::from(
            BASE32_ALPHABET[value.min(BASE32_ALPHABET.len() - 1)],
        ));
    }
    token
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameEntry {
    id: SymbolId,
    name: String,
    aliases: Vec<String>,
}

impl NameEntry {
    pub fn new(id: SymbolId, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            aliases: Vec::new(),
        }
    }

    pub fn with_aliases(mut self, aliases: Vec<String>) -> Self {
        self.aliases = aliases;
        self
    }

    pub fn id(&self) -> &SymbolId {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn aliases(&self) -> &[String] {
        &self.aliases
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuplicateSearchName {
    first: SymbolId,
    second: SymbolId,
    text: String,
}

impl DuplicateSearchName {
    pub fn first(&self) -> &SymbolId {
        &self.first
    }

    pub fn second(&self) -> &SymbolId {
        &self.second
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

pub fn duplicate_search_names(entries: &[NameEntry]) -> Vec<DuplicateSearchName> {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut duplicates = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let values = std::iter::once(&entry.name).chain(entry.aliases.iter());
        for value in values {
            let normalized = normalize_search_text(value);
            if normalized.is_empty() {
                continue;
            }
            if let Some(first) = seen.get(&normalized) {
                if *first != index {
                    duplicates.push(DuplicateSearchName {
                        first: entries
                            .get(*first)
                            .map_or_else(|| entry.id.clone(), |item| item.id.clone()),
                        second: entry.id.clone(),
                        text: value.clone(),
                    });
                }
            } else {
                seen.insert(normalized, index);
            }
        }
    }
    duplicates
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdLocation {
    id: SymbolId,
    path: String,
    revision: String,
    range: Range<usize>,
}

impl IdLocation {
    pub fn new(
        id: SymbolId,
        path: impl Into<String>,
        revision: impl Into<String>,
        range: Range<usize>,
    ) -> Self {
        Self {
            id,
            path: path.into(),
            revision: revision.into(),
            range,
        }
    }

    pub fn id(&self) -> &SymbolId {
        &self.id
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn range(&self) -> &Range<usize> {
        &self.range
    }
}

pub fn check_duplicate_ids(locations: &[IdLocation]) -> Vec<Diagnostic> {
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    let mut diagnostics = Vec::new();
    for (index, location) in locations.iter().enumerate() {
        match seen.get(location.id.as_str()) {
            Some(first) => {
                let first_location = locations.get(*first);
                let diagnostic = Diagnostic::new(
                    DiagnosticCode::DUPLICATE_ID,
                    Severity::Error,
                    location.range.clone(),
                    location.revision.clone(),
                )
                .with_field("id")
                .with_expected("unique-id");
                diagnostics.push(match first_location {
                    Some(first_location) => diagnostic.with_related(RelatedLocation::in_file(
                        first_location.path.clone(),
                        first_location.range.clone(),
                        first_location.revision.clone(),
                    )),
                    None => diagnostic,
                });
            }
            None => {
                seen.insert(location.id.as_str(), index);
            }
        }
    }
    diagnostics
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MediaSourceViolation {
    OutsideMediaDirectory,
    NotRelative,
    Backslash,
    EmptySegment,
    ParentSegment,
    ControlCharacter,
    UnsupportedCharacter,
}

pub fn validate_media_source(value: &str) -> Result<(), MediaSourceViolation> {
    validate_media_path(value, &["imports", "outputs"])
}

pub fn validate_media_output_source(value: &str) -> Result<(), MediaSourceViolation> {
    validate_media_path(value, &["outputs"])
}

fn validate_media_path(value: &str, directories: &[&str]) -> Result<(), MediaSourceViolation> {
    if value.starts_with('/') || value.contains(':') {
        return Err(MediaSourceViolation::NotRelative);
    }
    if value.contains('\\') {
        return Err(MediaSourceViolation::Backslash);
    }
    if value.chars().any(char::is_control) {
        return Err(MediaSourceViolation::ControlCharacter);
    }
    let mut segments = value.split('/');
    let prefix = segments.next().unwrap_or_default();
    if prefix != "media" {
        return Err(MediaSourceViolation::OutsideMediaDirectory);
    }
    let directory = segments.next().unwrap_or_default();
    if !directories.contains(&directory) {
        return Err(MediaSourceViolation::OutsideMediaDirectory);
    }
    let mut file_segments = 0;
    for segment in segments {
        if segment.is_empty() {
            return Err(MediaSourceViolation::EmptySegment);
        }
        if segment == "." || segment == ".." {
            return Err(MediaSourceViolation::ParentSegment);
        }
        if segment.starts_with('.') {
            return Err(MediaSourceViolation::UnsupportedCharacter);
        }
        if segment.chars().any(|character| {
            character.is_control() || matches!(character, '<' | '>' | '"' | '|' | '?' | '*')
        }) {
            return Err(MediaSourceViolation::UnsupportedCharacter);
        }
        file_segments += 1;
    }
    if file_segments == 0 {
        return Err(MediaSourceViolation::EmptySegment);
    }
    Ok(())
}

pub fn is_object_file_name(value: &str) -> bool {
    let Some((stem, extension)) = value.rsplit_once('.') else {
        return false;
    };
    is_valid_id(stem)
        && !RESERVED_IDS.contains(&stem)
        && !RESERVED_FILE_STEMS.contains(&stem)
        && !extension.is_empty()
        && extension
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

fn parse_entity_inner(source: &str, revision: &str) -> Result<Entity, Vec<Diagnostic>> {
    let (document, mut context) = parse_document(source, revision)?;
    let text = context.text;
    let root = document.root_element();
    if root.tag_name().name() != "entity" {
        context.error(
            DiagnosticCode::INVALID_XML,
            root.range(),
            Some("root"),
            Some("entity"),
        );
    }
    reject_stray_text(root, &mut context);
    let attributes = collect_attributes(root, &["id", "kind", "name"], "entity", &mut context);
    let id = required_attribute(&attributes, "id", "entity.id", text, root, &mut context)
        .and_then(|attribute| parse_id_attribute(&attribute, "entity.id", false, &mut context));
    let kind = required_attribute(&attributes, "kind", "entity.kind", text, root, &mut context)
        .and_then(|attribute| match EntityKind::parse(attribute.value()) {
            Some(kind) => Some(kind),
            None => {
                context.error(
                    DiagnosticCode::INVALID_XML,
                    attribute.range_value(),
                    Some("entity.kind"),
                    Some("character|location|prop|style|voice|other"),
                );
                None
            }
        });
    let name = required_attribute(&attributes, "name", "entity.name", text, root, &mut context)
        .and_then(|attribute| parse_required_name(&attribute, "entity.name", &mut context));

    let aliases = read_alias_elements(root, &mut context);
    validate_alias_sequence(&aliases, "alias", &mut context);

    let mut summary = None;
    let mut voice = None;
    let mut voice_elements = 0;
    let mut variant_elements = 0;
    let mut variant_values: Vec<ParsedVariant> = Vec::new();
    for child in root.children().filter(|child| child.is_element()) {
        match child.tag_name().name() {
            "alias" => {}
            "summary" => {
                if summary.is_some() {
                    context.error(
                        DiagnosticCode::INVALID_XML,
                        child.range(),
                        Some("entity.summary"),
                        Some("at-most-one-summary"),
                    );
                    continue;
                }
                if let Some(value) = element_text(child, "entity.summary", &mut context) {
                    summary = Some(value);
                }
            }
            "voice" => {
                voice_elements += 1;
                if voice_elements > 1 {
                    context.error(
                        DiagnosticCode::INVALID_XML,
                        child.range(),
                        Some("entity.voice"),
                        Some("at-most-one-voice"),
                    );
                    continue;
                }
                match VoiceBinding::parse_from_entity_xml(text) {
                    Ok(binding) => voice = binding,
                    Err(diagnostic) => context.error(
                        diagnostic.code(),
                        diagnostic.range().clone(),
                        diagnostic.field(),
                        diagnostic.expected(),
                    ),
                }
            }
            "variant" => {
                variant_elements += 1;
                if let Some(variant) = parse_variant(child, text, &mut context) {
                    variant_values.push(variant);
                }
            }
            _ => {
                context.error(
                    DiagnosticCode::INVALID_XML,
                    child.range(),
                    Some("entity"),
                    Some("alias|summary|voice|variant"),
                );
            }
        }
    }

    if variant_elements == 0 {
        context.error(
            DiagnosticCode::DEFAULT_VARIANT_MISSING,
            insertion_point(text, root),
            Some("variant"),
            Some("variant-with-id-default"),
        );
    }
    let mut base_id_range = None;
    let mut seen_variant_ids: BTreeMap<String, Range<usize>> = BTreeMap::new();
    for (index, variant) in variant_values.iter().enumerate() {
        let id_range = context.full_range(variant.id_range.clone());
        if !variant.variant.id.is_base_variant() {
            if let Some(first) = seen_variant_ids.get(variant.variant.id.as_str()) {
                context.diagnostics.push(
                    Diagnostic::new(
                        DiagnosticCode::DUPLICATE_ID,
                        Severity::Error,
                        id_range.clone(),
                        revision,
                    )
                    .with_field(format!("variant[{}].id", index + 1))
                    .with_expected("unique-id")
                    .with_related(RelatedLocation::new(first.clone(), revision)),
                );
            } else {
                seen_variant_ids.insert(variant.variant.id.as_str().to_owned(), id_range.clone());
            }
        }
        if variant.variant.id.is_base_variant() {
            match &base_id_range {
                None => base_id_range = Some(id_range.clone()),
                Some(first) => {
                    context.diagnostics.push(
                        Diagnostic::new(
                            DiagnosticCode::DEFAULT_VARIANT_DUPLICATE,
                            Severity::Error,
                            id_range.clone(),
                            revision,
                        )
                        .with_field(format!("variant[{}].id", index + 1))
                        .with_expected("at-most-one-default-variant")
                        .with_related(RelatedLocation::new(first.clone(), revision)),
                    );
                }
            }
        }
    }
    if base_id_range.is_none() && variant_values.len() == variant_elements && variant_elements > 0 {
        context.error(
            DiagnosticCode::DEFAULT_VARIANT_MISSING,
            insertion_point(text, root),
            Some("variant"),
            Some("variant-with-id-default"),
        );
    }

    if context.has_errors() {
        return Err(context.diagnostics);
    }
    let Some(id) = id else {
        return Err(context.diagnostics);
    };
    let Some(kind) = kind else {
        return Err(context.diagnostics);
    };
    let Some(name) = name else {
        return Err(context.diagnostics);
    };
    let variants: Vec<Variant> = variant_values
        .into_iter()
        .map(|variant| variant.variant)
        .collect();
    Ok(Entity {
        id,
        kind,
        name,
        aliases: alias_values(&aliases),
        summary,
        voice,
        variants,
    })
}

struct ParsedVariant {
    variant: Variant,
    id_range: Range<usize>,
}

fn parse_variant(
    element: Node<'_, '_>,
    text: &str,
    context: &mut ParseContext<'_>,
) -> Option<ParsedVariant> {
    if element.tag_name().name() != "variant" {
        return None;
    }
    reject_stray_text(element, context);
    let attributes = collect_attributes(element, &["id", "name"], "variant", context);
    let id_attribute = required_attribute(&attributes, "id", "variant.id", text, element, context);
    let id_range = id_attribute
        .map(|attribute| attribute.range_value())
        .unwrap_or_else(|| insertion_point(text, element));
    let id = id_attribute
        .and_then(|attribute| parse_id_attribute(&attribute, "variant.id", true, context));
    let name = required_attribute(&attributes, "name", "variant.name", text, element, context)
        .and_then(|attribute| parse_required_name(&attribute, "variant.name", context));
    let aliases = read_alias_elements(element, context);
    validate_alias_sequence(&aliases, "variant.alias", context);

    let mut description = None;
    let mut description_range = None;
    let mut anchors = BTreeMap::new();
    let mut media_values = Vec::new();
    for child in element.children().filter(|child| child.is_element()) {
        match child.tag_name().name() {
            "alias" => {}
            "desc" => {
                if description.is_some() {
                    context.error(
                        DiagnosticCode::INVALID_XML,
                        child.range(),
                        Some("variant.desc"),
                        Some("exactly-one-desc"),
                    );
                    continue;
                }
                if let Some(value) = element_text(child, "variant.desc", context) {
                    description = Some(value);
                    description_range = Some(child.range());
                }
            }
            "anchor" => parse_anchor(child, text, &mut anchors, context),
            "media" => {
                if let Some(media) = parse_media(child, text, context) {
                    media_values.push(media);
                }
            }
            _ => {
                context.error(
                    DiagnosticCode::INVALID_XML,
                    child.range(),
                    Some("variant"),
                    Some("alias|desc|anchor|media"),
                );
            }
        }
    }
    if description_range.is_none() {
        context.error(
            DiagnosticCode::INVALID_XML,
            insertion_point(text, element),
            Some("variant.desc"),
            Some("exactly-one-desc"),
        );
    }
    let mut seen_media_ids: BTreeMap<String, Range<usize>> = BTreeMap::new();
    for (index, media) in media_values.iter().enumerate() {
        let id_range = context.full_range(media.id_range.clone());
        if let Some(first) = seen_media_ids.get(media.media.id.as_str()) {
            context.diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::DUPLICATE_ID,
                    Severity::Error,
                    id_range.clone(),
                    context.revision,
                )
                .with_field(format!("media[{}].id", index + 1))
                .with_expected("unique-id")
                .with_related(RelatedLocation::new(first.clone(), context.revision)),
            );
        } else {
            seen_media_ids.insert(media.media.id.as_str().to_owned(), id_range);
        }
    }
    let id = id?;
    let name = name?;
    let description = description.unwrap_or_default();
    let variant = Variant {
        id: id.clone(),
        name,
        aliases: alias_values(&aliases),
        description,
        anchors,
        media: media_values.into_iter().map(|media| media.media).collect(),
    };
    Some(ParsedVariant { variant, id_range })
}

fn parse_anchor(
    element: Node<'_, '_>,
    text: &str,
    anchors: &mut BTreeMap<String, String>,
    context: &mut ParseContext<'_>,
) {
    let attributes = collect_attributes(element, &["lang"], "variant.anchor", context);
    let lang = required_attribute(
        &attributes,
        "lang",
        "variant.anchor.lang",
        text,
        element,
        context,
    );
    let value = plain_text(element, "variant.anchor", context);
    let Some(lang) = lang else {
        return;
    };
    let name = lang.value().trim();
    let expected = if name.is_empty() {
        "non-empty-lang"
    } else if anchors.contains_key(name) {
        "unique-lang"
    } else {
        anchors.insert(name.to_owned(), value.unwrap_or_default());
        return;
    };
    context.error(
        DiagnosticCode::INVALID_XML,
        lang.range_value(),
        Some("variant.anchor.lang"),
        Some(expected),
    );
}

struct ParsedMedia {
    media: MediaBinding,
    id_range: Range<usize>,
}

fn parse_media(
    element: Node<'_, '_>,
    text: &str,
    context: &mut ParseContext<'_>,
) -> Option<ParsedMedia> {
    reject_stray_text(element, context);
    reject_unexpected_children(element, &["alias"], "media", "alias", context);
    let attributes = collect_attributes(element, &["id", "src", "name"], "media", context);
    let id_attribute = required_attribute(&attributes, "id", "media.id", text, element, context);
    let id_range = id_attribute
        .map(|attribute| attribute.range_value())
        .unwrap_or_else(|| insertion_point(text, element));
    let id = id_attribute
        .and_then(|attribute| parse_id_attribute(&attribute, "media.id", false, context));
    let source_attribute =
        required_attribute(&attributes, "src", "media.src", text, element, context);
    let media_source =
        source_attribute.and_then(|attribute| match validate_media_source(attribute.value()) {
            Ok(()) => Some(attribute.value().to_owned()),
            Err(violation) => {
                context.error(
                    DiagnosticCode::INVALID_XML,
                    attribute.range_value(),
                    Some("media.src"),
                    Some(media_source_expected(violation)),
                );
                None
            }
        });
    let name = attributes
        .get("name")
        .and_then(|attribute| parse_required_name(attribute, "media.name", context));
    let aliases = read_alias_elements(element, context);
    validate_alias_sequence(&aliases, "media.alias", context);

    let id = id?;
    let source = media_source?;
    let media = MediaBinding {
        id: id.clone(),
        source,
        name,
        aliases: alias_values(&aliases),
    };
    Some(ParsedMedia { media, id_range })
}

fn media_source_expected(violation: MediaSourceViolation) -> &'static str {
    match violation {
        MediaSourceViolation::OutsideMediaDirectory => "media/imports/ or media/outputs/",
        MediaSourceViolation::NotRelative => "project-relative-path",
        MediaSourceViolation::Backslash => "forward-slash",
        MediaSourceViolation::EmptySegment => "non-empty-path-segment",
        MediaSourceViolation::ParentSegment => "no-parent-segments",
        MediaSourceViolation::ControlCharacter => "no-control-characters",
        MediaSourceViolation::UnsupportedCharacter => "portable-path-segment",
    }
}

fn parse_generation_node_inner(
    source: &str,
    revision: &str,
) -> Result<GenerationNode, Vec<Diagnostic>> {
    let (document, mut context) = parse_document(source, revision)?;
    let text = context.text;
    let root = document.root_element();
    let kind = GenerationKind::parse(root.tag_name().name());
    if kind.is_none() {
        context.error(
            DiagnosticCode::INVALID_XML,
            root.range(),
            Some("root"),
            Some("image-gen|video-gen|audio-gen"),
        );
    }
    reject_stray_text(root, &mut context);
    let attributes =
        collect_attributes(root, &["id", "name", "locked"], "generation", &mut context);
    let id = required_attribute(&attributes, "id", "id", text, root, &mut context)
        .and_then(|attribute| parse_id_attribute(&attribute, "id", false, &mut context));
    let name = required_attribute(&attributes, "name", "name", text, root, &mut context)
        .and_then(|attribute| parse_required_name(&attribute, "name", &mut context));
    let locked = match attributes.get("locked") {
        Some(attribute) => parse_bool_attribute(attribute, "locked", &mut context).unwrap_or(false),
        None => false,
    };
    let aliases = read_alias_elements(root, &mut context);
    validate_alias_sequence(&aliases, "alias", &mut context);

    let mut params = None;
    let mut params_range = None;
    let mut inputs = Vec::new();
    let mut inputs_range = None;
    let mut prompt = None;
    let mut prompt_metadata = PromptMetadata::default();
    let mut prompt_range = None;
    let mut markers = Vec::new();
    let mut markers_range = None;
    for child in root.children().filter(|child| child.is_element()) {
        match child.tag_name().name() {
            "alias" => {}
            "params" => {
                if params_range.is_some() {
                    context.error(
                        DiagnosticCode::INVALID_XML,
                        child.range(),
                        Some("params"),
                        Some("exactly-one-params"),
                    );
                    continue;
                }
                params_range = Some(child.range());
                params = parse_generation_params(child, text, kind, &mut context);
            }
            "inputs" => {
                if inputs_range.is_some() {
                    context.error(
                        DiagnosticCode::INVALID_XML,
                        child.range(),
                        Some("inputs"),
                        Some("at-most-one-inputs"),
                    );
                    continue;
                }
                inputs_range = Some(child.range());
                inputs = parse_inputs(child, text, &mut context);
            }
            "prompt" => {
                if prompt_range.is_some() {
                    context.error(
                        DiagnosticCode::INVALID_XML,
                        child.range(),
                        Some("prompt"),
                        Some("exactly-one-prompt"),
                    );
                    continue;
                }
                prompt_range = Some(child.range());
                prompt_metadata = parse_prompt_metadata(child, kind, &mut context);
                prompt = plain_text(child, "prompt", &mut context);
            }
            "markers" => {
                if markers_range.is_some() {
                    context.error(
                        DiagnosticCode::INVALID_XML,
                        child.range(),
                        Some("markers"),
                        Some("at-most-one-markers"),
                    );
                    continue;
                }
                markers_range = Some(child.range());
                if kind.is_some_and(|kind| kind.supports_time_markers()) {
                    markers = parse_markers(child, text, &mut context);
                } else {
                    context.error(
                        DiagnosticCode::INVALID_XML,
                        child.range(),
                        Some("markers"),
                        Some("audio-and-video-only"),
                    );
                }
            }
            _ => {
                context.error(
                    DiagnosticCode::INVALID_XML,
                    child.range(),
                    Some("generation"),
                    Some("alias|params|inputs|prompt|markers"),
                );
            }
        }
    }
    if params_range.is_none() {
        context.error(
            DiagnosticCode::INVALID_XML,
            insertion_point(text, root),
            Some("params"),
            Some("exactly-one-params"),
        );
    }
    if prompt_range.is_none() {
        context.error(
            DiagnosticCode::INVALID_XML,
            insertion_point(text, root),
            Some("prompt"),
            Some("exactly-one-prompt"),
        );
    }
    if context.has_errors() {
        return Err(context.diagnostics);
    }
    let Some(kind) = kind else {
        return Err(context.diagnostics);
    };
    let Some(id) = id else {
        return Err(context.diagnostics);
    };
    let Some(name) = name else {
        return Err(context.diagnostics);
    };
    let Some(params) = params else {
        return Err(context.diagnostics);
    };
    let Some(prompt) = prompt else {
        return Err(context.diagnostics);
    };
    Ok(GenerationNode {
        id,
        kind,
        name,
        aliases: alias_values(&aliases),
        locked,
        params,
        inputs,
        prompt,
        prompt_metadata,
        markers,
    })
}

fn parse_prompt_metadata(
    element: Node<'_, '_>,
    kind: Option<GenerationKind>,
    context: &mut ParseContext<'_>,
) -> PromptMetadata {
    let mut metadata = PromptMetadata::default();
    for attribute in element.attributes() {
        match attribute.name() {
            PROMPT_CHECKS_ATTRIBUTE if kind == Some(GenerationKind::Video) => {
                if attribute.value() == PROMPT_CHECKS_VERSION {
                    metadata.checked = true;
                } else {
                    context.error(
                        DiagnosticCode::INVALID_XML,
                        attribute.range_value(),
                        Some("prompt.checks"),
                        Some(PROMPT_CHECKS_VERSION),
                    );
                }
            }
            KEEP_LANGUAGE_ATTRIBUTE if kind == Some(GenerationKind::Video) => {
                let is_model_key = attribute
                    .value()
                    .split_once('/')
                    .is_some_and(|(provider, model)| !provider.is_empty() && !model.is_empty());
                if is_model_key {
                    metadata.keep_language_for = Some(attribute.value().to_owned());
                } else {
                    context.error(
                        DiagnosticCode::INVALID_XML,
                        attribute.range_value(),
                        Some("prompt.keep-language-for"),
                        Some("provider/model"),
                    );
                }
            }
            _ => context.error(
                DiagnosticCode::INVALID_XML,
                attribute.range_qname(),
                Some("prompt"),
                Some("plain-text"),
            ),
        }
    }
    metadata
}

fn parse_generation_params(
    element: Node<'_, '_>,
    text: &str,
    kind: Option<GenerationKind>,
    context: &mut ParseContext<'_>,
) -> Option<GenerationParams> {
    reject_stray_text(element, context);
    reject_unexpected_children(element, &[], "params", "no-children", context);
    let mut attributes = BTreeMap::new();
    for attribute in element.attributes() {
        let name = attribute.name();
        if !is_generation_parameter_name(name) {
            context.error(
                DiagnosticCode::INVALID_XML,
                attribute.range_qname(),
                Some(format!("params.{name}").as_str()),
                Some("ascii-parameter-name"),
            );
            continue;
        }
        attributes.insert(name.to_owned(), attribute);
    }
    let mut values = BTreeMap::new();
    for (name, attribute) in &attributes {
        if CREATIVE_PARAMETERS.contains(&name.as_str())
            && !valid_creative_parameter(name, attribute.value())
        {
            context.error(
                DiagnosticCode::INVALID_XML,
                attribute.range_value(),
                Some(format!("params.{name}").as_str()),
                Some(creative_parameter_expected(name)),
            );
        }
        values.insert(name.clone(), attribute.value().to_owned());
    }
    let provider = attributes.get("provider");
    let model = attributes.get("model");
    match (provider, model) {
        (Some(_), None) => {
            if let Some(attribute) = provider {
                context.error(
                    DiagnosticCode::INVALID_XML,
                    attribute.range_value(),
                    Some("params.provider"),
                    Some("paired-with-params.model"),
                );
            }
        }
        (None, Some(_)) => {
            if let Some(attribute) = model {
                context.error(
                    DiagnosticCode::INVALID_XML,
                    attribute.range_value(),
                    Some("params.model"),
                    Some("paired-with-params.provider"),
                );
            }
        }
        (Some(provider), Some(model)) => {
            if provider.value().is_empty() {
                context.error(
                    DiagnosticCode::INVALID_XML,
                    provider.range_value(),
                    Some("params.provider"),
                    Some("non-empty"),
                );
            }
            if model.value().is_empty() {
                context.error(
                    DiagnosticCode::INVALID_XML,
                    model.range_value(),
                    Some("params.model"),
                    Some("non-empty"),
                );
            }
        }
        (None, None) => {}
    }
    if kind == Some(GenerationKind::Audio) {
        match attributes.get("mode") {
            Some(attribute) if AUDIO_MODES.contains(&attribute.value()) => {}
            Some(attribute) => {
                context.error(
                    DiagnosticCode::INVALID_XML,
                    attribute.range_value(),
                    Some("params.mode"),
                    Some("tts|music|sfx"),
                );
            }
            None => {
                context.error(
                    DiagnosticCode::INVALID_XML,
                    insertion_point(text, element),
                    Some("params.mode"),
                    Some("tts|music|sfx"),
                );
            }
        }
    }
    Some(GenerationParams { attributes: values })
}

pub fn is_generation_parameter_name(value: &str) -> bool {
    let mut bytes = value.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn valid_creative_parameter(name: &str, value: &str) -> bool {
    match name {
        "aspect-ratio" => {
            matches!(value, "adaptive" | "auto")
                || match value.split_once(':') {
                    Some((width, height)) => {
                        positive_integer(width).is_some() && positive_integer(height).is_some()
                    }
                    None => false,
                }
        }
        "resolution" => {
            if let Some(digits) = value.strip_suffix('p').or_else(|| value.strip_suffix('P')) {
                return positive_integer(digits).is_some();
            }
            if let Some(digits) = value.strip_suffix('k').or_else(|| value.strip_suffix('K')) {
                return positive_decimal(digits).is_some();
            }
            match value.split_once('x') {
                Some((width, height)) => {
                    positive_integer(width).is_some() && positive_integer(height).is_some()
                }
                None => false,
            }
        }
        "fps" => positive_integer(value).is_some(),
        "language" => {
            !value.is_empty()
                && value.len() <= 35
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        }
        _ => true,
    }
}

fn creative_parameter_expected(name: &str) -> &'static str {
    match name {
        "aspect-ratio" => "positive-integer:positive-integer|adaptive|auto",
        "resolution" => "positive-integer-p|positive-number-k|positive-integer-x-positive-integer",
        "fps" => "positive-integer",
        "language" => "bcp-47-language-tag",
        _ => "value",
    }
}

fn positive_decimal(value: &str) -> Option<f64> {
    let mut parts = value.split('.');
    let whole = parts.next()?;
    let fraction = parts.next();
    if parts.next().is_some()
        || whole.is_empty()
        || !whole.bytes().all(|byte| byte.is_ascii_digit())
        || fraction.is_some_and(|digits| {
            digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit())
        })
    {
        return None;
    }
    let parsed = value.parse::<f64>().ok()?;
    (parsed.is_finite() && parsed > 0.0).then_some(parsed)
}

fn positive_integer(value: &str) -> Option<u64> {
    let parsed = parse_decimal(value)?;
    (parsed > 0).then_some(parsed)
}

fn parse_inputs(
    element: Node<'_, '_>,
    text: &str,
    context: &mut ParseContext<'_>,
) -> Vec<InputBinding> {
    reject_stray_text(element, context);
    reject_attributes(element, "inputs", context);
    let mut inputs = Vec::new();
    for child in element.children().filter(|child| child.is_element()) {
        if child.tag_name().name() != "ref" {
            context.error(
                DiagnosticCode::INVALID_XML,
                child.range(),
                Some("inputs"),
                Some("ref"),
            );
            continue;
        }
        reject_stray_text(child, context);
        reject_unexpected_children(child, &[], "ref", "no-children", context);
        let attributes = collect_attributes(child, &["role", "target"], "ref", context);
        let role = required_attribute(&attributes, "role", "ref.role", text, child, context)
            .and_then(|attribute| {
                if is_role_name(attribute.value()) {
                    Some(attribute.value().to_owned())
                } else {
                    context.error(
                        DiagnosticCode::INVALID_XML,
                        attribute.range_value(),
                        Some("ref.role"),
                        Some("lowercase-hyphenated-name"),
                    );
                    None
                }
            });
        let target = required_attribute(&attributes, "target", "ref.target", text, child, context)
            .and_then(|attribute| {
                if is_input_target(attribute.value()) {
                    Some(attribute.value().to_owned())
                } else {
                    context.error(
                        DiagnosticCode::INVALID_XML,
                        attribute.range_value(),
                        Some("ref.target"),
                        Some("address-without-markup"),
                    );
                    None
                }
            });
        if let (Some(role), Some(target)) = (role, target) {
            inputs.push(InputBinding { role, target });
        }
    }
    inputs
}

fn is_role_name(value: &str) -> bool {
    let mut bytes = value.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    first.is_ascii_lowercase()
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn is_input_target(value: &str) -> bool {
    !value.is_empty()
        && value.is_ascii()
        && !value.chars().any(|character| {
            character.is_whitespace()
                || character.is_control()
                || matches!(character, '{' | '}' | '@' | '<' | '>' | '&')
        })
}

fn parse_markers(
    element: Node<'_, '_>,
    text: &str,
    context: &mut ParseContext<'_>,
) -> Vec<TimeMarker> {
    reject_stray_text(element, context);
    reject_attributes(element, "markers", context);
    let mut markers = Vec::new();
    let mut seen_ids: BTreeMap<String, Range<usize>> = BTreeMap::new();
    for child in element.children().filter(|child| child.is_element()) {
        if child.tag_name().name() != "marker" {
            context.error(
                DiagnosticCode::INVALID_XML,
                child.range(),
                Some("markers"),
                Some("marker"),
            );
            continue;
        }
        if let Some(marker) = parse_marker(child, text, context) {
            let id_range = context.full_range(marker.id_range.clone());
            if let Some(first) = seen_ids.get(marker.marker.id.as_str()) {
                context.diagnostics.push(
                    Diagnostic::new(
                        DiagnosticCode::DUPLICATE_ID,
                        Severity::Error,
                        id_range,
                        context.revision,
                    )
                    .with_field(format!("marker[{}].id", markers.len() + 1))
                    .with_expected("unique-id")
                    .with_related(RelatedLocation::new(first.clone(), context.revision)),
                );
            } else {
                seen_ids.insert(marker.marker.id.as_str().to_owned(), id_range);
            }
            markers.push(marker.marker);
        }
    }
    markers
}

struct ParsedMarker {
    marker: TimeMarker,
    id_range: Range<usize>,
}

fn parse_marker(
    element: Node<'_, '_>,
    text: &str,
    context: &mut ParseContext<'_>,
) -> Option<ParsedMarker> {
    reject_stray_text(element, context);
    reject_unexpected_children(element, &["alias"], "marker", "alias", context);
    let attributes = collect_attributes(
        element,
        &["id", "name", "t", "start", "end"],
        "marker",
        context,
    );
    let id_attribute = required_attribute(&attributes, "id", "marker.id", text, element, context);
    let id_range = id_attribute
        .map(|attribute| attribute.range_value())
        .unwrap_or_else(|| insertion_point(text, element));
    let id = id_attribute
        .and_then(|attribute| parse_id_attribute(&attribute, "marker.id", false, context));
    let name = required_attribute(&attributes, "name", "marker.name", text, element, context)
        .and_then(|attribute| parse_required_name(&attribute, "marker.name", context));
    let aliases = read_alias_elements(element, context);
    validate_alias_sequence(&aliases, "marker.alias", context);
    let time = parse_marker_time(&attributes, text, element, context);
    let id = id?;
    let name = name?;
    let time = time?;
    Some(ParsedMarker {
        marker: TimeMarker {
            id,
            name,
            aliases: alias_values(&aliases),
            time,
        },
        id_range,
    })
}

fn parse_marker_time(
    attributes: &BTreeMap<String, Attribute<'_, '_>>,
    text: &str,
    element: Node<'_, '_>,
    context: &mut ParseContext<'_>,
) -> Option<MarkerTime> {
    let point = attributes.get("t");
    let start = attributes.get("start");
    let end = attributes.get("end");
    match (point, start, end) {
        (Some(point), Some(_), _) | (Some(point), _, Some(_)) => {
            context.error(
                DiagnosticCode::INVALID_XML,
                point.range_value(),
                Some("marker.t"),
                Some("t-or-start-end"),
            );
            None
        }
        (Some(point), None, None) => {
            let value = parse_time_literal(point.value());
            match value {
                Some(value) => Some(MarkerTime::Point(value)),
                None => {
                    context.error(
                        DiagnosticCode::INVALID_XML,
                        point.range_value(),
                        Some("marker.t"),
                        Some("time-literal"),
                    );
                    None
                }
            }
        }
        (None, Some(start), Some(end)) => {
            let start_value = parse_time_literal(start.value());
            let end_value = parse_time_literal(end.value());
            match (start_value, end_value) {
                (Some(start_value), Some(end_value)) => {
                    if start_value >= end_value {
                        context.error(
                            DiagnosticCode::INVALID_XML,
                            end.range_value(),
                            Some("marker.end"),
                            Some("greater-than-start"),
                        );
                        None
                    } else {
                        Some(MarkerTime::Interval {
                            start: start_value,
                            end: end_value,
                        })
                    }
                }
                (None, _) => {
                    context.error(
                        DiagnosticCode::INVALID_XML,
                        start.range_value(),
                        Some("marker.start"),
                        Some("time-literal"),
                    );
                    None
                }
                (_, None) => {
                    context.error(
                        DiagnosticCode::INVALID_XML,
                        end.range_value(),
                        Some("marker.end"),
                        Some("time-literal"),
                    );
                    None
                }
            }
        }
        (None, None, None) => {
            context.error(
                DiagnosticCode::INVALID_XML,
                insertion_point(text, element),
                Some("marker"),
                Some("t-or-start-and-end"),
            );
            None
        }
        (None, Some(start), None) => {
            context.error(
                DiagnosticCode::INVALID_XML,
                start.range_value(),
                Some("marker.start"),
                Some("paired-with-marker.end"),
            );
            None
        }
        (None, None, Some(end)) => {
            context.error(
                DiagnosticCode::INVALID_XML,
                end.range_value(),
                Some("marker.end"),
                Some("paired-with-marker.start"),
            );
            None
        }
    }
}

fn parse_decimal(value: &str) -> Option<u64> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse::<u64>().ok()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaOutput {
    version: u32,
    node: SymbolId,
    source: String,
}

impl MediaOutput {
    pub fn new(node: SymbolId, source: impl Into<String>) -> Self {
        Self {
            version: OUTPUT_RECORD_VERSION,
            node,
            source: source.into(),
        }
    }

    pub fn to_json(&self) -> String {
        let mut json = String::new();
        json.push_str("{\n  \"version\": ");
        json.push_str(&self.version.to_string());
        json.push_str(",\n  \"node\": \"");
        json.push_str(&escape_json(self.node.as_str()));
        json.push_str("\",\n  \"src\": \"");
        json.push_str(&escape_json(&self.source));
        json.push_str("\"\n}\n");
        json
    }

    pub fn version(&self) -> u32 {
        self.version
    }

    pub fn node(&self) -> &SymbolId {
        &self.node
    }

    pub fn source(&self) -> &str {
        &self.source
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MediaOutputWire {
    version: u32,
    node: String,
    src: String,
}

pub fn parse_media_output(source: &str, node: &str, revision: &str) -> Parsed<MediaOutput> {
    let mut diagnostics = Vec::new();
    let (text, offset) = strip_bom(source);
    let parsed_node = match SymbolId::parse(node) {
        Ok(node) => Some(node),
        Err(_) => {
            diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::INVALID_SCHEMA,
                    Severity::Error,
                    0..source.len(),
                    revision,
                )
                .with_field("file-name")
                .with_expected("id"),
            );
            None
        }
    };
    let wire = match serde_json::from_str::<MediaOutputWire>(text) {
        Ok(wire) => Some(wire),
        Err(error) => {
            let position = offset.saturating_add(json_error_offset(text, &error));
            let start = char_boundary_at_or_before(source, position);
            let end = source
                .get(start..)
                .and_then(|rest| rest.chars().next())
                .map_or(start, |character| start + character.len_utf8());
            diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::INVALID_SCHEMA,
                    Severity::Error,
                    start..end,
                    revision,
                )
                .with_field("json")
                .with_expected("version|node|src"),
            );
            None
        }
    };
    if let Some(wire) = &wire {
        if wire.version != OUTPUT_RECORD_VERSION {
            diagnostics.push(record_diagnostic(text, offset, revision, "version", "2"));
        }
        if let Some(parsed_node) = &parsed_node
            && wire.node != parsed_node.as_str()
        {
            diagnostics.push(record_diagnostic(
                text,
                offset,
                revision,
                "node",
                "file-name",
            ));
        }
        if let Err(violation) = validate_media_output_source(&wire.src) {
            let mut diagnostic = record_diagnostic(text, offset, revision, "src", "media/outputs/");
            diagnostic = diagnostic.with_expected(media_source_expected(violation));
            diagnostics.push(diagnostic);
        }
    }
    if diagnostics.iter().any(Diagnostic::has_error) {
        return Parsed::invalid(diagnostics);
    }
    let Some(wire) = wire else {
        return Parsed::invalid(diagnostics);
    };
    let Some(node) = parsed_node else {
        return Parsed::invalid(diagnostics);
    };
    Parsed::new(
        Some(MediaOutput {
            version: wire.version,
            node,
            source: wire.src,
        }),
        diagnostics,
    )
}

fn record_diagnostic(
    text: &str,
    offset: usize,
    revision: &str,
    field: &str,
    expected: &str,
) -> Diagnostic {
    let range = json_value_range(text, field)
        .map(|range| range.start + offset..range.end + offset)
        .unwrap_or(offset..offset + text.len());
    Diagnostic::new(
        DiagnosticCode::INVALID_SCHEMA,
        Severity::Error,
        range,
        revision,
    )
    .with_field(field)
    .with_expected(expected)
}

fn json_error_offset(source: &str, error: &serde_json::Error) -> usize {
    let target_line = error.line().saturating_sub(1);
    let mut offset = 0;
    for (index, line) in source.split_inclusive('\n').enumerate() {
        if index == target_line {
            let byte_column = error.column().saturating_sub(1).min(line.len());
            return offset + char_boundary_at_or_before(line, byte_column);
        }
        offset += line.len();
    }
    source.len()
}

fn json_value_range(source: &str, field: &str) -> Option<Range<usize>> {
    let bytes = source.as_bytes();
    let mut index = 0;
    let mut depth = 0usize;
    while index < bytes.len() {
        match bytes.get(index)? {
            b'"' => {
                let (after_string, content_range) = json_string_range(source, index)?;
                if depth == 1 && source.get(content_range)? == field {
                    let mut value_start = after_string;
                    while bytes.get(value_start)?.is_ascii_whitespace() {
                        value_start += 1;
                    }
                    if bytes.get(value_start) == Some(&b':') {
                        value_start += 1;
                        while bytes.get(value_start)?.is_ascii_whitespace() {
                            value_start += 1;
                        }
                        if bytes.get(value_start)? == &b'"' {
                            let (_, value_range) = json_string_range(source, value_start)?;
                            return Some(value_range);
                        }
                        let mut value_end = value_start;
                        while let Some(byte) = bytes.get(value_end) {
                            if byte == &b',' || byte == &b'}' {
                                break;
                            }
                            value_end += 1;
                        }
                        let value = source.get(value_start..value_end)?;
                        return Some(value_start..value_start + value.trim_end().len());
                    }
                }
                index = after_string;
            }
            b'{' | b'[' => {
                depth += 1;
                index += 1;
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                index += 1;
            }
            _ => index += 1,
        }
    }
    None
}

fn json_string_range(source: &str, start: usize) -> Option<(usize, Range<usize>)> {
    let bytes = source.as_bytes();
    let mut index = start + 1;
    let mut escaped = false;
    while let Some(byte) = bytes.get(index) {
        if escaped {
            escaped = false;
        } else if byte == &b'\\' {
            escaped = true;
        } else if byte == &b'"' {
            return Some((index + 1, start + 1..index));
        }
        index += 1;
    }
    None
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputRecordRef {
    node: SymbolId,
    path: String,
    revision: String,
    source: String,
}

impl OutputRecordRef {
    pub fn media(
        node: SymbolId,
        path: impl Into<String>,
        revision: impl Into<String>,
        source: impl Into<String>,
    ) -> Self {
        Self {
            node,
            path: path.into(),
            revision: revision.into(),
            source: source.into(),
        }
    }

    pub fn node(&self) -> &SymbolId {
        &self.node
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn source(&self) -> &str {
        &self.source
    }
}

pub fn output_ownership_conflicts(records: &[OutputRecordRef]) -> Vec<Diagnostic> {
    let mut nodes: BTreeMap<&str, usize> = BTreeMap::new();
    let mut sources: BTreeMap<&str, usize> = BTreeMap::new();
    let mut diagnostics = Vec::new();
    for (index, record) in records.iter().enumerate() {
        if let Some(first) = nodes.get(record.node.as_str()) {
            diagnostics.push(ownership_conflict(records, *first, record, "node"));
        } else {
            nodes.insert(record.node.as_str(), index);
        }
        if let Some(first) = sources.get(record.source.as_str()) {
            diagnostics.push(ownership_conflict(records, *first, record, "src"));
        } else {
            sources.insert(record.source.as_str(), index);
        }
    }
    diagnostics
}

fn ownership_conflict(
    records: &[OutputRecordRef],
    first: usize,
    record: &OutputRecordRef,
    field: &str,
) -> Diagnostic {
    let mut diagnostic = Diagnostic::new(
        DiagnosticCode::OUTPUT_OWNER_CONFLICT,
        Severity::Error,
        0..0,
        record.revision.clone(),
    )
    .with_field(field)
    .with_expected("unique-output-owner");
    if let Some(first) = records.get(first) {
        diagnostic = diagnostic.with_related(RelatedLocation::in_file(
            first.path.clone(),
            0..0,
            first.revision.clone(),
        ));
    }
    diagnostic
}

#[cfg(test)]
mod tests {
    use super::{escape_xml_attribute, is_generation_parameter_name, valid_creative_parameter};

    #[test]
    fn generation_parameter_names_accept_ascii_parameter_names() {
        for name in [
            "aspect_ratio",
            "image_size",
            "aspectRatio",
            "imageSize",
            "aspect-ratio",
            "negative_prompt",
            "seed",
            "output_format",
            "generate_audio",
        ] {
            assert!(is_generation_parameter_name(name), "{name}");
        }
    }

    #[test]
    fn generation_parameter_names_reject_unsafe_xml_names() {
        for name in [
            "",
            "1abc",
            "-bad",
            "_bad",
            "bad:name",
            "xmlns:foo",
            "bad name",
            "bad<",
            "bad>",
            "bad\"",
            "bad=",
            "bad/",
        ] {
            assert!(!is_generation_parameter_name(name), "{name}");
        }
    }

    #[test]
    fn creative_parameters_accept_provider_declared_values() {
        for value in ["16:9", "1:1", "adaptive", "auto"] {
            assert!(valid_creative_parameter("aspect-ratio", value), "{value}");
        }
        for value in [
            "4k",
            "4K",
            "1K",
            "1.5K",
            "2K",
            "1080p",
            "768P",
            "480P",
            "1024x1024",
        ] {
            assert!(valid_creative_parameter("resolution", value), "{value}");
        }
        assert!(valid_creative_parameter("fps", "24"));
        assert!(valid_creative_parameter("language", "zh-CN"));
    }

    #[test]
    fn creative_parameters_reject_malformed_values() {
        for value in ["16:", "0:9", "wide", "16:9:1", ""] {
            assert!(!valid_creative_parameter("aspect-ratio", value), "{value}");
        }
        for value in [
            "0K", "K", "1024x", "abc", "0p", "1.5.2K", "-1K", "1024x0", ".K", "NaNK", "infK",
            ".5K", "1.K",
        ] {
            assert!(!valid_creative_parameter("resolution", value), "{value}");
        }
        assert!(!valid_creative_parameter("fps", "0"));
        assert!(!valid_creative_parameter("language", "en US"));
    }

    #[test]
    fn escape_xml_attribute_escapes_apostrophes_and_supports_single_quoted_rename() {
        assert_eq!(
            escape_xml_attribute("Hero's \"Sword\" <&>"),
            "Hero&apos;s &quot;Sword&quot; &lt;&amp;&gt;"
        );
        let source = "<entity id='linxiao' kind='character' name='Lin Xiao'><variant id='default' name='Default'><desc /><media id='image-1' src='media/imports/a.png' name='Old' /></variant></entity>";
        let renamed = crate::entity_media_edit::rename_entity_variant_media(
            source,
            "entities/linxiao.xml",
            "default",
            "image-1",
            "Hero's Sword",
        )
        .expect("single-quoted rename with apostrophe succeeds");
        assert!(renamed.contains("name='Hero&apos;s Sword'"));
    }
}
