use crate::compiler::{HeadingCandidate, MediaFacts, ParsedSource, RawUsage};
use crate::graph::DependencyGraph;
use crate::graph::Freshness;
use crate::language::SearchForms;
use crate::schema::{EntityKind, GenerationKind, MarkerTime, TextOutput};
use crate::syntax::{self, SelectorValue};
use std::borrow::Borrow;
use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::fmt::{self, Display, Formatter};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DiagnosticCode(&'static str);

impl DiagnosticCode {
    pub const INVALID_XML: Self = Self::new("invalid_xml");
    pub const INVALID_MANIFEST: Self = Self::new("invalid_manifest");
    pub const INVALID_SCHEMA: Self = Self::new("invalid_schema");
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

    pub const INVALID_MARKDOWN: Self = Self::new("invalid_markdown");
    pub const UPSTREAM_SOURCE_INVALID: Self = Self::new("upstream_source_invalid");
    pub const INVALID_CREATIVE_DEFAULT: Self = Self::new("generation.invalid_creative_default");
    pub const DEPENDENCY_CYCLE: Self = Self::new("dependency_cycle");
    pub const MISSING_OUTPUT: Self = Self::new("missing_output");
    pub const OUTPUT_UNVERIFIED: Self = Self::new("output_unverified");
    pub const MODEL_UNAVAILABLE: Self = Self::new("model_unavailable");
    pub const INVALID_PARAMETER: Self = Self::new("invalid_parameter");
    pub const REQUIRED_SLOT_UNAVAILABLE: Self = Self::new("required_slot_unavailable");
    pub const UNSUPPORTED_INPUT_ROLE: Self = Self::new("unsupported_input_role");
    pub const INCOMPATIBLE_INPUT_MEDIA: Self = Self::new("incompatible_input_media");
    pub const UPSTREAM_OUTPUT_PENDING: Self = Self::new("upstream_output_pending");
    pub const MUTUALLY_EXCLUSIVE_ROLES: Self = Self::new("mutually_exclusive_roles");
    pub const LIMIT_EXCEEDED: Self = Self::new("limit_exceeded");
    pub const IMPLICIT_SLOT_DROPPED: Self = Self::new("implicit_slot_dropped");
    pub const NO_VARIANT_MEDIA: Self = Self::new("no_variant_media");
    pub const STALE_PLAN: Self = Self::new("stale_plan");

    pub const IDENTITY_CHANGED: Self = Self::new("manifest.identity_changed");
    pub const READ_ONLY_FIELD: Self = Self::new("manifest.read_only_field");
    pub const RUN_FAILURE: Self = Self::new("run_failure");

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

const MAX_DIAGNOSTIC_EXTERNAL_MESSAGE_CHARS: usize = 1024;
const MAX_DIAGNOSTIC_DETAIL_TEXT_CHARS: usize = 256;
const MAX_DIAGNOSTIC_ALLOWED_VALUES: usize = 24;
const MAX_DIAGNOSTIC_ALLOWED_VALUE_CHARS: usize = 64;

fn bounded_diagnostic_text(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let mut truncated: String = text
        .chars()
        .take(max_chars.saturating_sub(1))
        .collect();
    truncated.push('…');
    truncated
}

#[derive(Clone, PartialEq, Eq)]
pub struct DiagnosticError {
    code: String,
    detail_key: Option<String>,
    domain_code: Option<String>,
    external_message: Option<String>,
}

impl fmt::Debug for DiagnosticError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DiagnosticError")
            .field("code", &self.code)
            .field("detail_key", &self.detail_key)
            .field("domain_code", &self.domain_code)
            .field(
                "external_message",
                &self.external_message.as_ref().map(|_| "[redacted]"),
            )
            .finish()
    }
}

impl DiagnosticError {
    pub fn new(code: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            detail_key: None,
            domain_code: None,
            external_message: None,
        }
    }

    pub fn with_detail_key(mut self, detail_key: impl Into<String>) -> Self {
        self.detail_key = Some(detail_key.into());
        self
    }

    pub fn with_domain_code(mut self, domain_code: impl Into<String>) -> Self {
        self.domain_code = Some(domain_code.into());
        self
    }

    pub fn with_external_message(mut self, external_message: impl Into<String>) -> Self {
        let text = external_message
            .into()
            .chars()
            .filter(|character| *character == '\n' || !character.is_control())
            .take(MAX_DIAGNOSTIC_EXTERNAL_MESSAGE_CHARS)
            .collect::<String>();
        if !text.is_empty() {
            self.external_message = Some(text);
        }
        self
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn detail_key(&self) -> Option<&str> {
        self.detail_key.as_deref()
    }

    pub fn domain_code(&self) -> Option<&str> {
        self.domain_code.as_deref()
    }

    pub fn external_message(&self) -> Option<&str> {
        self.external_message.as_deref()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct DiagnosticDetail {
    field: Option<String>,
    label: Option<String>,
    value: Option<String>,
    allowed_values: Vec<String>,
    expected: Option<String>,
    related: Vec<RelatedLocation>,
    fix: Option<TextEdit>,
    error: Option<DiagnosticError>,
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

    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        let label = label.into();
        if !label.trim().is_empty() {
            self.detail_mut().label = Some(bounded_diagnostic_text(
                label.trim(),
                MAX_DIAGNOSTIC_DETAIL_TEXT_CHARS,
            ));
        }
        self
    }

    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.detail_mut().value = Some(bounded_diagnostic_text(
            &value.into(),
            MAX_DIAGNOSTIC_DETAIL_TEXT_CHARS,
        ));
        self
    }

    pub fn with_allowed_values(mut self, values: impl IntoIterator<Item = String>) -> Self {
        let bounded = values
            .into_iter()
            .take(MAX_DIAGNOSTIC_ALLOWED_VALUES)
            .map(|value| {
                bounded_diagnostic_text(value.trim(), MAX_DIAGNOSTIC_ALLOWED_VALUE_CHARS)
            })
            .filter(|value| !value.is_empty())
            .collect::<Vec<_>>();
        self.detail_mut().allowed_values = bounded;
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

    pub fn with_error(mut self, error: DiagnosticError) -> Self {
        self.detail_mut().error = Some(error);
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

    pub fn label(&self) -> Option<&str> {
        self.detail
            .as_ref()
            .and_then(|detail| detail.label.as_deref())
    }

    pub fn value(&self) -> Option<&str> {
        self.detail
            .as_ref()
            .and_then(|detail| detail.value.as_deref())
    }

    pub fn allowed_values(&self) -> &[String] {
        self.detail
            .as_ref()
            .map_or(&[], |detail| detail.allowed_values.as_slice())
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

    pub fn error(&self) -> Option<&DiagnosticError> {
        self.detail.as_ref().and_then(|detail| detail.error.as_ref())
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
            DiagnosticCode::INVALID_SCHEMA,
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
        if !is_valid_extension(extension) || self.is_base_variant() {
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

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum SymbolScope {
    Global,
    Canvas(SymbolId),
    Scratch(String),
}

impl Default for SymbolScope {
    fn default() -> Self {
        Self::Global
    }
}

impl SymbolScope {
    pub fn parse(value: &str) -> Result<Self, Diagnostic> {
        if value == "global" {
            return Ok(Self::Global);
        }
        if let Some(canvas) = value.strip_prefix("canvas:") {
            let id = SymbolId::parse(canvas)?;
            return Ok(Self::Canvas(id));
        }
        if let Some(session) = value.strip_prefix("scratch:") {
            if is_valid_scratch_session(session) {
                return Ok(Self::Scratch(session.to_owned()));
            }
            return Err(invalid_scope_diagnostic(value));
        }
        Err(invalid_scope_diagnostic(value))
    }

    pub fn canvas(id: SymbolId) -> Self {
        Self::Canvas(id)
    }

    pub fn scratch(session: impl Into<String>) -> Result<Self, Diagnostic> {
        let session = session.into();
        if is_valid_scratch_session(&session) {
            return Ok(Self::Scratch(session));
        }
        Err(invalid_scope_diagnostic(&session))
    }

    pub fn is_global(&self) -> bool {
        matches!(self, Self::Global)
    }

    pub fn qualified_address(&self, address: &str) -> String {
        match self {
            Self::Global => address.to_owned(),
            Self::Canvas(canvas) => format!("canvas:{canvas}::{address}"),
            Self::Scratch(session) => format!("scratch:{session}::{address}"),
        }
    }
}

fn invalid_scope_diagnostic(value: &str) -> Diagnostic {
    Diagnostic::new(
        DiagnosticCode::INVALID_SCHEMA,
        Severity::Error,
        0..value.len(),
        String::new(),
    )
    .with_field("scope")
    .with_expected("global, canvas:<id> or scratch:<session>")
}

pub fn is_valid_scratch_session(value: &str) -> bool {
    let Some(first) = value.bytes().next() else {
        return false;
    };
    value.len() <= 128
        && value != "."
        && value != ".."
        && (first.is_ascii_alphanumeric() || first == b'-' || first == b'_')
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' || byte == b'.'
        })
}

impl Display for SymbolScope {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Global => formatter.write_str("global"),
            Self::Canvas(canvas) => write!(formatter, "canvas:{canvas}"),
            Self::Scratch(session) => write!(formatter, "scratch:{session}"),
        }
    }
}

impl std::str::FromStr for SymbolScope {
    type Err = Diagnostic;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::parse(value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub struct NodeKey {
    scope: SymbolScope,
    id: SymbolId,
}

impl NodeKey {
    pub fn new(scope: SymbolScope, id: SymbolId) -> Self {
        Self { scope, id }
    }

    pub fn global(id: SymbolId) -> Self {
        Self {
            scope: SymbolScope::Global,
            id,
        }
    }

    pub fn scope(&self) -> &SymbolScope {
        &self.scope
    }

    pub fn id(&self) -> &SymbolId {
        &self.id
    }

    pub fn qualified_address(&self) -> String {
        self.scope.qualified_address(self.id.as_str())
    }
}

impl Display for NodeKey {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}::{}", self.scope, self.id)
    }
}

pub const MANIFEST_FILE_NAME: &str = "openflow.toml";
pub const MANIFEST_SCHEMA_VERSION: u32 = 3;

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

pub const MAX_PROMPT_CHARACTERS: usize = 100_000;
pub const MAX_SLOT_COUNT: usize = 256;
pub const MAX_REFERENCE_COUNT: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum MediaType {
    Image,
    Video,
    Audio,
    Other,
}

impl MediaType {
    pub fn from_path(path: &str) -> Self {
        let extension = path
            .rsplit_once('.')
            .map(|(_, extension)| extension.to_ascii_lowercase());
        match extension.as_deref() {
            Some(
                "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "avif" | "heic"
                | "heif" | "ico" | "svg" | "exr",
            ) => Self::Image,
            Some(
                "mp4" | "m4v" | "mov" | "webm" | "mkv" | "avi" | "mpeg" | "mpg" | "wmv" | "flv"
                | "m2ts" | "mts" | "3gp",
            ) => Self::Video,
            Some(
                "wav" | "mp3" | "m4a" | "aac" | "flac" | "ogg" | "oga" | "opus" | "weba" | "aif"
                | "aiff" | "wma" | "amr" | "caf" | "pcm",
            ) => Self::Audio,
            Some(_) => Self::Other,
            None => Self::Other,
        }
    }

    pub fn is_image(self) -> bool {
        matches!(self, Self::Image)
    }

    pub fn is_video(self) -> bool {
        matches!(self, Self::Video)
    }

    pub fn is_audio(self) -> bool {
        matches!(self, Self::Audio)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SourceLocation {
    pub(crate) path: String,
    pub(crate) range: Range<usize>,
    pub(crate) revision: String,
}

impl SourceLocation {
    pub fn new(path: impl Into<String>, range: Range<usize>, revision: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            range,
            revision: revision.into(),
        }
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn range(&self) -> &Range<usize> {
        &self.range
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SourceFile {
    pub(crate) path: String,
    pub(crate) revision: String,
    pub(crate) bytes: Arc<[u8]>,
}

impl SourceFile {
    pub fn new(path: String, revision: String, bytes: Arc<[u8]>) -> Self {
        Self {
            path,
            revision,
            bytes,
        }
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MarkdownField {
    pub(crate) text: String,
    pub(crate) range: Range<usize>,
}

impl MarkdownField {
    pub fn new(text: impl Into<String>, range: Range<usize>) -> Self {
        Self {
            text: text.into(),
            range,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn range(&self) -> &Range<usize> {
        &self.range
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct MarkdownFrontMatter {
    pub(crate) id: Option<MarkdownField>,
    pub(crate) kind: Option<MarkdownField>,
    pub(crate) name: Option<MarkdownField>,
    pub(crate) summary: Option<MarkdownField>,
    pub(crate) aliases: Vec<MarkdownField>,
    pub(crate) section_aliases: Vec<(MarkdownField, Vec<MarkdownField>)>,
}

impl MarkdownFrontMatter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_id(mut self, field: MarkdownField) -> Self {
        self.id = Some(field);
        self
    }

    pub fn with_kind(mut self, field: MarkdownField) -> Self {
        self.kind = Some(field);
        self
    }

    pub fn with_name(mut self, field: MarkdownField) -> Self {
        self.name = Some(field);
        self
    }

    pub fn with_summary(mut self, field: MarkdownField) -> Self {
        self.summary = Some(field);
        self
    }

    pub fn with_aliases(mut self, aliases: Vec<MarkdownField>) -> Self {
        self.aliases = aliases;
        self
    }

    pub fn with_section_aliases(
        mut self,
        section_aliases: Vec<(MarkdownField, Vec<MarkdownField>)>,
    ) -> Self {
        self.section_aliases = section_aliases;
        self
    }

    pub fn id(&self) -> Option<&MarkdownField> {
        self.id.as_ref()
    }

    pub fn kind(&self) -> Option<&MarkdownField> {
        self.kind.as_ref()
    }

    pub fn name(&self) -> Option<&MarkdownField> {
        self.name.as_ref()
    }

    pub fn summary(&self) -> Option<&MarkdownField> {
        self.summary.as_ref()
    }

    pub fn aliases(&self) -> &[MarkdownField] {
        &self.aliases
    }

    pub fn section_aliases(&self) -> &[(MarkdownField, Vec<MarkdownField>)] {
        &self.section_aliases
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MarkdownAnchor {
    pub(crate) id: String,
    pub(crate) range: Range<usize>,
    pub(crate) id_range: Range<usize>,
}

impl MarkdownAnchor {
    pub fn new(id: impl Into<String>, range: Range<usize>, id_range: Range<usize>) -> Self {
        Self {
            id: id.into(),
            range,
            id_range,
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn range(&self) -> &Range<usize> {
        &self.range
    }

    pub fn id_range(&self) -> &Range<usize> {
        &self.id_range
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MarkdownHeading {
    pub(crate) depth: u8,
    pub(crate) range: Range<usize>,
    pub(crate) text_range: Range<usize>,
    pub(crate) section_range: Range<usize>,
    pub(crate) anchor: Option<MarkdownAnchor>,
}

impl MarkdownHeading {
    pub fn new(
        depth: u8,
        range: Range<usize>,
        text_range: Range<usize>,
        section_range: Range<usize>,
        anchor: Option<MarkdownAnchor>,
    ) -> Self {
        Self {
            depth,
            range,
            text_range,
            section_range,
            anchor,
        }
    }

    pub fn depth(&self) -> u8 {
        self.depth
    }

    pub fn range(&self) -> &Range<usize> {
        &self.range
    }

    pub fn text_range(&self) -> &Range<usize> {
        &self.text_range
    }

    pub fn section_range(&self) -> &Range<usize> {
        &self.section_range
    }

    pub fn anchor(&self) -> Option<&MarkdownAnchor> {
        self.anchor.as_ref()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct MarkdownSourceView {
    pub(crate) revision: String,
    pub(crate) front_matter: Option<MarkdownFrontMatter>,
    pub(crate) headings: Vec<MarkdownHeading>,
    pub(crate) scannable_ranges: Vec<Range<usize>>,
}

impl MarkdownSourceView {
    pub fn new(revision: impl Into<String>) -> Self {
        Self {
            revision: revision.into(),
            front_matter: None,
            headings: Vec::new(),
            scannable_ranges: Vec::new(),
        }
    }

    pub fn with_front_matter(mut self, front_matter: MarkdownFrontMatter) -> Self {
        self.front_matter = Some(front_matter);
        self
    }

    pub fn with_headings(mut self, headings: Vec<MarkdownHeading>) -> Self {
        self.headings = headings;
        self
    }

    pub fn with_scannable_ranges(mut self, scannable_ranges: Vec<Range<usize>>) -> Self {
        self.scannable_ranges = scannable_ranges;
        self
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn front_matter(&self) -> Option<&MarkdownFrontMatter> {
        self.front_matter.as_ref()
    }

    pub fn headings(&self) -> &[MarkdownHeading] {
        &self.headings
    }

    pub fn scannable_ranges(&self) -> &[Range<usize>] {
        &self.scannable_ranges
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TargetAddress {
    Symbol {
        root: SymbolId,
        members: Vec<SymbolId>,
    },
    Media {
        path: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Target {
    pub(crate) canonical: String,
    pub(crate) address: TargetAddress,
    pub(crate) selector: Option<SelectorValue>,
}

pub(crate) fn media_address(path: &str) -> String {
    let relative = path.strip_prefix("media/").unwrap_or(path);
    let mut output = String::with_capacity("media:".len() + relative.len());
    output.push_str("media:");
    for (index, segment) in relative.split('/').enumerate() {
        if index > 0 {
            output.push('/');
        }
        syntax::push_encoded_segment(&mut output, segment);
    }
    output
}

impl Target {
    pub fn symbol(root: SymbolId, members: Vec<SymbolId>) -> Self {
        let mut canonical = root.as_str().to_owned();
        for member in &members {
            canonical.push('/');
            canonical.push_str(member.as_str());
        }
        Self {
            canonical,
            address: TargetAddress::Symbol { root, members },
            selector: None,
        }
    }

    pub fn media(path: impl Into<String>) -> Self {
        let path = path.into();
        let canonical = media_address(&path);
        Self {
            canonical,
            address: TargetAddress::Media { path },
            selector: None,
        }
    }

    pub fn parse(value: &str) -> Result<Self, Diagnostic> {
        let inner = match value
            .strip_prefix("@{")
            .and_then(|rest| rest.strip_suffix('}'))
        {
            Some(inner) => inner,
            None => value,
        };
        let reference = syntax::parse_address(inner);
        if let Some(error) = reference.error() {
            return Err(Diagnostic::new(
                DiagnosticCode::new(error.code().code()),
                Severity::Error,
                error.span(),
                String::new(),
            ));
        }
        let address = match reference.address() {
            Some(syntax::Address::Symbol(symbol)) => {
                let root = SymbolId::parse(symbol.root().text()).map_err(|mut diagnostic| {
                    diagnostic.range = symbol.root().span();
                    diagnostic
                })?;
                let mut members = Vec::with_capacity(symbol.members().len());
                for member in symbol.members() {
                    members.push(SymbolId::parse(member.text()).map_err(|mut diagnostic| {
                        diagnostic.range = member.span();
                        diagnostic
                    })?);
                }
                TargetAddress::Symbol { root, members }
            }
            Some(syntax::Address::Media(media)) => TargetAddress::Media {
                path: media.decoded_path().to_owned(),
            },
            None => {
                return Err(Diagnostic::new(
                    DiagnosticCode::new("project_model.ref.unexpected_token"),
                    Severity::Error,
                    0..value.len(),
                    String::new(),
                ));
            }
        };
        let mut target = Self {
            canonical: reference
                .address()
                .map_or_else(String::new, |address| match address {
                    syntax::Address::Symbol(symbol) => symbol.canonical(),
                    syntax::Address::Media(media) => media.canonical(),
                }),
            address,
            selector: None,
        };
        if let Some(selector) = reference.selector() {
            target = target.with_selector(selector.value());
        }
        Ok(target)
    }

    pub fn with_selector(mut self, selector: SelectorValue) -> Self {
        self.canonical = format!("{}#{}", self.address_text(), selector_text(selector));
        self.selector = Some(selector);
        self
    }

    pub fn as_str(&self) -> &str {
        &self.canonical
    }

    pub fn address_text(&self) -> String {
        match &self.address {
            TargetAddress::Symbol { root, members } => {
                let mut text = root.as_str().to_owned();
                for member in members {
                    text.push('/');
                    text.push_str(member.as_str());
                }
                text
            }
            TargetAddress::Media { path } => media_address(path),
        }
    }

    pub fn address(&self) -> &TargetAddress {
        &self.address
    }

    pub fn root(&self) -> Option<&SymbolId> {
        match &self.address {
            TargetAddress::Symbol { root, .. } => Some(root),
            TargetAddress::Media { .. } => None,
        }
    }

    pub fn members(&self) -> &[SymbolId] {
        match &self.address {
            TargetAddress::Symbol { members, .. } => members,
            TargetAddress::Media { .. } => &[],
        }
    }

    pub fn media_path(&self) -> Option<&str> {
        match &self.address {
            TargetAddress::Media { path } => Some(path),
            TargetAddress::Symbol { .. } => None,
        }
    }

    pub fn selector(&self) -> Option<SelectorValue> {
        self.selector
    }

    pub fn is_media(&self) -> bool {
        matches!(self.address, TargetAddress::Media { .. })
    }

    pub fn as_braced(&self) -> String {
        format!("@{{{}}}", self.canonical)
    }
}

impl Display for Target {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.canonical)
    }
}

pub fn selector_text(selector: SelectorValue) -> String {
    match selector {
        SelectorValue::Name => "name".to_owned(),
        SelectorValue::Summary => "summary".to_owned(),
        SelectorValue::Desc => "desc".to_owned(),
        SelectorValue::Image => "image".to_owned(),
        SelectorValue::Output => "output".to_owned(),
        SelectorValue::First => "first".to_owned(),
        SelectorValue::Last => "last".to_owned(),
        SelectorValue::Time(time) => format!("t={}ms", time.get()),
        SelectorValue::Frame(frame) => format!("f={}", frame.get()),
        SelectorValue::Ratio(ratio) => {
            let basis_points = ratio.get();
            let whole = basis_points / 10_000;
            let fraction = basis_points % 10_000;
            if fraction == 0 {
                format!("at={whole}")
            } else {
                format!("at={whole}.{fraction:04}")
            }
        }
        SelectorValue::Unknown => String::new(),
    }
}

pub fn parse_target(value: &str) -> Result<Target, Diagnostic> {
    Target::parse(value)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum UsageOrigin {
    Prompt,
    Input,
    EntityDescription,
    EntitySummary,
    DocumentBody,
    OutputBody,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Usage {
    pub(crate) target: Target,
    pub(crate) resolved_address: String,
    pub(crate) scope: SymbolScope,
    pub(crate) path: String,
    pub(crate) revision: String,
    pub(crate) range: Range<usize>,
    pub(crate) origin: UsageOrigin,
    pub(crate) role: Option<String>,
    pub(crate) segments: crate::compiler::UsageSegments,
}

impl Usage {
    pub fn target(&self) -> &Target {
        &self.target
    }

    pub fn resolved_address(&self) -> &str {
        &self.resolved_address
    }

    pub fn scope(&self) -> &SymbolScope {
        &self.scope
    }

    pub(crate) fn target_key(&self) -> String {
        self.scope.qualified_address(&self.resolved_address)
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

    pub fn origin(&self) -> UsageOrigin {
        self.origin
    }

    pub fn role(&self) -> Option<&str> {
        self.role.as_deref()
    }
}

#[derive(Clone, Debug)]
pub(crate) enum DeltaContent {
    Valid(Box<ParsedSource>),
    Invalid(Vec<Diagnostic>),
    Removed,
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct FileDelta {
    pub(crate) path: String,
    pub(crate) revision: String,
    pub(crate) content: DeltaContent,
}

impl FileDelta {
    pub(crate) fn valid(path: String, revision: String, source: ParsedSource) -> Self {
        Self {
            path,
            revision,
            content: DeltaContent::Valid(Box::new(source)),
        }
    }

    pub(crate) fn invalid(path: String, revision: String, diagnostics: Vec<Diagnostic>) -> Self {
        Self {
            path,
            revision,
            content: DeltaContent::Invalid(diagnostics),
        }
    }

    pub fn remove(path: impl Into<String>) -> Self {
        let path = path.into();
        Self {
            path,
            revision: String::new(),
            content: DeltaContent::Removed,
        }
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn is_removal(&self) -> bool {
        matches!(self.content, DeltaContent::Removed)
    }

    pub fn is_valid(&self) -> bool {
        matches!(self.content, DeltaContent::Valid(_))
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        match &self.content {
            DeltaContent::Invalid(diagnostics) => diagnostics,
            DeltaContent::Valid(source) => &source.diagnostics,
            DeltaContent::Removed => &[],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NodeCompileState {
    Pending,
    Invalid,
    Ready {
        fingerprint: String,
        legacy_fingerprint: Option<String>,
        content_bound: bool,
    },
}

impl NodeCompileState {
    pub fn ready(fingerprint: impl Into<String>) -> Self {
        Self::Ready {
            fingerprint: fingerprint.into(),
            legacy_fingerprint: None,
            content_bound: true,
        }
    }

    pub fn unbound(fingerprint: impl Into<String>) -> Self {
        Self::Ready {
            fingerprint: fingerprint.into(),
            legacy_fingerprint: None,
            content_bound: false,
        }
    }

    pub fn with_legacy_fingerprint(mut self, fingerprint: impl Into<String>) -> Self {
        if let Self::Ready {
            legacy_fingerprint, ..
        } = &mut self
        {
            *legacy_fingerprint = Some(fingerprint.into());
        }
        self
    }

    pub fn fingerprint(&self) -> Option<&str> {
        match self {
            Self::Ready { fingerprint, .. } => Some(fingerprint),
            Self::Pending | Self::Invalid => None,
        }
    }

    pub fn matches_recorded(&self, recorded: &str) -> bool {
        match self {
            Self::Ready {
                fingerprint,
                legacy_fingerprint,
                ..
            } => {
                fingerprint.as_str() == recorded
                    || legacy_fingerprint.as_deref() == Some(recorded)
            }
            Self::Pending | Self::Invalid => false,
        }
    }

    pub fn content_bound(&self) -> bool {
        match self {
            Self::Ready { content_bound, .. } => *content_bound,
            Self::Pending | Self::Invalid => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OutputVerification {
    Missing,
    Unverified,
    Verified,
    Mismatched,
}

impl OutputVerification {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Unverified => "unverified",
            Self::Verified => "verified",
            Self::Mismatched => "mismatched",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FreshnessInput {
    pub(crate) scope: SymbolScope,
    pub(crate) node: SymbolId,
    pub(crate) compile: NodeCompileState,
    pub(crate) run_fingerprint: Option<String>,
    pub(crate) output: OutputVerification,
}

impl FreshnessInput {
    pub fn new(node: SymbolId, compile: NodeCompileState, output: OutputVerification) -> Self {
        Self::new_in(SymbolScope::Global, node, compile, output)
    }

    pub fn new_in(
        scope: SymbolScope,
        node: SymbolId,
        compile: NodeCompileState,
        output: OutputVerification,
    ) -> Self {
        Self {
            scope,
            node,
            compile,
            run_fingerprint: None,
            output,
        }
    }

    pub fn with_run_fingerprint(mut self, fingerprint: impl Into<String>) -> Self {
        self.run_fingerprint = Some(fingerprint.into());
        self
    }

    pub fn node(&self) -> &SymbolId {
        &self.node
    }

    pub fn scope(&self) -> &SymbolScope {
        &self.scope
    }

    pub fn key(&self) -> NodeKey {
        NodeKey::new(self.scope.clone(), self.node.clone())
    }

    pub fn compile(&self) -> &NodeCompileState {
        &self.compile
    }

    pub fn run_fingerprint(&self) -> Option<&str> {
        self.run_fingerprint.as_deref()
    }

    pub fn output(&self) -> OutputVerification {
        self.output
    }
}

#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct SemanticUpdate {
    pub(crate) files: Vec<FileDelta>,
    pub(crate) directories: BTreeMap<String, String>,
    pub(crate) facts: Vec<crate::compiler::MediaFactResult>,
    pub(crate) freshness_inputs: Vec<FreshnessInput>,
    pub(crate) removed_freshness_inputs: Vec<NodeKey>,
    pub(crate) defaults: Option<CreativeDefaults>,
}

impl SemanticUpdate {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_file(mut self, delta: FileDelta) -> Self {
        self.files.push(delta);
        self
    }

    pub fn remove_file(mut self, path: impl Into<String>) -> Self {
        self.files.push(FileDelta::remove(path));
        self
    }

    pub fn with_directory_revision(
        mut self,
        path: impl Into<String>,
        revision: impl Into<String>,
    ) -> Self {
        self.directories.insert(path.into(), revision.into());
        self
    }

    pub fn with_media_facts(mut self, facts: crate::compiler::MediaFactResult) -> Self {
        self.facts.push(facts);
        self
    }

    pub fn with_freshness_input(mut self, input: FreshnessInput) -> Self {
        self.freshness_inputs.push(input);
        self
    }

    pub fn without_freshness_input(mut self, node: SymbolId) -> Self {
        self.removed_freshness_inputs.push(NodeKey::global(node));
        self
    }

    pub fn without_freshness_input_in(mut self, scope: SymbolScope, node: SymbolId) -> Self {
        self.removed_freshness_inputs
            .push(NodeKey::new(scope, node));
        self
    }

    pub fn freshness_inputs(&self) -> &[FreshnessInput] {
        &self.freshness_inputs
    }

    pub fn with_defaults(mut self, defaults: CreativeDefaults) -> Self {
        self.defaults = Some(defaults);
        self
    }

    pub fn files(&self) -> &[FileDelta] {
        &self.files
    }

    pub fn changes_sources(&self) -> bool {
        !self.files.is_empty() || !self.directories.is_empty() || self.defaults.is_some()
    }

    pub fn directories(&self) -> &BTreeMap<String, String> {
        &self.directories
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum SymbolCategory {
    Project,
    Entity,
    Variant,
    Media,
    GenerationNode,
    Document,
    Section,
    TimeMarker,
}

impl SymbolCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Entity => "entity",
            Self::Variant => "variant",
            Self::Media => "media",
            Self::GenerationNode => "generation_node",
            Self::Document => "document",
            Self::Section => "section",
            Self::TimeMarker => "time_marker",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SymbolDetails {
    pub(crate) summary: Option<String>,
    pub(crate) description: Option<String>,
    pub(crate) media_source: Option<String>,
    pub(crate) media_type: Option<MediaType>,
    pub(crate) prompt: Option<String>,
    pub(crate) prompt_ranges: Vec<Range<usize>>,
    pub(crate) params: Option<crate::schema::GenerationParams>,
    pub(crate) marker_time: Option<MarkerTime>,
    pub(crate) section_body: Option<Range<usize>>,
    pub(crate) entity_kind: Option<EntityKind>,
    pub(crate) generation_kind: Option<GenerationKind>,
    pub(crate) locked: bool,
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SymbolRow {
    pub(crate) address: String,
    pub(crate) scope: SymbolScope,
    pub(crate) root: SymbolId,
    pub(crate) members: Vec<SymbolId>,
    pub(crate) category: SymbolCategory,
    pub(crate) display_name: String,
    pub(crate) aliases: Vec<String>,
    pub(crate) file: String,
    pub(crate) revision: String,
    pub(crate) definition: Range<usize>,
    pub(crate) search: SearchForms,
    pub(crate) details: SymbolDetails,
}

impl SymbolRow {
    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn scope(&self) -> &SymbolScope {
        &self.scope
    }

    pub fn qualified_address(&self) -> String {
        self.scope.qualified_address(&self.address)
    }

    pub(crate) fn row_key(&self) -> String {
        self.qualified_address()
    }

    pub(crate) fn node_key(&self) -> NodeKey {
        NodeKey::new(self.scope.clone(), self.root.clone())
    }

    pub fn root(&self) -> &SymbolId {
        &self.root
    }

    pub fn members(&self) -> &[SymbolId] {
        &self.members
    }

    pub fn category(&self) -> SymbolCategory {
        self.category
    }

    pub fn display_name(&self) -> &str {
        &self.display_name
    }

    pub fn aliases(&self) -> &[String] {
        &self.aliases
    }

    pub fn file(&self) -> &str {
        &self.file
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn definition(&self) -> &Range<usize> {
        &self.definition
    }

    pub fn search(&self) -> &SearchForms {
        &self.search
    }

    pub fn summary(&self) -> Option<&str> {
        self.details.summary.as_deref()
    }

    pub fn description(&self) -> Option<&str> {
        self.details.description.as_deref()
    }

    pub fn media_source(&self) -> Option<&str> {
        self.details.media_source.as_deref()
    }

    pub fn media_type(&self) -> Option<MediaType> {
        self.details.media_type
    }

    pub fn entity_kind(&self) -> Option<EntityKind> {
        self.details.entity_kind
    }

    pub fn generation_kind(&self) -> Option<GenerationKind> {
        self.details.generation_kind
    }

    pub fn generation_locked(&self) -> bool {
        self.details.locked
    }

    pub fn marker_time(&self) -> Option<&MarkerTime> {
        self.details.marker_time.as_ref()
    }

    pub fn section_body(&self) -> Option<&Range<usize>> {
        self.details.section_body.as_ref()
    }

    pub fn generation_params(&self) -> Option<&crate::schema::GenerationParams> {
        self.details.params.as_ref()
    }

    pub fn generation_prompt(&self) -> Option<&str> {
        self.details.prompt.as_deref()
    }

    pub fn generation_prompt_range(&self, offset: usize) -> Option<&Range<usize>> {
        self.details
            .prompt_ranges
            .iter()
            .find(|range| range.contains(&offset))
    }

    pub fn location(&self) -> SourceLocation {
        SourceLocation::new(
            self.file.clone(),
            self.definition.clone(),
            self.revision.clone(),
        )
    }
}

const SHARD_COUNT: usize = 64;

#[derive(Clone, Debug)]
pub(crate) struct ShardedMap<K, V> {
    shards: Vec<Arc<BTreeMap<K, V>>>,
}

impl<K, V> Default for ShardedMap<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K, V> ShardedMap<K, V> {
    pub(crate) fn new() -> Self {
        Self {
            shards: (0..SHARD_COUNT)
                .map(|_| Arc::new(BTreeMap::new()))
                .collect(),
        }
    }
}

impl<K, V> ShardedMap<K, V>
where
    K: Ord + Hash + Clone,
    V: Clone,
{
    fn shard_of<Q>(&self, key: &Q) -> usize
    where
        Q: Hash + ?Sized,
    {
        let mut hasher = DefaultHasher::new();
        key.hash(&mut hasher);
        (hasher.finish() as usize) % SHARD_COUNT
    }

    pub(crate) fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Hash + Ord + ?Sized,
    {
        self.shards
            .get(self.shard_of(key))
            .and_then(|shard| shard.get(key))
    }

    pub(crate) fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Hash + Ord + ?Sized,
    {
        self.get(key).is_some()
    }

    pub(crate) fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
        Q: Hash + Ord + ?Sized,
    {
        let shard = self.shard_of(key);
        self.shards
            .get_mut(shard)
            .map(Arc::make_mut)
            .and_then(|shard| shard.get_mut(key))
    }

    pub(crate) fn insert(&mut self, key: K, value: V) -> Option<V> {
        let shard = self.shard_of(&key);
        self.shards
            .get_mut(shard)
            .map(Arc::make_mut)
            .and_then(|shard| shard.insert(key, value))
    }

    pub(crate) fn remove<Q>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
        Q: Hash + Ord + ?Sized,
    {
        let shard = self.shard_of(key);
        self.shards
            .get_mut(shard)
            .map(Arc::make_mut)
            .and_then(|shard| shard.remove(key))
    }

    pub(crate) fn entry_or_default(&mut self, key: K) -> Option<&mut V>
    where
        V: Default,
    {
        let shard = self.shard_of(&key);
        self.shards
            .get_mut(shard)
            .map(Arc::make_mut)
            .map(|shard| shard.entry(key).or_default())
    }

    pub(crate) fn iter(&self) -> ShardedEntryIter<'_, K, V> {
        ShardedEntryIter {
            shards: self.shards.iter(),
            current: None,
        }
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = &K> {
        self.iter().map(|(key, _)| key)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.shards.iter().all(|shard| shard.is_empty())
    }

    pub(crate) fn values(&self) -> impl Iterator<Item = &V> {
        self.iter().map(|(_, value)| value)
    }
}

pub(crate) struct ShardedEntryIter<'a, K, V> {
    shards: std::slice::Iter<'a, Arc<BTreeMap<K, V>>>,
    current: Option<std::collections::btree_map::Iter<'a, K, V>>,
}

impl<'a, K, V> Iterator for ShardedEntryIter<'a, K, V> {
    type Item = (&'a K, &'a V);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(current) = &mut self.current {
                if let Some(entry) = current.next() {
                    return Some(entry);
                }
                self.current = None;
            }
            let shard = self.shards.next()?;
            self.current = Some(shard.iter());
        }
    }
}

impl<'a, K, V> IntoIterator for &'a ShardedMap<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = ShardedEntryIter<'a, K, V>;

    fn into_iter(self) -> Self::IntoIter {
        ShardedEntryIter {
            shards: self.shards.iter(),
            current: None,
        }
    }
}

impl<K, V> ShardedMap<K, V>
where
    K: Ord + Hash + Clone,
    V: Clone,
{
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&K, &mut V) -> bool) {
        for shard in &mut self.shards {
            Arc::make_mut(shard).retain(|key, value| keep(key, value));
        }
    }

    pub(crate) fn clear(&mut self) {
        for shard in &mut self.shards {
            Arc::make_mut(shard).clear();
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct StoredFile {
    pub(crate) revision: String,
    pub(crate) text: Arc<str>,
    pub(crate) valid: bool,
    pub(crate) parse_diagnostics: Vec<Diagnostic>,
}

#[derive(Clone, Debug)]
pub struct SemanticSnapshot {
    pub(crate) version: u64,
    pub(crate) defaults: CreativeDefaults,
    pub(crate) files: ShardedMap<String, StoredFile>,
    pub(crate) rows: ShardedMap<String, SymbolRow>,
    pub(crate) duplicate_rows: ShardedMap<String, Vec<SymbolRow>>,
    pub(crate) rows_by_file: ShardedMap<String, Vec<String>>,
    pub(crate) children: ShardedMap<String, Vec<String>>,
    pub(crate) root_rows: ShardedMap<NodeKey, Vec<String>>,
    pub(crate) duplicate_roots: ShardedMap<NodeKey, Vec<String>>,
    pub(crate) raw_usages: ShardedMap<String, Vec<RawUsage>>,
    pub(crate) heading_candidates: ShardedMap<String, Vec<HeadingCandidate>>,
    pub(crate) file_usages: ShardedMap<String, Vec<Usage>>,
    pub(crate) usages_by_target: ShardedMap<String, Vec<Usage>>,
    pub(crate) unresolved_targets_by_file: ShardedMap<String, Vec<String>>,
    pub(crate) unresolved_files_by_target: ShardedMap<String, Vec<String>>,
    pub(crate) reference_diagnostics: ShardedMap<String, Vec<Diagnostic>>,
    pub(crate) cross_diagnostics: ShardedMap<String, Vec<Diagnostic>>,
    pub(crate) diagnostics: ShardedMap<String, Vec<Diagnostic>>,
    pub(crate) text_outputs: ShardedMap<NodeKey, TextOutput>,
    pub(crate) text_outputs_by_file: ShardedMap<String, (NodeKey, TextOutput)>,
    pub(crate) media_outputs: ShardedMap<NodeKey, String>,
    pub(crate) media_outputs_by_file: ShardedMap<String, (NodeKey, String)>,
    pub(crate) output_files: ShardedMap<String, NodeKey>,
    pub(crate) graph: Arc<DependencyGraph>,
    pub(crate) graph_signature: Option<u64>,
    pub(crate) cyclic_nodes: ShardedMap<NodeKey, ()>,
    pub(crate) facts: Arc<MediaFacts>,
    pub(crate) freshness_inputs: ShardedMap<NodeKey, FreshnessInput>,
    pub(crate) conflicted_outputs: ShardedMap<NodeKey, ()>,
}

impl Default for SemanticSnapshot {
    fn default() -> Self {
        Self::empty()
    }
}

impl SemanticSnapshot {
    pub fn empty() -> Self {
        Self {
            version: 0,
            defaults: CreativeDefaults::default(),
            files: ShardedMap::new(),
            rows: ShardedMap::new(),
            duplicate_rows: ShardedMap::new(),
            rows_by_file: ShardedMap::new(),
            children: ShardedMap::new(),
            root_rows: ShardedMap::new(),
            duplicate_roots: ShardedMap::new(),
            raw_usages: ShardedMap::new(),
            heading_candidates: ShardedMap::new(),
            file_usages: ShardedMap::new(),
            usages_by_target: ShardedMap::new(),
            unresolved_targets_by_file: ShardedMap::new(),
            unresolved_files_by_target: ShardedMap::new(),
            reference_diagnostics: ShardedMap::new(),
            cross_diagnostics: ShardedMap::new(),
            diagnostics: ShardedMap::new(),
            text_outputs: ShardedMap::new(),
            text_outputs_by_file: ShardedMap::new(),
            media_outputs: ShardedMap::new(),
            media_outputs_by_file: ShardedMap::new(),
            output_files: ShardedMap::new(),
            graph: Arc::new(DependencyGraph::default()),
            graph_signature: None,
            cyclic_nodes: ShardedMap::new(),
            facts: Arc::new(MediaFacts::default()),
            freshness_inputs: ShardedMap::new(),
            conflicted_outputs: ShardedMap::new(),
        }
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn creative_defaults(&self) -> &CreativeDefaults {
        &self.defaults
    }

    pub fn diagnostics(&self, path: &str) -> &[Diagnostic] {
        self.diagnostics.get(path).map_or(&[], Vec::as_slice)
    }

    pub fn references(&self, target: &Target) -> &[Usage] {
        self.references_in(&SymbolScope::Global, target)
    }

    pub fn references_in(&self, scope: &SymbolScope, target: &Target) -> &[Usage] {
        let resolved = crate::compiler::resolve_internal_in_scope(self, scope, target)
            .map(|resolved| resolved.scope.qualified_address(&resolved.address))
            .unwrap_or_else(|_| target.address_text());
        self.usages_by_target
            .get(&resolved)
            .map_or(&[], Vec::as_slice)
    }

    pub fn file_reference_targets(&self, path: &str) -> impl Iterator<Item = &Target> + '_ {
        self.raw_usages
            .get(path)
            .into_iter()
            .flatten()
            .map(|usage| &usage.target)
    }

    pub fn freshness(&self, node: &SymbolId) -> Option<Freshness> {
        self.freshness_in(&NodeKey::global(node.clone()))
    }

    pub fn freshness_in(&self, node: &NodeKey) -> Option<Freshness> {
        let row = self.row_by_key(node)?;
        let mut visiting = std::collections::BTreeSet::new();
        let mut cache = BTreeMap::new();
        Some(self.compute_freshness_inner(row, &mut visiting, &mut cache))
    }

    pub fn symbols(&self) -> impl Iterator<Item = &SymbolRow> {
        self.rows.values()
    }

    pub fn rows_in_scope(&self, scope: &SymbolScope) -> impl Iterator<Item = &SymbolRow> + '_ {
        let scope = scope.clone();
        self.rows
            .values()
            .filter(move |row| row.scope == scope)
    }

    pub fn global_rows(&self) -> impl Iterator<Item = &SymbolRow> + '_ {
        self.rows_in_scope(&SymbolScope::Global)
    }

    pub fn root_symbols(&self) -> impl Iterator<Item = &SymbolRow> + '_ {
        let exclude_duplicates = self.duplicate_roots.is_empty();
        self.rows.values().filter(move |row| {
            row.members.is_empty()
                && (exclude_duplicates || !self.duplicate_roots.contains_key(&row.node_key()))
        })
    }

    pub fn children_of(&self, address: &str) -> Option<&[String]> {
        self.children.get(address).map(Vec::as_slice)
    }

    pub fn children_of_in(&self, scope: &SymbolScope, address: &str) -> Option<&[String]> {
        self.children
            .get(&scope.qualified_address(address))
            .map(Vec::as_slice)
    }

    pub fn row(&self, address: &str) -> Option<&SymbolRow> {
        self.rows
            .get(address)
            .filter(|row| row.scope == SymbolScope::Global)
    }

    pub fn row_in_scope(&self, scope: &SymbolScope, address: &str) -> Option<&SymbolRow> {
        self.rows.get(&scope.qualified_address(address))
    }

    pub fn resolve_row(&self, address: &str) -> Option<&SymbolRow> {
        if let Some(row) = self.row(address) {
            return Some(row);
        }
        let parsed = Target::parse(address).ok()?;
        let text = parsed.address_text();
        self.rows
            .values()
            .find(|row| row.address() == address || row.address() == text)
    }

    pub fn resolve_row_in_scope(&self, scope: &SymbolScope, address: &str) -> Option<&SymbolRow> {
        self.row_in_scope(scope, address)
            .or_else(|| self.row(address))
    }

    pub(crate) fn row_by_key(&self, node: &NodeKey) -> Option<&SymbolRow> {
        self.rows.get(&node.qualified_address())
    }

    pub fn text(&self, path: &str) -> Option<&str> {
        self.files.get(path).map(|file| file.text.as_ref())
    }

    pub fn facts(&self) -> &MediaFacts {
        self.facts.as_ref()
    }

    pub fn output_media(&self, node: &SymbolId) -> Option<(&str, MediaType)> {
        self.output_media_in(&NodeKey::global(node.clone()))
    }

    pub fn output_media_in(&self, node: &NodeKey) -> Option<(&str, MediaType)> {
        let path = self.media_outputs.get(node)?;
        Some((path.as_str(), MediaType::from_path(path)))
    }

    pub fn generation_nodes(&self) -> impl Iterator<Item = &SymbolRow> {
        self.rows
            .values()
            .filter(|row| row.category == SymbolCategory::GenerationNode)
    }

    pub fn dependencies(&self, node: &SymbolId) -> Vec<&SymbolId> {
        self.graph.dependencies(node)
    }

    pub fn dependencies_in(&self, node: &NodeKey) -> Vec<&NodeKey> {
        self.graph.dependencies_in(node)
    }

    pub(crate) fn graph_layers(
        &self,
        targets: &[NodeKey],
        eligible: &std::collections::BTreeSet<NodeKey>,
    ) -> Result<Vec<Vec<NodeKey>>, Vec<NodeKey>> {
        self.graph.topological_layers_in(targets, eligible)
    }

    pub fn dependents(&self, node: &SymbolId) -> Vec<&SymbolId> {
        self.graph.dependents(node)
    }

    pub fn dependents_in(&self, node: &NodeKey) -> Vec<&NodeKey> {
        self.graph.dependents_in(node)
    }

    fn compute_freshness_inner(
        &self,
        row: &SymbolRow,
        visiting: &mut std::collections::BTreeSet<NodeKey>,
        cache: &mut BTreeMap<NodeKey, Freshness>,
    ) -> Freshness {
        let key = row.node_key();
        if let Some(&cached) = cache.get(&key) {
            return cached;
        }
        if !visiting.insert(key.clone()) {
            return Freshness::Invalid;
        }
        let result = self.compute_freshness_uncached(row, visiting, cache);
        visiting.remove(&key);
        cache.insert(key, result);
        result
    }

    fn compute_freshness_uncached(
        &self,
        row: &SymbolRow,
        visiting: &mut std::collections::BTreeSet<NodeKey>,
        cache: &mut BTreeMap<NodeKey, Freshness>,
    ) -> Freshness {
        if row.category != SymbolCategory::GenerationNode {
            return Freshness::Invalid;
        }
        let key = row.node_key();
        if self.cyclic_nodes.contains_key(&key)
            || self.duplicate_roots.contains_key(&key)
            || self.conflicted_outputs.contains_key(&key)
        {
            return Freshness::Invalid;
        }
        if self.has_error_in_file(&row.file) {
            return Freshness::Invalid;
        }
        let has_output =
            self.media_outputs.contains_key(&key) || self.text_outputs.contains_key(&key);
        if !has_output {
            return Freshness::MissingOutput;
        }
        let dependencies = self.dependencies_in(&key);
        if dependencies.iter().any(|dependency| *dependency == &key) {
            return Freshness::Invalid;
        }
        let input = self.freshness_inputs.get(&key);
        if let Some(input) = input {
            match input.compile() {
                NodeCompileState::Pending => return Freshness::PendingFacts,
                NodeCompileState::Invalid => return Freshness::Invalid,
                NodeCompileState::Ready { .. } => {}
            }
        }
        let upstream_stale = dependencies
            .into_iter()
            .filter(|dependency| {
                self.row_by_key(dependency)
                    .is_some_and(|row| row.category == SymbolCategory::GenerationNode)
            })
            .any(|dependency| self.dependency_blocks_reuse_inner(dependency, visiting, cache));
        if upstream_stale {
            return Freshness::Stale;
        }
        let Some(input) = input else {
            return Freshness::UnverifiedOutput;
        };
        let Some(recorded) = input.run_fingerprint() else {
            return Freshness::UnverifiedOutput;
        };
        let NodeCompileState::Ready { content_bound, .. } = input.compile() else {
            return Freshness::UnverifiedOutput;
        };
        if !input.compile().matches_recorded(recorded) {
            return Freshness::Stale;
        }
        match input.output() {
            OutputVerification::Mismatched => return Freshness::Stale,
            OutputVerification::Missing => return Freshness::MissingOutput,
            OutputVerification::Unverified => return Freshness::UnverifiedOutput,
            OutputVerification::Verified => {}
        }
        if !*content_bound {
            return Freshness::UnverifiedOutput;
        }
        Freshness::Fresh
    }

    fn dependency_blocks_reuse_inner(
        &self,
        dependency: &NodeKey,
        visiting: &mut std::collections::BTreeSet<NodeKey>,
        cache: &mut BTreeMap<NodeKey, Freshness>,
    ) -> bool {
        let locked = self
            .row_by_key(dependency)
            .is_some_and(|row| row.generation_locked());
        if !locked {
            return self.node_not_fresh_inner(dependency, visiting, cache);
        }
        self.freshness_inputs
            .get(dependency)
            .is_some_and(|input| input.output() == OutputVerification::Mismatched)
    }

    pub(crate) fn rows_for_root(&self, key: &NodeKey) -> Vec<&SymbolRow> {
        let address = key.qualified_address();
        let mut rows: Vec<&SymbolRow> = Vec::new();
        if let Some(entries) = self.duplicate_rows.get(&address) {
            for entry in entries {
                if !rows
                    .iter()
                    .any(|row| row.file == entry.file && row.definition == entry.definition)
                {
                    rows.push(entry);
                }
            }
        }
        if let Some(row) = self.rows.get(&address)
            && !rows.iter().any(|existing| {
                existing.file == row.file && existing.definition == row.definition
            })
        {
            rows.push(row);
        }
        rows
    }

    pub(crate) fn duplicate_root_rows(&self, key: &NodeKey) -> Vec<&SymbolRow> {
        if !self.duplicate_roots.contains_key(key) {
            return Vec::new();
        }
        self.rows_for_root(key)
    }

    pub(crate) fn runnable_conflict(&self, node: &NodeKey) -> Option<Diagnostic> {
        let row = self.row_by_key(node)?;
        if self.duplicate_roots.contains_key(node) {
            let mut diagnostic = Diagnostic::new(
                DiagnosticCode::DUPLICATE_ID,
                Severity::Error,
                row.definition.clone(),
                row.revision.clone(),
            )
            .with_field("id")
            .with_expected("a unique id");
            for other in self.duplicate_root_rows(node) {
                if other.file == row.file && other.definition == row.definition {
                    continue;
                }
                diagnostic = diagnostic.with_related(RelatedLocation::in_file(
                    other.file.clone(),
                    other.definition.clone(),
                    other.revision.clone(),
                ));
            }
            return Some(diagnostic);
        }
        if self.conflicted_outputs.contains_key(node) {
            return Some(
                Diagnostic::new(
                    DiagnosticCode::OUTPUT_OWNER_CONFLICT,
                    Severity::Error,
                    row.definition.clone(),
                    row.revision.clone(),
                )
                .with_field("node")
                .with_expected("unique-output-owner"),
            );
        }
        None
    }

    fn has_error_in_file(&self, path: &str) -> bool {
        self.diagnostics(path)
            .iter()
            .any(|diagnostic| diagnostic.has_error())
    }

    fn node_not_fresh_inner(
        &self,
        node: &NodeKey,
        visiting: &mut std::collections::BTreeSet<NodeKey>,
        cache: &mut BTreeMap<NodeKey, Freshness>,
    ) -> bool {
        self.row_by_key(node)
            .map(|row| self.compute_freshness_inner(row, visiting, cache) != Freshness::Fresh)
            .unwrap_or(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generation_prompt_range_lookup_finds_the_range_containing_the_offset() {
        let details = SymbolDetails {
            prompt_ranges: vec![10..20, 30..45],
            ..SymbolDetails::default()
        };
        let row = SymbolRow {
            address: "shot".to_owned(),
            scope: SymbolScope::Global,
            root: SymbolId::parse("shot").expect("symbol id"),
            members: Vec::new(),
            category: SymbolCategory::GenerationNode,
            display_name: "Shot".to_owned(),
            aliases: Vec::new(),
            file: "canvases/main/nodes/shot.xml".to_owned(),
            revision: "rev".to_owned(),
            definition: 0..8,
            search: SearchForms::default(),
            details,
        };

        assert_eq!(row.generation_prompt_range(35), Some(&(30..45)));
        assert_eq!(row.generation_prompt_range(10), Some(&(10..20)));
        assert_eq!(row.generation_prompt_range(45), None);
    }

    #[test]
    fn diagnostic_external_messages_are_bounded_and_redacted_in_debug_output() {
        let message = "s".repeat(MAX_DIAGNOSTIC_EXTERNAL_MESSAGE_CHARS + 100);
        let error = DiagnosticError::new("providers.bad_response").with_external_message(message);
        assert_eq!(
            error
                .external_message()
                .map(|message| message.chars().count()),
            Some(MAX_DIAGNOSTIC_EXTERNAL_MESSAGE_CHARS)
        );
        let debug = format!(
            "{:?}",
            DiagnosticError::new("providers.bad_response")
                .with_external_message("EXTERNAL_MARKER")
        );
        assert!(!debug.contains("EXTERNAL_MARKER"), "{debug}");
        assert!(debug.contains("[redacted]"), "{debug}");
    }

    #[test]
    fn media_targets_keep_a_canonical_reference_and_raw_media_path() {
        let parsed = Target::parse("media:imports/cover.png").expect("media target");
        assert_eq!(parsed.as_str(), "media:imports/cover.png");
        assert_eq!(parsed.as_braced(), "@{media:imports/cover.png}");
        assert_eq!(parsed.media_path(), Some("media/imports/cover.png"));
        assert!(parsed.is_media());
        let from_workspace_path = Target::media("media/imports/cover.png");
        assert_eq!(from_workspace_path.as_str(), "media:imports/cover.png");
        assert_eq!(
            from_workspace_path.as_braced(),
            "@{media:imports/cover.png}"
        );
    }
}
