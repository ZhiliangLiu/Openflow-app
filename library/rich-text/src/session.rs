use std::borrow::Cow;

use gpui_kit::base::UndoHistory;
use unicode_segmentation::UnicodeSegmentation;

use crate::contracts::EditError;
use crate::document::{
    BlockContent, BlockId, Leaf, Mark, MarkSpan, Position, Selection, SourceDocument,
};
use crate::editing::{self, Direction, EditOperation, Transaction};
use crate::markdown_writer::serialize;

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
    stored_marks: Option<Vec<Mark>>,
    history: UndoHistory<Transaction>,
    typing_end: Option<Position>,
    composition: Option<Composition>,
    read_only: bool,
    serialized: String,
    edited: bool,
}

impl EditSession {
    pub(crate) fn new(mut document: SourceDocument) -> Result<EditSession, EditError> {
        document.ensure_editable_leaf()?;
        let selection = document
            .first_position()
            .map(Selection::caret)
            .ok_or(EditError::InvalidEdit)?;
        let serialized = serialize(&document)?;
        let edited = serialized != document.original;
        Ok(EditSession {
            document,
            selection,
            stored_marks: None,
            history: UndoHistory::new().max_undos(100),
            typing_end: None,
            composition: None,
            read_only: false,
            serialized,
            edited,
        })
    }

    pub(crate) fn document(&self) -> &SourceDocument {
        &self.document
    }

    pub(crate) fn selection(&self) -> Selection {
        self.selection
    }

    pub(crate) fn set_selection(&mut self, selection: Selection) -> SessionChange {
        if selection == self.selection {
            return SessionChange::Unchanged;
        }
        if self.composition.is_some()
            && let Err(error) = self.commit_composition(None)
        {
            tracing::trace!(error = %error, "rich text composition commit failed");
        }
        self.selection = selection;
        self.stored_marks = None;
        self.typing_end = None;
        SessionChange::Selection
    }

    pub(crate) fn read_only(&self) -> bool {
        self.read_only
    }

    pub(crate) fn set_read_only(&mut self, read_only: bool) -> SessionChange {
        if read_only == self.read_only {
            return SessionChange::Unchanged;
        }
        if read_only {
            self.composition = None;
        }
        self.read_only = read_only;
        SessionChange::Selection
    }

    pub(crate) fn edit(&mut self, operation: EditOperation) -> Result<SessionChange, EditError> {
        if self.read_only {
            return Err(EditError::ReadOnly);
        }
        if self.composition.is_some() {
            self.commit_composition(None)?;
        }
        if let EditOperation::ToggleMark(mark) = &operation
            && self.selection.is_collapsed()
        {
            if matches!(mark, Mark::Link { .. }) {
                return Err(EditError::InvalidEdit);
            }
            let mut marks = self.stored_marks.clone().unwrap_or_else(|| {
                self.document
                    .leaf(self.selection.head)
                    .map(|leaf| leaf.marks_at(self.selection.head.offset))
                    .unwrap_or_default()
            });
            if let Some(index) = marks.iter().position(|candidate| candidate == mark) {
                marks.remove(index);
            } else {
                marks.push(mark.clone());
            }
            self.stored_marks = Some(marks);
            self.typing_end = None;
            return Ok(SessionChange::Selection);
        }
        let coalesce = matches!(
            &operation,
            EditOperation::InsertText(text)
                if text.graphemes(true).count() == 1
                    && self.selection.is_collapsed()
                    && self.typing_end == Some(self.selection.head)
        );
        let category = operation_category(&operation);
        let transaction = match editing::plan(
            &self.document,
            &self.selection,
            self.stored_marks.as_deref(),
            operation.clone(),
        ) {
            Ok(transaction) => transaction,
            Err(EditError::InvalidEdit) => {
                if let Some(position) =
                    table_before_caret(&self.document, &self.selection, &operation)
                {
                    self.selection = Selection::caret(position);
                    self.typing_end = None;
                    return Ok(SessionChange::Selection);
                }
                return Err(EditError::InvalidEdit);
            }
            Err(error) => return Err(error),
        };
        let change = self.commit(transaction.clone(), coalesce)?;
        match &operation {
            EditOperation::InsertText(text) if text.graphemes(true).count() == 1 => {
                self.typing_end = Some(self.selection.head);
            }
            _ => {
                self.typing_end = None;
            }
        }
        tracing::trace!(
            operation = category,
            blocks_removed = transaction.removed.len(),
            blocks_inserted = transaction.inserted.len(),
            "rich text edit applied"
        );
        Ok(change)
    }

    pub(crate) fn apply_planned(
        &mut self,
        transaction: Transaction,
    ) -> Result<SessionChange, EditError> {
        if self.read_only {
            return Err(EditError::ReadOnly);
        }
        let discarded = self
            .composition
            .take()
            .map(|composition| composition.position.block);
        let change = self.commit(transaction.clone(), false)?;
        self.typing_end = None;
        tracing::trace!(
            operation = "planned",
            blocks_removed = transaction.removed.len(),
            blocks_inserted = transaction.inserted.len(),
            "rich text edit applied"
        );
        match (change, discarded) {
            (change @ SessionChange::Content(_), _) => Ok(change),
            (_, Some(block)) => Ok(SessionChange::Display(block)),
            (change, None) => Ok(change),
        }
    }

    pub(crate) fn undo(&mut self) -> Result<SessionChange, EditError> {
        if self.read_only {
            return Err(EditError::ReadOnly);
        }
        let discarded = self
            .composition
            .take()
            .map(|composition| composition.position.block);
        let Some(transactions) = self.history.undo() else {
            return Ok(match discarded {
                Some(block) => SessionChange::Display(block),
                None => SessionChange::Unchanged,
            });
        };
        for transaction in &transactions {
            editing::apply(&mut self.document, transaction, false)?;
        }
        if let Some(first) = transactions.last() {
            self.selection = first.selection_before;
        }
        self.serialized = serialize(&self.document)?;
        self.edited = self.serialized != self.document.original;
        self.typing_end = None;
        let splices = transactions
            .iter()
            .map(|transaction| Splice {
                at: transaction.at,
                removed: transaction.inserted.len(),
                inserted: transaction.removed.len(),
            })
            .collect();
        tracing::trace!(transactions = transactions.len(), "rich text undo");
        Ok(SessionChange::Content(splices))
    }

    pub(crate) fn redo(&mut self) -> Result<SessionChange, EditError> {
        if self.read_only {
            return Err(EditError::ReadOnly);
        }
        let discarded = self
            .composition
            .take()
            .map(|composition| composition.position.block);
        let Some(transactions) = self.history.redo() else {
            return Ok(match discarded {
                Some(block) => SessionChange::Display(block),
                None => SessionChange::Unchanged,
            });
        };
        for transaction in &transactions {
            editing::apply(&mut self.document, transaction, true)?;
        }
        if let Some(last) = transactions.last() {
            self.selection = last.selection_after;
        }
        self.serialized = serialize(&self.document)?;
        self.edited = self.serialized != self.document.original;
        self.typing_end = None;
        let splices = transactions
            .iter()
            .map(|transaction| Splice {
                at: transaction.at,
                removed: transaction.removed.len(),
                inserted: transaction.inserted.len(),
            })
            .collect();
        tracing::trace!(transactions = transactions.len(), "rich text redo");
        Ok(SessionChange::Content(splices))
    }

    pub(crate) fn compose(
        &mut self,
        text: &str,
        selected: Option<std::ops::Range<usize>>,
    ) -> Result<SessionChange, EditError> {
        if self.read_only {
            return Err(EditError::ReadOnly);
        }
        if text.is_empty() {
            return Ok(self.cancel_composition());
        }
        if let Some(composition) = &mut self.composition {
            composition.text = text.to_string();
            composition.selected = selected;
            tracing::trace!(
                phase = "update",
                utf8_len = text.len(),
                "rich text composition"
            );
            return Ok(SessionChange::Display(composition.position.block));
        }
        let (start, end) = self
            .document
            .ordered(&self.selection)
            .ok_or(EditError::InvalidEdit)?;
        let same_leaf = start.block == end.block && start.leaf == end.leaf;
        self.selection = Selection::caret(start);
        let position = start;
        let replaced = if same_leaf {
            start.offset..end.offset
        } else {
            start.offset..start.offset
        };
        self.stored_marks = None;
        self.typing_end = None;
        self.composition = Some(Composition {
            position,
            replaced,
            text: text.to_string(),
            selected,
        });
        tracing::trace!(
            phase = "start",
            utf8_len = text.len(),
            "rich text composition"
        );
        Ok(SessionChange::Display(position.block))
    }

    pub(crate) fn commit_composition(
        &mut self,
        text: Option<&str>,
    ) -> Result<SessionChange, EditError> {
        let Some(composition) = self.composition.take() else {
            return Ok(SessionChange::Unchanged);
        };
        let effective = text.unwrap_or(&composition.text).to_string();
        if effective.is_empty() && composition.replaced.is_empty() {
            tracing::trace!(phase = "commit", utf8_len = 0, "rich text composition");
            return Ok(SessionChange::Display(composition.position.block));
        }
        let selection = Selection::caret(Position {
            offset: composition.replaced.start,
            ..composition.position
        });
        let operation = EditOperation::ReplaceRange {
            block: composition.position.block,
            leaf: composition.position.leaf,
            range: composition.replaced.clone(),
            text: effective.clone(),
        };
        let transaction = editing::plan(&self.document, &selection, None, operation)?;
        let change = self.commit(transaction, false)?;
        self.typing_end = None;
        tracing::trace!(
            phase = "commit",
            utf8_len = effective.len(),
            "rich text composition"
        );
        match change {
            change @ SessionChange::Content(_) => Ok(change),
            _ => Ok(SessionChange::Display(composition.position.block)),
        }
    }

    pub(crate) fn cancel_composition(&mut self) -> SessionChange {
        let Some(composition) = self.composition.take() else {
            return SessionChange::Unchanged;
        };
        tracing::trace!(
            phase = "cancel",
            utf8_len = composition.text.len(),
            "rich text composition"
        );
        SessionChange::Display(composition.position.block)
    }

    pub(crate) fn composition(&self) -> Option<&Composition> {
        self.composition.as_ref()
    }

    pub(crate) fn display_leaf(&self, block: BlockId, leaf: u32) -> Option<Cow<'_, Leaf>> {
        let target = self.document.leaf(Position {
            block,
            leaf,
            offset: 0,
        })?;
        let Some(composition) = &self.composition else {
            return Some(Cow::Borrowed(target));
        };
        if composition.position.block != block || composition.position.leaf != leaf {
            return Some(Cow::Borrowed(target));
        }
        let mut display = target.clone();
        let inserted = Leaf {
            text: composition.text.clone(),
            marks: if composition.text.is_empty() {
                Vec::new()
            } else {
                vec![MarkSpan {
                    range: 0..composition.text.len(),
                    mark: Mark::Underline,
                }]
            },
            atoms: Vec::new(),
            align: None,
        };
        if display
            .splice(composition.replaced.clone(), inserted)
            .is_err()
        {
            return Some(Cow::Borrowed(target));
        }
        Some(Cow::Owned(display))
    }

    pub(crate) fn edited_source(&self) -> Option<&str> {
        if self.edited {
            Some(&self.serialized)
        } else {
            None
        }
    }

    fn commit(
        &mut self,
        transaction: Transaction,
        coalesce: bool,
    ) -> Result<SessionChange, EditError> {
        if is_noop(&transaction) {
            if transaction.selection_after == self.selection {
                return Ok(SessionChange::Unchanged);
            }
            self.selection = transaction.selection_after;
            return Ok(SessionChange::Selection);
        }
        editing::apply(&mut self.document, &transaction, true)?;
        let serialized = match serialize(&self.document) {
            Ok(serialized) => serialized,
            Err(error) => {
                if let Err(rollback) = editing::apply(&mut self.document, &transaction, false) {
                    tracing::error!(error = %rollback, "rich text rollback failed");
                }
                tracing::warn!(error = %error, "rich text edit rolled back");
                return Err(error);
            }
        };
        if coalesce {
            self.history.start_grouping();
            self.history.push(transaction.clone());
            self.history.end_grouping();
        } else {
            self.history.push(transaction.clone());
        }
        self.selection = transaction.selection_after;
        self.serialized = serialized;
        self.edited = self.serialized != self.document.original;
        Ok(SessionChange::Content(vec![Splice {
            at: transaction.at,
            removed: transaction.removed.len(),
            inserted: transaction.inserted.len(),
        }]))
    }
}

fn is_noop(transaction: &Transaction) -> bool {
    transaction.removed.len() == transaction.inserted.len()
        && transaction
            .removed
            .iter()
            .zip(&transaction.inserted)
            .all(|(removed, inserted)| {
                removed.content == inserted.content && removed.gap_before == inserted.gap_before
            })
}

fn operation_category(operation: &EditOperation) -> &'static str {
    match operation {
        EditOperation::InsertText(_) => "insert_text",
        EditOperation::Delete(_, _) => "delete",
        EditOperation::SplitBlock => "split_block",
        EditOperation::InsertHardBreak => "insert_hard_break",
        EditOperation::ToggleMark(_) => "toggle_mark",
        EditOperation::SetBlockType(_) => "set_block_type",
        EditOperation::ToggleQuote => "toggle_quote",
        EditOperation::ToggleList(_) => "toggle_list",
        EditOperation::SetAlign(_) => "set_align",
        EditOperation::ToggleTask { .. } => "toggle_task",
        EditOperation::InsertFragment(_) => "fragment",
        EditOperation::ReplaceRange { .. } => "replace_range",
    }
}

fn table_before_caret(
    document: &SourceDocument,
    selection: &Selection,
    operation: &EditOperation,
) -> Option<Position> {
    if !matches!(operation, EditOperation::Delete(Direction::Backward, _)) {
        return None;
    }
    if !selection.is_collapsed() || selection.head.offset != 0 {
        return None;
    }
    let index = document.index_of(selection.head.block)?;
    let previous = index.checked_sub(1)?;
    let block = document.blocks.get(previous)?;
    if !matches!(block.content, BlockContent::Table(_)) {
        return None;
    }
    let leaves = block.content.leaves();
    let leaf = leaves.len().checked_sub(1)?;
    Some(Position {
        block: block.id,
        leaf: leaf as u32,
        offset: leaves[leaf].len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Align, Block, TableCell, TableGrid, TableRow};
    use crate::editing::{BlockType, Granularity};
    use crate::parse::parse_document;

    fn session(source: &str) -> EditSession {
        EditSession::new(parse_document(source).expect("document parses")).expect("session opens")
    }

    fn caret(session: &EditSession, block: usize, leaf: u32, offset: usize) -> Position {
        Position {
            block: session.document().blocks[block].id,
            leaf,
            offset,
        }
    }

    fn leaf_text(session: &EditSession, block: usize) -> String {
        session.document().blocks[block]
            .content
            .leaves()
            .first()
            .map(|leaf| leaf.text.clone())
            .unwrap_or_default()
    }

    #[test]
    fn undo_back_to_original_clears_edited_source() {
        let mut session = session("abc\n");
        let end = Selection::caret(caret(&session, 0, 0, 3));
        session.set_selection(end);
        session
            .edit(EditOperation::InsertText("x".to_string()))
            .expect("edit applies");
        assert!(session.edited_source().is_some());
        assert!(matches!(
            session.undo().expect("undo applies"),
            SessionChange::Content(_)
        ));
        assert_eq!(session.edited_source(), None);
        assert_eq!(leaf_text(&session, 0), "abc");
    }

    #[test]
    fn retyping_original_text_clears_edited_source() {
        let mut session = session("abc\n");
        let end = Selection::caret(caret(&session, 0, 0, 3));
        session.set_selection(end);
        session
            .edit(EditOperation::InsertText("x".to_string()))
            .expect("insert applies");
        session
            .edit(EditOperation::Delete(
                Direction::Backward,
                Granularity::Grapheme,
            ))
            .expect("delete applies");
        assert_eq!(session.edited_source(), None);
        assert_eq!(leaf_text(&session, 0), "abc");
    }

    #[test]
    fn consecutive_typing_coalesces_into_one_undo_step() {
        let mut session = session("a\n");
        let end = Selection::caret(caret(&session, 0, 0, 1));
        session.set_selection(end);
        for character in ["b", "c", "d"] {
            session
                .edit(EditOperation::InsertText(character.to_string()))
                .expect("edit applies");
        }
        assert_eq!(leaf_text(&session, 0), "abcd");
        session.undo().expect("undo applies");
        assert_eq!(leaf_text(&session, 0), "a");
        assert_eq!(session.edited_source(), None);
        assert_eq!(
            session.undo().expect("undo applies"),
            SessionChange::Unchanged
        );
    }

    #[test]
    fn caret_move_breaks_typing_group() {
        let mut session = session("a\n");
        let end = Selection::caret(caret(&session, 0, 0, 1));
        session.set_selection(end);
        session
            .edit(EditOperation::InsertText("b".to_string()))
            .expect("edit applies");
        session
            .edit(EditOperation::InsertText("c".to_string()))
            .expect("edit applies");
        session.set_selection(Selection::caret(caret(&session, 0, 0, 0)));
        session.set_selection(Selection::caret(caret(&session, 0, 0, 3)));
        session
            .edit(EditOperation::InsertText("d".to_string()))
            .expect("edit applies");
        assert_eq!(leaf_text(&session, 0), "abcd");
        session.undo().expect("undo applies");
        assert_eq!(leaf_text(&session, 0), "abc");
    }

    #[test]
    fn redo_is_cleared_by_new_edit() {
        let mut session = session("a\n");
        session.set_selection(Selection::caret(caret(&session, 0, 0, 1)));
        session
            .edit(EditOperation::InsertText("b".to_string()))
            .expect("edit applies");
        session.undo().expect("undo applies");
        assert!(session.history.can_redo());
        session
            .edit(EditOperation::InsertText("c".to_string()))
            .expect("edit applies");
        assert_eq!(
            session.redo().expect("redo applies"),
            SessionChange::Unchanged
        );
        assert_eq!(leaf_text(&session, 0), "ac");
    }

    #[test]
    fn history_keeps_one_hundred_steps() {
        let mut session = session("0\n");
        for _ in 0..101 {
            let end = session.document().blocks[0]
                .content
                .leaves()
                .first()
                .map(|leaf| leaf.len())
                .unwrap_or(0);
            session.set_selection(Selection::caret(caret(&session, 0, 0, end)));
            session
                .edit(EditOperation::InsertText("xy".to_string()))
                .expect("edit applies");
        }
        for _ in 0..100 {
            assert!(matches!(
                session.undo().expect("undo applies"),
                SessionChange::Content(_)
            ));
        }
        assert_eq!(
            session.undo().expect("undo applies"),
            SessionChange::Unchanged
        );
    }

    #[test]
    fn composition_updates_display_only() {
        let mut session = session("ab\n");
        session.set_selection(Selection::caret(caret(&session, 0, 0, 2)));
        let change = session.compose("n", None).expect("composition starts");
        assert!(matches!(change, SessionChange::Display(_)));
        assert_eq!(session.edited_source(), None);
        let display = session
            .display_leaf(session.document().blocks[0].id, 0)
            .expect("display leaf");
        assert_eq!(display.text, "abn");
    }

    #[test]
    fn composition_commit_is_one_undo_step() {
        let mut session = session("ab\n");
        session.set_selection(Selection::caret(caret(&session, 0, 0, 2)));
        session.compose("n", None).expect("composition starts");
        session.compose("ni", None).expect("composition updates");
        let change = session
            .commit_composition(Some("你"))
            .expect("composition commits");
        assert!(matches!(change, SessionChange::Content(_)));
        assert_eq!(leaf_text(&session, 0), "ab你");
        assert!(session.edited_source().is_some());
        session.undo().expect("undo applies");
        assert_eq!(leaf_text(&session, 0), "ab");
        assert_eq!(session.edited_source(), None);
    }

    #[test]
    fn composition_cancel_leaves_document_untouched() {
        let mut session = session("ab\n");
        session.set_selection(Selection::caret(caret(&session, 0, 0, 2)));
        session.compose("n", None).expect("composition starts");
        assert!(matches!(
            session.cancel_composition(),
            SessionChange::Display(_)
        ));
        assert_eq!(session.edited_source(), None);
        assert_eq!(leaf_text(&session, 0), "ab");
    }

    #[test]
    fn composition_over_selection_restores_on_cancel() {
        let mut session = session("ab\n");
        let selection = Selection {
            anchor: caret(&session, 0, 0, 1),
            head: caret(&session, 0, 0, 2),
        };
        session.set_selection(selection);
        session.compose("x", None).expect("composition starts");
        let display = session
            .display_leaf(session.document().blocks[0].id, 0)
            .expect("display leaf");
        assert_eq!(display.text, "ax");
        session.cancel_composition();
        assert_eq!(session.edited_source(), None);
        assert_eq!(leaf_text(&session, 0), "ab");
    }

    #[test]
    fn composition_over_cross_leaf_selection_waits_for_commit() {
        let mut session = session("ab\n\ncd\n");
        let selection = Selection {
            anchor: caret(&session, 0, 0, 1),
            head: caret(&session, 1, 0, 1),
        };
        session.set_selection(selection);
        let change = session.compose("x", None).expect("composition starts");
        assert_eq!(
            change,
            SessionChange::Display(session.document().blocks[0].id)
        );
        assert!(session.selection().is_collapsed());
        assert_eq!(session.selection().head, caret(&session, 0, 0, 1));
        assert_eq!(leaf_text(&session, 0), "ab");
        assert_eq!(leaf_text(&session, 1), "cd");
        assert_eq!(session.edited_source(), None);
        let display = session
            .display_leaf(session.document().blocks[0].id, 0)
            .expect("display leaf");
        assert_eq!(display.text, "axb");
        session.cancel_composition();
        assert_eq!(leaf_text(&session, 0), "ab");
        assert_eq!(leaf_text(&session, 1), "cd");
        assert_eq!(session.edited_source(), None);

        session.set_selection(selection);
        session.compose("x", None).expect("composition starts");
        let change = session
            .commit_composition(Some("你"))
            .expect("composition commits");
        assert!(matches!(change, SessionChange::Content(_)));
        assert_eq!(leaf_text(&session, 0), "a你b");
        assert_eq!(leaf_text(&session, 1), "cd");
        assert_eq!(session.edited_source(), Some("a你b\n\ncd\n"));
    }

    #[test]
    fn noop_commands_do_not_change_or_add_history() {
        let mut session = session("abc\n");
        assert_eq!(
            session
                .edit(EditOperation::SetBlockType(BlockType::Paragraph))
                .expect("block type applies"),
            SessionChange::Unchanged
        );
        assert_eq!(
            session
                .edit(EditOperation::SetAlign(Some(Align::Left)))
                .expect("alignment applies"),
            SessionChange::Unchanged
        );
        assert_eq!(
            session
                .edit(EditOperation::InsertText(String::new()))
                .expect("empty insert applies"),
            SessionChange::Unchanged
        );
        assert!(!session.history.can_undo());
        assert_eq!(session.edited_source(), None);
        assert_eq!(leaf_text(&session, 0), "abc");
    }

    #[test]
    fn apply_planned_discards_active_composition() {
        let mut session = session("ab\n\ncd\n");
        session.set_selection(Selection::caret(caret(&session, 0, 0, 2)));
        session.compose("x", None).expect("composition starts");
        let selection = Selection::caret(caret(&session, 1, 0, 0));
        let transaction = editing::plan(
            session.document(),
            &selection,
            None,
            EditOperation::InsertText("Z".to_string()),
        )
        .expect("planned edit plans");
        let change = session
            .apply_planned(transaction)
            .expect("planned edit applies");
        assert!(matches!(change, SessionChange::Content(_)));
        assert!(session.composition().is_none());
        assert_eq!(leaf_text(&session, 0), "ab");
        assert_eq!(leaf_text(&session, 1), "Zcd");
        assert_eq!(session.edited_source(), Some("ab\n\nZcd\n"));
    }

    #[test]
    fn undo_discards_active_composition() {
        let mut session = session("ab\n");
        session.set_selection(Selection::caret(caret(&session, 0, 0, 2)));
        session
            .edit(EditOperation::InsertText("x".to_string()))
            .expect("insert applies");
        session.compose("y", None).expect("composition starts");
        let change = session.undo().expect("undo applies");
        assert!(matches!(change, SessionChange::Content(_)));
        assert!(session.composition().is_none());
        assert_eq!(leaf_text(&session, 0), "ab");
        assert_eq!(session.edited_source(), None);
    }

    #[test]
    fn read_only_rejects_edits_but_allows_selection() {
        let mut session = session("ab\n");
        assert!(matches!(
            session.set_read_only(true),
            SessionChange::Selection
        ));
        assert_eq!(
            session
                .edit(EditOperation::InsertText("x".to_string()))
                .expect_err("edit rejected"),
            EditError::ReadOnly
        );
        assert!(matches!(
            session.set_selection(Selection::caret(caret(&session, 0, 0, 1))),
            SessionChange::Selection
        ));
        assert_eq!(session.selection().head.offset, 1);
        assert_eq!(
            session.undo().expect_err("undo rejected"),
            EditError::ReadOnly
        );
    }

    #[test]
    fn failed_serialization_rolls_back() {
        let mut session = session("abc\n");
        let original_serialized = session.serialized.clone();
        let original_selection = session.selection();
        let block = session.document().blocks[0].clone();
        let grid = TableGrid {
            rows: vec![TableRow {
                cells: vec![TableCell {
                    header: true,
                    row_span: 2,
                    col_span: 1,
                    col_widths: None,
                    align: Some(Align::Center),
                    paragraphs: vec![Leaf::plain("cell")],
                }],
            }],
            column_aligns: vec![Some(Align::Center)],
        };
        let replacement = block.with_content(BlockContent::Table(grid));
        let transaction = Transaction {
            at: 0,
            removed: vec![Block {
                id: block.id,
                gap_before: block.gap_before.clone(),
                source: block.source.clone(),
                baseline: block.baseline.clone(),
                content: block.content.clone(),
            }],
            inserted: vec![replacement],
            selection_before: original_selection,
            selection_after: original_selection,
        };
        assert_eq!(
            session.apply_planned(transaction),
            Err(EditError::UnsupportedStructure)
        );
        assert_eq!(session.selection(), original_selection);
        assert_eq!(session.serialized, original_serialized);
        assert_eq!(session.edited_source(), None);
        assert_eq!(leaf_text(&session, 0), "abc");
    }

    #[test]
    fn backspace_into_table_moves_caret() {
        let mut session = session("para\n\n| a | b |\n| --- | --- |\n| c | d |\n\ntext\n");
        let table_index = session
            .document()
            .blocks
            .iter()
            .position(|block| matches!(block.content, BlockContent::Table(_)))
            .expect("table exists");
        let text_index = table_index + 1;
        session.set_selection(Selection::caret(caret(&session, text_index, 0, 0)));
        let change = session
            .edit(EditOperation::Delete(
                Direction::Backward,
                Granularity::Grapheme,
            ))
            .expect("backspace moves caret");
        assert!(matches!(change, SessionChange::Selection));
        let table = &session.document().blocks[table_index].content;
        let leaves = table.leaves();
        let last = leaves.last().expect("table has leaves");
        assert_eq!(
            session.selection().head.block,
            session.document().blocks[table_index].id
        );
        assert_eq!(session.selection().head.leaf as usize, leaves.len() - 1);
        assert_eq!(session.selection().head.offset, last.len());
    }
}
