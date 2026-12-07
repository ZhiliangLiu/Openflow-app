pub use crate::editor::RichTextEditor;

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EditorEvent {
    Changed,
    LinkActivated(String),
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
    Undo,
    Redo,
    InsertText(String),
    InsertMarkdown(String),
    InsertImage { source: String, alt: String },
    InsertTable { rows: usize, columns: usize },
    Table(TableCommand),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SearchSummary {
    pub matches: usize,
    pub current: Option<usize>,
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
