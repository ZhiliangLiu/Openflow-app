use std::fmt::{self, Display, Formatter};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DiagnosticCode(&'static str);

impl DiagnosticCode {
    pub const INVALID_XML: Self = Self::new("invalid_xml");
    pub const INVALID_MANIFEST: Self = Self::new("invalid_manifest");
    pub const INVALID_OUTPUT: Self = Self::new("invalid_output");
    pub const INVALID_IDENTITY: Self = Self::new("identity.invalid_id");
    pub const INVALID_ALIAS: Self = Self::new("identity.invalid_alias");
    pub const DUPLICATE_SEARCH_NAME: Self = Self::new("identity.duplicate_search_name");
    pub const UNKNOWN_ATTRIBUTE: Self = Self::new("xml.unknown_attribute");
    pub const DEFAULT_VARIANT_MISSING: Self = Self::new("entity.default_variant_missing");
    pub const DEFAULT_VARIANT_DUPLICATE: Self = Self::new("entity.default_variant_duplicate");
    pub const DUPLICATE_ID: Self = Self::new("duplicate_id");
    pub const OUTPUT_OWNER_CONFLICT: Self = Self::new("output_owner_conflict");
    pub const UNKNOWN_KEY: Self = Self::new("manifest.unknown_key");
    pub const REQUIRED_FIELD: Self = Self::new("manifest.required_field");
    pub const INVALID_VALUE: Self = Self::new("manifest.invalid_value");
    pub const UNSUPPORTED_VERSION: Self = Self::new("manifest.unsupported_version");
    pub const MODEL_PAIR: Self = Self::new("manifest.model_pair");
    pub const IDENTITY_CHANGED: Self = Self::new("manifest.identity_changed");
    pub const READ_ONLY_FIELD: Self = Self::new("manifest.read_only_field");

    pub const fn new(value: &'static str) -> Self {
        Self(value)
    }

    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl Display for DiagnosticCode {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Severity {
    Error,
    Warning,
    Info,
}

impl Severity {
    pub const fn as_str(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelatedLocation {
    path: Option<String>,
    range: Range<usize>,
    revision: String,
}

impl RelatedLocation {
    pub fn new(range: Range<usize>, revision: impl Into<String>) -> Self {
        Self {
            path: None,
            range,
            revision: revision.into(),
        }
    }

    pub fn in_file(
        path: impl Into<String>,
        range: Range<usize>,
        revision: impl Into<String>,
    ) -> Self {
        Self {
            path: Some(path.into()),
            range,
            revision: revision.into(),
        }
    }

    pub fn path(&self) -> Option<&str> {
        self.path.as_deref()
    }

    pub fn range(&self) -> &Range<usize> {
        &self.range
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    range: Range<usize>,
    replacement: String,
}

impl TextEdit {
    pub fn new(range: Range<usize>, replacement: impl Into<String>) -> Self {
        Self {
            range,
            replacement: replacement.into(),
        }
    }

    pub fn range(&self) -> &Range<usize> {
        &self.range
    }

    pub fn replacement(&self) -> &str {
        &self.replacement
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct DiagnosticDetail {
    field: Option<String>,
    expected: Option<String>,
    related: Vec<RelatedLocation>,
    fix: Option<TextEdit>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    code: DiagnosticCode,
    severity: Severity,
    range: Range<usize>,
    revision: String,
    detail: Option<Box<DiagnosticDetail>>,
}

impl Diagnostic {
    pub fn new(
        code: DiagnosticCode,
        severity: Severity,
        range: Range<usize>,
        revision: impl Into<String>,
    ) -> Self {
        Self {
            code,
            severity,
            range,
            revision: revision.into(),
            detail: None,
        }
    }

    fn detail_mut(&mut self) -> &mut DiagnosticDetail {
        self.detail
            .get_or_insert_with(|| Box::new(DiagnosticDetail::default()))
    }

    pub fn with_field(mut self, field: impl Into<String>) -> Self {
        self.detail_mut().field = Some(field.into());
        self
    }

    pub fn with_expected(mut self, expected: impl Into<String>) -> Self {
        self.detail_mut().expected = Some(expected.into());
        self
    }

    pub fn with_related(mut self, related: RelatedLocation) -> Self {
        self.detail_mut().related.push(related);
        self
    }

    pub fn with_fix(mut self, fix: TextEdit) -> Self {
        self.detail_mut().fix = Some(fix);
        self
    }

    pub fn with_range(mut self, range: Range<usize>) -> Self {
        self.range = range;
        self
    }

    pub fn code(&self) -> DiagnosticCode {
        self.code
    }

    pub fn severity(&self) -> Severity {
        self.severity
    }

    pub fn range(&self) -> &Range<usize> {
        &self.range
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn field(&self) -> Option<&str> {
        self.detail
            .as_ref()
            .and_then(|detail| detail.field.as_deref())
    }

    pub fn expected(&self) -> Option<&str> {
        self.detail
            .as_ref()
            .and_then(|detail| detail.expected.as_deref())
    }

    pub fn related(&self) -> &[RelatedLocation] {
        self.detail
            .as_ref()
            .map_or(&[], |detail| detail.related.as_slice())
    }

    pub fn fix(&self) -> Option<&TextEdit> {
        self.detail.as_ref().and_then(|detail| detail.fix.as_ref())
    }

    pub fn has_error(&self) -> bool {
        self.severity == Severity::Error
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parsed<T> {
    value: Option<T>,
    diagnostics: Vec<Diagnostic>,
}

impl<T> Parsed<T> {
    pub fn new(value: Option<T>, diagnostics: Vec<Diagnostic>) -> Self {
        Self { value, diagnostics }
    }

    pub fn valid(value: T) -> Self {
        Self {
            value: Some(value),
            diagnostics: Vec::new(),
        }
    }

    pub fn invalid(diagnostics: Vec<Diagnostic>) -> Self {
        Self {
            value: None,
            diagnostics,
        }
    }

    pub fn value(&self) -> Option<&T> {
        self.value.as_ref()
    }

    pub fn into_parts(self) -> (Option<T>, Vec<Diagnostic>) {
        (self.value, self.diagnostics)
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub fn is_valid(&self) -> bool {
        self.value.is_some()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SymbolId(String);

impl SymbolId {
    pub const MAX_BYTES: usize = 64;
    pub const DEFAULT_VARIANT: &'static str = "default";

    pub fn parse(value: &str) -> Result<Self, Diagnostic> {
        if is_valid_id(value) {
            return Ok(Self(value.to_owned()));
        }
        Err(Diagnostic::new(
            DiagnosticCode::INVALID_IDENTITY,
            Severity::Error,
            0..value.len(),
            String::new(),
        )
        .with_field("id")
        .with_expected("[a-z][a-z0-9_-]{0,63}"))
    }

    pub(crate) fn from_valid(value: String) -> Self {
        Self(value)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_base_variant(&self) -> bool {
        self.0 == Self::DEFAULT_VARIANT
    }

    pub fn file_name(&self, extension: &str) -> Option<String> {
        if !is_valid_extension(extension) {
            return None;
        }
        Some(format!("{}.{extension}", self.0))
    }
}

impl Display for SymbolId {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl AsRef<str> for SymbolId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

pub fn parse_id(value: &str) -> Result<SymbolId, Diagnostic> {
    SymbolId::parse(value)
}

pub fn is_valid_id(value: &str) -> bool {
    let mut bytes = value.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() || value.len() > SymbolId::MAX_BYTES {
        return false;
    }
    bytes.all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_' || byte == b'-'
    })
}

fn is_valid_extension(extension: &str) -> bool {
    !extension.is_empty()
        && extension
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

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
    SourceInvalid(Vec<Diagnostic>),
    EditInvalid(Vec<Diagnostic>),
    ResultInvalid(Vec<Diagnostic>),
}

impl ManifestUpdateError {
    pub fn diagnostics(&self) -> &[Diagnostic] {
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
    pub(crate) expected: String,
}

impl ManifestValueError {
    pub fn field(&self) -> &str {
        &self.field
    }

    pub fn expected(&self) -> &str {
        &self.expected
    }
}

impl Display for ManifestValueError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.field, self.expected)
    }
}

impl std::error::Error for ManifestValueError {}
