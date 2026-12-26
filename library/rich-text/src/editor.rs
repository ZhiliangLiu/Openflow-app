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
    MarkdownExtensions, MarkdownNode, MarkdownParseContext, MarkdownPlugin, h_flex, markdown_ast,
};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AbsoluteLength, AnyElement, App, AppContext as _, Bounds, ClipboardEntry, ClipboardItem,
    Context, DefiniteLength, Element, ElementId, Entity, EventEmitter, ExternalPaths, FocusHandle,
    Focusable, GlobalElementId, Hsla, Image, ImageSource, InspectorElementId,
    InteractiveElement as _, IntoElement, KeyDownEvent, LayoutId, ListAlignment, ListOffset,
    ListState, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _,
    Pixels, Point, Rems, Render, Role, ScrollEvent, ScrollHandle, StatefulInteractiveElement as _,
    Styled as _, Subscription, Toggled, TouchPhase, Window, div, fill, list, point, px, size,
};
use theme::{AppTheme, ResolvedMode, ThemePreference, ThemeRegistry};

use crate::contracts::{
    BlockStyle, EditError, EditorCommand, EditorEvent, InlineMark, ListStyle, ReferenceCatalog,
    ReferenceCategory, ReferenceDisposition, SearchMode, SearchOptions, SearchSummary,
    SourceHighlight, SourceHighlightTone, TableCommand, TextAlignment,
};
use crate::document::{
    Align, Atom, Block, BlockContent, BlockId, Leaf, LeafProjection, List, ListItem, Mark,
    OBJECT_REPLACEMENT, Position, ProjectedObject, ProjectedReference, Selection, TableCell,
    TableGrid, TableRow, leaf_key,
};
use crate::editing::{
    BlockType, Direction, EditOperation, Granularity, ListType, Transaction, move_position,
    selection_ranges, word_selection,
};
use crate::markdown_writer::needs_html;
use crate::parse::{parse_document, parse_plain_document};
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
    rendered: Rc<RenderedDocument>,
    content_sized: bool,
    table_scroll_x: HashMap<BlockId, Pixels>,
    viewport_width: Pixels,
    viewport_bounds: Option<Bounds<Pixels>>,
    chip_widths: table_view::ReferenceChipWidths,
    caret_scroll: Option<ScrollHandle>,
    caret_scroll_pending: bool,
    list_caret_scroll_pending: bool,
    table_caret_scroll_pending: bool,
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
    images_scanned_revision: Option<u64>,
    extensions: Arc<MarkdownExtensions>,
    caret_coordinate: RefCell<Option<CaretCoordinateCache>>,
    drop_position: Option<Point<Pixels>>,
    source_highlights: Vec<SourceHighlight>,
    _subscriptions: Vec<Subscription>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CaretCoordinateKey {
    revision: u64,
    composition: u64,
    source_mode: bool,
    selection: Selection,
}

struct CaretCoordinateCache {
    key: CaretCoordinateKey,
    coordinate: Option<(u64, usize)>,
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
            cx.defer(move |cx| listener(cx));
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
pub(crate) struct DisplayRow {
    pub(crate) block: BlockId,
    pub(crate) slot: u32,
    pub(crate) leaf_range: Range<u32>,
    pub(crate) kind: DisplayRowKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PrevFlow {
    Start,
    Heading(u8),
    Rule,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FlowKey {
    last: bool,
    previous: Option<PrevFlow>,
}

impl FlowKey {
    fn unresolved() -> Self {
        Self {
            last: false,
            previous: None,
        }
    }
}

#[derive(Clone)]
pub(crate) enum DisplayRowKind {
    Kit {
        node: BlockNode,
        flow: FlowPosition,
        key: FlowKey,
    },
    TableRow(table_view::TableRowRender),
    TableBand(table_view::TableBandRender),
    ListItem {
        node: BlockNode,
        flow: FlowPosition,
        spaced: bool,
    },
    TaskItem {
        item: RenderedTaskItem,
        index: usize,
        spaced: bool,
    },
}

#[derive(Clone, Default)]
pub(crate) struct RenderedDocument {
    pub(crate) rows: Vec<Rc<DisplayRow>>,
    pub(crate) block_rows: Vec<Range<usize>>,
    pub(crate) table_metrics: HashMap<BlockId, table_view::TableColumnMetrics>,
}

pub(crate) enum RowUpdate {
    Splice { range: Range<usize>, count: usize },
    Remeasure(Range<usize>),
}

#[derive(Clone)]
pub(crate) struct RenderedTaskItem {
    checked: bool,
    leaf: u32,
    nodes: Vec<BlockNode>,
}

pub struct RichTextSession {
    session: EditSession,
}

impl RichTextSession {
    pub fn prepare(
        source: &str,
        references: ReferenceCatalog,
        project_id: Option<String>,
    ) -> Result<RichTextSession, EditError> {
        Self::prepare_with(source, references, project_id, false)
    }

    pub(crate) fn prepare_plain(
        source: &str,
        references: ReferenceCatalog,
        project_id: Option<String>,
    ) -> Result<RichTextSession, EditError> {
        Self::prepare_with(source, references, project_id, true)
    }

    fn prepare_with(
        source: &str,
        references: ReferenceCatalog,
        project_id: Option<String>,
        plain: bool,
    ) -> Result<RichTextSession, EditError> {
        let started = Instant::now();
        let document = if plain {
            parse_plain_document(source)?
        } else {
            parse_document(source)?
        };
        let block_count = document.blocks.len();
        if document.has_legacy_table() {
            tracing::debug!(reason = "legacy_table", "rich text open refused");
            return Err(EditError::UnsupportedStructure);
        }
        let mut session = EditSession::new(document)?;
        session.set_references(references);
        session.set_project_id(project_id);
        tracing::debug!(
            blocks = block_count,
            bytes = source.len(),
            duration_ms = started.elapsed().as_millis() as u64,
            "rich text session prepared"
        );
        Ok(RichTextSession { session })
    }
}

impl RichTextEditor {
    pub fn open(
        source: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Entity<Self>, EditError> {
        let session = RichTextSession::prepare(source, ReferenceCatalog::default(), None)?;
        Ok(Self::open_session(session, window, cx))
    }

    pub fn open_plain(
        source: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Entity<Self>, EditError> {
        let session = RichTextSession::prepare_plain(source, ReferenceCatalog::default(), None)?;
        Ok(Self::open_session(session, window, cx))
    }

    pub fn open_session(
        session: RichTextSession,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let RichTextSession { session } = session;
        let initial_viewport_width = window.viewport_size().width;
        let entity = cx.new(|cx| {
            let focus_handle = cx.focus_handle();
            let theme = app_theme(cx);
            let rendered = Rc::new(build_rendered(&session, &theme));
            let list_state = ListState::new(rendered.rows.len(), ListAlignment::Top, px(240.));
            let active_chip = Arc::new(Mutex::new(None));
            let chip_widths = table_view::ReferenceChipWidths::default();
            chip_widths.set_default(viewport_chip_max_width(initial_viewport_width));
            let extensions = Arc::new(
                MarkdownExtensions::default()
                    .plugin(ReferenceChipPlugin {
                        active: active_chip.clone(),
                        widths: chip_widths.clone(),
                    })
                    .plugin(HeadingAnchorPlugin),
            );
            let subscription = cx.observe_global::<AppTheme>(|this: &mut RichTextEditor, cx| {
                this.refresh_rendered(cx);
                cx.notify();
            });
            RichTextEditor {
                session,
                focus_handle,
                list_state,
                rendered,
                content_sized: false,
                table_scroll_x: HashMap::new(),
                viewport_width: initial_viewport_width,
                viewport_bounds: None,
                chip_widths,
                caret_scroll: None,
                caret_scroll_pending: false,
                list_caret_scroll_pending: false,
                table_caret_scroll_pending: false,
                paragraph_gap: None,
                geometry: HashMap::new(),
                dragging: false,
                active_reference: None,
                active_chip,
                capture_serial: 0,
                captured_range: None,
                tracked_reference: None,
                reference_bounds: ReferenceBounds::default(),
                caret_bounds: ReferenceBounds::default(),
                search: None,
                images: HashMap::new(),
                requested_images: HashSet::new(),
                images_scanned_revision: None,
                extensions,
                caret_coordinate: RefCell::new(None),
                drop_position: None,
                source_highlights: Vec::new(),
                _subscriptions: vec![subscription],
            }
        });
        entity.update(cx, |_editor, cx| {
            cx.defer_in(window, |editor, _window, cx| {
                editor.request_missing_images(cx);
            });
        });
        entity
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
        self.list_state.remeasure();
        cx.notify();
    }

    pub fn set_read_only(&mut self, read_only: bool, cx: &mut Context<Self>) {
        let change = self.session.set_read_only(read_only);
        if change != SessionChange::Unchanged {
            self.rebuild_change(&change, cx);
            self.scroll_to_caret();
            cx.notify();
        }
    }

    pub fn set_source_highlights(
        &mut self,
        highlights: Vec<SourceHighlight>,
        cx: &mut Context<Self>,
    ) {
        self.source_highlights = highlights;
        let change = self
            .session
            .set_source_highlights(self.source_highlights.clone());
        if change == SessionChange::Unchanged {
            return;
        }
        self.refresh_rendered(cx);
        cx.notify();
    }

    pub fn source_highlights(&self) -> &[SourceHighlight] {
        &self.source_highlights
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
        let document = if self.session.document().plain {
            parse_plain_document(source)?
        } else {
            parse_document(source)?
        };
        if document.has_legacy_table() {
            return Err(EditError::UnsupportedStructure);
        }
        let read_only = self.session.read_only();
        let source_mode = self.session.source_mode();
        let project_id = self.session.project_id().map(ToOwned::to_owned);
        let references = self.session.references().clone();
        let mut session = EditSession::new(document)?;
        session.set_read_only(read_only);
        session.set_source_mode(source_mode);
        session.set_project_id(project_id);
        session.set_references(references);
        session.set_source_highlights(self.source_highlights.clone());
        self.session = session;
        self.active_reference = None;
        self.publish_active_chip();
        self.captured_range = None;
        self.clear_tracked_reference(cx);
        self.search = None;
        self.images_scanned_revision = None;
        self.refresh_rendered(cx);
        self.request_missing_images(cx);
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
            in_code: matches!(block.content(), BlockContent::CodeBlock { .. }) || inline_code,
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

    pub fn is_edited(&self) -> bool {
        self.session.is_edited()
    }

    pub fn is_empty_including_composition(&self) -> bool {
        self.session
            .composition()
            .is_none_or(|composition| composition.text.is_empty())
            && self.session.is_blank()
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
                .any(|block| matches!(block.content(), BlockContent::Opaque(_)))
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
        let key = CaretCoordinateKey {
            revision: self.session.revision(),
            composition: self.session.composition_revision(),
            source_mode: self.session.source_mode(),
            selection: self.session.selection(),
        };
        if let Some(cache) = self.caret_coordinate.borrow().as_ref()
            && cache.key == key
        {
            return cache.coordinate;
        }
        let head = self.session.selection().head;
        let coordinate = self
            .session
            .projection(head.block, head.leaf)
            .map(|projection| {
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
                    (key, base + offset)
                } else {
                    (key, projection.coordinate_offset_for_source(head.offset))
                }
            });
        *self.caret_coordinate.borrow_mut() = Some(CaretCoordinateCache { key, coordinate });
        coordinate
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

    fn apply_selection_change(
        &mut self,
        change: SessionChange,
        reveal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if change == SessionChange::Unchanged {
            self.sync_active_reference();
            if reveal {
                self.scroll_to_caret();
            }
            cx.notify();
        } else {
            self.after_change_with_reveal(change, window, cx, reveal);
            self.sync_active_reference();
        }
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
            self.apply_selection_change(change, reveal, window, cx);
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
            self.apply_selection_change(change, reveal, window, cx);
            return true;
        }
        let Some((anchor, head, _, _)) = self.reference_placement(source) else {
            return false;
        };
        self.focus_handle.focus(window, cx);
        let change = self.session.set_selection(Selection { anchor, head });
        self.apply_selection_change(change, reveal, window, cx);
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
            if !block.content.has_leaves() {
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
        self.apply_selection_change(change, true, window, cx);
        true
    }

    fn reference_placement(&self, source: &str) -> Option<(Position, Position, BlockId, u32)> {
        for block in self.session.document().blocks() {
            let heading = matches!(block.content(), BlockContent::Heading { .. });
            let code = matches!(block.content(), BlockContent::CodeBlock { .. });
            let mut leaf_index = 0u32;
            let mut found = None;
            block.content.visit_leaves(&mut |leaf| {
                if found.is_some() {
                    return;
                }
                let projection = self
                    .session
                    .projection_for(block.id, leaf_index, leaf, heading, code);
                if let Some(reference) = projection
                    .references
                    .iter()
                    .find(|reference| !reference.anchor && reference.raw == source)
                {
                    found = Some((reference.source.clone(), leaf_index));
                }
                leaf_index += 1;
            });
            if let Some((range, leaf)) = found {
                return Some((
                    Position {
                        block: block.id,
                        leaf,
                        offset: range.start,
                    },
                    Position {
                        block: block.id,
                        leaf,
                        offset: range.end,
                    },
                    block.id,
                    leaf,
                ));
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
        if self.session.document().plain && plain_rejects(&command) {
            return Err(EditError::InvalidEdit);
        }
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
            self.apply_windowless(change, cx);
            self.sync_active_reference();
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
            if options.mode != SearchMode::Source && self.session.is_protected_match(target) {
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
        let skipped = if options.mode == SearchMode::Source {
            0
        } else {
            matches
                .iter()
                .filter(|candidate| self.session.is_protected_match(candidate))
                .count()
        };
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
        self.after_change_with_reveal(change, window, cx, true);
    }

    fn after_change_with_reveal(
        &mut self,
        change: SessionChange,
        window: &mut Window,
        cx: &mut Context<Self>,
        reveal: bool,
    ) {
        if matches!(
            &change,
            SessionChange::Content(_) | SessionChange::ContentSelection(_)
        ) {
            self.active_reference = None;
            self.publish_active_chip();
            self.captured_range = None;
        }
        let handled = self.rebuild_change(&change, cx);
        if !handled {
            return;
        }
        self.prune_table_scroll_x();
        if matches!(
            &change,
            SessionChange::Content(_)
                | SessionChange::ContentSelection(_)
                | SessionChange::Projection
        ) {
            self.chip_widths.clear_cells();
        }
        match &change {
            SessionChange::Content(_) => {
                self.request_missing_images(cx);
                cx.emit(EditorEvent::Changed);
                window.notify_text_input_changed(&self.focus_handle);
            }
            SessionChange::ContentSelection(_) => {
                self.request_missing_images(cx);
                cx.emit(EditorEvent::Changed);
                window.notify_text_input_changed(&self.focus_handle);
                self.sync_active_reference();
                window.notify_text_selection_changed(&self.focus_handle);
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
        if reveal {
            self.scroll_to_caret();
        }
        cx.notify();
    }

    fn apply_windowless(&mut self, change: SessionChange, cx: &mut Context<Self>) {
        if matches!(
            &change,
            SessionChange::Content(_) | SessionChange::ContentSelection(_)
        ) {
            self.active_reference = None;
            self.publish_active_chip();
            self.captured_range = None;
        }
        let handled = self.rebuild_change(&change, cx);
        if !handled {
            return;
        }
        self.prune_table_scroll_x();
        if matches!(
            &change,
            SessionChange::Content(_)
                | SessionChange::ContentSelection(_)
                | SessionChange::Projection
        ) {
            self.chip_widths.clear_cells();
        }
        match &change {
            SessionChange::Content(_) => {
                self.request_missing_images(cx);
                cx.emit(EditorEvent::Changed);
            }
            SessionChange::ContentSelection(_) => {
                self.request_missing_images(cx);
                cx.emit(EditorEvent::Changed);
                self.sync_active_reference();
            }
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
            SessionChange::Content(splices) | SessionChange::ContentSelection(splices)
                if splices.len() == 1 =>
            {
                let theme = app_theme(cx);
                let updates = rebuild_rendered_blocks(
                    Rc::make_mut(&mut self.rendered),
                    &self.session,
                    splices,
                    &theme,
                );
                for update in updates {
                    self.apply_row_update(update);
                }
                true
            }
            SessionChange::Content(_) | SessionChange::ContentSelection(_) => {
                self.refresh_rendered(cx);
                true
            }
            SessionChange::Display(block) => {
                let theme = app_theme(cx);
                let rendered = Rc::make_mut(&mut self.rendered);
                let update = self
                    .session
                    .document()
                    .block(*block)
                    .and_then(|source| {
                        rebuild_table_display_row(rendered, &self.session, source, &theme)
                    })
                    .or_else(|| {
                        rebuild_block_rows(rendered, &self.session, *block, &theme).map(
                            |(range, count)| {
                                if count == range.len() {
                                    RowUpdate::Remeasure(range)
                                } else {
                                    RowUpdate::Splice { range, count }
                                }
                            },
                        )
                    });
                if let Some(update) = update {
                    self.apply_row_update(update);
                }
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
        let rendered = build_rendered(&self.session, &theme);
        self.caret_coordinate.borrow_mut().take();
        self.chip_widths.clear_cells();
        self.install_rendered(rendered);
        self.prune_table_scroll_x();
    }

    fn prune_table_scroll_x(&mut self) {
        let document = self.session.document();
        self.table_scroll_x.retain(|block_id, _| {
            document
                .block(*block_id)
                .is_some_and(|block| matches!(block.content(), BlockContent::Table(_)))
        });
        self.clamp_table_scroll_x();
    }

    fn clamp_table_scroll_x(&mut self) {
        let viewport_width = self.viewport_width;
        let block_ids: Vec<BlockId> = self.table_scroll_x.keys().copied().collect();
        for block_id in block_ids {
            let Some(layout) = self.table_layout_for_block(block_id) else {
                self.table_scroll_x.remove(&block_id);
                continue;
            };
            let resolved = layout.resolve(viewport_width);
            let max_scroll = (resolved.total_width - viewport_width).max(Pixels::ZERO);
            if let Some(scroll_x) = self.table_scroll_x.get_mut(&block_id) {
                *scroll_x = (*scroll_x).clamp(Pixels::ZERO, max_scroll);
            }
        }
    }

    fn table_layout_for_block(
        &self,
        block_id: BlockId,
    ) -> Option<Arc<table_view::TableColumnLayout>> {
        let index = self.session.document().index_of(block_id)?;
        let range = self.rendered.block_rows.get(index)?.clone();
        for row_index in range {
            let row = self.rendered.rows.get(row_index)?;
            match &row.kind {
                DisplayRowKind::TableRow(table) => return Some(table.layout.clone()),
                DisplayRowKind::TableBand(band) => return Some(band.layout.clone()),
                DisplayRowKind::Kit { .. }
                | DisplayRowKind::ListItem { .. }
                | DisplayRowKind::TaskItem { .. } => {}
            }
        }
        None
    }

    fn set_viewport_bounds(&mut self, bounds: Bounds<Pixels>) -> bool {
        self.viewport_bounds = Some(bounds);
        let width = bounds.size.width;
        if (self.viewport_width - width).abs() > px(1.0) {
            self.viewport_width = width;
            self.chip_widths.set_default(viewport_chip_max_width(width));
            self.clamp_table_scroll_x();
            return true;
        }
        false
    }

    fn reveal_caret_table_horizontal(&mut self) -> bool {
        if !self.table_caret_scroll_pending {
            return false;
        }
        let Some(bounds) = self.viewport_bounds else {
            return false;
        };
        let viewport_width = bounds.size.width;
        if viewport_width <= Pixels::ZERO {
            return false;
        }
        let block = self.session.selection().head.block;
        let Some(layout) = self.table_layout_for_block(block) else {
            self.table_caret_scroll_pending = false;
            return false;
        };
        let resolved = layout.resolve(viewport_width);
        let max_scroll = (resolved.total_width - viewport_width).max(Pixels::ZERO);
        if max_scroll <= px(0.5) {
            self.table_caret_scroll_pending = false;
            return false;
        }
        let Some(caret) = self.caret_rect() else {
            return false;
        };
        self.table_caret_scroll_pending = false;
        let current = self
            .table_scroll_x
            .get(&block)
            .copied()
            .unwrap_or(Pixels::ZERO)
            .clamp(Pixels::ZERO, max_scroll);
        let left = bounds.left();
        let right = left + viewport_width;
        let delta = if caret.left() < left {
            caret.left() - left
        } else if caret.right() > right {
            caret.right() - right
        } else {
            return false;
        };
        let target = (current + delta).clamp(Pixels::ZERO, max_scroll);
        if (target - current).abs() <= px(0.5) {
            return false;
        }
        self.table_scroll_x.insert(block, target);
        true
    }

    fn apply_row_update(&mut self, update: RowUpdate) {
        match update {
            RowUpdate::Splice { range, count } => {
                let previous_top = self.list_state.logical_scroll_top();
                let restored = if range.contains(&previous_top.item_ix) && count > 0 {
                    if previous_top.item_ix < range.start + count {
                        Some(previous_top)
                    } else {
                        Some(ListOffset {
                            item_ix: range.start + count - 1,
                            offset_in_item: Pixels::ZERO,
                        })
                    }
                } else {
                    None
                };
                self.list_state.splice(range, count);
                if let Some(offset) = restored
                    && (offset.item_ix > 0 || offset.offset_in_item > Pixels::ZERO)
                {
                    self.restore_scroll_offset(offset);
                }
            }
            RowUpdate::Remeasure(range) => self.list_state.remeasure_items(range),
        }
    }

    fn restore_scroll_offset(&self, offset: ListOffset) {
        let count = self.list_state.item_count();
        if count == 0 {
            return;
        }
        let item_ix = offset.item_ix.min(count - 1);
        let offset_in_item = if offset.item_ix < count {
            offset.offset_in_item.max(Pixels::ZERO)
        } else {
            Pixels::ZERO
        };
        if item_ix == 0 && offset_in_item == Pixels::ZERO {
            return;
        }
        self.list_state.scroll_to(ListOffset {
            item_ix,
            offset_in_item,
        });
    }

    fn install_rendered(&mut self, rendered: RenderedDocument) {
        let count = rendered.rows.len();
        self.rendered = Rc::new(rendered);
        if self.list_state.item_count() == count {
            self.list_state.remeasure();
        } else {
            let previous_top = self.list_state.logical_scroll_top();
            self.list_state.reset(count);
            self.restore_scroll_offset(previous_top);
        }
    }

    fn request_missing_images(&mut self, cx: &mut Context<Self>) {
        let revision = self.session.revision();
        if self.images_scanned_revision == Some(revision) {
            return;
        }
        self.images_scanned_revision = Some(revision);
        let sources = self.requested_image_sources();
        if !sources.is_empty() {
            tracing::debug!(count = sources.len(), "rich text images requested");
            for source in sources {
                cx.emit(EditorEvent::ImageRequested(source));
            }
        }
    }

    fn requested_image_sources(&mut self) -> Vec<String> {
        let mut sources = Vec::new();
        let requested = &mut self.requested_images;
        for block in &self.session.document().blocks {
            block.content.visit_leaves(&mut |leaf| {
                for atom in &leaf.atoms {
                    if requested.insert(atom.src.clone()) {
                        sources.push(atom.src.clone());
                    }
                }
            });
        }
        sources
    }

    fn row_for_position(&self, position: Position) -> Option<usize> {
        let index = self.session.document().index_of(position.block)?;
        let range = self.rendered.block_rows.get(index)?.clone();
        if range.len() <= 1 {
            return Some(range.start);
        }
        for row_index in range.clone() {
            if let Some(row) = self.rendered.rows.get(row_index)
                && row.leaf_range.contains(&position.leaf)
            {
                return Some(row_index);
            }
        }
        Some(range.start)
    }

    fn scroll_to_caret(&mut self) {
        self.list_caret_scroll_pending = false;
        if !self.content_sized
            && let Some(row) = self.row_for_position(self.session.selection().head)
        {
            let top = self.list_state.logical_scroll_top();
            let above = row < top.item_ix;
            let below =
                row > top.item_ix && self.list_state.item_is_below_viewport(row) == Some(true);
            if above || below {
                self.list_state.scroll_to_reveal_item(row);
            }
            self.list_caret_scroll_pending = true;
        }
        self.caret_scroll_pending = self.caret_scroll.is_some();
        self.table_caret_scroll_pending = true;
    }

    fn reveal_caret_in_scroll(&mut self) -> bool {
        let vertical = self.reveal_caret_vertical();
        let horizontal = self.reveal_caret_table_horizontal();
        vertical || horizontal
    }

    fn reveal_caret_vertical(&mut self) -> bool {
        if !self.content_sized && self.list_caret_scroll_pending {
            let viewport = self.list_state.viewport_bounds();
            if viewport.size.height > Pixels::ZERO {
                if let Some(caret) = self.caret_rect() {
                    self.list_caret_scroll_pending = false;
                    let distance = if caret.top() < viewport.top() {
                        caret.top() - viewport.top()
                    } else if caret.bottom() > viewport.bottom() {
                        caret.bottom() - viewport.bottom()
                    } else {
                        Pixels::ZERO
                    };
                    if distance.abs() > px(0.5) {
                        let current = -self.list_state.scroll_px_offset_for_scrollbar().y;
                        let max = self
                            .list_state
                            .max_offset_for_scrollbar()
                            .y
                            .max(current)
                            .max(Pixels::ZERO);
                        let target = (current + distance).clamp(Pixels::ZERO, max);
                        let delta = target - current;
                        if delta.abs() > px(0.5) {
                            self.list_state.scroll_by(delta);
                            return true;
                        }
                    }
                } else if let Some(row) = self.row_for_position(self.session.selection().head) {
                    let top = self.list_state.logical_scroll_top();
                    let above = row < top.item_ix
                        || (row > top.item_ix
                            && self.list_state.item_is_above_viewport(row) == Some(true));
                    let below = row > top.item_ix
                        && self.list_state.item_is_below_viewport(row) == Some(true);
                    let unrendered_below =
                        row > top.item_ix && self.list_state.bounds_for_item(row).is_none();
                    if above || below || unrendered_below {
                        self.list_state.scroll_to_reveal_item(row);
                        if self.list_state.logical_scroll_top() != top {
                            return true;
                        }
                    }
                    self.list_caret_scroll_pending = false;
                } else {
                    self.list_caret_scroll_pending = false;
                }
            }
        }
        if !self.caret_scroll_pending {
            return false;
        }
        let Some(handle) = self.caret_scroll.clone() else {
            self.caret_scroll_pending = false;
            return false;
        };
        let Some(caret) = self.caret_rect() else {
            return false;
        };
        let viewport = handle.bounds();
        if viewport.size.height <= Pixels::ZERO {
            return false;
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
            return false;
        };
        let max_offset = handle.max_offset().y;
        let target = point(offset.x, target.min(Pixels::ZERO).max(-max_offset));
        if target != offset {
            handle.set_offset(target);
            return true;
        }
        false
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
                let fragment = if self.session.document().plain {
                    crate::parse::parse_plain_fragment(&text)?
                } else {
                    crate::parse::parse_fragment(&text)?
                };
                EditOperation::InsertFragment(fragment)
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
                let operation = if shift || secondary || self.session.document().plain {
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
        let mut content = removed.content().clone();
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
            extra_splices: Vec::new(),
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
        selected_cells: Option<&(BlockId, Vec<u32>)>,
    ) -> HashMap<u64, Vec<(std::ops::Range<usize>, Hsla)>> {
        selection_decorations_with_cells(
            self.session(),
            &self.session.selection(),
            color,
            selected_cells,
        )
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
            .with_markdown_extensions(self.extensions.clone())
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

#[allow(clippy::too_many_arguments)]
fn render_display_row(
    row: &DisplayRow,
    render_context: &RenderContext,
    theme: &AppTheme,
    editor: &gpui_kit::WeakEntity<RichTextEditor>,
    table_selection: &Option<(BlockId, Vec<u32>)>,
    viewport_width: Pixels,
    table_scroll: &HashMap<BlockId, Pixels>,
    chip_widths: &table_view::ReferenceChipWidths,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let selected: &[u32] = match table_selection {
        Some((block, leaves)) if *block == row.block => leaves,
        Some(_) | None => &[],
    };
    let scroll_x = table_scroll
        .get(&row.block)
        .copied()
        .unwrap_or(Pixels::ZERO);
    match &row.kind {
        DisplayRowKind::Kit { node, flow, .. } => node.render_with_id(
            ("rich-text-block", row.block.0),
            *flow,
            render_context,
            window,
            cx,
        ),
        DisplayRowKind::TableRow(table_row) => {
            let resolved = table_row.layout.resolve(viewport_width);
            let max_scroll = (resolved.total_width - viewport_width).max(Pixels::ZERO);
            let scroll_x = scroll_x.clamp(Pixels::ZERO, max_scroll);
            let content = table_view::render_table_row(
                table_row,
                selected,
                render_context,
                theme,
                viewport_width,
                scroll_x,
                chip_widths,
                window,
                cx,
            );
            render_table_viewport(
                content,
                row.block,
                (row.block.0 << 32) | table_row.row_index as u64,
                viewport_width,
                resolved.total_width,
                scroll_x,
                table_row.row_index + 1 == table_row.row_count,
                theme,
                editor,
            )
        }
        DisplayRowKind::TableBand(band) => {
            let resolved = band.layout.resolve(viewport_width);
            let max_scroll = (resolved.total_width - viewport_width).max(Pixels::ZERO);
            let scroll_x = scroll_x.clamp(Pixels::ZERO, max_scroll);
            let content = table_view::render_table_band(
                band,
                selected,
                render_context,
                theme,
                viewport_width,
                scroll_x,
                chip_widths,
                window,
                cx,
            );
            render_table_viewport(
                content,
                row.block,
                (row.block.0 << 32) | band.start_row as u64,
                viewport_width,
                resolved.total_width,
                scroll_x,
                band.end_row == band.row_count,
                theme,
                editor,
            )
        }
        DisplayRowKind::ListItem { node, flow, spaced } => div()
            .when(*spaced, |this| this.pt(px(4.)))
            .child(node.render_with_id(
                ElementId::NamedInteger("rich-text-list-item".into(), row_key(row.block, row.slot)),
                *flow,
                render_context,
                window,
                cx,
            ))
            .into_any_element(),
        DisplayRowKind::TaskItem {
            item,
            index,
            spaced,
        } => render_task_item(
            row.block,
            *index,
            item,
            *spaced,
            render_context,
            theme,
            editor,
            window,
            cx,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn render_table_viewport(
    content: AnyElement,
    block: BlockId,
    key: u64,
    viewport_width: Pixels,
    total_width: Pixels,
    scroll_x: Pixels,
    show_scroll_indicator: bool,
    theme: &AppTheme,
    editor: &gpui_kit::WeakEntity<RichTextEditor>,
) -> AnyElement {
    let max_scroll = (total_width - viewport_width).max(Pixels::ZERO);
    let scroll_x = scroll_x.clamp(Pixels::ZERO, max_scroll);
    let scroll_editor = editor.clone();
    let mut viewport = div()
        .id(("rich-text-table-viewport", key))
        .relative()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .on_scroll(move |event: &ScrollEvent, window, cx| {
            let delta = event.delta.pixel_delta_for_viewport(
                window.line_height(),
                size(viewport_width, viewport_width),
            );
            let horizontal_delta = if delta.x != Pixels::ZERO && delta.x.abs() > delta.y.abs() {
                -delta.x
            } else if event.modifiers.shift && delta.y != Pixels::ZERO {
                -delta.y
            } else {
                return;
            };
            if max_scroll <= px(0.5) {
                return;
            }
            let result = scroll_editor.update(cx, |editor, cx| {
                let current = editor
                    .table_scroll_x
                    .get(&block)
                    .copied()
                    .unwrap_or(Pixels::ZERO)
                    .clamp(Pixels::ZERO, max_scroll);
                let target = (current + horizontal_delta).clamp(Pixels::ZERO, max_scroll);
                editor.table_scroll_x.insert(block, target);
                if (target - current).abs() > px(0.5) {
                    cx.notify();
                }
            });
            if let Err(error) = result {
                tracing::trace!(error = %error, "rich text table scroll ignored");
                return;
            }
            cx.stop_propagation();
        })
        .child(content);
    if show_scroll_indicator
        && let Some(indicator) =
            table_view::render_table_scroll_indicator(viewport_width, total_width, scroll_x, theme)
    {
        viewport = viewport.child(indicator);
    }
    viewport.into_any_element()
}

impl Render for RichTextEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (render_context, theme) = self.render_context(cx);
        let selected_cells =
            table::cell_selection(self.session.document(), &self.session.selection());
        let weak = cx.entity().downgrade();
        let drag_weak = weak.clone();
        let drop_weak = weak.clone();
        let list_state = self.list_state.clone();
        let rendered = self.rendered.clone();
        let selected_cells = Rc::new(selected_cells);
        let table_selection = selected_cells.clone();
        let viewport_width = self.viewport_width;
        let table_scroll = self.table_scroll_x.clone();
        let chip_widths = self.chip_widths.clone();
        let content = if self.content_sized {
            let mut column = div().w_full().flex().flex_col();
            for row in rendered.rows.iter() {
                column = column.child(render_display_row(
                    row,
                    &render_context,
                    &theme,
                    &weak,
                    table_selection.as_ref(),
                    viewport_width,
                    &table_scroll,
                    &chip_widths,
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
                let Some(row) = listed.rows.get(index) else {
                    return div().into_any_element();
                };
                render_display_row(
                    row,
                    &list_context,
                    &list_theme,
                    &list_weak,
                    &list_selection,
                    viewport_width,
                    &table_scroll,
                    &chip_widths,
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
            .when(!self.content_sized, |editor| {
                let list_state = list_state.clone();
                editor.size_full().on_scroll(move |event, window, cx| {
                    let delta = event.delta.pixel_delta(window.line_height());
                    let max_y = list_state.max_offset_for_scrollbar().y;
                    let top = list_state.logical_scroll_top();
                    let overflows =
                        max_y > px(0.) || top.item_ix > 0 || top.offset_in_item > px(0.);
                    let vertical = delta.y.abs() >= delta.x.abs() && delta.y != px(0.);
                    let touch_gesture =
                        matches!(event.touch_phase, TouchPhase::Started | TouchPhase::Moved)
                            && delta.y.abs() >= delta.x.abs();
                    if overflows && (vertical || touch_gesture) {
                        cx.stop_propagation();
                    }
                })
            })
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
                selected_cells,
            })
            .test_support()
    }
}

struct EditorElement {
    editor: Entity<RichTextEditor>,
    content: Option<AnyElement>,
    selected_cells: Rc<Option<(BlockId, Vec<u32>)>>,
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
            editor.selection_decorations(
                theme.colors.state.selected,
                self.selected_cells.as_ref().as_ref(),
            )
        });
        let (_, geometry) = collect_leaf_geometry(decorations, || content.prepaint(window, cx));
        let clip = window.content_mask().bounds.intersect(&bounds);
        let needs_notify = self.editor.update(cx, |editor, cx| {
            editor.geometry = geometry;
            let width_changed = editor.set_viewport_bounds(bounds);
            editor.update_caret_bounds(clip, cx);
            editor.update_tracked_reference_bounds(clip, cx);
            width_changed || editor.reveal_caret_in_scroll()
        });
        if needs_notify {
            let editor = self.editor.clone();
            window.defer(cx, move |_window, cx| {
                editor.update(cx, |_, cx| cx.notify());
            });
        }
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

#[cfg(test)]
fn selection_decorations(
    session: &EditSession,
    selection: &Selection,
    color: Hsla,
) -> HashMap<u64, Vec<(std::ops::Range<usize>, Hsla)>> {
    let selected_cells = table::cell_selection(session.document(), selection);
    selection_decorations_with_cells(session, selection, color, selected_cells.as_ref())
}

fn selection_decorations_with_cells(
    session: &EditSession,
    selection: &Selection,
    color: Hsla,
    selected_cells: Option<&(BlockId, Vec<u32>)>,
) -> HashMap<u64, Vec<(std::ops::Range<usize>, Hsla)>> {
    let document = session.document();
    let mut decorations: HashMap<u64, Vec<(std::ops::Range<usize>, Hsla)>> = HashMap::new();
    if let Some((block_id, leaves)) = selected_cells {
        let Some(block) = document.block(*block_id) else {
            return decorations;
        };
        for &leaf_index in leaves {
            if let Some(leaf) = block.content.leaf(leaf_index) {
                let len = session
                    .projection_for(*block_id, leaf_index, leaf, false, false)
                    .text
                    .len();
                if len > 0 {
                    decorations
                        .entry(leaf_key(*block_id, leaf_index))
                        .or_default()
                        .push((0..len, color));
                }
            }
        }
        return decorations;
    }
    let mut by_block: HashMap<BlockId, HashMap<u32, std::ops::Range<usize>>> = HashMap::new();
    for (block, leaf, range) in selection_ranges(document, selection) {
        by_block.entry(block).or_default().insert(leaf, range);
    }
    for (block_id, leaves) in by_block {
        let Some(block) = document.block(block_id) else {
            continue;
        };
        let heading = matches!(block.content(), BlockContent::Heading { .. });
        let code = matches!(block.content(), BlockContent::CodeBlock { .. });
        let mut leaf_index = 0u32;
        block.content.visit_leaves(&mut |leaf| {
            if let Some(range) = leaves.get(&leaf_index) {
                let projection = session.projection_for(block_id, leaf_index, leaf, heading, code);
                let coordinate = projection.coordinate_range_for_source(range);
                if coordinate.start < coordinate.end {
                    decorations
                        .entry(leaf_key(block_id, leaf_index))
                        .or_default()
                        .push((coordinate, color));
                }
            }
            leaf_index += 1;
        });
    }
    decorations
}

fn app_theme(cx: &App) -> AppTheme {
    cx.try_global::<AppTheme>().cloned().unwrap_or_else(|| {
        ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)
    })
}

fn viewport_chip_max_width(viewport_width: Pixels) -> Option<Pixels> {
    if viewport_width <= Pixels::ZERO {
        None
    } else {
        Some((viewport_width - px(16.)).max(px(80.)).min(viewport_width))
    }
}

fn build_rendered(session: &EditSession, theme: &AppTheme) -> RenderedDocument {
    let mut rendered = RenderedDocument::default();
    let block_count = session.document().blocks.len();
    for (index, block) in session.document().blocks.iter().enumerate() {
        let rows = rows_for_block(
            session,
            block,
            index + 1 == block_count,
            &mut rendered.table_metrics,
            theme,
        );
        let start = rendered.rows.len();
        let count = rows.len();
        rendered.rows.extend(rows);
        rendered.block_rows.push(start..start + count);
    }
    assign_flows(&mut rendered.rows);
    rendered
}

fn rows_for_block(
    session: &EditSession,
    block: &Block,
    is_last_block: bool,
    table_metrics: &mut HashMap<BlockId, table_view::TableColumnMetrics>,
    theme: &AppTheme,
) -> Vec<Rc<DisplayRow>> {
    match block.content() {
        BlockContent::Table(grid) if !needs_html(block.content()) => {
            build_table_rows(session, block.id, grid, is_last_block, table_metrics, theme)
        }
        BlockContent::Table(grid) => build_table_bands(session, block, grid, table_metrics, theme),
        BlockContent::List(list) if list.items.iter().any(|item| item.checked.is_some()) => {
            build_task_rows(session, block.id, list, theme)
        }
        BlockContent::List(list) => build_list_rows(session, block.id, list, is_last_block, theme),
        _ => vec![kit_row(session, block, theme)],
    }
}

fn kit_row(session: &EditSession, block: &Block, theme: &AppTheme) -> Rc<DisplayRow> {
    let mut counter = 0;
    let node = kit_block(
        Some(session),
        block.content(),
        block.id,
        &mut counter,
        theme,
    );
    let flow = FlowPosition::at(&[&node], 0, true);
    Rc::new(DisplayRow {
        block: block.id,
        slot: 0,
        leaf_range: 0..counter,
        kind: DisplayRowKind::Kit {
            node,
            flow,
            key: FlowKey::unresolved(),
        },
    })
}

fn build_list_rows(
    session: &EditSession,
    block_id: BlockId,
    list: &List,
    is_last_block: bool,
    theme: &AppTheme,
) -> Vec<Rc<DisplayRow>> {
    let mut rows = Vec::with_capacity(list.items.len());
    let mut counter = 0;
    let last = list.items.len().saturating_sub(1);
    for (index, item) in list.items.iter().enumerate() {
        let leaf_start = counter;
        let item_node = kit_list_item(
            Some(session),
            item,
            block_id,
            &mut counter,
            list.spread,
            theme,
        );
        let node = BlockNode::List {
            children: vec![item_node],
            ordered: list.ordered,
            start: Some(list.start.saturating_add(index as u32)),
            span: None,
        };
        let suppress_gap = index < last || is_last_block;
        let flow = FlowPosition::at(&[&node], 0, suppress_gap).first(index == 0);
        rows.push(Rc::new(DisplayRow {
            block: block_id,
            slot: index as u32,
            leaf_range: leaf_start..counter,
            kind: DisplayRowKind::ListItem {
                node,
                flow,
                spaced: index > 0,
            },
        }));
    }
    rows
}

fn build_task_rows(
    session: &EditSession,
    block_id: BlockId,
    list: &List,
    theme: &AppTheme,
) -> Vec<Rc<DisplayRow>> {
    let mut rows = Vec::with_capacity(list.items.len());
    let mut counter = 0;
    for (index, item) in list.items.iter().enumerate() {
        let leaf = counter;
        let nodes: Vec<BlockNode> = item
            .children
            .iter()
            .map(|child| kit_block(Some(session), child, block_id, &mut counter, theme))
            .collect();
        rows.push(Rc::new(DisplayRow {
            block: block_id,
            slot: index as u32,
            leaf_range: leaf..counter,
            kind: DisplayRowKind::TaskItem {
                item: RenderedTaskItem {
                    checked: item.checked == Some(true),
                    leaf,
                    nodes,
                },
                index,
                spaced: index > 0,
            },
        }));
    }
    rows
}

fn projected_table_paragraph(
    session: &EditSession,
    block_id: BlockId,
    grid: &TableGrid,
    offsets: &[u32],
    row_index: usize,
    cell_index: usize,
    paragraph_index: usize,
) -> String {
    let Some(row) = grid.rows.get(row_index) else {
        return String::new();
    };
    let Some(cell) = row.cells.get(cell_index) else {
        return String::new();
    };
    let Some(paragraph) = cell.paragraphs.get(paragraph_index) else {
        return String::new();
    };
    let prior: u32 = row
        .cells
        .iter()
        .take(cell_index)
        .map(|cell| cell.paragraphs.len() as u32)
        .sum();
    let leaf = offsets
        .get(row_index)
        .copied()
        .unwrap_or(0)
        .saturating_add(prior)
        .saturating_add(paragraph_index as u32);
    session
        .projection_for(block_id, leaf, paragraph, false, false)
        .visual
        .clone()
}

fn range_has_composition(
    session: &EditSession,
    block_id: BlockId,
    leaf_range: &Range<u32>,
) -> bool {
    session.composition().is_some_and(|composition| {
        composition.position.block == block_id && leaf_range.contains(&composition.position.leaf)
    })
}

fn build_table_rows(
    session: &EditSession,
    block_id: BlockId,
    grid: &TableGrid,
    is_last_block: bool,
    table_metrics: &mut HashMap<BlockId, table_view::TableColumnMetrics>,
    theme: &AppTheme,
) -> Vec<Rc<DisplayRow>> {
    let cached_index = grid.layout_index().ok();
    let fallback_offsets;
    let offsets: &[u32] = match &cached_index {
        Some(index) => &index.row_leaf_offsets,
        None => {
            fallback_offsets = table_row_leaf_offsets(grid);
            &fallback_offsets
        }
    };
    let metrics = table_view::TableColumnMetrics::from_grid_projected(
        grid,
        |row_index, cell_index, paragraph_index, _| {
            projected_table_paragraph(
                session,
                block_id,
                grid,
                offsets,
                row_index,
                cell_index,
                paragraph_index,
            )
        },
    );
    let layout = metrics.layout();
    table_metrics.insert(block_id, metrics);
    let row_count = grid.rows.len();
    grid.rows
        .iter()
        .enumerate()
        .map(|(row_index, row)| {
            build_table_row(
                session,
                block_id,
                row,
                row_index,
                row_count,
                offsets.get(row_index).copied().unwrap_or(0),
                row_index + 1 == row_count && !is_last_block,
                layout.clone(),
                theme,
            )
        })
        .collect()
}

fn build_table_row(
    session: &EditSession,
    block_id: BlockId,
    row: &TableRow,
    row_index: usize,
    row_count: usize,
    leaf_start: u32,
    bottom_gap: bool,
    layout: Arc<table_view::TableColumnLayout>,
    theme: &AppTheme,
) -> Rc<DisplayRow> {
    let mut leaf = leaf_start;
    let mut cells = Vec::with_capacity(row.cells.len());
    for (cell_index, cell) in row.cells.iter().enumerate() {
        let cell_start = leaf;
        let mut paragraphs = Vec::with_capacity(cell.paragraphs.len());
        for paragraph in &cell.paragraphs {
            paragraphs.push(BlockNode::Paragraph(kit_paragraph(
                Some(session),
                paragraph,
                block_id,
                leaf,
                false,
                theme,
            )));
            leaf += 1;
        }
        cells.push(table_view::TableRowCell {
            header: cell.header,
            align: grid_column_align(row, cell_index),
            leaf_range: cell_start..leaf,
            paragraphs,
        });
    }
    let leaf_range = leaf_start..leaf;
    let has_composition = range_has_composition(session, block_id, &leaf_range);
    Rc::new(DisplayRow {
        block: block_id,
        slot: row_index as u32,
        leaf_range,
        kind: DisplayRowKind::TableRow(table_view::TableRowRender {
            block: block_id,
            row_index,
            row_count,
            bottom_gap,
            row_revision: row.revision,
            has_composition,
            layout,
            cells,
        }),
    })
}

fn grid_column_align(row: &TableRow, cell_index: usize) -> Option<Align> {
    row.cells.get(cell_index).and_then(|cell| cell.align)
}

fn build_table_bands(
    session: &EditSession,
    block: &Block,
    grid: &TableGrid,
    table_metrics: &mut HashMap<BlockId, table_view::TableColumnMetrics>,
    theme: &AppTheme,
) -> Vec<Rc<DisplayRow>> {
    let Ok(index) = grid.layout_index() else {
        return vec![kit_row(session, block, theme)];
    };
    let Ok(map) = table::table_map(grid) else {
        return vec![kit_row(session, block, theme)];
    };
    let columns = table_view::table_cell_columns(grid, &map);
    let offsets = &index.row_leaf_offsets;
    let metrics = table_view::TableColumnMetrics::from_grid_mapped(
        grid,
        map.width,
        &columns,
        |row_index, cell_index, paragraph_index, _| {
            projected_table_paragraph(
                session,
                block.id,
                grid,
                offsets,
                row_index,
                cell_index,
                paragraph_index,
            )
        },
    );
    let layout = metrics.layout();
    table_metrics.insert(block.id, metrics);
    let bands = table_view::table_bands(grid);
    bands
        .into_iter()
        .enumerate()
        .map(|(band_index, (start, end))| {
            build_table_band(
                session,
                block.id,
                grid,
                &map,
                &columns,
                offsets,
                start,
                end,
                band_index,
                layout.clone(),
                theme,
            )
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn build_table_band(
    session: &EditSession,
    block_id: BlockId,
    grid: &TableGrid,
    map: &table::TableMap,
    columns: &[Vec<usize>],
    offsets: &[u32],
    start: usize,
    end: usize,
    band_index: usize,
    layout: Arc<table_view::TableColumnLayout>,
    theme: &AppTheme,
) -> Rc<DisplayRow> {
    let leaf_start = offsets.get(start).copied().unwrap_or(0);
    let leaf_end = offsets.get(end).copied().unwrap_or(leaf_start);
    let mut cells = Vec::new();
    let mut row_revisions = Vec::with_capacity(end.saturating_sub(start));
    for row_index in start..end {
        let Some(row) = grid.rows.get(row_index) else {
            continue;
        };
        row_revisions.push(row.revision);
        let mut leaf = offsets.get(row_index).copied().unwrap_or(0);
        for (cell_index, cell) in row.cells.iter().enumerate() {
            let cell_start = leaf;
            let mut paragraphs = Vec::with_capacity(cell.paragraphs.len());
            for paragraph in &cell.paragraphs {
                paragraphs.push(BlockNode::Paragraph(kit_paragraph(
                    Some(session),
                    paragraph,
                    block_id,
                    leaf,
                    false,
                    theme,
                )));
                leaf += 1;
            }
            let column = columns
                .get(row_index)
                .and_then(|row| row.get(cell_index))
                .copied()
                .unwrap_or(cell_index);
            let role = match (cell.header, row_index) {
                (true, 0) => Role::ColumnHeader,
                (true, _) => Role::RowHeader,
                (false, _) => Role::Cell,
            };
            cells.push(table_view::TableBandCell {
                row: row_index,
                column,
                col_span: u16::try_from(cell.col_span as usize).unwrap_or(u16::MAX),
                row_span: u16::try_from(cell.row_span as usize).unwrap_or(u16::MAX),
                header: cell.header,
                role,
                paragraphs,
                leaf_range: cell_start..leaf,
            });
        }
    }
    let leaf_range = leaf_start..leaf_end;
    let has_composition = range_has_composition(session, block_id, &leaf_range);
    Rc::new(DisplayRow {
        block: block_id,
        slot: band_index as u32,
        leaf_range,
        kind: DisplayRowKind::TableBand(table_view::TableBandRender {
            block: block_id,
            width: map.width,
            row_count: grid.rows.len(),
            start_row: start,
            end_row: end,
            row_revisions,
            has_composition,
            layout,
            cells,
        }),
    })
}

fn rebuild_table_rows_incremental(
    rendered: &mut RenderedDocument,
    session: &EditSession,
    block_index: usize,
    block: &Block,
    grid: &TableGrid,
    theme: &AppTheme,
) -> Option<Vec<RowUpdate>> {
    let old_range = rendered.block_rows.get(block_index)?.clone();
    if old_range.len() != grid.rows.len() {
        return None;
    }
    let columns = grid
        .rows
        .iter()
        .map(|row| row.cells.len())
        .max()
        .unwrap_or(0)
        .max(grid.column_aligns.len());
    let metrics = rendered.table_metrics.get_mut(&block.id)?;
    if metrics.row_count() != grid.rows.len() || metrics.columns() != columns {
        return None;
    }
    let cached_index = grid.layout_index().ok();
    let fallback_offsets;
    let offsets: &[u32] = match &cached_index {
        Some(index) => &index.row_leaf_offsets,
        None => {
            fallback_offsets = table_row_leaf_offsets(grid);
            &fallback_offsets
        }
    };
    let old_rows = rendered.rows.get(old_range.clone())?;
    let mut changed_rows: Vec<(usize, bool)> = Vec::new();
    let mut layout_changed = false;
    for (row_index, old_row) in old_rows.iter().enumerate() {
        let DisplayRowKind::TableRow(table) = &old_row.kind else {
            return None;
        };
        let expected_leaves = (offsets.get(row_index + 1).copied().unwrap_or(0)
            - offsets.get(row_index).copied().unwrap_or(0)) as usize;
        if old_row.leaf_range.len() != expected_leaves {
            return None;
        }
        let row = grid.rows.get(row_index)?;
        if row.cells.len() != table.cells.len() {
            return None;
        }
        let currently_composing = range_has_composition(session, block.id, &old_row.leaf_range);
        if row.revision == table.row_revision && !table.has_composition && !currently_composing {
            continue;
        }
        if metrics.update_row(row_index, row, None, |cell_index, paragraph_index, _| {
            projected_table_paragraph(
                session,
                block.id,
                grid,
                offsets,
                row_index,
                cell_index,
                paragraph_index,
            )
        }) {
            layout_changed = true;
        }
        changed_rows.push((row_index, table.bottom_gap));
    }
    let layout = metrics.layout();
    if layout_changed {
        let mut changed_set = vec![false; grid.rows.len()];
        for &(row_index, bottom_gap) in &changed_rows {
            if let Some(flag) = changed_set.get_mut(row_index) {
                *flag = true;
            }
            let row = grid.rows.get(row_index)?;
            let slot = old_range.start + row_index;
            rendered.rows[slot] = build_table_row(
                session,
                block.id,
                row,
                row_index,
                grid.rows.len(),
                offsets.get(row_index).copied().unwrap_or(0),
                bottom_gap,
                layout.clone(),
                theme,
            );
        }
        for (row_index, changed) in changed_set.into_iter().enumerate() {
            if changed {
                continue;
            }
            let slot = old_range.start + row_index;
            if let Some(entry) = rendered.rows.get_mut(slot)
                && let DisplayRowKind::TableRow(table) = &mut Rc::make_mut(entry).kind
            {
                table.layout = layout.clone();
            }
        }
        return Some(vec![RowUpdate::Remeasure(old_range)]);
    }
    let mut updates = Vec::with_capacity(changed_rows.len());
    for (row_index, bottom_gap) in changed_rows {
        let row = grid.rows.get(row_index)?;
        let slot = old_range.start + row_index;
        rendered.rows[slot] = build_table_row(
            session,
            block.id,
            row,
            row_index,
            grid.rows.len(),
            offsets.get(row_index).copied().unwrap_or(0),
            bottom_gap,
            layout.clone(),
            theme,
        );
        updates.push(RowUpdate::Remeasure(slot..slot + 1));
    }
    Some(updates)
}

fn rebuild_table_bands_incremental(
    rendered: &mut RenderedDocument,
    session: &EditSession,
    block_index: usize,
    block: &Block,
    grid: &TableGrid,
    theme: &AppTheme,
) -> Option<Vec<RowUpdate>> {
    let old_range = rendered.block_rows.get(block_index)?.clone();
    let bands = table_view::table_bands(grid);
    if old_range.len() != bands.len() {
        return None;
    }
    let index = grid.layout_index().ok()?;
    let map = table::table_map(grid).ok()?;
    let metrics = rendered.table_metrics.get_mut(&block.id)?;
    if metrics.row_count() != grid.rows.len() || metrics.columns() != map.width {
        return None;
    }
    let columns = table_view::table_cell_columns(grid, &map);
    let offsets = &index.row_leaf_offsets;
    let old_rows = rendered.rows.get(old_range.clone())?;
    let mut changed_bands: Vec<(usize, usize, usize)> = Vec::new();
    let mut layout_changed = false;
    for (band_index, ((start, end), old_row)) in bands.iter().zip(old_rows.iter()).enumerate() {
        let DisplayRowKind::TableBand(band) = &old_row.kind else {
            return None;
        };
        if band.start_row != *start || band.end_row != *end || band.width != map.width {
            return None;
        }
        let leaf_count = (offsets.get(*end).copied().unwrap_or(0)
            - offsets.get(*start).copied().unwrap_or(0)) as usize;
        if band.leaf_range_len() != leaf_count {
            return None;
        }
        let currently_composing = range_has_composition(session, block.id, &old_row.leaf_range);
        let mut band_changed = band.has_composition || currently_composing;
        for (offset, row_index) in (*start..*end).enumerate() {
            let row = grid.rows.get(row_index)?;
            let old_revision = band.row_revisions.get(offset).copied();
            if old_revision != Some(row.revision) || band.has_composition || currently_composing {
                band_changed = true;
                if metrics.update_row(
                    row_index,
                    row,
                    columns.get(row_index).map(Vec::as_slice),
                    |cell_index, paragraph_index, _| {
                        projected_table_paragraph(
                            session,
                            block.id,
                            grid,
                            offsets,
                            row_index,
                            cell_index,
                            paragraph_index,
                        )
                    },
                ) {
                    layout_changed = true;
                }
            }
        }
        if band_changed {
            changed_bands.push((band_index, *start, *end));
        }
    }
    let layout = metrics.layout();
    if layout_changed {
        let mut changed_set = vec![false; bands.len()];
        for &(band_index, start, end) in &changed_bands {
            if let Some(flag) = changed_set.get_mut(band_index) {
                *flag = true;
            }
            let slot = old_range.start + band_index;
            rendered.rows[slot] = build_table_band(
                session,
                block.id,
                grid,
                &map,
                &columns,
                offsets,
                start,
                end,
                band_index,
                layout.clone(),
                theme,
            );
        }
        for (band_index, changed) in changed_set.into_iter().enumerate() {
            if changed {
                continue;
            }
            let slot = old_range.start + band_index;
            if let Some(entry) = rendered.rows.get_mut(slot)
                && let DisplayRowKind::TableBand(band) = &mut Rc::make_mut(entry).kind
            {
                band.layout = layout.clone();
            }
        }
        return Some(vec![RowUpdate::Remeasure(old_range)]);
    }
    let mut updates = Vec::with_capacity(changed_bands.len());
    for (band_index, start, end) in changed_bands {
        let slot = old_range.start + band_index;
        rendered.rows[slot] = build_table_band(
            session,
            block.id,
            grid,
            &map,
            &columns,
            offsets,
            start,
            end,
            band_index,
            layout.clone(),
            theme,
        );
        updates.push(RowUpdate::Remeasure(slot..slot + 1));
    }
    Some(updates)
}

fn table_row_leaf_offsets(grid: &TableGrid) -> Vec<u32> {
    let mut offsets = Vec::with_capacity(grid.rows.len() + 1);
    let mut leaf = 0;
    for row in &grid.rows {
        offsets.push(leaf);
        leaf += row
            .cells
            .iter()
            .map(|cell| cell.paragraphs.len() as u32)
            .sum::<u32>();
    }
    offsets.push(leaf);
    offsets
}

fn assign_flows(rows: &mut [Rc<DisplayRow>]) {
    let last_row = rows.len().saturating_sub(1);
    let mut previous = Some(PrevFlow::Start);
    let mut previous_node: Option<&BlockNode> = None;
    let mut updates: Vec<(usize, FlowKey, FlowPosition)> = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let DisplayRowKind::Kit { node, key, .. } = &row.kind else {
            previous = Some(PrevFlow::Other);
            previous_node = None;
            continue;
        };
        let is_last = index == last_row;
        let flow_key = FlowKey {
            last: is_last,
            previous,
        };
        if *key != flow_key {
            let flow = match previous_node {
                Some(previous_node) => FlowPosition::at(&[previous_node, node], 1, is_last),
                None if previous == Some(PrevFlow::Start) => FlowPosition::at(&[node], 0, is_last),
                None => FlowPosition::at(&[node], 0, is_last).first(false),
            };
            updates.push((index, flow_key, flow));
        }
        previous = Some(match node {
            BlockNode::Heading { level, .. } => PrevFlow::Heading(*level),
            BlockNode::HorizontalRule { .. } => PrevFlow::Rule,
            _ => PrevFlow::Other,
        });
        previous_node = Some(node);
    }
    for (index, flow_key, flow) in updates {
        if let Some(row) = rows.get_mut(index)
            && let DisplayRowKind::Kit {
                flow: slot,
                key: slot_key,
                ..
            } = &mut Rc::make_mut(row).kind
        {
            *slot = flow;
            *slot_key = flow_key;
        }
    }
}

fn rebuild_table_display_row(
    rendered: &mut RenderedDocument,
    session: &EditSession,
    block: &Block,
    theme: &AppTheme,
) -> Option<RowUpdate> {
    let composition = session.composition()?;
    if composition.position.block != block.id {
        return None;
    }
    let block_index = session.document().index_of(block.id)?;
    let range = rendered.block_rows.get(block_index)?.clone();
    let slot = range.clone().find(|index| {
        rendered
            .rows
            .get(*index)
            .is_some_and(|row| row.leaf_range.contains(&composition.position.leaf))
    })?;
    let old = rendered.rows.get(slot)?.clone();
    match &old.kind {
        DisplayRowKind::TableRow(table) => {
            let BlockContent::Table(grid) = block.content() else {
                return None;
            };
            let row = grid.rows.get(table.row_index)?;
            let replacement = build_table_row(
                session,
                block.id,
                row,
                table.row_index,
                grid.rows.len(),
                old.leaf_range.start,
                table.bottom_gap,
                table.layout.clone(),
                theme,
            );
            rendered.rows[slot] = replacement;
            Some(RowUpdate::Remeasure(slot..slot + 1))
        }
        DisplayRowKind::TableBand(band) => {
            let BlockContent::Table(grid) = block.content() else {
                return None;
            };
            let index = grid.layout_index().ok()?;
            let map = table::table_map(grid).ok()?;
            let columns = table_view::table_cell_columns(grid, &map);
            let offsets = &index.row_leaf_offsets;
            let replacement = build_table_band(
                session,
                block.id,
                grid,
                &map,
                &columns,
                offsets,
                band.start_row,
                band.end_row,
                old.slot as usize,
                band.layout.clone(),
                theme,
            );
            rendered.rows[slot] = replacement;
            Some(RowUpdate::Remeasure(slot..slot + 1))
        }
        DisplayRowKind::Kit { .. }
        | DisplayRowKind::ListItem { .. }
        | DisplayRowKind::TaskItem { .. } => None,
    }
}

fn rebuild_block_rows(
    rendered: &mut RenderedDocument,
    session: &EditSession,
    block: BlockId,
    theme: &AppTheme,
) -> Option<(Range<usize>, usize)> {
    let index = session.document().index_of(block)?;
    let source = session.document().blocks.get(index)?;
    let old_range = rendered
        .block_rows
        .get(index)
        .cloned()
        .unwrap_or_else(|| rendered.rows.len()..rendered.rows.len());
    let rows = rows_for_block(
        session,
        source,
        index + 1 == session.document().blocks.len(),
        &mut rendered.table_metrics,
        theme,
    );
    let count = rows.len();
    rendered.rows.splice(old_range.clone(), rows);
    if let Some(slot) = rendered.block_rows.get_mut(index) {
        *slot = old_range.start..old_range.start + count;
    }
    let delta = count as isize - old_range.len() as isize;
    for range in rendered.block_rows.iter_mut().skip(index + 1) {
        *range = shift_range(range, delta);
    }
    assign_flows(&mut rendered.rows);
    Some((old_range, count))
}

fn rebuild_rendered_blocks(
    rendered: &mut RenderedDocument,
    session: &EditSession,
    splices: &[Splice],
    theme: &AppTheme,
) -> Vec<RowUpdate> {
    let mut updates = Vec::with_capacity(splices.len());
    let mut structure_changed = false;
    for splice in splices {
        if splice.removed == 1
            && splice.inserted == 1
            && let Some(block) = session.document().blocks.get(splice.at)
            && let BlockContent::Table(grid) = block.content()
        {
            let incremental = if needs_html(block.content()) {
                rebuild_table_bands_incremental(rendered, session, splice.at, block, grid, theme)
            } else {
                rebuild_table_rows_incremental(rendered, session, splice.at, block, grid, theme)
            };
            if let Some(table_updates) = incremental {
                updates.extend(table_updates);
                continue;
            }
        }
        let old_start = rendered
            .block_rows
            .get(splice.at)
            .map(|range| range.start)
            .unwrap_or(rendered.rows.len());
        let old_end = if splice.removed > 0 {
            rendered
                .block_rows
                .get(splice.at + splice.removed - 1)
                .map(|range| range.end)
                .unwrap_or(rendered.rows.len())
        } else {
            old_start
        };
        let old_range = old_start..old_end;
        let mut rows = Vec::new();
        let mut ranges = Vec::new();
        let block_count = session.document().blocks.len();
        for (offset, block) in session
            .document()
            .blocks
            .iter()
            .skip(splice.at)
            .take(splice.inserted)
            .enumerate()
        {
            let block_rows = rows_for_block(
                session,
                block,
                splice.at + offset + 1 == block_count,
                &mut rendered.table_metrics,
                theme,
            );
            let start = old_range.start + rows.len();
            let count = block_rows.len();
            rows.extend(block_rows);
            ranges.push(start..start + count);
        }
        let count = rows.len();
        rendered.rows.splice(old_range.clone(), rows);
        rendered
            .block_rows
            .splice(splice.at..splice.at + splice.removed, ranges);
        let delta = count as isize - old_range.len() as isize;
        for range in rendered
            .block_rows
            .iter_mut()
            .skip(splice.at + splice.inserted)
        {
            *range = shift_range(range, delta);
        }
        updates.push(if count == old_range.len() {
            RowUpdate::Remeasure(old_range)
        } else {
            RowUpdate::Splice {
                range: old_range,
                count,
            }
        });
        structure_changed = true;
    }
    if structure_changed {
        assign_flows(&mut rendered.rows);
    }
    updates
}

fn row_key(block: BlockId, slot: u32) -> u64 {
    block.0.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ u64::from(slot)
}

fn shift_range(range: &Range<usize>, delta: isize) -> Range<usize> {
    let start = (range.start as isize + delta).max(0) as usize;
    let end = (range.end as isize + delta).max(0) as usize;
    start..end
}

fn kit_block(
    session: Option<&EditSession>,
    content: &BlockContent,
    block_id: BlockId,
    counter: &mut u32,
    theme: &AppTheme,
) -> BlockNode {
    match content {
        BlockContent::Paragraph(leaf) => {
            let index = *counter;
            *counter += 1;
            BlockNode::Paragraph(kit_paragraph(session, leaf, block_id, index, false, theme))
        }
        BlockContent::Heading { level, text } => {
            let index = *counter;
            *counter += 1;
            BlockNode::Heading {
                level: *level,
                children: kit_paragraph(session, text, block_id, index, true, theme),
                span: None,
            }
        }
        BlockContent::CodeBlock { info, text, .. } => {
            let index = *counter;
            *counter += 1;
            let display = session.and_then(|session| session.display_leaf(block_id, index));
            let code = match display {
                Some(std::borrow::Cow::Borrowed(leaf)) => leaf.text.clone(),
                Some(std::borrow::Cow::Owned(leaf)) => leaf.text,
                None => text.text.clone(),
            };
            let mut parts = info.split_whitespace();
            let lang = parts.next();
            let meta = parts.collect::<Vec<&str>>().join(" ");
            let mut block = CodeBlock::from_code(code, lang.map(ToOwned::to_owned));
            if !meta.is_empty() {
                block = block.with_meta(Some(meta.into()));
            }
            BlockNode::CodeBlock(block.with_leaf_key(leaf_key(block_id, index)))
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
                .map(|item| kit_list_item(session, item, block_id, counter, list.spread, theme))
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

fn kit_list_item(
    session: Option<&EditSession>,
    item: &ListItem,
    block_id: BlockId,
    counter: &mut u32,
    spread: bool,
    theme: &AppTheme,
) -> BlockNode {
    BlockNode::ListItem {
        children: item
            .children
            .iter()
            .map(|child| kit_block(session, child, block_id, counter, theme))
            .collect(),
        spread,
        checked: item.checked,
        task_marker: None,
        span: None,
    }
}

fn kit_paragraph(
    session: Option<&EditSession>,
    leaf: &Leaf,
    block_id: BlockId,
    index: u32,
    heading: bool,
    theme: &AppTheme,
) -> Paragraph {
    let projection = match session {
        Some(session) => session.projection_for(block_id, index, leaf, heading, false),
        None => Arc::new(crate::document::project_leaf(
            leaf,
            heading,
            false,
            &ReferenceCatalog::default(),
            true,
            |_| false,
        )),
    };
    let highlights = session
        .map(|session| session.coordinate_source_highlights(block_id, leaf, &projection))
        .unwrap_or_default();
    let mut paragraph = Paragraph::default();
    push_inline_runs(
        &mut paragraph,
        &projection,
        leaf_key(block_id, index),
        theme,
        &highlights,
    );
    paragraph.with_leaf_key(leaf_key(block_id, index))
}

fn source_highlight_color(tone: SourceHighlightTone, theme: &AppTheme) -> Hsla {
    match tone {
        SourceHighlightTone::Added => theme.surface_tint(theme.colors.status.success),
        SourceHighlightTone::Removed => theme.surface_tint(theme.colors.status.danger),
    }
}

fn push_inline_runs(
    paragraph: &mut Paragraph,
    projection: &LeafProjection,
    key: u64,
    theme: &AppTheme,
    highlights: &[(Range<usize>, SourceHighlightTone)],
) {
    let text = projection.text.as_str();
    let mut run_start = 0;
    let mut object_index = 0;
    for (offset, character) in text.char_indices() {
        if character != OBJECT_REPLACEMENT {
            continue;
        }
        if run_start < offset {
            push_text_run(paragraph, projection, run_start..offset, theme, highlights);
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
                    let tone = highlights
                        .iter()
                        .find(|(range, _)| {
                            range.start < reference.coordinate.end
                                && range.end > reference.coordinate.start
                        })
                        .map(|(_, tone)| *tone);
                    paragraph.push(reference_node(reference, key, offset, tone));
                }
            }
        }
        object_index += 1;
        run_start = offset + character.len_utf8();
    }
    if run_start < text.len() {
        push_text_run(
            paragraph,
            projection,
            run_start..text.len(),
            theme,
            highlights,
        );
    }
}

fn push_text_run(
    paragraph: &mut Paragraph,
    projection: &LeafProjection,
    range: std::ops::Range<usize>,
    theme: &AppTheme,
    highlights: &[(Range<usize>, SourceHighlightTone)],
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
    for (highlight, tone) in highlights {
        let start = highlight.start.max(range.start);
        let end = highlight.end.min(range.end);
        if start < end {
            marks.push((
                start - range.start..end - range.start,
                TextMark::default().highlight(source_highlight_color(*tone, theme)),
            ));
        }
    }
    paragraph.push(InlineNode::new(projection.text[range].to_string()).marks(marks));
}

fn reference_node(
    reference: &ProjectedReference,
    key: u64,
    offset: usize,
    highlight: Option<SourceHighlightTone>,
) -> InlineNode {
    let element_id = key ^ ((offset as u64) << 32);
    let data = ReferenceChipData {
        element_id,
        key,
        source_range: reference.source.clone(),
        category: reference.category,
        disposition: reference.disposition,
        interactive: reference.interactive,
        open_hint: reference.open_hint.clone(),
        highlight,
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
    open_hint: Option<String>,
    highlight: Option<SourceHighlightTone>,
}

struct ReferenceChipPlugin {
    active: Arc<Mutex<Option<ChipSelection>>>,
    widths: table_view::ReferenceChipWidths,
}

fn reference_chip_wrapping_text(text: &str) -> String {
    let mut wrapped = String::with_capacity(text.len() + 4);
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        wrapped.push(character);
        if matches!(character, '/' | '-' | '_' | '·')
            && characters
                .peek()
                .is_some_and(|next| !next.is_whitespace() && *next != '\u{200B}')
        {
            wrapped.push('\u{200B}');
        }
    }
    wrapped
}

fn reference_chip_tooltip_text(node: &MarkdownNode, open_hint: Option<&str>) -> String {
    let display = node.as_text();
    let raw = node.as_markdown();
    let details = if raw.is_empty() || raw == display {
        display.to_string()
    } else {
        format!("{display}\n{raw}")
    };
    match open_hint.filter(|hint| !hint.is_empty()) {
        Some(hint) if details.is_empty() => hint.to_owned(),
        Some(hint) => format!("{hint}\n{details}"),
        None => details,
    }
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
        } else if let Some(highlight) = data.highlight {
            background = source_highlight_color(highlight, &theme);
        }
        let role = if data.interactive {
            Role::Button
        } else {
            Role::Label
        };
        let max_width = self.widths.width_for(data.key);
        let wrapped = reference_chip_wrapping_text(node.as_text());
        let tooltip_text = reference_chip_tooltip_text(node, data.open_hint.as_deref());
        let broken = data.disposition == ReferenceDisposition::Broken;
        div()
            .id(ElementId::NamedInteger(
                "rich-text-reference".into(),
                data.element_id,
            ))
            .role(role)
            .aria_label(node.accessibility_name())
            .px(px(3.))
            .py(px(1.))
            .rounded(px(4.))
            .border_1()
            .border_color(border)
            .bg(background)
            .text_color(foreground)
            .whitespace_normal()
            .when_some(max_width, |this, width| this.max_w(width))
            .when(!tooltip_text.is_empty(), |this| {
                this.tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx))
            })
            .child(
                h_flex()
                    .items_center()
                    .gap(px(2.))
                    .when(broken, |row| {
                        row.child(
                            Icon::new(IconName::CircleAlert)
                                .with_size(Size::Small)
                                .text_color(theme.colors.status.danger)
                                .flex_shrink_0(),
                        )
                    })
                    .child(div().min_w_0().whitespace_normal().child(wrapped)),
            )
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
        let element_id = node
            .data::<ReferenceChipData>()
            .map_or(0, |data| data.element_id);
        div()
            .id(ElementId::NamedInteger(
                "rich-text-heading-anchor".into(),
                element_id,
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
    let trimmed = value.trim();
    if let Some(percent) = trimmed.strip_suffix('%') {
        return percent
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|percent| percent.is_finite() && *percent > 0.0)
            .map(|percent| DefiniteLength::Fraction(percent / 100.));
    }
    let number = trimmed.strip_suffix("px").unwrap_or(trimmed).trim();
    number
        .parse::<f32>()
        .ok()
        .filter(|number| number.is_finite() && *number > 0.0)
        .map(|number| DefiniteLength::Absolute(AbsoluteLength::Pixels(px(number))))
}

fn kit_table(
    session: Option<&EditSession>,
    grid: &TableGrid,
    block_id: BlockId,
    counter: &mut u32,
    theme: &AppTheme,
) -> Table {
    let empty = Leaf::default();
    let rows: Vec<Vec<Paragraph>> = grid
        .rows
        .iter()
        .map(|row| {
            row.cells
                .iter()
                .map(|cell| {
                    let index = *counter;
                    *counter += cell.paragraphs.len() as u32;
                    let leaf = cell.paragraphs.first().unwrap_or(&empty);
                    kit_paragraph(session, leaf, block_id, index, false, theme)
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

fn render_task_item(
    block_id: BlockId,
    item_index: usize,
    item: &RenderedTaskItem,
    spaced: bool,
    render_context: &RenderContext,
    theme: &AppTheme,
    editor: &gpui_kit::WeakEntity<RichTextEditor>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let weak = editor.clone();
    let toggle_block = block_id;
    let toggle_leaf = item.leaf;
    let mut row = div()
        .flex()
        .items_start()
        .gap_2()
        .when(spaced, |this| this.pt(px(4.)));
    row = row.child(
        div()
            .id(("rich-text-task", (block_id.0 << 32) | item_index as u64))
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
                (block_id.0 << 32) | (item_index as u64) << 16 | child_index as u64,
            ),
            flow,
            render_context,
            window,
            cx,
        ));
    }
    row.child(children).into_any_element()
}

fn plain_rejects(command: &EditorCommand) -> bool {
    matches!(
        command,
        EditorCommand::ToggleMark(_)
            | EditorCommand::SetBlockType(_)
            | EditorCommand::ToggleQuote
            | EditorCommand::ToggleList(_)
            | EditorCommand::SetAlignment(_)
            | EditorCommand::ToggleTask
            | EditorCommand::InsertImage { .. }
            | EditorCommand::InsertTable { .. }
            | EditorCommand::Table(_)
    )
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
    if rows == 0
        || columns == 0
        || columns > table::MAX_TABLE_COLUMNS
        || rows
            .checked_mul(columns)
            .is_none_or(|total| total > table::MAX_TABLE_SLOTS)
    {
        return Err(EditError::InvalidEdit);
    }
    Ok(TableGrid::from_rows(
        (0..rows)
            .map(|row| {
                TableRow::new(
                    (0..columns)
                        .map(|_| TableCell {
                            header: row == 0,
                            row_span: 1,
                            col_span: 1,
                            col_widths: None,
                            align: None,
                            paragraphs: vec![Leaf::default()],
                        })
                        .collect(),
                )
            })
            .collect(),
        vec![None; columns],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMPLEX: &str = include_str!("../tests/fixtures/complex-html-table.md");

    #[test]
    fn plain_documents_reject_rich_formatting_commands() {
        assert!(plain_rejects(&EditorCommand::ToggleMark(InlineMark::Bold)));
        assert!(plain_rejects(&EditorCommand::SetBlockType(
            BlockStyle::Heading(1)
        )));
        assert!(plain_rejects(&EditorCommand::ToggleQuote));
        assert!(plain_rejects(&EditorCommand::ToggleList(ListStyle::Bullet)));
        assert!(plain_rejects(&EditorCommand::SetAlignment(None)));
        assert!(plain_rejects(&EditorCommand::ToggleTask));
        assert!(plain_rejects(&EditorCommand::InsertImage {
            source: "image.png".to_string(),
            alt: String::new(),
        }));
        assert!(plain_rejects(&EditorCommand::InsertTable {
            rows: 1,
            columns: 1,
        }));
        assert!(!plain_rejects(&EditorCommand::InsertText("x".to_string())));
        assert!(!plain_rejects(&EditorCommand::InsertMarkdown(
            "x".to_string()
        )));
    }

    #[test]
    fn rectangular_table_selection_decorates_only_rectangle() {
        let document = parse_document(COMPLEX).expect("fixture parses");
        let table_index = document
            .blocks
            .iter()
            .position(|block| matches!(block.content(), BlockContent::Table(_)))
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

    fn paragraph_text(paragraph: &Paragraph) -> String {
        paragraph
            .children()
            .iter()
            .map(|child| child.text().to_string())
            .collect()
    }

    fn row_texts(row: &DisplayRow) -> Vec<String> {
        match &row.kind {
            DisplayRowKind::Kit {
                node: BlockNode::Paragraph(paragraph),
                ..
            } => vec![paragraph_text(paragraph)],
            DisplayRowKind::TableRow(table) => table
                .cells
                .iter()
                .flat_map(|cell| cell.paragraphs.iter())
                .filter_map(|node| match node {
                    BlockNode::Paragraph(paragraph) => Some(paragraph_text(paragraph)),
                    _ => None,
                })
                .collect(),
            DisplayRowKind::TableBand(band) => band
                .cells
                .iter()
                .flat_map(|cell| cell.paragraphs.iter())
                .filter_map(|node| match node {
                    BlockNode::Paragraph(paragraph) => Some(paragraph_text(paragraph)),
                    _ => None,
                })
                .collect(),
            DisplayRowKind::Kit { .. }
            | DisplayRowKind::ListItem { .. }
            | DisplayRowKind::TaskItem { .. } => Vec::new(),
        }
    }

    fn rendered_row_texts(rendered: &RenderedDocument) -> Vec<Vec<String>> {
        rendered.rows.iter().map(|row| row_texts(row)).collect()
    }

    fn theme() -> AppTheme {
        ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)
    }

    #[test]
    fn incremental_rebuild_matches_full_rebuild_after_multi_block_replace() {
        let document = parse_document("foo 一\n\nfoo 二\n\nfoo 三\n").expect("fixture parses");
        let mut session = EditSession::new(document).expect("session opens");
        let theme = theme();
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
        let updates = rebuild_rendered_blocks(&mut rendered, &session, &splices, &theme);
        assert_eq!(updates.len(), 1);
        let full = build_rendered(&session, &theme);
        assert_eq!(rendered_row_texts(&rendered), rendered_row_texts(&full));
        assert_eq!(
            rendered_row_texts(&full),
            vec![
                vec!["bar 一".to_string()],
                vec!["bar 二".to_string()],
                vec!["bar 三".to_string()],
            ]
        );
        assert_eq!(rendered.block_rows, vec![0..1, 1..2, 2..3]);
    }

    #[test]
    fn gfm_table_flattens_into_one_row_per_table_row() {
        let session = EditSession::new(
            parse_document("| a | b |\n| --- | --- |\n| c | d |\n| e | f |\n")
                .expect("document parses"),
        )
        .expect("session opens");
        let rendered = build_rendered(&session, &theme());
        assert_eq!(session.document().blocks.len(), 1);
        assert_eq!(rendered.rows.len(), 3);
        assert!(
            rendered
                .rows
                .iter()
                .all(|row| matches!(row.kind, DisplayRowKind::TableRow(_)))
        );
        assert_eq!(rendered.block_rows, vec![0..3]);
        assert_eq!(
            rendered_row_texts(&rendered),
            vec![
                vec!["a".to_string(), "b".to_string()],
                vec!["c".to_string(), "d".to_string()],
                vec!["e".to_string(), "f".to_string()],
            ]
        );
    }

    #[test]
    fn lists_flatten_into_one_row_per_item_with_numbering() {
        let session =
            EditSession::new(parse_document("1. a\n2. b\n3. c\n").expect("document parses"))
                .expect("session opens");
        let rendered = build_rendered(&session, &theme());
        assert_eq!(rendered.rows.len(), 3);
        let starts: Vec<Option<u32>> = rendered
            .rows
            .iter()
            .filter_map(|row| match &row.kind {
                DisplayRowKind::ListItem {
                    node: BlockNode::List { start, .. },
                    ..
                } => Some(*start),
                DisplayRowKind::ListItem { .. }
                | DisplayRowKind::Kit { .. }
                | DisplayRowKind::TableRow(_)
                | DisplayRowKind::TableBand(_)
                | DisplayRowKind::TaskItem { .. } => None,
            })
            .collect();
        assert_eq!(starts, vec![Some(1), Some(2), Some(3)]);
        assert_eq!(rendered.block_rows, vec![0..3]);
    }

    #[test]
    fn task_lists_flatten_into_one_row_per_item() {
        let session =
            EditSession::new(parse_document("- [ ] a\n- [x] b\n").expect("document parses"))
                .expect("session opens");
        let rendered = build_rendered(&session, &theme());
        assert_eq!(rendered.rows.len(), 2);
        let checked: Vec<bool> = rendered
            .rows
            .iter()
            .filter_map(|row| match &row.kind {
                DisplayRowKind::TaskItem { item, .. } => Some(item.checked),
                DisplayRowKind::Kit { .. }
                | DisplayRowKind::TableRow(_)
                | DisplayRowKind::TableBand(_)
                | DisplayRowKind::ListItem { .. } => None,
            })
            .collect();
        assert_eq!(checked, vec![false, true]);
    }

    #[test]
    fn html_table_bands_never_split_rowspans() {
        let document = parse_document(COMPLEX).expect("fixture parses");
        let table_index = document
            .blocks
            .iter()
            .position(|block| matches!(block.content(), BlockContent::Table(_)))
            .expect("fixture has a table");
        let session = EditSession::new(document).expect("session opens");
        let rendered = build_rendered(&session, &theme());
        let range = rendered
            .block_rows
            .get(table_index)
            .cloned()
            .expect("table has rows");
        let rows = &rendered.rows[range];
        let mut covered = Vec::new();
        let mut multi_row_band = false;
        for row in rows {
            let DisplayRowKind::TableBand(band) = &row.kind else {
                panic!("html table renders as row bands");
            };
            let start = band
                .cells
                .iter()
                .map(|cell| cell.row)
                .min()
                .expect("band has cells");
            let end = band
                .cells
                .iter()
                .map(|cell| cell.row)
                .max()
                .expect("band has cells")
                + 1;
            multi_row_band |= end - start > 1;
            for cell in &band.cells {
                assert!(cell.row + cell.row_span as usize <= end);
            }
            covered.extend(start..end);
        }
        assert!(multi_row_band);
        assert_eq!(covered, (0..covered.len()).collect::<Vec<_>>());
    }

    #[test]
    fn html_table_without_rowspan_flattens_to_one_band_per_row() {
        let session = EditSession::new(
            parse_document(
                "<table><tbody><tr><th colspan=\"2\">H</th></tr><tr><td>a</td><td>b</td></tr></tbody></table>",
            )
            .expect("document parses"),
        )
        .expect("session opens");
        let rendered = build_rendered(&session, &theme());
        assert_eq!(rendered.rows.len(), 2);
        let bands: Vec<(usize, usize)> = rendered
            .rows
            .iter()
            .filter_map(|row| match &row.kind {
                DisplayRowKind::TableBand(band) => Some((band.start_row, band.end_row)),
                DisplayRowKind::Kit { .. }
                | DisplayRowKind::TableRow(_)
                | DisplayRowKind::ListItem { .. }
                | DisplayRowKind::TaskItem { .. } => None,
            })
            .collect();
        assert_eq!(bands, vec![(0, 1), (1, 2)]);
        assert_eq!(rendered.block_rows, vec![0..2]);
    }

    #[test]
    fn large_reference_table_flattens_and_round_trips() {
        let mut source = String::from("| 角色 | 场景 | 备注 |\n| --- | --- | --- |\n");
        for index in 0..150 {
            source.push_str(&format!(
                "| @{{entity/char{index}}} | 场景 {index} | 备注 @{{entity/prop{index}}} |\n"
            ));
        }
        let session = EditSession::new(parse_document(&source).expect("document parses"))
            .expect("session opens");
        assert_eq!(session.serialized(), source);
        let theme = theme();
        let rendered = build_rendered(&session, &theme);
        assert_eq!(rendered.rows.len(), 151);
        assert_eq!(rendered.block_rows, vec![0..151]);

        let mut session = session;
        let block = session.document().blocks[0].id;
        session.set_selection(Selection::caret(Position {
            block,
            leaf: 3,
            offset: 0,
        }));
        session
            .edit(EditOperation::InsertText("X".to_string()))
            .expect("cell edit applies");
        assert!(session.edited_source().is_some());
        let rebuilt = build_rendered(&session, &theme);
        assert_eq!(rebuilt.rows.len(), 151);
        assert_eq!(rebuilt.block_rows, vec![0..151]);
    }

    #[test]
    fn incremental_cell_edit_keeps_row_mapping() {
        let session = EditSession::new(
            parse_document("| a | b |\n| --- | --- |\n| c | d |\n| e | f |\n")
                .expect("document parses"),
        )
        .expect("session opens");
        let theme = theme();
        let mut session = session;
        let mut rendered = build_rendered(&session, &theme);
        let block = session.document().blocks[0].id;
        let before = rendered.rows.len();
        session.set_selection(Selection::caret(Position {
            block,
            leaf: 2,
            offset: 1,
        }));
        let change = session
            .edit(EditOperation::InsertText("X".to_string()))
            .expect("cell edit applies");
        let SessionChange::Content(splices) = change else {
            panic!("cell edit changes content");
        };
        let updates = rebuild_rendered_blocks(&mut rendered, &session, &splices, &theme);
        assert_eq!(updates.len(), 1);
        assert_eq!(rendered.rows.len(), before);
        assert_eq!(rendered.block_rows, vec![0..3]);
        let full = build_rendered(&session, &theme);
        assert_eq!(rendered_row_texts(&rendered), rendered_row_texts(&full));
        assert_eq!(rendered_row_texts(&rendered)[1], vec!["cX", "d"]);
    }

    fn kit_key(row: &DisplayRow) -> Option<FlowKey> {
        match &row.kind {
            DisplayRowKind::Kit { key, .. } => Some(*key),
            DisplayRowKind::TableRow(_)
            | DisplayRowKind::TableBand(_)
            | DisplayRowKind::ListItem { .. }
            | DisplayRowKind::TaskItem { .. } => None,
        }
    }

    #[test]
    fn list_and_table_rows_separate_the_blocks_around_them() {
        let session = EditSession::new(
            parse_document(
                "# Title\n\n- a\n- b\n\n## Next\n\n| c | d |\n| --- | --- |\n| e | f |\n\nTail\n",
            )
            .expect("document parses"),
        )
        .expect("session opens");
        let rendered = build_rendered(&session, &theme());
        assert_eq!(rendered.block_rows.len(), 5);
        let heading = kit_key(&rendered.rows[0]).expect("title renders as a block");
        assert!(!heading.last, "the list after the title takes a gap");
        let next = kit_key(&rendered.rows[rendered.block_rows[2].start])
            .expect("second heading renders as a block");
        assert_eq!(next.previous, Some(PrevFlow::Other));
        let tail = kit_key(&rendered.rows[rendered.block_rows[4].start])
            .expect("tail paragraph renders as a block");
        assert_eq!(tail.previous, Some(PrevFlow::Other));
        assert!(tail.last);

        let session =
            EditSession::new(parse_document("# Title\n\npara\n\n- a\n").expect("document parses"))
                .expect("session opens");
        let rendered = build_rendered(&session, &theme());
        let paragraph = kit_key(&rendered.rows[1]).expect("paragraph renders as a block");
        assert!(
            !paragraph.last,
            "the list below the paragraph keeps its gap"
        );
    }

    use crate::contracts::{ReferenceDisplay, ReferenceSpan, SourceHighlight, SourceHighlightTone};
    use crate::document::SourceDocument;
    use gpui_kit::base::test_support::{snapshots, texts};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext};

    struct NestedEditorHost {
        editor: Entity<RichTextEditor>,
        outer: ScrollHandle,
    }

    impl Render for NestedEditorHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("editor-outer-scroll")
                .test_support()
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.outer)
                .child(div().w_full().h(px(240.)).child(self.editor.clone()))
                .child(div().w_full().h(px(1600.)))
        }
    }

    fn mount_nested_editor<'a>(
        cx: &'a mut TestAppContext,
        source: &str,
    ) -> (Entity<NestedEditorHost>, &'a mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(theme(), cx);
        });
        cx.add_window_view(|window, cx| NestedEditorHost {
            editor: RichTextEditor::open(source, window, cx).expect("editor opens"),
            outer: ScrollHandle::new(),
        })
    }

    fn settle_editor(window: &mut VisualTestContext) {
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
    }

    fn scroll_over_editor(window: &mut VisualTestContext, delta_y: f32) {
        let bounds = window.update(|window, _| window.find("rich-text-editor").bounds());
        window.simulate_event(ScrollEvent {
            position: bounds.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(delta_y))),
            modifiers: Modifiers::default(),
            ..Default::default()
        });
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
    }

    #[gpui_kit::test]
    fn overflowing_editor_contains_its_vertical_scroll(cx: &mut TestAppContext) {
        let source = (0..80)
            .map(|index| format!("paragraph {index}\n\n"))
            .collect::<String>();
        let (host, window) = mount_nested_editor(cx, &source);
        settle_editor(window);
        let max_offset = host.read_with(window, |host, cx| {
            host.editor.read(cx).list_state.max_offset_for_scrollbar()
        });
        assert!(max_offset.y > px(0.), "the editor must overflow to scroll");

        scroll_over_editor(window, -120.);
        let top = host.read_with(window, |host, cx| {
            host.editor.read(cx).list_state.logical_scroll_top()
        });
        assert!(top.item_ix > 0, "the editor scrolled inside itself");
        assert_eq!(
            host.read_with(window, |host, _| host.outer.offset()),
            point(px(0.), px(0.)),
            "the outer container must not scroll with the editor"
        );

        for _ in 0..200 {
            let at_end = host.read_with(window, |host, cx| {
                host.editor.read(cx).list_state.is_scrolled_to_end()
            });
            if at_end == Some(true) {
                break;
            }
            scroll_over_editor(window, -600.);
        }
        let at_end = host.read_with(window, |host, cx| {
            host.editor.read(cx).list_state.is_scrolled_to_end()
        });
        assert_eq!(at_end, Some(true), "the editor reached its bottom");
        let bottom = host.read_with(window, |host, cx| {
            host.editor.read(cx).list_state.logical_scroll_top()
        });
        scroll_over_editor(window, -600.);
        let after_bottom = host.read_with(window, |host, cx| {
            host.editor.read(cx).list_state.logical_scroll_top()
        });
        assert_eq!(
            after_bottom, bottom,
            "the editor cannot scroll past its bottom"
        );
        assert_eq!(
            host.read_with(window, |host, _| host.outer.offset()),
            point(px(0.), px(0.)),
            "momentum at the editor bottom stays out of the outer container"
        );
    }

    #[gpui_kit::test]
    fn short_editor_passes_vertical_scroll_to_the_outer_container(cx: &mut TestAppContext) {
        let (host, window) = mount_nested_editor(cx, "short paragraph\n");
        settle_editor(window);
        let max_offset = host.read_with(window, |host, cx| {
            host.editor.read(cx).list_state.max_offset_for_scrollbar()
        });
        assert_eq!(max_offset.y, px(0.), "the editor has nothing to scroll");

        scroll_over_editor(window, -120.);
        assert!(
            host.read_with(window, |host, _| host.outer.offset().y) < px(0.),
            "the outer container receives the scroll"
        );
    }

    fn editor_scroll_top(
        host: &Entity<NestedEditorHost>,
        window: &mut VisualTestContext,
    ) -> ListOffset {
        host.read_with(window, |host, cx| {
            host.editor.read(cx).list_state.logical_scroll_top()
        })
    }

    fn editor_scroll_pixels(
        host: &Entity<NestedEditorHost>,
        window: &mut VisualTestContext,
    ) -> Pixels {
        -host.read_with(window, |host, cx| {
            host.editor
                .read(cx)
                .list_state
                .scroll_px_offset_for_scrollbar()
                .y
        })
    }

    fn scroll_editor_to_end(host: &Entity<NestedEditorHost>, window: &mut VisualTestContext) {
        for _ in 0..200 {
            let at_end = host.read_with(window, |host, cx| {
                host.editor.read(cx).list_state.is_scrolled_to_end()
            });
            if at_end == Some(true) {
                return;
            }
            scroll_over_editor(window, -600.);
        }
        panic!("the editor reaches its bottom");
    }

    fn focus_editor_at_end(host: &Entity<NestedEditorHost>, window: &mut VisualTestContext) {
        let editor = host.read_with(window, |host, _| host.editor.clone());
        editor.update_in(window, |editor, window, cx| {
            editor.focus_handle.focus(window, cx);
            let end = editor
                .session
                .document()
                .last_position()
                .expect("document has an end");
            editor.set_head(end, false, window, cx);
        });
        settle_editor(window);
    }

    fn assert_caret_in_viewport(host: &Entity<NestedEditorHost>, window: &mut VisualTestContext) {
        let (caret, viewport) = host.read_with(window, |host, cx| {
            let editor = host.editor.read(cx);
            (editor.caret_rect(), editor.list_state.viewport_bounds())
        });
        let caret = caret.expect("the caret is laid out");
        assert!(
            caret.top() >= viewport.top() - px(0.5)
                && caret.bottom() <= viewport.bottom() + px(0.5),
            "caret {caret:?} stays inside the viewport {viewport:?}"
        );
    }

    #[gpui_kit::test]
    fn editing_long_paragraph_preserves_scroll_offset(cx: &mut TestAppContext) {
        let source = (0..800)
            .map(|index| format!("word{index} "))
            .collect::<String>();
        let (host, window) = mount_nested_editor(cx, &source);
        settle_editor(window);
        scroll_editor_to_end(&host, window);
        focus_editor_at_end(&host, window);
        assert_caret_in_viewport(&host, window);
        let before = editor_scroll_top(&host, window);
        assert_eq!(before.item_ix, 0);
        assert!(
            before.offset_in_item > px(0.),
            "the tall paragraph scrolls within its row: {before:?}"
        );

        window.simulate_input("x");
        settle_editor(window);
        let after_insert = editor_scroll_top(&host, window);
        assert!(
            after_insert.offset_in_item > px(0.),
            "typing keeps the paragraph scrolled: {after_insert:?}"
        );
        assert!(
            after_insert.offset_in_item > before.offset_in_item - px(60.),
            "typing stays near the bottom: {after_insert:?} vs {before:?}"
        );
        assert_caret_in_viewport(&host, window);

        window.simulate_keystrokes("backspace");
        settle_editor(window);
        let after_delete = editor_scroll_top(&host, window);
        assert!(
            after_delete.offset_in_item > px(0.),
            "deleting keeps the paragraph scrolled: {after_delete:?}"
        );
        assert!(
            after_delete.offset_in_item > before.offset_in_item - px(60.),
            "deleting stays near the bottom: {after_delete:?} vs {before:?}"
        );
        assert_caret_in_viewport(&host, window);
    }

    #[gpui_kit::test]
    fn editing_tall_final_paragraph_keeps_bottom_scroll(cx: &mut TestAppContext) {
        let mut source = (0..30)
            .map(|index| format!("paragraph {index}\n\n"))
            .collect::<String>();
        source.push_str(
            &(0..600)
                .map(|index| format!("tail{index} "))
                .collect::<String>(),
        );
        let (host, window) = mount_nested_editor(cx, &source);
        settle_editor(window);
        scroll_editor_to_end(&host, window);
        focus_editor_at_end(&host, window);
        assert_caret_in_viewport(&host, window);
        let before = editor_scroll_top(&host, window);
        assert_eq!(before.item_ix, 30);
        assert!(
            before.offset_in_item > px(0.),
            "the final paragraph is partially scrolled: {before:?}"
        );

        window.simulate_input("x");
        settle_editor(window);
        let after_insert = editor_scroll_top(&host, window);
        assert_eq!(after_insert.item_ix, before.item_ix);
        assert!(
            after_insert.offset_in_item > px(0.),
            "typing keeps the bottom paragraph scrolled: {after_insert:?}"
        );
        assert_caret_in_viewport(&host, window);

        window.simulate_keystrokes("backspace");
        settle_editor(window);
        let after_delete = editor_scroll_top(&host, window);
        assert_eq!(after_delete.item_ix, before.item_ix);
        assert!(
            after_delete.offset_in_item > px(0.),
            "deleting keeps the bottom paragraph scrolled: {after_delete:?}"
        );
        assert_caret_in_viewport(&host, window);
    }

    #[gpui_kit::test]
    fn caret_movement_scrolls_list_minimally(cx: &mut TestAppContext) {
        let source = (0..800)
            .map(|index| format!("word{index} "))
            .collect::<String>();
        let (host, window) = mount_nested_editor(cx, &source);
        settle_editor(window);
        scroll_editor_to_end(&host, window);
        focus_editor_at_end(&host, window);
        assert_caret_in_viewport(&host, window);
        let bottom_scroll = editor_scroll_pixels(&host, window);
        assert!(bottom_scroll > px(0.));

        let mut scrolled_up = false;
        for _ in 0..40 {
            window.simulate_keystrokes("up");
            settle_editor(window);
            assert_caret_in_viewport(&host, window);
            let scroll = editor_scroll_pixels(&host, window);
            assert!(
                scroll <= bottom_scroll + px(0.5),
                "moving the caret up never scrolls down: {scroll:?} vs {bottom_scroll:?}"
            );
            scrolled_up |= scroll < bottom_scroll - px(0.5);
        }
        assert!(scrolled_up, "moving the caret above scrolls up");
        let up_scroll = editor_scroll_pixels(&host, window);

        let mut scrolled_down = false;
        for _ in 0..80 {
            window.simulate_keystrokes("down");
            settle_editor(window);
            assert_caret_in_viewport(&host, window);
            let scroll = editor_scroll_pixels(&host, window);
            assert!(
                scroll >= up_scroll - px(0.5),
                "moving the caret down never scrolls up: {scroll:?} vs {up_scroll:?}"
            );
            scrolled_down |= scroll > up_scroll + px(0.5);
        }
        assert!(scrolled_down, "moving the caret below scrolls down");
        let end_scroll = editor_scroll_pixels(&host, window);

        let rows_before = host.read_with(window, |host, cx| {
            host.editor.read(cx).list_state.item_count()
        });
        for _ in 0..4 {
            window.simulate_keystrokes("enter");
            settle_editor(window);
            assert_caret_in_viewport(&host, window);
            let scroll = editor_scroll_pixels(&host, window);
            assert!(
                scroll >= end_scroll - px(0.5),
                "inserting newlines at the bottom never scrolls up: {scroll:?} vs {end_scroll:?}"
            );
        }
        let rows_after = host.read_with(window, |host, cx| {
            host.editor.read(cx).list_state.item_count()
        });
        assert!(rows_after > rows_before);
        assert!(
            editor_scroll_pixels(&host, window) > end_scroll,
            "inserting newlines at the bottom scrolls down"
        );
    }

    fn wide_table_source() -> &'static str {
        "| 镜号 | 角色 | 场景描述 | 备注 |\n| --- | --- | --- | --- |\n| 1 | 林霄 | 很长的场景描述文字用于撑开宽表格的列宽 | 很长的备注文字用于撑开最后一列宽度 |\n"
    }

    fn table_block(document: &SourceDocument) -> BlockId {
        document
            .blocks
            .iter()
            .find(|block| matches!(block.content(), BlockContent::Table(_)))
            .map(|block| block.id)
            .expect("document has a table")
    }

    #[gpui_kit::test]
    fn table_horizontal_scroll_clamps_and_prunes(cx: &mut TestAppContext) {
        let (host, window) = mount_nested_editor(cx, wide_table_source());
        window.simulate_resize(size(px(360.), px(600.)));
        settle_editor(window);
        let (block, viewport_width, max_scroll) = host.read_with(window, |host, cx| {
            let editor = host.editor.read(cx);
            let block = table_block(editor.session.document());
            let layout = editor
                .table_layout_for_block(block)
                .expect("table has a layout");
            let viewport_width = editor.viewport_width;
            let resolved = layout.resolve(viewport_width);
            (
                block,
                viewport_width,
                (resolved.total_width - viewport_width).max(px(0.)),
            )
        });
        assert!(viewport_width > px(0.));
        assert!(max_scroll > px(0.), "the wide table must overflow");
        let position = window.update(|window, _| {
            texts(window)
                .into_iter()
                .find(|snapshot| snapshot.text() == "镜号")
                .map(|snapshot| snapshot.bounds().center())
                .expect("header cell text")
        });
        window.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(-75.), px(0.))),
            modifiers: Modifiers::default(),
            ..Default::default()
        });
        settle_editor(window);
        let scrolled = host.read_with(window, |host, cx| {
            host.editor
                .read(cx)
                .table_scroll_x
                .get(&block)
                .copied()
                .unwrap_or(px(0.))
        });
        assert!((scrolled - px(75.)).abs() <= px(0.5), "{scrolled:?}");
        window.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(-100000.), px(0.))),
            modifiers: Modifiers::default(),
            ..Default::default()
        });
        settle_editor(window);
        let clamped_right = host.read_with(window, |host, cx| {
            host.editor
                .read(cx)
                .table_scroll_x
                .get(&block)
                .copied()
                .unwrap_or(px(0.))
        });
        assert!(
            (clamped_right - max_scroll).abs() <= px(0.5),
            "{clamped_right:?}"
        );
        window.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(100000.), px(0.))),
            modifiers: Modifiers::default(),
            ..Default::default()
        });
        settle_editor(window);
        let clamped_left = host.read_with(window, |host, cx| {
            host.editor
                .read(cx)
                .table_scroll_x
                .get(&block)
                .copied()
                .unwrap_or(px(0.))
        });
        assert_eq!(clamped_left, px(0.));
        window.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(-60.))),
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
            ..Default::default()
        });
        settle_editor(window);
        let shifted = host.read_with(window, |host, cx| {
            host.editor
                .read(cx)
                .table_scroll_x
                .get(&block)
                .copied()
                .unwrap_or(px(0.))
        });
        assert!((shifted - px(60.)).abs() <= px(0.5), "{shifted:?}");
        let editor = host.read_with(window, |host, _| host.editor.clone());
        editor.update_in(window, |editor, window, cx| {
            editor
                .set_source_text("plain paragraph\n", window, cx)
                .expect("source resets");
        });
        assert!(host.read_with(window, |host, cx| {
            host.editor.read(cx).table_scroll_x.is_empty()
        }));
    }

    #[gpui_kit::test]
    fn caret_moves_into_wide_table_cell_pans_horizontally(cx: &mut TestAppContext) {
        let (host, window) = mount_nested_editor(cx, wide_table_source());
        window.simulate_resize(size(px(360.), px(600.)));
        settle_editor(window);
        let (block, last_leaf) = host.read_with(window, |host, cx| {
            let editor = host.editor.read(cx);
            let block = table_block(editor.session.document());
            let leaves = editor
                .session
                .document()
                .block(block)
                .expect("table block")
                .content
                .leaves();
            (block, leaves.len().saturating_sub(1) as u32)
        });
        let editor = host.read_with(window, |host, _| host.editor.clone());
        editor.update_in(window, |editor, window, cx| {
            editor.focus_handle.focus(window, cx);
            editor.set_head(
                Position {
                    block,
                    leaf: last_leaf,
                    offset: 0,
                },
                false,
                window,
                cx,
            );
        });
        settle_editor(window);
        let (scroll_x, caret, bounds) = host.read_with(window, |host, cx| {
            let editor = host.editor.read(cx);
            (
                editor.table_scroll_x.get(&block).copied().unwrap_or(px(0.)),
                editor.caret_rect().expect("caret is laid out"),
                editor.viewport_bounds.expect("viewport is measured"),
            )
        });
        assert!(
            scroll_x > px(0.),
            "caret reveal pans the table: {scroll_x:?}"
        );
        assert!(caret.left() >= bounds.left() - px(1.));
        assert!(caret.right() <= bounds.right() + px(1.));
    }

    #[test]
    fn reference_chip_display_text_adds_zero_width_breaks() {
        let text = "苏白·阳墓村白衣特写 wang-xiulan/base/media_name";
        let wrapped = reference_chip_wrapping_text(text);
        assert_eq!(wrapped.replace('\u{200B}', ""), text);
        assert!(wrapped.contains("苏白·\u{200B}阳墓村白衣特写"));
        assert!(wrapped.contains("wang-\u{200B}xiulan/\u{200B}base/\u{200B}media_\u{200B}name"));
    }

    fn chip_catalog() -> ReferenceCatalog {
        ReferenceCatalog::from_spans([
            ReferenceSpan::new(
                "@{entity/short}",
                ReferenceDisplay::new("短")
                    .category(ReferenceCategory::Entity)
                    .accessibility_label("chip short"),
            ),
            ReferenceSpan::new(
                "@{entity/cjk}",
                ReferenceDisplay::new(
                    "苏白 · 阳墓村白衣特写镜头旁白与随身器物清单以及更多补充说明文字用于验证换行",
                )
                .category(ReferenceCategory::Entity)
                .accessibility_label("chip cjk"),
            ),
            ReferenceSpan::new(
                "@{entity/ascii}",
                ReferenceDisplay::new("wang-xiulan/base/media-name-with-long-segment")
                    .category(ReferenceCategory::Entity)
                    .accessibility_label("chip ascii"),
            ),
        ])
    }

    #[gpui_kit::test]
    fn reference_chips_wrap_within_narrow_table_cell(cx: &mut TestAppContext) {
        let source = "| 标记 | 长引用 |\n| --- | --- |\n| @{entity/short} | @{entity/cjk} @{entity/ascii} |\n";
        let (host, window) = mount_nested_editor(cx, source);
        window.simulate_resize(size(px(360.), px(600.)));
        window.update(|_, cx| {
            let editor = host.read(cx).editor.clone();
            editor.update(cx, |editor, cx| {
                editor.set_references(chip_catalog(), cx);
            });
        });
        settle_editor(window);
        let chips = window.update(|window, _| {
            snapshots(window)
                .into_iter()
                .filter_map(|snapshot| {
                    snapshot
                        .label()
                        .map(|label| (label.to_string(), snapshot.bounds()))
                })
                .collect::<Vec<_>>()
        });
        let find = |label: &str| {
            chips
                .iter()
                .find(|(candidate, _)| candidate == label)
                .map(|(_, bounds)| *bounds)
                .expect("chip rendered")
        };
        let short = find("chip short");
        let cjk = find("chip cjk");
        let ascii = find("chip ascii");
        let viewport_width = host.read_with(window, |host, cx| host.editor.read(cx).viewport_width);
        assert!(viewport_width > px(0.));
        assert!(
            cjk.size.height > short.size.height + px(2.),
            "CJK chip should wrap onto multiple lines: {cjk:?} vs {short:?}"
        );
        assert!(
            ascii.size.height > short.size.height + px(2.),
            "slash/hyphen chip should wrap onto multiple lines: {ascii:?} vs {short:?}"
        );
        assert!(cjk.size.width <= viewport_width);
        assert!(ascii.size.width <= viewport_width);
    }
    #[gpui_kit::test]
    fn source_highlights_render_read_only_with_reference_chips(cx: &mut TestAppContext) {
        let (host, window) = mount_nested_editor(cx, "alpha @{entity/short} beta");
        window.update(|_, cx| {
            let editor = host.read(cx).editor.clone();
            editor.update(cx, |editor, cx| {
                editor.set_read_only(true, cx);
                editor.set_references(chip_catalog(), cx);
                editor.set_source_highlights(
                    vec![
                        SourceHighlight::new(0..5, SourceHighlightTone::Added),
                        SourceHighlight::new(6..20, SourceHighlightTone::Removed),
                    ],
                    cx,
                );
            });
        });
        settle_editor(window);
        let editor = host.read_with(window, |host, cx| {
            let editor = host.editor.read(cx);
            (
                editor.is_read_only(),
                editor.source_highlights().to_vec(),
                editor.source_text().to_owned(),
            )
        });
        assert!(editor.0);
        assert_eq!(editor.1.len(), 2);
        assert_eq!(editor.2, "alpha @{entity/short} beta");
        let texts = window.update(|window, _| texts(window));
        assert!(
            texts
                .iter()
                .any(|snapshot| snapshot.text().contains("alpha"))
        );
    }

    #[test]
    fn definite_length_rejects_non_finite_and_non_positive_values() {
        assert_eq!(definite_length("NaN"), None);
        assert_eq!(definite_length("inf"), None);
        assert_eq!(definite_length("-inf"), None);
        assert_eq!(definite_length("NaN%"), None);
        assert_eq!(definite_length("inf%"), None);
        assert_eq!(definite_length("0"), None);
        assert_eq!(definite_length("0%"), None);
        assert_eq!(definite_length("-10px"), None);
        assert_eq!(definite_length("-50%"), None);
        assert_eq!(
            definite_length(" 50% "),
            Some(DefiniteLength::Fraction(0.5))
        );
        assert_eq!(
            definite_length(" 24.5px "),
            Some(DefiniteLength::Absolute(AbsoluteLength::Pixels(px(24.5))))
        );
        assert_eq!(
            definite_length("100"),
            Some(DefiniteLength::Absolute(AbsoluteLength::Pixels(px(100.))))
        );
    }

    #[gpui_kit::test]
    fn set_source_text_preserves_session_configuration(cx: &mut TestAppContext) {
        let (host, window) = mount_nested_editor(cx, "alpha @{entity/short}");
        let catalog = chip_catalog();
        window.update(|window, cx| {
            let editor = host.read(cx).editor.clone();
            editor.update(cx, |editor, cx| {
                editor.set_references(catalog.clone(), cx);
                editor.set_reference_project(Some("proj-1".to_string()));
                editor.set_source_mode(true, window, cx);
                editor.set_read_only(true, cx);
                editor
                    .set_source_text("beta @{entity/short}", window, cx)
                    .expect("source text replaces");
            });
        });
        let state = host.read_with(window, |host, cx| {
            let editor = host.editor.read(cx);
            (
                editor.is_read_only(),
                editor.source_mode(),
                editor.session.project_id().map(ToOwned::to_owned),
                editor.session.references().clone(),
            )
        });
        assert!(state.0);
        assert!(state.1);
        assert_eq!(state.2.as_deref(), Some("proj-1"));
        assert_eq!(state.3, catalog);
    }
}
