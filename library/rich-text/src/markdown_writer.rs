use crate::contracts::EditError;
use crate::document::{BlockContent, LineEnding, SourceDocument};

pub(crate) fn needs_html(_content: &BlockContent) -> bool {
    false
}

pub(crate) fn write_block(
    _content: &BlockContent,
    _line_ending: LineEnding,
) -> Result<String, EditError> {
    Err(EditError::InvalidEdit)
}

pub(crate) fn serialize(_document: &SourceDocument) -> Result<String, EditError> {
    Err(EditError::InvalidEdit)
}
