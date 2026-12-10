use std::fmt::{self, Display, Formatter};
use std::ops::Range;

pub const MANIFEST_FILE_NAME: &str = "openflow.toml";
pub const MANIFEST_SCHEMA_VERSION: u32 = 2;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct ProjectId {
    pub(crate) text: String,
}

impl ProjectId {
    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl Display for ProjectId {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.text)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ModelTask {
    Text,
    Image,
    Video,
    Audio,
}

impl ModelTask {
    pub const ALL: [Self; 4] = [Self::Text, Self::Image, Self::Video, Self::Audio];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Image => "image",
            Self::Video => "video",
            Self::Audio => "audio",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ModelSelection {
    pub(crate) provider: String,
    pub(crate) model: String,
}

impl ModelSelection {
    pub fn provider(&self) -> &str {
        &self.provider
    }

    pub fn model(&self) -> &str {
        &self.model
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ModelDefaults {
    pub(crate) text: Option<ModelSelection>,
    pub(crate) image: Option<ModelSelection>,
    pub(crate) video: Option<ModelSelection>,
    pub(crate) audio: Option<ModelSelection>,
}

impl ModelDefaults {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, task: ModelTask) -> Option<&ModelSelection> {
        match task {
            ModelTask::Text => self.text.as_ref(),
            ModelTask::Image => self.image.as_ref(),
            ModelTask::Video => self.video.as_ref(),
            ModelTask::Audio => self.audio.as_ref(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_none() && self.image.is_none() && self.video.is_none() && self.audio.is_none()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CreativeDefaults {
    pub(crate) aspect_ratio: String,
    pub(crate) resolution: String,
    pub(crate) fps: u32,
    pub(crate) language: String,
}

impl CreativeDefaults {
    pub fn aspect_ratio(&self) -> &str {
        &self.aspect_ratio
    }

    pub fn resolution(&self) -> &str {
        &self.resolution
    }

    pub fn fps(&self) -> u32 {
        self.fps
    }

    pub fn language(&self) -> &str {
        &self.language
    }
}

impl Default for CreativeDefaults {
    fn default() -> Self {
        Self {
            aspect_ratio: "16:9".to_owned(),
            resolution: "1080p".to_owned(),
            fps: 24,
            language: "en".to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ManifestDraft {
    pub(crate) name: String,
    pub(crate) aliases: Vec<String>,
    pub(crate) description: Option<String>,
    pub(crate) cover: Option<String>,
    pub(crate) creative_defaults: CreativeDefaults,
    pub(crate) model_defaults: ModelDefaults,
}

impl ManifestDraft {
    pub fn new(name: impl Into<String>, creative_defaults: CreativeDefaults) -> Self {
        Self {
            name: name.into(),
            aliases: Vec::new(),
            description: None,
            cover: None,
            creative_defaults,
            model_defaults: ModelDefaults::new(),
        }
    }

    pub fn with_aliases(mut self, aliases: Vec<String>) -> Self {
        self.aliases = aliases;
        self
    }

    pub fn with_description(mut self, description: Option<String>) -> Self {
        self.description = description;
        self
    }

    pub fn with_cover(mut self, cover: Option<String>) -> Self {
        self.cover = cover;
        self
    }

    pub fn with_model_defaults(mut self, model_defaults: ModelDefaults) -> Self {
        self.model_defaults = model_defaults;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ProjectManifest {
    pub(crate) schema_version: u32,
    pub(crate) id: ProjectId,
    pub(crate) name: String,
    pub(crate) aliases: Vec<String>,
    pub(crate) description: Option<String>,
    pub(crate) cover: Option<String>,
    pub(crate) created_at: String,
    pub(crate) created_with: String,
    pub(crate) creative_defaults: CreativeDefaults,
    pub(crate) model_defaults: ModelDefaults,
}

impl ProjectManifest {
    pub fn schema_version(&self) -> u32 {
        self.schema_version
    }

    pub fn id(&self) -> &ProjectId {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn aliases(&self) -> &[String] {
        &self.aliases
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn cover(&self) -> Option<&str> {
        self.cover.as_deref()
    }

    pub fn created_at(&self) -> &str {
        &self.created_at
    }

    pub fn created_with(&self) -> &str {
        &self.created_with
    }

    pub fn creative_defaults(&self) -> &CreativeDefaults {
        &self.creative_defaults
    }

    pub fn model_defaults(&self) -> &ModelDefaults {
        &self.model_defaults
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ManifestDiagnosticCode {
    UnknownKey,
    RequiredField,
    InvalidValue,
    UnsupportedVersion,
    ModelPair,
    InvalidAlias,
}

impl ManifestDiagnosticCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UnknownKey => "manifest.unknown_key",
            Self::RequiredField => "manifest.required_field",
            Self::InvalidValue => "manifest.invalid_value",
            Self::UnsupportedVersion => "manifest.unsupported_version",
            Self::ModelPair => "manifest.model_pair",
            Self::InvalidAlias => "identity.invalid_alias",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ManifestDiagnostic {
    pub(crate) code: ManifestDiagnosticCode,
    pub(crate) path: String,
    pub(crate) range: Range<usize>,
    pub(crate) message: String,
}

impl ManifestDiagnostic {
    pub fn code(&self) -> ManifestDiagnosticCode {
        self.code
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn range(&self) -> Range<usize> {
        self.range.clone()
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn line_and_column(&self, source: &str) -> (usize, usize) {
        let (text, start) = match source.strip_prefix('\u{feff}') {
            Some(text) => (text, self.range.start.saturating_sub('\u{feff}'.len_utf8())),
            None => (source, self.range.start),
        };
        let start = start.min(text.len());
        let prefix = text.get(..start).unwrap_or("");
        let line = prefix.bytes().filter(|byte| *byte == b'\n').count() + 1;
        let line_start = prefix.rfind('\n').map(|index| index + 1).unwrap_or(0);
        let column = text
            .get(line_start..start)
            .map(|text| text.chars().count() + 1)
            .unwrap_or(1);
        (line, column)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ManifestParse {
    pub(crate) manifest: Option<ProjectManifest>,
    pub(crate) diagnostics: Vec<ManifestDiagnostic>,
}

impl ManifestParse {
    pub fn manifest(&self) -> Option<&ProjectManifest> {
        self.manifest.as_ref()
    }

    pub fn diagnostics(&self) -> &[ManifestDiagnostic] {
        &self.diagnostics
    }

    pub fn is_valid(&self) -> bool {
        self.manifest.is_some()
    }

    pub fn into_parts(self) -> (Option<ProjectManifest>, Vec<ManifestDiagnostic>) {
        (self.manifest, self.diagnostics)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ManifestField {
    Name,
    Aliases,
    Description,
    Cover,
    AspectRatio,
    Resolution,
    Fps,
    Language,
    Provider(ModelTask),
    Model(ModelTask),
}

impl ManifestField {
    pub fn path(self) -> String {
        match self {
            Self::Name => "name".to_owned(),
            Self::Aliases => "aliases".to_owned(),
            Self::Description => "description".to_owned(),
            Self::Cover => "cover".to_owned(),
            Self::AspectRatio => "creative_defaults.aspect_ratio".to_owned(),
            Self::Resolution => "creative_defaults.resolution".to_owned(),
            Self::Fps => "creative_defaults.fps".to_owned(),
            Self::Language => "creative_defaults.language".to_owned(),
            Self::Provider(task) => format!("model_defaults.{}_provider", task.as_str()),
            Self::Model(task) => format!("model_defaults.{}_model", task.as_str()),
        }
    }

    pub(crate) fn table_path(self) -> Option<&'static str> {
        match self {
            Self::Name | Self::Aliases | Self::Description | Self::Cover => None,
            Self::AspectRatio | Self::Resolution | Self::Fps | Self::Language => {
                Some("creative_defaults")
            }
            Self::Provider(_) | Self::Model(_) => Some("model_defaults"),
        }
    }

    pub(crate) fn key(self) -> String {
        match self {
            Self::Name => "name".to_owned(),
            Self::Aliases => "aliases".to_owned(),
            Self::Description => "description".to_owned(),
            Self::Cover => "cover".to_owned(),
            Self::AspectRatio => "aspect_ratio".to_owned(),
            Self::Resolution => "resolution".to_owned(),
            Self::Fps => "fps".to_owned(),
            Self::Language => "language".to_owned(),
            Self::Provider(task) => format!("{}_provider", task.as_str()),
            Self::Model(task) => format!("{}_model", task.as_str()),
        }
    }

    pub(crate) fn is_required(self) -> bool {
        match self {
            Self::Name | Self::AspectRatio | Self::Resolution | Self::Fps | Self::Language => true,
            Self::Aliases
            | Self::Description
            | Self::Cover
            | Self::Provider(_)
            | Self::Model(_) => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ManifestValue {
    Text(String),
    List(Vec<String>),
    Integer(u32),
    Unset,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ManifestEdit {
    pub(crate) field: ManifestField,
    pub(crate) value: ManifestValue,
}

impl ManifestEdit {
    pub fn new(field: ManifestField, value: ManifestValue) -> Self {
        Self { field, value }
    }

    pub fn field(&self) -> ManifestField {
        self.field
    }

    pub fn value(&self) -> &ManifestValue {
        &self.value
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ManifestUpdate {
    pub(crate) source: String,
    pub(crate) manifest: ProjectManifest,
}

impl ManifestUpdate {
    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }

    pub fn into_parts(self) -> (String, ProjectManifest) {
        (self.source, self.manifest)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ManifestUpdateError {
    SourceInvalid(Vec<ManifestDiagnostic>),
    EditInvalid(Vec<ManifestDiagnostic>),
    ResultInvalid(Vec<ManifestDiagnostic>),
}

impl ManifestUpdateError {
    pub fn diagnostics(&self) -> &[ManifestDiagnostic] {
        match self {
            Self::SourceInvalid(diagnostics) => diagnostics,
            Self::EditInvalid(diagnostics) => diagnostics,
            Self::ResultInvalid(diagnostics) => diagnostics,
        }
    }
}

impl Display for ManifestUpdateError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::SourceInvalid(diagnostics) => {
                write!(formatter, "the manifest source is invalid: {diagnostics:?}")
            }
            Self::EditInvalid(diagnostics) => {
                write!(formatter, "the manifest edit is invalid: {diagnostics:?}")
            }
            Self::ResultInvalid(diagnostics) => {
                write!(formatter, "the manifest update is invalid: {diagnostics:?}")
            }
        }
    }
}

impl std::error::Error for ManifestUpdateError {}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ManifestValueError {
    pub(crate) field: String,
    pub(crate) message: String,
}

impl ManifestValueError {
    pub fn field(&self) -> &str {
        &self.field
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl Display for ManifestValueError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.field, self.message)
    }
}

impl std::error::Error for ManifestValueError {}
