use crate::contracts::EditError;
use crate::document::{BlockContent, SourceDocument};

pub(crate) fn parse_document(_source: &str) -> Result<SourceDocument, EditError> {
    Err(EditError::UnsupportedStructure)
}

pub(crate) fn parse_fragment(_text: &str) -> Result<Vec<BlockContent>, EditError> {
    Ok(Vec::new())
}
