use std::rc::Rc;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{Icon, Selectable, Sizable, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, Elevation, TypographyRole};

use crate::design::icons::{Concept, concept};
use crate::design::{
    EmptyState, EmptyStateVariant, Row, SearchField, SegmentedControl, SegmentedItem, typography,
};
use crate::state::{AppState, AppStateEvent};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LibraryFilter {
    #[default]
    All,
    Entities,
    GenerationNodes,
    Documents,
    Canvases,
}

impl LibraryFilter {
    fn accepts(self, entry: &LibraryEntry) -> bool {
        match self {
            LibraryFilter::All => true,
            LibraryFilter::Entities => entry.group == LibraryEntryGroup::Entity,
            LibraryFilter::GenerationNodes => entry.group == LibraryEntryGroup::GenerationNode,
            LibraryFilter::Documents => entry.group == LibraryEntryGroup::Document,
            LibraryFilter::Canvases => entry.group == LibraryEntryGroup::Canvas,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryEntryGroup {
    Entity,
    GenerationNode,
    Document,
    Canvas,
}

impl LibraryEntryGroup {
    fn icon(self) -> Icon {
        Icon::new(match self {
            LibraryEntryGroup::Entity => concept(Concept::Projects),
            LibraryEntryGroup::GenerationNode => concept(Concept::Generate),
            LibraryEntryGroup::Document => concept(Concept::Document),
            LibraryEntryGroup::Canvas => concept(Concept::Canvas),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryEntry {
    address: String,
    name: String,
    id: String,
    group: LibraryEntryGroup,
    file: Option<String>,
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
        let name = name.into();
        let id = id.into();
        let normalized_name = normalize_query(&name);
        let normalized_id = normalize_query(&id);
        let pinyin = normalize_query(&name);
        let initials = initials(&normalized_name);
        Self {
            address,
            name,
            id,
            group,
            file: None,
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

    fn from_symbol(row: &app::SymbolRow) -> Option<Self> {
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
        Some(Self {
            address: row.address().to_owned(),
            name: row.display_name().to_owned(),
            id: row.root().as_str().to_owned(),
            group,
            file: Some(row.file().to_owned()),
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
        &self.name
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn group(&self) -> LibraryEntryGroup {
        self.group
    }

    pub fn file(&self) -> Option<&str> {
        self.file.as_deref()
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
}

pub fn entries_from_snapshot(snapshot: &app::SemanticSnapshot) -> Vec<LibraryEntry> {
    let mut entries = snapshot
        .core()
        .root_symbols()
        .filter_map(LibraryEntry::from_symbol)
        .collect::<Vec<_>>();
    sort_entries(&mut entries);
    entries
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
        LibraryEntryGroup::Canvas => 3,
    }
}

pub fn search_entries(entries: &[LibraryEntry], query: &str) -> Vec<usize> {
    let query = normalize_query(query);
    if query.is_empty() {
        return (0..entries.len()).collect();
    }
    let mut matches = entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| entry_score(entry, &query).map(|score| (score, index)))
        .collect::<Vec<_>>();
    matches.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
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
    if entry.initials.starts_with(query) {
        return Some(5);
    }
    if normalize_query(&entry.id).starts_with(query) {
        return Some(6);
    }
    if normalize_query(&entry.id).contains(query) {
        return Some(7);
    }
    None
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

#[derive(Clone, Debug)]
pub struct SemanticLibraryDrag {
    address: String,
    name: String,
    group: LibraryEntryGroup,
}

impl SemanticLibraryDrag {
    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn group(&self) -> LibraryEntryGroup {
        self.group
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SemanticLibraryEvent {
    Open { address: String },
    DragStarted { address: String },
}

pub struct SemanticLibrary {
    app_state: Entity<AppState>,
    search: Entity<InputState>,
    filter: LibraryFilter,
    entries: Vec<LibraryEntry>,
    canvases: Vec<LibraryEntry>,
    selected: Option<String>,
    snapshot_version: Option<u64>,
    focus_handle: FocusHandle,
    scroll: UniformListScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl SemanticLibrary {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("workspace.library.search_placeholder").into_owned())
        });
        let search_subscription = cx.subscribe_in(&search, window, |this, _, event, _, cx| {
            if matches!(
                event,
                InputEvent::Change | InputEvent::Focus | InputEvent::Blur
            ) {
                this.selected = None;
                cx.notify();
            }
        });
        let focus_handle = cx.focus_handle().tab_stop(true);
        let app_subscription = cx.observe(&app_state, |this, _, cx| {
            let version = this.app_state.read(cx).semantic_snapshot_version();
            if version != this.snapshot_version {
                this.refresh(cx);
            }
            cx.notify();
        });
        let state_subscription = cx.subscribe(&app_state, |this, _, event: &AppStateEvent, cx| {
            if matches!(
                event,
                AppStateEvent::ProjectChanged | AppStateEvent::SnapshotReplaced
            ) {
                this.refresh(cx);
                this.load_canvases(cx);
            }
        });
        let mut library = Self {
            app_state,
            search,
            filter: LibraryFilter::All,
            entries: Vec::new(),
            canvases: Vec::new(),
            selected: None,
            snapshot_version: None,
            focus_handle,
            scroll: UniformListScrollHandle::new(),
            _subscriptions: vec![search_subscription, app_subscription, state_subscription],
        };
        library.refresh(cx);
        library.load_canvases(cx);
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
        if let Some(selected) = self.selected.as_deref()
            && !self
                .all_entries()
                .iter()
                .any(|entry| entry.address == selected)
        {
            self.selected = None;
        }
        cx.notify();
    }

    fn load_canvases(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.snapshot_version;
        cx.spawn(async move |this, cx| {
            let mut canvases = Vec::new();
            let mut pending = vec![String::from("canvases")];
            while let Some(directory) = pending.pop() {
                let Ok(path) = app::WorkspacePath::parse(&directory) else {
                    continue;
                };
                let Ok(entries) = handle.list_project_entries(&path).await else {
                    continue;
                };
                for entry in entries {
                    if entry.is_directory() {
                        pending.push(entry.path().as_str().to_owned());
                    } else if entry.path().as_str().ends_with(".json") {
                        let path = entry.path().as_str().to_owned();
                        let name = path
                            .rsplit('/')
                            .next()
                            .unwrap_or(&path)
                            .trim_end_matches(".json")
                            .to_owned();
                        canvases.push(LibraryEntry::new(
                            path.clone(),
                            name,
                            path,
                            LibraryEntryGroup::Canvas,
                        ));
                    }
                }
            }
            sort_entries(&mut canvases);
            if let Some(this) = this.upgrade() {
                this.update(cx, |library, cx| {
                    if library.snapshot_version == generation {
                        library.canvases = canvases;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn all_entries(&self) -> Vec<LibraryEntry> {
        let mut entries = self.entries.clone();
        entries.extend(self.canvases.iter().cloned());
        entries
    }

    pub fn set_query(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| {
            input.set_value(query, window, cx);
            cx.emit(InputEvent::Change);
        });
        self.selected = None;
        cx.notify();
    }

    pub fn set_filter(&mut self, filter: LibraryFilter, cx: &mut Context<Self>) {
        if self.filter != filter {
            self.filter = filter;
            self.selected = None;
            cx.notify();
        }
    }

    pub fn selected_address(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    pub fn visible_entries(&self, cx: &App) -> Vec<LibraryEntry> {
        let query = self.search.read(cx).value().to_owned();
        let entries = self.all_entries();
        search_entries(&entries, &query)
            .into_iter()
            .filter_map(|index| entries.get(index).cloned())
            .filter(|entry| self.filter.accepts(entry))
            .collect()
    }

    pub fn select(&mut self, address: &str, cx: &mut Context<Self>) {
        if self.selected.as_deref() != Some(address) {
            self.selected = Some(address.to_owned());
            cx.notify();
        }
    }

    pub fn move_selection(&mut self, step: isize, cx: &mut Context<Self>) {
        let visible = self.visible_entries(cx);
        if visible.is_empty() {
            return;
        }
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
            self.selected = Some(entry.address.clone());
            self.scroll.scroll_to_item(index, ScrollStrategy::Center);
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
            self.selected = Some(address.clone());
            cx.emit(SemanticLibraryEvent::Open { address });
        }
    }

    fn open_entry(&mut self, address: &str, cx: &mut Context<Self>) {
        self.selected = Some(address.to_owned());
        cx.emit(SemanticLibraryEvent::Open {
            address: address.to_owned(),
        });
        cx.notify();
    }

    fn begin_drag(&mut self, entry: &LibraryEntry, _window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(entry.address.clone());
        cx.emit(SemanticLibraryEvent::DragStarted {
            address: entry.address.clone(),
        });
    }
}

fn library_entry_row(
    entry: &LibraryEntry,
    selected: bool,
    panel: Entity<SemanticLibrary>,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>().clone();
    let payload = SemanticLibraryDrag {
        address: entry.address.clone(),
        name: entry.name.clone(),
        group: entry.group,
    };
    let drag_library = panel.downgrade();
    let drag_entry = entry.clone();
    let drag_handler = move |value: &SemanticLibraryDrag,
                             _offset: Point<Pixels>,
                             window: &mut Window,
                             cx: &mut App| {
        if let Some(library) = drag_library.upgrade() {
            let entry = drag_entry.clone();
            library.update(cx, |library, cx| {
                library.begin_drag(&entry, window, cx);
            });
        }
        let name = value.name.clone();
        cx.new(|_| LibraryDragPreview { name })
    };
    let click_panel = panel.clone();
    let click_entry = entry.clone();
    let row = Row::new(SharedString::from(format!(
        "semantic-library-entry-{}",
        entry.address
    )))
    .with_size(Size::Small)
    .label(entry.name.clone())
    .leading(
        h_flex().items_center().gap_2().child(
            entry
                .group
                .icon()
                .small()
                .text_color(theme.colors.text.muted),
        ),
    )
    .trailing(
        h_flex().max_w(px(96.)).min_w_0().child(
            typography(div().truncate(), TypographyRole::Caption, Size::Small, cx)
                .text_color(theme.colors.text.muted)
                .child(entry.id.clone()),
        ),
    )
    .selected(selected)
    .on_click(move |_, _, cx| {
        let address = click_entry.address.clone();
        click_panel.update(cx, |library, cx| library.open_entry(&address, cx));
    });
    div()
        .id(SharedString::from(format!(
            "semantic-library-drag-{}",
            entry.address
        )))
        .w_full()
        .child(row)
        .on_drag(payload, drag_handler)
        .into_any_element()
}

struct LibraryDragPreview {
    name: String,
}

impl Render for LibraryDragPreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        div()
            .px_3()
            .py_1p5()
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
        let entries = Rc::new(self.visible_entries(cx));
        let row_count = entries.len();
        let scroll = self.scroll.clone();
        let panel = cx.entity();
        let selected = self.selected.clone();
        let filter = self.filter;
        let has_entries = !self.all_entries().is_empty();
        let filters = [
            (LibraryFilter::All, t!("workspace.library.filter.all")),
            (
                LibraryFilter::Entities,
                t!("workspace.library.filter.entities"),
            ),
            (
                LibraryFilter::GenerationNodes,
                t!("workspace.library.filter.generation_nodes"),
            ),
            (
                LibraryFilter::Documents,
                t!("workspace.library.filter.documents"),
            ),
            (
                LibraryFilter::Canvases,
                t!("workspace.library.filter.canvases"),
            ),
        ];
        let mut segmented = SegmentedControl::new("semantic-library-filter", filter).small();
        for (value, label) in filters {
            segmented = segmented.item(SegmentedItem::text(value, label));
        }
        segmented = segmented.on_change(cx.listener(|this, filter, _, cx| {
            this.set_filter(*filter, cx);
        }));
        v_flex()
            .id("semantic-library")
            .test_support()
            .size_full()
            .min_h_0()
            .gap_2()
            .child(SearchField::new(&self.search).with_size(Size::XSmall))
            .child(segmented)
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .track_focus(&self.focus_handle)
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        match event.keystroke.key.as_str() {
                            "up" => this.move_selection(-1, cx),
                            "down" => this.move_selection(1, cx),
                            "enter" => this.activate_selected(cx),
                            _ => {}
                        }
                    }))
                    .when(row_count == 0, |list| {
                        list.size_full()
                            .items_center()
                            .justify_center()
                            .child(if has_entries {
                                EmptyState::new(
                                    "semantic-library-no-results",
                                    Icon::new(concept(Concept::Search)),
                                    t!("workspace.library.no_results"),
                                )
                                .variant(EmptyStateVariant::Inline)
                                .description(t!("workspace.library.clear_filters"))
                            } else {
                                EmptyState::new(
                                    "semantic-library-empty",
                                    Icon::new(concept(Concept::AssetLibrary)),
                                    t!("workspace.library.empty_title"),
                                )
                                .variant(EmptyStateVariant::Inline)
                                .description(t!("workspace.library.empty_body"))
                            })
                    })
                    .when(row_count > 0, |list| {
                        list.child(
                            uniform_list("semantic-library-rows", row_count, {
                                let panel = panel.clone();
                                let selected = selected.clone();
                                move |range, _window, cx| {
                                    range
                                        .filter_map(|index| {
                                            entries.get(index).map(|entry| {
                                                library_entry_row(
                                                    entry,
                                                    selected.as_deref()
                                                        == Some(entry.address.as_str()),
                                                    panel.clone(),
                                                    cx,
                                                )
                                            })
                                        })
                                        .collect::<Vec<AnyElement>>()
                                }
                            })
                            .track_scroll(&scroll)
                            .flex_1()
                            .min_h_0(),
                        )
                    }),
            )
            .when_some(selected, |library, address| {
                library.child(
                    typography(div().truncate(), TypographyRole::Caption, Size::Small, cx)
                        .text_color(theme.colors.text.muted)
                        .child(address),
                )
            })
    }
}
