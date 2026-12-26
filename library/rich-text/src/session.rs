use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use gpui_kit::base::UndoHistory;
use unicode_segmentation::UnicodeSegmentation;

use crate::contracts::{
    EditError, ReferenceCatalog, SearchMode, SourceHighlight, SourceHighlightTone,
};
use crate::document::{
    Block, BlockContent, BlockId, Leaf, LeafProjection, Mark, MarkSpan, Position, Selection,
    SourceDocument, content_fingerprint, heading_anchor, project_leaf,
};
use crate::editing::{
    self, BlockSplice, Direction, EditOperation, Granularity, Transaction, move_position,
};
use crate::markdown_writer::{serialize, write_block, write_plain_block};
use crate::search::{self, PreparedSearchQuery, SearchMatch, SearchQuery};

const MAX_PROJECTION_CACHE_ENTRIES: usize = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ProjectionMode {
    Display,
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ProjectionCacheKey {
    block: BlockId,
    leaf_index: u32,
    content_revision: u64,
    composition_revision: u64,
    reference_catalog_version: u64,
    revealed_revision: u64,
    source_mode: bool,
    heading: bool,
    code: bool,
    mode: ProjectionMode,
}

#[derive(Default)]
struct ProjectionCache {
    entries: HashMap<ProjectionCacheKey, Arc<LeafProjection>>,
    order: VecDeque<ProjectionCacheKey>,
}

impl ProjectionCache {
    fn get(&self, key: &ProjectionCacheKey) -> Option<Arc<LeafProjection>> {
        self.entries.get(key).cloned()
    }

    fn insert(&mut self, key: ProjectionCacheKey, value: Arc<LeafProjection>) {
        if let Some(existing) = self.entries.get_mut(&key) {
            *existing = value;
            return;
        }
        while self.entries.len() >= MAX_PROJECTION_CACHE_ENTRIES {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            } else {
                break;
            }
        }
        self.order.push_back(key);
        self.entries.insert(key, value);
    }
}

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
    ContentSelection(Vec<Splice>),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Composition {
    pub(crate) position: Position,
    pub(crate) replaced: std::ops::Range<usize>,
    pub(crate) replace_selection: Option<Selection>,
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
    serialized_cache: OnceLock<String>,
    edited: bool,
    output_len: Option<usize>,
    output_hash_sum: u64,
    original_hash_sum: u64,
    structure_matches_initial: bool,
    references: ReferenceCatalog,
    reference_catalog_version: u64,
    source_mode: bool,
    project_id: Option<String>,
    revision: u64,
    composition_revision: u64,
    revealed: HashSet<(BlockId, u32, u32)>,
    revealed_revision: u64,
    projection_cache: RefCell<ProjectionCache>,
    source_highlights: Vec<SourceHighlight>,
}

impl EditSession {
    pub(crate) fn new(mut document: SourceDocument) -> Result<EditSession, EditError> {
        document.ensure_editable_leaf()?;
        let selection = document
            .first_position()
            .map(Selection::caret)
            .ok_or(EditError::InvalidEdit)?;
        let line_ending = document.line_ending;
        let plain = document.plain;
        for block in &mut document.blocks {
            if !block.is_pristine()
                && !block.is_empty_paragraph()
                && block.serialized_cache.is_none()
            {
                let written = if plain {
                    write_plain_block(&block.content, line_ending)?
                } else {
                    write_block(&block.content, line_ending)?
                };
                block.set_serialized_cache(written);
            }
        }
        let (output_len, output_hash_sum) = compute_document_summary(&document);
        let edited = !document_equals_original(&document)?;
        let structure_matches_initial = !edited;
        Ok(EditSession {
            document,
            selection,
            stored_marks: None,
            history: UndoHistory::new().max_undos(100),
            typing_end: None,
            composition: None,
            read_only: false,
            serialized_cache: OnceLock::new(),
            edited,
            output_len,
            output_hash_sum,
            original_hash_sum: output_hash_sum,
            structure_matches_initial,
            references: ReferenceCatalog::default(),
            reference_catalog_version: 0,
            source_mode: false,
            project_id: None,
            revision: 0,
            composition_revision: 0,
            revealed: HashSet::new(),
            revealed_revision: 0,
            projection_cache: RefCell::new(ProjectionCache::default()),
            source_highlights: Vec::new(),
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
        self.clear_revealed();
        if !source_mode {
            self.selection = self.normalized_selection(self.selection);
        }
        SessionChange::Projection
    }

    pub(crate) fn set_source_highlights(
        &mut self,
        highlights: Vec<SourceHighlight>,
    ) -> SessionChange {
        if self.source_highlights == highlights {
            return SessionChange::Unchanged;
        }
        self.source_highlights = highlights;
        SessionChange::Projection
    }

    pub(crate) fn coordinate_source_highlights(
        &self,
        block_id: BlockId,
        leaf: &Leaf,
        projection: &LeafProjection,
    ) -> Vec<(Range<usize>, SourceHighlightTone)> {
        if self.source_highlights.is_empty() || leaf.text.is_empty() {
            return Vec::new();
        }
        let Some(block) = self.document.block(block_id) else {
            return Vec::new();
        };
        let Some(block_range) = block.source.as_ref() else {
            return Vec::new();
        };
        let Some(raw) = self.document.original.get(block_range.clone()) else {
            return Vec::new();
        };
        let mut occurrences = Vec::new();
        let mut search_from = 0;
        while search_from < raw.len()
            && let Some(found) = raw[search_from..].find(&leaf.text)
        {
            let start = search_from + found;
            occurrences.push(start..start + leaf.text.len());
            let step = raw[start..].chars().next().map(char::len_utf8).unwrap_or(1);
            search_from = start + step;
        }
        if occurrences.is_empty() {
            occurrences.push(0..raw.len().min(leaf.text.len()));
        }
        let mut converted = Vec::new();
        for highlight in &self.source_highlights {
            let start = highlight.range.start.max(block_range.start);
            let end = highlight.range.end.min(block_range.end);
            if start >= end {
                continue;
            }
            for occurrence in &occurrences {
                let local_start = start.saturating_sub(block_range.start);
                let local_end = end.saturating_sub(block_range.start);
                let overlap_start = local_start.max(occurrence.start);
                let overlap_end = local_end.min(occurrence.end);
                if overlap_start >= overlap_end {
                    continue;
                }
                let leaf_range = overlap_start - occurrence.start..overlap_end - occurrence.start;
                let coordinate = projection.coordinate_range_for_source(&leaf_range);
                if coordinate.start < coordinate.end {
                    converted.push((coordinate, highlight.tone));
                }
            }
        }
        converted.sort_by_key(|(range, _)| (range.start, range.end));
        converted
    }

    pub(crate) fn references(&self) -> &ReferenceCatalog {
        &self.references
    }

    pub(crate) fn set_references(&mut self, references: ReferenceCatalog) -> SessionChange {
        if references == self.references {
            return SessionChange::Unchanged;
        }
        self.references = references;
        self.reference_catalog_version = self.reference_catalog_version.wrapping_add(1);
        self.clear_revealed();
        if !self.source_mode {
            self.selection = self.normalized_selection(self.selection);
        }
        SessionChange::Projection
    }

    fn clear_revealed(&mut self) {
        if !self.revealed.is_empty() {
            self.revealed.clear();
            self.revealed_revision = self.revealed_revision.wrapping_add(1);
        }
    }

    pub(crate) fn project_id(&self) -> Option<&str> {
        self.project_id.as_deref()
    }

    pub(crate) fn set_project_id(&mut self, project_id: Option<String>) {
        self.project_id = project_id;
    }

    pub(crate) fn is_edited(&self) -> bool {
        self.edited
    }

    pub(crate) fn is_blank(&self) -> bool {
        if !self.document.trailing.trim().is_empty() {
            return false;
        }
        for block in &self.document.blocks {
            if block.is_empty_paragraph() {
                continue;
            }
            if !block.gap_before.trim().is_empty() {
                return false;
            }
            if block.is_pristine() {
                if let Some(range) = &block.source
                    && let Some(slice) = self.document.original.get(range.clone())
                    && !slice.trim().is_empty()
                {
                    return false;
                }
            } else if let Some(cached) = &block.serialized_cache {
                if !cached.text.trim().is_empty() {
                    return false;
                }
            } else {
                return false;
            }
        }
        true
    }

    pub(crate) fn serialized(&self) -> &str {
        if !self.edited {
            return &self.document.original;
        }
        self.serialized_cache
            .get_or_init(|| {
                serialize(&self.document).unwrap_or_else(|_| self.document.original.clone())
            })
            .as_str()
    }

    pub(crate) fn projection(&self, block: BlockId, leaf: u32) -> Option<Arc<LeafProjection>> {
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
    ) -> Arc<LeafProjection> {
        let content_revision = self
            .document
            .block(block)
            .map(|item| item.content_revision)
            .unwrap_or(0);
        let composition_revision = if self.composition.as_ref().is_some_and(|composition| {
            composition.position.block == block && composition.position.leaf == leaf
        }) {
            self.composition_revision
        } else {
            0
        };
        let key = ProjectionCacheKey {
            block,
            leaf_index: leaf,
            content_revision,
            composition_revision,
            reference_catalog_version: self.reference_catalog_version,
            revealed_revision: if self.revealed.is_empty() {
                0
            } else {
                self.revealed_revision
            },
            source_mode: self.source_mode,
            heading,
            code,
            mode: ProjectionMode::Display,
        };
        if content_revision != 0
            && let Some(cached) = self.projection_cache.borrow().get(&key)
        {
            return cached;
        }
        let display = self.display_leaf_for(block, leaf, source);
        let revealed = &self.revealed;
        let projected = Arc::new(project_leaf(
            &display,
            heading,
            code,
            &self.references,
            self.source_mode,
            move |ordinal| revealed.contains(&(block, leaf, ordinal as u32)),
        ));
        if content_revision != 0 {
            self.projection_cache
                .borrow_mut()
                .insert(key, projected.clone());
        }
        projected
    }

    pub(crate) fn coordinate_text(&self, block: BlockId, leaf: u32) -> Option<String> {
        Some(self.projection(block, leaf)?.text.clone())
    }

    pub(crate) fn display_text(&self, block: BlockId, leaf: u32) -> Option<String> {
        Some(self.projection(block, leaf)?.visual.clone())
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

    fn full_projection(&self, block: BlockId, leaf: u32) -> Option<Arc<LeafProjection>> {
        let source = self.document.block(block)?;
        let target = source.content.leaf(leaf)?;
        let heading = matches!(source.content(), BlockContent::Heading { .. });
        let code = matches!(source.content(), BlockContent::CodeBlock { .. });
        let composition_revision = if self.composition.as_ref().is_some_and(|composition| {
            composition.position.block == block && composition.position.leaf == leaf
        }) {
            self.composition_revision
        } else {
            0
        };
        let key = ProjectionCacheKey {
            block,
            leaf_index: leaf,
            content_revision: source.content_revision,
            composition_revision,
            reference_catalog_version: self.reference_catalog_version,
            revealed_revision: 0,
            source_mode: false,
            heading,
            code,
            mode: ProjectionMode::Full,
        };
        if let Some(cached) = self.projection_cache.borrow().get(&key) {
            return Some(cached);
        }
        let display = self.display_leaf_for(block, leaf, target);
        let projected = Arc::new(project_leaf(
            &display,
            heading,
            code,
            &self.references,
            false,
            |_| false,
        ));
        self.projection_cache
            .borrow_mut()
            .insert(key, projected.clone());
        Some(projected)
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
        let change = self.edit(EditOperation::ReplaceRange {
            block: position.block,
            leaf: position.leaf,
            range: range.clone(),
            text: source.to_string(),
        })?;
        if matches!(
            change,
            SessionChange::Content(_) | SessionChange::ContentSelection(_)
        ) {
            let head = self.selection.head;
            self.selection = Selection {
                anchor: Position {
                    offset: range.start.min(head.offset),
                    ..head
                },
                head,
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
        self.revealed_revision = self.revealed_revision.wrapping_add(1);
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
                let prepared = PreparedSearchQuery::new(query);
                if prepared.is_empty() {
                    return Vec::new();
                }
                let mut matches = Vec::new();
                for block in &self.document.blocks {
                    let heading = matches!(block.content(), BlockContent::Heading { .. });
                    let code = matches!(block.content(), BlockContent::CodeBlock { .. });
                    let mut leaf_index = 0u32;
                    block.content.visit_leaves(&mut |leaf| {
                        let projection =
                            self.projection_for(block.id, leaf_index, leaf, heading, code);
                        for visual in prepared.find_in_text(&projection.visual) {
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
            if matches.is_empty() {
                return Ok(None);
            }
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
        let fresh_set: HashSet<(BlockId, u32, usize, usize)> =
            fresh.iter().map(search::match_key).collect();
        if matches
            .iter()
            .any(|candidate| !fresh_set.contains(&search::match_key(candidate)))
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
        let committed = if self.composition.is_some() {
            match self.commit_composition(None) {
                Ok(change) => change,
                Err(error) => {
                    tracing::trace!(error = %error, "rich text composition commit failed");
                    SessionChange::Unchanged
                }
            }
        } else {
            SessionChange::Unchanged
        };
        let selection = self.normalized_selection(selection);
        let selection_change = if selection == self.selection {
            SessionChange::Unchanged
        } else {
            self.selection = selection;
            self.stored_marks = None;
            self.typing_end = None;
            SessionChange::Selection
        };
        merge_session_changes(committed, selection_change)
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
        let cleared_block = if read_only {
            self.composition.take().map(|composition| {
                self.composition_revision = self.composition_revision.wrapping_add(1);
                composition.position.block
            })
        } else {
            None
        };
        self.read_only = read_only;
        match cleared_block {
            Some(block) => SessionChange::Display(block),
            None => SessionChange::Selection,
        }
    }

    pub(crate) fn edit(&mut self, operation: EditOperation) -> Result<SessionChange, EditError> {
        if self.read_only {
            return Err(EditError::ReadOnly);
        }
        if self.document.plain && plain_rejects_operation(&operation) {
            return Err(EditError::InvalidEdit);
        }
        let committed = if self.composition.is_some() {
            self.commit_composition(None)?
        } else {
            SessionChange::Unchanged
        };
        let operation = self.adjust_operation(operation);
        if let EditOperation::ToggleMark(mark) = &operation
            && self.selection.is_collapsed()
        {
            if matches!(mark, Mark::Link { .. }) {
                if committed != SessionChange::Unchanged {
                    return Ok(committed);
                }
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
            return Ok(merge_session_changes(committed, SessionChange::Selection));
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
                    return Ok(merge_session_changes(committed, SessionChange::Selection));
                }
                if committed != SessionChange::Unchanged {
                    tracing::debug!("rich text edit failed after composition commit");
                    return Ok(committed);
                }
                return Err(EditError::InvalidEdit);
            }
            Err(error) => {
                if committed != SessionChange::Unchanged {
                    tracing::debug!(error = %error, "rich text edit failed after composition commit");
                    return Ok(committed);
                }
                return Err(error);
            }
        };
        let change = match self.commit(transaction.clone(), coalesce) {
            Ok(change) => change,
            Err(error) => {
                if committed != SessionChange::Unchanged {
                    tracing::debug!(error = %error, "rich text edit failed after composition commit");
                    return Ok(committed);
                }
                return Err(error);
            }
        };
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
        Ok(merge_session_changes(committed, change))
    }

    pub(crate) fn apply_planned(
        &mut self,
        transaction: Transaction,
    ) -> Result<SessionChange, EditError> {
        if self.read_only {
            return Err(EditError::ReadOnly);
        }
        if self.document.plain && plain_rejects_transaction(&transaction) {
            return Err(EditError::InvalidEdit);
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
        Ok(match discarded {
            Some(block) => merge_session_changes(SessionChange::Display(block), change),
            None => change,
        })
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
        self.serialized_cache = OnceLock::new();
        self.output_len = None;
        self.structure_matches_initial = false;
        self.edited = !document_equals_original(&self.document)?;
        self.clear_revealed();
        self.typing_end = None;
        self.revision = self.revision.wrapping_add(1);
        let mut splices = Vec::new();
        for transaction in &transactions {
            splices.push(Splice {
                at: transaction.at,
                removed: transaction.inserted.len(),
                inserted: transaction.removed.len(),
            });
            for extra in &transaction.extra_splices {
                splices.push(Splice {
                    at: extra.at,
                    removed: extra.inserted.len(),
                    inserted: extra.removed.len(),
                });
            }
        }
        tracing::trace!(transactions = transactions.len(), "rich text undo");
        let change = SessionChange::Content(splices);
        Ok(match discarded {
            Some(block) => merge_session_changes(SessionChange::Display(block), change),
            None => change,
        })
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
        self.serialized_cache = OnceLock::new();
        self.output_len = None;
        self.structure_matches_initial = false;
        self.edited = !document_equals_original(&self.document)?;
        self.clear_revealed();
        self.typing_end = None;
        self.revision = self.revision.wrapping_add(1);
        let mut splices = Vec::new();
        for transaction in &transactions {
            for extra in transaction.extra_splices.iter().rev() {
                splices.push(Splice {
                    at: extra.at,
                    removed: extra.removed.len(),
                    inserted: extra.inserted.len(),
                });
            }
            splices.push(Splice {
                at: transaction.at,
                removed: transaction.removed.len(),
                inserted: transaction.inserted.len(),
            });
        }
        tracing::trace!(transactions = transactions.len(), "rich text redo");
        let change = SessionChange::Content(splices);
        Ok(match discarded {
            Some(block) => merge_session_changes(SessionChange::Display(block), change),
            None => change,
        })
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
        let replace_selection = (!same_leaf).then_some(normalized);
        let replaced = if same_leaf {
            start.offset..end.offset
        } else {
            start.offset..start.offset
        };
        let position = start;
        self.selection = Selection::caret(start);
        self.stored_marks = None;
        self.typing_end = None;
        self.composition = Some(Composition {
            position,
            replaced,
            replace_selection,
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
        if effective.is_empty()
            && composition.replaced.is_empty()
            && composition.replace_selection.is_none()
        {
            tracing::trace!(phase = "commit", utf8_len = 0, "rich text composition");
            return Ok(SessionChange::Display(composition.position.block));
        }
        let (selection, operation) = match composition.replace_selection {
            Some(selection) => (selection, EditOperation::InsertText(effective.clone())),
            None => (
                Selection::caret(Position {
                    offset: composition.replaced.start,
                    ..composition.position
                }),
                EditOperation::ReplaceRange {
                    block: composition.position.block,
                    leaf: composition.position.leaf,
                    range: composition.replaced.clone(),
                    text: effective.clone(),
                },
            ),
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
            Some(self.serialized())
        } else {
            None
        }
    }

    fn commit(
        &mut self,
        mut transaction: Transaction,
        coalesce: bool,
    ) -> Result<SessionChange, EditError> {
        if self.document.plain && plain_rejects_transaction(&transaction) {
            return Err(EditError::InvalidEdit);
        }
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
        let line_ending = self.document.line_ending;
        if let Err(error) = populate_transaction_caches(
            &mut transaction,
            &self.document.original,
            line_ending,
            self.document.plain,
        ) {
            tracing::warn!(
                error.code = "rich_text.serialize_failed",
                "rich text edit rolled back"
            );
            return Err(error);
        }
        let single_in_place = transaction.extra_splices.is_empty()
            && transaction.removed.len() == 1
            && transaction.inserted.len() == 1
            && transaction.removed[0].id == transaction.inserted[0].id
            && transaction.removed[0].gap_before == transaction.inserted[0].gap_before
            && !transaction.removed[0].is_empty_paragraph()
            && !transaction.inserted[0].is_empty_paragraph();
        let incremental_delta = if single_in_place {
            match (
                self.output_len,
                transaction.removed[0].body_len(&self.document.original),
                transaction.inserted[0].body_len(&self.document.original),
                block_entry_hash(&transaction.removed[0], &self.document.original),
                block_entry_hash(&transaction.inserted[0], &self.document.original),
            ) {
                (
                    Some(current_len),
                    Some(old_len),
                    Some(new_len),
                    Some(old_hash),
                    Some(new_hash),
                ) => {
                    let next_len = current_len.saturating_sub(old_len).saturating_add(new_len);
                    let next_hash = self
                        .output_hash_sum
                        .wrapping_sub(old_hash)
                        .wrapping_add(new_hash);
                    Some((next_len, next_hash))
                }
                _ => None,
            }
        } else {
            None
        };
        editing::apply(&mut self.document, &transaction, true)?;
        self.clear_revealed();
        self.serialized_cache = OnceLock::new();
        match incremental_delta {
            Some((next_len, next_hash)) => {
                self.output_len = Some(next_len);
                self.output_hash_sum = next_hash;
                if next_len != self.document.original.len()
                    || (self.structure_matches_initial && next_hash != self.original_hash_sum)
                {
                    self.edited = true;
                } else {
                    self.edited = !document_equals_original(&self.document)?;
                }
            }
            None => {
                self.output_len = None;
                self.structure_matches_initial = false;
                self.edited = !document_equals_original(&self.document)?;
            }
        }
        if coalesce {
            self.history.start_grouping();
            self.history.push(transaction.clone());
            self.history.end_grouping();
        } else {
            self.history.push(transaction.clone());
        }
        self.selection = self.normalized_selection(transaction.selection_after);
        self.revision = self.revision.wrapping_add(1);
        let mut splices = Vec::with_capacity(transaction.extra_splices.len() + 1);
        for extra in transaction.extra_splices.iter().rev() {
            splices.push(Splice {
                at: extra.at,
                removed: extra.removed.len(),
                inserted: extra.inserted.len(),
            });
        }
        splices.push(Splice {
            at: transaction.at,
            removed: transaction.removed.len(),
            inserted: transaction.inserted.len(),
        });
        Ok(SessionChange::Content(splices))
    }
}

fn merge_session_changes(first: SessionChange, second: SessionChange) -> SessionChange {
    match (first, second) {
        (SessionChange::Unchanged, other) | (other, SessionChange::Unchanged) => other,
        (SessionChange::Content(mut first), SessionChange::Content(second)) => {
            first.extend(second);
            SessionChange::Content(first)
        }
        (SessionChange::Content(mut first), SessionChange::ContentSelection(second)) => {
            first.extend(second);
            SessionChange::ContentSelection(first)
        }
        (SessionChange::ContentSelection(mut first), SessionChange::Content(second)) => {
            first.extend(second);
            SessionChange::ContentSelection(first)
        }
        (SessionChange::ContentSelection(mut first), SessionChange::ContentSelection(second)) => {
            first.extend(second);
            SessionChange::ContentSelection(first)
        }
        (SessionChange::Content(splices), SessionChange::Selection)
        | (SessionChange::Selection, SessionChange::Content(splices))
        | (SessionChange::ContentSelection(splices), SessionChange::Selection)
        | (SessionChange::Selection, SessionChange::ContentSelection(splices)) => {
            SessionChange::ContentSelection(splices)
        }
        (SessionChange::Content(_), SessionChange::Display(_))
        | (SessionChange::Display(_), SessionChange::Content(_)) => {
            SessionChange::Content(Vec::new())
        }
        (SessionChange::ContentSelection(_), SessionChange::Display(_))
        | (SessionChange::Display(_), SessionChange::ContentSelection(_)) => {
            SessionChange::ContentSelection(Vec::new())
        }
        (SessionChange::Content(_), SessionChange::Projection)
        | (SessionChange::ContentSelection(_), SessionChange::Projection)
        | (SessionChange::Projection, SessionChange::Content(_))
        | (SessionChange::Projection, SessionChange::ContentSelection(_)) => {
            SessionChange::ContentSelection(Vec::new())
        }
        (SessionChange::Projection, _) | (_, SessionChange::Projection) => {
            SessionChange::Projection
        }
        (SessionChange::Display(first), SessionChange::Display(second)) => {
            if first == second {
                SessionChange::Display(first)
            } else {
                SessionChange::Projection
            }
        }
        (SessionChange::Display(_), SessionChange::Selection)
        | (SessionChange::Selection, SessionChange::Display(_)) => SessionChange::Projection,
        (SessionChange::Selection, SessionChange::Selection) => SessionChange::Selection,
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

fn plain_rejects_operation(operation: &EditOperation) -> bool {
    matches!(
        operation,
        EditOperation::ToggleMark(_)
            | EditOperation::SetBlockType(_)
            | EditOperation::ToggleQuote
            | EditOperation::ToggleList(_)
            | EditOperation::SetAlign(_)
            | EditOperation::ToggleTask { .. }
    )
}

fn plain_rejects_transaction(transaction: &Transaction) -> bool {
    transaction
        .inserted
        .iter()
        .chain(
            transaction
                .extra_splices
                .iter()
                .flat_map(|splice| splice.inserted.iter()),
        )
        .any(|block| {
            !matches!(
                block.content(),
                BlockContent::Paragraph(leaf)
                    if leaf.marks.is_empty() && leaf.atoms.is_empty() && leaf.align.is_none()
            )
        })
}

fn populate_block_cache(
    block: &mut Block,
    original: &str,
    line_ending: crate::document::LineEnding,
    plain: bool,
) -> Result<(), EditError> {
    if block.is_empty_paragraph() {
        return Ok(());
    }
    if block.is_pristine() {
        let range = block.source.clone().ok_or(EditError::InvalidEdit)?;
        original.get(range).ok_or(EditError::InvalidEdit)?;
        return Ok(());
    }
    if block.serialized_cache.is_none() {
        let written = if plain {
            write_plain_block(&block.content, line_ending)?
        } else {
            write_block(&block.content, line_ending)?
        };
        block.set_serialized_cache(written);
    }
    Ok(())
}

fn populate_transaction_caches(
    transaction: &mut Transaction,
    original: &str,
    line_ending: crate::document::LineEnding,
    plain: bool,
) -> Result<(), EditError> {
    for block in &mut transaction.inserted {
        populate_block_cache(block, original, line_ending, plain)?;
    }
    for extra in &mut transaction.extra_splices {
        for block in &mut extra.inserted {
            populate_block_cache(block, original, line_ending, plain)?;
        }
    }
    Ok(())
}

fn block_entry_hash(block: &Block, original: &str) -> Option<u64> {
    let body_hash = block.body_fingerprint(original)?;
    let gap_hash = content_fingerprint(block.gap_before.as_bytes());
    Some(block.id.0.wrapping_mul(0x9e3779b97f4a7c15) ^ gap_hash.rotate_left(17) ^ body_hash)
}

fn compute_document_summary(document: &SourceDocument) -> (Option<usize>, u64) {
    let leading = document
        .blocks
        .first()
        .map(|block| block.gap_before.len())
        .unwrap_or(0);
    let mut total_len = document.trailing.len();
    let mut hash_sum = 0u64;
    let mut emitted = false;
    for block in &document.blocks {
        if block.is_empty_paragraph() {
            continue;
        }
        total_len += if emitted {
            block.gap_before.len()
        } else {
            leading
        };
        let Some(body_len) = block.body_len(&document.original) else {
            return (None, 0);
        };
        let Some(entry_hash) = block_entry_hash(block, &document.original) else {
            return (None, 0);
        };
        total_len += body_len;
        hash_sum = hash_sum.wrapping_add(entry_hash);
        emitted = true;
    }
    (Some(total_len), hash_sum)
}

fn document_equals_original(document: &SourceDocument) -> Result<bool, EditError> {
    let original = document.original.as_bytes();
    let mut cursor = 0usize;
    let leading = document
        .blocks
        .first()
        .map(|block| block.gap_before.as_ref())
        .unwrap_or("");
    let mut emitted = false;
    for block in &document.blocks {
        if block.is_empty_paragraph() {
            continue;
        }
        let gap = if emitted {
            block.gap_before.as_bytes()
        } else {
            leading.as_bytes()
        };
        if original.get(cursor..cursor + gap.len()) != Some(gap) {
            return Ok(false);
        }
        cursor += gap.len();
        if block.is_pristine() {
            let range = block.source.clone().ok_or(EditError::InvalidEdit)?;
            if range.start == cursor && range.end <= original.len() {
                cursor = range.end;
            } else {
                let slice = original.get(range).ok_or(EditError::InvalidEdit)?;
                if original.get(cursor..cursor + slice.len()) != Some(slice) {
                    return Ok(false);
                }
                cursor += slice.len();
            }
        } else if let Some(cached) = &block.serialized_cache {
            let slice = cached.text.as_bytes();
            if original.get(cursor..cursor + slice.len()) != Some(slice) {
                return Ok(false);
            }
            cursor += slice.len();
        } else {
            let written = if document.plain {
                write_plain_block(&block.content, document.line_ending)?
            } else {
                write_block(&block.content, document.line_ending)?
            };
            let slice = written.as_bytes();
            if original.get(cursor..cursor + slice.len()) != Some(slice) {
                return Ok(false);
            }
            cursor += slice.len();
        }
        emitted = true;
    }
    let trailing = document.trailing.as_bytes();
    if original.get(cursor..cursor + trailing.len()) != Some(trailing) {
        return Ok(false);
    }
    cursor += trailing.len();
    Ok(cursor == original.len())
}

fn preserve_splice_heading_anchors(
    removed_blocks: &[Block],
    inserted_blocks: &mut [Block],
) -> Result<(), EditError> {
    for inserted in inserted_blocks {
        let Some(removed) = removed_blocks.iter().find(|block| block.id == inserted.id) else {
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

fn preserve_heading_anchors(transaction: &mut Transaction) -> Result<(), EditError> {
    preserve_splice_heading_anchors(&transaction.removed, &mut transaction.inserted)?;
    for extra in &mut transaction.extra_splices {
        preserve_splice_heading_anchors(&extra.removed, &mut extra.inserted)?;
    }
    Ok(())
}

fn splice_is_noop(removed: &[Block], inserted: &[Block]) -> bool {
    removed.len() == inserted.len()
        && removed.iter().zip(inserted).all(|(left, right)| {
            (Arc::ptr_eq(&left.content, &right.content) || left.content == right.content)
                && left.gap_before == right.gap_before
        })
}

fn is_noop(transaction: &Transaction) -> bool {
    splice_is_noop(&transaction.removed, &transaction.inserted)
        && transaction
            .extra_splices
            .iter()
            .all(|extra: &BlockSplice| splice_is_noop(&extra.removed, &extra.inserted))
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
    use crate::contracts::{SourceHighlight, SourceHighlightTone};
    use crate::document::{Align, TableCell, TableGrid, TableRow};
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
        assert_eq!(session.document().blocks.len(), 1);
        assert_eq!(leaf_text(&session, 0), "a你d");
        assert_eq!(session.edited_source(), Some("a你d\n"));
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
        let original_serialized = session.serialized().to_string();
        let original_selection = session.selection();
        let block = session.document().blocks[0].clone();
        let grid = TableGrid::from_rows(
            vec![TableRow::new(vec![TableCell {
                header: true,
                row_span: 2,
                col_span: 1,
                col_widths: None,
                align: Some(Align::Center),
                paragraphs: vec![Leaf::plain("cell")],
            }])],
            vec![Some(Align::Center)],
        );
        let replacement = block.with_content(BlockContent::Table(grid));
        let transaction = Transaction {
            at: 0,
            removed: vec![block.clone()],
            inserted: vec![replacement],
            extra_splices: Vec::new(),
            selection_before: original_selection,
            selection_after: original_selection,
        };
        assert_eq!(
            session.apply_planned(transaction),
            Err(EditError::UnsupportedStructure)
        );
        assert_eq!(session.selection(), original_selection);
        assert_eq!(session.serialized(), original_serialized);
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

    #[test]
    fn replace_reference_source_keeps_selection_within_bounds_when_object_replacement_is_stripped()
    {
        let mut session = session("甲 @{linxiao} 乙\n");
        let catalog = ReferenceCatalog::from_spans([crate::contracts::ReferenceSpan::new(
            "@{linxiao}",
            crate::contracts::ReferenceDisplay::new("林霄"),
        )]);
        session.set_references(catalog);
        let block = session.document().blocks[0].id;
        let position = Position {
            block,
            leaf: 0,
            offset: 4,
        };
        let change = session
            .replace_reference_source(position, "ok\u{FFFC}")
            .expect("replacement succeeds");
        assert!(matches!(change, SessionChange::Content(_)));
        let leaf_len = session.document().blocks[0].content().leaves()[0].len();
        assert!(session.selection().head.offset <= leaf_len);
        assert!(
            session.document().blocks[0].content().leaves()[0]
                .text
                .is_char_boundary(session.selection().head.offset)
        );
        assert_eq!(session.selected_source_text(), "ok");
    }

    #[test]
    fn source_highlights_map_from_document_ranges_to_projection_coordinates() {
        let mut session = session("alpha @{linxiao} beta\n");
        let block = session.document().blocks[0].id;
        let leaf = session.document().blocks[0]
            .content
            .leaves()
            .into_iter()
            .next()
            .cloned()
            .expect("leaf");
        session.set_references(ReferenceCatalog::from_spans([
            crate::contracts::ReferenceSpan::new(
                "@{linxiao}",
                crate::contracts::ReferenceDisplay::new("linxiao"),
            ),
        ]));
        let projection = session.projection_for(block, 0, &leaf, false, false);
        let raw = "alpha @{linxiao} beta";
        let reference_start = raw.find("@{linxiao}").expect("reference");
        session.set_source_highlights(vec![
            SourceHighlight::new(0..5, SourceHighlightTone::Removed),
            SourceHighlight::new(
                reference_start..reference_start + 10,
                SourceHighlightTone::Added,
            ),
            SourceHighlight::new(reference_start + 10..raw.len(), SourceHighlightTone::Added),
        ]);
        let highlights = session.coordinate_source_highlights(block, &leaf, &projection);
        assert_eq!(highlights[0].0, 0..5);
        assert_eq!(highlights[0].1, SourceHighlightTone::Removed);
        assert_eq!(highlights[1].0, 6..9);
        assert_eq!(highlights[1].1, SourceHighlightTone::Added);
        assert_eq!(highlights[2].0, 9..14);
        let changed = session
            .set_source_highlights(vec![SourceHighlight::new(0..5, SourceHighlightTone::Added)]);
        assert_eq!(changed, SessionChange::Projection);
        assert_eq!(
            session.set_source_highlights(vec![SourceHighlight::new(
                0..5,
                SourceHighlightTone::Added
            )]),
            SessionChange::Unchanged
        );
    }

    #[test]
    fn set_read_only_clears_active_composition_and_returns_display_change() {
        let mut session = session(
            "ab
",
        );
        let block = session.document().blocks[0].id;
        session.compose("ni", None).expect("composition starts");
        let revision_before = session.composition_revision;
        assert_eq!(session.set_read_only(true), SessionChange::Display(block));
        assert!(session.composition().is_none());
        assert_ne!(session.composition_revision, revision_before);
        let display = session.display_leaf(block, 0).expect("display leaf");
        assert_eq!(display.text, "ab");
    }

    #[test]
    fn compose_over_multi_block_selection_deletes_selected_range() {
        let mut session = session(
            "alpha

beta
",
        );
        let selection = Selection {
            anchor: caret(&session, 0, 0, 2),
            head: caret(&session, 1, 0, 2),
        };
        session.set_selection(selection);
        let change = session.compose("中", None).expect("composition starts");
        assert!(matches!(change, SessionChange::Display(_)));
        assert_eq!(session.edited_source(), None);
        session
            .commit_composition(None)
            .expect("composition commits");
        assert_eq!(
            session.edited_source(),
            Some(
                "al中ta
"
            )
        );
    }

    #[test]
    fn set_selection_during_composition_returns_content_change() {
        let mut session = session("alpha\n\nbeta\n");
        let selection = Selection {
            anchor: caret(&session, 0, 0, 2),
            head: caret(&session, 1, 0, 2),
        };
        session.set_selection(selection);
        session.compose("中", None).expect("composition starts");
        let target = caret(&session, 0, 0, 0);
        let change = session.set_selection(Selection::caret(target));
        assert!(matches!(
            change,
            SessionChange::Content(_) | SessionChange::ContentSelection(_)
        ));
        assert!(session.composition().is_none());
        assert_eq!(session.edited_source(), Some("al中ta\n"));
    }

    #[test]
    fn edit_toggle_mark_during_composition_preserves_content_change() {
        let mut session = session("ab\n");
        session.set_selection(Selection::caret(caret(&session, 0, 0, 2)));
        session.compose("中", None).expect("composition starts");
        let change = session
            .edit(EditOperation::ToggleMark(Mark::Bold))
            .expect("toggle mark succeeds");
        assert!(matches!(
            change,
            SessionChange::Content(_) | SessionChange::ContentSelection(_)
        ));
        assert!(session.composition().is_none());
        assert_eq!(session.edited_source(), Some("ab中\n"));
    }

    #[test]
    fn edit_invalid_followup_during_composition_preserves_committed_content() {
        let mut session = session("ab\n");
        session.set_selection(Selection::caret(caret(&session, 0, 0, 2)));
        session.compose("中", None).expect("composition starts");
        let change = session
            .edit(EditOperation::ToggleMark(Mark::Link {
                href: "https://example.com".to_string(),
                title: None,
            }))
            .expect("committed composition change preserved");
        assert!(matches!(change, SessionChange::Content(_)));
        assert!(session.composition().is_none());
        assert_eq!(session.edited_source(), Some("ab中\n"));
    }

    #[test]
    fn undo_with_composition_in_other_block_triggers_full_content_refresh() {
        let mut session = session("alpha\n\nbeta\n");
        session.set_selection(Selection::caret(caret(&session, 0, 0, 5)));
        session
            .edit(EditOperation::InsertText("!".to_string()))
            .expect("insert succeeds");
        session.set_selection(Selection::caret(caret(&session, 1, 0, 4)));
        session.compose("中", None).expect("composition starts");
        let change = session.undo().expect("undo succeeds");
        assert_eq!(change, SessionChange::Content(Vec::new()));
        assert!(session.composition().is_none());
        assert_eq!(leaf_text(&session, 0), "alpha");
        assert_eq!(leaf_text(&session, 1), "beta");
    }

    #[test]
    fn plan_replace_in_source_mode_returns_none_for_empty_matches() {
        let session = session("hello world\n");
        let query = SearchQuery {
            text: "missing".to_string(),
            case_sensitive: false,
            mode: SearchMode::Source,
        };
        let planned = session
            .plan_replace(&query, &[], "replacement")
            .expect("empty source matches return ok");
        assert!(planned.is_none());
    }

    #[test]
    fn plain_session_edits_prompt_tags_and_serializes_them_verbatim() {
        let mut session = EditSession::new(
            crate::parse::parse_plain_document(
                "说，<d>[Chinese] 你好。</d> 继续。\n\n<Subject 1> 走来。",
            )
            .expect("document parses"),
        )
        .expect("session opens");
        session
            .edit(EditOperation::InsertText("好".to_string()))
            .expect("edit succeeds");
        assert_eq!(
            session.serialized(),
            "好说，<d>[Chinese] 你好。</d> 继续。\n\n<Subject 1> 走来。"
        );
    }

    #[test]
    fn plain_session_preserves_line_indentation_and_trailing_spaces() {
        let source = "first\n  indented  \nsecond\n";
        let mut session = EditSession::new(
            crate::parse::parse_plain_document(source).expect("document parses"),
        )
        .expect("session opens");
        session
            .edit(EditOperation::InsertText("x".to_string()))
            .expect("edit succeeds");
        assert_eq!(session.serialized(), format!("x{source}"));
    }

    #[test]
    fn plain_session_rejects_formatting_operations() {
        let mut session = EditSession::new(
            crate::parse::parse_plain_document("prompt").expect("document parses"),
        )
        .expect("session opens");
        assert_eq!(
            session
                .edit(EditOperation::ToggleMark(Mark::Bold))
                .expect_err("bold rejected"),
            EditError::InvalidEdit
        );
        assert_eq!(
            session
                .edit(EditOperation::SetBlockType(BlockType::Heading(1)))
                .expect_err("heading rejected"),
            EditError::InvalidEdit
        );
        assert_eq!(
            session
                .edit(EditOperation::SetAlign(Some(Align::Center)))
                .expect_err("alignment rejected"),
            EditError::InvalidEdit
        );
        let marked = BlockContent::Paragraph(Leaf {
            text: "x".to_string(),
            marks: vec![MarkSpan {
                range: 0..1,
                mark: Mark::Bold,
            }],
            ..Leaf::default()
        });
        assert_eq!(
            session
                .edit(EditOperation::InsertFragment(vec![marked]))
                .expect_err("marked fragment rejected"),
            EditError::InvalidEdit
        );
        assert_eq!(session.serialized(), "prompt");
    }
}
