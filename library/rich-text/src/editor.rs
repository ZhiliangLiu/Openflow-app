use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use gpui_kit::TestSupportExt as _;
use gpui_kit::base::Theme as KitTheme;
use gpui_kit::base::text::editor_host::{
    BlockNode, CodeBlock, ColumnAlign, FlowPosition, ImageNode, InlineNode, LeafGeometry, LinkMark,
    Paragraph, RenderContext, Table, TextMark, collect_leaf_geometry, parse_markdown,
};
use gpui_kit::base::{
    MarkdownExtensions, MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AbsoluteLength, AnyElement, App, AppContext as _, Bounds, ClipboardEntry, ClipboardItem,
    Context, DefiniteLength, Element, ElementId, Entity, EventEmitter, ExternalPaths, FocusHandle,
    Focusable, GlobalElementId, Hsla, Image, ImageSource, InspectorElementId,
    InteractiveElement as _, IntoElement, KeyDownEvent, LayoutId, ListAlignment, ListState,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point,
    Rems, Render, Role, ScrollHandle, StatefulInteractiveElement as _, Styled as _, Subscription,
    Toggled, Window, div, fill, list, point, px, size,
};
use theme::{AppTheme, ResolvedMode, ThemePreference, ThemeRegistry};

use crate::contracts::{
    BlockStyle, EditError, EditorCommand, EditorEvent, InlineMark, ListStyle, ReferenceCatalog,
    ReferenceCategory, ReferenceDisposition, SearchMode, SearchOptions, SearchSummary,
    TableCommand, TextAlignment,
};
use crate::document::{
    Align, Atom, Block, BlockContent, BlockId, Leaf, LeafProjection, Mark, OBJECT_REPLACEMENT,
    Position, ProjectedObject, ProjectedReference, Selection, TableCell, TableGrid, TableRow,
    leaf_key,
};
use crate::editing::{
    BlockType, Direction, EditOperation, Granularity, ListType, Transaction, move_position,
    selection_ranges, word_selection,
};
use crate::markdown_writer::needs_html;
use crate::parse::parse_document;
use crate::search::{SearchMatch, SearchQuery};
use crate::session::{EditSession, SessionChange, Splice};
use crate::table;
use crate::table_view;

const REFERENCE_CLIPBOARD_FORMAT: &str = "application/x-openflow-reference-fragment+json";

#[derive(serde::Deserialize, serde::Serialize)]
struct ReferenceClipboardPayload {
    format: String,
    version: u32,
    source: String,
    project_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CaretSource {
    text: String,
    offset: usize,
    in_code: bool,
}

impl CaretSource {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn offset(&self) -> usize {
        self.offset
    }

    pub fn in_code(&self) -> bool {
        self.in_code
    }
}

pub struct RichTextEditor {
    session: EditSession,
    focus_handle: FocusHandle,
    list_state: ListState,
    rendered: Rc<Vec<RenderedBlock>>,
    content_sized: bool,
    caret_scroll: Option<ScrollHandle>,
    caret_scroll_pending: bool,
    paragraph_gap: Option<Rems>,
    geometry: HashMap<u64, LeafGeometry>,
    dragging: bool,
    active_reference: Option<ActiveReference>,
    active_chip: Arc<Mutex<Option<ChipSelection>>>,
    capture_serial: u64,
    captured_range: Option<CapturedRange>,
    tracked_reference: Option<TrackedReference>,
    reference_bounds: ReferenceBounds,
    caret_bounds: ReferenceBounds,
    search: Option<(SearchQuery, Vec<SearchMatch>, usize)>,
    images: HashMap<String, Arc<Image>>,
    requested_images: HashSet<String>,
    drop_position: Option<Point<Pixels>>,
    _subscriptions: Vec<Subscription>,
}

#[derive(Clone)]
struct ActiveReference {
    block: BlockId,
    leaf: u32,
    range: Range<usize>,
    source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ChipSelection {
    key: u64,
    source_range: Range<usize>,
}

struct CapturedRange {
    token: u64,
    block: BlockId,
    leaf: u32,
    range: Range<usize>,
}

impl ChipSelection {
    fn matches(&self, key: u64, source_range: &Range<usize>) -> bool {
        self.key == key && &self.source_range == source_range
    }
}

#[derive(Clone)]
struct TrackedReference {
    block: BlockId,
    leaf: u32,
    occurrence: usize,
    ordinal: usize,
    matches: usize,
    source: String,
}

type ReferenceBoundsListener = dyn Fn(&mut App);

#[derive(Clone, Default)]
#[non_exhaustive]
pub struct ReferenceBounds {
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    measured: Rc<Cell<bool>>,
    listener: Rc<RefCell<Option<Rc<ReferenceBoundsListener>>>>,
}

impl std::fmt::Debug for ReferenceBounds {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ReferenceBounds")
            .field("bounds", &self.bounds)
            .field("measured", &self.measured)
            .finish()
    }
}

impl ReferenceBounds {
    pub fn fixed(bounds: Bounds<Pixels>) -> Self {
        let reference = Self::default();
        reference.bounds.set(Some(bounds));
        reference.measured.set(true);
        reference
    }

    pub fn get(&self) -> Option<Bounds<Pixels>> {
        self.bounds.get()
    }

    pub fn is_measured(&self) -> bool {
        self.measured.get()
    }

    pub fn on_change(&self, listener: impl Fn(&mut App) + 'static) {
        *self.listener.borrow_mut() = Some(Rc::new(listener));
    }

    fn publish(&self, bounds: Option<Bounds<Pixels>>, cx: &mut App) {
        self.measured.set(true);
        if self.bounds.replace(bounds) == bounds {
            return;
        }
        let listener = self.listener.borrow().clone();
        if let Some(listener) = listener {
            listener(cx);
        }
    }

    fn reset(&self) {
        self.bounds.set(None);
        self.measured.set(false);
    }
}

impl PartialEq for ReferenceBounds {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.bounds, &other.bounds)
    }
}

#[derive(Clone)]
pub(crate) enum RenderedBlock {
    Kit {
        id: BlockId,
        node: BlockNode,
        flow: FlowPosition,
    },
    Table {
        id: BlockId,
        grid: TableGrid,
        paragraphs: Vec<Paragraph>,
    },
    TaskList {
        id: BlockId,
        items: Vec<RenderedTaskItem>,
    },
}

#[derive(Clone)]
pub(crate) struct RenderedTaskItem {
    checked: bool,
    leaf: u32,
    nodes: Vec<BlockNode>,
}

enum RenderedDraft {
    Kit(BlockId, BlockNode),
    Table(BlockId, TableGrid, Vec<Paragraph>),
    TaskList(BlockId, Vec<RenderedTaskItem>),
}

impl RichTextEditor {
    pub fn open(
        source: &str,
        _window: &mut Window,
        cx: &mut App,
    ) -> Result<Entity<Self>, EditError> {
        let started = Instant::now();
        let document = parse_document(source)?;
        let block_count = document.blocks.len();
        if document.has_legacy_table() {
            tracing::debug!(reason = "legacy_table", "rich text open refused");
            return Err(EditError::UnsupportedStructure);
        }
        let session = EditSession::new(document)?;
        let editor = cx.new(|cx| {
            let focus_handle = cx.focus_handle();
            let theme = app_theme(cx);
            let rendered = build_rendered(&session, &theme);
            let list_state = ListState::new(rendered.len(), ListAlignment::Top, px(800.));
            let subscription = cx.observe_global::<AppTheme>(|this: &mut RichTextEditor, cx| {
                this.refresh_rendered(cx);
                cx.notify();
            });
            RichTextEditor {
                session,
                focus_handle,
                list_state,
                rendered: Rc::new(rendered),
                content_sized: false,
                caret_scroll: None,
                caret_scroll_pending: false,
                paragraph_gap: None,
                geometry: HashMap::new(),
                dragging: false,
                active_reference: None,
                active_chip: Arc::new(Mutex::new(None)),
                capture_serial: 0,
                captured_range: None,
                tracked_reference: None,
                reference_bounds: ReferenceBounds::default(),
                caret_bounds: ReferenceBounds::default(),
                search: None,
                images: HashMap::new(),
                requested_images: HashSet::new(),
                drop_position: None,
                _subscriptions: vec![subscription],
            }
        });
        tracing::debug!(
            blocks = block_count,
            bytes = source.len(),
            duration_ms = started.elapsed().as_millis() as u64,
            "rich text editor opened"
        );
        Ok(editor)
    }

    pub fn edited_source(&self) -> Option<&str> {
        self.session.edited_source()
    }

    pub fn set_content_sized(&mut self, content_sized: bool, cx: &mut Context<Self>) {
        if self.content_sized == content_sized {
            return;
        }
        self.content_sized = content_sized;
        cx.notify();
    }

    pub fn set_caret_scroll_handle(&mut self, handle: ScrollHandle) {
        self.caret_scroll = Some(handle);
    }

    pub fn set_paragraph_gap(&mut self, gap: Rems, cx: &mut Context<Self>) {
        if self.paragraph_gap == Some(gap) {
            return;
        }
        self.paragraph_gap = Some(gap);
        cx.notify();
    }

    pub fn set_read_only(&mut self, read_only: bool, cx: &mut Context<Self>) {
        let change = self.session.set_read_only(read_only);
        if change != SessionChange::Unchanged {
            self.scroll_to_caret();
            cx.notify();
        }
    }

    pub fn set_references(&mut self, references: ReferenceCatalog, cx: &mut Context<Self>) {
        let change = self.session.set_references(references);
        if change == SessionChange::Unchanged {
            return;
        }
        self.refresh_rendered(cx);
        cx.notify();
    }

    pub fn set_reference_project(&mut self, project_id: Option<String>) {
        self.session.set_project_id(project_id);
    }

    pub fn set_source_mode(
        &mut self,
        source_mode: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let change = self.session.set_source_mode(source_mode);
        if change == SessionChange::Unchanged {
            return;
        }
        self.clear_tracked_reference(cx);
        self.sync_active_reference();
        self.refresh_rendered(cx);
        window.notify_text_input_changed(&self.focus_handle);
        window.notify_text_selection_changed(&self.focus_handle);
        self.scroll_to_caret();
        cx.notify();
    }

    pub fn toggle_source_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let source_mode = !self.session.source_mode();
        self.set_source_mode(source_mode, window, cx);
    }

    pub fn toggle_reference_source_at_caret(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let change = self
            .session
            .toggle_reference_source(self.session.selection().head);
        if change == SessionChange::Unchanged {
            return false;
        }
        self.after_change(change, window, cx);
        true
    }

    pub fn reference_at_caret(&self) -> Option<String> {
        let head = self.session.selection().head;
        if let Some(active) = self.active_reference_at(head) {
            return Some(active.source.clone());
        }
        self.session.reference_source_at(head)
    }

    pub fn replace_reference_at_caret(
        &mut self,
        source: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<bool, EditError> {
        let head = self.session.selection().head;
        let position = match self.active_reference_at(head) {
            Some(active) if active.range.end > active.range.start => Position {
                offset: active.range.start + 1,
                ..head
            },
            Some(_) | None => head,
        };
        let change = self.session.replace_reference_source(position, source)?;
        if change == SessionChange::Unchanged {
            return Ok(false);
        }
        self.after_change(change, window, cx);
        Ok(true)
    }

    pub fn source_mode(&self) -> bool {
        self.session.source_mode()
    }

    pub fn source_text(&self) -> &str {
        self.session.serialized()
    }

    pub fn set_source_text(
        &mut self,
        source: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), EditError> {
        let document = parse_document(source)?;
        if document.has_legacy_table() {
            return Err(EditError::UnsupportedStructure);
        }
        let session = EditSession::new(document)?;
        self.session = session;
        self.active_reference = None;
        self.publish_active_chip();
        self.captured_range = None;
        self.clear_tracked_reference(cx);
        self.search = None;
        self.refresh_rendered(cx);
        self.list_state.reset(self.rendered.len());
        self.scroll_to_caret();
        window.notify_text_input_changed(&self.focus_handle);
        window.notify_text_selection_changed(&self.focus_handle);
        cx.emit(EditorEvent::Changed);
        cx.notify();
        Ok(())
    }

    pub fn caret_source(&self) -> Option<CaretSource> {
        let head = self.session.selection().head;
        let block = self.session.document().block(head.block)?;
        let leaf = self.session.document().leaf(head)?;
        let inline_code = leaf
            .marks
            .iter()
            .any(|span| matches!(span.mark, Mark::Code) && span.range.contains(&head.offset));
        Some(CaretSource {
            text: leaf.text.clone(),
            offset: head.offset,
            in_code: matches!(block.content, BlockContent::CodeBlock { .. }) || inline_code,
        })
    }

    pub fn replace_caret_source_range(
        &mut self,
        range: Range<usize>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), EditError> {
        if self.session.read_only() {
            return Err(EditError::ReadOnly);
        }
        let head = self.session.selection().head;
        let operation = EditOperation::ReplaceRange {
            block: head.block,
            leaf: head.leaf,
            range,
            text: text.to_owned(),
        };
        let change = self.session.edit(operation)?;
        self.after_change(change, window, cx);
        Ok(())
    }

    pub fn capture_source_range_at_caret(&mut self, range: Range<usize>) -> u64 {
        self.capture_serial = self.capture_serial.wrapping_add(1);
        let token = self.capture_serial;
        let head = self.session.selection().head;
        self.captured_range = Some(CapturedRange {
            token,
            block: head.block,
            leaf: head.leaf,
            range,
        });
        token
    }

    pub fn replace_captured_source_range(
        &mut self,
        token: u64,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<bool, EditError> {
        let Some(capture) = self
            .captured_range
            .take()
            .filter(|capture| capture.token == token)
        else {
            return Ok(false);
        };
        if self.session.read_only() {
            return Err(EditError::ReadOnly);
        }
        if self.session.composition().is_some() {
            return Ok(false);
        }
        let operation = EditOperation::ReplaceRange {
            block: capture.block,
            leaf: capture.leaf,
            range: capture.range,
            text: text.to_owned(),
        };
        let change = self.session.edit(operation)?;
        if change == SessionChange::Unchanged {
            return Ok(false);
        }
        self.after_change(change, window, cx);
        Ok(true)
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
    }

    pub fn is_read_only(&self) -> bool {
        self.session.read_only()
    }

    pub fn is_composing(&self) -> bool {
        self.session.composition().is_some()
    }

    pub fn is_empty_including_composition(&self) -> bool {
        self.session
            .composition()
            .is_none_or(|composition| composition.text.is_empty())
            && self.session.serialized().trim().is_empty()
    }

    pub fn revision(&self) -> u64 {
        self.session.revision()
    }

    pub fn selected_source_text(&self) -> String {
        self.session.selected_source_text()
    }

    pub fn selected_reference_source(&self) -> Option<String> {
        if self.is_composing() {
            return None;
        }
        self.session.selected_reference_source()
    }

    pub fn selected_display_text(&self) -> String {
        self.session.selected_display_text()
    }

    pub fn has_opaque_blocks(&self) -> bool {
        self.session.document().has_legacy_table()
            || self
                .session
                .document()
                .blocks
                .iter()
                .any(|block| matches!(block.content, BlockContent::Opaque(_)))
    }

    pub fn reference_bounds(&self, source: &str) -> Option<Bounds<Pixels>> {
        let occurrence = self.occurrence_for_source(source)?;
        self.occurrence_bounds(&occurrence)
    }

    pub fn reference_bounds_at_selection(&self) -> Option<Bounds<Pixels>> {
        let occurrence = self.selected_occurrence()?;
        self.occurrence_bounds(&occurrence)
    }

    pub fn caret_window_bounds(&self) -> Option<Bounds<Pixels>> {
        self.caret_rect()
    }

    pub fn tracked_caret_bounds(&self) -> ReferenceBounds {
        self.caret_bounds.clone()
    }

    pub fn active_reference_source(&self) -> Option<String> {
        self.active_reference
            .as_ref()
            .map(|active| active.source.clone())
    }

    pub fn track_reference(
        &mut self,
        source: &str,
        cx: &mut Context<Self>,
    ) -> Option<ReferenceBounds> {
        let mut occurrence = self
            .selected_occurrence()
            .filter(|candidate| candidate.source == source)
            .or_else(|| self.occurrence_for_source(source))?;
        if let Some((ordinal, matches)) = self.reference_extent(
            &occurrence.source,
            occurrence.block,
            occurrence.leaf,
            occurrence.occurrence,
        ) {
            occurrence.ordinal = ordinal;
            occurrence.matches = matches;
        }
        self.tracked_reference = Some(occurrence);
        self.reference_bounds.reset();
        cx.notify();
        Some(self.reference_bounds.clone())
    }

    pub fn clear_tracked_reference(&mut self, cx: &mut Context<Self>) {
        self.tracked_reference = None;
        self.reference_bounds.publish(None, cx);
    }

    fn occurrence_bounds(&self, occurrence: &TrackedReference) -> Option<Bounds<Pixels>> {
        let geometry = self
            .geometry
            .get(&leaf_key(occurrence.block, occurrence.leaf))?;
        let projection = self.session.projection(occurrence.block, occurrence.leaf)?;
        let reference = projection
            .references
            .iter()
            .filter(|reference| !reference.anchor && reference.raw == occurrence.source)
            .nth(occurrence.occurrence)?;
        let start = geometry.position_for_index(reference.coordinate.start);
        let end = geometry.position_for_index(reference.coordinate.end);
        let width = (end.x - start.x).max(px(1.));
        Some(Bounds::new(
            point(start.x, start.y),
            size(width, geometry.line_height()),
        ))
    }

    fn reference_extent(
        &self,
        source: &str,
        block: BlockId,
        leaf: u32,
        occurrence: usize,
    ) -> Option<(usize, usize)> {
        let mut ordinal = 0usize;
        let mut matches = 0usize;
        let mut target = None;
        for candidate_block in self.session.document().blocks() {
            for (index, _) in candidate_block.content.leaves().iter().enumerate() {
                let Ok(candidate_leaf) = u32::try_from(index) else {
                    continue;
                };
                let Some(projection) = self.session.projection(candidate_block.id, candidate_leaf)
                else {
                    continue;
                };
                for (local, _) in projection
                    .references
                    .iter()
                    .filter(|reference| !reference.anchor && reference.raw == source)
                    .enumerate()
                {
                    if candidate_block.id == block && candidate_leaf == leaf && local == occurrence
                    {
                        target = Some(ordinal);
                    }
                    ordinal += 1;
                    matches += 1;
                }
            }
        }
        target.map(|ordinal| (ordinal, matches))
    }

    fn locate_reference(
        &self,
        source: &str,
        ordinal: usize,
    ) -> Option<(BlockId, u32, usize, usize)> {
        let mut seen = 0usize;
        let mut target = None;
        for block in self.session.document().blocks() {
            for (index, _) in block.content.leaves().iter().enumerate() {
                let Ok(leaf) = u32::try_from(index) else {
                    continue;
                };
                let Some(projection) = self.session.projection(block.id, leaf) else {
                    continue;
                };
                for (occurrence, _) in projection
                    .references
                    .iter()
                    .filter(|reference| !reference.anchor && reference.raw == source)
                    .enumerate()
                {
                    if seen == ordinal {
                        target = Some((block.id, leaf, occurrence));
                    }
                    seen += 1;
                }
            }
        }
        target.map(|(block, leaf, occurrence)| (block, leaf, occurrence, seen))
    }

    fn recover_tracked_reference(&mut self) {
        let Some((source, ordinal, matches)) = self
            .tracked_reference
            .as_ref()
            .map(|tracked| (tracked.source.clone(), tracked.ordinal, tracked.matches))
        else {
            return;
        };
        let Some((block, leaf, occurrence, found_matches)) =
            self.locate_reference(&source, ordinal)
        else {
            return;
        };
        if found_matches != matches {
            return;
        }
        if let Some(tracked) = self.tracked_reference.as_mut() {
            tracked.block = block;
            tracked.leaf = leaf;
            tracked.occurrence = occurrence;
        }
    }

    fn update_tracked_reference_bounds(&mut self, clip: Bounds<Pixels>, cx: &mut App) {
        if self.tracked_reference.is_none() {
            return;
        }
        let mut bounds = self
            .tracked_reference
            .as_ref()
            .and_then(|tracked| self.occurrence_bounds(tracked));
        if bounds.is_none() {
            self.recover_tracked_reference();
            bounds = self
                .tracked_reference
                .as_ref()
                .and_then(|tracked| self.occurrence_bounds(tracked));
        }
        let bounds = bounds.filter(|bounds| {
            bounds.right() > clip.left()
                && bounds.left() < clip.right()
                && bounds.bottom() > clip.top()
                && bounds.top() < clip.bottom()
        });
        self.reference_bounds.publish(bounds, cx);
    }

    fn selected_occurrence(&self) -> Option<TrackedReference> {
        let (start, end) = self.session.document().ordered(&self.session.selection())?;
        if start.block != end.block || start.leaf != end.leaf {
            return None;
        }
        let projection = self.session.projection(start.block, start.leaf)?;
        let reference = if start.offset == end.offset {
            let active = self.active_reference_at(start);
            let mut fallback = None;
            let mut matched = None;
            for candidate in projection.references.iter().filter(|reference| {
                !reference.anchor
                    && start.offset >= reference.source.start
                    && start.offset <= reference.source.end
            }) {
                if active.is_some_and(|active| active.range == candidate.source) {
                    matched = Some(candidate);
                    break;
                }
                if fallback.is_none() {
                    fallback = Some(candidate);
                }
            }
            matched.or(fallback)
        } else {
            projection.references.iter().find(|reference| {
                !reference.anchor
                    && reference.source.start == start.offset
                    && reference.source.end == end.offset
            })
        }?;
        let occurrence = projection
            .references
            .iter()
            .filter(|candidate| !candidate.anchor && candidate.raw == reference.raw)
            .position(|candidate| candidate.coordinate == reference.coordinate)?;
        Some(TrackedReference {
            block: start.block,
            leaf: start.leaf,
            occurrence,
            ordinal: 0,
            matches: 0,
            source: reference.raw.clone(),
        })
    }

    fn occurrence_for_source(&self, source: &str) -> Option<TrackedReference> {
        for block in self.session.document().blocks() {
            for (index, _) in block.content.leaves().iter().enumerate() {
                let Ok(leaf) = u32::try_from(index) else {
                    continue;
                };
                let Some(projection) = self.session.projection(block.id, leaf) else {
                    continue;
                };
                let Some((occurrence, reference)) = projection
                    .references
                    .iter()
                    .filter(|reference| !reference.anchor && reference.raw == source)
                    .enumerate()
                    .next()
                else {
                    continue;
                };
                return Some(TrackedReference {
                    block: block.id,
                    leaf,
                    occurrence,
                    ordinal: 0,
                    matches: 0,
                    source: reference.raw.clone(),
                });
            }
        }
        None
    }

    fn active_reference_at(&self, position: Position) -> Option<&ActiveReference> {
        if self.session.source_mode() {
            return None;
        }
        self.active_reference.as_ref().filter(|active| {
            active.block == position.block
                && active.leaf == position.leaf
                && position.offset >= active.range.start
                && position.offset <= active.range.end
        })
    }

    fn reference_at_head(&self) -> Option<ActiveReference> {
        if self.session.source_mode() {
            return None;
        }
        let head = self.session.selection().head;
        let projection = self.session.projection(head.block, head.leaf)?;
        let reference = projection.references.iter().find(|reference| {
            !reference.anchor
                && head.offset >= reference.source.start
                && head.offset <= reference.source.end
        })?;
        Some(ActiveReference {
            block: head.block,
            leaf: head.leaf,
            range: reference.source.clone(),
            source: reference.raw.clone(),
        })
    }

    fn sync_active_reference(&mut self) {
        self.active_reference = self.reference_at_head();
        self.publish_active_chip();
    }

    fn publish_active_chip(&self) {
        let next = self.active_reference.as_ref().map(|active| ChipSelection {
            key: leaf_key(active.block, active.leaf),
            source_range: active.range.clone(),
        });
        if let Ok(mut current) = self.active_chip.lock()
            && *current != next
        {
            *current = next;
        }
    }

    fn caret_coordinate(&self) -> Option<(u64, usize)> {
        let head = self.session.selection().head;
        let projection = self.session.projection(head.block, head.leaf)?;
        let key = leaf_key(head.block, head.leaf);
        if let Some(composition) = self.session.composition()
            && composition.position.block == head.block
            && composition.position.leaf == head.leaf
        {
            let base = projection.coordinate_offset_for_source(composition.replaced.start);
            let offset = composition
                .selected
                .as_ref()
                .map_or(composition.text.len(), |selected| selected.end);
            return Some((key, base + offset));
        }
        Some((key, projection.coordinate_offset_for_source(head.offset)))
    }

    fn caret_rect(&self) -> Option<Bounds<Pixels>> {
        let (key, coordinate) = self.caret_coordinate()?;
        let geometry = self.geometry.get(&key)?;
        let origin = geometry.position_for_index(coordinate);
        Some(Bounds::new(origin, size(px(2.), geometry.caret_height())))
    }

    fn update_caret_bounds(&mut self, clip: Bounds<Pixels>, cx: &mut App) {
        let bounds = self.caret_rect().filter(|bounds| {
            bounds.right() > clip.left()
                && bounds.left() < clip.right()
                && bounds.bottom() > clip.top()
                && bounds.top() < clip.bottom()
        });
        self.caret_bounds.publish(bounds, cx);
    }

    pub fn focus_reference(
        &mut self,
        source: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.restore_reference_selection(source, true, window, cx)
    }

    pub fn focus_reference_without_reveal(
        &mut self,
        source: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.restore_reference_selection(source, false, window, cx)
    }

    fn restore_reference_selection(
        &mut self,
        source: &str,
        reveal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(selection) = self.tracked_selection(source) {
            self.focus_handle.focus(window, cx);
            let change = self.session.set_selection(selection);
            if change != SessionChange::Unchanged {
                window.notify_text_selection_changed(&self.focus_handle);
            }
            self.sync_active_reference();
            if reveal {
                self.scroll_to_caret();
            }
            cx.notify();
            return true;
        }
        if self.session.selected_reference_source().as_deref() == Some(source) {
            self.focus_handle.focus(window, cx);
            window.notify_text_selection_changed(&self.focus_handle);
            self.sync_active_reference();
            if reveal {
                self.scroll_to_caret();
            }
            cx.notify();
            return true;
        }
        if let Some(active) = self.active_reference.as_ref()
            && active.source == source
        {
            let selection = Selection {
                anchor: Position {
                    block: active.block,
                    leaf: active.leaf,
                    offset: active.range.start,
                },
                head: Position {
                    block: active.block,
                    leaf: active.leaf,
                    offset: active.range.end,
                },
            };
            self.focus_handle.focus(window, cx);
            let change = self.session.set_selection(selection);
            if change != SessionChange::Unchanged {
                window.notify_text_selection_changed(&self.focus_handle);
            }
            self.sync_active_reference();
            if reveal {
                self.scroll_to_caret();
            }
            cx.notify();
            return true;
        }
        let Some((anchor, head, _, _)) = self.reference_placement(source) else {
            return false;
        };
        self.focus_handle.focus(window, cx);
        let change = self.session.set_selection(Selection { anchor, head });
        if change != SessionChange::Unchanged {
            window.notify_text_selection_changed(&self.focus_handle);
        }
        self.sync_active_reference();
        if reveal {
            self.scroll_to_caret();
        }
        cx.notify();
        true
    }

    fn tracked_selection(&self, source: &str) -> Option<Selection> {
        let tracked = self
            .tracked_reference
            .as_ref()
            .filter(|tracked| tracked.source == source)?;
        let projection = self.session.projection(tracked.block, tracked.leaf)?;
        let reference = projection
            .references
            .iter()
            .filter(|reference| !reference.anchor && reference.raw == tracked.source)
            .nth(tracked.occurrence)?;
        Some(Selection {
            anchor: Position {
                block: tracked.block,
                leaf: tracked.leaf,
                offset: reference.source.start,
            },
            head: Position {
                block: tracked.block,
                leaf: tracked.leaf,
                offset: reference.source.end,
            },
        })
    }

    pub fn reveal_source_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut candidate = None;
        let mut fallback = None;
        for block in self.session.document().blocks() {
            if block.content.leaves().is_empty() {
                continue;
            }
            let Some(source) = block.source.as_ref() else {
                continue;
            };
            fallback = Some(block.id);
            if (source.start..=source.end).contains(&range.start) {
                candidate = Some(block.id);
                break;
            }
            if candidate.is_none() && source.start >= range.start {
                candidate = Some(block.id);
            }
        }
        let Some(block) = candidate.or(fallback) else {
            return false;
        };
        self.focus_handle.focus(window, cx);
        let change = self.session.set_selection(Selection::caret(Position {
            block,
            leaf: 0,
            offset: 0,
        }));
        if change != SessionChange::Unchanged {
            window.notify_text_selection_changed(&self.focus_handle);
        }
        self.sync_active_reference();
        self.scroll_to_caret();
        cx.notify();
        true
    }

    fn reference_placement(&self, source: &str) -> Option<(Position, Position, BlockId, u32)> {
        for block in self.session.document().blocks() {
            let leaves = block.content.leaves();
            for (index, _) in leaves.iter().enumerate() {
                let Ok(leaf) = u32::try_from(index) else {
                    continue;
                };
                let Some(projection) = self.session.projection(block.id, leaf) else {
                    continue;
                };
                if let Some(reference) = projection
                    .references
                    .iter()
                    .find(|reference| !reference.anchor && reference.raw == source)
                {
                    let anchor = Position {
                        block: block.id,
                        leaf,
                        offset: reference.source.start,
                    };
                    let head = Position {
                        block: block.id,
                        leaf,
                        offset: reference.source.end,
                    };
                    return Some((anchor, head, block.id, leaf));
                }
            }
        }
        None
    }

    pub fn execute(
        &mut self,
        command: EditorCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), EditError> {
        match command {
            EditorCommand::Undo => {
                let change = self.session.undo()?;
                self.after_change(change, window, cx);
                Ok(())
            }
            EditorCommand::Redo => {
                let change = self.session.redo()?;
                self.after_change(change, window, cx);
                Ok(())
            }
            EditorCommand::ToggleSourceMode => {
                self.toggle_source_mode(window, cx);
                Ok(())
            }
            EditorCommand::ToggleReferenceSource => {
                self.toggle_reference_source_at_caret(window, cx);
                Ok(())
            }
            EditorCommand::CopySource => {
                self.copy_source(cx);
                Ok(())
            }
            EditorCommand::Table(command) => {
                let operation = table_operation(command);
                let transaction = table::plan_table_operation(
                    self.session.document(),
                    &self.session.selection(),
                    operation,
                )?;
                let change = self.session.apply_planned(transaction)?;
                self.after_change(change, window, cx);
                Ok(())
            }
            command => {
                let operation = self.operation(command)?;
                let change = self.session.edit(operation)?;
                self.after_change(change, window, cx);
                Ok(())
            }
        }
    }

    pub fn insert_pasted_text(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), EditError> {
        if self.session.read_only() {
            return Ok(());
        }
        if self.caret_source().is_some_and(|source| source.in_code()) {
            return self.execute(EditorCommand::InsertText(text.to_owned()), window, cx);
        }
        match self.execute(EditorCommand::InsertMarkdown(text.to_owned()), window, cx) {
            Err(EditError::UnsupportedStructure) => {
                self.execute(EditorCommand::InsertText(text.to_owned()), window, cx)
            }
            result => result,
        }
    }

    pub fn find(
        &mut self,
        query: &str,
        case_sensitive: bool,
        forward: bool,
        cx: &mut Context<Self>,
    ) -> SearchSummary {
        let options = SearchOptions::new(query).case_sensitive(case_sensitive);
        self.find_with(&options, forward, cx)
    }

    pub fn find_in_source(
        &mut self,
        query: &str,
        case_sensitive: bool,
        forward: bool,
        cx: &mut Context<Self>,
    ) -> SearchSummary {
        let options = SearchOptions::new(query)
            .case_sensitive(case_sensitive)
            .mode(SearchMode::Source);
        self.find_with(&options, forward, cx)
    }

    pub fn find_with(
        &mut self,
        options: &SearchOptions,
        forward: bool,
        cx: &mut Context<Self>,
    ) -> SearchSummary {
        let query = SearchQuery {
            text: options.text.clone(),
            case_sensitive: options.case_sensitive,
            mode: options.mode,
        };
        let matches = self.session.search_matches(&query);
        if matches.is_empty() {
            self.search = Some((query, Vec::new(), 0));
            return SearchSummary::default();
        }
        let previous = match &self.search {
            Some((existing, _, index)) if existing == &query => Some(*index),
            _ => None,
        };
        let index = match previous {
            Some(previous) => {
                if forward {
                    (previous + 1) % matches.len()
                } else {
                    (previous + matches.len() - 1) % matches.len()
                }
            }
            None => {
                if forward {
                    0
                } else {
                    matches.len() - 1
                }
            }
        };
        let target = &matches[index];
        let selection = Selection {
            anchor: Position {
                block: target.block,
                leaf: target.leaf,
                offset: target.range.start,
            },
            head: Position {
                block: target.block,
                leaf: target.leaf,
                offset: target.range.end,
            },
        };
        let change = self.session.set_selection(selection);
        if change != SessionChange::Unchanged {
            self.sync_active_reference();
            self.scroll_to_caret();
            cx.notify();
        }
        let summary = SearchSummary {
            matches: matches.len(),
            current: Some(index),
            ..SearchSummary::default()
        };
        self.search = Some((query, matches, index));
        summary
    }

    pub fn replace_current(
        &mut self,
        query: &str,
        replacement: &str,
        case_sensitive: bool,
        cx: &mut Context<Self>,
    ) -> Result<SearchSummary, EditError> {
        let options = SearchOptions::new(query).case_sensitive(case_sensitive);
        self.replace_current_with(&options, replacement, cx)
    }

    pub fn replace_current_with(
        &mut self,
        options: &SearchOptions,
        replacement: &str,
        cx: &mut Context<Self>,
    ) -> Result<SearchSummary, EditError> {
        let summary = self.find_with(options, true, cx);
        let mut skipped = 0;
        let mut current = summary.current;
        let mut remaining = summary.matches;
        while let Some(index) = current {
            if remaining == 0 {
                break;
            }
            remaining -= 1;
            let Some((query, matches, _)) = self.search.clone() else {
                break;
            };
            let Some(target) = matches.get(index) else {
                break;
            };
            if self.session.is_protected_match(target) {
                skipped += 1;
                let next = self.find_with(options, true, cx);
                current = next.current;
                if next.matches == 0 {
                    break;
                }
                if next.current == Some(index) {
                    break;
                }
                continue;
            }
            let transaction =
                self.session
                    .plan_replace(&query, std::slice::from_ref(target), replacement)?;
            let Some(transaction) = transaction else {
                break;
            };
            let change = self.session.apply_planned(transaction)?;
            self.apply_windowless(change, cx);
            self.search = None;
            let mut result = self.find_with(options, true, cx);
            result.replaced = 1;
            result.skipped = skipped;
            return Ok(result);
        }
        Ok(SearchSummary {
            matches: summary.matches,
            current: None,
            replaced: 0,
            skipped,
        })
    }

    pub fn replace_current_in_source(
        &mut self,
        query: &str,
        replacement: &str,
        case_sensitive: bool,
        cx: &mut Context<Self>,
    ) -> Result<SearchSummary, EditError> {
        let options = SearchOptions::new(query)
            .case_sensitive(case_sensitive)
            .mode(SearchMode::Source);
        self.replace_current_with(&options, replacement, cx)
    }

    pub fn replace_all_in_source(
        &mut self,
        query: &str,
        replacement: &str,
        case_sensitive: bool,
        cx: &mut Context<Self>,
    ) -> Result<SearchSummary, EditError> {
        let options = SearchOptions::new(query)
            .case_sensitive(case_sensitive)
            .mode(SearchMode::Source);
        self.replace_all_with(&options, replacement, cx)
    }

    pub fn replace_all(
        &mut self,
        query: &str,
        replacement: &str,
        case_sensitive: bool,
        cx: &mut Context<Self>,
    ) -> Result<SearchSummary, EditError> {
        let options = SearchOptions::new(query).case_sensitive(case_sensitive);
        self.replace_all_with(&options, replacement, cx)
    }

    pub fn replace_all_with(
        &mut self,
        options: &SearchOptions,
        replacement: &str,
        cx: &mut Context<Self>,
    ) -> Result<SearchSummary, EditError> {
        let query = SearchQuery {
            text: options.text.clone(),
            case_sensitive: options.case_sensitive,
            mode: options.mode,
        };
        let matches = self.session.search_matches(&query);
        let skipped = matches
            .iter()
            .filter(|candidate| self.session.is_protected_match(candidate))
            .count();
        let Some(transaction) = self.session.plan_replace(&query, &matches, replacement)? else {
            self.search = None;
            return Ok(SearchSummary {
                matches: matches.len(),
                current: None,
                replaced: 0,
                skipped,
            });
        };
        let kept = matches.len() - skipped;
        let change = self.session.apply_planned(transaction)?;
        self.apply_windowless(change, cx);
        self.search = None;
        Ok(SearchSummary {
            matches: matches.len(),
            current: None,
            replaced: kept,
            skipped,
        })
    }

    fn copy_source(&mut self, cx: &mut Context<Self>) -> bool {
        let source = self.session.selected_source_text();
        if source.is_empty() {
            return true;
        }
        let item = self.clipboard_item(&source, &source);
        cx.write_to_clipboard(item);
        true
    }

    fn clipboard_item(&self, plain: &str, source: &str) -> ClipboardItem {
        let payload = ReferenceClipboardPayload {
            format: REFERENCE_CLIPBOARD_FORMAT.to_string(),
            version: 1,
            source: source.to_string(),
            project_id: self.session.project_id().map(str::to_string),
        };
        match serde_json::to_string(&payload) {
            Ok(metadata) => ClipboardItem::new_string_with_metadata(plain.to_string(), metadata),
            Err(error) => {
                tracing::debug!(error = %error, "rich text clipboard metadata unavailable");
                ClipboardItem::new_string(plain.to_string())
            }
        }
    }

    pub fn provide_image(&mut self, source: &str, image: Arc<Image>, cx: &mut Context<Self>) {
        self.images.insert(source.to_string(), image);
        cx.notify();
    }

    pub(crate) fn session(&self) -> &EditSession {
        &self.session
    }

    pub(crate) fn session_mut(&mut self) -> &mut EditSession {
        &mut self.session
    }

    pub(crate) fn leaf_geometry(&self, key: u64) -> Option<&LeafGeometry> {
        self.geometry.get(&key)
    }

    pub(crate) fn after_change(
        &mut self,
        change: SessionChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(&change, SessionChange::Content(_)) {
            self.active_reference = None;
            self.publish_active_chip();
            self.captured_range = None;
        }
        let handled = self.rebuild_change(&change, cx);
        if !handled {
            return;
        }
        match &change {
            SessionChange::Content(_) => {
                cx.emit(EditorEvent::Changed);
                window.notify_text_input_changed(&self.focus_handle);
            }
            SessionChange::Selection => {
                self.sync_active_reference();
                window.notify_text_selection_changed(&self.focus_handle);
            }
            SessionChange::Projection => {
                self.sync_active_reference();
                window.notify_text_input_changed(&self.focus_handle);
                window.notify_text_selection_changed(&self.focus_handle);
            }
            SessionChange::Display(_) | SessionChange::Unchanged => {}
        }
        self.scroll_to_caret();
        cx.notify();
    }

    fn apply_windowless(&mut self, change: SessionChange, cx: &mut Context<Self>) {
        if matches!(&change, SessionChange::Content(_)) {
            self.active_reference = None;
            self.publish_active_chip();
            self.captured_range = None;
        }
        let handled = self.rebuild_change(&change, cx);
        if !handled {
            return;
        }
        match &change {
            SessionChange::Content(_) => cx.emit(EditorEvent::Changed),
            SessionChange::Selection | SessionChange::Projection => {
                self.sync_active_reference();
            }
            SessionChange::Display(_) | SessionChange::Unchanged => {}
        }
        self.scroll_to_caret();
        cx.notify();
    }

    fn rebuild_change(&mut self, change: &SessionChange, cx: &App) -> bool {
        match change {
            SessionChange::Content(splices) => {
                let theme = app_theme(cx);
                rebuild_rendered_blocks(
                    Rc::make_mut(&mut self.rendered),
                    &self.session,
                    splices,
                    &theme,
                );
                for splice in splices {
                    self.list_state
                        .splice(splice.at..splice.at + splice.removed, splice.inserted);
                }
                true
            }
            SessionChange::Display(block) => {
                let theme = app_theme(cx);
                let rendered = Rc::make_mut(&mut self.rendered);
                rebuild_rendered_block(rendered.as_mut_slice(), &self.session, *block, &theme);
                true
            }
            SessionChange::Projection => {
                self.refresh_rendered(cx);
                true
            }
            SessionChange::Selection => true,
            SessionChange::Unchanged => false,
        }
    }

    fn refresh_rendered(&mut self, cx: &App) {
        let theme = app_theme(cx);
        self.rendered = Rc::new(build_rendered(&self.session, &theme));
    }

    fn requested_image_sources(&mut self) -> Vec<String> {
        let mut sources = Vec::new();
        for block in &self.session.document().blocks {
            for leaf in block.content.leaves() {
                for atom in &leaf.atoms {
                    if self.requested_images.insert(atom.src.clone()) {
                        sources.push(atom.src.clone());
                    }
                }
            }
        }
        sources
    }

    fn scroll_to_caret(&mut self) {
        if let Some(index) = self
            .session
            .document()
            .index_of(self.session.selection().head.block)
        {
            self.list_state.scroll_to_reveal_item(index);
        }
        self.caret_scroll_pending = self.caret_scroll.is_some();
    }

    fn reveal_caret_in_scroll(&mut self, cx: &mut Context<Self>) {
        if !self.caret_scroll_pending {
            return;
        }
        let Some(handle) = self.caret_scroll.clone() else {
            self.caret_scroll_pending = false;
            return;
        };
        let Some(caret) = self.caret_rect() else {
            return;
        };
        let viewport = handle.bounds();
        if viewport.size.height <= Pixels::ZERO {
            return;
        }
        self.caret_scroll_pending = false;
        let offset = handle.offset();
        let painted_top = caret.top() - viewport.top();
        let painted_bottom = caret.bottom() - viewport.top();
        let target = if painted_top < Pixels::ZERO {
            offset.y - painted_top
        } else if painted_bottom > viewport.size.height {
            offset.y + viewport.size.height - painted_bottom
        } else {
            return;
        };
        let max_offset = handle.max_offset().y;
        let target = point(offset.x, target.min(Pixels::ZERO).max(-max_offset));
        if target != offset {
            handle.set_offset(target);
            cx.notify();
        }
    }

    fn operation(&self, command: EditorCommand) -> Result<EditOperation, EditError> {
        Ok(match command {
            EditorCommand::ToggleMark(mark) => EditOperation::ToggleMark(mark_of(mark)),
            EditorCommand::SetBlockType(style) => {
                EditOperation::SetBlockType(block_type_of(style)?)
            }
            EditorCommand::ToggleQuote => EditOperation::ToggleQuote,
            EditorCommand::ToggleList(style) => EditOperation::ToggleList(list_type_of(style)),
            EditorCommand::SetAlignment(alignment) => {
                EditOperation::SetAlign(alignment.map(align_of))
            }
            EditorCommand::ToggleTask => EditOperation::ToggleTask {
                block: self.session.selection().head.block,
                leaf: self.session.selection().head.leaf,
            },
            EditorCommand::InsertText(text) => EditOperation::InsertText(text),
            EditorCommand::InsertMarkdown(text) => {
                EditOperation::InsertFragment(crate::parse::parse_fragment(&text)?)
            }
            EditorCommand::InsertImage { source, alt } => {
                EditOperation::InsertFragment(vec![BlockContent::Paragraph(Leaf {
                    text: OBJECT_REPLACEMENT.to_string(),
                    atoms: vec![Atom {
                        src: source,
                        alt,
                        title: None,
                        width: None,
                        height: None,
                    }],
                    ..Leaf::default()
                })])
            }
            EditorCommand::InsertTable { rows, columns } => {
                EditOperation::InsertFragment(vec![BlockContent::Table(empty_table(
                    rows, columns,
                )?)])
            }
            EditorCommand::Undo
            | EditorCommand::Redo
            | EditorCommand::ToggleSourceMode
            | EditorCommand::ToggleReferenceSource
            | EditorCommand::CopySource
            | EditorCommand::Table(_) => {
                return Err(EditError::InvalidEdit);
            }
        })
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session.composition().is_some() {
            return;
        }
        if self.handle_key(event, window, cx) {
            cx.stop_propagation();
        }
    }

    fn handle_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let modifiers = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        let secondary = modifiers.secondary(cx);
        let shift = modifiers.shift;
        let alt = modifiers.alt;
        let is_mac = cx.platform_info().is_mac();
        if secondary && !alt {
            if shift {
                match key {
                    "z" => return self.redo(window, cx),
                    "s" => return self.apply(EditOperation::ToggleMark(Mark::Strike), window, cx),
                    "h" => {
                        return self.apply(EditOperation::ToggleMark(Mark::Highlight), window, cx);
                    }
                    "7" => {
                        return self.apply(
                            EditOperation::ToggleList(ListType::Ordered),
                            window,
                            cx,
                        );
                    }
                    "8" => {
                        return self.apply(EditOperation::ToggleList(ListType::Bullet), window, cx);
                    }
                    "9" => {
                        return self.apply(EditOperation::ToggleList(ListType::Task), window, cx);
                    }
                    "b" => return self.apply(EditOperation::ToggleQuote, window, cx),
                    "l" => return self.align(Some(Align::Left), window, cx),
                    "e" => return self.align(Some(Align::Center), window, cx),
                    "r" => return self.align(Some(Align::Right), window, cx),
                    "j" => return self.align(Some(Align::Justify), window, cx),
                    _ => {}
                }
            } else {
                match key {
                    "a" => return self.select_all(window, cx),
                    "c" => return self.copy(cx),
                    "x" => return self.cut(window, cx),
                    "v" => return self.paste(cx),
                    "z" => return self.undo(window, cx),
                    "y" => return self.redo(window, cx),
                    "b" => return self.apply(EditOperation::ToggleMark(Mark::Bold), window, cx),
                    "i" => return self.apply(EditOperation::ToggleMark(Mark::Italic), window, cx),
                    "u" => {
                        return self.apply(EditOperation::ToggleMark(Mark::Underline), window, cx);
                    }
                    "e" => return self.apply(EditOperation::ToggleMark(Mark::Code), window, cx),
                    "." => {
                        return self.apply(
                            EditOperation::ToggleMark(Mark::Superscript),
                            window,
                            cx,
                        );
                    }
                    "," => {
                        return self.apply(EditOperation::ToggleMark(Mark::Subscript), window, cx);
                    }
                    _ => {}
                }
            }
        }
        if secondary && alt {
            match key {
                "i" => {
                    self.toggle_source_mode(window, cx);
                    return true;
                }
                "0" => {
                    return self.apply(
                        EditOperation::SetBlockType(BlockType::Paragraph),
                        window,
                        cx,
                    );
                }
                "1" | "2" | "3" | "4" | "5" | "6" => {
                    let level = key.parse::<u8>().unwrap_or(1);
                    return self.apply(
                        EditOperation::SetBlockType(BlockType::Heading(level)),
                        window,
                        cx,
                    );
                }
                "c" => {
                    return self.apply(
                        EditOperation::SetBlockType(BlockType::CodeBlock),
                        window,
                        cx,
                    );
                }
                _ => {}
            }
        }
        match key {
            "left" | "right" | "up" | "down" => {
                let direction = if matches!(key, "left" | "up") {
                    Direction::Backward
                } else {
                    Direction::Forward
                };
                if matches!(key, "up" | "down") {
                    let document_end = if is_mac { secondary } else { modifiers.control };
                    if document_end {
                        let head = move_position(
                            self.session.document(),
                            self.session.selection().head,
                            direction,
                            Granularity::Document,
                        );
                        self.set_head(head, shift, window, cx);
                    } else {
                        self.move_vertical(direction, shift, window, cx);
                    }
                    return true;
                }
                let word = if is_mac { alt } else { modifiers.control };
                let granularity = if word {
                    Granularity::Word
                } else {
                    Granularity::Grapheme
                };
                let head = match self
                    .session
                    .atomic_position(self.session.selection().head, direction)
                {
                    Some(position) => position,
                    None => move_position(
                        self.session.document(),
                        self.session.selection().head,
                        direction,
                        granularity,
                    ),
                };
                self.set_head(head, shift, window, cx);
                true
            }
            "home" | "end" => {
                let document_end = if is_mac {
                    secondary && matches!(key, "home" | "end")
                } else {
                    modifiers.control
                };
                let granularity = if document_end {
                    Granularity::Document
                } else {
                    Granularity::Leaf
                };
                let direction = if key == "home" {
                    Direction::Backward
                } else {
                    Direction::Forward
                };
                let head = move_position(
                    self.session.document(),
                    self.session.selection().head,
                    direction,
                    granularity,
                );
                self.set_head(head, shift, window, cx);
                true
            }
            "backspace" | "delete" => {
                let word = if is_mac { alt } else { modifiers.control };
                let granularity = if word {
                    Granularity::Word
                } else {
                    Granularity::Grapheme
                };
                let direction = if key == "backspace" {
                    Direction::Backward
                } else {
                    Direction::Forward
                };
                self.apply(EditOperation::Delete(direction, granularity), window, cx)
            }
            "enter" => {
                if !shift
                    && !secondary
                    && let Some(source) = self.session.selected_reference_source()
                {
                    cx.emit(EditorEvent::ReferenceActivated(source));
                    return true;
                }
                let operation = if shift || secondary {
                    EditOperation::InsertHardBreak
                } else {
                    EditOperation::SplitBlock
                };
                self.apply(operation, window, cx)
            }
            "tab" => {
                let target =
                    table::tab_target(self.session.document(), &self.session.selection(), !shift);
                match target {
                    Some(table::TabTarget::Move(position)) => {
                        let change = self.session.set_selection(Selection::caret(position));
                        self.after_change(change, window, cx);
                        true
                    }
                    Some(table::TabTarget::Plan(transaction)) => {
                        match self.session.apply_planned(transaction) {
                            Ok(change) => {
                                self.after_change(change, window, cx);
                                true
                            }
                            Err(error) => {
                                tracing::debug!(error = %error, "rich text edit failed");
                                true
                            }
                        }
                    }
                    None => false,
                }
            }
            _ => false,
        }
    }

    fn apply(
        &mut self,
        operation: EditOperation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.session.edit(operation) {
            Ok(change) => {
                self.after_change(change, window, cx);
                true
            }
            Err(error) => {
                tracing::debug!(error = %error, "rich text edit failed");
                true
            }
        }
    }

    fn align(&mut self, align: Option<Align>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.apply(EditOperation::SetAlign(align), window, cx)
    }

    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match self.session.undo() {
            Ok(change) => {
                self.after_change(change, window, cx);
                true
            }
            Err(error) => {
                tracing::debug!(error = %error, "rich text edit failed");
                true
            }
        }
    }

    fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match self.session.redo() {
            Ok(change) => {
                self.after_change(change, window, cx);
                true
            }
            Err(error) => {
                tracing::debug!(error = %error, "rich text edit failed");
                true
            }
        }
    }

    fn select_all(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let document = self.session.document();
        let (Some(anchor), Some(head)) = (document.first_position(), document.last_position())
        else {
            return true;
        };
        let change = self.session.set_selection(Selection { anchor, head });
        self.after_change(change, window, cx);
        true
    }

    fn copy(&mut self, cx: &mut Context<Self>) -> bool {
        let document = self.session.document();
        let selection = self.session.selection();
        let (source, display) = match table::cell_selection(document, &selection) {
            Some((block, leaves)) => {
                let mut source_parts = Vec::new();
                let mut display_parts = Vec::new();
                for leaf in leaves {
                    let Some(target) = document.leaf(Position {
                        block,
                        leaf,
                        offset: 0,
                    }) else {
                        continue;
                    };
                    source_parts.push(
                        target
                            .text
                            .chars()
                            .filter(|character| *character != OBJECT_REPLACEMENT)
                            .collect::<String>(),
                    );
                    if let Some(text) = self.session.display_text(block, leaf) {
                        display_parts.push(
                            text.chars()
                                .filter(|character| *character != OBJECT_REPLACEMENT)
                                .collect::<String>(),
                        );
                    }
                }
                (source_parts.join("\n"), display_parts.join("\n"))
            }
            None => (
                self.session.selected_source_text(),
                self.session.selected_display_text(),
            ),
        };
        if !source.is_empty() {
            let plain = if self.session.source_mode() {
                source.clone()
            } else {
                display
            };
            let item = self.clipboard_item(&plain, &source);
            cx.write_to_clipboard(item);
        }
        true
    }

    fn cut(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.copy(cx);
        if !self.session.read_only() && !self.session.selection().is_collapsed() {
            let cells = table::cell_selection(self.session.document(), &self.session.selection());
            match cells {
                Some((block, leaves)) => {
                    if let Err(error) = self.clear_table_cells(block, &leaves, window, cx) {
                        tracing::debug!(error = %error, "rich text edit failed");
                    }
                }
                None => {
                    self.apply(
                        EditOperation::Delete(Direction::Backward, Granularity::Grapheme),
                        window,
                        cx,
                    );
                }
            }
        }
        true
    }

    fn clear_table_cells(
        &mut self,
        block: BlockId,
        leaves: &[u32],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), EditError> {
        let document = self.session.document();
        let index = document.index_of(block).ok_or(EditError::InvalidEdit)?;
        let removed = document
            .block(block)
            .cloned()
            .ok_or(EditError::InvalidEdit)?;
        let mut content = removed.content.clone();
        for leaf_index in leaves {
            if let Some(leaf) = content.leaf_mut(*leaf_index) {
                leaf.text.clear();
                leaf.marks.clear();
                leaf.atoms.clear();
            }
        }
        let inserted = removed.with_content(content);
        let caret = Position {
            block,
            leaf: leaves.iter().copied().min().unwrap_or(0),
            offset: 0,
        };
        let transaction = Transaction {
            at: index,
            removed: vec![removed],
            inserted: vec![inserted],
            selection_before: self.session.selection(),
            selection_after: Selection::caret(caret),
        };
        let change = self.session.apply_planned(transaction)?;
        self.after_change(change, window, cx);
        Ok(())
    }

    fn paste(&mut self, cx: &mut Context<Self>) -> bool {
        if self.session.read_only() {
            return true;
        }
        let Some(item) = cx.read_from_clipboard() else {
            return true;
        };
        let mut text = String::new();
        let mut source = None;
        let mut paths = Vec::new();
        for entry in item.entries {
            match entry {
                ClipboardEntry::String(value) => {
                    text.push_str(&value.text);
                    if source.is_none()
                        && let Some(metadata) = value.metadata
                        && let Ok(payload) =
                            serde_json::from_str::<ReferenceClipboardPayload>(&metadata)
                        && payload.format == REFERENCE_CLIPBOARD_FORMAT
                        && payload.version == 1
                        && self.same_project(payload.project_id.as_deref())
                    {
                        source = Some(payload.source);
                    }
                }
                ClipboardEntry::ExternalPaths(value) => paths.extend(value.0),
                ClipboardEntry::Image(_) => {}
            }
        }
        let text = source
            .filter(|text| !text.is_empty())
            .or((!text.is_empty()).then_some(text));
        let kind = match (text.is_some(), paths.is_empty()) {
            (true, false) => "mixed",
            (false, false) => "files",
            (_, true) => "text",
        };
        tracing::debug!(
            kind,
            bytes = text.as_ref().map_or(0, |text| text.len()),
            paths = paths.len(),
            "rich text paste"
        );
        cx.emit(EditorEvent::PasteRequested { text, paths });
        true
    }

    fn same_project(&self, project_id: Option<&str>) -> bool {
        match (project_id, self.session.project_id()) {
            (Some(origin), Some(current)) => origin == current,
            _ => true,
        }
    }

    fn accept_drop(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        if self.session.read_only() {
            return;
        }
        if let Some(position) = self.drop_position.take() {
            self.select_at(position, false, 1, window, cx);
        }
        let paths: Vec<PathBuf> = paths.paths().to_vec();
        tracing::debug!(
            kind = "files",
            bytes = 0,
            paths = paths.len(),
            "rich text paste"
        );
        cx.emit(EditorEvent::PasteRequested { text: None, paths });
    }

    fn record_drop_position(&mut self, position: Point<Pixels>) {
        self.drop_position = Some(position);
    }

    fn toggle_task(
        &mut self,
        block: BlockId,
        leaf: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session.read_only() {
            return;
        }
        match self.session.edit(EditOperation::ToggleTask { block, leaf }) {
            Ok(change) => self.after_change(change, window, cx),
            Err(error) => tracing::debug!(error = %error, "rich text edit failed"),
        }
    }

    fn activate_link(&mut self, href: &str, cx: &mut Context<Self>) {
        let kind = if href.starts_with('#') {
            "anchor"
        } else if href.starts_with("http://")
            || href.starts_with("https://")
            || href.starts_with("mailto:")
        {
            "external"
        } else {
            "relative"
        };
        tracing::debug!(kind, "rich text link activated");
        cx.emit(EditorEvent::LinkActivated(href.to_string()));
    }

    fn set_head(
        &mut self,
        head: Position,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selection = if extend {
            Selection {
                anchor: self.session.selection().anchor,
                head,
            }
        } else {
            Selection::caret(head)
        };
        let change = self.session.set_selection(selection);
        self.after_change(change, window, cx);
    }

    fn move_vertical(
        &mut self,
        direction: Direction,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let head = self.session.selection().head;
        if let Some(target) = self.vertical_target(head, direction) {
            self.set_head(target, extend, window, cx);
        } else {
            let target = move_position(self.session.document(), head, direction, Granularity::Leaf);
            self.set_head(target, extend, window, cx);
        }
    }

    fn vertical_target(&self, head: Position, direction: Direction) -> Option<Position> {
        let key = leaf_key(head.block, head.leaf);
        let geometry = self.geometry.get(&key)?;
        let projection = self.session.projection(head.block, head.leaf)?;
        let head_coordinate = projection.coordinate_offset_for_source(head.offset);
        let origin = geometry.position_for_index(head_coordinate);
        let line_height = geometry.line_height();
        let target_y = match direction {
            Direction::Backward => origin.y - line_height,
            Direction::Forward => origin.y + line_height,
        };
        let mut best: Option<(u64, Pixels)> = None;
        for (key, candidate) in &self.geometry {
            let bounds = candidate.bounds();
            let distance = if target_y < bounds.top() {
                bounds.top() - target_y
            } else if target_y > bounds.bottom() {
                target_y - bounds.bottom()
            } else {
                px(0.)
            };
            if best.as_ref().is_none_or(|(_, best)| distance < *best) {
                best = Some((*key, distance));
            }
        }
        let (key, _) = best?;
        let candidate = self.geometry.get(&key)?;
        let bounds = candidate.bounds();
        let y = target_y.clamp(bounds.top(), (bounds.bottom() - px(0.5)).max(bounds.top()));
        let coordinate = candidate.index_for_position(point(origin.x, y));
        let block = BlockId(key >> 20);
        let leaf = (key & 0x000F_FFFF) as u32;
        let offset = self
            .session
            .projection(block, leaf)
            .map(|projection| projection.source_offset_for_coordinate(coordinate))
            .unwrap_or(coordinate);
        Some(Position {
            block,
            leaf,
            offset,
        })
    }

    fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        let composing = self.is_composing();
        self.focus_handle.focus(window, cx);
        self.dragging = true;
        self.select_at(
            event.position,
            event.modifiers.shift,
            event.click_count,
            window,
            cx,
        );
        if event.click_count == 1
            && !composing
            && let Some(position) = self.position_for_point(event.position)
            && let Some(projection) = self.session.projection(position.block, position.leaf)
            && let Some(geometry) = self.geometry.get(&leaf_key(position.block, position.leaf))
            && let Some(range) = geometry.atom_at(event.position)
            && let Some(reference) = projection.reference_at_coordinate(range.start)
        {
            self.active_reference = Some(ActiveReference {
                block: position.block,
                leaf: position.leaf,
                range: reference.source.clone(),
                source: reference.raw.clone(),
            });
            self.publish_active_chip();
            let event = if event.modifiers.secondary(cx) {
                EditorEvent::ReferenceJumpRequested(reference.raw.clone())
            } else {
                EditorEvent::ReferenceActivated(reference.raw.clone())
            };
            cx.emit(event);
        }
    }

    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dragging && event.pressed_button == Some(MouseButton::Left) {
            self.select_at(event.position, true, 1, window, cx);
        }
    }

    fn handle_mouse_up(
        &mut self,
        _event: &MouseUpEvent,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        self.dragging = false;
    }

    fn select_at(
        &mut self,
        point: Point<Pixels>,
        extend: bool,
        click_count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(position) = self.position_for_point(point) else {
            return;
        };
        let selection = if click_count >= 3 {
            let len = self
                .session
                .document()
                .leaf(position)
                .map(|leaf| leaf.len())
                .unwrap_or(0);
            Selection {
                anchor: Position {
                    offset: 0,
                    ..position
                },
                head: Position {
                    offset: len,
                    ..position
                },
            }
        } else if click_count == 2 {
            word_selection(self.session.document(), position)
        } else if extend {
            Selection {
                anchor: self.session.selection().anchor,
                head: position,
            }
        } else {
            Selection::caret(position)
        };
        let change = self.session.set_selection(selection);
        self.after_change(change, window, cx);
    }

    fn position_for_point(&self, point: Point<Pixels>) -> Option<Position> {
        let mut best: Option<(u64, Pixels)> = None;
        for (key, geometry) in &self.geometry {
            let bounds = geometry.bounds();
            if bounds.contains(&point) {
                let block = BlockId(key >> 20);
                let leaf = (key & 0x000F_FFFF) as u32;
                let coordinate = geometry.index_for_position(point);
                let offset = self
                    .session
                    .projection(block, leaf)
                    .map(|projection| projection.source_offset_for_coordinate(coordinate))
                    .unwrap_or(coordinate);
                return Some(Position {
                    block,
                    leaf,
                    offset,
                });
            }
            let distance = if point.y < bounds.top() {
                bounds.top() - point.y
            } else if point.y > bounds.bottom() {
                point.y - bounds.bottom()
            } else {
                px(0.)
            };
            if best.as_ref().is_none_or(|(_, best)| distance < *best) {
                best = Some((*key, distance));
            }
        }
        let (key, _) = best?;
        let geometry = self.geometry.get(&key)?;
        let block = BlockId(key >> 20);
        let leaf = (key & 0x000F_FFFF) as u32;
        let coordinate = geometry.index_for_position(point);
        let offset = self
            .session
            .projection(block, leaf)
            .map(|projection| projection.source_offset_for_coordinate(coordinate))
            .unwrap_or(coordinate);
        Some(Position {
            block,
            leaf,
            offset,
        })
    }

    fn selection_decorations(
        &self,
        color: Hsla,
    ) -> HashMap<u64, Vec<(std::ops::Range<usize>, Hsla)>> {
        selection_decorations(self.session(), &self.session.selection(), color)
    }

    fn caret_bounds(&self, color: Hsla) -> Option<(Bounds<Pixels>, Hsla)> {
        Some((self.caret_rect()?, color))
    }

    fn render_context(&self, cx: &mut Context<Self>) -> (RenderContext, AppTheme) {
        let theme = app_theme(cx);
        let kit_theme = KitTheme::global(cx);
        let style = gpui_kit::base::text::TextViewStyle::from_theme(&kit_theme)
            .with_foreground(theme.colors.text.primary)
            .with_muted_foreground(theme.colors.text.muted)
            .with_link(theme.colors.accent.text)
            .with_selection(theme.colors.state.selected)
            .with_code_background(theme.colors.surface.sunken)
            .with_border(theme.colors.border.default);
        let style = match self.paragraph_gap {
            Some(gap) => style.with_paragraph_gap(gap),
            None => style,
        };
        let style = style.with_dark(matches!(theme.mode, ResolvedMode::Dark));
        let images = self.images.clone();
        let weak = cx.entity().downgrade();
        let context = RenderContext::new(style)
            .with_body_font_size(theme.style.font.size_md)
            .with_markdown_extensions(Arc::new(
                MarkdownExtensions::default()
                    .plugin(ReferenceChipPlugin {
                        active: self.active_chip.clone(),
                    })
                    .plugin(HeadingAnchorPlugin),
            ))
            .with_image_source(move |uri: &gpui_kit::SharedUri| {
                let source = uri.to_string();
                match images.get(&source) {
                    Some(image) => ImageSource::Image(image.clone()),
                    None => ImageSource::Custom(Arc::new(|_, _| None)),
                }
            })
            .on_link_click(move |href, event, _window, cx| {
                let secondary = event.modifiers().secondary(cx);
                let read_only = match weak.read_with(cx, |editor, _| editor.session.read_only()) {
                    Ok(read_only) => read_only,
                    Err(error) => {
                        tracing::trace!(error = %error, "rich text link ignored");
                        return;
                    }
                };
                if !read_only && !secondary {
                    return;
                }
                if let Err(error) = weak.update(cx, |editor, cx| {
                    editor.activate_link(href.as_ref(), cx);
                }) {
                    tracing::trace!(error = %error, "rich text link ignored");
                }
            });
        (context, theme)
    }
}

impl EventEmitter<EditorEvent> for RichTextEditor {}

impl Focusable for RichTextEditor {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

fn render_block(
    block: &RenderedBlock,
    render_context: &RenderContext,
    theme: &AppTheme,
    editor: &gpui_kit::WeakEntity<RichTextEditor>,
    table_selection: &Option<(BlockId, Vec<u32>)>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    match block {
        RenderedBlock::Kit { id, node, flow } => {
            node.render_with_id(("rich-text-block", id.0), *flow, render_context, window, cx)
        }
        RenderedBlock::Table {
            id,
            grid,
            paragraphs,
        } => {
            let leaves: &[u32] = match table_selection {
                Some((block, leaves)) if block == id => leaves,
                _ => &[],
            };
            table_view::render_table(grid, paragraphs, *id, leaves, render_context, window, cx)
        }
        RenderedBlock::TaskList { id, items } => {
            render_task_list(*id, items, render_context, theme, editor, window, cx)
        }
    }
}

impl Render for RichTextEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sources = self.requested_image_sources();
        if !sources.is_empty() {
            tracing::debug!(count = sources.len(), "rich text images requested");
            for source in sources {
                cx.defer_in(window, move |_editor, _window, cx| {
                    cx.emit(EditorEvent::ImageRequested(source));
                });
            }
        }
        let (render_context, theme) = self.render_context(cx);
        let selected_cells =
            table::cell_selection(self.session.document(), &self.session.selection());
        let weak = cx.entity().downgrade();
        let drag_weak = weak.clone();
        let drop_weak = weak.clone();
        let rendered = self.rendered.clone();
        let selected_cells = Rc::new(selected_cells);
        let table_selection = selected_cells.clone();
        let content = if self.content_sized {
            let mut column = div().w_full().flex().flex_col();
            for block in rendered.iter() {
                column = column.child(render_block(
                    block,
                    &render_context,
                    &theme,
                    &weak,
                    table_selection.as_ref(),
                    window,
                    cx,
                ));
            }
            column.into_any_element()
        } else {
            let listed = rendered.clone();
            let list_context = render_context.clone();
            let list_theme = theme.clone();
            let list_weak = weak.clone();
            let list_selection = table_selection.clone();
            list(self.list_state.clone(), move |index, window, cx| {
                let Some(block) = listed.get(index) else {
                    return div().into_any_element();
                };
                render_block(
                    block,
                    &list_context,
                    &list_theme,
                    &list_weak,
                    &list_selection,
                    window,
                    cx,
                )
            })
            .size_full()
            .into_any_element()
        };
        div()
            .id("rich-text-editor")
            .key_context("RichTextEditor")
            .track_focus(&self.focus_handle)
            .role(Role::MultilineTextInput)
            .aria_label("Rich text editor")
            .w_full()
            .when(!self.content_sized, |editor| editor.size_full())
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
            .on_mouse_move(cx.listener(Self::handle_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::handle_mouse_up))
            .on_drag_move::<ExternalPaths>(move |event, _window, cx| {
                if let Err(error) = drag_weak.update(cx, |editor, _| {
                    editor.record_drop_position(event.event.position);
                }) {
                    tracing::trace!(error = %error, "rich text drop ignored");
                }
            })
            .on_drop::<ExternalPaths>(move |paths, window, cx| {
                if let Err(error) = drop_weak.update(cx, |editor, cx| {
                    editor.accept_drop(paths, window, cx);
                }) {
                    tracing::trace!(error = %error, "rich text drop ignored");
                }
            })
            .child(EditorElement {
                editor: cx.entity().clone(),
                content: Some(content.into_any_element()),
            })
            .test_support()
    }
}

struct EditorElement {
    editor: Entity<RichTextEditor>,
    content: Option<AnyElement>,
}

impl Element for EditorElement {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, AnyElement) {
        let mut content = self
            .content
            .take()
            .unwrap_or_else(|| div().into_any_element());
        let layout = content.request_layout(window, cx);
        (layout, content)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        content: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) {
        let decorations = self.editor.read_with(cx, |editor, app| {
            let theme = app_theme(app);
            editor.selection_decorations(theme.colors.state.selected)
        });
        let (_, geometry) = collect_leaf_geometry(decorations, || content.prepaint(window, cx));
        let clip = window.content_mask().bounds.intersect(&bounds);
        self.editor.update(cx, |editor, cx| {
            editor.geometry = geometry;
            editor.update_caret_bounds(clip, cx);
            editor.update_tracked_reference_bounds(clip, cx);
            editor.reveal_caret_in_scroll(cx);
        });
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        content: &mut AnyElement,
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        content.paint(window, cx);
        let (focus_handle, focused, read_only, caret) = self.editor.read_with(cx, |editor, app| {
            let theme = app_theme(app);
            let caret = if editor.focus_handle.is_focused(window) && !editor.session.read_only() {
                editor.caret_bounds(theme.colors.text.primary)
            } else {
                None
            };
            (
                editor.focus_handle.clone(),
                editor.focus_handle.is_focused(window),
                editor.session.read_only(),
                caret,
            )
        });
        if focused
            && !read_only
            && let Some((caret_bounds, color)) = caret
        {
            window.paint_quad(fill(caret_bounds, color));
        }
        window.handle_input(
            &focus_handle,
            gpui_kit::ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );
    }
}

fn selection_decorations(
    session: &EditSession,
    selection: &Selection,
    color: Hsla,
) -> HashMap<u64, Vec<(std::ops::Range<usize>, Hsla)>> {
    let document = session.document();
    let mut decorations: HashMap<u64, Vec<(std::ops::Range<usize>, Hsla)>> = HashMap::new();
    if let Some((block, leaves)) = table::cell_selection(document, selection) {
        for leaf in leaves {
            let len = session
                .projection(block, leaf)
                .map(|projection| projection.text.len())
                .unwrap_or(0);
            if len > 0 {
                decorations
                    .entry(leaf_key(block, leaf))
                    .or_default()
                    .push((0..len, color));
            }
        }
        return decorations;
    }
    for (block, leaf, range) in selection_ranges(document, selection) {
        let coordinate = session
            .projection(block, leaf)
            .map(|projection| projection.coordinate_range_for_source(&range))
            .unwrap_or(range);
        decorations
            .entry(leaf_key(block, leaf))
            .or_default()
            .push((coordinate, color));
    }
    decorations
}

fn app_theme(cx: &App) -> AppTheme {
    cx.try_global::<AppTheme>().cloned().unwrap_or_else(|| {
        ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)
    })
}

fn build_rendered(session: &EditSession, theme: &AppTheme) -> Vec<RenderedBlock> {
    let mut rendered = Vec::with_capacity(session.document().blocks.len());
    for block in &session.document().blocks {
        append_rendered_block(&mut rendered, session, block, theme);
    }
    assign_flows(&mut rendered);
    rendered
}

fn append_rendered_block(
    rendered: &mut Vec<RenderedBlock>,
    session: &EditSession,
    block: &Block,
    theme: &AppTheme,
) {
    let mut counter = 0;
    let draft = render_draft(session, block, &mut counter, theme);
    rendered.push(match draft {
        RenderedDraft::Kit(id, node) => {
            let flow = FlowPosition::at(std::slice::from_ref(&&node), 0, true);
            RenderedBlock::Kit { id, node, flow }
        }
        RenderedDraft::Table(id, grid, paragraphs) => RenderedBlock::Table {
            id,
            grid,
            paragraphs,
        },
        RenderedDraft::TaskList(id, items) => RenderedBlock::TaskList { id, items },
    });
}

fn render_draft(
    session: &EditSession,
    block: &Block,
    counter: &mut u32,
    theme: &AppTheme,
) -> RenderedDraft {
    match &block.content {
        BlockContent::Table(grid) if !needs_html(&block.content) => RenderedDraft::Kit(
            block.id,
            BlockNode::Table(kit_table(Some(session), grid, block.id, counter, theme)),
        ),
        BlockContent::Table(grid) => {
            let mut paragraphs = Vec::new();
            for row in &grid.rows {
                for cell in &row.cells {
                    for leaf in &cell.paragraphs {
                        paragraphs.push(kit_paragraph(
                            Some(session),
                            leaf,
                            block.id,
                            counter,
                            false,
                            theme,
                        ));
                    }
                }
            }
            RenderedDraft::Table(block.id, grid.clone(), paragraphs)
        }
        BlockContent::List(list) if list.items.iter().any(|item| item.checked.is_some()) => {
            let mut items = Vec::with_capacity(list.items.len());
            for item in &list.items {
                let leaf = *counter;
                let nodes = item
                    .children
                    .iter()
                    .map(|child| kit_block(Some(session), child, block.id, counter, theme))
                    .collect();
                items.push(RenderedTaskItem {
                    checked: item.checked == Some(true),
                    leaf,
                    nodes,
                });
            }
            RenderedDraft::TaskList(block.id, items)
        }
        content => RenderedDraft::Kit(
            block.id,
            kit_block(Some(session), content, block.id, counter, theme),
        ),
    }
}

fn assign_flows(rendered: &mut [RenderedBlock]) {
    let flows: Vec<FlowPosition> = {
        let nodes: Vec<&BlockNode> = rendered
            .iter()
            .filter_map(|block| match block {
                RenderedBlock::Kit { node, .. } => Some(node),
                RenderedBlock::Table { .. } | RenderedBlock::TaskList { .. } => None,
            })
            .collect();
        (0..nodes.len())
            .map(|index| FlowPosition::at(&nodes, index, index + 1 == nodes.len()))
            .collect()
    };
    let mut index = 0;
    for block in rendered.iter_mut() {
        if let RenderedBlock::Kit { flow, .. } = block {
            if let Some(next) = flows.get(index).copied() {
                *flow = next;
            }
            index += 1;
        }
    }
}

fn rebuild_rendered_block(
    rendered: &mut [RenderedBlock],
    session: &EditSession,
    block: BlockId,
    theme: &AppTheme,
) {
    let Some(index) = session.document().index_of(block) else {
        return;
    };
    let Some(source) = session.document().blocks.get(index) else {
        return;
    };
    let mut replacement = Vec::new();
    append_rendered_block(&mut replacement, session, source, theme);
    if let Some(slot) = rendered.get_mut(index)
        && let Some(next) = replacement.pop()
    {
        *slot = next;
    }
    assign_flows(rendered);
}

fn rebuild_rendered_blocks(
    rendered: &mut Vec<RenderedBlock>,
    session: &EditSession,
    splices: &[Splice],
    theme: &AppTheme,
) {
    for splice in splices {
        let first = splice.at.min(rendered.len());
        let remove = splice.removed.min(rendered.len() - first);
        let mut inserted = Vec::with_capacity(splice.inserted);
        for block in session
            .document()
            .blocks
            .iter()
            .skip(splice.at)
            .take(splice.inserted)
        {
            append_rendered_block(&mut inserted, session, block, theme);
        }
        rendered.splice(first..first + remove, inserted);
    }
    assign_flows(rendered);
}

fn kit_block(
    session: Option<&EditSession>,
    content: &BlockContent,
    block_id: BlockId,
    counter: &mut u32,
    theme: &AppTheme,
) -> BlockNode {
    match content {
        BlockContent::Paragraph(leaf) => BlockNode::Paragraph(kit_paragraph(
            session, leaf, block_id, counter, false, theme,
        )),
        BlockContent::Heading { level, text } => BlockNode::Heading {
            level: *level,
            children: kit_paragraph(session, text, block_id, counter, true, theme),
            span: None,
        },
        BlockContent::CodeBlock { info, text, .. } => {
            let index = *counter;
            *counter += 1;
            let leaf = leaf_for(session, block_id, index, text);
            let mut parts = info.split_whitespace();
            let lang = parts.next();
            let meta = parts.collect::<Vec<&str>>().join(" ");
            let mut code = CodeBlock::from_code(leaf.text.clone(), lang.map(ToOwned::to_owned));
            if !meta.is_empty() {
                code = code.with_meta(Some(meta.into()));
            }
            BlockNode::CodeBlock(code.with_leaf_key(leaf_key(block_id, index)))
        }
        BlockContent::Quote(children) => BlockNode::Blockquote {
            children: children
                .iter()
                .map(|child| kit_block(session, child, block_id, counter, theme))
                .collect(),
            span: None,
        },
        BlockContent::List(list) => BlockNode::List {
            children: list
                .items
                .iter()
                .map(|item| BlockNode::ListItem {
                    children: item
                        .children
                        .iter()
                        .map(|child| kit_block(session, child, block_id, counter, theme))
                        .collect(),
                    spread: list.spread,
                    checked: item.checked,
                    task_marker: None,
                    span: None,
                })
                .collect(),
            ordered: list.ordered,
            start: Some(list.start),
            span: None,
        },
        BlockContent::Table(grid) => {
            BlockNode::Table(kit_table(session, grid, block_id, counter, theme))
        }
        BlockContent::ThematicBreak => BlockNode::HorizontalRule { span: None },
        BlockContent::Opaque(opaque) => match parse_markdown(&opaque.raw, Arc::default()) {
            Ok(children) => BlockNode::Root {
                children,
                align: None,
                indent: false,
                span: None,
            },
            Err(_) => {
                tracing::debug!(
                    reason = "opaque_render_failed",
                    "rich text block rendered as text"
                );
                let mut paragraph = Paragraph::default();
                paragraph.push(InlineNode::new(opaque.raw.clone()));
                BlockNode::Paragraph(paragraph)
            }
        },
    }
}

fn kit_paragraph(
    session: Option<&EditSession>,
    fallback: &Leaf,
    block_id: BlockId,
    counter: &mut u32,
    heading: bool,
    theme: &AppTheme,
) -> Paragraph {
    let index = *counter;
    *counter += 1;
    let leaf = leaf_for(session, block_id, index, fallback);
    let projection = match session {
        Some(session) => session.projection(block_id, index).unwrap_or_else(|| {
            crate::document::project_leaf(
                &leaf,
                heading,
                false,
                &ReferenceCatalog::default(),
                true,
                |_| false,
            )
        }),
        None => crate::document::project_leaf(
            &leaf,
            heading,
            false,
            &ReferenceCatalog::default(),
            true,
            |_| false,
        ),
    };
    let mut paragraph = Paragraph::default();
    push_inline_runs(
        &mut paragraph,
        &projection,
        leaf_key(block_id, index),
        theme,
    );
    paragraph.with_leaf_key(leaf_key(block_id, index))
}

fn leaf_for(session: Option<&EditSession>, block_id: BlockId, index: u32, fallback: &Leaf) -> Leaf {
    session
        .and_then(|session| session.display_leaf(block_id, index))
        .map(|leaf| leaf.into_owned())
        .unwrap_or_else(|| fallback.clone())
}

fn push_inline_runs(
    paragraph: &mut Paragraph,
    projection: &LeafProjection,
    key: u64,
    theme: &AppTheme,
) {
    let text = projection.text.as_str();
    let mut run_start = 0;
    let mut object_index = 0;
    for (offset, character) in text.char_indices() {
        if character != OBJECT_REPLACEMENT {
            continue;
        }
        if run_start < offset {
            push_text_run(paragraph, projection, run_start..offset, theme);
        }
        if let Some(object) = projection.objects.get(object_index) {
            match object {
                ProjectedObject::Atom { atom, .. } => {
                    paragraph.push(InlineNode::image(image_node(
                        atom,
                        &projection.marks,
                        offset,
                    )));
                }
                ProjectedObject::Reference(reference) => {
                    paragraph.push(reference_node(reference, key, offset));
                }
            }
        }
        object_index += 1;
        run_start = offset + character.len_utf8();
    }
    if run_start < text.len() {
        push_text_run(paragraph, projection, run_start..text.len(), theme);
    }
}

fn push_text_run(
    paragraph: &mut Paragraph,
    projection: &LeafProjection,
    range: std::ops::Range<usize>,
    theme: &AppTheme,
) {
    let mut marks = Vec::new();
    for span in &projection.marks {
        let start = span.range.start.max(range.start);
        let end = span.range.end.min(range.end);
        if start < end {
            marks.push((
                start - range.start..end - range.start,
                text_mark(&span.mark, theme),
            ));
        }
    }
    paragraph.push(InlineNode::new(projection.text[range].to_string()).marks(marks));
}

fn reference_node(reference: &ProjectedReference, key: u64, offset: usize) -> InlineNode {
    let element_id = key ^ ((offset as u64) << 32);
    let data = ReferenceChipData {
        element_id,
        key,
        source_range: reference.source.clone(),
        category: reference.category,
        disposition: reference.disposition,
        interactive: reference.interactive,
    };
    let name = if reference.anchor {
        "openflow-heading-anchor"
    } else {
        "openflow-reference"
    };
    let accessibility_label = if reference.anchor {
        format!("Section anchor {}", reference.raw)
    } else {
        reference.accessibility_label.clone()
    };
    InlineNode::custom(
        MarkdownNode::new(name, data)
            .text(reference.display.clone())
            .markdown(reference.raw.clone())
            .accessibility_label(accessibility_label),
    )
}

#[derive(Clone)]
struct ReferenceChipData {
    element_id: u64,
    key: u64,
    source_range: Range<usize>,
    category: ReferenceCategory,
    disposition: ReferenceDisposition,
    interactive: bool,
}

struct ReferenceChipPlugin {
    active: Arc<Mutex<Option<ChipSelection>>>,
}

impl MarkdownPlugin for ReferenceChipPlugin {
    fn name(&self) -> &str {
        "openflow-reference"
    }

    fn parse(
        &self,
        _node: &markdown_ast::Node,
        _cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        None
    }

    fn render(&self, node: &MarkdownNode, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = app_theme(cx);
        let Some(data) = node.data::<ReferenceChipData>().cloned() else {
            return div().child(node.as_text().to_string()).into_any_element();
        };
        let selected = match self.active.lock() {
            Ok(active) => active
                .as_ref()
                .is_some_and(|active| active.matches(data.key, &data.source_range)),
            Err(_) => false,
        };
        let (mut background, mut foreground) = match data.disposition {
            ReferenceDisposition::Valid => (theme.colors.accent.subtle, theme.colors.accent.text),
            ReferenceDisposition::Pending => {
                (theme.colors.surface.sunken, theme.colors.text.secondary)
            }
            ReferenceDisposition::Broken => (
                theme.surface_tint(theme.colors.status.danger),
                theme.colors.status.danger,
            ),
        };
        let mut border = if data.disposition == ReferenceDisposition::Broken {
            theme.colors.status.danger.opacity(0.35)
        } else {
            match data.category {
                ReferenceCategory::Media => theme.colors.status.info,
                ReferenceCategory::Section => theme.colors.border.subtle,
                ReferenceCategory::Entity
                | ReferenceCategory::Variant
                | ReferenceCategory::Document
                | ReferenceCategory::Generation
                | ReferenceCategory::Selector
                | ReferenceCategory::Unknown => theme.colors.border.subtle,
            }
        };
        if selected {
            background = theme.colors.state.selected;
            foreground = theme.colors.accent.text;
            border = theme.colors.accent.default;
        }
        let role = if data.interactive {
            Role::Button
        } else {
            Role::Label
        };
        div()
            .id(ElementId::NamedInteger(
                "rich-text-reference".into(),
                data.element_id,
            ))
            .role(role)
            .aria_label(node.accessibility_name())
            .px(px(3.))
            .rounded(px(4.))
            .border_1()
            .border_color(border)
            .bg(background)
            .text_color(foreground)
            .child(node.as_text().to_string())
            .test_support()
            .into_any_element()
    }
}

struct HeadingAnchorPlugin;

impl MarkdownPlugin for HeadingAnchorPlugin {
    fn name(&self) -> &str {
        "openflow-heading-anchor"
    }

    fn parse(
        &self,
        _node: &markdown_ast::Node,
        _cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        None
    }

    fn render(&self, node: &MarkdownNode, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = app_theme(cx);
        div()
            .id((
                "rich-text-heading-anchor",
                node.source_range().map_or(0, |range| range.start as u64),
            ))
            .role(Role::Label)
            .aria_label(node.accessibility_name())
            .px(px(2.))
            .rounded(px(3.))
            .bg(theme.colors.surface.sunken)
            .text_color(theme.colors.text.muted)
            .text_size(theme.style.font.size_sm)
            .child(node.as_text().to_string())
            .test_support()
    }
}

fn text_mark(mark: &Mark, theme: &AppTheme) -> TextMark {
    let mark_style = TextMark::default();
    match mark {
        Mark::Bold => mark_style.bold(),
        Mark::Italic => mark_style.italic(),
        Mark::Strike => mark_style.strikethrough(),
        Mark::Code => mark_style.code(),
        Mark::Underline => mark_style.underline(),
        Mark::Highlight => mark_style.highlight(theme.colors.accent.subtle),
        Mark::Superscript | Mark::Subscript => mark_style,
        Mark::Link { href, title } => mark_style.link(LinkMark {
            url: href.clone().into(),
            identifier: None,
            title: title.clone().map(Into::into),
        }),
    }
}

fn image_node(atom: &Atom, marks: &[crate::document::MarkSpan], offset: usize) -> ImageNode {
    let mut image = ImageNode::default();
    image.url = atom.src.clone().into();
    image.alt = Some(atom.alt.clone().into());
    image.title = atom.title.clone().map(Into::into);
    image.width = atom.width.as_deref().and_then(definite_length);
    image.height = atom.height.as_deref().and_then(definite_length);
    let atom_end = offset + OBJECT_REPLACEMENT.len_utf8();
    if let Some(span) = marks.iter().find(|span| {
        span.range.start <= offset
            && span.range.end >= atom_end
            && matches!(span.mark, Mark::Link { .. })
    }) && let Mark::Link { href, title } = &span.mark
    {
        image.link = Some(LinkMark {
            url: href.clone().into(),
            identifier: None,
            title: title.clone().map(Into::into),
        });
    }
    image
}

fn definite_length(value: &str) -> Option<DefiniteLength> {
    if let Some(percent) = value.strip_suffix('%') {
        return percent
            .parse::<f32>()
            .ok()
            .map(|percent| DefiniteLength::Fraction(percent / 100.));
    }
    let number = value.strip_suffix("px").unwrap_or(value);
    number
        .parse::<f32>()
        .ok()
        .map(|number| DefiniteLength::Absolute(AbsoluteLength::Pixels(px(number))))
}

fn kit_table(
    session: Option<&EditSession>,
    grid: &TableGrid,
    block_id: BlockId,
    counter: &mut u32,
    theme: &AppTheme,
) -> Table {
    let rows: Vec<Vec<Paragraph>> = grid
        .rows
        .iter()
        .map(|row| {
            row.cells
                .iter()
                .map(|cell| {
                    let fallback = cell.paragraphs.first().cloned().unwrap_or_default();
                    kit_paragraph(session, &fallback, block_id, counter, false, theme)
                })
                .collect()
        })
        .collect();
    let aligns: Vec<ColumnAlign> = grid
        .column_aligns
        .iter()
        .map(|align| match align {
            Some(Align::Left) => ColumnAlign::Left,
            Some(Align::Center) => ColumnAlign::Center,
            Some(Align::Right) => ColumnAlign::Right,
            Some(Align::Justify) | None => ColumnAlign::None,
        })
        .collect();
    Table::new(rows, aligns)
}

fn render_task_list(
    block_id: BlockId,
    items: &[RenderedTaskItem],
    render_context: &RenderContext,
    theme: &AppTheme,
    editor: &gpui_kit::WeakEntity<RichTextEditor>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let mut container = div().flex().flex_col().gap_1();
    for (item_index, item) in items.iter().enumerate() {
        let weak = editor.clone();
        let toggle_block = block_id;
        let toggle_leaf = item.leaf;
        let mut row = div().flex().items_start().gap_2();
        row = row.child(
            div()
                .id((
                    "rich-text-task",
                    (block_id.0 << 20) | u64::from(item_index as u32),
                ))
                .role(Role::CheckBox)
                .aria_label("Task")
                .aria_toggled(if item.checked {
                    Toggled::True
                } else {
                    Toggled::False
                })
                .flex_shrink_0()
                .mt(px(2.))
                .size(px(16.))
                .border_1()
                .border_color(theme.colors.border.default)
                .rounded(px(3.))
                .on_click(move |_, window, cx| {
                    if let Err(error) = weak.update(cx, |editor, cx| {
                        editor.toggle_task(toggle_block, toggle_leaf, window, cx);
                    }) {
                        tracing::trace!(error = %error, "rich text task ignored");
                    }
                })
                .when(item.checked, |this| {
                    this.child(
                        div()
                            .m(px(3.))
                            .size(px(8.))
                            .rounded(px(1.))
                            .bg(theme.colors.accent.default),
                    )
                }),
        );
        let mut children = div().flex().flex_col().flex_1();
        let nodes: Vec<&BlockNode> = item.nodes.iter().collect();
        for (child_index, node) in item.nodes.iter().enumerate() {
            let flow = FlowPosition::at(&nodes, child_index, child_index + 1 == nodes.len());
            children = children.child(node.render_with_id(
                (
                    "rich-text-task-block",
                    u64::from(item_index as u32) << 20 | u64::from(child_index as u32),
                ),
                flow,
                render_context,
                window,
                cx,
            ));
        }
        row = row.child(children);
        container = container.child(row);
    }
    container.into_any_element()
}

fn mark_of(mark: InlineMark) -> Mark {
    match mark {
        InlineMark::Bold => Mark::Bold,
        InlineMark::Italic => Mark::Italic,
        InlineMark::Strike => Mark::Strike,
        InlineMark::Code => Mark::Code,
        InlineMark::Underline => Mark::Underline,
        InlineMark::Highlight => Mark::Highlight,
        InlineMark::Superscript => Mark::Superscript,
        InlineMark::Subscript => Mark::Subscript,
    }
}

fn block_type_of(style: BlockStyle) -> Result<BlockType, EditError> {
    match style {
        BlockStyle::Paragraph => Ok(BlockType::Paragraph),
        BlockStyle::Heading(level) if (1..=6).contains(&level) => Ok(BlockType::Heading(level)),
        BlockStyle::Heading(_) => Err(EditError::InvalidEdit),
        BlockStyle::CodeBlock => Ok(BlockType::CodeBlock),
    }
}

fn list_type_of(style: ListStyle) -> ListType {
    match style {
        ListStyle::Bullet => ListType::Bullet,
        ListStyle::Ordered => ListType::Ordered,
        ListStyle::Task => ListType::Task,
    }
}

fn align_of(alignment: TextAlignment) -> Align {
    match alignment {
        TextAlignment::Left => Align::Left,
        TextAlignment::Center => Align::Center,
        TextAlignment::Right => Align::Right,
        TextAlignment::Justify => Align::Justify,
    }
}

fn table_operation(command: TableCommand) -> table::TableOperation {
    match command {
        TableCommand::InsertRowBefore => table::TableOperation::InsertRowBefore,
        TableCommand::InsertRowAfter => table::TableOperation::InsertRowAfter,
        TableCommand::DeleteRow => table::TableOperation::DeleteRow,
        TableCommand::InsertColumnBefore => table::TableOperation::InsertColumnBefore,
        TableCommand::InsertColumnAfter => table::TableOperation::InsertColumnAfter,
        TableCommand::DeleteColumn => table::TableOperation::DeleteColumn,
        TableCommand::MergeCells => table::TableOperation::MergeCells,
        TableCommand::SplitCell => table::TableOperation::SplitCell,
        TableCommand::DeleteTable => table::TableOperation::DeleteTable,
    }
}

fn empty_table(rows: usize, columns: usize) -> Result<TableGrid, EditError> {
    if rows == 0 || columns == 0 {
        return Err(EditError::InvalidEdit);
    }
    Ok(TableGrid {
        rows: (0..rows)
            .map(|row| TableRow {
                cells: (0..columns)
                    .map(|_| TableCell {
                        header: row == 0,
                        row_span: 1,
                        col_span: 1,
                        col_widths: None,
                        align: None,
                        paragraphs: vec![Leaf::default()],
                    })
                    .collect(),
            })
            .collect(),
        column_aligns: vec![None; columns],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMPLEX: &str = include_str!("../tests/fixtures/complex-html-table.md");

    #[test]
    fn rectangular_table_selection_decorates_only_rectangle() {
        let document = parse_document(COMPLEX).expect("fixture parses");
        let table_index = document
            .blocks
            .iter()
            .position(|block| matches!(block.content, BlockContent::Table(_)))
            .expect("fixture has a table");
        let block = document.blocks[table_index].id;
        let leaves = document.blocks[table_index].content.leaves();
        let anchor = leaves
            .iter()
            .position(|leaf| leaf.text == "固定")
            .expect("fixture has 固定") as u32;
        let head = leaves
            .iter()
            .position(|leaf| leaf.text == "近景")
            .expect("fixture has 近景") as u32;
        let selection = Selection {
            anchor: Position {
                block,
                leaf: anchor,
                offset: 0,
            },
            head: Position {
                block,
                leaf: head,
                offset: leaves[head as usize].len(),
            },
        };
        let expected = table::cell_selection(&document, &selection)
            .expect("cell rectangle")
            .1;
        assert!(expected.contains(&5) && expected.contains(&7));
        let session = EditSession::new(document.clone()).expect("session opens");
        let decorations = selection_decorations(&session, &selection, Hsla::default());
        assert_eq!(decorations.len(), expected.len());
        for leaf in expected {
            let ranges = decorations
                .get(&leaf_key(block, leaf))
                .expect("rectangle leaf decorated");
            assert_eq!(ranges.len(), 1);
            assert_eq!(ranges[0].0, 0..leaves[leaf as usize].len());
        }
    }

    fn rendered_paragraph_texts(blocks: &[RenderedBlock]) -> Vec<Option<Vec<String>>> {
        blocks
            .iter()
            .map(|block| match block {
                RenderedBlock::Kit {
                    node: BlockNode::Paragraph(paragraph),
                    ..
                } => Some(
                    paragraph
                        .children()
                        .iter()
                        .map(|child| child.text().to_string())
                        .collect(),
                ),
                RenderedBlock::Kit { .. }
                | RenderedBlock::Table { .. }
                | RenderedBlock::TaskList { .. } => None,
            })
            .collect()
    }

    #[test]
    fn incremental_rebuild_matches_full_rebuild_after_multi_block_replace() {
        let document = parse_document("foo 一\n\nfoo 二\n\nfoo 三\n").expect("fixture parses");
        let mut session = EditSession::new(document).expect("session opens");
        let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
        let mut rendered = build_rendered(&session, &theme);
        let query = SearchQuery {
            text: "foo".to_string(),
            case_sensitive: false,
            mode: SearchMode::Displayed,
        };
        let matches = session.search_matches(&query);
        let transaction = session
            .plan_replace(&query, &matches, "bar")
            .expect("replace plans")
            .expect("matches kept");
        let change = session.apply_planned(transaction).expect("replace applies");
        let SessionChange::Content(splices) = change else {
            panic!("replace changed content");
        };
        rebuild_rendered_blocks(&mut rendered, &session, &splices, &theme);
        let full = build_rendered(&session, &theme);
        let incremental_texts = rendered_paragraph_texts(&rendered);
        let full_texts = rendered_paragraph_texts(&full);
        assert_eq!(incremental_texts, full_texts);
        assert_eq!(
            full_texts,
            vec![
                Some(vec!["bar 一".to_string()]),
                Some(vec!["bar 二".to_string()]),
                Some(vec!["bar 三".to_string()]),
            ]
        );
    }
}
