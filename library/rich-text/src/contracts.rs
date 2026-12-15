use std::collections::HashMap;

pub use crate::editor::{CaretSource, ReferenceBounds, RichTextEditor, RichTextSession};

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EditorEvent {
    Changed,
    LinkActivated(String),
    ReferenceActivated(String),
    ReferenceJumpRequested(String),
    ImageRequested(String),
    PasteRequested {
        text: Option<String>,
        paths: Vec<std::path::PathBuf>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EditError {
    UnsupportedStructure,
    InvalidEdit,
    ReadOnly,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReferenceCategory {
    #[default]
    Unknown,
    Entity,
    Variant,
    Document,
    Section,
    Generation,
    Media,
    Selector,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReferenceDisposition {
    #[default]
    Valid,
    Pending,
    Broken,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReferenceDisplay {
    pub name: String,
    pub category: ReferenceCategory,
    pub disposition: ReferenceDisposition,
    pub accessibility_label: String,
    pub interactive: bool,
    pub open_hint: Option<String>,
}

impl ReferenceDisplay {
    pub fn new(name: impl Into<String>) -> ReferenceDisplay {
        ReferenceDisplay {
            name: name.into(),
            ..ReferenceDisplay::default()
        }
    }

    pub fn category(mut self, category: ReferenceCategory) -> ReferenceDisplay {
        self.category = category;
        self
    }

    pub fn disposition(mut self, disposition: ReferenceDisposition) -> ReferenceDisplay {
        self.disposition = disposition;
        self
    }

    pub fn accessibility_label(mut self, label: impl Into<String>) -> ReferenceDisplay {
        self.accessibility_label = label.into();
        self
    }

    pub fn interactive(mut self, interactive: bool) -> ReferenceDisplay {
        self.interactive = interactive;
        self
    }

    pub fn open_hint(mut self, hint: impl Into<String>) -> ReferenceDisplay {
        self.open_hint = Some(hint.into());
        self
    }

    pub(crate) fn accessible_name(&self) -> String {
        if self.accessibility_label.is_empty() {
            self.name.clone()
        } else {
            self.accessibility_label.clone()
        }
    }
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SourceHighlightTone {
    Added,
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SourceHighlight {
    pub range: std::ops::Range<usize>,
    pub tone: SourceHighlightTone,
}

impl SourceHighlight {
    pub fn new(range: std::ops::Range<usize>, tone: SourceHighlightTone) -> SourceHighlight {
        SourceHighlight { range, tone }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReferenceSpan {
    pub source: String,
    pub display: ReferenceDisplay,
}

impl ReferenceSpan {
    pub fn new(source: impl Into<String>, display: ReferenceDisplay) -> ReferenceSpan {
        ReferenceSpan {
            source: source.into(),
            display,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReferenceCatalog {
    entries: HashMap<String, ReferenceDisplay>,
}

impl ReferenceCatalog {
    pub fn new() -> ReferenceCatalog {
        ReferenceCatalog::default()
    }

    pub fn from_spans(spans: impl IntoIterator<Item = ReferenceSpan>) -> ReferenceCatalog {
        let mut catalog = ReferenceCatalog::new();
        for span in spans {
            catalog.insert(span);
        }
        catalog
    }

    pub fn insert(&mut self, span: ReferenceSpan) {
        self.entries.insert(span.source, span.display);
    }

    pub fn display(&self, source: &str) -> Option<&ReferenceDisplay> {
        self.entries.get(source)
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum SearchMode {
    #[default]
    Displayed,
    Source,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SearchOptions {
    pub text: String,
    pub case_sensitive: bool,
    pub mode: SearchMode,
}

impl SearchOptions {
    pub fn new(text: impl Into<String>) -> SearchOptions {
        SearchOptions {
            text: text.into(),
            ..SearchOptions::default()
        }
    }

    pub fn case_sensitive(mut self, case_sensitive: bool) -> SearchOptions {
        self.case_sensitive = case_sensitive;
        self
    }

    pub fn mode(mut self, mode: SearchMode) -> SearchOptions {
        self.mode = mode;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum InlineMark {
    Bold,
    Italic,
    Strike,
    Code,
    Underline,
    Highlight,
    Superscript,
    Subscript,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BlockStyle {
    Paragraph,
    Heading(u8),
    CodeBlock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ListStyle {
    Bullet,
    Ordered,
    Task,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TextAlignment {
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TableCommand {
    InsertRowBefore,
    InsertRowAfter,
    DeleteRow,
    InsertColumnBefore,
    InsertColumnAfter,
    DeleteColumn,
    MergeCells,
    SplitCell,
    DeleteTable,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum EditorCommand {
    ToggleMark(InlineMark),
    SetBlockType(BlockStyle),
    ToggleQuote,
    ToggleList(ListStyle),
    SetAlignment(Option<TextAlignment>),
    ToggleTask,
    ToggleSourceMode,
    ToggleReferenceSource,
    CopySource,
    Undo,
    Redo,
    InsertText(String),
    InsertMarkdown(String),
    InsertImage { source: String, alt: String },
    InsertTable { rows: usize, columns: usize },
    Table(TableCommand),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SearchSummary {
    pub matches: usize,
    pub current: Option<usize>,
    pub replaced: usize,
    pub skipped: usize,
}

impl std::fmt::Display for EditError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            EditError::UnsupportedStructure => "unsupported structure",
            EditError::InvalidEdit => "invalid edit",
            EditError::ReadOnly => "read only",
        })
    }
}

impl std::error::Error for EditError {}

use std::cell::Cell;

std::thread_local! {
    static PERF_COUNTERS: Cell<RichTextPerfCounters> = const {
        Cell::new(RichTextPerfCounters {
            full_reassembles: 0,
            full_block_scans: 0,
            full_table_projections: 0,
        })
    };
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct RichTextPerfCounters {
    pub full_reassembles: u64,
    pub full_block_scans: u64,
    pub full_table_projections: u64,
}

pub fn perf_counters() -> RichTextPerfCounters {
    PERF_COUNTERS.with(Cell::get)
}

pub fn reset_perf_counters() {
    PERF_COUNTERS.with(|counters| counters.set(RichTextPerfCounters::default()));
}

pub(crate) fn record_full_reassemble() {
    PERF_COUNTERS.with(|counters| {
        let mut current = counters.get();
        current.full_reassembles = current.full_reassembles.saturating_add(1);
        counters.set(current);
    });
}

pub(crate) fn record_full_block_scan() {
    PERF_COUNTERS.with(|counters| {
        let mut current = counters.get();
        current.full_block_scans = current.full_block_scans.saturating_add(1);
        counters.set(current);
    });
}

pub(crate) fn record_full_table_projection() {
    PERF_COUNTERS.with(|counters| {
        let mut current = counters.get();
        current.full_table_projections = current.full_table_projections.saturating_add(1);
        counters.set(current);
    });
}
