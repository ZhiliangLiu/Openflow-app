use crate::contracts::EditError;
use crate::document::{BlockId, Selection, SourceDocument};
use crate::editing::Transaction;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SearchQuery {
    pub(crate) text: String,
    pub(crate) case_sensitive: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SearchMatch {
    pub(crate) block: BlockId,
    pub(crate) leaf: u32,
    pub(crate) range: std::ops::Range<usize>,
}

pub(crate) fn find(_document: &SourceDocument, _query: &SearchQuery) -> Vec<SearchMatch> {
    Vec::new()
}

pub(crate) fn plan_replace(
    _document: &SourceDocument,
    _selection: &Selection,
    _query: &SearchQuery,
    _matches: &[SearchMatch],
    _replacement: &str,
) -> Result<Transaction, EditError> {
    Err(EditError::InvalidEdit)
}
