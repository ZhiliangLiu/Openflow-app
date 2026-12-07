use std::borrow::Cow;

use gpui_kit::base::UndoHistory;

use crate::contracts::EditError;
use crate::document::{BlockId, Leaf, Position, Selection, SourceDocument};
use crate::editing::{EditOperation, Transaction};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Splice {
    pub(crate) at: usize,
    pub(crate) removed: usize,
    pub(crate) inserted: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SessionChange {
    Unchanged,
    Selection,
    Display(BlockId),
    Content(Vec<Splice>),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Composition {
    pub(crate) position: Position,
    pub(crate) replaced: std::ops::Range<usize>,
    pub(crate) text: String,
    pub(crate) selected: Option<std::ops::Range<usize>>,
}

pub(crate) struct EditSession {
    document: SourceDocument,
    selection: Selection,
    stored_marks: Option<Vec<crate::document::Mark>>,
    history: UndoHistory<Transaction>,
    typing_end: Option<Position>,
    composition: Option<Composition>,
    read_only: bool,
    serialized: String,
    edited: bool,
}

impl EditSession {
    pub(crate) fn new(_document: SourceDocument) -> Result<EditSession, EditError> {
        Err(EditError::InvalidEdit)
    }

    pub(crate) fn document(&self) -> &SourceDocument {
        &self.document
    }

    pub(crate) fn selection(&self) -> Selection {
        self.selection
    }

    pub(crate) fn set_selection(&mut self, _selection: Selection) -> SessionChange {
        SessionChange::Unchanged
    }

    pub(crate) fn read_only(&self) -> bool {
        self.read_only
    }

    pub(crate) fn set_read_only(&mut self, _read_only: bool) -> SessionChange {
        SessionChange::Unchanged
    }

    pub(crate) fn edit(&mut self, _operation: EditOperation) -> Result<SessionChange, EditError> {
        Err(EditError::InvalidEdit)
    }

    pub(crate) fn apply_planned(
        &mut self,
        _transaction: Transaction,
    ) -> Result<SessionChange, EditError> {
        Err(EditError::InvalidEdit)
    }

    pub(crate) fn undo(&mut self) -> Result<SessionChange, EditError> {
        Err(EditError::InvalidEdit)
    }

    pub(crate) fn redo(&mut self) -> Result<SessionChange, EditError> {
        Err(EditError::InvalidEdit)
    }

    pub(crate) fn compose(
        &mut self,
        _text: &str,
        _selected: Option<std::ops::Range<usize>>,
    ) -> Result<SessionChange, EditError> {
        Err(EditError::InvalidEdit)
    }

    pub(crate) fn commit_composition(
        &mut self,
        _text: Option<&str>,
    ) -> Result<SessionChange, EditError> {
        Err(EditError::InvalidEdit)
    }

    pub(crate) fn cancel_composition(&mut self) -> SessionChange {
        SessionChange::Unchanged
    }

    pub(crate) fn composition(&self) -> Option<&Composition> {
        self.composition.as_ref()
    }

    pub(crate) fn display_leaf(&self, _block: BlockId, _leaf: u32) -> Option<Cow<'_, Leaf>> {
        None
    }

    pub(crate) fn edited_source(&self) -> Option<&str> {
        None
    }
}
