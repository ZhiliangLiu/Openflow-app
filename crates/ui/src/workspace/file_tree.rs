use std::collections::{HashMap, HashSet};
use std::f32::consts::FRAC_PI_2;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{Disableable, Icon, Selectable, Sizable, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::builtin_names::{
    builtin_skill_description, builtin_skill_name, builtin_template_description,
    builtin_template_name,
};
use crate::design::dialog::AppDialogWindowExt;
use crate::design::icons::{Concept, concept};
use crate::design::{
    AppDialog, AppMenu, AppMenuItem, DialogActions, DialogSize, DialogVariant, EmptyState,
    EmptyStateVariant, InlineAlert, Row, ScrollRegion, SearchField, SegmentedControl,
    SegmentedItem, StatusTone, action_button, icon_button, input_style, tab_style, typography,
};
use crate::i18n::localize_error;
use crate::motion::{self, MotionChannel, MotionDuration, MotionEasing};
use crate::shell::root::control_size;
use crate::state::app_state::is_template_path;
use crate::state::{AppState, AppStateEvent, ErrorCenter};
use crate::workspace::semantic_library::SemanticLibrary;

#[derive(Clone, Debug)]
pub enum FileTreeEvent {
    OpenFile(app::WorkspacePath),
    InsertSkill(String),
    PreviewTemplate(String),
    InsertTemplate(String),
    EditTemplateExternal(String),
    TabChanged(String),
    PathsRekeyed { from: String, to: String },
}

actions!(openflow_workspace_file_tree, [RenameEntry, DeleteEntry]);

const FILTER_DEBOUNCE: Duration = Duration::from_millis(200);
const EXTERNAL_CHANGE_DEBOUNCE: Duration = Duration::from_millis(75);
const REFRESH_FEEDBACK_MINIMUM: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LeftTab {
    Files,
    Outline,
    Assets,
    Skills,
    Templates,
    Library,
}

impl LeftTab {
    fn key(self) -> &'static str {
        match self {
            LeftTab::Files => "files",
            LeftTab::Outline => "outline",
            LeftTab::Assets => "assets",
            LeftTab::Skills => "skills",
            LeftTab::Templates => "templates",
            LeftTab::Library => "library",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        match key {
            "files" => Some(LeftTab::Files),
            "outline" => Some(LeftTab::Outline),
            "assets" => Some(LeftTab::Assets),
            "skills" => Some(LeftTab::Skills),
            "templates" => Some(LeftTab::Templates),
            "library" => Some(LeftTab::Library),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
struct TreeEntry {
    path: String,
    name: String,
    lowercase_name: String,
    lowercase_path: String,
    extension: String,
    is_directory: bool,
    is_canvas: bool,
}

impl TreeEntry {
    fn new(path: impl Into<String>, is_directory: bool) -> Self {
        let path = path.into();
        let name = leaf_name(&path).to_owned();
        Self {
            lowercase_name: name.to_lowercase(),
            extension: extension_of(&path),
            lowercase_path: path.to_lowercase(),
            is_canvas: !is_directory && is_canvas_path(&path),
            name,
            path,
            is_directory,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TreeRow {
    path: String,
    name: String,
    depth: usize,
    is_directory: bool,
    is_canvas: bool,
    expanded: bool,
}

#[derive(Debug)]
enum DirectoryListing {
    Entries(Vec<TreeEntry>),
    Missing,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LoadOutcome {
    Applied,
    Stale,
    ReloadRequired,
}

#[derive(Default)]
struct DirectoryTree {
    children: HashMap<String, Vec<TreeEntry>>,
    loading: HashSet<String>,
    dirty: HashSet<String>,
    tokens: HashMap<String, u64>,
    next_token: u64,
    pending_reloads: HashSet<String>,
    expanded: HashSet<String>,
    selected: Option<String>,
}

impl DirectoryTree {
    fn reset(&mut self) {
        self.children.clear();
        self.loading.clear();
        self.dirty.clear();
        self.tokens.clear();
        self.pending_reloads.clear();
        self.expanded.clear();
        self.selected = None;
    }

    fn start_reload(&mut self, reset_expansion: bool) -> Vec<String> {
        if reset_expansion {
            self.reset();
        } else {
            self.pending_reloads.clear();
        }
        std::iter::once(String::new())
            .chain(self.expanded.iter().cloned())
            .collect()
    }

    fn begin_load(&mut self, directory: &str, reload: bool) -> Option<u64> {
        if self.loading.contains(directory) {
            if reload {
                self.dirty.insert(directory.to_owned());
            }
            return None;
        }
        if !reload && self.children.contains_key(directory) {
            return None;
        }
        self.loading.insert(directory.to_owned());
        self.dirty.remove(directory);
        self.next_token = self.next_token.wrapping_add(1);
        self.tokens.insert(directory.to_owned(), self.next_token);
        Some(self.next_token)
    }

    fn is_current(&self, directory: &str, token: u64) -> bool {
        self.tokens.get(directory).copied() == Some(token)
    }

    fn finish_load(
        &mut self,
        directory: &str,
        token: u64,
        listing: DirectoryListing,
    ) -> LoadOutcome {
        if !self.is_current(directory, token) {
            return LoadOutcome::Stale;
        }
        self.tokens.remove(directory);
        self.loading.remove(directory);
        match listing {
            DirectoryListing::Entries(entries) => {
                let vanished = {
                    let present = entries
                        .iter()
                        .filter(|entry| entry.is_directory)
                        .map(|entry| entry.path.as_str())
                        .collect::<HashSet<_>>();
                    self.children
                        .keys()
                        .filter(|cached| {
                            cached.as_str() != directory
                                && directory_of(cached.as_str(), false) == directory
                                && !present.contains(cached.as_str())
                        })
                        .cloned()
                        .collect::<Vec<_>>()
                };
                for cached in vanished {
                    self.prune_directory(&cached);
                }
                self.children.insert(directory.to_owned(), entries);
            }
            DirectoryListing::Missing => self.prune_directory(directory),
            DirectoryListing::Failed => {}
        }
        if self.dirty.remove(directory) {
            LoadOutcome::ReloadRequired
        } else {
            LoadOutcome::Applied
        }
    }

    fn prune_directory(&mut self, directory: &str) {
        self.children
            .retain(|cached, _| !is_under(cached, directory));
        self.tokens.retain(|cached, _| !is_under(cached, directory));
        self.loading.retain(|cached| !is_under(cached, directory));
        self.dirty.retain(|cached| !is_under(cached, directory));
        self.pending_reloads
            .retain(|cached| !is_under(cached, directory));
        self.expanded
            .retain(|expanded| !is_under(expanded, directory));
        if self
            .selected
            .as_deref()
            .is_some_and(|selected| is_under(selected, directory))
        {
            self.selected = None;
        }
    }

    fn queue_external_change(&mut self, path: &str) -> bool {
        let mut queued = false;
        for directory in self.changed_directories(path) {
            queued |= self.pending_reloads.insert(directory);
        }
        queued
    }

    fn changed_directories(&self, path: &str) -> Vec<String> {
        let parent = directory_of(path, false);
        let mut directories = Vec::new();
        if self.children.contains_key(&parent) {
            directories.push(parent);
        }
        if (self.children.contains_key(path) || self.expanded.contains(path))
            && !directories.iter().any(|directory| directory == path)
        {
            directories.push(path.to_owned());
        }
        directories
    }

    fn take_pending_reloads(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pending_reloads)
            .into_iter()
            .collect()
    }

    fn root_loaded(&self) -> bool {
        self.children.contains_key("")
    }

    fn root_loading(&self) -> bool {
        self.loading.contains("")
    }

    fn visible_rows(&self, filter: &str, show_hidden: bool) -> Vec<TreeRow> {
        visible_rows(&self.children, &self.expanded, filter, show_hidden)
    }
}

pub struct LeftSidebarPanel {
    app_state: Entity<AppState>,
    library: Entity<SemanticLibrary>,
    filter: Entity<InputState>,
    semantic_labels: HashMap<String, (String, String)>,
    semantic_version: Option<u64>,
    semantic_project: Option<String>,
    tree: DirectoryTree,
    active_tab: Option<String>,
    show_hidden: bool,
    filter_query: String,
    filter_task: Option<Task<()>>,
    refresh_hold_until: Option<Instant>,
    explicit_loads: HashSet<u64>,
    explicit_dirty: HashSet<String>,
    reload_task: Option<Task<()>>,
    focus_handle: FocusHandle,
    scroll: UniformListScrollHandle,
    tab: LeftTab,
    skills: Vec<app::SkillEntry>,
    templates: Vec<app::TemplateEntry>,
    templates_loading: bool,
    templates_error: Option<app::AppError>,
    project_generation: u64,
    project_epoch: Option<app::ProjectEpoch>,
    skills_generation: u64,
    templates_generation: u64,
    templates_task: Option<Task<()>>,
    template_filter: Entity<InputState>,
    template_query: String,
    template_kind: Option<app::TemplateKind>,
    _subscriptions: Vec<Subscription>,
}

impl LeftSidebarPanel {
    pub fn new(
        app_state: Entity<AppState>,
        library: Entity<SemanticLibrary>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("file_tree.filter.placeholder").into_owned())
        });
        let subscription = cx.subscribe_in(&filter, window, |this, _, event, _, cx| match event {
            InputEvent::Change => this.schedule_filter(cx),
            InputEvent::Focus | InputEvent::Blur => cx.notify(),
            InputEvent::PressEnter { .. } => {}
        });
        let template_filter = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("file_tree.template.filter_placeholder").into_owned())
        });
        let template_subscription = cx.subscribe_in(
            &template_filter,
            window,
            |this, input, event, _, cx| match event {
                InputEvent::Change => {
                    this.template_query = input.read(cx).value().to_string();
                    cx.notify();
                }
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
                InputEvent::PressEnter { .. } => {}
            },
        );
        let focus_handle = cx.focus_handle().tab_stop(true);
        let focus_in = cx.on_focus(&focus_handle, window, |_, _, cx| cx.notify());
        let focus_out = cx.on_blur(&focus_handle, window, |_, _, cx| cx.notify());
        let mut panel = Self {
            app_state: app_state.clone(),
            library,
            filter,
            semantic_labels: HashMap::new(),
            semantic_version: None,
            semantic_project: None,
            tree: DirectoryTree::default(),
            active_tab: None,
            show_hidden: false,
            filter_query: String::new(),
            filter_task: None,
            refresh_hold_until: None,
            explicit_loads: HashSet::new(),
            explicit_dirty: HashSet::new(),
            reload_task: None,
            focus_handle,
            scroll: UniformListScrollHandle::new(),
            tab: LeftTab::Files,
            skills: Vec::new(),
            templates: Vec::new(),
            templates_loading: false,
            templates_error: None,
            project_generation: 0,
            project_epoch: app_state.read(cx).handle().project_epoch().ok(),
            skills_generation: 0,
            templates_generation: 0,
            templates_task: None,
            template_filter,
            template_query: String::new(),
            template_kind: None,
            _subscriptions: vec![subscription, template_subscription, focus_in, focus_out],
        };
        let subscription = cx.subscribe(
            &app_state,
            |this, _, event: &AppStateEvent, cx| match event {
                AppStateEvent::ProjectChanged => {
                    this.project_generation = this.project_generation.wrapping_add(1);
                    this.project_epoch = this.app_state.read(cx).handle().project_epoch().ok();
                    this.refresh(true, cx);
                    this.load_skills(cx);
                    this.load_templates(cx);
                }
                AppStateEvent::SnapshotReplaced => {
                    this.load_skills(cx);
                    this.load_templates(cx);
                }
                AppStateEvent::ExternalChange { path, .. } => {
                    this.schedule_external_change(path.as_str(), cx);
                    if is_template_path(path) {
                        this.load_templates(cx);
                    }
                }
                AppStateEvent::ProjectsListChanged
                | AppStateEvent::DocumentChanged
                | AppStateEvent::TasksUpdated
                | AppStateEvent::PendingInteractionsUpdated
                | AppStateEvent::CapabilitiesChanged
                | AppStateEvent::LocalModelsChanged
                | AppStateEvent::SettingsChanged
                | AppStateEvent::RepositoryChanged
                | AppStateEvent::TrashChanged
                | AppStateEvent::PluginsChanged
                | AppStateEvent::PluginSettingsChanged { .. }
                | AppStateEvent::PluginNodeStatusChanged { .. }
                | AppStateEvent::UpdateChanged
                | AppStateEvent::SessionOpenRequested => {}
            },
        );
        panel._subscriptions.push(subscription);
        let observed = cx.observe(&app_state, |this, _, cx| {
            this.refresh_semantic_labels(cx);
        });
        panel._subscriptions.push(observed);
        panel.refresh_semantic_labels(cx);
        panel.refresh(true, cx);
        panel.load_skills(cx);
        panel.load_templates(cx);
        panel
    }

    fn refresh_semantic_labels(&mut self, cx: &mut Context<Self>) {
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        let version = snapshot.as_ref().map(|snapshot| snapshot.version());
        let project = self
            .app_state
            .read(cx)
            .project()
            .and_then(|project| project.project_id())
            .map(str::to_owned);
        if version == self.semantic_version && project == self.semantic_project {
            return;
        }
        self.semantic_version = version;
        self.semantic_project = project;
        self.semantic_labels.clear();
        if let Some(snapshot) = snapshot {
            for row in snapshot.core().root_symbols() {
                if matches!(
                    row.category(),
                    app::SymbolCategory::Entity
                        | app::SymbolCategory::GenerationNode
                        | app::SymbolCategory::Document
                ) {
                    self.semantic_labels.insert(
                        row.file().to_owned(),
                        (
                            row.display_name().to_owned(),
                            row.root().as_str().to_owned(),
                        ),
                    );
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn tab_key(&self) -> &'static str {
        self.tab.key()
    }

    pub(crate) fn set_tab_key(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(tab) = LeftTab::from_key(key)
            && tab != self.tab
        {
            self.tab = tab;
            cx.emit(FileTreeEvent::TabChanged(key.to_owned()));
            cx.notify();
        }
    }

    pub(crate) fn snapshot_first_template(&mut self, cx: &mut Context<Self>) -> Option<String> {
        self.set_tab_key("templates", cx);
        self.templates.first().map(|entry| entry.id().to_owned())
    }

    pub(crate) fn show_library(&mut self, cx: &mut Context<Self>) {
        if self.tab != LeftTab::Library {
            self.tab = LeftTab::Library;
            cx.emit(FileTreeEvent::TabChanged("library".to_owned()));
            cx.notify();
        }
    }

    fn schedule_filter(&mut self, cx: &mut Context<Self>) {
        self.filter_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FILTER_DEBOUNCE).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    let query = panel.filter.read(cx).value().to_lowercase();
                    if panel.filter_query != query {
                        panel.filter_query = query;
                        cx.notify();
                    }
                });
            }
        }));
    }

    fn refresh(&mut self, reset_expansion: bool, cx: &mut Context<Self>) {
        if reset_expansion {
            self.reload_task = None;
            self.explicit_loads.clear();
            self.explicit_dirty.clear();
        }
        let directories = self.tree.start_reload(reset_expansion);
        self.refresh_directories(directories, cx);
    }

    fn refresh_directory(&mut self, directory: &str, cx: &mut Context<Self>) {
        self.refresh_directories([directory.to_owned()], cx);
    }

    fn refresh_directories(
        &mut self,
        directories: impl IntoIterator<Item = String>,
        cx: &mut Context<Self>,
    ) {
        if self.app_state.read(cx).project().is_none() {
            self.cancel_refresh(cx);
            return;
        }
        self.refresh_hold_until = Some(cx.background_executor().now() + REFRESH_FEEDBACK_MINIMUM);
        for directory in directories {
            self.begin_explicit_load(&directory, cx);
        }
        self.arm_refresh_feedback(cx);
        cx.notify();
    }

    fn cancel_refresh(&mut self, cx: &mut Context<Self>) {
        self.tree.reset();
        self.reload_task = None;
        self.refresh_hold_until = None;
        self.explicit_loads.clear();
        self.explicit_dirty.clear();
        cx.notify();
    }

    fn begin_explicit_load(&mut self, directory: &str, cx: &mut Context<Self>) {
        if let Some(token) = self.ensure_directory_loaded(directory, true, cx) {
            self.explicit_dirty.remove(directory);
            self.explicit_loads.insert(token);
        } else if self.tree.dirty.contains(directory) {
            self.explicit_dirty.insert(directory.to_owned());
        }
    }

    fn finish_directory_load(
        &mut self,
        directory: &str,
        token: u64,
        outcome: LoadOutcome,
        cx: &mut Context<Self>,
    ) {
        let explicit = self.explicit_loads.remove(&token);
        let explicit = self.explicit_dirty.remove(directory) || explicit;
        let current = self.tree.tokens.values().copied().collect::<HashSet<_>>();
        self.explicit_loads.retain(|token| current.contains(token));
        if outcome == LoadOutcome::ReloadRequired {
            if explicit {
                self.begin_explicit_load(directory, cx);
            } else {
                self.ensure_directory_loaded(directory, true, cx);
            }
        }
        self.explicit_dirty
            .retain(|directory| self.tree.dirty.contains(directory));
    }

    fn ensure_directory_loaded(
        &mut self,
        directory: &str,
        reload: bool,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let path = match app::WorkspacePath::parse(directory) {
            Ok(path) => path,
            Err(error) => {
                ErrorCenter::report("workspace.file_tree", error.into(), cx);
                return None;
            }
        };
        let token = self.tree.begin_load(directory, reload)?;
        let handle = self.app_state.read(cx).handle().clone();
        let directory = directory.to_owned();
        cx.spawn(async move |this, cx| {
            let result = handle.list_project_entries(&path).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    if !panel.tree.is_current(&directory, token) {
                        panel.finish_directory_load(&directory, token, LoadOutcome::Stale, cx);
                        cx.notify();
                        return;
                    }
                    let listing = match result {
                        Ok(entries) => DirectoryListing::Entries(cache_entries(entries)),
                        Err(error) => {
                            let missing = error.code().as_str() == "workspace.not_found";
                            ErrorCenter::report("workspace.file_tree", error, cx);
                            if missing {
                                DirectoryListing::Missing
                            } else {
                                DirectoryListing::Failed
                            }
                        }
                    };
                    let outcome = panel.tree.finish_load(&directory, token, listing);
                    panel.finish_directory_load(&directory, token, outcome, cx);
                    cx.notify();
                });
            }
        })
        .detach();
        Some(token)
    }

    fn schedule_external_change(&mut self, path: &str, cx: &mut Context<Self>) {
        if !self.tree.queue_external_change(path) {
            return;
        }
        self.reload_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(EXTERNAL_CHANGE_DEBOUNCE)
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    panel.flush_pending_reloads(cx);
                });
            }
        }));
    }

    fn flush_pending_reloads(&mut self, cx: &mut Context<Self>) {
        let directories = self.tree.take_pending_reloads();
        for directory in directories {
            if self.tree.children.contains_key(&directory) || self.tree.loading.contains(&directory)
            {
                self.ensure_directory_loaded(&directory, true, cx);
            }
        }
        cx.notify();
    }

    fn arm_refresh_feedback(&mut self, cx: &mut Context<Self>) {
        let Some(deadline) = self.refresh_hold_until else {
            return;
        };
        let delay = deadline.saturating_duration_since(cx.background_executor().now());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    if panel.refresh_hold_until == Some(deadline) {
                        panel.refresh_hold_until = None;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn refresh_feedback_visible(&self, now: Instant) -> bool {
        refresh_feedback_active(
            !self.explicit_loads.is_empty() || !self.explicit_dirty.is_empty(),
            self.refresh_hold_until,
            now,
        )
    }

    fn load_skills(&mut self, cx: &mut Context<Self>) {
        self.skills_generation = self.skills_generation.wrapping_add(1);
        let generation = self.skills_generation;
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| match handle.list_skills().await {
            Ok(skills) => {
                if let Some(this) = this.upgrade() {
                    this.update(cx, |panel, cx| {
                        if panel.skills_generation != generation {
                            return;
                        }
                        panel.skills = skills;
                        cx.notify();
                    });
                }
            }
            Err(error) => {
                logging::warn!(error.code = %error.code(), "skill list refresh failed");
            }
        })
        .detach();
    }

    pub fn load_templates(&mut self, cx: &mut Context<Self>) {
        self.templates_generation = self.templates_generation.wrapping_add(1);
        let generation = self.templates_generation;
        self.templates_loading = true;
        self.templates_error = None;
        cx.notify();
        let handle = self.app_state.read(cx).handle().clone();
        self.templates_task = Some(cx.spawn(async move |this, cx| {
            let result = handle.list_templates().await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    if panel.templates_generation != generation {
                        return;
                    }
                    panel.templates_loading = false;
                    match result {
                        Ok(templates) => {
                            panel.templates = templates;
                            panel.templates_error = None;
                        }
                        Err(error) => {
                            panel.templates_error = Some(error);
                        }
                    }
                    cx.notify();
                });
            }
        }));
    }

    fn templates_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let muted = theme.colors.text.muted;
        let query = self.template_query.trim().to_ascii_lowercase();
        let kind_filter = self.template_kind;
        let matching: Vec<&app::TemplateEntry> = self
            .templates
            .iter()
            .filter(|entry| kind_filter.is_none_or(|kind| entry.kind() == kind))
            .filter(|entry| {
                query.is_empty()
                    || entry.id().to_ascii_lowercase().contains(&query)
                    || entry.display_name().to_ascii_lowercase().contains(&query)
                    || entry.description().to_ascii_lowercase().contains(&query)
                    || (entry.scope() == app::TemplateScope::Builtin
                        && (builtin_template_name(entry.id(), entry.display_name())
                            .to_ascii_lowercase()
                            .contains(&query)
                            || builtin_template_description(entry.id(), entry.description())
                                .to_ascii_lowercase()
                                .contains(&query)))
            })
            .collect();
        let filter_row = h_flex()
            .w_full()
            .items_center()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(SearchField::new(&self.template_filter).with_size(Size::XSmall)),
            )
            .child(
                icon_button(
                    "file-tree-templates-refresh",
                    Icon::new(concept(Concept::Retry)).xsmall(),
                    t!("file_tree.action.refresh").into_owned(),
                    !self.templates_loading,
                    cx,
                )
                .xsmall()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.load_templates(cx);
                })),
            );
        let kind_buttons = SegmentedControl::new("file-tree-template-kind", kind_filter)
            .with_size(Size::XSmall)
            .full_width(true)
            .item(
                SegmentedItem::text(None, t!("file_tree.template.filter.all"))
                    .id("template-filter-all"),
            )
            .item(
                SegmentedItem::text(
                    Some(app::TemplateKind::Drafting),
                    t!("file_tree.template.kind.drafting"),
                )
                .id("template-filter-drafting"),
            )
            .item(
                SegmentedItem::text(
                    Some(app::TemplateKind::Fragment),
                    t!("file_tree.template.kind.fragment"),
                )
                .id("template-filter-fragment"),
            )
            .on_change(
                cx.listener(|this, selected: &Option<app::TemplateKind>, _, cx| {
                    this.template_kind = *selected;
                    cx.notify();
                }),
            );
        let row_size = Size::Small;
        let body: AnyElement = if self.templates_loading && self.templates.is_empty() {
            typography(div().p_2(), TypographyRole::Caption, size, cx)
                .text_color(muted)
                .child(t!("file_tree.template.loading").into_owned())
                .into_any_element()
        } else if let Some(error) = &self.templates_error {
            InlineAlert::new("file-tree-templates-error", localize_error(error).message)
                .tone(StatusTone::Danger)
                .action(
                    action_button("file-tree-templates-retry", true, cx)
                        .outline()
                        .xsmall()
                        .label(t!("agent.retry.button"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.load_templates(cx);
                        })),
                )
                .into_any_element()
        } else if matching.is_empty() {
            EmptyState::new(
                "file-tree-templates-empty",
                Icon::new(concept(Concept::Document)),
                t!("file_tree.template.empty").into_owned(),
            )
            .variant(EmptyStateVariant::Compact)
            .into_any_element()
        } else {
            let mut list = v_flex().w_full().gap_0p5();
            let mut first_group = true;
            let groups = [
                (
                    app::TemplateKind::Drafting,
                    t!("file_tree.template.group.drafting").into_owned(),
                ),
                (
                    app::TemplateKind::Fragment,
                    t!("file_tree.template.group.fragment").into_owned(),
                ),
            ];
            for (group_kind, heading) in groups {
                let items: Vec<&app::TemplateEntry> = matching
                    .iter()
                    .copied()
                    .filter(|entry| entry.kind() == group_kind)
                    .collect();
                if items.is_empty() {
                    continue;
                }
                list = list.child(sidebar_section_heading(heading, first_group, cx));
                first_group = false;
                for entry in items {
                    let id = entry.id().to_owned();
                    let display_name = if entry.scope() == app::TemplateScope::Builtin {
                        builtin_template_name(&id, entry.display_name())
                    } else {
                        entry.display_name().to_owned()
                    };
                    let description = if entry.scope() == app::TemplateScope::Builtin {
                        builtin_template_description(&id, entry.description())
                    } else {
                        entry.description().to_owned()
                    };
                    let preview_id = id.clone();
                    let insert_id = id.clone();
                    let edit_id = id.clone();
                    let scope_tag = template_scope_tag(entry.scope());
                    let edit_tooltip = if entry.scope() == app::TemplateScope::Builtin {
                        t!("file_tree.template.action.copy_and_edit").into_owned()
                    } else {
                        t!("file_tree.template.action.edit_external").into_owned()
                    };
                    list = list.child(
                        Row::new(ElementId::Name(format!("template-row-{id}").into()))
                            .with_size(row_size)
                            .multiline()
                            .leading(
                                Icon::new(concept(template_icon(&id, entry.kind())))
                                    .small()
                                    .text_color(muted),
                            )
                            .label(display_name.clone())
                            .hide_label()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        typography(
                                            div().min_w_0().truncate(),
                                            TypographyRole::Navigation,
                                            row_size,
                                            cx,
                                        )
                                        .text_color(theme.colors.text.primary)
                                        .child(SharedString::from(display_name)),
                                    )
                                    .when(!description.is_empty(), |col| {
                                        col.child(
                                            typography(
                                                div().min_w_0().truncate(),
                                                TypographyRole::Caption,
                                                row_size,
                                                cx,
                                            )
                                            .text_color(muted)
                                            .child(SharedString::from(description)),
                                        )
                                    }),
                            )
                            .when_some(scope_tag, |row, tag| row.trailing(tag))
                            .reserve_trailing_actions()
                            .trailing_actions(
                                h_flex()
                                    .items_center()
                                    .gap_0p5()
                                    .child(
                                        icon_button(
                                            ElementId::Name(format!("template-attach-{id}").into()),
                                            Icon::new(concept(Concept::Add)).xsmall(),
                                            t!("file_tree.template.action.attach").into_owned(),
                                            true,
                                            cx,
                                        )
                                        .xsmall()
                                        .on_click(
                                            cx.listener(move |_, _, _, cx| {
                                                cx.stop_propagation();
                                                cx.emit(FileTreeEvent::InsertTemplate(
                                                    insert_id.clone(),
                                                ));
                                            }),
                                        ),
                                    )
                                    .child(
                                        icon_button(
                                            ElementId::Name(format!("template-edit-{id}").into()),
                                            Icon::new(concept(Concept::Edit)).xsmall(),
                                            edit_tooltip,
                                            true,
                                            cx,
                                        )
                                        .xsmall()
                                        .on_click(
                                            cx.listener(move |_, _, _, cx| {
                                                cx.stop_propagation();
                                                cx.emit(FileTreeEvent::EditTemplateExternal(
                                                    edit_id.clone(),
                                                ));
                                            }),
                                        ),
                                    ),
                            )
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(FileTreeEvent::PreviewTemplate(preview_id.clone()));
                            })),
                    );
                }
            }
            ScrollRegion::new("file-tree-templates-scroll")
                .child(list)
                .into_any_element()
        };
        let toolbar = v_flex()
            .w_full()
            .gap_1()
            .child(filter_row)
            .child(kind_buttons)
            .pb(theme.style.space.control_gap)
            .border_b(theme.style.border.divider_width)
            .border_color(theme.border_hairline());
        v_flex()
            .flex_1()
            .min_h_0()
            .child(toolbar)
            .child(v_flex().flex_1().min_h_0().child(body))
            .into_any_element()
    }

    pub(super) fn set_active_tab(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        if self.active_tab != path {
            self.active_tab = path;
            cx.notify();
        }
    }

    fn visible_rows(&self) -> Vec<TreeRow> {
        self.tree.visible_rows(&self.filter_query, self.show_hidden)
    }

    fn find_entry(&self, path: &str) -> Option<TreeEntry> {
        self.tree
            .children
            .values()
            .flat_map(|entries| entries.iter())
            .find(|entry| entry.path == path)
            .cloned()
    }

    fn creation_directory(&self) -> String {
        let Some(selected) = self.tree.selected.as_deref() else {
            return String::new();
        };
        match self.find_entry(selected) {
            Some(entry) if entry.is_directory => entry.path,
            Some(_) => directory_of(selected, false),
            None => String::new(),
        }
    }

    fn activate_row(&mut self, path: &str, cx: &mut Context<Self>) {
        if let Some(row) = self.visible_rows().into_iter().find(|row| row.path == path) {
            self.activate_row_data(row, cx);
        }
    }

    fn activate_row_data(&mut self, row: TreeRow, cx: &mut Context<Self>) {
        self.tree.selected = Some(row.path.clone());
        if row.is_directory {
            if row.expanded {
                self.tree.expanded.remove(&row.path);
            } else {
                self.tree.expanded.insert(row.path.clone());
                self.ensure_directory_loaded(&row.path, false, cx);
            }
        } else if let Ok(path) = app::WorkspacePath::parse(&row.path) {
            cx.emit(FileTreeEvent::OpenFile(path));
        }
        cx.notify();
    }

    fn handle_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "up" => self.move_selection(-1, cx),
            "down" => self.move_selection(1, cx),
            "right" => self.expand_selected(cx),
            "left" => self.collapse_selected(cx),
            "enter" => self.open_selected(cx),
            _ => {}
        }
    }

    fn move_selection(&mut self, step: isize, cx: &mut Context<Self>) {
        let rows = self.visible_rows();
        let Some(last) = rows.len().checked_sub(1) else {
            return;
        };
        let current = self
            .tree
            .selected
            .as_ref()
            .and_then(|selected| rows.iter().position(|row| &row.path == selected));
        let index = match current {
            Some(index) if step < 0 => index.saturating_sub(1),
            Some(index) => (index + 1).min(last),
            None => 0,
        };
        let Some(row) = rows.get(index) else {
            return;
        };
        self.tree.selected = Some(row.path.clone());
        self.scroll.scroll_to_item(
            index,
            if step < 0 {
                ScrollStrategy::Top
            } else {
                ScrollStrategy::Bottom
            },
        );
        cx.notify();
    }

    fn selected_row(&self) -> Option<TreeRow> {
        let selected = self.tree.selected.as_deref()?;
        self.visible_rows()
            .into_iter()
            .find(|row| row.path == selected)
    }

    fn expand_selected(&mut self, cx: &mut Context<Self>) {
        let Some(row) = self.selected_row() else {
            return;
        };
        if row.is_directory && !row.expanded {
            self.tree.expanded.insert(row.path.clone());
            self.ensure_directory_loaded(&row.path, false, cx);
            cx.notify();
        }
    }

    fn collapse_selected(&mut self, cx: &mut Context<Self>) {
        let Some(row) = self.selected_row() else {
            return;
        };
        if row.is_directory && row.expanded {
            self.tree.expanded.remove(&row.path);
            cx.notify();
            return;
        }
        let parent = directory_of(&row.path, false);
        if parent.is_empty() {
            return;
        }
        let rows = self.visible_rows();
        if let Some(index) = rows.iter().position(|candidate| candidate.path == parent) {
            self.scroll.scroll_to_item(index, ScrollStrategy::Top);
        }
        self.tree.selected = Some(parent);
        cx.notify();
    }

    fn open_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(row) = self.selected_row() {
            self.activate_row_data(row, cx);
        }
    }

    fn create_entry(&mut self, directory: &str, is_directory: bool, cx: &mut Context<Self>) {
        let generation = self.project_generation;
        let handle = self.app_state.read(cx).handle().clone();
        let Some(epoch) = self.project_epoch.clone() else {
            return;
        };
        let directory = directory.to_owned();
        let default_name = if is_directory {
            t!("file_tree.default_folder_name").to_string()
        } else {
            t!("file_tree.default_file_name").to_string()
        };
        cx.spawn(async move |this, cx| {
            let result =
                create_unique_entry(&handle, &epoch, &directory, &default_name, is_directory)
                    .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    if panel.project_generation != generation {
                        return;
                    }
                    match result {
                        Ok(path) => {
                            panel.tree.expanded.insert(directory.clone());
                            panel.tree.selected = Some(path);
                            panel.refresh_directory(&directory, cx);
                        }
                        Err(error) => ErrorCenter::report("workspace.file_tree", error, cx),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(crate) fn start_rename(
        &mut self,
        source: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = leaf_name(source);
        let stem_len = split_extension(name).0.len();
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx).default_value(name);
            state.set_selected_range(0..stem_len, cx);
            state
        });
        let title = t!("file_tree.rename.title", name = name).into_owned();
        let panel = cx.entity();
        let source = source.to_owned();
        let focus_input = input.clone();
        let subscription = cx.subscribe_in(&input, window, |_, _, event, window, _| {
            if let InputEvent::Change = event {
                window.refresh();
            }
        });
        window.open_app_dialog(cx, move |window, cx| {
            let _subscription = &subscription;
            let state = input.read(cx);
            let focused = state.focus_handle(cx).is_focused(window);
            let valid = valid_rename(&source, &state.value());
            let input = input.clone();
            let panel = panel.clone();
            let source = source.clone();
            let size = cx.global::<AppTheme>().style.default_size;
            AppDialog::new("file-tree-rename")
                .variant(DialogVariant::Form)
                .size(DialogSize::Small)
                .title(title.clone())
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("doc.action.save"))
                        .primary_disabled(!valid)
                        .primary_disabled_reason(
                            (!valid).then(|| t!("file_tree.rename.invalid").into_owned().into()),
                        ),
                )
                .child(
                    crate::design::Field::new(t!("file_tree.rename.name"))
                        .required()
                        .child(input_style(
                            Input::new(&input).aria_label(t!("file_tree.rename.name").into_owned()),
                            size,
                            true,
                            focused,
                            false,
                            cx,
                        )),
                )
                .on_confirm(move |_, _, cx| {
                    let name = input.read(cx).value().trim().to_owned();
                    if !valid_rename(&source, &name) {
                        return false;
                    }
                    panel.update(cx, |this, cx| this.rename_entry(&source, &name, cx));
                    true
                })
        });
        window.on_next_frame(move |window, cx| {
            focus_input.read(cx).focus_handle(cx).focus(window, cx);
        });
    }

    fn rename_entry(&mut self, source: &str, name: &str, cx: &mut Context<Self>) {
        let target = join_path(&directory_of(source, false), name);
        let (from, to) = match (
            app::WorkspacePath::parse(source),
            app::WorkspacePath::parse(&target),
        ) {
            (Ok(from), Ok(to)) => (from, to),
            (_, Err(error)) => {
                ErrorCenter::report("workspace.file_tree", error.into(), cx);
                return;
            }
            (Err(error), _) => {
                ErrorCenter::report("workspace.file_tree", error.into(), cx);
                return;
            }
        };
        let generation = self.project_generation;
        let handle = self.app_state.read(cx).handle().clone();
        let Some(epoch) = self.project_epoch.clone() else {
            return;
        };
        let source = source.to_owned();
        let event_source = source.clone();
        let event_target = target.clone();
        cx.spawn(async move |this, cx| {
            let result = handle
                .rename_project_entry_for_epoch(epoch, &from, &to)
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    if panel.project_generation != generation {
                        return;
                    }
                    match result {
                        Ok(()) => {
                            panel.rekey_paths(&source, &target);
                            panel.refresh(false, cx);
                            cx.emit(FileTreeEvent::PathsRekeyed {
                                from: event_source,
                                to: event_target,
                            });
                        }
                        Err(error) => ErrorCenter::report("workspace.file_tree", error, cx),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn rekey_paths(&mut self, from: &str, to: &str) {
        self.tree.expanded = self
            .tree
            .expanded
            .iter()
            .map(|path| replace_path_prefix(path, from, to))
            .collect();
        if let Some(selected) = self.tree.selected.as_deref() {
            self.tree.selected = Some(replace_path_prefix(selected, from, to));
        }
        self.tree.prune_directory(from);
    }

    pub(crate) fn confirm_delete(
        &mut self,
        path: &str,
        is_directory: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = leaf_name(path).to_owned();
        let panel = cx.entity();
        let target = path.to_owned();
        window.open_app_dialog(cx, move |_, cx| {
            let panel = panel.clone();
            let target = target.clone();
            let title = t!("file_tree.delete.title", name = name.clone()).into_owned();
            AppDialog::new("file-tree-delete")
                .variant(DialogVariant::Destructive)
                .size(DialogSize::Small)
                .title(title)
                .subtitle(if is_directory {
                    t!("file_tree.delete.folder_body")
                } else {
                    t!("file_tree.delete.body")
                })
                .child(
                    typography(
                        div().w_full().whitespace_normal(),
                        TypographyRole::Code,
                        Size::Small,
                        cx,
                    )
                    .child(target.clone()),
                )
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(if is_directory {
                            t!("file_tree.delete.folder_confirm")
                        } else {
                            t!("file_tree.delete.confirm")
                        }),
                )
                .on_confirm(move |_, _, cx| {
                    panel.update(cx, |this, cx| {
                        this.delete_entry(&target, is_directory, cx);
                    });
                    true
                })
        });
    }

    fn delete_entry(&mut self, path: &str, is_directory: bool, cx: &mut Context<Self>) {
        let target = match app::WorkspacePath::parse(path) {
            Ok(target) => target,
            Err(error) => {
                ErrorCenter::report("workspace.file_tree", error.into(), cx);
                return;
            }
        };
        let generation = self.project_generation;
        let handle = self.app_state.read(cx).handle().clone();
        let Some(epoch) = self.project_epoch.clone() else {
            return;
        };
        let path = path.to_owned();
        cx.spawn(async move |this, cx| {
            let result = handle
                .delete_project_entry_for_epoch(epoch, &target, is_directory)
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    if panel.project_generation != generation {
                        return;
                    }
                    match result {
                        Ok(()) => {
                            panel.tree.prune_directory(&path);
                            panel.refresh_directory(&directory_of(&path, false), cx);
                        }
                        Err(error) => ErrorCenter::report("workspace.file_tree", error, cx),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn reveal_entry(&mut self, path: &str, cx: &mut Context<Self>) {
        let target = match app::WorkspacePath::parse(path) {
            Ok(target) => target,
            Err(error) => {
                ErrorCenter::report("workspace.file_tree", error.into(), cx);
                return;
            }
        };
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |_, cx| {
            if let Err(error) = handle.reveal_project_entry(&target).await {
                cx.update(|cx| ErrorCenter::report("workspace.file_tree", error, cx));
            }
        })
        .detach();
    }

    fn files_tab(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let rows = Rc::new(self.visible_rows());
        let row_count = rows.len();
        let selected = self
            .tree
            .selected
            .as_ref()
            .or(self.active_tab.as_ref())
            .cloned();
        let scroll = self.scroll.clone();
        let panel = cx.entity();
        let semantic_labels = Rc::new(self.semantic_labels.clone());
        let region_focused = self.focus_handle.contains_focused(window, cx);
        let empty_message = match file_tree_empty_state(
            &self.filter_query,
            self.tree.root_loaded(),
            self.tree.root_loading(),
        ) {
            FileTreeEmptyState::Loading => t!("file_tree.filter.loading").to_string(),
            FileTreeEmptyState::EmptyProject => t!("file_tree.filter.empty_project").to_string(),
            FileTreeEmptyState::NoMatches => t!("file_tree.filter.empty").to_string(),
        };
        let refreshing = self.refresh_feedback_visible(cx.background_executor().now());
        let new_file_directory = self.creation_directory();
        let new_folder_directory = new_file_directory.clone();
        let new_file_label = t!("file_tree.action.new_file");
        let new_folder_label = t!("file_tree.action.new_folder");
        let refresh_label = if refreshing {
            t!("file_tree.action.refreshing")
        } else {
            t!("file_tree.action.refresh")
        };
        let theme = cx.global::<AppTheme>().clone();
        v_flex()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(SearchField::new(&self.filter).with_size(Size::XSmall)),
                    )
                    .child(
                        icon_button(
                            "file-tree-new-file",
                            concept(Concept::NewFile),
                            new_file_label,
                            true,
                            cx,
                        )
                        .xsmall()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.create_entry(&new_file_directory, false, cx);
                        })),
                    )
                    .child(
                        icon_button(
                            "file-tree-new-folder",
                            concept(Concept::NewFolder),
                            new_folder_label,
                            true,
                            cx,
                        )
                        .xsmall()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.create_entry(&new_folder_directory, true, cx);
                        })),
                    )
                    .child(
                        icon_button(
                            "file-tree-refresh",
                            concept(Concept::Retry),
                            refresh_label,
                            !refreshing,
                            cx,
                        )
                        .xsmall()
                        .loading(refreshing)
                        .on_click(cx.listener(|this, _, _, cx| this.refresh(false, cx))),
                    )
                    .child(
                        icon_button(
                            "file-tree-show-hidden",
                            concept(Concept::ShowHidden),
                            t!("file_tree.action.show_hidden").into_owned(),
                            true,
                            cx,
                        )
                        .xsmall()
                        .selected(self.show_hidden)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_hidden = !this.show_hidden;
                            cx.notify();
                        })),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .track_focus(&self.focus_handle)
                    .id("file-tree")
                    .on_action(cx.listener(|this, _: &RenameEntry, window, cx| {
                        if let Some(row) = this.selected_row() {
                            this.start_rename(&row.path, window, cx);
                        }
                    }))
                    .on_action(cx.listener(|this, _: &DeleteEntry, window, cx| {
                        if let Some(row) = this.selected_row() {
                            this.confirm_delete(&row.path, row.is_directory, window, cx);
                        }
                    }))
                    .on_key_down(cx.listener(|this, event, _window, cx| {
                        this.handle_key(event, cx);
                    }))
                    .when(row_count == 0, |state| {
                        state.size_full().items_center().justify_center().child(
                            typography(
                                Label::new(empty_message),
                                TypographyRole::Caption,
                                theme.style.default_size,
                                cx,
                            )
                            .text_color(theme.colors.text.muted),
                        )
                    })
                    .when(row_count > 0, |state| {
                        state.child(
                            uniform_list("file-tree-rows", row_count, move |range, window, cx| {
                                range
                                    .filter_map(|index| {
                                        rows.get(index).map(|row| {
                                            file_row(
                                                row,
                                                selected.as_deref(),
                                                region_focused,
                                                panel.clone(),
                                                semantic_labels.get(&row.path),
                                                window,
                                                cx,
                                            )
                                        })
                                    })
                                    .collect::<Vec<AnyElement>>()
                            })
                            .track_scroll(&scroll)
                            .flex_1()
                            .min_h_0(),
                        )
                    }),
            )
            .into_any_element()
    }
}

impl gpui_kit::EventEmitter<FileTreeEvent> for LeftSidebarPanel {}

impl Render for LeftSidebarPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = [
            (LeftTab::Files, "file_tree.tab.files"),
            (LeftTab::Outline, "file_tree.tab.outline"),
            (LeftTab::Assets, "file_tree.tab.assets"),
            (LeftTab::Skills, "file_tree.tab.skills"),
            (LeftTab::Templates, "file_tree.tab.templates"),
            (LeftTab::Library, "file_tree.tab.library"),
        ];
        let content = match self.tab {
            LeftTab::Files => self.files_tab(window, cx),
            LeftTab::Outline => {
                let theme = cx.global::<AppTheme>();
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .gap_2()
                    .child(sidebar_section_heading(
                        t!("file_tree.outline.title"),
                        true,
                        cx,
                    ))
                    .child(
                        typography(
                            Label::new(t!("file_tree.outline.empty")),
                            TypographyRole::Caption,
                            theme.style.default_size,
                            cx,
                        )
                        .text_color(theme.colors.text.muted),
                    )
                    .into_any_element()
            }
            LeftTab::Assets => v_flex()
                .flex_1()
                .w_full()
                .min_h_0()
                .p(cx.global::<AppTheme>().style.space.panel_padding)
                .child(
                    EmptyState::new(
                        "file-tree-assets-empty",
                        Icon::new(concept(Concept::AssetLibrary)),
                        t!("file_tree.assets.empty"),
                    )
                    .variant(EmptyStateVariant::Inline),
                )
                .into_any_element(),
            LeftTab::Library => self.library.clone().cached(full_size()).into_any_element(),
            LeftTab::Templates => self.templates_tab(cx),
            LeftTab::Skills => {
                let theme = cx.global::<AppTheme>().clone();
                let size = control_size(cx);
                let mut rows = Vec::new();
                for skill in &self.skills {
                    if skill.name.starts_with("protocol/") {
                        continue;
                    }
                    let name = skill.name.clone();
                    let builtin = skill.location.starts_with("builtin://");
                    let label: SharedString = if builtin {
                        builtin_skill_name(&name, &skill.display_name).into()
                    } else {
                        skill.display_name.clone().into()
                    };
                    let description: SharedString = if builtin {
                        builtin_skill_description(&name, &skill.description).into()
                    } else {
                        skill.description.clone().into()
                    };
                    let row = Row::new(SharedString::from(format!("skill-{name}")))
                        .with_size(size)
                        .multiline()
                        .label(label.clone())
                        .hide_label()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(2.))
                                .child(
                                    typography(div().truncate(), TypographyRole::Control, size, cx)
                                        .text_color(theme.colors.text.primary)
                                        .child(label),
                                )
                                .when(!description.is_empty(), |col| {
                                    col.child(
                                        typography(
                                            div().truncate(),
                                            TypographyRole::Caption,
                                            size,
                                            cx,
                                        )
                                        .text_color(theme.colors.text.muted)
                                        .child(description),
                                    )
                                }),
                        )
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(FileTreeEvent::InsertSkill(name.clone()));
                        }));
                    rows.push(row);
                }
                if rows.is_empty() {
                    v_flex()
                        .flex_1()
                        .w_full()
                        .min_h_0()
                        .p(theme.style.space.panel_padding)
                        .child(
                            EmptyState::new(
                                "file-tree-skills-empty",
                                Icon::new(concept(Concept::Generate)),
                                t!("file_tree.tab.skills"),
                            )
                            .variant(EmptyStateVariant::Inline),
                        )
                        .into_any_element()
                } else {
                    ScrollRegion::new("file-tree-skills-scroll")
                        .child(
                            v_flex()
                                .w_full()
                                .gap(theme.style.space.control_gap)
                                .children(rows),
                        )
                        .into_any_element()
                }
            }
        };
        let theme = cx.global::<AppTheme>().clone();
        let index = tabs
            .iter()
            .position(|(tab, _)| *tab == self.tab)
            .unwrap_or_default();
        v_flex()
            .size_full()
            .min_h_0()
            .px(theme.style.space.control_padding_x)
            .pb_2()
            .gap_2()
            .bg(theme.colors.surface.panel)
            .child(
                TabBar::new("file-tree-tabs")
                    .underline()
                    .with_size(Size::XSmall)
                    .menu(true)
                    .selected_index(index)
                    .children(tabs.iter().map(|(_, key)| {
                        tab_style(Tab::new(), Size::XSmall, true, cx).label(t!(*key))
                    }))
                    .on_click(cx.listener(move |this, index: &usize, _, cx| {
                        if let Some((tab, _)) = tabs.get(*index) {
                            this.tab = *tab;
                            cx.emit(FileTreeEvent::TabChanged(tab.key().to_owned()));
                            cx.notify();
                        }
                    })),
            )
            .child(content)
    }
}

fn sidebar_section_heading(title: impl Into<SharedString>, first: bool, cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let top_padding = if first {
        theme.style.space.control_gap
    } else {
        theme.style.space.section_gap
    };
    typography(
        div()
            .w_full()
            .px(theme.style.space.control_padding_x)
            .pt(top_padding)
            .pb(theme.style.space.control_gap),
        TypographyRole::Eyebrow,
        theme.style.default_size,
        cx,
    )
    .text_color(theme.colors.text.muted)
    .child(title.into())
    .into_any_element()
}

fn template_icon(id: &str, kind: app::TemplateKind) -> Concept {
    let prefix = id.split('/').next().unwrap_or_default();
    match prefix {
        "character" => Concept::Personalization,
        "location" | "prop" => Concept::Scene,
        "style" => Concept::Appearance,
        "voice" => Concept::Audio,
        "doc" => Concept::Document,
        "portrait" | "framing" | "lighting" => Concept::Image,
        "sheet" => Concept::Group,
        _ => match kind {
            app::TemplateKind::Drafting => Concept::Document,
            app::TemplateKind::Fragment => Concept::Image,
        },
    }
}

fn template_scope_tag(scope: app::TemplateScope) -> Option<Tag> {
    let label = match scope {
        app::TemplateScope::Builtin => return None,
        app::TemplateScope::Global => t!("file_tree.template.scope.global"),
        app::TemplateScope::Project => t!("file_tree.template.scope.project"),
    };
    Some(
        Tag::new()
            .outline()
            .with_size(Size::XSmall)
            .child(SharedString::from(label.into_owned())),
    )
}

fn chevron_angle(path: &str, expanded: bool, window: &mut Window, cx: &mut App) -> f32 {
    motion::transition(
        (path.to_owned(), "file-tree-chevron"),
        if expanded { FRAC_PI_2 } else { 0. },
        if window.is_window_active() {
            MotionDuration::Normal
        } else {
            MotionDuration::Instant
        },
        MotionEasing::Move,
        MotionChannel::Spatial,
        window,
        cx,
    )
}

fn file_row(
    row: &TreeRow,
    selected: Option<&str>,
    region_focused: bool,
    panel: Entity<LeftSidebarPanel>,
    semantic: Option<&(String, String)>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>().clone();
    let is_selected = selected == Some(row.path.as_str());
    let click_panel = panel.clone();
    let click_path = row.path.clone();
    let menu_panel = panel;
    let menu_path = row.path.clone();
    let menu_is_directory = row.is_directory;
    let chevron = row.is_directory.then(|| {
        Icon::new(concept(Concept::Expand))
            .xsmall()
            .text_color(theme.colors.text.muted)
            .rotate(radians(chevron_angle(&row.path, row.expanded, window, cx)))
    });
    let label = semantic.map_or_else(|| row.name.clone(), |(name, _)| name.clone());
    let semantic_id = semantic.map(|(_, id)| id.clone());
    let content = Row::new(SharedString::from(format!("file-tree-row-{}", row.path)))
        .with_size(Size::Small)
        .depth(row.depth)
        .label(label)
        .leading(
            h_flex()
                .items_center()
                .gap_1()
                .child(
                    h_flex()
                        .w_4()
                        .flex_shrink_0()
                        .justify_center()
                        .children(chevron),
                )
                .child(
                    Icon::new(entry_icon(row))
                        .small()
                        .flex_shrink_0()
                        .text_color(theme.colors.text.muted),
                ),
        )
        .trailing(
            h_flex()
                .max_w(px(88.))
                .min_w_0()
                .when_some(semantic_id, |slot, id| {
                    slot.child(
                        typography(div().truncate(), TypographyRole::Caption, Size::Small, cx)
                            .text_color(theme.colors.text.muted)
                            .child(id),
                    )
                }),
        )
        .selected(is_selected)
        .region_focused(region_focused)
        .on_click(move |_, window, cx| {
            click_panel.update(cx, |this, cx| {
                this.focus_handle.focus(window, cx);
                this.activate_row(&click_path, cx);
            });
        });
    div()
        .id(SharedString::from(format!(
            "file-tree-row-menu-{}",
            row.path
        )))
        .flex_shrink_0()
        .w_full()
        .child(content)
        .context_menu(move |menu, _, cx| {
            let refreshing = menu_panel
                .read(cx)
                .refresh_feedback_visible(cx.background_executor().now());
            menu_panel.update(cx, |panel, cx| {
                panel.tree.selected = Some(menu_path.clone());
                cx.notify();
            });
            file_row_menu(
                menu,
                menu_panel.clone(),
                menu_path.clone(),
                menu_is_directory,
                refreshing,
            )
        })
        .into_any_element()
}

fn file_row_menu(
    menu: PopupMenu,
    panel: Entity<LeftSidebarPanel>,
    path: String,
    is_directory: bool,
    refreshing: bool,
) -> PopupMenu {
    let directory = directory_of(&path, is_directory);
    let new_file = {
        let panel = panel.clone();
        let directory = directory.clone();
        AppMenuItem::new(t!("file_tree.action.new_file"))
            .icon(IconName::FilePlus)
            .on_select(move |_, _, cx| {
                panel.update(cx, |this, cx| this.create_entry(&directory, false, cx));
            })
    };
    let new_folder = {
        let panel = panel.clone();
        let directory = directory.clone();
        AppMenuItem::new(t!("file_tree.action.new_folder"))
            .icon(IconName::FolderPlus)
            .on_select(move |_, _, cx| {
                panel.update(cx, |this, cx| this.create_entry(&directory, true, cx));
            })
    };
    let rename = {
        let panel = panel.clone();
        let path = path.clone();
        AppMenuItem::new(t!("file_tree.action.rename"))
            .icon(IconName::SquarePen)
            .action(Box::new(RenameEntry))
            .on_select(move |_, window, cx| {
                panel.update(cx, |this, cx| this.start_rename(&path, window, cx));
            })
    };
    let delete = {
        let panel = panel.clone();
        let path = path.clone();
        AppMenuItem::new(t!("file_tree.action.delete"))
            .concept(Concept::Delete)
            .danger()
            .action(Box::new(DeleteEntry))
            .on_select(move |_, window, cx| {
                panel.update(cx, |this, cx| {
                    this.confirm_delete(&path, is_directory, window, cx);
                });
            })
    };
    let reveal = {
        let panel = panel.clone();
        AppMenuItem::new(t!("file_tree.action.reveal"))
            .concept(Concept::Reveal)
            .on_select(move |_, _, cx| {
                panel.update(cx, |this, cx| this.reveal_entry(&path, cx));
            })
    };
    let refresh = {
        let panel = panel.clone();
        AppMenuItem::new(t!("file_tree.action.refresh"))
            .concept(Concept::Retry)
            .disabled(refreshing)
            .on_select(move |_, _, cx| {
                panel.update(cx, |this, cx| this.refresh(false, cx));
            })
    };
    AppMenu::new()
        .item(new_file)
        .item(new_folder)
        .separator()
        .item(rename)
        .item(delete)
        .separator()
        .item(reveal)
        .item(refresh)
        .build(menu)
}

fn entry_icon(row: &TreeRow) -> IconName {
    if row.is_directory {
        concept(if row.expanded {
            Concept::FolderOpen
        } else {
            Concept::Folder
        })
    } else {
        file_icon(&row.path, row.is_canvas)
    }
}

pub(crate) fn file_icon(path: &str, is_canvas: bool) -> IconName {
    if is_canvas {
        concept(Concept::Canvas)
    } else {
        crate::design::icons::asset_type(crate::workspace::creative_studio::media_asset_type(path))
            .0
    }
}

fn collect_rows(
    cache: &HashMap<String, Vec<TreeEntry>>,
    parent: &str,
    depth: usize,
    expanded: &HashSet<String>,
    rows: &mut Vec<TreeRow>,
) {
    let Some(entries) = cache.get(parent) else {
        return;
    };
    for entry in entries {
        let is_expanded = entry.is_directory && expanded.contains(&entry.path);
        rows.push(TreeRow {
            path: entry.path.clone(),
            name: entry.name.clone(),
            depth,
            is_directory: entry.is_directory,
            is_canvas: entry.is_canvas,
            expanded: is_expanded,
        });
        if is_expanded {
            collect_rows(cache, &entry.path, depth + 1, expanded, rows);
        }
    }
}

fn filter_rows(cache: &HashMap<String, Vec<TreeEntry>>, filter: &str) -> Vec<TreeRow> {
    let mut rows = Vec::new();
    for entry in cache.values().flatten() {
        if entry.lowercase_path.contains(filter) {
            rows.push(TreeRow {
                path: entry.path.clone(),
                name: entry.name.clone(),
                depth: entry.path.matches('/').count(),
                is_directory: entry.is_directory,
                is_canvas: entry.is_canvas,
                expanded: false,
            });
        }
    }
    rows.sort_by(|left, right| left.path.cmp(&right.path));
    rows
}

fn flatten_visible_rows(
    cache: &HashMap<String, Vec<TreeEntry>>,
    expanded: &HashSet<String>,
    filter: &str,
) -> Vec<TreeRow> {
    if filter.is_empty() {
        let mut rows = Vec::new();
        collect_rows(cache, "", 0, expanded, &mut rows);
        rows
    } else {
        filter_rows(cache, filter)
    }
}

fn visible_rows(
    cache: &HashMap<String, Vec<TreeEntry>>,
    expanded: &HashSet<String>,
    filter: &str,
    show_hidden: bool,
) -> Vec<TreeRow> {
    let mut rows = flatten_visible_rows(cache, expanded, filter);
    if !show_hidden {
        rows.retain(|row| !is_hidden_path(&row.path));
    }
    rows
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FileTreeEmptyState {
    Loading,
    EmptyProject,
    NoMatches,
}

fn file_tree_empty_state(
    filter: &str,
    root_loaded: bool,
    root_loading: bool,
) -> FileTreeEmptyState {
    if !root_loaded && root_loading {
        return FileTreeEmptyState::Loading;
    }
    if !filter.is_empty() {
        return FileTreeEmptyState::NoMatches;
    }
    FileTreeEmptyState::EmptyProject
}

fn refresh_feedback_active(pending: bool, hold_until: Option<Instant>, now: Instant) -> bool {
    pending || hold_until.is_some_and(|deadline| now < deadline)
}

pub(crate) fn is_hidden_path(path: &str) -> bool {
    path.split('/').any(|segment| segment.starts_with('.'))
}

fn cache_entries(entries: Vec<app::ProjectEntry>) -> Vec<TreeEntry> {
    let mut cached = entries
        .iter()
        .map(|entry| TreeEntry::new(entry.path().as_str(), entry.is_directory()))
        .collect::<Vec<_>>();
    sort_entries(&mut cached);
    cached
}

fn sort_entries(entries: &mut [TreeEntry]) {
    entries.sort_by(|left, right| {
        right
            .is_directory
            .cmp(&left.is_directory)
            .then_with(|| left.extension.cmp(&right.extension))
            .then_with(|| left.lowercase_name.cmp(&right.lowercase_name))
            .then_with(|| left.path.cmp(&right.path))
    });
}

async fn create_unique_entry(
    handle: &app::AppHandle,
    epoch: &app::ProjectEpoch,
    directory: &str,
    default_name: &str,
    is_directory: bool,
) -> Result<String, app::AppError> {
    let parent = app::WorkspacePath::parse(directory)?;
    let entries = handle
        .list_project_entries_for_epoch(epoch.clone(), &parent)
        .await?;
    let existing = entries
        .iter()
        .map(|entry| leaf_name(entry.path().as_str()).to_owned())
        .collect::<Vec<_>>();
    let name = unique_name(default_name, &existing);
    let path = parent.join(&name)?;
    if is_directory {
        handle
            .create_project_directory_for_epoch(epoch.clone(), &path)
            .await?;
    } else {
        handle
            .create_project_file_for_epoch(epoch.clone(), &path)
            .await?;
    }
    Ok(path.as_str().to_owned())
}

fn unique_name(requested: &str, existing: &[String]) -> String {
    let taken = |candidate: &str| {
        existing
            .iter()
            .any(|name| name.to_lowercase() == candidate.to_lowercase())
    };
    if !taken(requested) {
        return requested.to_owned();
    }
    let (stem, extension) = split_extension(requested);
    let mut counter = 2;
    loop {
        let candidate = format!("{stem} {counter}{extension}");
        if !taken(&candidate) {
            return candidate;
        }
        counter += 1;
    }
}

fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(index) if index > 0 => (&name[..index], &name[index..]),
        _ => (name, ""),
    }
}

fn leaf_name(path: &str) -> &str {
    if path.is_empty() {
        ""
    } else {
        path.rsplit('/').next().unwrap_or(path)
    }
}

fn extension_of(path: &str) -> String {
    let name = leaf_name(path);
    match name.rfind('.') {
        Some(index) if index > 0 => name[index + 1..].to_lowercase(),
        _ => String::new(),
    }
}

pub(crate) fn is_canvas_path(path: &str) -> bool {
    let lowercase = path.to_ascii_lowercase();
    lowercase.starts_with("canvases/") && lowercase.ends_with(".json")
}

fn valid_rename(source: &str, name: &str) -> bool {
    let name = name.trim();
    name != leaf_name(source).trim()
        && app::WorkspacePath::parse(&directory_of(source, false))
            .and_then(|parent| parent.join(name))
            .is_ok()
}

fn directory_of(path: &str, is_directory: bool) -> String {
    if is_directory {
        return path.to_owned();
    }
    match path.rsplit_once('/') {
        Some((parent, _)) => parent.to_owned(),
        None => String::new(),
    }
}

fn join_path(directory: &str, name: &str) -> String {
    if directory.is_empty() {
        name.to_owned()
    } else {
        format!("{directory}/{name}")
    }
}

fn replace_path_prefix(path: &str, from: &str, to: &str) -> String {
    if path == from {
        return to.to_owned();
    }
    match path.strip_prefix(from).filter(|rest| rest.starts_with('/')) {
        Some(rest) => format!("{to}{rest}"),
        None => path.to_owned(),
    }
}

fn is_under(path: &str, ancestor: &str) -> bool {
    ancestor.is_empty()
        || path == ancestor
        || path
            .strip_prefix(ancestor)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn full_size() -> StyleRefinement {
    StyleRefinement::default().size_full()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::{HashMap, HashSet};
    use std::f32::consts::FRAC_PI_2;
    use std::rc::Rc;
    use std::time::Instant;

    use app::test_support::TestAppHarness;
    use app::{CreativeDefaults, NewSemanticProject};
    use gpui_kit::base::v_flex;
    use gpui_kit::component::Root;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
        Styled as _, TestAppContext, Window, div,
    };
    use theme::{AppTheme, ThemePreference, ThemeRegistry};

    use super::{
        DirectoryListing, DirectoryTree, FileTreeEmptyState, LeftSidebarPanel, LoadOutcome,
        REFRESH_FEEDBACK_MINIMUM, TreeEntry, TreeRow, chevron_angle, file_tree_empty_state,
        flatten_visible_rows, is_canvas_path, is_hidden_path, refresh_feedback_active,
        replace_path_prefix, sort_entries, template_icon, template_scope_tag, unique_name,
        visible_rows,
    };
    use crate::design::dialog::AppDialogWindowExt;
    use crate::design::icons::Concept;
    use crate::design::{AppDialog, DialogActions, DialogVariant, SegmentedControl, SegmentedItem};
    use crate::state::{AppState, AppStateEvent};
    use crate::workspace::semantic_library::SemanticLibrary;
    use gpui_kit::component::{Sizable as _, Size};

    fn cache(
        root: Vec<(&str, bool)>,
        folder: Vec<(&str, bool)>,
    ) -> HashMap<String, Vec<TreeEntry>> {
        let mut root = root
            .into_iter()
            .map(|(path, is_directory)| TreeEntry::new(path, is_directory))
            .collect::<Vec<_>>();
        sort_entries(&mut root);
        let mut folder = folder
            .into_iter()
            .map(|(path, is_directory)| TreeEntry::new(path, is_directory))
            .collect::<Vec<_>>();
        sort_entries(&mut folder);
        HashMap::from([(String::new(), root), ("folder".to_owned(), folder)])
    }

    fn listing(entries: &[(&str, bool)]) -> DirectoryListing {
        let mut entries = entries
            .iter()
            .map(|(path, is_directory)| TreeEntry::new(*path, *is_directory))
            .collect::<Vec<_>>();
        sort_entries(&mut entries);
        DirectoryListing::Entries(entries)
    }

    fn row_paths(rows: Vec<TreeRow>) -> Vec<String> {
        rows.into_iter().map(|row| row.path).collect()
    }

    fn start_project() -> (tokio::runtime::Runtime, TestAppHarness, tempfile::TempDir) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let directory = tempfile::tempdir().expect("project directory");
        let request = NewSemanticProject::new(directory.path().to_path_buf(), "File Tree Project")
            .with_creative_defaults(CreativeDefaults::default());
        runtime
            .block_on(harness.handle().create_semantic_project(request))
            .expect("project created");
        (runtime, harness, directory)
    }

    fn file_tree_panel(
        cx: &mut TestAppContext,
        handle: &app::AppHandle,
    ) -> (Entity<LeftSidebarPanel>, Entity<AppState>) {
        let mut state = None;
        let (panel, _window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            state = Some(app_state.clone());
            let library = cx.new(|cx| SemanticLibrary::new(app_state.clone(), window, cx));
            LeftSidebarPanel::new(app_state, library, window, cx)
        });
        (panel, state.expect("app state"))
    }

    #[test]
    fn refresh_keeps_the_old_listing_until_the_new_one_arrives() {
        let mut tree = DirectoryTree::default();
        let token = tree.begin_load("", false).expect("first root load");
        tree.finish_load("", token, listing(&[("old.md", false)]));
        assert_eq!(
            row_paths(tree.visible_rows("", false)),
            vec!["old.md".to_owned()]
        );

        let directories = tree.start_reload(false);
        assert_eq!(directories, vec![String::new()]);
        assert_eq!(
            row_paths(tree.visible_rows("", false)),
            vec!["old.md".to_owned()]
        );

        let token = tree.begin_load("", true).expect("root reload");
        tree.finish_load("", token, listing(&[("new.md", false)]));
        assert_eq!(
            row_paths(tree.visible_rows("", false)),
            vec!["new.md".to_owned()]
        );
    }

    #[test]
    fn reset_results_never_replace_newer_listings() {
        let mut tree = DirectoryTree::default();
        let stale = tree.begin_load("", false).expect("first root load");
        tree.start_reload(true);
        let fresh = tree.begin_load("", true).expect("root reload");
        assert_eq!(
            tree.finish_load("", stale, listing(&[("stale.md", false)])),
            LoadOutcome::Stale
        );
        assert!(tree.loading.contains(""));
        assert!(tree.visible_rows("", false).is_empty());

        tree.finish_load("", fresh, listing(&[("fresh.md", false)]));
        assert!(tree.loading.is_empty());
        assert_eq!(
            row_paths(tree.visible_rows("", false)),
            vec!["fresh.md".to_owned()]
        );
    }

    #[test]
    fn refresh_during_an_in_flight_load_still_ends_with_fresh_entries() {
        let mut tree = DirectoryTree::default();
        let first = tree.begin_load("", false).expect("first root load");
        tree.start_reload(false);
        assert!(
            tree.begin_load("", true).is_none(),
            "the refresh must not cancel the in-flight load"
        );
        assert!(tree.dirty.contains(""));
        assert_eq!(
            tree.finish_load("", first, listing(&[("old.md", false)])),
            LoadOutcome::ReloadRequired
        );
        let second = tree
            .begin_load("", true)
            .expect("the refresh must request the root again");
        tree.finish_load("", second, listing(&[("fresh.md", false)]));
        assert_eq!(
            row_paths(tree.visible_rows("", false)),
            vec!["fresh.md".to_owned()]
        );
        assert!(tree.loading.is_empty());
    }

    #[test]
    fn listing_errors_keep_the_previous_directory_children() {
        let mut tree = DirectoryTree::default();
        let token = tree.begin_load("", false).expect("root load");
        tree.finish_load("", token, listing(&[("kept.md", false)]));
        let token = tree.begin_load("", true).expect("root reload");
        tree.finish_load("", token, DirectoryListing::Failed);
        assert_eq!(
            row_paths(tree.visible_rows("", false)),
            vec!["kept.md".to_owned()]
        );
    }

    #[test]
    fn refresh_prunes_directories_that_no_longer_exist() {
        let mut tree = DirectoryTree::default();
        let token = tree.begin_load("", false).expect("root load");
        tree.finish_load("", token, listing(&[("folder", true), ("keep.md", false)]));
        tree.expanded.insert("folder".to_owned());
        tree.selected = Some("folder/gone.md".to_owned());
        let token = tree.begin_load("folder", false).expect("folder load");
        tree.finish_load("folder", token, listing(&[("folder/gone.md", false)]));

        let directories = tree.start_reload(false);
        assert!(directories.contains(&"folder".to_owned()));
        let token = tree.begin_load("", true).expect("root reload");
        tree.finish_load("", token, listing(&[("keep.md", false)]));
        let token = tree.begin_load("folder", true).expect("folder reload");
        tree.finish_load("folder", token, DirectoryListing::Missing);

        assert!(!tree.expanded.contains("folder"));
        assert!(!tree.children.contains_key("folder"));
        assert_eq!(tree.selected, None);
    }

    #[test]
    fn replacing_a_listing_prunes_cached_children_that_disappeared() {
        let mut tree = DirectoryTree::default();
        let token = tree.begin_load("", false).expect("root load");
        tree.finish_load("", token, listing(&[("gone", true), ("keep", true)]));
        let token = tree.begin_load("gone", false).expect("gone load");
        tree.finish_load("gone", token, listing(&[("gone/file.md", false)]));
        let token = tree.begin_load("gone/nested", false).expect("nested load");
        tree.finish_load(
            "gone/nested",
            token,
            listing(&[("gone/nested/deep.md", false)]),
        );
        let token = tree.begin_load("keep", false).expect("keep load");
        tree.finish_load("keep", token, listing(&[("keep/file.md", false)]));
        tree.expanded.insert("gone".to_owned());
        tree.expanded.insert("gone/nested".to_owned());
        tree.selected = Some("gone/nested/deep.md".to_owned());

        let token = tree.begin_load("", true).expect("root reload");
        tree.finish_load("", token, listing(&[("keep", true)]));

        assert!(!tree.children.contains_key("gone"));
        assert!(!tree.children.contains_key("gone/nested"));
        assert!(tree.children.contains_key("keep"));
        assert!(tree.expanded.is_empty());
        assert_eq!(tree.selected, None);
        assert!(tree.visible_rows("deep", false).is_empty());
    }

    #[test]
    fn missing_root_prunes_every_cached_directory_and_selection() {
        let mut tree = DirectoryTree::default();
        let token = tree.begin_load("", false).expect("root load");
        tree.finish_load("", token, listing(&[("folder", true), ("keep.md", false)]));
        tree.expanded.insert("folder".to_owned());
        let token = tree.begin_load("folder", false).expect("folder load");
        tree.finish_load("folder", token, listing(&[("folder/file.md", false)]));
        tree.selected = Some("folder/file.md".to_owned());

        let token = tree.begin_load("", true).expect("root reload");
        assert_eq!(
            tree.finish_load("", token, DirectoryListing::Missing),
            LoadOutcome::Applied
        );

        assert!(tree.children.is_empty());
        assert!(tree.expanded.is_empty());
        assert_eq!(tree.selected, None);
        assert!(tree.visible_rows("file", false).is_empty());
    }

    #[test]
    fn refreshing_stays_until_every_directory_load_finishes() {
        let mut tree = DirectoryTree::default();
        assert!(tree.loading.is_empty());
        tree.start_reload(false);
        let root = tree.begin_load("", true).expect("root reload");
        let folder = tree.begin_load("folder", true).expect("folder reload");
        assert!(!tree.loading.is_empty());
        tree.finish_load("", root, DirectoryListing::Failed);
        assert!(!tree.loading.is_empty());
        tree.finish_load("folder", folder, listing(&[]));
        assert!(tree.loading.is_empty());
    }

    #[test]
    fn burst_of_external_changes_for_one_directory_queues_one_reload() {
        let mut tree = DirectoryTree::default();
        let token = tree.begin_load("", false).expect("root load");
        tree.finish_load("", token, listing(&[("a.md", false), ("b.md", false)]));

        assert!(tree.queue_external_change("a.md"));
        assert!(!tree.queue_external_change("b.md"));
        assert_eq!(tree.pending_reloads.len(), 1);

        let directories = tree.take_pending_reloads();
        assert_eq!(directories, vec![String::new()]);
        let next_token = tree.next_token;
        for directory in &directories {
            assert!(tree.begin_load(directory, true).is_some());
        }
        assert_eq!(tree.next_token, next_token + 1);
        assert!(tree.loading.contains(""));
        assert!(tree.take_pending_reloads().is_empty());
    }

    #[test]
    fn external_change_during_a_manual_refresh_keeps_the_in_flight_load() {
        let mut tree = DirectoryTree::default();
        let token = tree.begin_load("", false).expect("root load");
        tree.finish_load("", token, listing(&[("a.md", false)]));

        let manual = tree.begin_load("", true).expect("manual reload");
        assert!(tree.queue_external_change("a.md"));
        for directory in tree.take_pending_reloads() {
            assert!(tree.begin_load(&directory, true).is_none());
        }
        assert_eq!(tree.tokens.get(""), Some(&manual));
        assert!(tree.dirty.contains(""));
        assert_eq!(
            tree.finish_load("", manual, listing(&[("fresh.md", false)])),
            LoadOutcome::ReloadRequired
        );
        assert_eq!(
            row_paths(tree.visible_rows("", false)),
            vec!["fresh.md".to_owned()]
        );
        let reload = tree.begin_load("", true).expect("dirty root reload");
        tree.finish_load("", reload, listing(&[("fresh.md", false)]));
        assert!(tree.loading.is_empty());
    }

    #[test]
    fn external_change_under_an_unloaded_directory_triggers_no_load() {
        let mut tree = DirectoryTree::default();
        let token = tree.begin_load("", false).expect("root load");
        tree.finish_load("", token, listing(&[("docs", true)]));
        assert!(!tree.children.contains_key("docs"));

        assert!(!tree.queue_external_change("docs/story.md"));
        assert!(tree.take_pending_reloads().is_empty());
        assert!(tree.loading.is_empty());
    }

    #[gpui_kit::test]
    fn snapshot_replaced_does_not_reload_directories(cx: &mut TestAppContext) {
        let (runtime, harness, _project) = start_project();
        cx.update(install_theme);
        let (panel, app_state) = file_tree_panel(cx, &harness.handle());
        cx.update(|cx| {
            panel.update(cx, |panel, _| {
                panel.tree.reset();
                panel
                    .tree
                    .children
                    .insert(String::new(), vec![TreeEntry::new("a.md", false)]);
                panel.explicit_loads.clear();
                panel.explicit_dirty.clear();
                panel.refresh_hold_until = None;
            });
            app_state.update(cx, |_, cx| cx.emit(AppStateEvent::SnapshotReplaced));
            let tree = &panel.read(cx).tree;
            assert!(tree.loading.is_empty());
            assert!(tree.tokens.is_empty());
            assert_eq!(
                row_paths(panel.read(cx).visible_rows()),
                vec!["a.md".to_owned()]
            );
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[test]
    fn refresh_feedback_outlives_fast_loads_until_the_minimum_hold() {
        let now = Instant::now();
        let deadline = now + REFRESH_FEEDBACK_MINIMUM;
        assert!(refresh_feedback_active(false, Some(deadline), now));
        assert!(!refresh_feedback_active(false, Some(deadline), deadline));
        assert!(refresh_feedback_active(true, Some(deadline), deadline));
    }

    #[test]
    fn empty_state_distinguishes_loading_empty_project_and_no_matches() {
        assert_eq!(
            file_tree_empty_state("", false, true),
            FileTreeEmptyState::Loading
        );
        assert_eq!(
            file_tree_empty_state("query", false, true),
            FileTreeEmptyState::Loading
        );
        assert_eq!(
            file_tree_empty_state("", true, false),
            FileTreeEmptyState::EmptyProject
        );
        assert_eq!(
            file_tree_empty_state("", false, false),
            FileTreeEmptyState::EmptyProject
        );
        assert_eq!(
            file_tree_empty_state("query", true, false),
            FileTreeEmptyState::NoMatches
        );
        assert_eq!(
            file_tree_empty_state("query", true, true),
            FileTreeEmptyState::NoMatches
        );
    }

    #[test]
    fn media_and_binary_files_are_distinct_from_text_documents()
    -> Result<(), Box<dyn std::error::Error>> {
        for (name, icon) in [
            ("cover.PNG", Concept::Image),
            ("clip.mp4", Concept::Video),
            ("music.wav", Concept::Audio),
            ("notes.md", Concept::Document),
            ("canvases/main.json", Concept::Canvas),
        ] {
            assert_eq!(
                super::file_icon(name, is_canvas_path(name)),
                super::concept(icon)
            );
        }
        assert!(app::is_binary_extension(&app::WorkspacePath::parse(
            "book.PDF"
        )?));
        assert!(!app::is_binary_extension(&app::WorkspacePath::parse(
            "notes.json"
        )?));
        Ok(())
    }

    #[test]
    fn only_indexed_canvases_open_as_canvas_documents() {
        assert!(is_canvas_path("canvases/main.json"));
        assert!(is_canvas_path("canvases/story/act-one.json"));
        assert!(!is_canvas_path("data/notes.json"));
        assert!(!is_canvas_path("canvases/main.md"));
        assert!(!is_canvas_path("main.json"));
        let entries = [
            TreeEntry::new("canvases/main.json", false),
            TreeEntry::new("data/notes.json", false),
            TreeEntry::new("canvases", true),
        ];
        assert!(entries[0].is_canvas);
        assert!(!entries[1].is_canvas);
        assert!(!entries[2].is_canvas);
    }

    #[test]
    fn flatten_respects_expansion_and_sort_order() {
        let cache = cache(
            vec![("b.txt", false), ("a.md", false), ("folder", true)],
            vec![
                ("folder/nested", true),
                ("folder/b.md", false),
                ("folder/a.md", false),
            ],
        );

        let rows = flatten_visible_rows(&cache, &HashSet::new(), "");
        assert_eq!(
            rows.iter()
                .map(|row| (row.path.as_str(), row.depth))
                .collect::<Vec<_>>(),
            vec![("folder", 0), ("a.md", 0), ("b.txt", 0)]
        );

        let expanded = HashSet::from(["folder".to_owned()]);
        let rows = flatten_visible_rows(&cache, &expanded, "");
        assert_eq!(
            rows.iter()
                .map(|row| (row.path.as_str(), row.depth))
                .collect::<Vec<_>>(),
            vec![
                ("folder", 0),
                ("folder/nested", 1),
                ("folder/a.md", 1),
                ("folder/b.md", 1),
                ("a.md", 0),
                ("b.txt", 0),
            ]
        );

        let nested_only = HashSet::from(["folder/nested".to_owned()]);
        let rows = flatten_visible_rows(&cache, &nested_only, "");
        assert_eq!(
            rows.iter().map(|row| row.path.as_str()).collect::<Vec<_>>(),
            vec!["folder", "a.md", "b.txt"]
        );
    }

    #[test]
    fn hidden_paths_are_dot_segments() {
        assert!(is_hidden_path("a/.git"));
        assert!(is_hidden_path(".agent"));
        assert!(is_hidden_path("docs/.draft"));
        assert!(!is_hidden_path("openflow.toml"));
        assert!(!is_hidden_path("a/b"));
    }

    #[test]
    fn visible_rows_hide_dot_entries_unless_enabled() {
        let mut cache = cache(
            vec![
                (".git", true),
                (".openflow", true),
                (".agent", true),
                (".gitignore", false),
                ("canvases", true),
                ("docs", true),
                ("openflow.toml", false),
            ],
            vec![],
        );
        cache.insert(
            ".git".to_owned(),
            vec![TreeEntry::new(".git/config", false)],
        );
        let expanded = HashSet::from([".git".to_owned()]);

        let hidden_off = visible_rows(&cache, &expanded, "", false);
        assert_eq!(
            hidden_off
                .iter()
                .map(|row| row.path.as_str())
                .collect::<Vec<_>>(),
            vec!["canvases", "docs", "openflow.toml"]
        );

        let hidden_on = visible_rows(&cache, &expanded, "", true);
        assert_eq!(
            hidden_on
                .iter()
                .map(|row| row.path.as_str())
                .collect::<Vec<_>>(),
            vec![
                ".agent",
                ".git",
                ".git/config",
                ".openflow",
                "canvases",
                "docs",
                ".gitignore",
                "openflow.toml",
            ]
        );

        assert!(visible_rows(&cache, &expanded, "git", false).is_empty());
        assert_eq!(
            visible_rows(&cache, &expanded, "git", true)
                .iter()
                .map(|row| row.path.as_str())
                .collect::<Vec<_>>(),
            vec![".git", ".git/config", ".gitignore"]
        );
    }

    #[test]
    fn hidden_only_projects_have_no_visible_rows() {
        let cache = HashMap::from([(
            String::new(),
            vec![
                TreeEntry::new(".git", true),
                TreeEntry::new(".gitignore", false),
            ],
        )]);
        assert!(visible_rows(&cache, &HashSet::new(), "", false).is_empty());
        assert_eq!(visible_rows(&cache, &HashSet::new(), "", true).len(), 2);
    }

    #[test]
    fn filter_uses_only_cached_entries() {
        let cache = cache(
            vec![("src", true), ("notes.md", false), ("scene.json", false)],
            vec![],
        );

        let rows = flatten_visible_rows(&cache, &HashSet::new(), "src/main");
        assert!(rows.is_empty());

        let rows = flatten_visible_rows(&cache, &HashSet::new(), "notes");
        assert_eq!(
            rows.iter().map(|row| row.path.as_str()).collect::<Vec<_>>(),
            vec!["notes.md"]
        );

        let rows = flatten_visible_rows(&cache, &HashSet::new(), "scene");
        assert_eq!(rows.len(), 1);
        assert!(rows.first().is_some_and(|row| !row.is_canvas));
    }

    #[test]
    fn unique_name_appends_counter_before_extension() {
        assert_eq!(unique_name("Document.md", &[]), "Document.md");
        assert_eq!(
            unique_name("Document.md", &["Document.md".to_owned()]),
            "Document 2.md"
        );
        assert_eq!(
            unique_name(
                "Document.md",
                &["Document.md".to_owned(), "Document 2.md".to_owned()]
            ),
            "Document 3.md"
        );
        assert_eq!(
            unique_name("New folder", &["new folder".to_owned()]),
            "New folder 2"
        );
        assert_eq!(
            unique_name(".gitignore", &[".gitignore".to_owned()]),
            ".gitignore 2"
        );
    }

    #[test]
    fn rename_requires_a_changed_single_name() {
        for name in [
            "", " ", " old.md ", ".", "..", "con.txt", "a?", "a/b", "a\\b", "a\nb",
        ] {
            assert!(!super::valid_rename("docs/old.md", name));
        }
        assert!(super::valid_rename("docs/old.md", "新名称.md"));
    }

    #[test]
    fn rename_rekeys_paths_under_the_old_name() {
        assert_eq!(replace_path_prefix("docs", "docs", "notes"), "notes");
        assert_eq!(
            replace_path_prefix("docs/a.md", "docs", "notes"),
            "notes/a.md"
        );
        assert_eq!(
            replace_path_prefix("docs/b/a.md", "docs", "notes"),
            "notes/b/a.md"
        );
        assert_eq!(
            replace_path_prefix("docs2/a.md", "docs", "notes"),
            "docs2/a.md"
        );
        assert_eq!(
            replace_path_prefix("other/a.md", "docs", "notes"),
            "other/a.md"
        );
    }

    #[test]
    fn template_icons_follow_the_template_family() {
        assert_eq!(
            template_icon("character/profile", app::TemplateKind::Drafting),
            Concept::Personalization
        );
        assert_eq!(
            template_icon("location/scene-design", app::TemplateKind::Drafting),
            Concept::Scene
        );
        assert_eq!(
            template_icon("prop/design", app::TemplateKind::Drafting),
            Concept::Scene
        );
        assert_eq!(
            template_icon("style/art-direction", app::TemplateKind::Drafting),
            Concept::Appearance
        );
        assert_eq!(
            template_icon("voice/profile", app::TemplateKind::Drafting),
            Concept::Audio
        );
        assert_eq!(
            template_icon("doc/script-scene", app::TemplateKind::Drafting),
            Concept::Document
        );
        assert_eq!(
            template_icon("portrait/front-closeup", app::TemplateKind::Fragment),
            Concept::Image
        );
        assert_eq!(
            template_icon("framing/location-establishing", app::TemplateKind::Fragment),
            Concept::Image
        );
        assert_eq!(
            template_icon("lighting/studio-neutral", app::TemplateKind::Fragment),
            Concept::Image
        );
        assert_eq!(
            template_icon("sheet/prop-2x2", app::TemplateKind::Fragment),
            Concept::Group
        );
        assert_eq!(
            template_icon("custom/draft", app::TemplateKind::Drafting),
            Concept::Document
        );
        assert_eq!(
            template_icon("custom/fragment", app::TemplateKind::Fragment),
            Concept::Image
        );
    }

    #[test]
    fn only_non_default_template_scopes_show_a_source_tag() {
        assert!(template_scope_tag(app::TemplateScope::Builtin).is_none());
        assert!(template_scope_tag(app::TemplateScope::Global).is_some());
        assert!(template_scope_tag(app::TemplateScope::Project).is_some());
    }

    struct TemplateFilterHost {
        selected: Rc<Cell<Option<app::TemplateKind>>>,
    }

    impl Render for TemplateFilterHost {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let selected = self.selected.clone();
            v_flex().size_full().child(
                SegmentedControl::new("file-tree-template-kind", self.selected.get())
                    .with_size(Size::XSmall)
                    .full_width(true)
                    .item(SegmentedItem::text(None, "All").id("template-filter-all"))
                    .item(
                        SegmentedItem::text(Some(app::TemplateKind::Drafting), "Drafting")
                            .id("template-filter-drafting"),
                    )
                    .item(
                        SegmentedItem::text(Some(app::TemplateKind::Fragment), "Fragment")
                            .id("template-filter-fragment"),
                    )
                    .on_change(
                        cx.listener(move |_, value: &Option<app::TemplateKind>, _, cx| {
                            selected.set(*value);
                            cx.notify();
                        }),
                    ),
            )
        }
    }

    #[gpui_kit::test]
    fn template_kind_segments_update_the_active_filter(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let selected = Rc::new(Cell::new(None));
        let (_, window) = cx.add_window_view(|_, _| TemplateFilterHost {
            selected: selected.clone(),
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("template-filter-drafting", cx);
        });
        assert_eq!(selected.get(), Some(app::TemplateKind::Drafting));
        window.update(|window, cx| {
            window.click("template-filter-fragment", cx);
        });
        assert_eq!(selected.get(), Some(app::TemplateKind::Fragment));
        window.update(|window, cx| {
            window.click("template-filter-all", cx);
        });
        assert_eq!(selected.get(), None);
    }

    struct DialogHost;

    impl Render for DialogHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }

    fn install_theme(cx: &mut App) {
        gpui_kit::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
    }

    struct ChevronFixture {
        expanded: bool,
        angle: Rc<Cell<f32>>,
    }

    impl Render for ChevronFixture {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.angle
                .set(chevron_angle("folder", self.expanded, window, cx));
            div()
        }
    }

    #[gpui_kit::test]
    fn chevron_rotates_on_expand_and_snaps_under_reduced_motion(cx: &mut TestAppContext) {
        let duration = cx.update(|cx| {
            install_theme(cx);
            cx.set_reduce_motion(false);
            cx.global::<AppTheme>().style.motion.normal
        });
        let executor = cx.background_executor.clone();
        let angle = Rc::new(Cell::new(0.));
        let (view, window) = cx.add_window_view(|_, _| ChevronFixture {
            expanded: false,
            angle: angle.clone(),
        });
        window.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
        });
        window.run_until_parked();
        let draw = |expanded, reduced_motion, window: &mut Window, cx: &mut App| {
            cx.set_reduce_motion(reduced_motion);
            view.update(cx, |view, cx| {
                view.expanded = expanded;
                cx.notify();
            });
            window.render_frame(cx);
        };
        assert_eq!(angle.get(), 0.);
        window.update(|window, cx| draw(true, false, window, cx));
        assert_eq!(angle.get(), 0.);
        executor.advance_clock(duration);
        window.update(|window, cx| draw(true, false, window, cx));
        assert_eq!(angle.get(), FRAC_PI_2);
        window.update(|window, cx| draw(false, false, window, cx));
        assert_eq!(angle.get(), FRAC_PI_2);
        executor.advance_clock(duration);
        window.update(|window, cx| draw(false, false, window, cx));
        assert_eq!(angle.get(), 0.);
        window.update(|window, cx| draw(true, true, window, cx));
        assert_eq!(angle.get(), FRAC_PI_2);
        window.update(|window, cx| draw(false, true, window, cx));
        assert_eq!(angle.get(), 0.);
    }

    #[gpui_kit::test]
    fn cancelling_the_delete_dialog_does_not_delete(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) =
            cx.add_window_view(|window, cx| Root::new(cx.new(|_| DialogHost), window, cx));
        let deleted = Rc::new(std::cell::Cell::new(false));
        let confirm_deleted = deleted.clone();
        window.update(|window, cx| {
            window.open_app_dialog(cx, move |_, _| {
                let confirm_deleted = confirm_deleted.clone();
                AppDialog::new("file-tree-delete-test")
                    .variant(DialogVariant::Destructive)
                    .title("Delete file?")
                    .actions(DialogActions::new().cancel("Cancel").primary("Delete file"))
                    .on_confirm(move |_, _, _| {
                        confirm_deleted.set(true);
                        true
                    })
            });
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.press("escape", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
        assert!(!deleted.get());
    }
}
