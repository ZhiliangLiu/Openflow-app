use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Range;

use gpui_kit::base::UndoHistory;
use unicode_segmentation::UnicodeSegmentation;

use crate::contracts::{EditError, ReferenceCatalog, SearchMode};
use crate::document::{
    Block, BlockContent, BlockId, Leaf, LeafProjection, Mark, MarkSpan, Position, Selection,
    SourceDocument, heading_anchor, project_leaf,
};
use crate::editing::{self, Direction, EditOperation, Granularity, Transaction, move_position};
use crate::markdown_writer::serialize;
use crate::search::{self, SearchMatch, SearchQuery};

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
    Projection,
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
    references: ReferenceCatalog,
    source_mode: bool,
    project_id: Option<String>,
    revision: u64,
    composition_revision: u64,
    revealed: HashSet<(BlockId, u32, u32)>,
}

impl EditSession {
    pub(crate) fn new(mut document: SourceDocument) -> Result<EditSession, EditError> {
        document.ensure_editable_leaf()?;
        let selection = document
            .first_position()
            .map(Selection::caret)
            .ok_or(EditError::InvalidEdit)?;
        let pristine = document.blocks.iter().all(Block::is_pristine);
        let serialized = if pristine {
            document.original.clone()
        } else {
            serialize(&document)?
        };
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
            references: ReferenceCatalog::default(),
            source_mode: false,
            project_id: None,
            revision: 0,
            composition_revision: 0,
            revealed: HashSet::new(),
        })
    }

    pub(crate) fn document(&self) -> &SourceDocument {
        &self.document
    }

    pub(crate) fn selection(&self) -> Selection {
        self.selection
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    pub(crate) fn composition_revision(&self) -> u64 {
        self.composition_revision
    }

    pub(crate) fn source_mode(&self) -> bool {
        self.source_mode
    }

    pub(crate) fn set_source_mode(&mut self, source_mode: bool) -> SessionChange {
        if source_mode == self.source_mode {
            return SessionChange::Unchanged;
        }
        self.source_mode = source_mode;
        self.revealed.clear();
        if !source_mode {
            self.selection = self.normalized_selection(self.selection);
        }
        SessionChange::Projection
    }

    pub(crate) fn set_references(&mut self, references: ReferenceCatalog) -> SessionChange {
        if references == self.references {
            return SessionChange::Unchanged;
        }
        self.references = references;
        self.revealed.clear();
        if !self.source_mode {
            self.selection = self.normalized_selection(self.selection);
        }
        SessionChange::Projection
    }

    pub(crate) fn project_id(&self) -> Option<&str> {
        self.project_id.as_deref()
    }

    pub(crate) fn set_project_id(&mut self, project_id: Option<String>) {
        self.project_id = project_id;
    }

    pub(crate) fn serialized(&self) -> &str {
        &self.serialized
    }

    pub(crate) fn projection(&self, block: BlockId, leaf: u32) -> Option<LeafProjection> {
        let source = self.document.block(block)?;
        let target = source.content.leaf(leaf)?;
        Some(self.projection_for(
            block,
            leaf,
            target,
            matches!(source.content(), BlockContent::Heading { .. }),
            matches!(source.content(), BlockContent::CodeBlock { .. }),
        ))
    }

    pub(crate) fn projection_for(
        &self,
        block: BlockId,
        leaf: u32,
        source: &Leaf,
        heading: bool,
        code: bool,
    ) -> LeafProjection {
        let display = self.display_leaf_for(block, leaf, source);
        let revealed = &self.revealed;
        project_leaf(
            &display,
            heading,
            code,
            &self.references,
            self.source_mode,
            move |ordinal| revealed.contains(&(block, leaf, ordinal as u32)),
        )
    }

    pub(crate) fn coordinate_text(&self, block: BlockId, leaf: u32) -> Option<String> {
        Some(self.projection(block, leaf)?.text)
    }

    pub(crate) fn display_text(&self, block: BlockId, leaf: u32) -> Option<String> {
        Some(self.projection(block, leaf)?.visual)
    }

    pub(crate) fn normalized_selection(&self, selection: Selection) -> Selection {
        if self.source_mode {
            return selection;
        }
        if selection.is_collapsed() {
            return Selection::caret(self.snap_position(selection.head));
        }
        let Some((start, end)) = self.document.ordered(&selection) else {
            return selection;
        };
        let start = self.expand_endpoint(start, true);
        let end = self.expand_endpoint(end, false);
        let (start, end) = if start == end {
            (self.snap_position(start), self.snap_position(end))
        } else {
            (start, end)
        };
        match self.document.compare(selection.anchor, selection.head) {
            Some(std::cmp::Ordering::Greater) => Selection {
                anchor: end,
                head: start,
            },
            _ => Selection {
                anchor: start,
                head: end,
            },
        }
    }

    fn expand_endpoint(&self, position: Position, leading: bool) -> Position {
        let Some(projection) = self.projection(position.block, position.leaf) else {
            return position;
        };
        for reference in &projection.references {
            if reference.anchor {
                if position.offset > reference.source.start
                    && position.offset <= reference.source.end
                {
                    return Position {
                        offset: reference.source.start,
                        ..position
                    };
                }
                continue;
            }
            if position.offset > reference.source.start && position.offset < reference.source.end {
                let offset = if leading {
                    reference.source.start
                } else {
                    reference.source.end
                };
                return Position { offset, ..position };
            }
        }
        position
    }

    fn snap_position(&self, position: Position) -> Position {
        let Some(projection) = self.projection(position.block, position.leaf) else {
            return position;
        };
        let mut offset = position.offset;
        for reference in &projection.references {
            if reference.anchor {
                if offset > reference.source.start && offset <= reference.source.end {
                    offset = reference.source.start;
                }
                continue;
            }
            if offset > reference.source.start && offset < reference.source.end {
                let from_start = offset - reference.source.start;
                let from_end = reference.source.end - offset;
                offset = if from_start <= from_end {
                    reference.source.start
                } else {
                    reference.source.end
                };
            }
        }
        Position { offset, ..position }
    }

    pub(crate) fn atomic_position(
        &self,
        position: Position,
        direction: Direction,
    ) -> Option<Position> {
        if self.source_mode {
            return None;
        }
        let projection = self.projection(position.block, position.leaf)?;
        let offset = projection.atomic_step(position.offset, direction)?;
        Some(Position { offset, ..position })
    }

    fn full_projection(&self, block: BlockId, leaf: u32) -> Option<LeafProjection> {
        let source = self.document.block(block)?;
        let target = source.content.leaf(leaf)?;
        let display = self.display_leaf_for(block, leaf, target);
        Some(project_leaf(
            &display,
            matches!(source.content(), BlockContent::Heading { .. }),
            matches!(source.content(), BlockContent::CodeBlock { .. }),
            &self.references,
            false,
            |_| false,
        ))
    }

    fn reference_ordinal_at(&self, position: Position) -> Option<usize> {
        let projection = self.full_projection(position.block, position.leaf)?;
        projection
            .references
            .iter()
            .filter(|reference| !reference.anchor)
            .position(|reference| {
                position.offset >= reference.source.start && position.offset <= reference.source.end
            })
    }

    pub(crate) fn reference_source_at(&self, position: Position) -> Option<String> {
        let projection = self.full_projection(position.block, position.leaf)?;
        let ordinal = self.reference_ordinal_at(position)?;
        projection
            .references
            .iter()
            .filter(|reference| !reference.anchor)
            .nth(ordinal)
            .map(|reference| reference.raw.clone())
    }

    pub(crate) fn selected_reference_source(&self) -> Option<String> {
        if self.source_mode || self.selection.is_collapsed() {
            return None;
        }
        let (start, end) = self.document.ordered(&self.selection)?;
        if start.block != end.block || start.leaf != end.leaf {
            return None;
        }
        let projection = self.projection(start.block, start.leaf)?;
        projection
            .references
            .iter()
            .find(|reference| {
                !reference.anchor
                    && reference.source.start == start.offset
                    && reference.source.end == end.offset
            })
            .map(|reference| reference.raw.clone())
    }

    pub(crate) fn replace_reference_source(
        &mut self,
        position: Position,
        source: &str,
    ) -> Result<SessionChange, EditError> {
        let projection = self
            .full_projection(position.block, position.leaf)
            .ok_or(EditError::InvalidEdit)?;
        let ordinal = self
            .reference_ordinal_at(position)
            .ok_or(EditError::InvalidEdit)?;
        let reference = projection
            .references
            .iter()
            .filter(|reference| !reference.anchor)
            .nth(ordinal)
            .ok_or(EditError::InvalidEdit)?;
        let range = reference.source.clone();
        self.selection = Selection::caret(position);
        let replacement_length = source.len();
        let change = self.edit(EditOperation::ReplaceRange {
            block: position.block,
            leaf: position.leaf,
            range: range.clone(),
            text: source.to_string(),
        })?;
        if matches!(change, SessionChange::Content(_)) {
            self.selection = Selection {
                anchor: Position {
                    offset: range.start,
                    ..position
                },
                head: Position {
                    offset: range.start + replacement_length,
                    ..position
                },
            };
        }
        Ok(change)
    }

    pub(crate) fn toggle_reference_source(&mut self, position: Position) -> SessionChange {
        if self.source_mode {
            return SessionChange::Unchanged;
        }
        let Some(ordinal) = self.reference_ordinal_at(position) else {
            return SessionChange::Unchanged;
        };
        let key = (position.block, position.leaf, ordinal as u32);
        if !self.revealed.remove(&key) {
            self.revealed.insert(key);
        }
        SessionChange::Projection
    }

    pub(crate) fn selected_source_text(&self) -> String {
        editing::selected_text(&self.document, &self.selection)
    }

    pub(crate) fn selected_display_text(&self) -> String {
        let mut output = String::new();
        let mut previous_block = None;
        for (block, leaf, range) in editing::selection_ranges(&self.document, &self.selection) {
            let Some(projection) = self.projection(block, leaf) else {
                continue;
            };
            let visual = projection.visual_range_for_source(&range);
            let Some(text) = projection.visual.get(visual) else {
                continue;
            };
            match previous_block {
                Some(previous) if previous == block => output.push('\n'),
                Some(_) => output.push_str("\n\n"),
                None => {}
            }
            output.extend(
                text.chars()
                    .filter(|character| *character != crate::document::OBJECT_REPLACEMENT),
            );
            previous_block = Some(block);
        }
        output
    }

    pub(crate) fn search_matches(&self, query: &SearchQuery) -> Vec<SearchMatch> {
        match query.mode {
            SearchMode::Source => search::find(&self.document, query),
            SearchMode::Displayed => {
                let mut matches = Vec::new();
                for block in &self.document.blocks {
                    let heading = matches!(block.content(), BlockContent::Heading { .. });
                    let code = matches!(block.content(), BlockContent::CodeBlock { .. });
                    let mut leaf_index = 0u32;
                    block.content.visit_leaves(&mut |leaf| {
                        let projection =
                            self.projection_for(block.id, leaf_index, leaf, heading, code);
                        for visual in search::find_in_text(&projection.visual, query) {
                            let candidate = SearchMatch {
                                block: block.id,
                                leaf: leaf_index,
                                range: projection.source_range_for_visual(&visual),
                            };
                            if matches.last() != Some(&candidate) {
                                matches.push(candidate);
                            }
                        }
                        leaf_index += 1;
                    });
                }
                matches
            }
        }
    }

    pub(crate) fn is_protected_match(&self, candidate: &SearchMatch) -> bool {
        if self.source_mode {
            return false;
        }
        let Some(projection) = self.projection(candidate.block, candidate.leaf) else {
            return false;
        };
        projection.references.iter().any(|reference| {
            candidate.range.start < reference.source.end
                && candidate.range.end > reference.source.start
        })
    }

    pub(crate) fn plan_replace(
        &self,
        query: &SearchQuery,
        matches: &[SearchMatch],
        replacement: &str,
    ) -> Result<Option<Transaction>, EditError> {
        if query.mode == SearchMode::Source {
            return search::plan_replace(
                &self.document,
                &self.selection,
                query,
                matches,
                replacement,
            )
            .map(Some);
        }
        let fresh = self.search_matches(query);
        if matches
            .iter()
            .any(|candidate| !fresh.iter().any(|existing| existing == candidate))
        {
            return Err(EditError::InvalidEdit);
        }
        let kept: Vec<SearchMatch> = matches
            .iter()
            .filter(|candidate| !self.is_protected_match(candidate))
            .cloned()
            .collect();
        if kept.is_empty() {
            return Ok(None);
        }
        search::plan_replace_at(&self.document, &self.selection, &kept, replacement).map(Some)
    }

    pub(crate) fn set_selection(&mut self, selection: Selection) -> SessionChange {
        if self.composition.is_some()
            && let Err(error) = self.commit_composition(None)
        {
            tracing::trace!(error = %error, "rich text composition commit failed");
        }
        let selection = self.normalized_selection(selection);
        if selection == self.selection {
            return SessionChange::Unchanged;
        }
        self.selection = selection;
        self.stored_marks = None;
        self.typing_end = None;
        SessionChange::Selection
    }

    fn adjust_operation(&mut self, operation: EditOperation) -> EditOperation {
        if self.source_mode {
            return operation;
        }
        let selected = self.normalized_selection(self.selection);
        if selected != self.selection {
            self.selection = selected;
        }
        match &operation {
            EditOperation::Delete(direction, granularity) => {
                if self.selection.is_collapsed()
                    && let Some(replacement) = self.atomic_delete(*direction, *granularity)
                {
                    return replacement;
                }
                operation
            }
            EditOperation::ReplaceRange {
                block,
                leaf,
                range,
                text,
            } => {
                let Some(projection) = self.projection(*block, *leaf) else {
                    return operation;
                };
                let range = atomic_replace_range(&projection, range);
                EditOperation::ReplaceRange {
                    block: *block,
                    leaf: *leaf,
                    range,
                    text: text.clone(),
                }
            }
            _ => operation,
        }
    }

    fn atomic_delete(
        &mut self,
        direction: Direction,
        granularity: Granularity,
    ) -> Option<EditOperation> {
        let position = self.selection.head;
        let projection = self.projection(position.block, position.leaf)?;
        for reference in &projection.references {
            if !reference.anchor {
                continue;
            }
            match direction {
                Direction::Backward
                    if position.offset > reference.source.start
                        && position.offset <= reference.source.end =>
                {
                    self.selection = Selection::caret(Position {
                        offset: reference.source.start,
                        ..position
                    });
                    return None;
                }
                Direction::Forward
                    if position.offset >= reference.source.start
                        && position.offset < reference.source.end =>
                {
                    self.selection = Selection::caret(Position {
                        offset: reference.source.end,
                        ..position
                    });
                    return Some(EditOperation::ReplaceRange {
                        block: position.block,
                        leaf: position.leaf,
                        range: position.offset..position.offset,
                        text: String::new(),
                    });
                }
                _ => {}
            }
        }
        match direction {
            Direction::Backward => {
                if let Some(reference) = projection
                    .references
                    .iter()
                    .find(|reference| !reference.anchor && reference.source.end == position.offset)
                {
                    return Some(EditOperation::ReplaceRange {
                        block: position.block,
                        leaf: position.leaf,
                        range: reference.source.clone(),
                        text: String::new(),
                    });
                }
            }
            Direction::Forward => {
                if let Some(reference) = projection.references.iter().find(|reference| {
                    !reference.anchor && reference.source.start == position.offset
                }) {
                    return Some(EditOperation::ReplaceRange {
                        block: position.block,
                        leaf: position.leaf,
                        range: reference.source.clone(),
                        text: String::new(),
                    });
                }
            }
        }
        if granularity == Granularity::Grapheme {
            return None;
        }
        let moved = move_position(&self.document, position, direction, granularity);
        if moved.block != position.block || moved.leaf != position.leaf {
            return None;
        }
        let range = if moved.offset < position.offset {
            moved.offset..position.offset
        } else if moved.offset > position.offset {
            position.offset..moved.offset
        } else {
            return None;
        };
        let expanded = projection.expand_source_range(&range);
        if expanded == range {
            return None;
        }
        Some(EditOperation::ReplaceRange {
            block: position.block,
            leaf: position.leaf,
            range: expanded,
            text: String::new(),
        })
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
        let operation = self.adjust_operation(operation);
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
        if discarded.is_some() {
            self.composition_revision = self.composition_revision.wrapping_add(1);
        }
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
        if discarded.is_some() {
            self.composition_revision = self.composition_revision.wrapping_add(1);
        }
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
            self.selection = self.normalized_selection(first.selection_before);
        }
        self.serialized = serialize(&self.document)?;
        self.edited = self.serialized != self.document.original;
        self.revealed.clear();
        self.typing_end = None;
        self.revision = self.revision.wrapping_add(1);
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
        if discarded.is_some() {
            self.composition_revision = self.composition_revision.wrapping_add(1);
        }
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
            self.selection = self.normalized_selection(last.selection_after);
        }
        self.serialized = serialize(&self.document)?;
        self.edited = self.serialized != self.document.original;
        self.revealed.clear();
        self.typing_end = None;
        self.revision = self.revision.wrapping_add(1);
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
            self.composition_revision = self.composition_revision.wrapping_add(1);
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
        let normalized = self.normalized_selection(Selection {
            anchor: start,
            head: end,
        });
        let (start, end) = self
            .document
            .ordered(&normalized)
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
        self.composition_revision = self.composition_revision.wrapping_add(1);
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
        self.composition_revision = self.composition_revision.wrapping_add(1);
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
        self.composition_revision = self.composition_revision.wrapping_add(1);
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
        let target = self.document.block(block)?.content.leaf(leaf)?;
        Some(self.display_leaf_for(block, leaf, target))
    }

    pub(crate) fn display_leaf_for<'a>(
        &'a self,
        block: BlockId,
        leaf: u32,
        target: &'a Leaf,
    ) -> Cow<'a, Leaf> {
        let Some(composition) = &self.composition else {
            return Cow::Borrowed(target);
        };
        if composition.position.block != block || composition.position.leaf != leaf {
            return Cow::Borrowed(target);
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
            return Cow::Borrowed(target);
        }
        Cow::Owned(display)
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
        mut transaction: Transaction,
        coalesce: bool,
    ) -> Result<SessionChange, EditError> {
        if is_noop(&transaction) {
            if transaction.selection_after == self.selection {
                return Ok(SessionChange::Unchanged);
            }
            self.selection = transaction.selection_after;
            return Ok(SessionChange::Selection);
        }
        if !self.source_mode {
            preserve_heading_anchors(&mut transaction)?;
        }
        editing::apply(&mut self.document, &transaction, true)?;
        self.revealed.clear();
        let serialized = match serialize(&self.document) {
            Ok(serialized) => serialized,
            Err(error) => {
                if editing::apply(&mut self.document, &transaction, false).is_err() {
                    tracing::error!(
                        error.code = "rich_text.rollback_failed",
                        "rich_text.rollback_failed"
                    );
                }
                tracing::warn!(
                    error.code = "rich_text.serialize_failed",
                    "rich text edit rolled back"
                );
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
        self.selection = self.normalized_selection(transaction.selection_after);
        self.serialized = serialized;
        self.edited = self.serialized != self.document.original;
        self.revision = self.revision.wrapping_add(1);
        Ok(SessionChange::Content(vec![Splice {
            at: transaction.at,
            removed: transaction.removed.len(),
            inserted: transaction.inserted.len(),
        }]))
    }
}

fn atomic_replace_range(projection: &LeafProjection, range: &Range<usize>) -> Range<usize> {
    let mut start = range.start;
    let mut end = range.end;
    for reference in &projection.references {
        if reference.anchor {
            if start < reference.source.end && end > reference.source.start {
                start = start.min(reference.source.start);
                end = end.min(reference.source.start);
            }
            continue;
        }
        if start < reference.source.end && end > reference.source.start {
            start = start.min(reference.source.start);
            end = end.max(reference.source.end);
        }
        let collapsed_inside =
            start == end && start > reference.source.start && start < reference.source.end;
        if collapsed_inside {
            start = reference.source.start;
            end = reference.source.end;
        }
    }
    start..end
}

fn preserve_heading_anchors(transaction: &mut Transaction) -> Result<(), EditError> {
    for inserted in &mut transaction.inserted {
        let Some(removed) = transaction
            .removed
            .iter()
            .find(|block| block.id == inserted.id)
        else {
            continue;
        };
        let BlockContent::Heading {
            text: removed_text, ..
        } = removed.content()
        else {
            continue;
        };
        let Some(anchor_range) = heading_anchor(&removed_text.text) else {
            continue;
        };
        let Some(anchor) = removed_text.text.get(anchor_range).map(ToOwned::to_owned) else {
            continue;
        };
        let BlockContent::Heading { text, .. } = inserted.content_mut() else {
            continue;
        };
        if heading_anchor(&text.text)
            .is_some_and(|range| text.text.get(range) == Some(anchor.as_str()))
        {
            continue;
        }
        if let Some(range) = heading_anchor(&text.text) {
            text.splice(range, Leaf::default())?;
        }
        while let Some(found) = text.text.find(&anchor) {
            text.splice(found..found + anchor.len(), Leaf::default())?;
        }
        let trimmed = text.text.trim_end().len();
        let len = text.text.len();
        if trimmed < len {
            text.splice(trimmed..len, Leaf::default())?;
        }
        let suffix = if text.text.is_empty() {
            anchor
        } else {
            format!(" {anchor}")
        };
        let end = text.text.len();
        text.splice(end..end, Leaf::plain(&suffix))?;
    }
    Ok(())
}

fn is_noop(transaction: &Transaction) -> bool {
    transaction.removed.len() == transaction.inserted.len()
        && transaction
            .removed
            .iter()
            .zip(&transaction.inserted)
            .all(|(removed, inserted)| {
                (std::sync::Arc::ptr_eq(&removed.content, &inserted.content)
                    || removed.content == inserted.content)
                    && removed.gap_before == inserted.gap_before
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
    if !matches!(block.content(), BlockContent::Table(_)) {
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
    fn references_project_through_the_session() {
        let mut session = session("甲 @{linxiao} 乙\n");
        let catalog = ReferenceCatalog::from_spans([crate::contracts::ReferenceSpan::new(
            "@{linxiao}",
            crate::contracts::ReferenceDisplay::new("林霄"),
        )]);
        assert_eq!(session.set_references(catalog), SessionChange::Projection);
        let block = session.document().blocks[0].id;
        let projection = session.projection(block, 0).expect("projection");
        assert_eq!(projection.text, "甲 \u{FFFC} 乙");
        assert_eq!(projection.visual, "甲 林霄 乙");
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
            .position(|block| matches!(block.content(), BlockContent::Table(_)))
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
        let table = session.document().blocks[table_index].content();
        let leaves = table.leaves();
        let last = leaves.last().expect("table has leaves");
        assert_eq!(
            session.selection().head.block,
            session.document().blocks[table_index].id
        );
        assert_eq!(session.selection().head.leaf as usize, leaves.len() - 1);
        assert_eq!(session.selection().head.offset, last.len());
    }

    #[test]
    fn partial_reference_selection_expands_for_copy_and_delete() {
        let mut session = session("甲 @{linxiao} 乙\n");
        let catalog = ReferenceCatalog::from_spans([crate::contracts::ReferenceSpan::new(
            "@{linxiao}",
            crate::contracts::ReferenceDisplay::new("林霄"),
        )]);
        session.set_references(catalog);
        let block = session.document().blocks[0].id;
        let selection = Selection {
            anchor: Position {
                block,
                leaf: 0,
                offset: 3,
            },
            head: Position {
                block,
                leaf: 0,
                offset: 6,
            },
        };
        session.set_selection(selection);
        assert_eq!(session.selected_source_text(), " @{linxiao}");
        assert_eq!(session.selected_display_text(), " 林霄");
        session
            .edit(EditOperation::Delete(
                Direction::Backward,
                Granularity::Grapheme,
            ))
            .expect("delete applies");
        assert_eq!(session.edited_source(), Some("甲 乙\n"));
    }
}
