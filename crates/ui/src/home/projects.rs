use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::assets::IconName;
use gpui_kit::base::{Scrollbar, VirtualListScrollHandle, h_flex, v_flex, v_virtual_list};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu};
use gpui_kit::component::{Disableable, Icon, Sizable, Size as ControlSize, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::assets::{EmptyArtScene, empty_art_path};
use crate::design::dialog::{
    AppDialog, AppDialogWindowExt, DialogActions, DialogSize, DialogVariant,
};
use crate::design::icons::{Concept, concept};
use crate::design::media::cache::{DecodeTier, ThumbnailCache, ThumbnailRequest};
use crate::design::media::frame::{MediaFit, MediaItem, MediaSource};
use crate::design::{
    AppMenu, AppMenuItem, ArtTone, CoverArt, EmptyState, EmptyStateVariant, FeatureRow, Field,
    FilterBar, GenerativeArt, InlineAlert, InteractiveSurface, Row, SearchField, SectionHeader,
    SegmentedControl, SegmentedItem, StatusBadge, StatusTone, Surface, action_button, typography,
};
use crate::format::{self, integer};
use crate::home::new_project::{
    FolderPick, ProjectOpenFailure, open_project_request, pick_and_open_project, pick_folder,
    show_identity_conflict_dialog, show_legacy_migration_dialog, show_new_project_dialog,
    surface_picker_failure,
};
use crate::layout::{HeightClass, WindowClass};
use crate::shell::root::{Navigate, Route};
use crate::state::{AppState, AppStateEvent, ErrorCenter, UiPreferences};

const GRID_VIEW: &str = "grid";
const MAX_IN_FLIGHT_DETAILS: usize = 4;
const MAX_FEATURE_RESULTS: usize = 5;
const THUMBNAIL_CACHE_BYTES: usize = 64 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectSort {
    LastOpened,
    Name,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProjectFilter {
    All,
    Current,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProjectViewMode {
    Grid,
    List,
}

impl ProjectViewMode {
    fn from_preference(value: &str) -> Self {
        if value == GRID_VIEW {
            Self::Grid
        } else {
            Self::List
        }
    }

    fn preference(self) -> &'static str {
        match self {
            Self::Grid => GRID_VIEW,
            Self::List => "list",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProjectAction {
    Open,
    Rename,
    Export,
    Reveal,
    Relocate,
    Remove,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectCardSummary {
    name: Option<String>,
    description: Option<String>,
    cover: Option<PathBuf>,
    canvas_count: Option<usize>,
    last_opened_ms: Option<u64>,
    seed: String,
}

impl ProjectCardSummary {
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn cover(&self) -> Option<&Path> {
        self.cover.as_deref()
    }

    pub fn canvas_count(&self) -> Option<usize> {
        self.canvas_count
    }

    pub fn last_opened_ms(&self) -> Option<u64> {
        self.last_opened_ms
    }

    pub fn seed(&self) -> &str {
        &self.seed
    }
}

pub(crate) enum ProjectDetails {
    Loading,
    Ready(ProjectCardSummary),
    Missing,
    Unavailable,
}

#[derive(Clone, Default)]
pub(crate) struct RevealBatch {
    generation: u64,
    started: Option<Instant>,
    items: Vec<ElementId>,
}

impl RevealBatch {
    pub(crate) fn is_initial(&self) -> bool {
        self.generation == 0
    }

    pub(crate) fn start(&mut self, items: impl IntoIterator<Item = ElementId>, cx: &App) {
        self.generation = self.generation.wrapping_add(1);
        self.started = Some(cx.background_executor().now());
        self.items = items
            .into_iter()
            .take(cx.global::<AppTheme>().style.motion.stagger_max_items)
            .collect();
    }

    pub(crate) fn cancel(&mut self) {
        self.generation = self.generation.max(1);
        self.started = None;
    }

    fn is_running(&self, window: &Window, cx: &App) -> bool {
        let tokens = cx.global::<AppTheme>().style.motion;
        window.is_window_active()
            && !cx.reduce_motion()
            && self.started.is_some_and(|started| {
                cx.background_executor()
                    .now()
                    .saturating_duration_since(started)
                    < tokens.slow
            })
    }

    pub(crate) fn item(
        &self,
        id: &ElementId,
        child: AnyElement,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let Some(index) = self.items.iter().position(|item| item == id) else {
            return child;
        };
        let stage = div()
            .id((id.clone(), self.generation.to_string()))
            .w_full()
            .child(child);
        let Some(started) = self.started.filter(|_| self.is_running(window, cx)) else {
            return stage.into_any_element();
        };
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(started);
        let tokens = cx.global::<AppTheme>().style.motion;
        let delay = crate::motion::stagger_delay(index, cx);
        let last_delay =
            crate::motion::stagger_delay(tokens.stagger_max_items.saturating_sub(1), cx);
        let duration = tokens.fast.min(tokens.slow.saturating_sub(last_delay));
        if duration.is_zero() || elapsed >= delay + duration {
            return stage.into_any_element();
        }
        let progress = crate::motion::easing(crate::motion::MotionEasing::Enter, cx)
            .sample(elapsed.saturating_sub(delay).as_secs_f32() / duration.as_secs_f32());
        crate::shell::root::request_motion_frame(window);
        stage
            .relative()
            .top(tokens.distance_short * (1. - progress))
            .opacity(progress)
            .into_any_element()
    }
}

fn project_reveal_id(directory: &Path) -> ElementId {
    ElementId::Name(format!("project-reveal-{}", directory.display()).into())
}

pub struct ProjectsView {
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    search: Entity<InputState>,
    sort: ProjectSort,
    filter: ProjectFilter,
    query: String,
    reveal: RevealBatch,
    arranged: Vec<usize>,
    total: usize,
    details: HashMap<PathBuf, ProjectDetails>,
    thumbnails: Entity<ThumbnailCache>,
    grid_scroll: VirtualListScrollHandle,
    list_scroll: VirtualListScrollHandle,
    focus: FocusHandle,
    pending_details: VecDeque<PathBuf>,
    in_flight_details: usize,
    registry_generation: u64,
    open_menu: Option<PathBuf>,
    initial_registry: InitialRegistry,
    saw_registry_event: bool,
    _new_project_dialog: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

enum InitialRegistry {
    Pending,
    Loaded(Vec<app::ProjectSummary>),
    Failed,
    Resolved,
}

impl InitialRegistry {
    fn projects(&self) -> &[app::ProjectSummary] {
        match self {
            Self::Loaded(projects) => projects,
            Self::Pending | Self::Failed | Self::Resolved => &[],
        }
    }
}

pub fn arranged_project_indices<'a>(
    projects: impl IntoIterator<Item = (&'a str, &'a Path)>,
    query: &str,
    sort: ProjectSort,
) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    let mut matches = projects
        .into_iter()
        .enumerate()
        .filter(|(_, (name, directory))| matches_query(name, directory, &query))
        .map(|(index, (name, _))| (index, name.to_lowercase()))
        .collect::<Vec<_>>();
    match sort {
        ProjectSort::LastOpened => {}
        ProjectSort::Name => matches.sort_by(|left, right| left.1.cmp(&right.1)),
    }
    matches.into_iter().map(|(index, _)| index).collect()
}

fn matches_query(name: &str, directory: &Path, query: &str) -> bool {
    query.is_empty()
        || name.to_lowercase().contains(query)
        || directory.to_string_lossy().to_lowercase().contains(query)
}

pub(crate) fn visible_project_indices<'a>(
    projects: impl IntoIterator<Item = (&'a str, &'a Path)>,
    query: &str,
    filter: ProjectFilter,
    current: Option<&Path>,
) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    projects
        .into_iter()
        .enumerate()
        .filter(|(_, (name, directory))| {
            matches_query(name, directory, &query)
                && match filter {
                    ProjectFilter::All => true,
                    ProjectFilter::Current => current == Some(*directory),
                }
        })
        .map(|(index, _)| index)
        .collect()
}

fn sort_project_indices(
    projects: &[app::ProjectSummary],
    mut indices: Vec<usize>,
    sort: ProjectSort,
) -> Vec<usize> {
    if sort == ProjectSort::Name {
        indices.sort_by_key(|index| {
            projects
                .get(*index)
                .map(|project| project.name().to_lowercase())
                .unwrap_or_default()
        });
    }
    indices
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FeatureConditions {
    pub grid: bool,
    pub query_empty: bool,
    pub all_projects: bool,
    pub recent_sort: bool,
    pub regular_window: bool,
    pub wide_enough: bool,
}

pub(crate) fn feature_active(conditions: FeatureConditions) -> bool {
    conditions.grid
        && conditions.query_empty
        && conditions.all_projects
        && conditions.recent_sort
        && conditions.regular_window
        && conditions.wide_enough
}

pub(crate) fn feature_groups(
    indices: &[usize],
    enabled: bool,
) -> (Option<usize>, &[usize], &[usize]) {
    if enabled && !indices.is_empty() {
        let consumed = indices.len().min(MAX_FEATURE_RESULTS);
        (
            Some(indices[0]),
            &indices[1..consumed],
            &indices[consumed..],
        )
    } else {
        (None, &[], indices)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum GridEntry {
    Feature { feature: usize, peers: Vec<usize> },
    Row(Vec<usize>),
}

#[cfg(test)]
pub(crate) fn virtual_rows(indices: &[usize], enabled: bool, columns: usize) -> Vec<Vec<usize>> {
    let (feature, peers, remaining) = feature_groups(indices, enabled);
    let mut rows = Vec::new();
    if let Some(feature) = feature {
        let mut row = Vec::with_capacity(peers.len() + 1);
        row.push(feature);
        row.extend_from_slice(peers);
        rows.push(row);
    }
    rows.extend(remaining.chunks(columns.max(1)).map(<[usize]>::to_vec));
    rows
}

fn grid_entries(indices: &[usize], enabled: bool, columns: usize) -> Vec<GridEntry> {
    let (feature, peers, _) = feature_groups(indices, enabled);
    let mut entries = Vec::new();
    if let Some(feature) = feature {
        entries.push(GridEntry::Feature {
            feature,
            peers: peers.to_vec(),
        });
    }
    let (_, _, remaining) = feature_groups(indices, enabled);
    entries.extend(
        remaining
            .chunks(columns.max(1))
            .map(|chunk| GridEntry::Row(chunk.to_vec())),
    );
    entries
}

pub(crate) fn rename_stem_selection(name: &str) -> Range<usize> {
    let path = Path::new(name);
    match (path.file_stem(), path.extension()) {
        (Some(stem), Some(_)) => 0..stem.len(),
        _ => 0..name.len(),
    }
}

fn rename_save_enabled(name: &str, original: &str, submitting: bool) -> bool {
    let trimmed = name.trim();
    !submitting && !trimmed.is_empty() && trimmed != original.trim()
}

fn rename_has_invalid_characters(name: &str) -> bool {
    name.chars().any(char::is_control)
}

impl ProjectsView {
    pub fn new(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("projects.search.placeholder").into_owned())
        });
        let handle = app_state.read(cx).handle().clone();
        let thumbnails = cx.new(|cx| ThumbnailCache::new(handle, THUMBNAIL_CACHE_BYTES, cx));
        let initial_registry = if app_state.read(cx).projects().is_empty() {
            InitialRegistry::Pending
        } else {
            InitialRegistry::Resolved
        };
        let subscriptions = vec![
            cx.subscribe_in(&search, window, |this, _, event, _, cx| {
                if let InputEvent::Change = event {
                    this.reveal.cancel();
                    this.reset_offsets();
                    this.rearrange(cx);
                }
            }),
            cx.subscribe(
                &app_state,
                |this, _, event: &AppStateEvent, cx| match event {
                    AppStateEvent::ProjectsListChanged => {
                        this.saw_registry_event = true;
                        this.invalidate(cx);
                    }
                    AppStateEvent::SnapshotReplaced => {
                        this.saw_registry_event = true;
                        this.invalidate(cx);
                    }
                    AppStateEvent::ProjectChanged => {
                        if this.filter == ProjectFilter::Current {
                            this.rearrange(cx);
                        } else {
                            cx.notify();
                        }
                    }
                    AppStateEvent::DocumentChanged
                    | AppStateEvent::TasksUpdated
                    | AppStateEvent::PendingInteractionsUpdated
                    | AppStateEvent::ExternalChange { .. }
                    | AppStateEvent::CapabilitiesChanged
                    | AppStateEvent::LocalModelsChanged
                    | AppStateEvent::SettingsChanged
                    | AppStateEvent::RepositoryChanged
                    | AppStateEvent::TrashChanged
                    | AppStateEvent::PluginsChanged
                    | AppStateEvent::PluginSettingsChanged { .. }
                    | AppStateEvent::PluginNodeStatusChanged { .. }
                    | AppStateEvent::UpdateChanged => {}
                },
            ),
            cx.observe(&thumbnails, |_, _, cx| cx.notify()),
        ];
        let mut view = Self {
            app_state,
            prefs,
            search,
            sort: ProjectSort::LastOpened,
            filter: ProjectFilter::All,
            query: String::new(),
            reveal: RevealBatch::default(),
            arranged: Vec::new(),
            total: 0,
            details: HashMap::new(),
            thumbnails,
            grid_scroll: VirtualListScrollHandle::new(),
            list_scroll: VirtualListScrollHandle::new(),
            focus: cx.focus_handle(),
            pending_details: VecDeque::new(),
            in_flight_details: 0,
            registry_generation: 0,
            open_menu: None,
            initial_registry,
            saw_registry_event: false,
            _new_project_dialog: None,
            _subscriptions: subscriptions,
        };
        if matches!(&view.initial_registry, InitialRegistry::Pending) {
            view.start_initial_read(cx);
        }
        view.rearrange(cx);
        view
    }

    fn start_initial_read(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle.list_projects().await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    if view.saw_registry_event {
                        return;
                    }
                    view.initial_registry = match result {
                        Ok(projects) => InitialRegistry::Loaded(projects),
                        Err(error) => {
                            logging::warn!(code = %error.code(), "project list read failed");
                            InitialRegistry::Failed
                        }
                    };
                    view.rearrange(cx);
                });
            }
        })
        .detach();
    }

    fn registry_projects<'a>(&'a self, state: &'a AppState) -> &'a [app::ProjectSummary] {
        if self.saw_registry_event || matches!(&self.initial_registry, InitialRegistry::Resolved) {
            state.projects()
        } else {
            self.initial_registry.projects()
        }
    }

    fn has_registry_data(&self, cx: &App) -> bool {
        if self.saw_registry_event || matches!(&self.initial_registry, InitialRegistry::Resolved) {
            !self.app_state.read(cx).projects().is_empty()
        } else {
            !self.initial_registry.projects().is_empty()
        }
    }

    fn rearrange(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().trim().to_string();
        let current = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        let filter = self.filter;
        let sort = self.sort;
        let (arranged, total) = {
            let state = self.app_state.read(cx);
            let projects = self.registry_projects(state);
            let visible = visible_project_indices(
                projects
                    .iter()
                    .map(|project| (project.name(), project.directory())),
                &query,
                filter,
                current.as_deref(),
            );
            (
                sort_project_indices(projects, visible, sort),
                projects.len(),
            )
        };
        self.query = query.trim().to_lowercase();
        self.arranged = arranged;
        self.total = total;
        if self.reveal.is_initial() && !self.arranged.is_empty() {
            self.start_reveal(cx);
        }
        self.pending_details.clear();
        cx.notify();
    }

    fn total_count(&self) -> usize {
        self.total
    }

    fn invalidate(&mut self, cx: &mut Context<Self>) {
        self.details.clear();
        self.pending_details.clear();
        self.in_flight_details = 0;
        self.registry_generation = self.registry_generation.wrapping_add(1);
        self.rearrange(cx);
    }

    fn reset_offsets(&mut self) {
        let origin = point(Pixels::ZERO, Pixels::ZERO);
        self.grid_scroll.set_offset(origin);
        self.list_scroll.set_offset(origin);
    }

    fn set_filter(&mut self, filter: ProjectFilter, cx: &mut Context<Self>) {
        if self.filter != filter {
            self.filter = filter;
            self.reset_offsets();
            self.rearrange(cx);
            self.start_reveal(cx);
        }
    }

    fn start_reveal(&mut self, cx: &App) {
        if !self.query.is_empty() {
            self.reveal.cancel();
            return;
        }
        let projects = self.registry_projects(self.app_state.read(cx));
        let items = self
            .arranged
            .iter()
            .take(cx.global::<AppTheme>().style.motion.stagger_max_items)
            .filter_map(|index| projects.get(*index))
            .map(|project| project_reveal_id(project.directory()))
            .collect::<Vec<_>>();
        self.reveal.start(items, cx);
    }

    pub(crate) fn skip_reveal(&mut self, cx: &mut Context<Self>) {
        self.reveal.cancel();
        cx.notify();
    }

    fn set_sort(&mut self, sort: ProjectSort, cx: &mut Context<Self>) {
        if self.sort != sort {
            self.sort = sort;
            self.reset_offsets();
            self.rearrange(cx);
        }
    }

    fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reveal = self.filter != ProjectFilter::All && self.query.is_empty();
        self.filter = ProjectFilter::All;
        if !self.search.read(cx).value().is_empty() {
            self.search
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.reset_offsets();
        self.rearrange(cx);
        if reveal {
            self.start_reveal(cx);
        }
    }

    fn is_filtering(&self) -> bool {
        !self.query.is_empty() || self.filter != ProjectFilter::All
    }

    fn detail_for(&self, directory: &Path) -> Option<&ProjectDetails> {
        self.details.get(directory)
    }

    fn ensure_detail(&self, directory: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if self.details.contains_key(directory)
            || self
                .pending_details
                .iter()
                .any(|pending| pending.as_path() == directory)
        {
            return;
        }
        let directory = directory.to_path_buf();
        let view = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            if let Some(view) = view.upgrade() {
                view.update(cx, |view, cx| view.enqueue_detail(directory, window, cx));
            }
        });
    }

    fn enqueue_detail(&mut self, directory: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.details.contains_key(&directory)
            || self
                .pending_details
                .iter()
                .any(|pending| pending == &directory)
        {
            return;
        }
        self.pending_details.push_back(directory);
        self.pump_details(window, cx);
    }

    fn pump_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        while self.in_flight_details < MAX_IN_FLIGHT_DETAILS {
            let Some(directory) = self.pending_details.pop_front() else {
                break;
            };
            if self.details.contains_key(&directory) {
                continue;
            }
            self.details
                .insert(directory.clone(), ProjectDetails::Loading);
            self.in_flight_details += 1;
            let generation = self.registry_generation;
            let handle = handle.clone();
            cx.spawn_in(window, async move |this, cx| {
                let details = load_project_details(&handle, &directory).await;
                if let Err(error) = this.update_in(cx, |view, window, cx| {
                    view.in_flight_details = view.in_flight_details.saturating_sub(1);
                    if view.registry_generation == generation {
                        view.details.insert(directory, details);
                        cx.notify();
                    }
                    view.pump_details(window, cx);
                }) {
                    logging::warn!(reason = %error, "project detail update failed");
                }
            })
            .detach();
        }
    }

    fn project_at(&self, index: usize, cx: &App) -> Option<app::ProjectSummary> {
        let state = self.app_state.read(cx);
        let projects = self.registry_projects(state);
        projects.get(index).cloned()
    }

    fn is_current(&self, project: &app::ProjectSummary, cx: &App) -> bool {
        self.app_state
            .read(cx)
            .project()
            .is_some_and(|current| current.directory() == project.directory())
    }

    fn run_action(
        &mut self,
        action: ProjectAction,
        project: app::ProjectSummary,
        restore_focus: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            ProjectAction::Open => self.open_project(project.directory().to_path_buf(), cx),
            ProjectAction::Rename => self.start_rename(project, restore_focus, window, cx),
            ProjectAction::Export => self.export_project(project, cx),
            ProjectAction::Reveal => self.reveal_project(project, cx),
            ProjectAction::Relocate => self.relocate_project(project, cx),
            ProjectAction::Remove => self.confirm_remove(project, window, cx),
        }
    }

    fn open_project(&mut self, directory: PathBuf, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let app_state = self.app_state.clone();
        cx.spawn(async move |this, cx| {
            match open_project_request(&handle, directory.clone()).await {
                Ok(()) => {
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |_, cx| cx.emit(Navigate(Route::Workspace)));
                    }
                }
                Err(ProjectOpenFailure::IdentityConflict(conflicts)) => {
                    let on_opened = {
                        let this = this.clone();
                        Rc::new(move |_: &mut Window, cx: &mut App| {
                            if let Some(this) = this.upgrade() {
                                this.update(cx, |_, cx| cx.emit(Navigate(Route::Workspace)));
                            }
                        })
                    };
                    cx.update(|cx| {
                        let Some(window) = cx.active_window() else {
                            return;
                        };
                        if let Err(error) = window.update(cx, |_, window, cx| {
                            show_identity_conflict_dialog(
                                app_state, directory, conflicts, on_opened, window, cx,
                            );
                        }) {
                            logging::warn!(reason = ?error, "identity conflict dialog failed");
                        }
                    });
                }
                Err(ProjectOpenFailure::Legacy(inspection)) => {
                    let on_opened = {
                        let this = this.clone();
                        Rc::new(move |_: &mut Window, cx: &mut App| {
                            if let Some(this) = this.upgrade() {
                                this.update(cx, |_, cx| cx.emit(Navigate(Route::Workspace)));
                            }
                        })
                    };
                    cx.update(|cx| {
                        let Some(window) = cx.active_window() else {
                            return;
                        };
                        if let Err(error) = window.update(cx, move |_, window, cx| {
                            show_legacy_migration_dialog(
                                app_state, inspection, on_opened, window, cx,
                            );
                        }) {
                            logging::warn!(reason = ?error, "legacy migration dialog failed");
                        }
                    });
                }
                Err(ProjectOpenFailure::Error(error)) => {
                    cx.update(|cx| ErrorCenter::report("projects.open", error, cx))
                }
            }
        })
        .detach();
    }

    fn relocate_project(&mut self, project: app::ProjectSummary, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let previous = project.directory().to_path_buf();
        let prompt = t!("projects.action.relocate").into_owned();
        cx.spawn(async move |this, cx| {
            let Some(folder) = pick_directory(prompt, cx).await else {
                return;
            };
            let location = app::ProjectLocation::new(folder);
            match handle.relocate_semantic_project(&previous, location).await {
                Ok(_) => {
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |_, cx| cx.emit(Navigate(Route::Workspace)));
                    }
                }
                Err(error) => cx.update(|cx| ErrorCenter::report("projects.relocate", error, cx)),
            }
        })
        .detach();
    }

    fn export_project(&mut self, project: app::ProjectSummary, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let current = self
            .app_state
            .read(cx)
            .project()
            .map(|open| open.directory().to_path_buf());
        cx.spawn(async move |_, cx| {
            let name = app::project_export_file_name(project.name());
            let target = match handle.select_save_file(name).await {
                Ok(Some(target)) => target,
                Ok(None) => return,
                Err(error) => {
                    cx.update(|cx| ErrorCenter::report("projects.export", error, cx));
                    return;
                }
            };
            let task = if current.as_deref() == Some(project.directory()) {
                handle.export_project(target)
            } else {
                handle.export_registered_project(project.directory(), target)
            };
            let outcome = match task {
                Ok(task) => task.result().await,
                Err(error) => Err(error),
            };
            match outcome {
                Ok(export) => {
                    logging::info!(
                        files = export.summary().entries(),
                        "project export finished"
                    );
                }
                Err(error) => cx.update(|cx| ErrorCenter::report("projects.export", error, cx)),
            }
        })
        .detach();
    }

    fn forget_project(&mut self, project: app::ProjectSummary, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |_, cx| {
            if let Err(error) = handle.forget_project(project.directory()).await {
                cx.update(|cx| ErrorCenter::report("projects.remove", error, cx));
            }
        })
        .detach();
    }

    fn reveal_project(&mut self, project: app::ProjectSummary, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |_, cx| {
            if let Err(error) = handle.reveal_registered_project(project.directory()).await {
                cx.update(|cx| ErrorCenter::report("projects.reveal", error, cx));
            }
        })
        .detach();
    }

    fn confirm_remove(
        &mut self,
        project: app::ProjectSummary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.weak_entity();
        let name: SharedString = project.name().to_owned().into();
        let title = t!("projects.remove.title", name = name.clone()).into_owned();
        let body = t!("projects.remove.body").into_owned();
        let confirm = t!("projects.remove.confirm").into_owned();
        let cancel = t!("shell.action.cancel").into_owned();
        let captured = project.clone();
        window.open_app_dialog(cx, move |_, _| {
            let view = view.clone();
            let project = captured.clone();
            AppDialog::new("projects-remove")
                .variant(DialogVariant::Destructive)
                .size(DialogSize::Small)
                .title(title.clone())
                .subtitle(body.clone())
                .actions(
                    DialogActions::new()
                        .cancel(cancel.clone())
                        .primary(confirm.clone()),
                )
                .on_confirm(move |_, _, cx| {
                    if let Some(view) = view.upgrade() {
                        view.update(cx, |view, cx| {
                            if !view.is_current(&project, cx) {
                                view.forget_project(project.clone(), cx);
                            }
                        });
                    }
                    true
                })
        });
    }

    fn start_rename(
        &mut self,
        project: app::ProjectSummary,
        restore_focus: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = project.name().to_owned();
        let selection = rename_stem_selection(&name);
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx).default_value(name.clone());
            input.set_selected_range(selection.clone(), cx);
            input
        });
        let input_subscription = cx.subscribe_in(&input, window, |_, _, event, window, cx| {
            if let InputEvent::Change = event {
                window.refresh();
                cx.notify();
            }
        });
        let rename = cx.new(|_| RenameState {
            input,
            error: None,
            rejection_generation: 0,
            invalid_name: false,
            submitting: false,
            _input_subscription: Some(input_subscription),
        });
        let focus_input = rename.clone();
        window.on_next_frame(move |window, cx| {
            let handle = focus_input.read(cx).input.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        });
        let directory = project.directory().to_path_buf();
        let original = project.name().to_owned();
        let handle = self.app_state.read(cx).handle().clone();
        let restore = restore_focus.unwrap_or_else(|| self.focus.clone());
        window.open_app_dialog(cx, move |_, cx| {
            let can_save = {
                let state = rename.read(cx);
                let value = state.input.read(cx).value().to_string();
                rename_save_enabled(&value, &original, state.submitting)
            };
            let state = rename.clone();
            AppDialog::new("projects-rename")
                .variant(DialogVariant::Form)
                .size(DialogSize::Small)
                .title(t!("projects.rename.title"))
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("projects.rename.save"))
                        .primary_disabled(!can_save),
                )
                .child(rename.clone())
                .on_confirm({
                    let rename = state.clone();
                    let handle = handle.clone();
                    let directory = directory.clone();
                    let original = original.clone();
                    let restore = restore.clone();
                    move |_, window, cx| {
                        let (name, allowed) = {
                            let state = rename.read(cx);
                            let value = state.input.read(cx).value().trim().to_owned();
                            (
                                value.clone(),
                                rename_save_enabled(&value, &original, state.submitting),
                            )
                        };
                        if !allowed {
                            return false;
                        }
                        if rename_has_invalid_characters(&name) {
                            rename.update(cx, |state, cx| {
                                state.invalid_name = true;
                                state.error = None;
                                state.rejection_generation =
                                    state.rejection_generation.saturating_add(1);
                                cx.notify();
                            });
                            return false;
                        }
                        rename.update(cx, |state, cx| {
                            state.invalid_name = false;
                            state.submitting = true;
                            window.refresh();
                            cx.notify();
                        });
                        let rename = rename.clone();
                        let handle = handle.clone();
                        let directory = directory.clone();
                        let restore = restore.clone();
                        window
                            .spawn(cx, async move |cx| {
                                let result = handle.rename_project(&directory, &name).await;
                                if let Err(error) = rename.update_in(cx, |state, window, cx| {
                                    state.submitting = false;
                                    match result {
                                        Ok(_) => {
                                            cx.notify();
                                            window.close_dialog(cx);
                                            let restore = restore.clone();
                                            window.defer(cx, move |window, cx| {
                                                window.focus(&restore, cx);
                                            });
                                        }
                                        Err(error) => {
                                            state.error = Some(error);
                                            window.refresh();
                                            cx.notify();
                                        }
                                    }
                                }) {
                                    logging::warn!(reason = %error, "rename dialog update failed");
                                }
                            })
                            .detach();
                        false
                    }
                })
                .on_cancel({
                    let restore = restore.clone();
                    move |_, window, cx| {
                        let restore = restore.clone();
                        window.defer(cx, move |window, cx| {
                            window.focus(&restore, cx);
                        });
                    }
                })
        });
    }

    pub(crate) fn snapshot_open_rename(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(project) = self.app_state.read(cx).projects().first().cloned() else {
            return Err("no project is registered".to_owned());
        };
        self.start_rename(project, None, window, cx);
        Ok(())
    }

    fn new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = show_new_project_dialog(None, self.app_state.clone(), window, cx);
        self._new_project_dialog = Some(cx.subscribe(&dialog, |_, _, event: &Navigate, cx| {
            cx.emit(event.clone());
        }));
    }

    fn project_menu(
        &self,
        project: &app::ProjectSummary,
        is_current: bool,
        trigger_focus: FocusHandle,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let view = cx.weak_entity();
        let label: SharedString = t!("projects.card.more").into_owned().into();
        let remove_label: SharedString = t!("projects.action.remove").into_owned().into();
        let remove_label = if is_current {
            SharedString::from(format!(
                "{remove_label} — {}",
                t!("projects.remove.current_reason")
            ))
        } else {
            remove_label
        };
        let missing = matches_missing(self.detail_for(project.directory()));
        let directory = project.directory().to_path_buf();
        let set_open = {
            let view = view.clone();
            let directory = directory.clone();
            move |open: &bool, _: &mut Window, cx: &mut App| {
                if let Some(view) = view.upgrade() {
                    view.update(cx, |view, cx| {
                        view.open_menu = open.then(|| directory.clone());
                        cx.notify();
                    });
                }
            }
        };
        let view_for_build = view.clone();
        let target_for_build = project.clone();
        action_button(
            ElementId::Name(SharedString::from(format!(
                "project-menu-{}",
                project.directory().display()
            ))),
            true,
            cx,
        )
        .ghost()
        .icon(Icon::new(concept(Concept::More)))
        .accessibility_label(label.clone())
        .tooltip(label)
        .dropdown_menu(move |menu, _, _cx| {
            let item = |label: SharedString, action: ProjectAction, enabled: bool| {
                let view = view_for_build.clone();
                let target = target_for_build.clone();
                let trigger_focus = trigger_focus.clone();
                let mut entry = AppMenuItem::new(label);
                if !enabled {
                    entry = entry.disabled(true);
                }
                entry.on_select(move |_, window, cx| {
                    if let Some(view) = view.upgrade() {
                        view.update(cx, |view, cx| {
                            view.run_action(
                                action,
                                target.clone(),
                                Some(trigger_focus.clone()),
                                window,
                                cx,
                            );
                        });
                    }
                })
            };
            let reveal_label = if cfg!(target_os = "macos") {
                t!("projects.action.reveal")
            } else if cfg!(target_os = "windows") {
                t!("projects.action.reveal_windows")
            } else {
                t!("projects.action.reveal_generic")
            };
            let mut app_menu = AppMenu::new();
            if !missing {
                app_menu = app_menu
                    .item(
                        item(
                            t!("projects.card.open").into_owned().into(),
                            ProjectAction::Open,
                            true,
                        )
                        .concept(Concept::FolderOpen),
                    )
                    .item(
                        item(
                            t!("projects.action.rename").into_owned().into(),
                            ProjectAction::Rename,
                            true,
                        )
                        .icon(IconName::Pencil),
                    )
                    .item(
                        item(
                            t!("projects.action.export").into_owned().into(),
                            ProjectAction::Export,
                            true,
                        )
                        .icon(IconName::Download),
                    )
                    .item(
                        item(
                            reveal_label.into_owned().into(),
                            ProjectAction::Reveal,
                            true,
                        )
                        .concept(Concept::Reveal),
                    );
            }
            app_menu
                .item(
                    item(
                        t!("projects.action.relocate").into_owned().into(),
                        ProjectAction::Relocate,
                        true,
                    )
                    .concept(Concept::FolderOpen),
                )
                .separator()
                .item(
                    item(remove_label.clone(), ProjectAction::Remove, !is_current)
                        .concept(Concept::Close)
                        .danger(),
                )
                .build(menu)
        })
        .on_open_change(set_open)
    }

    fn cover_image(
        &self,
        cover: Option<&Path>,
        display: Pixels,
        height: Pixels,
        window: &Window,
        cx: &App,
    ) -> Option<ImageSource> {
        let request = self.cover_request(cover, display, height, window.scale_factor())?;
        let presentation = self.thumbnails.read(cx).presentation(&request);
        presentation.image().cloned().map(ImageSource::Render)
    }

    fn cover_request(
        &self,
        cover: Option<&Path>,
        width: Pixels,
        height: Pixels,
        scale: f32,
    ) -> Option<ThumbnailRequest> {
        let cover = cover?;
        let label = cover
            .file_name()
            .map(|name| SharedString::from(name.to_string_lossy().into_owned()))
            .unwrap_or_default();
        let item = MediaItem::new(
            ElementId::Name(SharedString::from(format!(
                "project-cover-{}",
                cover.display()
            ))),
            label,
            app::AssetType::Image,
            MediaSource::LocalFile(cover.to_path_buf()),
        )
        .revision(self.registry_generation);
        Some(ThumbnailRequest::new(
            item,
            Size::new(width, height),
            scale,
            MediaFit::Cover,
            DecodeTier::Thumbnail,
        ))
    }

    fn cover_request_for(
        &self,
        index: usize,
        width: Pixels,
        height: Pixels,
        scale: f32,
        cx: &App,
    ) -> Option<ThumbnailRequest> {
        let data = self.card_data(index, cx)?;
        self.cover_request(data.cover.as_deref(), width, height, scale)
    }

    fn card_data(&self, index: usize, cx: &App) -> Option<CardData> {
        let project = self.project_at(index, cx)?;
        let directory = project.directory().to_path_buf();
        let details = self.detail_for(&directory);
        let missing = matches_missing(details);
        let is_current = self.is_current(&project, cx);
        let overview = match details {
            Some(ProjectDetails::Ready(overview)) => Some(overview),
            Some(
                ProjectDetails::Loading | ProjectDetails::Missing | ProjectDetails::Unavailable,
            )
            | None => None,
        };
        let status = if missing {
            Some((
                StatusTone::Danger,
                t!("projects.status.missing").into_owned(),
            ))
        } else if is_current {
            Some((StatusTone::Info, t!("projects.status.current").into_owned()))
        } else {
            None
        };
        let canvases = overview
            .and_then(|overview| overview.canvas_count())
            .map(|count| crate::i18n::localize_count("projects.card.canvases", count))
            .unwrap_or_else(|| "\u{2014}".to_owned());
        let opened = overview
            .and_then(|overview| overview.last_opened_ms())
            .map(|opened| format::relative_time(opened, crate::snapshot::snapshot_now_millis()))
            .unwrap_or_else(|| "\u{2014}".to_owned());
        let cover = overview.and_then(|overview| overview.cover().map(Path::to_path_buf));
        let name = overview
            .and_then(|overview| overview.name().map(str::to_owned))
            .unwrap_or_else(|| project.name().to_owned());
        let seed = overview
            .map(|overview| overview.seed().to_owned())
            .unwrap_or_else(|| directory.display().to_string());
        Some(CardData {
            project,
            directory,
            name,
            seed,
            missing,
            is_current,
            status,
            canvases,
            opened,
            cover,
        })
    }

    fn render_grid_card(
        &mut self,
        index: usize,
        metrics: GridMetrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(data) = self.card_data(index, cx) else {
            return div().into_any_element();
        };
        self.ensure_detail(&data.directory, window, cx);
        let image = self.cover_image(
            data.cover.as_deref(),
            metrics.cover_display,
            metrics.cover_height,
            window,
            cx,
        );
        let id = project_reveal_id(&data.directory);
        let card = self.render_card(
            data,
            image,
            metrics.card_width,
            metrics.cover_height,
            true,
            window,
            cx,
        );
        self.reveal.item(&id, card, window, cx)
    }

    fn render_feature_row(
        &mut self,
        feature: usize,
        peers: &[usize],
        metrics: GridMetrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let feature_width = if peers.is_empty() {
            metrics.single_feature_width
        } else {
            metrics.peer_width * 2. + metrics.gutter
        };
        let feature_metrics = GridMetrics {
            card_width: feature_width,
            cover_height: metrics.feature_cover,
            cover_display: feature_width,
            ..metrics
        };
        let feature_card = self.render_grid_card(feature, feature_metrics, window, cx);
        let feature_card = if peers.is_empty() {
            div()
                .w(relative(0.5))
                .child(feature_card)
                .into_any_element()
        } else {
            feature_card
        };
        let peer_cards = peers
            .iter()
            .map(|index| {
                self.render_grid_card(
                    *index,
                    GridMetrics {
                        card_width: metrics.peer_width,
                        cover_height: metrics.peer_cover,
                        cover_display: metrics.peer_width,
                        ..metrics
                    },
                    window,
                    cx,
                )
            })
            .collect::<Vec<_>>();
        v_flex()
            .w_full()
            .min_w_0()
            .gap(metrics.control_gap)
            .child(SectionHeader::new(t!("projects.sort.recent")))
            .child(
                FeatureRow::new("projects-recent")
                    .feature(feature_card)
                    .items(peer_cards),
            )
            .into_any_element()
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "The project card threads its data, handlers and layout through one call."
    )]
    fn render_card(
        &mut self,
        data: CardData,
        image: Option<ImageSource>,
        width: Pixels,
        cover_height: Pixels,
        grid: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let padding = theme.style.space.panel_padding;
        let gap = theme.style.space.control_gap;
        let is_current = data.is_current;
        let missing = data.missing;
        let action = if missing {
            ProjectAction::Relocate
        } else {
            ProjectAction::Open
        };
        let target = data.project.clone();
        let status = data
            .status
            .as_ref()
            .map(|(tone, label)| StatusBadge::new(*tone, label.clone()));
        let directory = data.directory.clone();
        let group: SharedString =
            SharedString::from(format!("project-card-group-{}", directory.display()));
        let focus = window
            .use_keyed_state(
                ElementId::Name(SharedString::from(format!(
                    "project-card-focus-{}",
                    directory.display()
                ))),
                cx,
                |_, cx| cx.focus_handle(),
            )
            .read(cx)
            .clone();
        let focused = focus.contains_focused(window, cx);
        let menu_open = self.open_menu.as_deref() == Some(directory.as_path());
        let show_actions = focused || menu_open;
        let menu = self.project_menu(&data.project, is_current, focus.clone(), cx);

        if grid {
            let cover = CoverArt::new(&data.seed, data.name.clone().into())
                .image(image)
                .status(status);
            let surface = project_card_surface(
                ElementId::Name(SharedString::from(format!(
                    "project-card-{}",
                    directory.display()
                ))),
                cx,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.run_action(action, target.clone(), None, window, cx);
            }))
            .child(
                div()
                    .w_full()
                    .h(cover_height)
                    .overflow_hidden()
                    .child(cover),
            )
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(gap)
                    .p(padding)
                    .pr(theme.style.size_metrics(size).button_height)
                    .child(
                        typography(div(), TypographyRole::Control, size, cx)
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(data.name.clone()),
                    )
                    .child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(theme.colors.text.muted)
                            .truncate()
                            .child(format!("{} · {}", data.canvases, data.opened)),
                    ),
            );
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "project-card-region-{}",
                    directory.display()
                ))))
                .relative()
                .w_full()
                .min_w(px(0.))
                .group(group.clone())
                .track_focus(&focus)
                .child(div().w(width).child(surface))
                .child(
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "project-card-actions-{}",
                            directory.display()
                        ))))
                        .absolute()
                        .right(padding)
                        .top(cover_height + padding)
                        .when(show_actions, |slot| slot.opacity(1.))
                        .when(!show_actions, |slot| {
                            slot.opacity(0.)
                                .group_hover(group, |style| style.opacity(1.))
                        })
                        .child(menu),
                )
                .into_any_element()
        } else {
            let row_id = ElementId::Name(SharedString::from(format!(
                "project-row-{}",
                directory.display()
            )));
            let mut row = Row::new(row_id.clone())
                .label(data.name.clone())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.run_action(action, target.clone(), None, window, cx);
                }))
                .trailing_actions(menu);
            if let Some(status) = status {
                row = row.trailing(
                    h_flex()
                        .gap(theme.style.size_metrics(size).gap)
                        .child(status),
                );
            }
            div().w_full().child(row).into_any_element()
        }
    }

    fn render_list_row(
        &mut self,
        index: usize,
        show_detail_columns: bool,
        metrics: ListMetrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(data) = self.card_data(index, cx) else {
            return div().into_any_element();
        };
        self.ensure_detail(&data.directory, window, cx);
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let missing = data.missing;
        let action = if missing {
            ProjectAction::Relocate
        } else {
            ProjectAction::Open
        };
        let target = data.project.clone();
        let status = data
            .status
            .as_ref()
            .map(|(tone, label)| StatusBadge::new(*tone, label.clone()));
        let focus = window
            .use_keyed_state(
                ElementId::Name(SharedString::from(format!(
                    "project-row-focus-{}",
                    data.directory.display()
                ))),
                cx,
                |_, cx| cx.focus_handle(),
            )
            .read(cx)
            .clone();
        let menu = self.project_menu(&data.project, data.is_current, focus.clone(), cx);
        let id = ElementId::Name(SharedString::from(format!(
            "project-row-{}",
            data.directory.display()
        )));
        let detail = h_flex()
            .flex_shrink_0()
            .items_center()
            .gap(metrics.gap)
            .when(show_detail_columns, |row| {
                row.child(
                    div().w(metrics.canvases_width).flex_shrink_0().child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(theme.colors.text.secondary)
                            .truncate()
                            .child(data.canvases.clone()),
                    ),
                )
                .child(
                    div().w(metrics.opened_width).flex_shrink_0().child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(theme.colors.text.muted)
                            .truncate()
                            .child(data.opened.clone()),
                    ),
                )
            })
            .child(
                div()
                    .w(metrics.status_width)
                    .flex_shrink_0()
                    .when_some(status, |cell, status| cell.child(status)),
            );
        let row = div()
            .w_full()
            .min_w_0()
            .h(metrics.row_height)
            .border_b(theme.style.border.divider_width)
            .border_color(theme.colors.border.subtle)
            .child(
                Row::new(id)
                    .with_size(ControlSize::Size(
                        metrics.row_height - theme.style.border.divider_width,
                    ))
                    .focus_handle(&focus)
                    .label(data.name.clone())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.run_action(action, target.clone(), None, window, cx);
                    }))
                    .trailing(detail)
                    .trailing_actions(menu),
            )
            .into_any_element();
        self.reveal
            .item(&project_reveal_id(&data.directory), row, window, cx)
    }
}

struct CardData {
    project: app::ProjectSummary,
    directory: PathBuf,
    name: String,
    seed: String,
    missing: bool,
    is_current: bool,
    status: Option<(StatusTone, String)>,
    canvases: String,
    opened: String,
    cover: Option<PathBuf>,
}

struct RenameState {
    input: Entity<InputState>,
    error: Option<app::AppError>,
    submitting: bool,
    invalid_name: bool,
    rejection_generation: u64,
    _input_subscription: Option<Subscription>,
}

impl Render for RenameState {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let error = self
            .error
            .as_ref()
            .map(|error| SharedString::from(crate::i18n::localize_error(error).message));
        let invalid_name = t!("projects.rename.invalid_name").into_owned();
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(
                Field::new(t!("projects.rename.name"))
                    .id("project-rename-name")
                    .rejection_generation(self.rejection_generation)
                    .error(self.invalid_name.then(|| invalid_name.clone().into()))
                    .child(crate::design::input_style(
                        Input::new(&self.input).aria_label(t!("projects.rename.name").into_owned()),
                        size,
                        !self.submitting,
                        self.input.read(cx).focus_handle(cx).is_focused(window),
                        self.invalid_name,
                        cx,
                    )),
            )
            .when_some(error, |body, error| {
                body.child(InlineAlert::new("rename-error", error).tone(StatusTone::Danger))
            })
    }
}

pub(crate) fn project_card_surface(id: impl Into<ElementId>, _cx: &App) -> InteractiveSurface {
    Surface::new().padding(Pixels::ZERO).interactive(id)
}

pub async fn project_card_summary(
    handle: &app::AppHandle,
    directory: &Path,
) -> Result<ProjectCardSummary, app::AppError> {
    match handle.semantic_project_overview(directory).await {
        Ok(overview) => Ok(ProjectCardSummary {
            name: Some(overview.name().to_owned()),
            description: overview.description().map(str::to_owned),
            cover: overview.cover().map(|cover| directory.join(cover.as_str())),
            canvas_count: None,
            last_opened_ms: None,
            seed: overview.cover_seed().to_owned(),
        }),
        Err(error) if error.code().as_str() == "project_model.unsupported_project" => {
            let overview = handle.project_overview(directory).await?;
            Ok(ProjectCardSummary {
                name: None,
                description: None,
                cover: overview.cover().map(Path::to_path_buf),
                canvas_count: Some(overview.canvas_count()),
                last_opened_ms: overview.last_opened_ms(),
                seed: directory.display().to_string(),
            })
        }
        Err(error) => Err(error),
    }
}

pub(crate) async fn load_project_details(
    handle: &app::AppHandle,
    directory: &Path,
) -> ProjectDetails {
    match project_card_summary(handle, directory).await {
        Ok(summary) => ProjectDetails::Ready(summary),
        Err(error)
            if error.code().as_str() == "app.not_found"
                || error.code().as_str() == "workspace.not_found" =>
        {
            ProjectDetails::Missing
        }
        Err(error) => {
            logging::warn!(error.code = %error.code(), "project overview failed");
            ProjectDetails::Unavailable
        }
    }
}

fn matches_missing(details: Option<&ProjectDetails>) -> bool {
    match details {
        Some(ProjectDetails::Missing) => true,
        Some(ProjectDetails::Loading | ProjectDetails::Ready(_) | ProjectDetails::Unavailable)
        | None => false,
    }
}

async fn pick_directory(prompt: String, cx: &mut AsyncApp) -> Option<PathBuf> {
    match pick_folder(SharedString::from(prompt), cx).await {
        FolderPick::Selected(path) => Some(path),
        FolderPick::Cancelled => None,
        FolderPick::Failed => {
            surface_picker_failure(cx);
            None
        }
    }
}

#[derive(Clone, Copy)]
struct GridMetrics {
    columns: usize,
    gutter: Pixels,
    card_width: Pixels,
    cover_height: Pixels,
    cover_display: Pixels,
    peer_width: Pixels,
    peer_cover: Pixels,
    control_gap: Pixels,
    feature_cover: Pixels,
    feature_slot_height: Pixels,
    single_feature_width: Pixels,
    single_feature_height: Pixels,
    row_height: Pixels,
}

#[derive(Clone, Copy)]
struct ListMetrics {
    gap: Pixels,
    row_height: Pixels,
    status_width: Pixels,
    canvases_width: Pixels,
    opened_width: Pixels,
}

fn grid_columns(width: Pixels, window_class: WindowClass, theme: &AppTheme) -> usize {
    if window_class == WindowClass::Compact {
        return 2;
    }
    let layout = &theme.style.layout;
    let min_card = (layout.dialog_sm - theme.style.space.panel_padding * 2.).max(px(1.));
    if width >= min_card * 3. + layout.grid_gutter * 2. {
        3
    } else {
        2
    }
}

fn cover_height(width: Pixels) -> Pixels {
    width * 0.75
}

fn metadata_height(theme: &AppTheme) -> Pixels {
    let line = theme
        .style
        .typography(TypographyRole::Control, theme.style.default_size)
        .line_height;
    line * 2. + theme.style.space.panel_padding * 2. + theme.style.space.control_gap
}

fn feature_slot_height(
    width: Pixels,
    gutter: Pixels,
    control_gap: Pixels,
    section_gap: Pixels,
    theme: &AppTheme,
) -> Pixels {
    let peer_width = ((width - gutter * 3.) / 4.).max(px(1.));
    let peer_height = cover_height(peer_width) + metadata_height(theme);
    let section_line = theme
        .style
        .typography(TypographyRole::SectionTitle, theme.style.default_size)
        .line_height;
    (peer_height * 2. + gutter) + control_gap + section_line + control_gap + section_gap
}

impl gpui_kit::EventEmitter<Navigate> for ProjectsView {}

impl Render for ProjectsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let colors = theme.colors.clone();
        let layout = theme.style.layout;
        let size = theme.style.default_size;
        let viewport = window.viewport_size();
        let window_class = WindowClass::from_width(viewport.width);
        let height_class = HeightClass::from_height(viewport.height);
        let padding_x = match window_class {
            WindowClass::Compact => layout.page_padding_x_compact,
            WindowClass::Regular | WindowClass::Wide | WindowClass::Ultra => layout.page_padding_x,
        };
        let padding_top = match height_class {
            HeightClass::Short => layout.page_padding_top_compact,
            HeightClass::Regular => layout.page_padding_top,
        };
        let measure_state =
            window.use_keyed_state(ElementId::from("projects-column-width"), cx, |_, _| {
                MeasuredColumn(None)
            });
        let measured = measure_state.read(cx).0;
        let fallback_width = (viewport.width - padding_x * 2.).min(layout.browse_max_width);
        let column_width = measured.unwrap_or(fallback_width);
        let mode = ProjectViewMode::from_preference(self.prefs.read(cx).projects_view());
        let grid = mode == ProjectViewMode::Grid;
        let show_detail_columns = column_width >= layout.reading_width;
        let gutter = match window_class {
            WindowClass::Compact => layout.grid_gutter_compact,
            WindowClass::Regular | WindowClass::Wide | WindowClass::Ultra => layout.grid_gutter,
        };
        let columns = grid_columns(column_width, window_class, &theme);
        let card_width = ((column_width - gutter * (columns.saturating_sub(1)) as f32)
            / columns as f32)
            .max(px(1.));
        let peer_width = ((column_width - gutter * 3.) / 4.).max(px(1.));
        let single_feature_width = column_width / 2.;
        let peer_height = cover_height(peer_width) + metadata_height(&theme);
        let feature_cover = if self.arranged.len() >= 2 {
            peer_height * 2. + gutter - metadata_height(&theme)
        } else {
            cover_height(single_feature_width)
        };
        let section_line = theme
            .style
            .typography(TypographyRole::SectionTitle, size)
            .line_height;
        let metrics = GridMetrics {
            columns,
            gutter,
            card_width,
            cover_height: cover_height(card_width),
            cover_display: card_width,
            peer_width,
            peer_cover: cover_height(peer_width),
            control_gap: theme.style.space.control_gap,
            feature_cover,
            feature_slot_height: feature_slot_height(
                column_width,
                gutter,
                theme.style.space.control_gap,
                layout.section_gap,
                &theme,
            ),
            single_feature_width,
            single_feature_height: section_line
                + theme.style.space.control_gap
                + cover_height(single_feature_width)
                + metadata_height(&theme)
                + layout.section_gap,
            row_height: cover_height(card_width) + metadata_height(&theme) + gutter,
        };
        let list_metrics = ListMetrics {
            gap: theme.style.size_metrics(size).gap,
            row_height: rems(2.75).to_pixels(window.rem_size()),
            status_width: layout.dialog_sm * 0.45,
            canvases_width: layout.reading_width * 0.22,
            opened_width: layout.reading_width * 0.22,
        };
        let feature_conditions = FeatureConditions {
            grid,
            query_empty: self.query.is_empty(),
            all_projects: self.filter == ProjectFilter::All,
            recent_sort: self.sort == ProjectSort::LastOpened,
            regular_window: window_class != WindowClass::Compact,
            wide_enough: column_width >= layout.reading_width + layout.grid_gutter_compact * 3.,
        };
        let feature = feature_active(feature_conditions);
        let entries: Rc<Vec<GridEntry>> = if grid {
            Rc::new(grid_entries(&self.arranged, feature, columns))
        } else {
            Rc::new(
                self.arranged
                    .iter()
                    .map(|index| GridEntry::Row(vec![*index]))
                    .collect(),
            )
        };
        let sizes: Rc<Vec<Size<Pixels>>> = Rc::new(
            entries
                .iter()
                .map(|entry| {
                    let height = match entry {
                        GridEntry::Feature { .. } => {
                            if self.arranged.len() >= 2 {
                                metrics.feature_slot_height
                            } else {
                                metrics.single_feature_height
                            }
                        }
                        GridEntry::Row(_) => {
                            if grid {
                                metrics.row_height
                            } else {
                                list_metrics.row_height
                            }
                        }
                    };
                    Size::new(Pixels::ZERO, height)
                })
                .collect(),
        );
        let scroll = if grid {
            self.grid_scroll.clone()
        } else {
            self.list_scroll.clone()
        };
        let requested = entries.clone();
        let handle = scroll.clone();
        let list = if grid {
            v_virtual_list(
                cx.entity(),
                "projects-grid-list",
                sizes,
                move |view, range, window, cx| {
                    view.render_grid_entries(requested.as_slice(), range, window, cx, metrics)
                },
            )
            .track_scroll(&handle)
            .size_full()
            .into_any_element()
        } else {
            v_virtual_list(
                cx.entity(),
                "projects-list-list",
                sizes,
                move |view, range, window, cx| {
                    view.render_list_entries(
                        &requested,
                        range,
                        window,
                        cx,
                        list_metrics,
                        show_detail_columns,
                    )
                },
            )
            .track_scroll(&handle)
            .size_full()
            .into_any_element()
        };

        let header_count = if self.is_filtering() {
            t!(
                "projects.count.filtered",
                visible = integer(self.arranged.len() as i64),
                total = integer(self.total_count() as i64)
            )
            .into_owned()
        } else {
            integer(self.arranged.len() as i64)
        };
        let header = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap(layout.section_gap)
            .child(
                h_flex()
                    .items_center()
                    .min_w_0()
                    .gap(theme.style.space.control_gap)
                    .child(
                        typography(div(), TypographyRole::PageTitle, size, cx)
                            .child(t!("shell.sidebar.projects").into_owned()),
                    )
                    .child(
                        typography(div(), TypographyRole::Metadata, size, cx)
                            .text_color(colors.text.muted)
                            .child(header_count),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(
                        action_button("projects-open", true, cx)
                            .outline()
                            .icon(Icon::new(concept(Concept::FolderOpen)))
                            .label(t!("projects.action.open"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                pick_and_open_project(&this.app_state, cx);
                            })),
                    )
                    .child(
                        action_button("projects-new", true, cx)
                            .primary()
                            .icon(Icon::new(concept(Concept::Add)))
                            .label(t!("projects.action.new"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.new_project(window, cx);
                            })),
                    ),
            );

        let status = SegmentedControl::new("projects-status-control", self.filter)
            .item(
                SegmentedItem::text(ProjectFilter::All, t!("projects.filter.all"))
                    .id("projects-filter-all"),
            )
            .item(
                SegmentedItem::text(ProjectFilter::Current, t!("projects.filter.current"))
                    .id("projects-filter-current"),
            )
            .on_change(cx.listener(|this, filter, _, cx| {
                this.set_filter(*filter, cx);
            }));
        let sort = self.sort;
        let sort_view = cx.weak_entity();
        let sort_menu = move |menu: PopupMenu, _: &mut Window, _cx: &mut Context<PopupMenu>| {
            let recent = sort == ProjectSort::LastOpened;
            let recent_view = sort_view.clone();
            let name_view = sort_view.clone();
            AppMenu::new()
                .item(
                    AppMenuItem::new(t!("projects.sort.recent").into_owned())
                        .checked(recent)
                        .on_select(move |_, _, cx| {
                            if let Some(view) = recent_view.upgrade() {
                                view.update(cx, |view, cx| {
                                    view.set_sort(ProjectSort::LastOpened, cx)
                                });
                            }
                        }),
                )
                .item(
                    AppMenuItem::new(t!("projects.sort.name").into_owned())
                        .checked(!recent)
                        .on_select(move |_, _, cx| {
                            if let Some(view) = name_view.upgrade() {
                                view.update(cx, |view, cx| view.set_sort(ProjectSort::Name, cx));
                            }
                        }),
                )
                .build(menu)
        };
        let sort_label = match self.sort {
            ProjectSort::LastOpened => t!("projects.sort.recent"),
            ProjectSort::Name => t!("projects.sort.name"),
        };
        let sort_button = action_button("projects-sort", true, cx)
            .outline()
            .label(sort_label)
            .dropdown_caret(true)
            .dropdown_menu(sort_menu);
        let view_control = SegmentedControl::new("projects-view-control", mode)
            .item(
                SegmentedItem::icon(
                    ProjectViewMode::Grid,
                    Icon::new(IconName::LayoutGrid),
                    t!("projects.view.grid"),
                )
                .id("projects-view-grid"),
            )
            .item(
                SegmentedItem::icon(
                    ProjectViewMode::List,
                    Icon::new(IconName::List),
                    t!("projects.view.list"),
                )
                .id("projects-view-list"),
            )
            .on_change(cx.listener(|this, mode: &ProjectViewMode, _, cx| {
                this.prefs.update(cx, |prefs, cx| {
                    prefs.set_projects_view(mode.preference(), cx)
                });
                cx.notify();
            }));
        let filters = h_flex()
            .flex_shrink_0()
            .items_center()
            .gap(theme.style.space.control_gap)
            .child(status);
        let filter_bar = FilterBar::new("projects-filters")
            .search(SearchField::new(&self.search))
            .filters(filters)
            .sort(sort_button)
            .view(view_control);
        let stacked = window_class == WindowClass::Compact || column_width < layout.reading_width;
        let filter_element: AnyElement = if stacked {
            v_flex()
                .w_full()
                .min_w_0()
                .gap(theme.style.space.control_gap)
                .child(
                    div()
                        .w_full()
                        .h(theme.style.size_metrics(size).input_height)
                        .child(SearchField::new(&self.search)),
                )
                .child(
                    FilterBar::new("projects-filters-stacked")
                        .filters(
                            h_flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap(theme.style.space.control_gap)
                                .child(
                                    SegmentedControl::new(
                                        "projects-status-control-stacked",
                                        self.filter,
                                    )
                                    .item(
                                        SegmentedItem::text(
                                            ProjectFilter::All,
                                            t!("projects.filter.all"),
                                        )
                                        .id("projects-filter-all-stacked"),
                                    )
                                    .item(
                                        SegmentedItem::text(
                                            ProjectFilter::Current,
                                            t!("projects.filter.current"),
                                        )
                                        .id("projects-filter-current-stacked"),
                                    )
                                    .on_change(cx.listener(
                                        |this, filter, _, cx| {
                                            this.set_filter(*filter, cx);
                                        },
                                    )),
                                ),
                        )
                        .sort(
                            action_button("projects-sort-stacked", true, cx)
                                .outline()
                                .label(match self.sort {
                                    ProjectSort::LastOpened => t!("projects.sort.recent"),
                                    ProjectSort::Name => t!("projects.sort.name"),
                                })
                                .dropdown_caret(true)
                                .dropdown_menu({
                                    let view = cx.weak_entity();
                                    let sort = self.sort;
                                    move |menu: PopupMenu, _, _cx: &mut Context<PopupMenu>| {
                                        let recent = sort == ProjectSort::LastOpened;
                                        let recent_view = view.clone();
                                        let name_view = view.clone();
                                        AppMenu::new()
                                            .item(
                                                AppMenuItem::new(
                                                    t!("projects.sort.recent").into_owned(),
                                                )
                                                .checked(recent)
                                                .on_select(move |_, _, cx| {
                                                    if let Some(view) = recent_view.upgrade() {
                                                        view.update(cx, |view, cx| {
                                                            view.set_sort(
                                                                ProjectSort::LastOpened,
                                                                cx,
                                                            )
                                                        });
                                                    }
                                                }),
                                            )
                                            .item(
                                                AppMenuItem::new(
                                                    t!("projects.sort.name").into_owned(),
                                                )
                                                .checked(!recent)
                                                .on_select(move |_, _, cx| {
                                                    if let Some(view) = name_view.upgrade() {
                                                        view.update(cx, |view, cx| {
                                                            view.set_sort(ProjectSort::Name, cx)
                                                        });
                                                    }
                                                }),
                                            )
                                            .build(menu)
                                    }
                                }),
                        )
                        .view(
                            SegmentedControl::new("projects-view-control-stacked", mode)
                                .item(
                                    SegmentedItem::icon(
                                        ProjectViewMode::Grid,
                                        Icon::new(IconName::LayoutGrid),
                                        t!("projects.view.grid"),
                                    )
                                    .id("projects-view-grid-stacked"),
                                )
                                .item(
                                    SegmentedItem::icon(
                                        ProjectViewMode::List,
                                        Icon::new(IconName::List),
                                        t!("projects.view.list"),
                                    )
                                    .id("projects-view-list-stacked"),
                                )
                                .on_change(cx.listener(|this, mode: &ProjectViewMode, _, cx| {
                                    this.prefs.update(cx, |prefs, cx| {
                                        prefs.set_projects_view(mode.preference(), cx)
                                    });
                                    cx.notify();
                                })),
                        ),
                )
                .into_any_element()
        } else {
            filter_bar.into_any_element()
        };

        let table_header = (!grid).then(|| {
            h_flex()
                .w_full()
                .min_w_0()
                .h(theme.style.size_metrics(size).table_row_height)
                .items_center()
                .gap(list_metrics.gap)
                .px(theme.style.space.control_padding_x)
                .border_b(theme.style.border.divider_width)
                .border_color(colors.border.subtle)
                .child(
                    div().flex_1().min_w_0().child(
                        typography(div(), TypographyRole::Eyebrow, size, cx)
                            .child(t!("projects.table.project")),
                    ),
                )
                .when(show_detail_columns, |header| {
                    header
                        .child(
                            div().w(list_metrics.canvases_width).flex_shrink_0().child(
                                typography(div(), TypographyRole::Eyebrow, size, cx)
                                    .child(t!("projects.table.canvases")),
                            ),
                        )
                        .child(
                            div().w(list_metrics.opened_width).flex_shrink_0().child(
                                typography(div(), TypographyRole::Eyebrow, size, cx)
                                    .child(t!("projects.table.last_opened")),
                            ),
                        )
                })
                .child(
                    div().w(list_metrics.status_width).flex_shrink_0().child(
                        typography(div(), TypographyRole::Eyebrow, size, cx)
                            .child(t!("projects.table.status")),
                    ),
                )
                .child(
                    div()
                        .w(theme.style.size_metrics(size).button_height)
                        .flex_shrink_0(),
                )
        });

        let body: AnyElement = if !self.saw_registry_event
            && matches!(&self.initial_registry, InitialRegistry::Pending)
        {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(
                    typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(colors.text.muted)
                        .child(t!("projects.list.loading")),
                )
                .into_any_element()
        } else if !self.saw_registry_event
            && matches!(&self.initial_registry, InitialRegistry::Failed)
        {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(
                    InlineAlert::new("projects-list-failed", t!("projects.status.unavailable"))
                        .tone(StatusTone::Danger)
                        .action(
                            action_button("projects-retry", true, cx)
                                .outline()
                                .label(t!("shell.action.retry"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.initial_registry = InitialRegistry::Pending;
                                    this.start_initial_read(cx);
                                })),
                        ),
                )
                .into_any_element()
        } else if !self.has_registry_data(cx) {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(
                    EmptyState::new(
                        "projects-empty",
                        Icon::new(concept(Concept::Projects)),
                        t!("projects.empty.title"),
                    )
                    .variant(EmptyStateVariant::Page)
                    .artwork(empty_art_path(EmptyArtScene::Projects, theme.mode))
                    .art(Some(GenerativeArt::new(101).tone(ArtTone::Soft)))
                    .description(t!("projects.empty.body"))
                    .action(
                        action_button("projects-empty-open", true, cx)
                            .outline()
                            .icon(Icon::new(concept(Concept::FolderOpen)))
                            .label(t!("projects.action.open"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                pick_and_open_project(&this.app_state, cx);
                            })),
                    ),
                )
                .into_any_element()
        } else if self.arranged.is_empty() {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .pt(theme.style.space.section_gap)
                .child(
                    EmptyState::new(
                        "projects-no-results",
                        Icon::new(concept(Concept::Search)),
                        t!("projects.search.no_results"),
                    )
                    .variant(EmptyStateVariant::Inline)
                    .action(
                        action_button("projects-clear-filters", true, cx)
                            .outline()
                            .label(t!("projects.filter.clear"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.clear_filters(window, cx);
                            })),
                    ),
                )
                .into_any_element()
        } else {
            div()
                .id("projects-viewport")
                .flex_1()
                .min_h_0()
                .w_full()
                .relative()
                .child(
                    v_flex().size_full().min_h_0().children(table_header).child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .relative()
                            .child(list)
                            .child(Scrollbar::vertical(&scroll)),
                    ),
                )
                .into_any_element()
        };

        let probe = container_query(move |size, window, cx| {
            if measure_state.read(cx).0 != Some(size.width) {
                let width = size.width;
                window.defer(cx, move |_, cx| {
                    measure_state.update(cx, |state, cx| {
                        if state.0 != Some(width) {
                            state.0 = Some(width);
                            cx.notify();
                        }
                    });
                });
            }
            div()
        })
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h_0();

        v_flex()
            .id("projects-page")
            .track_focus(&self.focus)
            .size_full()
            .min_h_0()
            .pt(padding_top)
            .pb(layout.page_padding_bottom)
            .px(padding_x)
            .child(
                v_flex()
                    .relative()
                    .w_full()
                    .min_w_0()
                    .h_full()
                    .min_h_0()
                    .max_w(layout.browse_max_width)
                    .mx_auto()
                    .gap(layout.section_gap)
                    .child(probe)
                    .child(header)
                    .child(filter_element)
                    .child(body),
            )
    }
}

impl ProjectsView {
    fn render_grid_entries(
        &mut self,
        entries: &[GridEntry],
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
        metrics: GridMetrics,
    ) -> Vec<AnyElement> {
        let requests =
            self.visible_cover_interest(entries, &range, metrics, window.scale_factor(), cx);
        if !requests.is_empty() {
            let cache = self.thumbnails.clone();
            window.defer(cx, move |window, cx| {
                cache.update(cx, |cache, cx| {
                    cache.replace_interest(requests, Vec::new(), window, cx);
                });
            });
        }
        entries
            .iter()
            .take(range.end)
            .skip(range.start)
            .map(|entry| match entry {
                GridEntry::Feature { feature, peers } => {
                    self.render_feature_row(*feature, peers, metrics, window, cx)
                }
                GridEntry::Row(indices) => {
                    let cells = indices
                        .iter()
                        .map(|index| self.render_grid_card(*index, metrics, window, cx))
                        .collect::<Vec<_>>();
                    div()
                        .w_full()
                        .min_w_0()
                        .grid()
                        .grid_cols(metrics.columns as u16)
                        .gap(metrics.gutter)
                        .children(cells)
                        .into_any_element()
                }
            })
            .collect()
    }

    fn visible_cover_interest(
        &self,
        entries: &[GridEntry],
        range: &Range<usize>,
        metrics: GridMetrics,
        scale: f32,
        cx: &App,
    ) -> Vec<ThumbnailRequest> {
        let mut requests = Vec::new();
        for entry in entries.iter().take(range.end).skip(range.start) {
            match entry {
                GridEntry::Feature { feature, peers } => {
                    let width = if peers.is_empty() {
                        metrics.single_feature_width
                    } else {
                        metrics.peer_width * 2. + metrics.gutter
                    };
                    requests.extend(self.cover_request_for(
                        *feature,
                        width,
                        metrics.feature_cover,
                        scale,
                        cx,
                    ));
                    for peer in peers {
                        requests.extend(self.cover_request_for(
                            *peer,
                            metrics.peer_width,
                            metrics.peer_cover,
                            scale,
                            cx,
                        ));
                    }
                }
                GridEntry::Row(indices) => {
                    for index in indices {
                        requests.extend(self.cover_request_for(
                            *index,
                            metrics.cover_display,
                            metrics.cover_height,
                            scale,
                            cx,
                        ));
                    }
                }
            }
        }
        requests
    }

    fn render_list_entries(
        &mut self,
        entries: &[GridEntry],
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
        metrics: ListMetrics,
        show_detail_columns: bool,
    ) -> Vec<AnyElement> {
        entries
            .iter()
            .take(range.end)
            .skip(range.start)
            .map(|entry| match entry {
                GridEntry::Feature { .. } => div().into_any_element(),
                GridEntry::Row(indices) => indices
                    .first()
                    .map(|index| {
                        self.render_list_row(*index, show_detail_columns, metrics, window, cx)
                    })
                    .unwrap_or_else(|| div().into_any_element()),
            })
            .collect()
    }
}

#[derive(Clone, Copy)]
struct MeasuredColumn(Option<Pixels>);

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use std::cell::{Cell, RefCell};
    use std::ops::Range;
    use std::path::Path;
    use std::rc::Rc;

    use app::test_support::TestAppHarness;
    use gpui_kit::assets::IconName;
    use gpui_kit::base::{VirtualListScrollHandle, v_virtual_list};
    use gpui_kit::component::button::ButtonVariants as _;
    use gpui_kit::component::input::InputState;
    use gpui_kit::component::menu::DropdownMenu;
    use gpui_kit::component::{Icon, Root, WindowExt as _};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AnyElement, AppContext as _, Context, ElementId, IntoElement, ParentElement as _, Render,
        ScrollStrategy, Styled as _, TestAppContext, Window, div, point, px, size,
    };
    use theme::{ThemePreference, ThemeRegistry};

    use super::{
        FeatureConditions, GridEntry, ProjectFilter, ProjectSort, ProjectsView, RenameState,
        arranged_project_indices, feature_active, feature_groups, grid_entries,
        project_card_surface, rename_has_invalid_characters, rename_stem_selection, virtual_rows,
        visible_project_indices,
    };
    use crate::design::action_button;
    use crate::design::menu_item;
    use crate::state::{AppState, UiPreferences};

    fn install_test_theme(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
    }

    #[derive(Default)]
    struct ProjectCardActions {
        card_opens: Rc<Cell<usize>>,
        menus_opened: Rc<Cell<usize>>,
    }

    impl Render for ProjectCardActions {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let card_opens = self.card_opens.clone();
            let menus_opened = self.menus_opened.clone();
            div()
                .relative()
                .child(
                    project_card_surface("test-project", cx)
                        .on_click(move |_, _, _| card_opens.set(card_opens.get() + 1))
                        .child(div().child("Test project")),
                )
                .child(
                    action_button("test-project-more", true, cx)
                        .ghost()
                        .icon(Icon::new(IconName::Ellipsis))
                        .accessibility_label("More")
                        .tooltip("More")
                        .dropdown_menu(move |menu, _, menu_cx| {
                            menus_opened.set(menus_opened.get() + 1);
                            menu.item(menu_item("Rename", true, menu_cx))
                        }),
                )
        }
    }

    #[gpui_kit::test]
    fn project_card_and_more_handle_keyboard_activation_independently(cx: &mut TestAppContext) {
        install_test_theme(cx);
        let actions = ProjectCardActions::default();
        let card_opens = actions.card_opens.clone();
        let menus_opened = actions.menus_opened.clone();
        let (_, window) = cx.add_window_view(|_, _| actions);
        window.update(|window, cx| {
            window.render_frame(cx);
            window.focus_next(cx);
            window.press("enter", cx);
            window.press("space", cx);
            assert_eq!(card_opens.get(), 2);
            assert_eq!(menus_opened.get(), 0);
            window.focus_next(cx);
        });
        for (index, key) in ["enter", "space"].into_iter().enumerate() {
            window.update(|window, cx| window.press(key, cx));
            assert_eq!(card_opens.get(), 2);
            assert_eq!(menus_opened.get(), index + 1);
            window.update(|window, cx| window.press("escape", cx));
        }
    }

    #[gpui_kit::test]
    fn projects_virtual_list_builds_only_the_requested_rows(cx: &mut TestAppContext) {
        struct PagingHost {
            entries: Rc<Vec<GridEntry>>,
            requested: Rc<RefCell<Vec<Range<usize>>>>,
            scroll: VirtualListScrollHandle,
        }

        impl Render for PagingHost {
            fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let row_count = self.entries.len();
                let requested = self.requested.clone();
                let scroll = self.scroll.clone();
                let sizes = Rc::new(
                    (0..row_count)
                        .map(|_| size(px(0.), px(40.)))
                        .collect::<Vec<_>>(),
                );
                v_virtual_list(
                    cx.entity(),
                    "projects-paging-list",
                    sizes,
                    move |_host, range, _window, _cx| {
                        requested.borrow_mut().push(range.clone());
                        range
                            .map(|index| {
                                div()
                                    .h(px(40.))
                                    .child(format!("row {index}"))
                                    .into_any_element()
                            })
                            .collect::<Vec<AnyElement>>()
                    },
                )
                .track_scroll(&scroll)
                .w(px(400.))
                .h(px(200.))
            }
        }

        install_test_theme(cx);
        let indices = Rc::new((0..257).collect::<Vec<_>>());
        let entries = Rc::new(grid_entries(&indices, false, 3));
        let row_count = entries.len();
        assert!(matches!(
            entries.last(),
            Some(GridEntry::Row(indices)) if indices.len() == 2
        ));
        let requested = Rc::new(RefCell::new(Vec::new()));
        let (host, window) = cx.add_window_view(|_, _| PagingHost {
            entries: entries.clone(),
            requested: requested.clone(),
            scroll: VirtualListScrollHandle::new(),
        });
        window.update(|window, cx| window.draw(cx).clear(cx));
        {
            let ranges = requested.borrow();
            let visible = ranges.last().expect("virtual list rendered a range");
            assert_eq!(visible.start, 0);
            assert!(visible.len() < row_count, "built every row: {visible:?}");
        }
        window.update(|_, cx| {
            host.update(cx, |host, cx| {
                host.scroll
                    .scroll_to_item(row_count - 1, ScrollStrategy::Top);
                cx.notify();
            });
        });
        window.update(|window, cx| window.draw(cx).clear(cx));
        {
            let ranges = requested.borrow();
            assert!(
                ranges.iter().any(|range| range.end == row_count),
                "scrolled range never reached the last row: {ranges:?}"
            );
        }
        let replacement = Rc::new((0..10).collect::<Vec<_>>());
        let replacement_rows = Rc::new(grid_entries(&replacement, false, 2));
        let replacement_count = replacement_rows.len();
        window.update(|_, cx| {
            host.update(cx, |host, cx| {
                host.entries = replacement_rows.clone();
                cx.notify();
            });
        });
        window.update(|window, cx| window.draw(cx).clear(cx));
        {
            let ranges = requested.borrow();
            let visible = ranges
                .last()
                .expect("virtual list rendered after replacement");
            assert_eq!(visible.start, 0);
            assert_eq!(visible.end, replacement_count);
        }
        assert!(indices.len() > replacement_count);
    }

    #[gpui_kit::test]
    fn projects_preserves_scroll_and_view_choice_across_renders(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        install_test_theme(cx);
        let handle = harness.handle();
        let app_state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let prefs = cx.update(|cx| cx.new(|cx| UiPreferences::new(handle, None, cx)));
        let (projects, window) = cx
            .add_window_view(|window, cx| ProjectsView::new(app_state, prefs.clone(), window, cx));
        let grid_offset = point(px(0.), px(140.));
        let list_offset = point(px(0.), px(70.));
        window.update(|window, cx| {
            window.render_frame(cx);
            projects.update(cx, |view, cx| {
                view.set_sort(ProjectSort::Name, cx);
                view.set_filter(ProjectFilter::Current, cx);
            });
            window.render_frame(cx);
            projects.update(cx, |view, _cx| {
                view.grid_scroll.set_offset(grid_offset);
                view.list_scroll.set_offset(list_offset);
            });
            window.render_frame(cx);
            window.render_frame(cx);
            projects.update(cx, |view, _cx| {
                assert_eq!(view.grid_scroll.offset(), grid_offset);
                assert_eq!(view.list_scroll.offset(), list_offset);
            });
            prefs.update(cx, |prefs, cx| prefs.set_projects_view("list", cx));
            window.render_frame(cx);
            projects.update(cx, |view, _cx| {
                assert_eq!(view.grid_scroll.offset(), grid_offset);
                assert_eq!(view.list_scroll.offset(), list_offset);
                assert_eq!(view.sort, ProjectSort::Name);
                assert_eq!(view.filter, ProjectFilter::Current);
            });
            projects.update(cx, |view, cx| view.clear_filters(window, cx));
            window.render_frame(cx);
            projects.update(cx, |view, _cx| {
                assert_eq!(view.grid_scroll.offset(), point(px(0.), px(0.)));
                assert_eq!(view.list_scroll.offset(), point(px(0.), px(0.)));
                assert_eq!(view.filter, ProjectFilter::All);
                assert_eq!(view.sort, ProjectSort::Name);
                assert_eq!(view.total, 0);
                assert!(!view.is_filtering());
            });
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn projects_search_query_suppresses_the_reveal_batch(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        install_test_theme(cx);
        let handle = harness.handle();
        let app_state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let prefs = cx.update(|cx| cx.new(|cx| UiPreferences::new(handle, None, cx)));
        let (projects, window) =
            cx.add_window_view(|window, cx| ProjectsView::new(app_state, prefs, window, cx));
        window.update(|_, cx| {
            projects.update(cx, |view, cx| {
                view.reveal.start([ElementId::from("recent-project")], cx);
                let generation = view.reveal.generation;
                view.query = "recent".to_owned();
                view.start_reveal(cx);
                assert_eq!(view.reveal.generation, generation);
                assert!(view.reveal.started.is_none());
            });
        });
        assert!(runtime.block_on(harness.shutdown()).is_ok());
    }

    #[gpui_kit::test]
    fn cancelling_project_removal_makes_no_app_call(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        install_test_theme(cx);
        let handle = harness.handle();
        let directory = harness.data_directory().join("remove-cancel-project");
        std::fs::create_dir_all(&directory).expect("project directory");
        let project =
            runtime
                .block_on(handle.create_semantic_project(app::NewSemanticProject::new(
                    directory,
                    "Remove Cancel",
                )))
                .expect("create project");
        let app_state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let prefs = cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), None, cx)));
        let (root, window) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| ProjectsView::new(app_state, prefs, window, cx));
            Root::new(view, window, cx)
        });
        let projects = window
            .update(|_, cx| root.read(cx).view().clone().downcast::<ProjectsView>().ok())
            .expect("projects view");
        window.update(|window, cx| {
            window.render_frame(cx);
            projects.update(cx, |view, cx| {
                view.confirm_remove(project.clone(), window, cx)
            });
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(window.has_active_dialog(cx));
            window.press("escape", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
        window.update(|window, cx| assert!(!window.has_active_dialog(cx)));
        let remaining = runtime
            .block_on(handle.list_projects())
            .expect("list projects");
        assert_eq!(remaining.len(), 1);
        let listed = remaining.first().expect("registered project");
        assert_eq!(listed.directory(), project.directory());
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn rename_failure_keeps_the_entered_name(cx: &mut TestAppContext) {
        install_test_theme(cx);
        let typed = "分镜.v2.openflow";
        let (rename, window) = cx.add_window_view(|window, cx| {
            let input = cx.new(|cx| InputState::new(window, cx).default_value(typed));
            RenameState {
                input,
                error: None,
                submitting: false,
                invalid_name: false,
                rejection_generation: 0,
                _input_subscription: None,
            }
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            rename.update(cx, |state, cx| {
                state.error = Some(app::AppError::new(app::ErrorCode::from_static("app.io")));
                cx.notify();
            });
            window.draw(cx).clear(cx);
            let state = rename.read(cx);
            assert_eq!(state.input.read(cx).value().to_string(), typed);
            assert!(state.error.is_some());
            assert!(window.try_find("rename-error").is_some());
        });
    }

    #[test]
    fn rename_rejects_control_characters() {
        assert!(!rename_has_invalid_characters("My project"));
        assert!(rename_has_invalid_characters("My\nproject"));
        assert!(rename_has_invalid_characters("My\u{7}project"));
    }

    #[test]
    fn last_opened_keeps_registry_order_and_name_sorts_case_insensitively() {
        let projects = [
            ("beta", Path::new("/work/beta")),
            ("Alpha", Path::new("/work/alpha")),
            ("gamma", Path::new("/archive/gamma")),
        ];
        assert_eq!(
            arranged_project_indices(projects, "", ProjectSort::LastOpened),
            vec![0, 1, 2]
        );
        assert_eq!(
            arranged_project_indices(projects, "", ProjectSort::Name),
            vec![1, 0, 2]
        );
        assert_eq!(
            arranged_project_indices(projects, " WORK ", ProjectSort::Name),
            vec![1, 0]
        );
    }

    #[test]
    fn feature_requires_unfiltered_recent_grid_and_regular_content() {
        let all = FeatureConditions {
            grid: true,
            query_empty: true,
            all_projects: true,
            recent_sort: true,
            regular_window: true,
            wide_enough: true,
        };
        assert!(feature_active(all));
        for exclusion in [
            FeatureConditions { grid: false, ..all },
            FeatureConditions {
                query_empty: false,
                ..all
            },
            FeatureConditions {
                all_projects: false,
                ..all
            },
            FeatureConditions {
                recent_sort: false,
                ..all
            },
            FeatureConditions {
                regular_window: false,
                ..all
            },
            FeatureConditions {
                wide_enough: false,
                ..all
            },
        ] {
            assert!(!feature_active(exclusion));
        }
        let (feature, peers, remaining) = feature_groups(&[7], true);
        assert_eq!(feature, Some(7));
        assert!(peers.is_empty());
        assert!(remaining.is_empty());
        let indices = [0, 1, 2, 3, 4, 5, 6];
        let (feature, peers, remaining) = feature_groups(&indices, true);
        assert_eq!(feature, Some(0));
        assert_eq!(peers, &[1, 2, 3, 4]);
        assert_eq!(remaining, &[5, 6]);
    }

    #[test]
    fn virtual_rows_cover_registry_without_duplicates() {
        let indices = (0..257).collect::<Vec<_>>();
        let rows = virtual_rows(&indices, true, 3);
        let flattened = rows.iter().flatten().copied().collect::<Vec<_>>();
        assert_eq!(flattened, indices);
        assert_eq!(rows.len(), 1 + (257 - 5usize).div_ceil(3));
        assert_eq!(rows[1].len(), 3);
        assert_eq!(rows.last().map(Vec::len), Some(3));
        let plain = virtual_rows(&indices, false, 3);
        assert_eq!(plain.iter().flatten().copied().collect::<Vec<_>>(), indices);
        assert_eq!(plain.last().map(Vec::len), Some(2));
        let replacement = (0..10).collect::<Vec<_>>();
        let fresh = virtual_rows(&replacement, false, 2);
        assert_eq!(
            fresh.iter().flatten().copied().collect::<Vec<_>>(),
            replacement
        );
        assert_eq!(fresh.len(), 5);
    }

    #[test]
    fn filter_counts_are_independent_of_sort_and_view() {
        let projects = [
            ("Alpha", Path::new("/work/alpha")),
            ("Beta", Path::new("/archive/beta")),
            ("Gamma", Path::new("/work/gamma")),
        ];
        assert_eq!(
            visible_project_indices(projects, "  ALPHA  ", ProjectFilter::All, None),
            vec![0]
        );
        assert_eq!(
            visible_project_indices(projects, "archive", ProjectFilter::All, None),
            vec![1]
        );
        assert_eq!(
            visible_project_indices(
                projects,
                "",
                ProjectFilter::Current,
                Some(Path::new("/work/gamma"))
            ),
            vec![2]
        );
        assert!(
            visible_project_indices(
                projects,
                "alpha",
                ProjectFilter::Current,
                Some(Path::new("/work/gamma"))
            )
            .is_empty()
        );
        assert_eq!(
            visible_project_indices(projects, "", ProjectFilter::All, None).len(),
            projects.len()
        );
    }

    #[test]
    fn rename_stem_selection_uses_utf8_bytes() {
        assert_eq!(rename_stem_selection("My Project"), 0.."My Project".len());
        assert_eq!(
            rename_stem_selection("分镜.v2.openflow"),
            0.."分镜.v2".len()
        );
        assert_eq!(rename_stem_selection(".openflow"), 0..".openflow".len());
        assert_eq!(rename_stem_selection("storyboard"), 0.."storyboard".len());
    }
}
