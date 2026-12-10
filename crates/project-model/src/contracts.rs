use std::fmt::{self, Display, Formatter};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DiagnosticCode(&'static str);

impl DiagnosticCode {
    pub const INVALID_XML: Self = Self::new("invalid_xml");
    pub const INVALID_OUTPUT: Self = Self::new("invalid_output");
    pub const INVALID_IDENTITY: Self = Self::new("identity.invalid_id");
    pub const INVALID_ALIAS: Self = Self::new("identity.invalid_alias");
    pub const DUPLICATE_SEARCH_NAME: Self = Self::new("identity.duplicate_search_name");
    pub const UNKNOWN_ATTRIBUTE: Self = Self::new("xml.unknown_attribute");
    pub const DEFAULT_VARIANT_MISSING: Self = Self::new("entity.default_variant_missing");
    pub const DEFAULT_VARIANT_DUPLICATE: Self = Self::new("entity.default_variant_duplicate");
    pub const DUPLICATE_ID: Self = Self::new("duplicate_id");
    pub const OUTPUT_OWNER_CONFLICT: Self = Self::new("output_owner_conflict");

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
