use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::base::Selectable as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenu};
use gpui_kit::component::{Disableable as _, Icon, Sizable, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, Elevation, TypographyRole};

use crate::design::dialog::AppDialogWindowExt;
use crate::design::icons::{Concept, concept};
use crate::design::media::cache::{DecodeTier, ThumbnailCache, ThumbnailRequest};
use crate::design::media::frame::{MediaFit, MediaFrame, MediaItem, MediaSource};
use crate::design::toast::Toast;
use crate::design::{
    AppDialog, AppMenu, AppMenuItem, DialogActions, DialogSize, DialogVariant, DropZone,
    EmptyState, EmptyStateVariant, IconButton, InputField, SearchField, SelectTrigger, Surface,
    SurfaceVariant, action_button, action_button_sized, check_menu_item, typography,
};
use crate::state::{AppState, AppStateEvent, ErrorCenter};

actions!(
    openflow_semantic_library,
    [BeginEntityCreation, AddSelectionToCanvas]
);

const SEARCH_RESULT_LIMIT: usize = 50;
const THUMBNAIL_BUDGET: usize = 67_108_864;
const PREFETCH_ROWS: usize = 2;
const THUMBNAIL_WIDTH: f32 = 132.;
const THUMBNAIL_ASPECT: f32 = 1.6;
const MINIMUM_GRID_COLUMNS: usize = 2;
const MAXIMUM_GRID_COLUMNS: usize = 3;
pub const LIBRARY_SEARCH_ID: &str = "semantic-library-search";

fn thumbnail_height() -> Pixels {
    px(THUMBNAIL_WIDTH / THUMBNAIL_ASPECT)
}

pub fn library_grid_columns(available_width: Pixels, gap: Pixels) -> usize {
    let fitting = (available_width + gap).as_f32() / (px(THUMBNAIL_WIDTH) + gap).as_f32();
    (fitting.floor() as usize).clamp(MINIMUM_GRID_COLUMNS, MAXIMUM_GRID_COLUMNS)
}

pub fn library_row_spacers(row: usize, entry_count: usize, columns: usize) -> usize {
    if columns == 0 {
        return 0;
    }
    let filled = entry_count
        .saturating_sub(row.saturating_mul(columns))
        .min(columns);
    columns - filled
}

pub fn library_card_height(theme: &AppTheme) -> Pixels {
    let style = &theme.style;
    let size = style.default_size;
    let line_height = style.typography(TypographyRole::Body, size).line_height
        + style
            .typography(TypographyRole::Caption, Size::Small)
            .line_height;
    let height = style.focus_ring_width() * 2.
        + style.space.control_gap * 2.
        + thumbnail_height()
        + style.space.control_gap * 2.
        + line_height;
    px(height.as_f32().ceil())
}

pub fn library_row_height(theme: &AppTheme) -> Pixels {
    library_card_height(theme) + theme.style.space.section_gap
}

pub fn library_empty_state_variant(has_entries: bool) -> EmptyStateVariant {
    if has_entries {
        EmptyStateVariant::Inline
    } else {
        EmptyStateVariant::Page
    }
}

pub fn library_filter_id(filter: LibraryFilter) -> ElementId {
    ElementId::from(format!("semantic-library-filter-{}", filter_key(filter)))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LibraryFilter {
    #[default]
    All,
    Characters,
    Locations,
    Props,
    Styles,
    Voices,
    OtherEntities,
    GenerationNodes,
    Documents,
}

impl LibraryFilter {
    fn label(self) -> SharedString {
        match self {
            LibraryFilter::All => t!("workspace.library.filter.all"),
            LibraryFilter::Characters => t!("workspace.library.filter.characters"),
            LibraryFilter::Locations => t!("workspace.library.filter.locations"),
            LibraryFilter::Props => t!("workspace.library.filter.props"),
            LibraryFilter::Styles => t!("workspace.library.filter.styles"),
            LibraryFilter::Voices => t!("workspace.library.filter.voices"),
            LibraryFilter::OtherEntities => t!("workspace.library.filter.other_entities"),
            LibraryFilter::GenerationNodes => t!("workspace.library.filter.generation_nodes"),
            LibraryFilter::Documents => t!("workspace.library.filter.documents"),
        }
        .into_owned()
        .into()
    }

    pub fn accepts(self, entry: &LibraryEntry) -> bool {
        match self {
            LibraryFilter::All => true,
            LibraryFilter::Characters => entry.matches_entity_kind("character"),
            LibraryFilter::Locations => entry.matches_entity_kind("location"),
            LibraryFilter::Props => entry.matches_entity_kind("prop"),
            LibraryFilter::Styles => entry.matches_entity_kind("style"),
            LibraryFilter::Voices => entry.matches_entity_kind("voice"),
            LibraryFilter::OtherEntities => {
                entry.group == LibraryEntryGroup::Entity
                    && !matches!(
                        entry.entity_kind.as_deref(),
                        Some("character" | "location" | "prop" | "style" | "voice")
                    )
            }
            LibraryFilter::GenerationNodes => entry.group == LibraryEntryGroup::GenerationNode,
            LibraryFilter::Documents => entry.group == LibraryEntryGroup::Document,
        }
    }

    fn all() -> [LibraryFilter; 9] {
        [
            LibraryFilter::All,
            LibraryFilter::Characters,
            LibraryFilter::Locations,
            LibraryFilter::Props,
            LibraryFilter::Styles,
            LibraryFilter::Voices,
            LibraryFilter::OtherEntities,
            LibraryFilter::GenerationNodes,
            LibraryFilter::Documents,
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryEntryGroup {
    Entity,
    GenerationNode,
    Document,
}

fn library_entry_concept(group: LibraryEntryGroup, entity_kind: Option<&str>) -> Concept {
    match group {
        LibraryEntryGroup::Entity => match entity_kind {
            Some("character") => Concept::Character,
            Some("location") => Concept::Location,
            Some("prop") => Concept::Prop,
            Some("style") => Concept::Style,
            Some("voice") => Concept::Voice,
            _ => Concept::AssetLibrary,
        },
        LibraryEntryGroup::GenerationNode => Concept::Generate,
        LibraryEntryGroup::Document => Concept::Document,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EntityCategory {
    #[default]
    Character,
    Location,
    Prop,
    Style,
    Voice,
    Other,
}

impl EntityCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            EntityCategory::Character => "character",
            EntityCategory::Location => "location",
            EntityCategory::Prop => "prop",
            EntityCategory::Style => "style",
            EntityCategory::Voice => "voice",
            EntityCategory::Other => "other",
        }
    }

    pub(crate) fn label(self) -> SharedString {
        match self {
            EntityCategory::Character => t!("workspace.inspector.kind.character"),
            EntityCategory::Location => t!("workspace.inspector.kind.location"),
            EntityCategory::Prop => t!("workspace.inspector.kind.prop"),
            EntityCategory::Style => t!("workspace.inspector.kind.style"),
            EntityCategory::Voice => t!("workspace.inspector.kind.voice"),
            EntityCategory::Other => t!("workspace.inspector.kind.other"),
        }
        .into_owned()
        .into()
    }

    pub(crate) fn all() -> [EntityCategory; 6] {
        [
            EntityCategory::Character,
            EntityCategory::Location,
            EntityCategory::Prop,
            EntityCategory::Style,
            EntityCategory::Voice,
            EntityCategory::Other,
        ]
    }

    pub(crate) fn from_kind(value: Option<&str>) -> Self {
        match value {
            Some("character") => EntityCategory::Character,
            Some("location") => EntityCategory::Location,
            Some("prop") => EntityCategory::Prop,
            Some("style") => EntityCategory::Style,
            Some("voice") => EntityCategory::Voice,
            Some("other") | None => EntityCategory::Other,
            Some(_) => EntityCategory::Other,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryEntry {
    address: String,
    name: SharedString,
    id: String,
    group: LibraryEntryGroup,
    entity_kind: Option<String>,
    file: Option<String>,
    thumbnail: Option<String>,
    thumbnail_path: Option<app::WorkspacePath>,
    card_id: ElementId,
    frame_id: ElementId,
    drag_id: ElementId,
    thumbnail_id: ElementId,
    drag_addresses: Rc<Vec<String>>,
    normalized_name: String,
    normalized_aliases: Vec<String>,
    pinyin: String,
    initials: String,
}

impl LibraryEntry {
    pub fn new(
        address: impl Into<String>,
        name: impl Into<String>,
        id: impl Into<String>,
        group: LibraryEntryGroup,
    ) -> Self {
        let address = address.into();
        let name: String = name.into();
        let id = id.into();
        let normalized_name = normalize_query(&name);
        let normalized_id = normalize_query(&id);
        let pinyin = normalize_query(&name);
        let initials = initials(&normalized_name);
        let (card_id, frame_id, drag_id, thumbnail_id) = entry_element_ids(&address);
        Self {
            address: address.clone(),
            name: name.into(),
            id,
            group,
            entity_kind: None,
            file: None,
            thumbnail: None,
            thumbnail_path: None,
            card_id,
            frame_id,
            drag_id,
            thumbnail_id,
            drag_addresses: Rc::new(vec![address]),
            normalized_name,
            normalized_aliases: Vec::new(),
            pinyin,
            initials: if initials.is_empty() {
                normalized_id
            } else {
                initials
            },
        }
    }

    fn from_symbol(row: &app::SymbolRow, thumbnail: Option<String>) -> Option<Self> {
        let group = match row.category() {
            app::SymbolCategory::Entity => LibraryEntryGroup::Entity,
            app::SymbolCategory::GenerationNode => LibraryEntryGroup::GenerationNode,
            app::SymbolCategory::Document => LibraryEntryGroup::Document,
            app::SymbolCategory::Project
            | app::SymbolCategory::Variant
            | app::SymbolCategory::Media
            | app::SymbolCategory::Section
            | app::SymbolCategory::TimeMarker => return None,
            _ => return None,
        };
        let search = row.search();
        let entity_kind = row.entity_kind().map(|kind| kind.as_str().to_owned());
        let address = row.address().to_owned();
        let thumbnail_path = thumbnail
            .as_deref()
            .and_then(|source| app::WorkspacePath::parse(source).ok());
        let (card_id, frame_id, drag_id, thumbnail_id) = entry_element_ids(&address);
        Some(Self {
            address: address.clone(),
            name: row.display_name().to_owned().into(),
            id: row.root().as_str().to_owned(),
            group,
            entity_kind,
            file: Some(row.file().to_owned()),
            thumbnail,
            thumbnail_path,
            card_id,
            frame_id,
            drag_id,
            thumbnail_id,
            drag_addresses: Rc::new(vec![address]),
            normalized_name: search.normalized_name().to_owned(),
            normalized_aliases: search.aliases().to_vec(),
            pinyin: normalize_query(search.pinyin()),
            initials: normalize_query(search.initials()),
        })
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn name(&self) -> &str {
        self.name.as_ref()
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn group(&self) -> LibraryEntryGroup {
        self.group
    }

    pub fn entity_kind(&self) -> Option<&str> {
        self.entity_kind.as_deref()
    }

    pub fn file(&self) -> Option<&str> {
        self.file.as_deref()
    }

    pub fn thumbnail(&self) -> Option<&str> {
        self.thumbnail.as_deref()
    }

    pub fn aliases(&self) -> &[String] {
        &self.normalized_aliases
    }

    pub fn normalized_name(&self) -> &str {
        &self.normalized_name
    }

    pub fn pinyin(&self) -> &str {
        &self.pinyin
    }

    pub fn initials(&self) -> &str {
        &self.initials
    }

    fn matches_entity_kind(&self, kind: &str) -> bool {
        self.group == LibraryEntryGroup::Entity && self.entity_kind.as_deref() == Some(kind)
    }

    pub fn category_label(&self) -> SharedString {
        category_label_for(self.group, self.entity_kind.as_deref())
    }
}

fn entry_element_ids(address: &str) -> (ElementId, ElementId, ElementId, ElementId) {
    (
        ElementId::from(format!("semantic-library-card-{address}")),
        ElementId::from(format!("semantic-library-frame-{address}")),
        ElementId::from(format!("semantic-library-drag-{address}")),
        ElementId::from(format!("semantic-library-thumbnail-{address}")),
    )
}

fn category_label_for(group: LibraryEntryGroup, entity_kind: Option<&str>) -> SharedString {
    match group {
        LibraryEntryGroup::Entity => EntityCategory::from_kind(entity_kind).label(),
        LibraryEntryGroup::GenerationNode => t!("workspace.library.kind.generation_node").into(),
        LibraryEntryGroup::Document => t!("workspace.library.kind.document").into(),
    }
}

fn thumbnail_request_for_entry(entry: &LibraryEntry, scale: f32) -> Option<ThumbnailRequest> {
    let path = entry.thumbnail_path.as_ref()?;
    Some(ThumbnailRequest::new(
        MediaItem::new(
            entry.thumbnail_id.clone(),
            entry.name.clone(),
            app::AssetType::Image,
            MediaSource::ProjectFile(path.clone()),
        ),
        gpui_kit::Size {
            width: px(THUMBNAIL_WIDTH),
            height: thumbnail_height(),
        },
        scale,
        MediaFit::Cover,
        DecodeTier::Thumbnail,
    ))
}

pub fn entries_from_snapshot(snapshot: &app::SemanticSnapshot) -> Vec<LibraryEntry> {
    let mut entries = snapshot
        .core()
        .root_symbols()
        .filter_map(|row| {
            let thumbnail = primary_media_source(snapshot, row);
            LibraryEntry::from_symbol(row, thumbnail)
        })
        .collect::<Vec<_>>();
    sort_entries(&mut entries);
    entries
}

fn primary_media_source(snapshot: &app::SemanticSnapshot, row: &app::SymbolRow) -> Option<String> {
    if row.category() != app::SymbolCategory::Entity {
        return None;
    }
    let default_media = snapshot
        .core()
        .symbols()
        .filter(|candidate| {
            candidate.category() == app::SymbolCategory::Media
                && candidate.root() == row.root()
                && candidate
                    .members()
                    .first()
                    .is_some_and(|variant| variant.is_base_variant())
        })
        .min_by_key(|candidate| candidate.definition().start);
    default_media
        .or_else(|| {
            snapshot
                .core()
                .symbols()
                .filter(|candidate| {
                    candidate.category() == app::SymbolCategory::Media
                        && candidate.root() == row.root()
                })
                .min_by_key(|candidate| candidate.definition().start)
        })
        .and_then(|candidate| candidate.media_source().map(str::to_owned))
}

fn sort_entries(entries: &mut [LibraryEntry]) {
    entries.sort_by(|left, right| {
        group_rank(left.group)
            .cmp(&group_rank(right.group))
            .then_with(|| left.normalized_name.cmp(&right.normalized_name))
            .then_with(|| left.id.cmp(&right.id))
    });
}

fn group_rank(group: LibraryEntryGroup) -> u8 {
    match group {
        LibraryEntryGroup::Entity => 0,
        LibraryEntryGroup::GenerationNode => 1,
        LibraryEntryGroup::Document => 2,
    }
}

pub fn search_entries(entries: &[LibraryEntry], query: &str) -> Vec<usize> {
    search_entry_indices(entries.len(), query, |index| entries.get(index))
}

fn search_entry_indices<'a>(
    count: usize,
    query: &str,
    entry: impl Fn(usize) -> Option<&'a LibraryEntry>,
) -> Vec<usize> {
    let query = normalize_query(query);
    if query.is_empty() {
        return (0..count).collect();
    }
    let mut matches = (0..count)
        .filter_map(|index| {
            entry(index).and_then(|entry| entry_score(entry, &query).map(|score| (score, index)))
        })
        .collect::<Vec<_>>();
    matches.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
    matches.truncate(SEARCH_RESULT_LIMIT);
    matches.into_iter().map(|(_, index)| index).collect()
}

fn entry_score(entry: &LibraryEntry, query: &str) -> Option<u8> {
    if entry.normalized_name.starts_with(query) {
        return Some(0);
    }
    if entry.normalized_name.contains(query) {
        return Some(1);
    }
    if entry
        .normalized_aliases
        .iter()
        .any(|alias| alias.starts_with(query))
    {
        return Some(2);
    }
    if entry
        .normalized_aliases
        .iter()
        .any(|alias| alias.contains(query))
    {
        return Some(3);
    }
    if entry.pinyin.starts_with(query) {
        return Some(4);
    }
    if entry.pinyin.contains(query) {
        return Some(5);
    }
    if entry.initials.starts_with(query) {
        return Some(6);
    }
    if normalize_query(&entry.id).starts_with(query) {
        return Some(7);
    }
    if normalize_query(&entry.id).contains(query) {
        return Some(8);
    }
    if is_subsequence(&entry.normalized_name, query) {
        return Some(9);
    }
    if is_subsequence(&entry.pinyin, query) || is_subsequence(&entry.initials, query) {
        return Some(10);
    }
    if is_subsequence(&normalize_query(&entry.id), query) {
        return Some(11);
    }
    None
}

fn is_subsequence(haystack: &str, needle: &str) -> bool {
    let mut candidates = haystack.chars();
    needle
        .chars()
        .all(|character| candidates.any(|candidate| candidate == character))
}

fn normalize_query(value: &str) -> String {
    value.trim().to_lowercase()
}

fn initials(value: &str) -> String {
    value
        .split(|character: char| !character.is_alphanumeric())
        .filter_map(|word| word.chars().next())
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatchImageStatus {
    Queued,
    Importing,
    Created,
    Conflict,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchImage {
    path: PathBuf,
    name: String,
    status: BatchImageStatus,
    detail: Option<SharedString>,
}

impl BatchImage {
    fn new(path: PathBuf) -> Self {
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .filter(|stem| !stem.is_empty())
            .unwrap_or("image")
            .to_owned();
        Self {
            path,
            name,
            status: BatchImageStatus::Queued,
            detail: None,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn status(&self) -> BatchImageStatus {
        self.status
    }

    pub fn detail(&self) -> Option<&SharedString> {
        self.detail.as_ref()
    }
}

#[derive(Clone, Debug)]
pub struct SemanticLibraryDrag {
    addresses: Rc<Vec<String>>,
    name: SharedString,
    group: LibraryEntryGroup,
}

impl SemanticLibraryDrag {
    pub fn single(
        address: impl Into<String>,
        name: impl Into<String>,
        group: LibraryEntryGroup,
    ) -> Self {
        let name: String = name.into();
        Self {
            addresses: Rc::new(vec![address.into()]),
            name: SharedString::from(name),
            group,
        }
    }

    fn with_addresses(
        addresses: Rc<Vec<String>>,
        name: SharedString,
        group: LibraryEntryGroup,
    ) -> Self {
        Self {
            addresses,
            name,
            group,
        }
    }

    pub fn addresses(&self) -> &[String] {
        self.addresses.as_slice()
    }

    pub fn address(&self) -> &str {
        self.addresses.first().map_or("", String::as_str)
    }

    pub fn name(&self) -> &str {
        self.name.as_ref()
    }

    pub fn group(&self) -> LibraryEntryGroup {
        self.group
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SemanticLibraryEvent {
    Open { address: String },
    Created { address: String },
    Deleted { address: String },
    DragStarted { address: String },
    AddToCanvas { addresses: Vec<String> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CreateTargetMode {
    Entity,
    GenerationNode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SemanticGridInterest {
    visible_start: usize,
    visible_end: usize,
    prefetch_start: usize,
    prefetch_end: usize,
    visible_revision: u64,
    scale_bits: u32,
    row_bits: u32,
    columns: usize,
}

struct VisibleEntriesCache {
    query: String,
    filter: LibraryFilter,
    entries_revision: u64,
    entries: Rc<Vec<LibraryEntry>>,
}

pub struct SemanticLibrary {
    app_state: Entity<AppState>,
    search: Entity<InputState>,
    create_name: Entity<InputState>,
    search_query: String,
    thumbnails: Entity<ThumbnailCache>,
    grid: Entity<SemanticLibraryGrid>,
    filter: LibraryFilter,
    entries: Vec<LibraryEntry>,
    entries_revision: u64,
    visible_cache: RefCell<Option<VisibleEntriesCache>>,
    visible_revision: Cell<u64>,
    selected: Option<String>,
    selection: Rc<Vec<String>>,
    selection_revision: u64,
    drag_cache: RefCell<Option<(u64, Rc<Vec<String>>)>>,
    pending_selection: Option<String>,
    snapshot_version: Option<u64>,
    creating: bool,
    create_mode: CreateTargetMode,
    create_kind: EntityCategory,
    create_generation_kind: app::GenerationKind,
    create_audio_mode: Option<app::AudioMode>,
    create_error: Option<SharedString>,
    search_cleared_notice: Option<SharedString>,
    create_image: Option<PathBuf>,
    saving: bool,
    create_generation: u64,
    batch_generation: u64,
    image_pick_generation: u64,
    delete_generation: u64,
    deleting_symbol: Option<String>,
    batch: Vec<BatchImage>,
    batch_importing: bool,
    grid_width: Pixels,
    focus_handle: FocusHandle,
    create_focus: FocusHandle,
    scroll: UniformListScrollHandle,
    _subscriptions: Vec<Subscription>,
}

struct SemanticLibraryKeybindingsRegistered;

impl gpui_kit::Global for SemanticLibraryKeybindingsRegistered {}

impl SemanticLibrary {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("workspace.library.search_placeholder").into_owned())
        });
        let create_name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("workspace.library.create_name_placeholder").into_owned())
        });
        let search_subscription = cx.subscribe_in(&search, window, |this, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.search_query = this.search.read(cx).value().to_string();
                this.rebuild_visible_cache();
            }
            if matches!(
                event,
                InputEvent::Change | InputEvent::Focus | InputEvent::Blur
            ) {
                this.clear_selection();
                cx.notify();
            }
        });
        let create_subscription = cx.subscribe_in(
            &create_name,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.submit_create(window, cx),
                InputEvent::Change => {
                    this.create_error = None;
                    cx.notify();
                }
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
            },
        );
        let focus_handle = cx.focus_handle().tab_stop(true);
        let create_focus = cx.focus_handle().tab_stop(true);
        if !cx.has_global::<SemanticLibraryKeybindingsRegistered>() {
            cx.set_global(SemanticLibraryKeybindingsRegistered);
            let library_context = Rc::new(KeyBindingContextPredicate::Identifier(
                "SemanticLibrary".into(),
            ));
            match KeyBinding::load(
                "secondary-shift-a",
                Box::new(AddSelectionToCanvas),
                Some(library_context),
                false,
                None,
                cx,
            ) {
                Ok(binding) => cx.bind_keys([binding]),
                Err(error) => {
                    logging::warn!(reason = ?error, "semantic library key binding rejected");
                }
            }
        }
        let handle = app_state.read(cx).handle().clone();
        let thumbnails = cx.new(|cx| ThumbnailCache::new(handle, THUMBNAIL_BUDGET, cx));
        let app_subscription = cx.observe(&app_state, |this, _, cx| {
            let version = this.app_state.read(cx).semantic_snapshot_version();
            if version != this.snapshot_version {
                this.refresh(cx);
            }
        });
        let state_subscription = cx.subscribe(&app_state, |this, _, event: &AppStateEvent, cx| {
            if matches!(
                event,
                AppStateEvent::ProjectChanged | AppStateEvent::SnapshotReplaced
            ) {
                this.delete_generation = this.delete_generation.wrapping_add(1);
                this.deleting_symbol = None;
                if matches!(event, AppStateEvent::ProjectChanged) {
                    this.create_generation = this.create_generation.wrapping_add(1);
                    this.batch_generation = this.batch_generation.wrapping_add(1);
                    this.image_pick_generation = this.image_pick_generation.wrapping_add(1);
                    this.creating = false;
                    this.saving = false;
                    this.create_image = None;
                    this.create_error = None;
                    this.batch_importing = false;
                    this.batch.clear();
                    this.pending_selection = None;
                    this.search_cleared_notice = None;
                }
                this.reset_thumbnails(cx);
                this.refresh(cx);
            }
        });
        let scroll = UniformListScrollHandle::new();
        let grid_panel = cx.entity();
        let grid_thumbnails = thumbnails.clone();
        let grid_scroll = scroll.clone();
        let grid =
            cx.new(|cx| SemanticLibraryGrid::new(grid_panel, grid_thumbnails, grid_scroll, cx));
        let mut library = Self {
            app_state,
            search,
            create_name,
            search_query: String::new(),
            thumbnails,
            grid,
            filter: LibraryFilter::All,
            entries: Vec::new(),
            entries_revision: 0,
            visible_cache: RefCell::new(None),
            visible_revision: Cell::new(0),
            selected: None,
            selection: Rc::new(Vec::new()),
            selection_revision: 0,
            drag_cache: RefCell::new(None),
            pending_selection: None,
            snapshot_version: None,
            creating: false,
            create_mode: CreateTargetMode::Entity,
            create_kind: EntityCategory::default(),
            create_generation_kind: app::GenerationKind::Image,
            create_audio_mode: None,
            create_error: None,
            search_cleared_notice: None,
            create_image: None,
            saving: false,
            create_generation: 0,
            batch_generation: 0,
            image_pick_generation: 0,
            delete_generation: 0,
            deleting_symbol: None,
            batch: Vec::new(),
            batch_importing: false,
            grid_width: Pixels::ZERO,
            focus_handle,
            create_focus,
            scroll,
            _subscriptions: vec![
                search_subscription,
                create_subscription,
                app_subscription,
                state_subscription,
            ],
        };
        library.refresh(cx);
        library
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        self.snapshot_version = snapshot.as_ref().map(|snapshot| snapshot.version());
        self.entries = snapshot
            .as_ref()
            .map(|snapshot| entries_from_snapshot(snapshot))
            .unwrap_or_default();
        self.entries_revision = self.entries_revision.wrapping_add(1);
        let pending = self.pending_selection.as_deref();
        Rc::make_mut(&mut self.selection).retain(|address| {
            self.entries.iter().any(|entry| entry.address == *address)
                || pending == Some(address.as_str())
        });
        self.touch_selection();
        if let Some(pending_address) = self.pending_selection.as_deref()
            && self
                .entries
                .iter()
                .any(|entry| entry.address == pending_address)
        {
            self.pending_selection = None;
        }
        if let Some(selected) = self.selected.as_deref() {
            if !self.selection.iter().any(|address| address == selected) {
                self.selected = self.selection.last().cloned();
            }
        } else if let Some(last) = self.selection.last().cloned() {
            self.selected = Some(last);
        }
        self.rebuild_visible_cache();
        cx.notify();
    }

    fn reset_thumbnails(&mut self, cx: &mut Context<Self>) {
        self.thumbnails.update(cx, |cache, cx| cache.clear(cx));
    }

    fn clear_selection(&mut self) {
        self.selected = None;
        self.selection = Rc::new(Vec::new());
        self.touch_selection();
    }

    fn set_single_selection(&mut self, address: String) {
        self.selection = Rc::new(vec![address.clone()]);
        self.selected = Some(address);
        self.touch_selection();
    }

    fn touch_selection(&mut self) {
        self.selection_revision = self.selection_revision.wrapping_add(1);
    }

    pub fn set_query(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.search_query = query.to_owned();
        self.rebuild_visible_cache();
        self.search.update(cx, |input, cx| {
            input.set_value(query, window, cx);
            cx.emit(InputEvent::Change);
        });
        self.clear_selection();
        cx.notify();
    }

    pub fn set_filter(&mut self, filter: LibraryFilter, cx: &mut Context<Self>) {
        if self.filter != filter {
            self.filter = filter;
            self.rebuild_visible_cache();
            self.clear_selection();
            cx.notify();
        }
    }

    pub fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_query.clear();
        self.filter = LibraryFilter::All;
        self.rebuild_visible_cache();
        self.search.update(cx, |input, cx| {
            input.set_value("", window, cx);
            cx.emit(InputEvent::Change);
        });
        self.clear_selection();
        cx.notify();
    }

    pub fn selected_address(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    pub fn selected_addresses(&self) -> &[String] {
        self.selection.as_slice()
    }

    pub fn filter(&self) -> LibraryFilter {
        self.filter
    }

    fn grid_columns(&self, cx: &App) -> usize {
        library_grid_columns(
            self.grid_width,
            cx.global::<AppTheme>().style.space.section_gap,
        )
    }

    pub fn drag_addresses(&self, fallback: &str) -> Vec<String> {
        if self.selection.iter().any(|address| address == fallback) {
            self.selection_drag_addresses().as_ref().clone()
        } else {
            vec![fallback.to_owned()]
        }
    }

    fn selection_drag_addresses(&self) -> Rc<Vec<String>> {
        let cached = self
            .drag_cache
            .borrow()
            .as_ref()
            .filter(|(revision, _)| *revision == self.selection_revision)
            .map(|(_, addresses)| addresses.clone());
        if let Some(addresses) = cached {
            return addresses;
        }
        let selected: HashSet<&str> = self.selection.iter().map(String::as_str).collect();
        let addresses = Rc::new(
            self.entries
                .iter()
                .filter(|entry| selected.contains(entry.address.as_str()))
                .map(|entry| entry.address.clone())
                .collect::<Vec<_>>(),
        );
        *self.drag_cache.borrow_mut() = Some((self.selection_revision, addresses.clone()));
        addresses
    }

    pub fn select_with_modifiers(
        &mut self,
        address: &str,
        extend: bool,
        toggle: bool,
        cx: &mut Context<Self>,
    ) {
        if toggle && extend {
            if let Some(position) = self.selection.iter().position(|item| item == address) {
                Rc::make_mut(&mut self.selection).remove(position);
            } else {
                Rc::make_mut(&mut self.selection).push(address.to_owned());
            }
            self.selected = self.selection.last().cloned();
        } else if extend {
            if !self.selection.iter().any(|item| item == address) {
                Rc::make_mut(&mut self.selection).push(address.to_owned());
            }
            self.selected = Some(address.to_owned());
        } else {
            self.selection = Rc::new(vec![address.to_owned()]);
            self.selected = Some(address.to_owned());
        }
        self.touch_selection();
        cx.notify();
    }

    pub fn add_selection_to_canvas(&mut self, cx: &mut Context<Self>) {
        let addresses = self
            .entries
            .iter()
            .filter(|entry| {
                self.selection
                    .iter()
                    .any(|address| address == &entry.address)
            })
            .map(|entry| entry.address.clone())
            .collect::<Vec<_>>();
        if addresses.is_empty() {
            return;
        }
        cx.emit(SemanticLibraryEvent::AddToCanvas { addresses });
    }

    pub fn add_address_to_canvas(&mut self, address: impl Into<String>, cx: &mut Context<Self>) {
        let address = address.into();
        if self.entries.iter().any(|entry| entry.address == address) {
            cx.emit(SemanticLibraryEvent::AddToCanvas {
                addresses: vec![address],
            });
        }
    }

    fn request_delete_symbol(
        &mut self,
        address: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Ok(symbol) = app::SymbolId::parse(&address) else {
            return;
        };
        if self.deleting_symbol.as_deref() == Some(symbol.as_str()) {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let Ok(origin_epoch) = handle.project_epoch() else {
            return;
        };
        self.delete_generation = self.delete_generation.wrapping_add(1);
        let generation = self.delete_generation;
        cx.spawn_in(window, async move |this, cx| {
            let result = handle.semantic_symbol_delete_impact(&symbol).await;
            let updated = this.update_in(cx, |library, window, cx| {
                if library.delete_generation != generation
                    || handle.project_epoch().ok().as_ref() != Some(&origin_epoch)
                {
                    return;
                }
                match result {
                    Ok(impact) => {
                        library.open_delete_dialog(impact, origin_epoch.clone(), window, cx)
                    }
                    Err(error) => ErrorCenter::report("workspace.library.delete", error, cx),
                }
            });
            if let Err(error) = updated {
                logging::warn!(reason = ?error, "library delete impact update failed");
            }
        })
        .detach();
    }

    fn open_delete_dialog(
        &mut self,
        impact: app::SemanticSymbolDeleteImpact,
        origin_epoch: app::ProjectEpoch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = cx.weak_entity();
        let symbol = impact.symbol().clone();
        let display_name = impact.display_name().to_owned();
        let reference_count = impact.reference_count();
        let canvas_card_count = impact.canvas_card_count();
        window.open_app_dialog(cx, move |_, dialog_cx| {
            let panel = panel.clone();
            let symbol = symbol.clone();
            let origin_epoch = origin_epoch.clone();
            let delete_name = display_name.clone();
            let copy =
                DeleteConfirmationCopy::new(&display_name, reference_count, canvas_card_count);
            let theme = dialog_cx.global::<AppTheme>().clone();
            let references_tone = if reference_count > 0 {
                theme.colors.status.warning
            } else {
                theme.colors.text.secondary
            };
            let canvas_cards_tone = if canvas_card_count > 0 {
                theme.colors.status.warning
            } else {
                theme.colors.text.secondary
            };
            AppDialog::new("semantic-library-delete")
                .variant(DialogVariant::Destructive)
                .size(DialogSize::Small)
                .title(copy.title)
                .subtitle(t!("workspace.library.delete.body").into_owned())
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("workspace.library.delete.confirm")),
                )
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .gap(theme.style.space.control_gap)
                        .child(
                            typography(
                                div().w_full().min_w_0().whitespace_normal(),
                                TypographyRole::Body,
                                theme.style.default_size,
                                dialog_cx,
                            )
                            .text_color(references_tone)
                            .child(copy.references),
                        )
                        .child(
                            typography(
                                div().w_full().min_w_0().whitespace_normal(),
                                TypographyRole::Body,
                                theme.style.default_size,
                                dialog_cx,
                            )
                            .text_color(canvas_cards_tone)
                            .child(copy.canvas_cards),
                        ),
                )
                .on_confirm(move |_, window, cx| {
                    if let Some(panel) = panel.upgrade() {
                        panel.update(cx, |library, cx| {
                            library.delete_symbol_permanently(
                                symbol.clone(),
                                delete_name.clone(),
                                origin_epoch.clone(),
                                window,
                                cx,
                            );
                        });
                    }
                    true
                })
        });
    }

    fn delete_symbol_permanently(
        &mut self,
        symbol: app::SymbolId,
        name: String,
        origin_epoch: app::ProjectEpoch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let symbol_address = symbol.as_str().to_owned();
        if self.deleting_symbol.as_deref() == Some(symbol_address.as_str()) {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        if handle.project_epoch().ok().as_ref() != Some(&origin_epoch) {
            return;
        }
        self.deleting_symbol = Some(symbol_address.clone());
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .delete_semantic_symbol_permanently(
                    origin_epoch.clone(),
                    symbol.clone(),
                    app::CancellationToken::new(),
                )
                .await;
            let updated = this.update_in(cx, |library, window, cx| {
                if handle.project_epoch().ok().as_ref() != Some(&origin_epoch) {
                    return;
                }
                if library.deleting_symbol.as_deref() == Some(symbol_address.as_str()) {
                    library.deleting_symbol = None;
                }
                match result {
                    Ok(receipt) => {
                        library.selection = Rc::new(
                            library
                                .selection
                                .iter()
                                .filter(|address| address.as_str() != symbol_address.as_str())
                                .cloned()
                                .collect::<Vec<_>>(),
                        );
                        library.touch_selection();
                        if library.selected.as_deref() == Some(symbol_address.as_str()) {
                            library.selected = library.selection.last().cloned();
                        }
                        if library.pending_selection.as_deref() == Some(symbol_address.as_str()) {
                            library.pending_selection = None;
                        }
                        library
                            .entries
                            .retain(|entry| entry.address.as_str() != symbol_address.as_str());
                        library.entries_revision = library.entries_revision.wrapping_add(1);
                        library.rebuild_visible_cache();
                        let toast = Toast::success(t!(
                            "workspace.library.delete.success",
                            name = name.clone()
                        ));
                        if receipt.recorded_in_history() {
                            let undo_handle = handle.clone();
                            let undo_epoch = origin_epoch.clone();
                            let undo_transaction = receipt.transaction().clone();
                            toast
                                .action(t!("workspace.library.delete.undo"), move |_, cx| {
                                    let handle = undo_handle.clone();
                                    let epoch = undo_epoch.clone();
                                    let transaction = undo_transaction.clone();
                                    cx.spawn(async move |cx| {
                                        if let Err(error) = handle
                                            .undo_project_transaction(epoch, transaction)
                                            .await
                                        {
                                            cx.update(|cx| {
                                                ErrorCenter::report(
                                                    "workspace.library.delete.undo",
                                                    error,
                                                    cx,
                                                );
                                            });
                                        }
                                    })
                                    .detach();
                                })
                                .push(window, cx);
                        } else {
                            toast.push(window, cx);
                        }
                        cx.emit(SemanticLibraryEvent::Deleted {
                            address: symbol_address.clone(),
                        });
                        window.refresh();
                    }
                    Err(error) => {
                        logging::warn!(
                            error.code = %error.code(),
                            "library symbol delete failed"
                        );
                        ErrorCenter::report("workspace.library.delete", error, cx);
                    }
                }
                cx.notify();
            });
            if let Err(error) = updated {
                logging::warn!(reason = ?error, "library delete update failed");
            }
        })
        .detach();
    }

    pub fn visible_entries(&self, _cx: &App) -> Vec<LibraryEntry> {
        self.visible_entries_shared().as_ref().clone()
    }

    fn visible_entries_shared(&self) -> Rc<Vec<LibraryEntry>> {
        self.visible_cache
            .borrow()
            .as_ref()
            .map(|cache| cache.entries.clone())
            .unwrap_or_else(|| Rc::new(Vec::new()))
    }

    fn rebuild_visible_cache(&mut self) {
        let current = self.visible_cache.borrow().as_ref().is_some_and(|cache| {
            cache.query == self.search_query
                && cache.filter == self.filter
                && cache.entries_revision == self.entries_revision
        });
        if current {
            return;
        }
        let candidates = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| self.filter.accepts(entry))
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        let order = search_entry_indices(candidates.len(), &self.search_query, |position| {
            candidates
                .get(position)
                .and_then(|index| self.entries.get(*index))
        });
        let entries = Rc::new(
            order
                .into_iter()
                .filter_map(|position| candidates.get(position))
                .filter_map(|index| self.entries.get(*index))
                .cloned()
                .collect::<Vec<_>>(),
        );
        self.visible_revision
            .set(self.visible_revision.get().wrapping_add(1));
        *self.visible_cache.borrow_mut() = Some(VisibleEntriesCache {
            query: self.search_query.clone(),
            filter: self.filter,
            entries_revision: self.entries_revision,
            entries,
        });
    }

    pub fn select(&mut self, address: &str, cx: &mut Context<Self>) {
        if self.selected.as_deref() != Some(address) || self.selection.len() != 1 {
            self.set_single_selection(address.to_owned());
            cx.notify();
        }
    }

    pub fn reveal(&mut self, address: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.entries.iter().any(|entry| entry.address == address) {
            return;
        }
        let columns = self.grid_columns(cx);
        let mut index = self
            .visible_entries(cx)
            .iter()
            .position(|entry| entry.address == address);
        if index.is_none() {
            let query = self.search.read(cx).value().to_owned();
            if self.filter != LibraryFilter::All || !query.trim().is_empty() {
                self.filter = LibraryFilter::All;
                if !query.is_empty() {
                    self.search_query.clear();
                    self.search.update(cx, |input, cx| {
                        input.set_value("", window, cx);
                        cx.emit(InputEvent::Change);
                    });
                }
                self.rebuild_visible_cache();
                index = self
                    .visible_entries(cx)
                    .iter()
                    .position(|entry| entry.address == address);
            }
        }
        let Some(index) = index else {
            return;
        };
        self.selection = Rc::new(vec![address.to_owned()]);
        self.selected = Some(address.to_owned());
        self.touch_selection();
        self.scroll
            .scroll_to_item(index / columns, ScrollStrategy::Center);
        cx.notify();
    }

    pub fn move_selection(&mut self, step: isize, cx: &mut Context<Self>) {
        let visible = self.visible_entries(cx);
        if visible.is_empty() {
            return;
        }
        let columns = self.grid_columns(cx);
        let current = self
            .selected
            .as_deref()
            .and_then(|selected| visible.iter().position(|entry| entry.address == selected));
        let index = match current {
            Some(index) if step < 0 => index.saturating_sub(1),
            Some(index) => (index + 1).min(visible.len() - 1),
            None => 0,
        };
        if let Some(entry) = visible.get(index) {
            self.set_single_selection(entry.address.clone());
            self.scroll
                .scroll_to_item(index / columns, ScrollStrategy::Center);
            cx.notify();
        }
    }

    fn move_selection_grid(&mut self, horizontal: isize, vertical: isize, cx: &mut Context<Self>) {
        let visible = self.visible_entries(cx);
        if visible.is_empty() {
            return;
        }
        let columns = self.grid_columns(cx);
        let current = self
            .selected
            .as_deref()
            .and_then(|selected| visible.iter().position(|entry| entry.address == selected));
        let index = match current {
            Some(index) => {
                if horizontal < 0 {
                    index.saturating_sub(1)
                } else if horizontal > 0 {
                    (index + 1).min(visible.len() - 1)
                } else if vertical < 0 {
                    index.saturating_sub(columns)
                } else if vertical > 0 {
                    (index + columns).min(visible.len() - 1)
                } else {
                    index
                }
            }
            None => 0,
        };
        if let Some(entry) = visible.get(index) {
            self.set_single_selection(entry.address.clone());
            self.scroll
                .scroll_to_item(index / columns, ScrollStrategy::Center);
            cx.notify();
        }
    }

    pub fn activate_selected(&mut self, cx: &mut Context<Self>) {
        let visible = self.visible_entries(cx);
        let address = self
            .selected
            .as_deref()
            .and_then(|selected| visible.iter().find(|entry| entry.address == selected))
            .or_else(|| visible.first())
            .map(|entry| entry.address.clone());
        if let Some(address) = address {
            self.set_single_selection(address.clone());
            cx.emit(SemanticLibraryEvent::Open { address });
        }
    }

    pub fn begin_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.begin_create_with_mode(CreateTargetMode::Entity, window, cx);
    }

    pub fn begin_create_generation_node(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.begin_create_with_mode(CreateTargetMode::GenerationNode, window, cx);
    }

    fn begin_create_with_mode(
        &mut self,
        mode: CreateTargetMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.image_pick_generation = self.image_pick_generation.wrapping_add(1);
        self.create_mode = mode;
        if self.creating {
            self.create_error = None;
            cx.notify();
            self.create_focus.focus(window, cx);
            return;
        }
        self.creating = true;
        self.create_error = None;
        self.search_cleared_notice = None;
        self.create_image = None;
        self.create_name.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        cx.notify();
        self.create_focus.focus(window, cx);
        self.create_name
            .update(cx, |input, cx| input.focus_handle(cx).focus(window, cx));
    }

    pub fn set_create_generation_kind(
        &mut self,
        kind: app::GenerationKind,
        cx: &mut Context<Self>,
    ) {
        if self.create_generation_kind != kind {
            self.create_generation_kind = kind;
            if kind != app::GenerationKind::Audio {
                self.create_audio_mode = None;
            }
            self.create_error = None;
            cx.notify();
        }
    }

    pub fn set_create_audio_mode(&mut self, mode: app::AudioMode, cx: &mut Context<Self>) {
        if self.create_audio_mode != Some(mode) {
            self.create_audio_mode = Some(mode);
            self.create_error = None;
            cx.notify();
        }
    }

    pub fn cancel_create(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.creating || self.saving {
            return;
        }
        self.image_pick_generation = self.image_pick_generation.wrapping_add(1);
        self.creating = false;
        self.create_error = None;
        self.create_image = None;
        cx.notify();
        self.focus_handle.focus(_window, cx);
    }

    pub fn set_create_name(
        &mut self,
        name: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.create_name.update(cx, |input, cx| {
            input.set_value(name.into(), window, cx);
        });
        self.create_error = None;
        cx.notify();
    }

    pub fn set_create_kind(&mut self, kind: EntityCategory, cx: &mut Context<Self>) {
        if self.create_kind != kind {
            self.create_kind = kind;
            cx.notify();
        }
    }

    pub fn set_create_image(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.create_image = Some(path);
        self.create_error = None;
        cx.notify();
    }

    pub fn clear_create_image(&mut self, cx: &mut Context<Self>) {
        if self.create_image.take().is_some() {
            cx.notify();
        }
    }

    pub fn choose_create_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.image_pick_generation = self.image_pick_generation.wrapping_add(1);
        let generation = self.image_pick_generation;
        let handle = self.app_state.read(cx).handle().clone();
        let project = self.app_state.read(cx).handle().project_epoch().ok();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle.select_semantic_image_files().await;
            if let Err(error) = this.update_in(cx, |library, _window, cx| {
                if library.image_pick_generation != generation
                    || library.app_state.read(cx).handle().project_epoch().ok() != project
                {
                    return;
                }
                match result {
                    Ok(Some(paths)) => match paths.len() {
                        0 => {}
                        1 => {
                            if let Some(path) = paths.into_iter().next() {
                                library.creating = true;
                                library.set_create_image(path, cx);
                            }
                        }
                        _ => library.queue_images(&paths, cx),
                    },
                    Ok(None) => {}
                    Err(error) => {
                        library.create_error =
                            Some(crate::i18n::localize_error(&error).message.into());
                        cx.notify();
                    }
                }
            }) {
                logging::warn!(reason = ?error, "library image picker update failed");
            }
        })
        .detach();
    }

    pub fn submit_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let name = self.create_name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            self.create_error = Some(t!("workspace.library.create_name_required").into());
            cx.notify();
            return;
        }
        if name.chars().any(char::is_control) {
            self.create_error = Some(t!("workspace.inspector.invalid_text").into());
            cx.notify();
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        if self.create_mode == CreateTargetMode::GenerationNode {
            let gen_kind = self.create_generation_kind;
            let audio_mode = self.create_audio_mode;
            if gen_kind == app::GenerationKind::Audio && audio_mode.is_none() {
                self.create_error = Some(t!("workspace.library.audio_mode_required").into());
                cx.notify();
                return;
            }
            let Ok(epoch) = handle.project_epoch() else {
                self.create_error = Some(t!("node.candidate.project_unavailable").into());
                cx.notify();
                return;
            };
            let expected_epoch = Some(epoch.clone());
            let create_generation = self.create_generation;
            let mut request =
                app::SemanticGenerationNodeRequest::new(epoch, name.clone(), gen_kind);
            if let Some(mode) = audio_mode {
                request = request.with_audio_mode(mode);
            }
            self.saving = true;
            self.create_error = None;
            cx.notify();
            cx.spawn_in(window, async move |this, cx| {
                let target = app::SemanticNodeTarget::scratch("library");
                let result = handle
                    .create_generation_node(request, target, None, Default::default())
                    .await;
                if let Err(error) = this.update_in(cx, |library, window, cx| {
                    let current_epoch = library.app_state.read(cx).handle().project_epoch().ok();
                    if library.create_generation != create_generation
                        || current_epoch != expected_epoch
                    {
                        return;
                    }
                    library.saving = false;
                    match result {
                        Ok(created) => {
                            let address = created.id().as_str().to_owned();
                            library.creating = false;
                            library.create_error = None;
                            if library.filter != LibraryFilter::All
                                && library.filter != LibraryFilter::GenerationNodes
                            {
                                library.filter = LibraryFilter::GenerationNodes;
                            }
                            let current_query = library.search.read(cx).value().trim().to_owned();
                            if !current_query.is_empty()
                                && !name.to_lowercase().contains(&current_query.to_lowercase())
                                && !address
                                    .to_lowercase()
                                    .contains(&current_query.to_lowercase())
                            {
                                library.search.update(cx, |input, cx| {
                                    input.set_value("", window, cx);
                                });
                                library.search_query.clear();
                                library.rebuild_visible_cache();
                                library.search_cleared_notice =
                                    Some(t!("workspace.library.search_cleared_for_new").into());
                            }
                            library.rebuild_visible_cache();
                            library.set_single_selection(address.clone());
                            library.pending_selection = Some(address.clone());
                            library.create_name.update(cx, |input, cx| {
                                input.set_value("", window, cx);
                            });
                            library.scroll.scroll_to_item(0, ScrollStrategy::Nearest);
                            cx.emit(SemanticLibraryEvent::Created { address });
                        }
                        Err(error) => {
                            library.pending_selection = None;
                            library.create_error =
                                Some(crate::i18n::localize_error(&error).message.into());
                        }
                    }
                    window.refresh();
                    cx.notify();
                }) {
                    logging::warn!(reason = ?error, "library create generation node update failed");
                }
            })
            .detach();
            return;
        }
        let kind = self.create_kind;
        let image = self.create_image.clone();
        let mut request = app::SemanticEntityRequest::new(name, kind.as_str());
        if let Some(image) = image {
            request = request.with_image(image);
        }
        let expected_epoch = handle.project_epoch().ok();
        let create_generation = self.create_generation;
        self.saving = true;
        self.create_error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .create_semantic_entity(request, Default::default())
                .await;
            if let Err(error) = this.update_in(cx, |library, window, cx| {
                let current_epoch = library.app_state.read(cx).handle().project_epoch().ok();
                if library.create_generation != create_generation || current_epoch != expected_epoch
                {
                    return;
                }
                library.saving = false;
                match result {
                    Ok(created) => {
                        let address = created.id().as_str().to_owned();
                        library.creating = false;
                        library.create_image = None;
                        library.create_error = None;
                        library.set_single_selection(address.clone());
                        library.pending_selection = Some(address.clone());
                        library.create_name.update(cx, |input, cx| {
                            input.set_value("", window, cx);
                        });
                        library.scroll.scroll_to_item(0, ScrollStrategy::Nearest);
                        cx.emit(SemanticLibraryEvent::Created { address });
                    }
                    Err(error) => {
                        library.pending_selection = None;
                        library.create_error =
                            Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "library create update failed");
            }
        })
        .detach();
    }

    pub fn retry_batch_item(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.batch_importing {
            return;
        }
        let Some(item) = self.batch.get(index).cloned() else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let expected_epoch = handle.project_epoch().ok();
        let batch_generation = self.batch_generation;
        let kind = self.create_kind;
        let suggested = handle.suggest_semantic_id(&item.name, kind.as_str()).ok();
        self.batch_importing = true;
        if let Some(target) = self.batch.get_mut(index) {
            target.status = BatchImageStatus::Importing;
            target.detail = None;
        }
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let request = app::SemanticEntityRequest::new(item.name.clone(), kind.as_str())
                .with_image(item.path.clone());
            let result = handle
                .create_semantic_entity(request, Default::default())
                .await;
            if let Err(error) = this.update_in(cx, |library, window, cx| {
                let current_epoch = library.app_state.read(cx).handle().project_epoch().ok();
                if library.batch_generation != batch_generation || current_epoch != expected_epoch {
                    return;
                }
                library.batch_importing = false;
                if let Some(target) = library.batch.get_mut(index) {
                    match result {
                        Ok(created) => {
                            let address = created.id().as_str().to_owned();
                            let conflicted = suggested
                                .as_ref()
                                .is_some_and(|suggested| suggested.as_str() != address);
                            target.status = if conflicted {
                                BatchImageStatus::Conflict
                            } else {
                                BatchImageStatus::Created
                            };
                            target.detail = Some(SharedString::from(address.clone()));
                            library.pending_selection = Some(address.clone());
                            library.set_single_selection(address);
                        }
                        Err(error) => {
                            target.status = BatchImageStatus::Failed;
                            target.detail =
                                Some(crate::i18n::localize_error(&error).message.into());
                        }
                    }
                }
                if library
                    .batch
                    .iter()
                    .any(|item| item.status == BatchImageStatus::Queued)
                {
                    library.import_batch(window, cx);
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "library batch update failed");
            }
        })
        .detach();
    }

    pub fn import_batch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.batch_importing {
            return;
        }
        let Some(index) = self
            .batch
            .iter()
            .position(|item| item.status == BatchImageStatus::Queued)
        else {
            return;
        };
        self.retry_batch_item(index, window, cx);
    }

    pub fn queue_images(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        self.batch
            .extend(paths.iter().cloned().map(BatchImage::new));
        self.creating = true;
        cx.notify();
    }

    pub fn clear_batch(&mut self, cx: &mut Context<Self>) {
        if self.batch_importing {
            return;
        }
        self.batch.clear();
        cx.notify();
    }

    fn open_entry(&mut self, address: &str, cx: &mut Context<Self>) {
        self.set_single_selection(address.to_owned());
        cx.emit(SemanticLibraryEvent::Open {
            address: address.to_owned(),
        });
        cx.notify();
    }

    fn begin_drag(&mut self, address: &str, _window: &mut Window, cx: &mut Context<Self>) {
        if self.selection.iter().any(|selected| selected == address) {
            self.selected = Some(address.to_owned());
        } else {
            self.set_single_selection(address.to_owned());
        }
        cx.emit(SemanticLibraryEvent::DragStarted {
            address: address.to_owned(),
        });
    }
}

fn visible_row_range(
    row_count: usize,
    offset: f32,
    viewport_height: f32,
    max_offset: f32,
) -> Range<usize> {
    if row_count == 0 {
        return 0..0;
    }
    let content_height = max_offset + viewport_height;
    if content_height <= viewport_height {
        return 0..row_count;
    }
    let advance = (content_height / row_count as f32).max(1.);
    let visible_rows = ((viewport_height / advance).ceil() as usize).max(1) + 1;
    let first_row = (offset.max(0.) / advance).floor() as usize;
    let start = first_row.min(row_count);
    start..start.saturating_add(visible_rows).min(row_count)
}

fn thumbnail_requests_for_rows(
    entries: &[LibraryEntry],
    rows: Range<usize>,
    columns: usize,
    scale: f32,
    requests: &mut Vec<ThumbnailRequest>,
) {
    for row in rows {
        for index in
            row.saturating_mul(columns)..(row + 1).saturating_mul(columns).min(entries.len())
        {
            if let Some(request) = entries
                .get(index)
                .and_then(|entry| thumbnail_request_for_entry(entry, scale))
            {
                requests.push(request);
            }
        }
    }
}

struct DeleteConfirmationCopy {
    title: SharedString,
    references: SharedString,
    canvas_cards: SharedString,
}

impl DeleteConfirmationCopy {
    fn new(name: &str, reference_count: usize, canvas_card_count: usize) -> Self {
        Self {
            title: t!("workspace.library.delete.title", name = name.to_owned())
                .into_owned()
                .into(),
            references: delete_reference_summary(reference_count),
            canvas_cards: delete_canvas_card_summary(canvas_card_count),
        }
    }
}

fn delete_reference_summary(reference_count: usize) -> SharedString {
    if reference_count == 0 {
        t!("workspace.library.delete.references_none")
            .into_owned()
            .into()
    } else if reference_count == 1 {
        t!("workspace.library.delete.references_one")
            .into_owned()
            .into()
    } else {
        t!(
            "workspace.library.delete.references",
            count = crate::format::integer(reference_count as i64)
        )
        .into_owned()
        .into()
    }
}

fn delete_canvas_card_summary(canvas_card_count: usize) -> SharedString {
    if canvas_card_count == 0 {
        t!("workspace.library.delete.canvas_cards_none")
            .into_owned()
            .into()
    } else if canvas_card_count == 1 {
        t!("workspace.library.delete.canvas_cards_one")
            .into_owned()
            .into()
    } else {
        t!(
            "workspace.library.delete.canvas_cards",
            count = crate::format::integer(canvas_card_count as i64)
        )
        .into_owned()
        .into()
    }
}

fn library_entry_menu(
    menu: PopupMenu,
    panel: WeakEntity<SemanticLibrary>,
    address: String,
    deletable: bool,
) -> PopupMenu {
    let add_panel = panel.clone();
    let add_address = address.clone();
    let app_menu = AppMenu::new().item(
        AppMenuItem::new(t!("workspace.library.context_menu.add_to_canvas"))
            .concept(Concept::Add)
            .on_select(move |_, _, cx| {
                if let Some(panel) = add_panel.upgrade() {
                    panel.update(cx, |library, cx| {
                        library.add_address_to_canvas(add_address.clone(), cx);
                    });
                }
            }),
    );
    let app_menu = if deletable {
        let delete_panel = panel;
        let delete_address = address;
        app_menu.separator().item(
            AppMenuItem::new(t!("workspace.library.delete.menu_item"))
                .concept(Concept::Delete)
                .danger()
                .on_select(move |_, window, cx| {
                    if let Some(panel) = delete_panel.upgrade() {
                        panel.update(cx, |library, cx| {
                            library.request_delete_symbol(delete_address.clone(), window, cx);
                        });
                    }
                }),
        )
    } else {
        app_menu
    };
    app_menu.build(menu)
}

#[expect(
    clippy::too_many_arguments,
    reason = "Card construction threads the grid's thumbnail cache, panel and drag payload through one call."
)]
fn library_card(
    entry: &LibraryEntry,
    selected: bool,
    height: Pixels,
    drag_addresses: Rc<Vec<String>>,
    thumbnails: &Entity<ThumbnailCache>,
    panel: Entity<SemanticLibrary>,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>().clone();
    let size = theme.style.default_size;
    let preview_height = thumbnail_height();
    let payload =
        SemanticLibraryDrag::with_addresses(drag_addresses, entry.name.clone(), entry.group);
    let drag_library = panel.downgrade();
    let drag_address = entry.address.clone();
    let drag_handler = move |value: &SemanticLibraryDrag,
                             _offset: Point<Pixels>,
                             window: &mut Window,
                             cx: &mut App| {
        if let Some(library) = drag_library.upgrade() {
            let address = drag_address.clone();
            library.update(cx, |library, cx| {
                library.begin_drag(&address, window, cx);
            });
        }
        let name = value.name().to_owned();
        cx.new(|_| SemanticLibraryDragPreview::new(name))
    };
    let preview = match (
        entry.thumbnail_path.as_ref(),
        thumbnail_request_for_entry(entry, window.scale_factor()),
    ) {
        (Some(path), Some(request)) => {
            let presentation = thumbnails.read(cx).presentation(&request);
            div()
                .w_full()
                .h(preview_height)
                .min_w_0()
                .flex_shrink_0()
                .child(
                    MediaFrame::new(
                        entry.frame_id.clone(),
                        MediaSource::ProjectFile(path.clone()),
                    )
                    .asset_type(app::AssetType::Image)
                    .fit(MediaFit::Cover)
                    .aspect(Some(THUMBNAIL_ASPECT))
                    .presentation(presentation)
                    .fill_container(),
                )
                .into_any_element()
        }
        _ => div()
            .w_full()
            .h(preview_height)
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme.style.radius.md)
            .bg(theme.colors.surface.sunken)
            .child(
                Icon::new(concept(library_entry_concept(
                    entry.group,
                    entry.entity_kind.as_deref(),
                )))
                .with_size(theme.style.size_metrics(Size::Large).icon)
                .text_color(theme.colors.text.muted),
            )
            .into_any_element(),
    };
    let deletable = matches!(
        entry.group,
        LibraryEntryGroup::Entity | LibraryEntryGroup::GenerationNode
    );
    let more_group = SharedString::from(format!("semantic-library-card-group-{}", entry.address));
    let more_panel = panel.downgrade();
    let more_address = entry.address.clone();
    let more_label = t!("workspace.library.context_menu.more");
    let more_button = action_button_sized(
        ElementId::from(format!("semantic-library-more-{}", entry.address)),
        true,
        Size::Small,
        cx,
    )
    .ghost()
    .icon(Icon::new(concept(Concept::More)))
    .tooltip(more_label.clone())
    .accessibility_label(more_label)
    .rounded(theme.style.radius.md)
    .bg(theme.colors.surface.raised)
    .when(selected, |button| button.opacity(1.))
    .when(!selected, |button| {
        button
            .opacity(0.)
            .group_hover(more_group.clone(), |style| style.opacity(1.))
            .focus(|style| style.opacity(1.))
    })
    .dropdown_menu(move |menu, _, _cx| {
        library_entry_menu(menu, more_panel.clone(), more_address.clone(), deletable)
    });
    let preview_frame = div()
        .relative()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .child(preview)
        .child(
            div()
                .id(ElementId::from(format!(
                    "semantic-library-more-wrap-{}",
                    entry.address
                )))
                .absolute()
                .top(theme.style.space.control_gap)
                .right(theme.style.space.control_gap)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(more_button),
        )
        .into_any_element();
    let click_panel = panel.clone();
    let click_address = entry.address.clone();
    let context_panel = panel.downgrade();
    let context_address = entry.address.clone();
    let card = Surface::new()
        .variant(SurfaceVariant::Card)
        .padding(theme.style.space.control_gap)
        .interactive(entry.card_id.clone())
        .selected(selected)
        .w_full()
        .min_h(height)
        .min_w_0()
        .gap(theme.style.space.control_gap)
        .child(preview_frame)
        .child(
            typography(div().truncate(), TypographyRole::Body, size, cx)
                .flex_shrink_0()
                .text_color(theme.colors.text.primary)
                .child(entry.name.clone()),
        )
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .items_center()
                .justify_between()
                .gap(theme.style.space.control_gap)
                .child(
                    typography(div().truncate(), TypographyRole::Caption, Size::Small, cx)
                        .text_color(theme.colors.text.muted)
                        .child(entry.id.clone()),
                )
                .child(
                    typography(div().truncate(), TypographyRole::Caption, Size::Small, cx)
                        .text_color(theme.colors.text.muted)
                        .child(entry.category_label()),
                ),
        )
        .on_click(move |event, _, cx| {
            let address = click_address.clone();
            let open = event.click_count() >= 2;
            let extend = event.modifiers().secondary(cx) || event.modifiers().shift;
            let toggle = event.modifiers().secondary(cx);
            click_panel.update(cx, |library, cx| {
                library.select_with_modifiers(&address, extend, toggle, cx);
                if open {
                    library.open_entry(&address, cx);
                }
            });
        });
    div()
        .id(entry.drag_id.clone())
        .w_full()
        .min_w_0()
        .group(more_group)
        .child(card)
        .on_drag(payload, drag_handler)
        .context_menu(move |menu, _, _cx| {
            library_entry_menu(
                menu,
                context_panel.clone(),
                context_address.clone(),
                deletable,
            )
        })
        .into_any_element()
}

pub struct SemanticLibraryDragPreview {
    name: String,
}

impl SemanticLibraryDragPreview {
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into() }
    }
}

impl Render for SemanticLibraryDragPreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        div()
            .px(theme.style.space.control_padding_x)
            .py(theme.style.space.field_detail_gap)
            .rounded(theme.style.radius.md)
            .bg(theme.colors.surface.raised)
            .shadow(theme.floating_shadow(Elevation::Popover))
            .child(
                typography(div(), TypographyRole::Control, theme.style.default_size, cx)
                    .text_color(theme.colors.text.primary)
                    .child(self.name.clone()),
            )
    }
}

impl gpui_kit::EventEmitter<SemanticLibraryEvent> for SemanticLibrary {}

impl Render for SemanticLibrary {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let entries = self.visible_entries_shared();
        let columns = self.grid_columns(cx);
        let row_count = entries.len().div_ceil(columns);
        let selected = self.selection.clone();
        let filter = self.filter;
        let has_entries = !self.entries.is_empty();
        let filter_panel = cx.entity().downgrade();
        let filter_trigger = SelectTrigger::new("semantic-library-filter")
            .with_size(Size::Small)
            .label(filter.label())
            .tooltip(filter.label())
            .w_full()
            .dropdown_menu(move |menu, _, cx| {
                let panel = filter_panel.clone();
                LibraryFilter::all().into_iter().fold(menu, |menu, value| {
                    let panel = panel.clone();
                    menu.item(
                        check_menu_item(value.label(), value == filter, None, cx).on_click(
                            move |_, _, cx| {
                                if let Some(panel) = panel.upgrade() {
                                    panel.update(cx, |library, cx| {
                                        library.set_filter(value, cx);
                                    });
                                }
                            },
                        ),
                    )
                })
            });
        let import_button = action_button_sized("semantic-library-import", true, Size::Small, cx)
            .label(t!("workspace.library.import_image"))
            .flex_shrink_0()
            .on_click(cx.listener(|this, _, window, cx| {
                this.choose_create_image(window, cx);
            }));
        let create_row = self.creating.then(|| {
            let create_category = self.create_kind;
            let category_menu = SelectTrigger::new("semantic-library-create-category")
                .min_w_0()
                .label(create_category.label())
                .dropdown_menu({
                    let panel = cx.entity().downgrade();
                    move |menu, _, cx| {
                        EntityCategory::all().into_iter().fold(menu, |menu, kind| {
                            let panel = panel.clone();
                            menu.item(
                                check_menu_item(kind.label(), kind == create_category, None, cx)
                                    .on_click(move |_, _, cx| {
                                        if let Some(panel) = panel.upgrade() {
                                            panel.update(cx, |library, cx| {
                                                library.set_create_kind(kind, cx);
                                            });
                                        }
                                    }),
                            )
                        })
                    }
                })
                .into_any_element();
            let create_image = self.create_image.clone();
            let image_label = create_image
                .as_ref()
                .and_then(|path| path.file_name())
                .and_then(|name| name.to_str())
                .map(ToOwned::to_owned);
            let image_drop = {
                let panel = cx.entity();
                let mut zone =
                    DropZone::new("semantic-library-create-drop")
                        .accepts(vec![app::AssetType::Image])
                        .label(image_label.clone().unwrap_or_else(|| {
                            t!("workspace.library.create_drop_image").into_owned()
                        }))
                        .on_drop_paths(move |paths, _, cx| {
                            if let Some(path) = paths.first().cloned() {
                                panel.update(cx, |library, cx| library.set_create_image(path, cx));
                            }
                        });
                if image_label.is_some() {
                    zone = zone.child(
                        IconButton::new(
                            "semantic-library-create-drop-clear",
                            Icon::new(concept(Concept::Close)),
                            t!("workspace.library.create_remove_image"),
                        )
                        .with_size(Size::Small)
                        .on_click(cx.listener(|this, _, _, cx| this.clear_create_image(cx))),
                    );
                }
                let drop_focus = self.create_focus.clone();
                div()
                    .id("semantic-library-create-image")
                    .track_focus(&drop_focus)
                    .role(Role::Button)
                    .aria_label(t!("workspace.library.create_choose_image").into_owned())
                    .tab_index(0)
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        if event.keystroke.key == "space" {
                            this.choose_create_image(window, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .child(zone)
                    .into_any_element()
            };
            let can_submit = !self.saving
                && !self.create_name.read(cx).value().trim().is_empty()
                && (self.create_mode != CreateTargetMode::GenerationNode
                    || self.create_generation_kind != app::GenerationKind::Audio
                    || self.create_audio_mode.is_some());
            let create_gen_kind = self.create_generation_kind;
            let gen_kind_label = match create_gen_kind {
                app::GenerationKind::Image => t!("canvas.semantic.generation.image"),
                app::GenerationKind::Video => t!("canvas.semantic.generation.video"),
                app::GenerationKind::Text => t!("canvas.semantic.generation.text"),
                app::GenerationKind::Audio => t!("canvas.semantic.generation.audio"),
                _ => t!("canvas.semantic.generation.image"),
            };
            let generation_kind_menu = SelectTrigger::new("semantic-library-create-gen-kind")
                .min_w_0()
                .label(gen_kind_label)
                .dropdown_menu({
                    let panel = cx.entity().downgrade();
                    move |menu, _, cx| {
                        let options = [
                            (
                                app::GenerationKind::Image,
                                "canvas.semantic.generation.image",
                            ),
                            (
                                app::GenerationKind::Video,
                                "canvas.semantic.generation.video",
                            ),
                            (app::GenerationKind::Text, "canvas.semantic.generation.text"),
                            (
                                app::GenerationKind::Audio,
                                "canvas.semantic.generation.audio",
                            ),
                        ];
                        options.into_iter().fold(menu, |menu, (kind, key)| {
                            let panel = panel.clone();
                            menu.item(
                                check_menu_item(t!(key), kind == create_gen_kind, None, cx)
                                    .on_click(move |_, _, cx| {
                                        if let Some(panel) = panel.upgrade() {
                                            panel.update(cx, |library, cx| {
                                                library.set_create_generation_kind(kind, cx);
                                            });
                                        }
                                    }),
                            )
                        })
                    }
                })
                .into_any_element();
            let current_audio_mode = self.create_audio_mode;
            let audio_mode_menu = (self.create_mode == CreateTargetMode::GenerationNode
                && self.create_generation_kind == app::GenerationKind::Audio)
                .then(|| {
                    let label = match current_audio_mode {
                        Some(app::AudioMode::Tts) => t!("canvas.semantic.audio_mode.tts"),
                        Some(app::AudioMode::Music) => t!("canvas.semantic.audio_mode.music"),
                        Some(app::AudioMode::SoundEffect) => t!("canvas.semantic.audio_mode.sfx"),
                        Some(_) | None => t!("workspace.library.select_audio_mode"),
                    };
                    SelectTrigger::new("semantic-library-create-audio-mode")
                        .min_w_0()
                        .label(label)
                        .dropdown_menu({
                            let panel = cx.entity().downgrade();
                            move |menu, _, cx| {
                                let modes = [
                                    (app::AudioMode::Tts, "canvas.semantic.audio_mode.tts"),
                                    (app::AudioMode::Music, "canvas.semantic.audio_mode.music"),
                                    (
                                        app::AudioMode::SoundEffect,
                                        "canvas.semantic.audio_mode.sfx",
                                    ),
                                ];
                                modes.into_iter().fold(menu, |menu, (mode, key)| {
                                    let panel = panel.clone();
                                    menu.item(
                                        check_menu_item(
                                            t!(key),
                                            current_audio_mode == Some(mode),
                                            None,
                                            cx,
                                        )
                                        .on_click(
                                            move |_, _, cx| {
                                                if let Some(panel) = panel.upgrade() {
                                                    panel.update(cx, |library, cx| {
                                                        library.set_create_audio_mode(mode, cx);
                                                    });
                                                }
                                            },
                                        ),
                                    )
                                })
                            }
                        })
                        .into_any_element()
                });
            v_flex()
                .id("semantic-library-create")
                .w_full()
                .min_w_0()
                .gap(theme.style.space.control_gap)
                .p(theme.style.space.control_gap)
                .rounded(theme.style.radius.md)
                .bg(theme.colors.surface.sunken)
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" && this.creating && !this.saving {
                        this.cancel_create(window, cx);
                        cx.stop_propagation();
                    }
                }))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap(theme.style.space.control_gap)
                        .child(
                            div().flex_1().min_w_0().child(
                                InputField::new(&self.create_name)
                                    .disabled(self.saving)
                                    .aria_label(t!("workspace.library.create_name").into_owned())
                                    .w_full(),
                            ),
                        )
                        .child(if self.create_mode == CreateTargetMode::GenerationNode {
                            generation_kind_menu
                        } else {
                            category_menu
                        })
                        .children(audio_mode_menu)
                        .child(
                            action_button("semantic-library-create-submit", can_submit, cx)
                                .label(t!("workspace.library.create_submit"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.submit_create(window, cx);
                                })),
                        )
                        .child(
                            IconButton::new(
                                "semantic-library-create-cancel",
                                Icon::new(concept(Concept::Close)),
                                t!("workspace.library.create_cancel"),
                            )
                            .disabled(self.saving)
                            .with_size(Size::Small)
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.cancel_create(window, cx);
                                },
                            )),
                        ),
                )
                .when(self.create_mode == CreateTargetMode::Entity, |row| {
                    row.child(image_drop)
                })
                .when_some(self.create_error.clone(), |row, error| {
                    row.child(
                        typography(div(), TypographyRole::Caption, Size::Small, cx)
                            .text_color(theme.colors.status.danger)
                            .child(error),
                    )
                })
                .when(self.saving, |row| {
                    row.child(
                        div()
                            .id("semantic-library-saving")
                            .role(Role::Status)
                            .child(
                                typography(div(), TypographyRole::Caption, Size::Small, cx)
                                    .text_color(theme.colors.text.muted)
                                    .child(t!("workspace.library.saving")),
                            ),
                    )
                })
        });
        let batch_rows = self
            .batch
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let status = match item.status {
                    BatchImageStatus::Queued => t!("workspace.library.batch_queued"),
                    BatchImageStatus::Importing => t!("workspace.library.batch_importing"),
                    BatchImageStatus::Created => t!("workspace.library.batch_created"),
                    BatchImageStatus::Conflict => t!("workspace.library.batch_conflict"),
                    BatchImageStatus::Failed => t!("workspace.library.batch_failed"),
                };
                h_flex()
                    .id(SharedString::from(format!(
                        "semantic-library-batch-{index}"
                    )))
                    .w_full()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(
                        typography(
                            div().flex_1().min_w_0().truncate(),
                            TypographyRole::Control,
                            Size::Small,
                            cx,
                        )
                        .child(item.name.clone()),
                    )
                    .child(
                        typography(div(), TypographyRole::Caption, Size::Small, cx)
                            .text_color(match item.status {
                                BatchImageStatus::Failed => theme.colors.status.danger,
                                BatchImageStatus::Conflict => theme.colors.status.warning,
                                BatchImageStatus::Created => theme.colors.status.success,
                                BatchImageStatus::Queued | BatchImageStatus::Importing => {
                                    theme.colors.text.muted
                                }
                            })
                            .child(status),
                    )
                    .when_some(item.detail.clone(), |row, detail| {
                        row.child(
                            typography(
                                div().max_w(px(120.)).truncate(),
                                TypographyRole::Caption,
                                Size::Small,
                                cx,
                            )
                            .text_color(theme.colors.text.muted)
                            .child(detail),
                        )
                    })
                    .when(item.status == BatchImageStatus::Failed, |row| {
                        row.child(
                            action_button_sized(
                                SharedString::from(format!("semantic-library-retry-{index}")),
                                !self.batch_importing,
                                Size::Small,
                                cx,
                            )
                            .label(t!("workspace.library.batch_retry"))
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.retry_batch_item(index, window, cx);
                                },
                            )),
                        )
                    })
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        let batch_panel = (!self.batch.is_empty()).then(|| {
            v_flex()
                .id("semantic-library-batch")
                .w_full()
                .min_w_0()
                .gap(theme.style.space.field_detail_gap)
                .p(theme.style.space.control_gap)
                .rounded(theme.style.radius.md)
                .bg(theme.colors.surface.sunken)
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            typography(div(), TypographyRole::Control, size, cx).child(t!(
                                "workspace.library.batch_title",
                                count = self.batch.len()
                            )),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap(theme.style.space.field_detail_gap)
                                .child(
                                    action_button_sized(
                                        "semantic-library-batch-import",
                                        true,
                                        Size::Small,
                                        cx,
                                    )
                                    .label(t!("workspace.library.batch_import"))
                                    .on_click(cx.listener(
                                        |this, _, window, cx| {
                                            this.import_batch(window, cx);
                                        },
                                    )),
                                )
                                .child(
                                    IconButton::new(
                                        "semantic-library-batch-dismiss",
                                        Icon::new(concept(Concept::Close)),
                                        t!("workspace.library.batch_dismiss"),
                                    )
                                    .disabled(self.batch_importing)
                                    .with_size(Size::Small)
                                    .on_click(cx.listener(|this, _, _, cx| this.clear_batch(cx))),
                                ),
                        ),
                )
                .children(batch_rows)
                .into_any_element()
        });
        let drop_panel = cx.entity().downgrade();
        let grid_drop = move |paths: &ExternalPaths, _: &mut Window, cx: &mut App| {
            let images = paths
                .paths()
                .iter()
                .filter(|path| is_image_path(path))
                .cloned()
                .collect::<Vec<_>>();
            if let Some(panel) = drop_panel.upgrade() {
                panel.update(cx, |library, cx| library.queue_images(&images, cx));
            }
        };
        v_flex()
            .id("semantic-library")
            .test_support()
            .size_full()
            .min_h_0()
            .pb(theme.style.space.panel_padding)
            .gap(theme.style.space.section_gap)
            .child(
                v_flex()
                    .id("semantic-library-toolbar")
                    .w_full()
                    .min_w_0()
                    .gap(theme.style.space.control_gap)
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap(theme.style.space.control_gap)
                            .child(
                                div()
                                    .id(LIBRARY_SEARCH_ID)
                                    .test_support()
                                    .flex_1()
                                    .min_w_0()
                                    .child(SearchField::new(&self.search).with_size(Size::Small)),
                            )
                            .child(
                                SelectTrigger::new("semantic-library-new")
                                    .with_size(Size::Small)
                                    .label(t!("workspace.library.new_item"))
                                    .dropdown_menu({
                                        let panel = cx.entity().downgrade();
                                        move |menu, _, cx| {
                                            let entity_panel = panel.clone();
                                            let node_panel = panel.clone();
                                            let import_panel = panel.clone();
                                            menu.item(
                                                check_menu_item(
                                                    t!("workspace.library.new_entity"),
                                                    false,
                                                    Some(Icon::new(concept(Concept::Entity))),
                                                    cx,
                                                )
                                                .on_click(move |_, window, cx| {
                                                    if let Some(panel) = entity_panel.upgrade() {
                                                        panel.update(cx, |library, cx| {
                                                            library.begin_create(window, cx);
                                                        });
                                                    }
                                                }),
                                            )
                                            .item(
                                                check_menu_item(
                                                    t!("workspace.library.new_generation_node"),
                                                    false,
                                                    Some(Icon::new(concept(Concept::Generate))),
                                                    cx,
                                                )
                                                .on_click(move |_, window, cx| {
                                                    if let Some(panel) = node_panel.upgrade() {
                                                        panel.update(cx, |library, cx| {
                                                            library.begin_create_generation_node(
                                                                window, cx,
                                                            );
                                                        });
                                                    }
                                                }),
                                            )
                                            .item(
                                                check_menu_item(
                                                    t!("workspace.library.import_image"),
                                                    false,
                                                    Some(Icon::new(concept(Concept::Image))),
                                                    cx,
                                                )
                                                .on_click(move |_, window, cx| {
                                                    if let Some(panel) = import_panel.upgrade() {
                                                        panel.update(cx, |library, cx| {
                                                            library.choose_create_image(window, cx);
                                                        });
                                                    }
                                                }),
                                            )
                                        }
                                    }),
                            ),
                    )
                    .child(
                        h_flex()
                            .id("semantic-library-filters")
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap(theme.style.space.control_gap)
                            .child(div().flex_1().min_w_0().child(filter_trigger))
                            .child(import_button),
                    ),
            )
            .when_some(create_row, |library, row| library.child(row))
            .when_some(self.search_cleared_notice.clone(), |library, notice| {
                library.child(
                    h_flex()
                        .id("semantic-library-search-cleared-notice")
                        .w_full()
                        .py(theme.style.space.field_detail_gap)
                        .items_center()
                        .justify_between()
                        .gap(theme.style.space.control_gap)
                        .child(
                            typography(
                                div().flex_1().min_w_0(),
                                TypographyRole::Caption,
                                Size::Small,
                                cx,
                            )
                            .text_color(theme.colors.text.muted)
                            .child(notice),
                        )
                        .child(
                            IconButton::new(
                                "semantic-library-dismiss-search-notice",
                                Icon::new(concept(Concept::Close)),
                                t!("workspace.library.batch_dismiss"),
                            )
                            .with_size(Size::Small)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.search_cleared_notice = None;
                                cx.notify();
                            })),
                        ),
                )
            })
            .when_some(batch_panel, |library, panel| library.child(panel))
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .track_focus(&self.focus_handle)
                    .id("semantic-library-grid")
                    .key_context("SemanticLibrary")
                    .on_action(cx.listener(|this, _: &AddSelectionToCanvas, _, cx| {
                        this.add_selection_to_canvas(cx);
                    }))
                    .on_drop(grid_drop)
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        if event.keystroke.modifiers.modified() {
                            return;
                        }
                        match event.keystroke.key.as_str() {
                            "up" => {
                                this.move_selection_grid(0, -1, cx);
                                cx.stop_propagation();
                            }
                            "down" => {
                                this.move_selection_grid(0, 1, cx);
                                cx.stop_propagation();
                            }
                            "left" => {
                                this.move_selection_grid(-1, 0, cx);
                                cx.stop_propagation();
                            }
                            "right" => {
                                this.move_selection_grid(1, 0, cx);
                                cx.stop_propagation();
                            }
                            "enter" => {
                                this.activate_selected(cx);
                                cx.stop_propagation();
                            }
                            "escape" => {
                                if cx.stop_active_drag(window) {
                                    cx.stop_propagation();
                                } else if this.creating && !this.saving {
                                    this.cancel_create(window, cx);
                                    cx.stop_propagation();
                                }
                            }
                            _ => {}
                        }
                    }))
                    .when(row_count == 0, |list| {
                        let empty_variant = library_empty_state_variant(has_entries);
                        let empty_state = if has_entries {
                            EmptyState::new(
                                "semantic-library-no-results",
                                Icon::new(concept(Concept::Search)),
                                t!("workspace.library.no_results"),
                            )
                            .variant(empty_variant)
                            .description(t!("workspace.library.no_results_body"))
                            .action(
                                action_button("semantic-library-clear-filters", true, cx)
                                    .small()
                                    .label(t!("workspace.library.clear_filters_action"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.clear_filters(window, cx);
                                    })),
                            )
                            .into_any_element()
                        } else {
                            EmptyState::new(
                                "semantic-library-empty",
                                Icon::new(concept(Concept::AssetLibrary)),
                                t!("workspace.library.empty_title"),
                            )
                            .variant(empty_variant)
                            .description(t!("workspace.library.empty_body"))
                            .action(
                                h_flex()
                                    .items_center()
                                    .gap(theme.style.space.control_gap)
                                    .child(
                                        action_button("semantic-library-empty-create", true, cx)
                                            .small()
                                            .label(t!("workspace.library.new_entity"))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.begin_create(window, cx);
                                            })),
                                    )
                                    .child(
                                        action_button("semantic-library-empty-import", true, cx)
                                            .small()
                                            .label(t!("workspace.library.import_image"))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.choose_create_image(window, cx);
                                            })),
                                    ),
                            )
                            .into_any_element()
                        };
                        list.items_center().justify_center().child(empty_state)
                    })
                    .when(row_count > 0, |list| list.child(self.grid.clone())),
            )
            .when(!selected.is_empty(), |library| {
                let count = selected.len();
                let primary = selected.first().cloned().unwrap_or_default();
                library.child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .justify_between()
                        .gap(theme.style.space.control_gap)
                        .child(
                            typography(div().truncate(), TypographyRole::Caption, Size::Small, cx)
                                .text_color(theme.colors.text.muted)
                                .child(if count == 1 {
                                    primary
                                } else {
                                    t!("canvas.semantic.selection.count", count = count)
                                        .into_owned()
                                }),
                        )
                        .child(
                            action_button("semantic-library-add-to-canvas", true, cx)
                                .small()
                                .label(t!("canvas.semantic.add_to_canvas"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.add_selection_to_canvas(cx);
                                })),
                        ),
                )
            })
    }
}

struct SemanticLibraryGrid {
    panel: WeakEntity<SemanticLibrary>,
    thumbnails: Entity<ThumbnailCache>,
    scroll: UniformListScrollHandle,
    width: Rc<Cell<Pixels>>,
    interest: Rc<Cell<Option<SemanticGridInterest>>>,
    _panel_subscription: Subscription,
    _thumbnails_subscription: Subscription,
}

impl SemanticLibraryGrid {
    fn new(
        panel: Entity<SemanticLibrary>,
        thumbnails: Entity<ThumbnailCache>,
        scroll: UniformListScrollHandle,
        cx: &mut Context<Self>,
    ) -> Self {
        let panel_subscription = cx.observe(&panel, |_, _, cx| cx.notify());
        let thumbnails_subscription = cx.observe(&thumbnails, |_, _, cx| cx.notify());
        Self {
            panel: panel.downgrade(),
            thumbnails,
            scroll,
            width: Rc::new(Cell::new(Pixels::ZERO)),
            interest: Rc::new(Cell::new(None)),
            _panel_subscription: panel_subscription,
            _thumbnails_subscription: thumbnails_subscription,
        }
    }
}

impl Render for SemanticLibraryGrid {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(panel) = self.panel.upgrade() else {
            return div().into_any_element();
        };
        let theme = cx.global::<AppTheme>().clone();
        let card_height = library_card_height(&theme);
        let row_height = library_row_height(&theme);
        let grid_gap = theme.style.space.section_gap;
        let (entries, visible_revision, columns, selection) = panel.read_with(cx, |library, cx| {
            let entries = library.visible_entries_shared();
            let revision = library.visible_revision.get();
            let columns = library.grid_columns(cx);
            (entries, revision, columns, library.selection.clone())
        });
        let row_count = entries.len().div_ceil(columns.max(1));
        if row_count == 0 {
            return div().into_any_element();
        }
        let selected_indices = (selection.len() > 1).then(|| {
            let selected: HashSet<&str> = selection.iter().map(String::as_str).collect();
            entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| selected.contains(entry.address.as_str()))
                .map(|(index, _)| index)
                .collect::<HashSet<usize>>()
        });
        let multi_drag = (selection.len() > 1)
            .then(|| panel.read_with(cx, |library, _| library.selection_drag_addresses()));
        let rows_panel = panel.clone();
        let rows_thumbnails = self.thumbnails.clone();
        let rows_entries = entries.clone();
        let rows_selection = selection.clone();
        let rows_selected_indices = selected_indices.clone();
        let rows_multi_drag = multi_drag.clone();
        let rows = move |range: Range<usize>, window: &mut Window, cx: &mut App| {
            range
                .map(|row| {
                    let start = row * columns;
                    let card_count = columns.saturating_sub(library_row_spacers(
                        row,
                        rows_entries.len(),
                        columns,
                    ));
                    let cards = (0..columns)
                        .map(|column| match rows_entries.get(start + column) {
                            Some(entry) if column < card_count => {
                                let is_selected = match &rows_selected_indices {
                                    Some(indices) => indices.contains(&(start + column)),
                                    None => rows_selection
                                        .first()
                                        .is_some_and(|address| address == &entry.address),
                                };
                                let addresses = if is_selected {
                                    rows_multi_drag
                                        .clone()
                                        .unwrap_or_else(|| entry.drag_addresses.clone())
                                } else {
                                    entry.drag_addresses.clone()
                                };
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .min_h(card_height)
                                    .child(library_card(
                                        entry,
                                        is_selected,
                                        card_height,
                                        addresses,
                                        &rows_thumbnails,
                                        rows_panel.clone(),
                                        window,
                                        cx,
                                    ))
                                    .into_any_element()
                            }
                            _ => div()
                                .flex_1()
                                .min_w_0()
                                .min_h(card_height)
                                .into_any_element(),
                        })
                        .collect::<Vec<_>>();
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .min_h(row_height)
                        .items_start()
                        .pb(grid_gap)
                        .gap(grid_gap)
                        .children(cards)
                        .into_any_element()
                })
                .collect::<Vec<_>>()
        };
        let interest_thumbnails = self.thumbnails.clone();
        let interest_panel = self.panel.clone();
        let interest_entries = entries.clone();
        let interest_scroll = self.scroll.clone();
        let width = self.width.clone();
        let interest = self.interest.clone();
        div()
            .on_children_prepainted(move |bounds, window, cx| {
                let Some(first) = bounds.first().copied() else {
                    return;
                };
                if first.size.width <= px(0.) || first.size.height <= px(0.) {
                    return;
                }
                let measured_width = first.size.width;
                if width.get() != measured_width {
                    width.set(measured_width);
                    let panel = interest_panel.clone();
                    window.defer(cx, move |_window, cx| {
                        if let Some(panel) = panel.upgrade() {
                            panel.update(cx, |library, cx| {
                                if library.grid_width != measured_width {
                                    library.grid_width = measured_width;
                                    cx.notify();
                                }
                            });
                        }
                    });
                }
                let viewport_height = first.size.height.as_f32();
                let (offset, max_offset) = {
                    let scroll_handle = interest_scroll.0.borrow();
                    (
                        (-scroll_handle.base_handle.offset().y).max(px(0.)).as_f32(),
                        scroll_handle.base_handle.max_offset().y.as_f32(),
                    )
                };
                let visible_range =
                    visible_row_range(row_count, offset, viewport_height, max_offset);
                let visible_start = visible_range.start;
                let visible_end = visible_range.end;
                let prefetch_start = visible_start.saturating_sub(PREFETCH_ROWS);
                let prefetch_end = (visible_end + PREFETCH_ROWS).min(row_count);
                let scale = window.scale_factor();
                let interest_key = SemanticGridInterest {
                    visible_start,
                    visible_end,
                    prefetch_start,
                    prefetch_end,
                    visible_revision,
                    scale_bits: scale.to_bits(),
                    row_bits: row_height.as_f32().to_bits(),
                    columns,
                };
                if interest.get() == Some(interest_key) {
                    return;
                }
                interest.set(Some(interest_key));
                let mut visible = Vec::new();
                let mut prefetch = Vec::new();
                thumbnail_requests_for_rows(
                    &interest_entries,
                    visible_start..visible_end,
                    columns,
                    scale,
                    &mut visible,
                );
                thumbnail_requests_for_rows(
                    &interest_entries,
                    prefetch_start..visible_start,
                    columns,
                    scale,
                    &mut prefetch,
                );
                thumbnail_requests_for_rows(
                    &interest_entries,
                    visible_end..prefetch_end,
                    columns,
                    scale,
                    &mut prefetch,
                );
                if interest_thumbnails
                    .read(cx)
                    .matches_interest(&visible, &prefetch)
                {
                    return;
                }
                let cache = interest_thumbnails.clone();
                let panel = interest_panel.clone();
                let cache_id = cache.entity_id();
                window.defer(cx, move |window, cx| {
                    let still_current = panel
                        .read_with(cx, |library, _| library.thumbnails.entity_id() == cache_id)
                        .unwrap_or(false);
                    if !still_current {
                        return;
                    }
                    cache.update(cx, |cache, cx| {
                        cache.replace_interest(visible, prefetch, window, cx);
                    });
                });
            })
            .id("semantic-library-grid-scroll")
            .test_support()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                uniform_list("semantic-library-rows", row_count, rows)
                    .track_scroll(&self.scroll)
                    .flex_1()
                    .min_h_0(),
            )
            .into_any_element()
    }
}

pub(crate) fn is_image_path(path: &std::path::Path) -> bool {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    matches!(
        extension.as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "avif" | "tif" | "tiff"
    )
}

fn filter_key(filter: LibraryFilter) -> &'static str {
    match filter {
        LibraryFilter::All => "all",
        LibraryFilter::Characters => "characters",
        LibraryFilter::Locations => "locations",
        LibraryFilter::Props => "props",
        LibraryFilter::Styles => "styles",
        LibraryFilter::Voices => "voices",
        LibraryFilter::OtherEntities => "other-entities",
        LibraryFilter::GenerationNodes => "generation-nodes",
        LibraryFilter::Documents => "documents",
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use app::test_support::TestAppHarness;
    use app::{AppHandle, CreativeDefaults, NewSemanticProject, WorkspacePath};
    use gpui_kit::component::{Root, WindowExt as _};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, Entity, TestAppContext};
    use theme::{ThemePreference, ThemeRegistry};

    use super::{
        DeleteConfirmationCopy, LibraryEntryGroup, SemanticLibrary, SemanticLibraryEvent,
        library_entry_concept, primary_media_source, visible_row_range,
    };
    use crate::design::icons::Concept;
    use crate::i18n::{LocalePreference, scope_locale};
    use crate::state::AppState;

    const ENTITY_XML: &str = r#"<entity id="hero" kind="character" name="Hero">
  <variant id="default" name="Base">
    <desc>Calm</desc>
  </variant>
</entity>
"#;

    const SHOT_XML: &str = r#"<image-gen id="shot" name="Shot">
  <params provider="studio" model="image-preview" />
  <prompt>paint a doorway</prompt>
</image-gen>
"#;

    const REFERENCE_XML: &str = r#"<entity id="inn" kind="location" name="Inn">
  <variant id="default" name="Base">
    <desc>@{hero}</desc>
  </variant>
</entity>
"#;

    struct LibraryProject {
        runtime: tokio::runtime::Runtime,
        harness: TestAppHarness,
        state: Entity<AppState>,
        _directory: tempfile::TempDir,
    }

    fn start_library_project(cx: &mut TestAppContext) -> LibraryProject {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        crate::state::runtime::install(runtime.handle().clone());
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Library")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        write_file(&handle, &runtime, "entities/hero.xml", ENTITY_XML);
        write_file(&handle, &runtime, "nodes/shot.xml", SHOT_XML);
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        LibraryProject {
            runtime,
            harness,
            state,
            _directory: directory,
        }
    }

    fn write_file(handle: &AppHandle, runtime: &tokio::runtime::Runtime, path: &str, text: &str) {
        let path = WorkspacePath::parse(path).expect("workspace path");
        runtime
            .block_on(handle.write_project_file(&path, text, None))
            .expect("project file written");
    }

    fn add_library_window<'a>(
        cx: &'a mut TestAppContext,
        state: Entity<AppState>,
    ) -> (Entity<SemanticLibrary>, &'a mut gpui_kit::VisualTestContext) {
        let captured: Rc<RefCell<Option<Entity<SemanticLibrary>>>> = Rc::new(RefCell::new(None));
        let slot = captured.clone();
        let (_, window) = cx.add_window_view(move |window, cx| {
            let library = cx.new(|cx| SemanticLibrary::new(state, window, cx));
            *slot.borrow_mut() = Some(library.clone());
            Root::new(library, window, cx)
        });
        let library = captured.borrow().clone().expect("library view attached");
        (library, window)
    }

    fn render_library(window: &mut gpui_kit::VisualTestContext) {
        for _ in 0..4 {
            window.update(|window, cx| window.render_frame(cx));
            window.run_until_parked();
        }
    }

    fn pump(runtime: &tokio::runtime::Runtime) {
        runtime.block_on(async {
            tokio::time::sleep(Duration::from_millis(5)).await;
        });
    }

    #[gpui_kit::test]
    fn primary_media_source_prefers_default_variant_and_falls_back_to_any_variant(
        cx: &mut TestAppContext,
    ) {
        let project = start_library_project(cx);
        let handle = project.harness.handle();
        write_file(
            &handle,
            &project.runtime,
            "entities/cover-default.xml",
            "<entity id=\"cover-default\" kind=\"character\" name=\"Cover Default\"><variant id=\"default\" name=\"Base\"><desc /><media id=\"hero\" src=\"media/imports/hero.png\" /></variant><variant id=\"alt\" name=\"Alt\"><desc /><media id=\"alt\" src=\"media/imports/alt.png\" /></variant></entity>",
        );
        write_file(
            &handle,
            &project.runtime,
            "entities/cover-fallback.xml",
            "<entity id=\"cover-fallback\" kind=\"character\" name=\"Cover Fallback\"><variant id=\"default\" name=\"Base\"><desc /></variant><variant id=\"alt\" name=\"Alt\"><desc /><media id=\"first\" src=\"media/imports/first-alt.png\" /><media id=\"second\" src=\"media/imports/second-alt.png\" /></variant></entity>",
        );
        project
            .runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        cx.update(|cx| project.state.update(cx, |state, cx| state.resync(cx)));
        cx.update(|cx| {
            let state = project.state.read(cx);
            let snapshot = state.semantic_snapshot().expect("snapshot");
            let default_row = snapshot.row("cover-default").expect("default entity");
            assert_eq!(
                primary_media_source(snapshot, default_row),
                Some("media/imports/hero.png".to_owned())
            );
            let fallback_row = snapshot.row("cover-fallback").expect("fallback entity");
            assert_eq!(
                primary_media_source(snapshot, fallback_row),
                Some("media/imports/first-alt.png".to_owned())
            );
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[gpui_kit::test]
    fn library_entries_offer_context_menu_and_more_actions_for_entities_and_generation_nodes(
        cx: &mut TestAppContext,
    ) {
        let _locale = scope_locale(LocalePreference::En, None);
        let project = start_library_project(cx);
        let (library, window) = add_library_window(cx, project.state.clone());
        render_library(window);
        window.update(|window, _| {
            for address in ["hero", "shot"] {
                assert!(
                    window
                        .try_find(format!("semantic-library-more-{address}"))
                        .is_some(),
                    "more action missing for {address}"
                );
                assert!(
                    window
                        .try_find(format!("semantic-library-card-{address}"))
                        .is_some(),
                    "card missing for {address}"
                );
            }
        });
        for address in ["hero", "shot"] {
            window.update(|window, cx| {
                window.right_click(format!("semantic-library-card-{address}"), cx);
            });
            window.run_until_parked();
            window.update(|window, cx| {
                window.render_frame(cx);
                let mut menu = window.within("popup-menu");
                assert!(
                    menu.try_find_by_label("Add to canvas").is_some(),
                    "context menu missing add-to-canvas for {address}"
                );
                assert!(
                    menu.try_find_by_label("Delete from library…").is_some(),
                    "context menu missing delete for {address}"
                );
                menu.press("escape", cx);
            });
            window.run_until_parked();
            window.update(|window, cx| {
                window.click(format!("semantic-library-more-{address}"), cx);
            });
            window.run_until_parked();
            window.update(|window, cx| {
                window.render_frame(cx);
                let mut menu = window.within("popup-menu");
                assert!(
                    menu.try_find_by_label("Delete from library…").is_some(),
                    "more menu missing delete for {address}"
                );
                menu.press("escape", cx);
            });
            window.run_until_parked();
        }
        window.update(|_, cx| assert_eq!(library.read(cx).selected_address(), None));
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[test]
    fn delete_confirmation_copy_names_target_and_counts() {
        {
            let _locale = scope_locale(LocalePreference::En, None);
            let empty = DeleteConfirmationCopy::new("Hero", 0, 0);
            assert_eq!(empty.title.as_ref(), "Delete \"Hero\" from the library?");
            assert_eq!(empty.references.as_ref(), "No other items reference it.");
            assert_eq!(
                empty.canvas_cards.as_ref(),
                "No canvas cards will be removed."
            );
            let referenced = DeleteConfirmationCopy::new("Hero", 3, 2);
            assert_eq!(
                referenced.references.as_ref(),
                "3 references point to it and will become broken."
            );
            assert_eq!(
                referenced.canvas_cards.as_ref(),
                "2 canvas cards will also be removed."
            );
            let single = DeleteConfirmationCopy::new("Hero", 1, 1);
            assert_eq!(
                single.references.as_ref(),
                "1 reference points to it and will become broken."
            );
            assert_eq!(
                single.canvas_cards.as_ref(),
                "1 canvas card will also be removed."
            );
        }
        let _locale = scope_locale(LocalePreference::ZhCn, None);
        let chinese = DeleteConfirmationCopy::new("林霄", 2, 4);
        assert_eq!(chinese.title.as_ref(), "从库中彻底删除“林霄”？");
        assert_eq!(
            chinese.references.as_ref(),
            "有 2 处引用指向它，删除后这些引用将失效。"
        );
        assert_eq!(
            chinese.canvas_cards.as_ref(),
            "同时会移除画布上的 4 张卡片。"
        );
    }

    #[gpui_kit::test]
    fn confirming_library_delete_removes_symbol_clears_selection_and_emits_deleted(
        cx: &mut TestAppContext,
    ) {
        let _locale = scope_locale(LocalePreference::En, None);
        let project = start_library_project(cx);
        let handle = project.harness.handle();
        write_file(&handle, &project.runtime, "entities/inn.xml", REFERENCE_XML);
        project
            .runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        project.state.update(cx, |state, cx| state.resync(cx));
        let (library, window) = add_library_window(cx, project.state.clone());
        render_library(window);
        let deleted = Rc::new(RefCell::new(Vec::new()));
        let captured = deleted.clone();
        let subscription = window.update(|_, cx| {
            cx.subscribe(&library, move |_, event: &SemanticLibraryEvent, _| {
                if let SemanticLibraryEvent::Deleted { address } = event {
                    captured.borrow_mut().push(address.clone());
                }
            })
        });
        window.update(|_, cx| {
            library.update(cx, |library, cx| {
                library.select("hero", cx);
            });
        });
        window.update(|window, cx| {
            library.update(cx, |library, cx| {
                library.request_delete_symbol("hero".to_owned(), window, cx);
            });
        });
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            window.run_until_parked();
            let active = window.update(|window, cx| {
                window.render_frame(cx);
                window.has_active_dialog(cx)
            });
            if active {
                break;
            }
            assert!(Instant::now() < deadline, "delete dialog never opened");
            pump(&project.runtime);
        }
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("semantic-library-delete-primary", cx);
        });
        let hero_path = WorkspacePath::parse("entities/hero.xml").expect("hero path");
        loop {
            window.run_until_parked();
            let removed = project
                .runtime
                .block_on(handle.read_project_file(&hero_path))
                .is_err();
            if removed && !deleted.borrow().is_empty() {
                break;
            }
            assert!(Instant::now() < deadline, "deleted hero was not wired");
            pump(&project.runtime);
        }
        window.run_until_parked();
        assert_eq!(deleted.borrow().len(), 1);
        assert_eq!(deleted.borrow().first().map(String::as_str), Some("hero"));
        window.update(|_, cx| {
            assert_eq!(library.read(cx).selected_address(), None);
            assert!(
                library
                    .read(cx)
                    .visible_entries(cx)
                    .iter()
                    .all(|entry| entry.address() != "hero")
            );
        });
        drop(subscription);
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }

    #[test]
    fn visible_row_range_uses_measured_uniform_row_height() {
        assert_eq!(visible_row_range(100, 0., 600., 19_400.), 0..4);
        assert_eq!(visible_row_range(100, 400., 600., 19_400.), 2..6);
    }

    #[test]
    fn visible_row_range_covers_every_row_when_content_fits() {
        assert_eq!(visible_row_range(3, 0., 900., 0.), 0..3);
        assert_eq!(visible_row_range(0, 0., 600., 0.), 0..0);
    }

    #[test]
    fn library_placeholders_use_the_entity_kind_concept() {
        assert_eq!(
            library_entry_concept(LibraryEntryGroup::Entity, Some("character")),
            Concept::Character
        );
        assert_eq!(
            library_entry_concept(LibraryEntryGroup::Entity, Some("location")),
            Concept::Location
        );
        assert_eq!(
            library_entry_concept(LibraryEntryGroup::Entity, Some("prop")),
            Concept::Prop
        );
        assert_eq!(
            library_entry_concept(LibraryEntryGroup::Entity, Some("style")),
            Concept::Style
        );
        assert_eq!(
            library_entry_concept(LibraryEntryGroup::Entity, Some("voice")),
            Concept::Voice
        );
        assert_eq!(
            library_entry_concept(LibraryEntryGroup::Entity, None),
            Concept::AssetLibrary
        );
        assert_eq!(
            library_entry_concept(LibraryEntryGroup::GenerationNode, None),
            Concept::Generate
        );
        assert_eq!(
            library_entry_concept(LibraryEntryGroup::Document, None),
            Concept::Document
        );
    }

    #[gpui_kit::test]
    fn non_empty_library_shows_filter_select_and_import_entry(cx: &mut TestAppContext) {
        let _locale = scope_locale(LocalePreference::En, None);
        let project = start_library_project(cx);
        let (_, window) = add_library_window(cx, project.state.clone());
        render_library(window);
        window.update(|window, cx| {
            assert!(window.try_find("semantic-library-filter").is_some());
            assert!(window.try_find("semantic-library-import").is_some());
            assert!(window.try_find("semantic-library-filter-all").is_none());
            window.click("semantic-library-new", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            let mut menu = window.within("popup-menu");
            assert!(menu.try_find_by_label("New entity").is_some());
            assert!(menu.try_find_by_label("New generation node").is_some());
            assert!(menu.try_find_by_label("Import image").is_some());
            menu.press("escape", cx);
        });
        project
            .runtime
            .block_on(project.harness.shutdown())
            .expect("test shutdown");
    }
}
