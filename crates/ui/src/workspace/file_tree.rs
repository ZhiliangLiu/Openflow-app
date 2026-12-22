use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::f32::consts::FRAC_PI_2;
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::base::{Scrollbar, VirtualListScrollHandle, h_flex, v_flex, v_virtual_list};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, Icon, Selectable, Sizable, Size};
use gpui_kit::Size as GeometrySize;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, SharedAppTheme, TypographyRole};

use crate::builtin_names::{
    builtin_skill_description, builtin_skill_name, builtin_template_description,
    builtin_template_name,
};
use crate::design::dialog::AppDialogWindowExt;
use crate::design::icons::{Concept, concept};
use crate::design::scroll_region::contain_vertical_scroll;
use crate::design::toast::Toast;
use crate::design::{
    AppDialog, AppMenu, AppMenuItem, DialogActions, DialogSize, DialogVariant, EmptyState,
    EmptyStateVariant, IconButton, InlineAlert, InputField, Row, SearchField, SegmentedControl,
    SegmentedItem, SelectionBar, StatusTone, TabItem, Tabs, TabsVariant, action_button,
    action_button_sized, scaled, typography,
};
use crate::home::assets::{AssetLibraryView, open_failure_dialog};
use crate::i18n::{localize_count, localize_error};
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
    OpenAssetLibrary,
    PathsRekeyed { from: String, to: String },
}

const DELETE_LIST_LIMIT: usize = 100;
const DELETE_LIST_HEIGHT: Pixels = px(160.);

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
    is_hidden: bool,
}

impl TreeEntry {
    fn new(path: impl Into<String>, is_directory: bool) -> Self {
        let path = path.into();
        let name = leaf_name(&path).to_owned();
        let is_hidden = is_hidden_path(&path);
        Self {
            lowercase_name: name.to_lowercase(),
            extension: extension_of(&path),
            lowercase_path: path.to_lowercase(),
            is_canvas: !is_directory && is_canvas_path(&path),
            is_hidden,
            name,
            path,
            is_directory,
        }
    }
}

#[derive(Clone, Debug, Default)]
struct DirectoryNode {
    entries: Arc<Vec<TreeEntry>>,
    visible_descendants_all: usize,
    visible_descendants_non_hidden: usize,
}

#[derive(Clone, Debug)]
enum TemplateListRow {
    Heading {
        title: SharedString,
        first: bool,
    },
    Entry {
        id: String,
        kind: app::TemplateKind,
        scope: app::TemplateScope,
        display_name: SharedString,
        description: SharedString,
        edit_tooltip: SharedString,
    },
}

#[derive(Clone, Debug)]
struct SkillRowData {
    name: String,
    label: SharedString,
    description: SharedString,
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
    children: HashMap<String, DirectoryNode>,
    path_index: HashMap<String, (String, usize)>,
    loading: HashSet<String>,
    dirty: HashSet<String>,
    tokens: HashMap<String, u64>,
    next_token: u64,
    pending_reloads: HashSet<String>,
    expanded: HashSet<String>,
    selected: Option<String>,
    anchor: Option<String>,
    multiple: BTreeSet<String>,
}

impl DirectoryTree {
    fn reset(&mut self) {
        self.children.clear();
        self.path_index.clear();
        self.loading.clear();
        self.dirty.clear();
        self.tokens.clear();
        self.pending_reloads.clear();
        self.expanded.clear();
        self.select_only(None);
    }

    fn select_only(&mut self, path: Option<String>) {
        self.anchor.clone_from(&path);
        self.selected = path;
        self.multiple.clear();
    }

    fn toggle_selected(&mut self, path: &str) {
        if self.multiple.is_empty() {
            self.multiple.extend(self.selected.take());
        }
        if self.multiple.remove(path) {
            self.selected = self.multiple.last().cloned();
        } else {
            self.multiple.insert(path.to_owned());
            self.selected = Some(path.to_owned());
        }
        self.anchor = Some(path.to_owned());
        self.collapse_single_selection();
    }

    fn retain_selected(&mut self, keep: impl Fn(&str) -> bool) {
        if self.multiple.is_empty() {
            return;
        }
        self.multiple.retain(|path| keep(path));
        if self
            .selected
            .as_ref()
            .is_none_or(|selected| !self.multiple.contains(selected))
        {
            self.selected = self.multiple.last().cloned();
        }
        self.collapse_single_selection();
    }

    fn collapse_single_selection(&mut self) {
        if self.multiple.len() < 2 {
            self.multiple.clear();
        }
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
                if let Some(previous) = self.children.get(directory) {
                    for old_entry in previous.entries.iter() {
                        self.path_index.remove(&old_entry.path);
                    }
                }
                for (index, entry) in entries.iter().enumerate() {
                    self.path_index
                        .insert(entry.path.clone(), (directory.to_owned(), index));
                }
                self.children.insert(
                    directory.to_owned(),
                    DirectoryNode {
                        entries: Arc::new(entries),
                        visible_descendants_all: 0,
                        visible_descendants_non_hidden: 0,
                    },
                );
                self.recompute_counts_from(directory);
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
        self.path_index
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
        self.retain_selected(|path| !is_under(path, directory));
        if !directory.is_empty() {
            let parent = directory_of(directory, false);
            self.recompute_counts_from(&parent);
        }
    }

    fn set_expanded(&mut self, directory: &str, expanded: bool) {
        let changed = if expanded {
            self.expanded.insert(directory.to_owned())
        } else {
            self.expanded.remove(directory)
        };
        if changed {
            let parent = directory_of(directory, false);
            self.recompute_counts_from(&parent);
        }
    }

    fn recompute_counts_from(&mut self, start_directory: &str) {
        let mut current = start_directory.to_owned();
        loop {
            let Some(node) = self.children.get(&current) else {
                if current.is_empty() {
                    break;
                }
                current = directory_of(&current, false);
                continue;
            };
            let mut visible_all = 0usize;
            let mut visible_non_hidden = 0usize;
            for entry in node.entries.iter() {
                visible_all += 1;
                let expanded_child = entry.is_directory && self.expanded.contains(&entry.path);
                let (child_all, child_non_hidden) = if expanded_child {
                    self.children
                        .get(&entry.path)
                        .map(|child| {
                            (
                                child.visible_descendants_all,
                                child.visible_descendants_non_hidden,
                            )
                        })
                        .unwrap_or((0, 0))
                } else {
                    (0, 0)
                };
                visible_all += child_all;
                if !entry.is_hidden {
                    visible_non_hidden += 1 + child_non_hidden;
                }
            }
            if let Some(node_mut) = self.children.get_mut(&current) {
                node_mut.visible_descendants_all = visible_all;
                node_mut.visible_descendants_non_hidden = visible_non_hidden;
            }
            if current.is_empty() {
                break;
            }
            current = directory_of(&current, false);
        }
    }

    fn subtree_count(&self, directory: &str, show_hidden: bool) -> usize {
        self.children
            .get(directory)
            .map(|node| {
                if show_hidden {
                    node.visible_descendants_all
                } else {
                    node.visible_descendants_non_hidden
                }
            })
            .unwrap_or(0)
    }

    fn visible_count(&self, show_hidden: bool) -> usize {
        self.subtree_count("", show_hidden)
    }

    fn find_entry(&self, path: &str) -> Option<&TreeEntry> {
        let (parent, entry_index) = self.path_index.get(path)?;
        self.children.get(parent)?.entries.get(*entry_index)
    }

    fn row_for_path(&self, path: &str, show_hidden: bool) -> Option<TreeRow> {
        let entry = self.find_entry(path)?;
        if !show_hidden && entry.is_hidden {
            return None;
        }
        let mut ancestor = directory_of(path, false);
        let mut depth = 0usize;
        while !ancestor.is_empty() {
            if !self.expanded.contains(&ancestor) {
                return None;
            }
            depth += 1;
            ancestor = directory_of(&ancestor, false);
        }
        Some(TreeRow {
            path: entry.path.clone(),
            name: entry.name.clone(),
            depth,
            is_directory: entry.is_directory,
            is_canvas: entry.is_canvas,
            expanded: entry.is_directory && self.expanded.contains(&entry.path),
        })
    }

    fn row_index_of(&self, path: &str, show_hidden: bool) -> Option<usize> {
        let (parent, entry_index) = self.path_index.get(path)?;
        if !show_hidden && is_hidden_path(path) {
            return None;
        }
        let mut chain: Vec<(&str, usize)> = vec![(parent.as_str(), *entry_index)];
        let mut current_parent = parent.as_str();
        while !current_parent.is_empty() {
            if !self.expanded.contains(current_parent) {
                return None;
            }
            let (grandparent, parent_index) = self.path_index.get(current_parent)?;
            chain.push((grandparent.as_str(), *parent_index));
            current_parent = grandparent.as_str();
        }
        let mut row_index = 0usize;
        for (step_index, (directory, target_index)) in chain.iter().rev().enumerate() {
            let node = self.children.get(*directory)?;
            let preceding = node.entries.get(..*target_index)?;
            for sibling in preceding {
                if !show_hidden && sibling.is_hidden {
                    continue;
                }
                row_index += 1;
                if sibling.is_directory && self.expanded.contains(&sibling.path) {
                    row_index += self.subtree_count(&sibling.path, show_hidden);
                }
            }
            if step_index + 1 < chain.len() {
                row_index += 1;
            }
        }
        Some(row_index)
    }

    fn row_at(&self, index: usize, show_hidden: bool) -> Option<TreeRow> {
        if index >= self.visible_count(show_hidden) {
            return None;
        }
        let mut parent = "";
        let mut depth = 0usize;
        let mut remaining = index;
        loop {
            let node = self.children.get(parent)?;
            let mut descended = false;
            for entry in node.entries.iter() {
                if !show_hidden && entry.is_hidden {
                    continue;
                }
                let expanded = entry.is_directory && self.expanded.contains(&entry.path);
                if remaining == 0 {
                    return Some(TreeRow {
                        path: entry.path.clone(),
                        name: entry.name.clone(),
                        depth,
                        is_directory: entry.is_directory,
                        is_canvas: entry.is_canvas,
                        expanded,
                    });
                }
                remaining -= 1;
                if expanded {
                    let subtree = self.subtree_count(&entry.path, show_hidden);
                    if remaining < subtree {
                        parent = entry.path.as_str();
                        depth += 1;
                        descended = true;
                        break;
                    }
                    remaining -= subtree;
                }
            }
            if !descended {
                return None;
            }
        }
    }

    fn rows_in_range(&self, range: Range<usize>, show_hidden: bool) -> Vec<TreeRow> {
        let total = self.visible_count(show_hidden);
        if range.is_empty() || range.start >= total {
            return Vec::new();
        }
        let clamped_end = range.end.min(total);
        let needed = clamped_end.saturating_sub(range.start);
        struct CursorFrame<'a> {
            entries: &'a [TreeEntry],
            next_index: usize,
            depth: usize,
        }
        let mut stack: Vec<CursorFrame<'_>> = Vec::new();
        let mut parent = "";
        let mut depth = 0usize;
        let mut remaining = range.start;
        while let Some(node) = self.children.get(parent) {
            let entries = node.entries.as_slice();
            let mut descended = false;
            for (index, entry) in entries.iter().enumerate() {
                if !show_hidden && entry.is_hidden {
                    continue;
                }
                if remaining == 0 {
                    stack.push(CursorFrame {
                        entries,
                        next_index: index,
                        depth,
                    });
                    break;
                }
                remaining -= 1;
                if entry.is_directory && self.expanded.contains(&entry.path) {
                    let subtree = self.subtree_count(&entry.path, show_hidden);
                    if remaining < subtree {
                        stack.push(CursorFrame {
                            entries,
                            next_index: index + 1,
                            depth,
                        });
                        parent = entry.path.as_str();
                        depth += 1;
                        descended = true;
                        break;
                    }
                    remaining -= subtree;
                }
            }
            if !descended {
                break;
            }
        }
        let mut rows = Vec::with_capacity(needed);
        while rows.len() < needed {
            let Some(frame) = stack.last_mut() else {
                break;
            };
            if frame.next_index >= frame.entries.len() {
                stack.pop();
                continue;
            }
            let entry = &frame.entries[frame.next_index];
            frame.next_index += 1;
            if !show_hidden && entry.is_hidden {
                continue;
            }
            let row_depth = frame.depth;
            let expanded = entry.is_directory && self.expanded.contains(&entry.path);
            rows.push(TreeRow {
                path: entry.path.clone(),
                name: entry.name.clone(),
                depth: row_depth,
                is_directory: entry.is_directory,
                is_canvas: entry.is_canvas,
                expanded,
            });
            if expanded
                && let Some(child_node) = self.children.get(&entry.path)
                && !child_node.entries.is_empty()
            {
                stack.push(CursorFrame {
                    entries: child_node.entries.as_slice(),
                    next_index: 0,
                    depth: row_depth + 1,
                });
            }
        }
        rows
    }

    fn step_selection(&mut self, step: isize, show_hidden: bool) -> Option<(usize, TreeRow)> {
        let total = self.visible_count(show_hidden);
        let last = total.checked_sub(1)?;
        let current = self
            .selected
            .as_deref()
            .and_then(|selected| self.row_index_of(selected, show_hidden));
        let index = match current {
            Some(index) if step < 0 => index.saturating_sub(1),
            Some(index) => (index + 1).min(last),
            None => 0,
        };
        let row = self.row_at(index, show_hidden)?;
        self.select_only(Some(row.path.clone()));
        Some((index, row))
    }

    fn snapshot_entries(&self) -> Vec<Arc<Vec<TreeEntry>>> {
        self.children
            .values()
            .map(|node| node.entries.clone())
            .collect()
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

    #[cfg(test)]
    fn visible_rows(&self, filter: &str, show_hidden: bool) -> Vec<TreeRow> {
        if filter.is_empty() {
            let total = self.visible_count(show_hidden);
            self.rows_in_range(0..total, show_hidden)
        } else {
            let snapshot = self.snapshot_entries();
            filter_rows_from_snapshot(&snapshot, filter, show_hidden)
        }
    }
}

pub struct LeftSidebarPanel {
    app_state: Entity<AppState>,
    library: Entity<SemanticLibrary>,
    assets: Entity<AssetLibraryView>,
    filter: Entity<InputState>,
    semantic_labels: Arc<HashMap<String, (String, String)>>,
    semantic_version: Option<u64>,
    semantic_project: Option<String>,
    tree: DirectoryTree,
    cached_creation_directory: String,
    active_tab: Option<String>,
    show_hidden: bool,
    filter_query: String,
    filter_task: Option<Task<()>>,
    filter_compute_task: Option<Task<()>>,
    filter_generation: u64,
    filtered_rows: Arc<Vec<TreeRow>>,
    filtered_path_index: HashMap<String, usize>,
    refresh_hold_until: Option<Instant>,
    explicit_loads: HashSet<u64>,
    explicit_dirty: HashSet<String>,
    pending_reveal: Option<String>,
    reload_task: Option<Task<()>>,
    focus_handle: FocusHandle,
    scroll: UniformListScrollHandle,
    skills_scroll: VirtualListScrollHandle,
    templates_scroll: VirtualListScrollHandle,
    previewed_template: Option<String>,
    tab: LeftTab,
    skills: Vec<app::SkillEntry>,
    cached_skill_rows: Arc<Vec<SkillRowData>>,
    templates: Vec<app::TemplateEntry>,
    cached_template_rows: Arc<Vec<TemplateListRow>>,
    templates_loading: bool,
    templates_error: Option<app::AppError>,
    project_generation: u64,
    project_epoch: Option<app::ProjectEpoch>,
    skills_generation: u64,
    templates_generation: u64,
    templates_task: Option<Task<()>>,
    template_filter: Entity<InputState>,
    template_filter_task: Option<Task<()>>,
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
            |this, _, event, _, cx| match event {
                InputEvent::Change => this.schedule_template_filter(cx),
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
                InputEvent::PressEnter { .. } => {}
            },
        );
        let focus_handle = cx.focus_handle().tab_stop(true);
        let focus_in = cx.on_focus(&focus_handle, window, |_, _, cx| cx.notify());
        let focus_out = cx.on_blur(&focus_handle, window, |_, _, cx| cx.notify());
        let assets = cx.new(|cx| AssetLibraryView::new_sidebar(app_state.clone(), window, cx));
        let mut panel = Self {
            app_state: app_state.clone(),
            library,
            assets,
            filter,
            semantic_labels: Arc::new(HashMap::new()),
            semantic_version: None,
            semantic_project: None,
            tree: DirectoryTree::default(),
            cached_creation_directory: String::new(),
            active_tab: None,
            show_hidden: false,
            filter_query: String::new(),
            filter_task: None,
            filter_compute_task: None,
            filter_generation: 0,
            filtered_rows: Arc::new(Vec::new()),
            filtered_path_index: HashMap::new(),
            refresh_hold_until: None,
            explicit_loads: HashSet::new(),
            explicit_dirty: HashSet::new(),
            pending_reveal: None,
            reload_task: None,
            focus_handle,
            scroll: UniformListScrollHandle::new(),
            skills_scroll: VirtualListScrollHandle::new(),
            templates_scroll: VirtualListScrollHandle::new(),
            previewed_template: None,
            tab: LeftTab::Files,
            skills: Vec::new(),
            cached_skill_rows: Arc::new(Vec::new()),
            templates: Vec::new(),
            cached_template_rows: Arc::new(Vec::new()),
            templates_loading: false,
            templates_error: None,
            project_generation: 0,
            project_epoch: app_state.read(cx).handle().project_epoch().ok(),
            skills_generation: 0,
            templates_generation: 0,
            templates_task: None,
            template_filter,
            template_filter_task: None,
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
                | AppStateEvent::PluginActivityChanged { .. }
                | AppStateEvent::PluginNodeStatusChanged { .. }
                | AppStateEvent::UpdateChanged
                | AppStateEvent::SessionOpenRequested
                | AppStateEvent::OpenGenerationNode => {}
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
        let mut labels = HashMap::new();
        if let Some(snapshot) = snapshot {
            for row in snapshot.core().root_symbols() {
                if matches!(
                    row.category(),
                    app::SymbolCategory::Entity
                        | app::SymbolCategory::GenerationNode
                        | app::SymbolCategory::Document
                ) {
                    labels.insert(
                        row.file().to_owned(),
                        (
                            row.display_name().to_owned(),
                            row.root().as_str().to_owned(),
                        ),
                    );
                }
            }
        }
        self.semantic_labels = Arc::new(labels);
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
            self.assets
                .update(cx, |assets, cx| assets.set_active(tab == LeftTab::Assets, cx));
            cx.emit(FileTreeEvent::TabChanged(key.to_owned()));
            cx.notify();
        }
    }

    pub(crate) fn snapshot_assets_ready(&self, cx: &App) -> bool {
        self.tab == LeftTab::Assets && self.assets.read(cx).snapshot_ready(cx)
    }

    pub(crate) fn set_previewed_template(
        &mut self,
        id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.previewed_template != id {
            self.previewed_template = id;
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
            self.assets
                .update(cx, |assets, cx| assets.set_active(false, cx));
            cx.emit(FileTreeEvent::TabChanged("library".to_owned()));
            cx.notify();
        }
    }

    pub(crate) fn select_in_tree(
        &mut self,
        path: &app::WorkspacePath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_tab_key("files", cx);
        let target = path.as_str().to_owned();
        if !self.filter_query.is_empty() && !target.to_lowercase().contains(&self.filter_query) {
            self.clear_filter(window, cx);
        }
        let mut directories = Vec::new();
        let mut directory = directory_of(&target, false);
        while !directory.is_empty() {
            self.tree.set_expanded(&directory, true);
            if !self.tree.children.contains_key(&directory)
                && !self.tree.loading.contains(&directory)
            {
                directories.push(directory.clone());
            }
            directory = directory_of(&directory, false);
        }
        if !self.tree.children.contains_key("") && !self.tree.root_loading() {
            directories.push(String::new());
        }
        if !directories.is_empty() {
            self.refresh_directories(directories, cx);
        }
        self.set_selected_path(Some(target.clone()));
        self.pending_reveal = Some(target);
        self.scroll_pending_reveal();
        cx.notify();
    }

    fn clear_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filter.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.filter_query.clear();
        self.rebuild_filtered_rows_async(cx);
        cx.notify();
    }

    fn schedule_filter(&mut self, cx: &mut Context<Self>) {
        self.filter_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FILTER_DEBOUNCE).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    let query = panel.filter.read(cx).value().to_lowercase();
                    if panel.filter_query != query {
                        panel.filter_query = query;
                        panel.rebuild_filtered_rows_async(cx);
                        cx.notify();
                    }
                });
            }
        }));
    }

    fn rebuild_filtered_rows_async(&mut self, cx: &mut Context<Self>) {
        self.filter_generation = self.filter_generation.wrapping_add(1);
        let generation = self.filter_generation;
        if self.filter_query.is_empty() {
            self.filter_compute_task = None;
            self.filtered_rows = Arc::new(Vec::new());
            self.filtered_path_index.clear();
            self.drop_hidden_selection();
            return;
        }
        let project_generation = self.project_generation;
        let query = self.filter_query.clone();
        let show_hidden = self.show_hidden;
        let snapshot = self.tree.snapshot_entries();
        self.filter_compute_task = Some(cx.spawn(async move |this, cx| {
            let (rows, path_index) = cx
                .background_spawn(async move {
                    let rows = filter_rows_from_snapshot(&snapshot, &query, show_hidden);
                    let mut path_index = HashMap::with_capacity(rows.len());
                    for (index, row) in rows.iter().enumerate() {
                        path_index.insert(row.path.clone(), index);
                    }
                    (rows, path_index)
                })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    if panel.filter_generation != generation
                        || panel.project_generation != project_generation
                    {
                        return;
                    }
                    panel.filtered_rows = Arc::new(rows);
                    panel.filtered_path_index = path_index;
                    panel.drop_hidden_selection();
                    panel.scroll_pending_reveal();
                    cx.notify();
                });
            }
        }));
    }

    fn schedule_template_filter(&mut self, cx: &mut Context<Self>) {
        self.template_filter_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FILTER_DEBOUNCE).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    let query = panel.template_filter.read(cx).value().to_string();
                    if panel.template_query != query {
                        panel.template_query = query;
                        panel.rebuild_cached_template_rows();
                        cx.notify();
                    }
                });
            }
        }));
    }

    fn rebuild_cached_template_rows(&mut self) {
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
        let mut rows = Vec::new();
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
            rows.push(TemplateListRow::Heading {
                title: SharedString::from(heading),
                first: first_group,
            });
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
                let edit_tooltip = if entry.scope() == app::TemplateScope::Builtin {
                    t!("file_tree.template.action.copy_and_edit").into_owned()
                } else {
                    t!("file_tree.template.action.edit_external").into_owned()
                };
                rows.push(TemplateListRow::Entry {
                    id,
                    kind: entry.kind(),
                    scope: entry.scope(),
                    display_name: SharedString::from(display_name),
                    description: SharedString::from(description),
                    edit_tooltip: SharedString::from(edit_tooltip),
                });
            }
        }
        self.cached_template_rows = Arc::new(rows);
    }

    fn rebuild_cached_skill_rows(&mut self) {
        let mut rows = Vec::with_capacity(self.skills.len());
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
            rows.push(SkillRowData {
                name,
                label,
                description,
            });
        }
        self.cached_skill_rows = Arc::new(rows);
    }

    fn update_creation_directory(&mut self) {
        self.cached_creation_directory = self.compute_creation_directory();
    }

    fn set_selected_path(&mut self, selected: Option<String>) {
        self.tree.select_only(selected);
        self.update_creation_directory();
    }

    fn is_row_selected(&self, path: &str) -> bool {
        if self.tree.multiple.is_empty() {
            self.tree.selected.as_deref().or(self.active_tab.as_deref()) == Some(path)
        } else {
            self.tree.multiple.contains(path)
        }
    }

    fn select_range_to(&mut self, path: &str) {
        let Some(target) = self.visible_row_index(path) else {
            return;
        };
        let anchor = self
            .tree
            .anchor
            .as_deref()
            .and_then(|anchor| self.visible_row_index(anchor))
            .unwrap_or(target);
        let range = anchor.min(target)..anchor.max(target) + 1;
        self.tree.multiple = self
            .visible_rows_in_range(range)
            .into_iter()
            .map(|row| row.path)
            .collect();
        self.tree.selected = Some(path.to_owned());
        self.tree.collapse_single_selection();
        self.update_creation_directory();
    }

    fn select_all_rows(&mut self) {
        self.tree.multiple = self
            .visible_rows_in_range(0..self.visible_row_count())
            .into_iter()
            .map(|row| row.path)
            .collect();
        self.tree.selected = self.tree.multiple.last().cloned();
        self.tree.collapse_single_selection();
        self.update_creation_directory();
    }

    fn clear_multiple_selection(&mut self, cx: &mut Context<Self>) {
        self.set_selected_path(self.tree.selected.clone());
        cx.notify();
    }

    fn drop_hidden_selection(&mut self) {
        let visible = self
            .tree
            .multiple
            .iter()
            .filter(|path| self.find_visible_row(path).is_some())
            .cloned()
            .collect::<HashSet<_>>();
        self.tree.retain_selected(|path| visible.contains(path));
        self.update_creation_directory();
    }

    fn click_row(&mut self, path: &str, modifiers: Modifiers, cx: &mut Context<Self>) {
        if !modifiers.shift && !modifiers.secondary(cx) {
            self.activate_row(path, cx);
            return;
        }
        if self.tree.selected.is_none() {
            self.tree.select_only(self.active_tab.clone());
        }
        if modifiers.shift {
            self.select_range_to(path);
        } else {
            self.tree.toggle_selected(path);
            self.drop_hidden_selection();
        }
        cx.notify();
    }

    fn refresh(&mut self, reset_expansion: bool, cx: &mut Context<Self>) {
        if reset_expansion {
            self.reload_task = None;
            self.explicit_loads.clear();
            self.explicit_dirty.clear();
            self.pending_reveal = None;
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
        self.cached_creation_directory.clear();
        self.filtered_rows = Arc::new(Vec::new());
        self.filtered_path_index.clear();
        self.filter_compute_task = None;
        self.reload_task = None;
        self.refresh_hold_until = None;
        self.explicit_loads.clear();
        self.explicit_dirty.clear();
        self.pending_reveal = None;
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
        self.drop_hidden_selection();
        self.scroll_pending_reveal();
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
        let project_generation = self.project_generation;
        let handle = self.app_state.read(cx).handle().clone();
        let directory = directory.to_owned();
        cx.spawn(async move |this, cx| {
            let result = handle.list_project_entries(&path).await;
            let prepared = match result {
                Ok(entries) => Ok(cx
                    .background_spawn(async move { cache_entries(entries) })
                    .await),
                Err(error) => Err(error),
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    if panel.project_generation != project_generation
                        || !panel.tree.is_current(&directory, token)
                    {
                        panel.finish_directory_load(&directory, token, LoadOutcome::Stale, cx);
                        cx.notify();
                        return;
                    }
                    let listing = match prepared {
                        Ok(entries) => DirectoryListing::Entries(entries),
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
                    panel.update_creation_directory();
                    if !panel.filter_query.is_empty() {
                        panel.rebuild_filtered_rows_async(cx);
                    }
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
                        panel.rebuild_cached_skill_rows();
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
                            panel.rebuild_cached_template_rows();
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
        let theme = SharedAppTheme::get(cx);
        let size = theme.style.default_size;
        let muted = theme.colors.text.muted;
        let kind_filter = self.template_kind;
        let template_rows = self.cached_template_rows.clone();
        let filter_row = h_flex()
            .w_full()
            .items_center()
            .gap(theme.style.space.control_gap)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(SearchField::new(&self.template_filter).with_size(Size::Small)),
            )
            .child(
                IconButton::new(
                    "file-tree-templates-refresh",
                    Icon::new(concept(Concept::Retry)),
                    t!("file_tree.action.refresh").into_owned(),
                )
                .disabled(self.templates_loading)
                .with_size(Size::Small)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.load_templates(cx);
                })),
            );
        let kind_buttons = SegmentedControl::new("file-tree-template-kind", kind_filter)
            .with_size(Size::Small)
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
                    this.rebuild_cached_template_rows();
                    cx.notify();
                }),
            );
        let row_size = Size::Small;
        let panel = cx.entity();
        let body: AnyElement = if self.templates_loading && self.templates.is_empty() {
            typography(
                div().p(theme.style.space.control_gap),
                TypographyRole::Caption,
                size,
                cx,
            )
                .text_color(muted)
                .child(t!("file_tree.template.loading").into_owned())
                .into_any_element()
        } else if let Some(error) = &self.templates_error {
            InlineAlert::new("file-tree-templates-error", localize_error(error).message)
                .tone(StatusTone::Danger)
                .action(
                    action_button("file-tree-templates-retry", true, cx)
                        .label(t!("agent.retry.button"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.load_templates(cx);
                        })),
                )
                .into_any_element()
        } else if template_rows.is_empty() {
            EmptyState::new(
                "file-tree-templates-empty",
                Icon::new(concept(Concept::Document)),
                t!("file_tree.template.empty").into_owned(),
            )
            .variant(EmptyStateVariant::Compact)
            .into_any_element()
        } else {
            let sizes = Rc::new(
                template_rows
                    .iter()
                    .map(|row| match row {
                        TemplateListRow::Heading { first, .. } => GeometrySize::new(
                            Pixels::ZERO,
                            template_heading_height(&theme, size, *first, cx),
                        ),
                        TemplateListRow::Entry { description, .. } => GeometrySize::new(
                            Pixels::ZERO,
                            template_entry_height(
                                &theme,
                                row_size,
                                !description.is_empty(),
                                cx,
                            ),
                        ),
                    })
                    .collect::<Vec<_>>(),
            );
            let list_items = template_rows.clone();
            let scroll = self.templates_scroll.clone();
            let list = v_virtual_list(
                cx.entity(),
                "file-tree-templates-scroll",
                sizes,
                move |view, range, _window, cx| {
                    let theme = SharedAppTheme::get(cx);
                    let muted = theme.colors.text.muted;
                    let selected = view.previewed_template.clone();
                    range
                        .filter_map(|index| {
                            list_items.get(index).map(|row| match row {
                                TemplateListRow::Heading { title, first } => {
                                    sidebar_section_heading(title.clone(), *first, cx)
                                }
                                TemplateListRow::Entry {
                                    id,
                                    kind,
                                    scope,
                                    display_name,
                                    description,
                                    edit_tooltip,
                                } => {
                                    let preview_id = id.clone();
                                    let insert_id = id.clone();
                                    let edit_id = id.clone();
                                    let preview_panel = panel.clone();
                                    let insert_panel = panel.clone();
                                    let edit_panel = panel.clone();
                                    let scope_tag = template_scope_tag(*scope);
                                    let is_selected = selected.as_deref() == Some(id.as_str());
                                    Row::new(ElementId::Name(format!("template-row-{id}").into()))
                                        .with_size(row_size)
                                        .multiline()
                                        .selected(is_selected)
                                        .leading(
                                            Icon::new(concept(template_icon(id, *kind)))
                                                .small()
                                                .text_color(muted),
                                        )
                                        .label(display_name.clone())
                                        .hide_label()
                                        .child(
                                            v_flex()
                                                .flex_1()
                                                .min_w_0()
                                                .gap(theme.style.space.field_detail_gap)
                                                .child(
                                                    typography(
                                                        div().min_w_0().truncate(),
                                                        TypographyRole::Navigation,
                                                        row_size,
                                                        cx,
                                                    )
                                                    .text_color(theme.colors.text.primary)
                                                    .child(display_name.clone()),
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
                                                        .child(description.clone()),
                                                    )
                                                }),
                                        )
                                        .when_some(scope_tag, |row, tag| row.trailing(tag))
                                        .reserve_trailing_actions()
                                        .trailing_actions(
                                            h_flex()
                                                .items_center()
                                                .gap(theme.style.space.field_detail_gap)
                                                .child(
                                                    IconButton::new(
                                                        ElementId::Name(
                                                            format!("template-attach-{id}").into(),
                                                        ),
                                                        Icon::new(concept(Concept::Add)),
                                                        t!("file_tree.template.action.attach")
                                                            .into_owned(),
                                                    )
                                                    .with_size(Size::Small)
                                                    .on_click(move |_, _, cx| {
                                                        cx.stop_propagation();
                                                        insert_panel.update(cx, |_, cx| {
                                                            cx.emit(FileTreeEvent::InsertTemplate(
                                                                insert_id.clone(),
                                                            ));
                                                        });
                                                    }),
                                                )
                                                .child(
                                                    IconButton::new(
                                                        ElementId::Name(
                                                            format!("template-edit-{id}").into(),
                                                        ),
                                                        Icon::new(concept(Concept::Edit)),
                                                        edit_tooltip.clone(),
                                                    )
                                                    .with_size(Size::Small)
                                                    .on_click(move |_, _, cx| {
                                                        cx.stop_propagation();
                                                        edit_panel.update(cx, |_, cx| {
                                                            cx.emit(
                                                                FileTreeEvent::EditTemplateExternal(
                                                                    edit_id.clone(),
                                                                ),
                                                            );
                                                        });
                                                    }),
                                                ),
                                        )
                                        .on_click(move |_, _, cx| {
                                            preview_panel.update(cx, |_, cx| {
                                                cx.emit(FileTreeEvent::PreviewTemplate(
                                                    preview_id.clone(),
                                                ));
                                            });
                                        })
                                        .into_any_element()
                                }
                            })
                        })
                        .collect::<Vec<AnyElement>>()
                },
            )
            .track_scroll(&scroll)
            .size_full()
            .into_any_element();
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(list)
                .child(Scrollbar::vertical(&scroll))
                .into_any_element()
        };
        let toolbar = v_flex()
            .w_full()
            .gap(theme.style.space.control_gap)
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

    fn skills_tab(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = SharedAppTheme::get(cx);
        let size = control_size(cx);
        let skill_rows = self.cached_skill_rows.clone();
        if skill_rows.is_empty() {
            return v_flex()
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
                .into_any_element();
        }
        let width_state = window.use_keyed_state(
            ElementId::from("file-tree-skills-width"),
            cx,
            |_, _| Cell::new(None::<Pixels>),
        );
        let known_width = width_state.read(cx).get();
        let probe_state = width_state.clone();
        let probe = container_query(move |size, window, cx| {
            if probe_state.read(cx).get() != Some(size.width) {
                let width = size.width;
                window.defer(cx, move |_, cx| {
                    probe_state.update(cx, |state, cx| {
                        if state.get() != Some(width) {
                            state.set(Some(width));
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
        let content_width = known_width.unwrap_or(theme.style.layout.sidebar_width);
        let metrics = theme.style.size_metrics(size);
        let text_width = (content_width
            - theme.style.space.control_padding_x * 2.
            - metrics.icon
            - metrics.gap
            - Scrollbar::width())
            .max(theme.style.space.control_gap);
        let title_line = crate::design::scaled(
            theme.style.typography(TypographyRole::Control, size).line_height,
            cx,
        );
        let caption_line = crate::design::scaled(
            theme.style.typography(TypographyRole::Caption, size).line_height,
            cx,
        );
        let detail_gap = theme.style.space.field_detail_gap;
        let vertical_padding = theme.style.space.control_gap * 2.;
        let minimum_height = metrics.list_row_height;
        let sizes = Rc::new(
            skill_rows
                .iter()
                .map(|skill| {
                    let lines = if skill.description.is_empty() {
                        0
                    } else {
                        crate::design::wrap_text(
                            &skill.description,
                            TypographyRole::Caption,
                            size,
                            text_width,
                            cx,
                        )
                        .lines()
                        .count()
                        .max(1)
                    };
                    let extra_gap = if lines > 0 { detail_gap } else { Pixels::ZERO };
                    let height = (title_line + caption_line * lines as f32 + extra_gap + vertical_padding)
                        .max(minimum_height);
                    GeometrySize::new(Pixels::ZERO, height)
                })
                .collect::<Vec<_>>(),
        );
        let list_rows = skill_rows.clone();
        let scroll = self.skills_scroll.clone();
        let panel = cx.entity();
        let list = v_virtual_list(
            cx.entity(),
            "file-tree-skills-scroll",
            sizes,
            move |_, range, _window, cx| {
                let theme = SharedAppTheme::get(cx);
                let muted = theme.colors.text.muted;
                range
                    .filter_map(|index| {
                        list_rows.get(index).map(|skill| {
                            let name = skill.name.clone();
                            let click_panel = panel.clone();
                            let tooltip_name = name.clone();
                            let tooltip_text = skill.description.clone();
                            Row::new(SharedString::from(format!("skill-{name}")))
                                .with_size(size)
                                .multiline()
                                .leading(
                                    Icon::new(concept(skill_icon(&name)))
                                        .with_size(size)
                                        .text_color(muted),
                                )
                                .label(skill.label.clone())
                                .hide_label()
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .pr(Scrollbar::width())
                                        .gap(theme.style.space.field_detail_gap)
                                        .child(
                                            typography(
                                                div().min_w_0().truncate(),
                                                TypographyRole::Control,
                                                size,
                                                cx,
                                            )
                                            .text_color(theme.colors.text.primary)
                                            .child(skill.label.clone()),
                                        )
                                        .when(!skill.description.is_empty(), |col| {
                                            col.child(
                                                typography(
                                                    div()
                                                        .id(ElementId::Name(
                                                            format!("skill-desc-{tooltip_name}")
                                                                .into(),
                                                        ))
                                                        .min_w_0()
                                                        .whitespace_normal()
                                                        .tooltip(move |window, cx| {
                                                            Tooltip::new(tooltip_text.clone())
                                                                .build(window, cx)
                                                        }),
                                                    TypographyRole::Caption,
                                                    size,
                                                    cx,
                                                )
                                                .text_color(muted)
                                                .child(skill.description.clone()),
                                            )
                                        }),
                                )
                                .on_click(move |_, _, cx| {
                                    click_panel.update(cx, |_, cx| {
                                        cx.emit(FileTreeEvent::InsertSkill(name.clone()));
                                    });
                                })
                                .into_any_element()
                        })
                    })
                    .collect::<Vec<AnyElement>>()
            },
        )
        .track_scroll(&scroll)
        .size_full()
        .into_any_element();
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(list)
            .child(Scrollbar::vertical(&scroll))
            .child(probe)
            .into_any_element()
    }

    pub(super) fn set_active_tab(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        if self.active_tab != path {
            self.active_tab = path;
            cx.notify();
        }
    }

    #[cfg(test)]
    fn visible_rows(&self) -> Vec<TreeRow> {
        if self.filter_query.is_empty() {
            self.tree.visible_rows("", self.show_hidden)
        } else {
            (*self.filtered_rows).clone()
        }
    }

    fn visible_row_count(&self) -> usize {
        if self.filter_query.is_empty() {
            self.tree.visible_count(self.show_hidden)
        } else {
            self.filtered_rows.len()
        }
    }

    fn visible_rows_in_range(&self, range: Range<usize>) -> Vec<TreeRow> {
        if self.filter_query.is_empty() {
            self.tree.rows_in_range(range, self.show_hidden)
        } else {
            let clamped_end = range.end.min(self.filtered_rows.len());
            if range.start >= clamped_end {
                Vec::new()
            } else {
                self.filtered_rows[range.start..clamped_end].to_vec()
            }
        }
    }

    fn find_visible_row(&self, path: &str) -> Option<TreeRow> {
        if self.filter_query.is_empty() {
            self.tree.row_for_path(path, self.show_hidden)
        } else {
            let index = *self.filtered_path_index.get(path)?;
            self.filtered_rows.get(index).cloned()
        }
    }

    fn visible_row_index(&self, path: &str) -> Option<usize> {
        if self.filter_query.is_empty() {
            self.tree.row_index_of(path, self.show_hidden)
        } else {
            self.filtered_path_index.get(path).copied()
        }
    }

    fn scroll_pending_reveal(&mut self) {
        let Some(path) = self.pending_reveal.clone() else {
            return;
        };
        if self.tree.selected.as_deref() != Some(path.as_str()) {
            self.pending_reveal = None;
            return;
        }
        let Some(index) = self.visible_row_index(&path) else {
            return;
        };
        self.scroll.scroll_to_item(index, ScrollStrategy::Center);
        self.pending_reveal = None;
    }

    fn compute_creation_directory(&self) -> String {
        let Some(selected) = self.tree.selected.as_deref() else {
            return String::new();
        };
        match self.tree.find_entry(selected) {
            Some(entry) if entry.is_directory => entry.path.clone(),
            Some(_) => directory_of(selected, false),
            None => String::new(),
        }
    }

    fn activate_row(&mut self, path: &str, cx: &mut Context<Self>) {
        if let Some(row) = self.find_visible_row(path) {
            self.activate_row_data(row, cx);
        }
    }

    fn activate_row_data(&mut self, row: TreeRow, cx: &mut Context<Self>) {
        self.set_selected_path(Some(row.path.clone()));
        if row.is_directory {
            if row.expanded {
                self.tree.set_expanded(&row.path, false);
            } else {
                self.tree.set_expanded(&row.path, true);
                self.ensure_directory_loaded(&row.path, false, cx);
            }
        } else if let Ok(path) = app::WorkspacePath::parse(&row.path) {
            cx.emit(FileTreeEvent::OpenFile(path));
        }
        cx.notify();
    }

    fn handle_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if modifiers == Modifiers::secondary_key(cx) && key == "a" {
            self.select_all_rows();
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let extend = modifiers == Modifiers::shift() && matches!(key, "up" | "down");
        if modifiers.modified() && !extend {
            return;
        }
        match key {
            "up" => {
                self.move_selection(-1, extend, cx);
                cx.stop_propagation();
            }
            "down" => {
                self.move_selection(1, extend, cx);
                cx.stop_propagation();
            }
            "escape" if !self.tree.multiple.is_empty() => {
                self.clear_multiple_selection(cx);
                cx.stop_propagation();
            }
            "right" => {
                self.expand_selected(cx);
                cx.stop_propagation();
            }
            "left" => {
                self.collapse_selected(cx);
                cx.stop_propagation();
            }
            "enter" => {
                self.open_selected(cx);
                cx.stop_propagation();
            }
            _ => {}
        }
    }

    fn move_selection(&mut self, step: isize, extend: bool, cx: &mut Context<Self>) {
        let anchor = self.tree.anchor.clone();
        let index = if self.filter_query.is_empty() {
            let Some((index, _)) = self.tree.step_selection(step, self.show_hidden) else {
                return;
            };
            self.update_creation_directory();
            index
        } else {
            let Some(last) = self.filtered_rows.len().checked_sub(1) else {
                return;
            };
            let current = self
                .tree
                .selected
                .as_deref()
                .and_then(|selected| self.filtered_path_index.get(selected).copied());
            let index = match current {
                Some(index) if step < 0 => index.saturating_sub(1),
                Some(index) => (index + 1).min(last),
                None => 0,
            };
            let Some(row) = self.filtered_rows.get(index) else {
                return;
            };
            self.set_selected_path(Some(row.path.clone()));
            index
        };
        if extend && let Some(path) = self.tree.selected.clone() {
            self.tree.anchor = anchor.or_else(|| Some(path.clone()));
            self.select_range_to(&path);
        }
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
        self.find_visible_row(selected)
    }

    fn expand_selected(&mut self, cx: &mut Context<Self>) {
        let Some(row) = self.selected_row() else {
            return;
        };
        if row.is_directory && !row.expanded {
            self.tree.set_expanded(&row.path, true);
            self.ensure_directory_loaded(&row.path, false, cx);
            cx.notify();
        }
    }

    fn collapse_selected(&mut self, cx: &mut Context<Self>) {
        let Some(row) = self.selected_row() else {
            return;
        };
        if row.is_directory && row.expanded {
            self.tree.set_expanded(&row.path, false);
            self.drop_hidden_selection();
            cx.notify();
            return;
        }
        let parent = directory_of(&row.path, false);
        if parent.is_empty() {
            return;
        }
        if let Some(index) = self.visible_row_index(&parent) {
            self.scroll.scroll_to_item(index, ScrollStrategy::Top);
        }
        self.set_selected_path(Some(parent));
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
                create_unique_entry(&handle, &epoch, &directory, &default_name, is_directory).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    if panel.project_generation != generation {
                        return;
                    }
                    match result {
                        Ok(path) => {
                            panel.tree.set_expanded(&directory, true);
                            panel.set_selected_path(Some(path));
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
        let Some(expected_epoch) = self.project_epoch.clone() else {
            return;
        };
        let expected_generation = self.project_generation;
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
        let last_valid = Rc::new(Cell::new(valid_rename(&source, name)));
        let subscription_source = source.clone();
        let subscription = cx.subscribe_in(&input, window, move |_, input, event, window, cx| {
            if let InputEvent::Change = event {
                let is_valid = valid_rename(&subscription_source, &input.read(cx).value());
                if last_valid.replace(is_valid) != is_valid {
                    window.refresh();
                }
            }
        });
        window.open_app_dialog(cx, move |_window, cx| {
            let _subscription = &subscription;
            let state = input.read(cx);
            let valid = valid_rename(&source, &state.value());
            let input = input.clone();
            let panel = panel.clone();
            let source = source.clone();
            let expected_epoch = expected_epoch.clone();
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
                        .child(
                            InputField::new(&input)
                                .aria_label(t!("file_tree.rename.name").into_owned())
                                .w_full(),
                        ),
                )
                .on_confirm(move |_, _, cx| {
                    let name = input.read(cx).value().trim().to_owned();
                    if !valid_rename(&source, &name) {
                        return false;
                    }
                    panel.update(cx, |this, cx| {
                        this.rename_entry(
                            &source,
                            &name,
                            expected_generation,
                            expected_epoch.clone(),
                            cx,
                        )
                    });
                    true
                })
        });
        window.on_next_frame(move |window, cx| {
            focus_input.read(cx).focus_handle(cx).focus(window, cx);
        });
    }

    fn rename_entry(
        &mut self,
        source: &str,
        name: &str,
        expected_generation: u64,
        expected_epoch: app::ProjectEpoch,
        cx: &mut Context<Self>,
    ) {
        if self.project_generation != expected_generation
            || self.project_epoch.as_ref() != Some(&expected_epoch)
        {
            return;
        }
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
        let source = source.to_owned();
        let event_source = source.clone();
        let event_target = target.clone();
        cx.spawn(async move |this, cx| {
            let result = handle
                .rename_project_entry_for_epoch(expected_epoch, &from, &to)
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
            self.set_selected_path(Some(replace_path_prefix(selected, from, to)));
        }
        self.tree.prune_directory(from);
        self.update_creation_directory();
    }

    pub(crate) fn confirm_delete(
        &mut self,
        path: &str,
        is_directory: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(expected_epoch) = self.project_epoch.clone() else {
            return;
        };
        let expected_generation = self.project_generation;
        let name = leaf_name(path).to_owned();
        let panel = cx.entity();
        let target = path.to_owned();
        window.open_app_dialog(cx, move |_, cx| {
            let panel = panel.clone();
            let target = target.clone();
            let expected_epoch = expected_epoch.clone();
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
                .on_confirm(move |_, window, cx| {
                    panel.update(cx, |this, cx| {
                        this.delete_entries(
                            vec![(target.clone(), is_directory)],
                            expected_generation,
                            expected_epoch.clone(),
                            window,
                            cx,
                        );
                    });
                    true
                })
        });
    }

    pub(crate) fn snapshot_clear_selection(&mut self, cx: &mut Context<Self>) {
        self.set_selected_path(None);
        cx.notify();
    }

    pub(crate) fn snapshot_confirm_delete_all(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_all_rows();
        self.confirm_delete_selection(window, cx);
    }

    fn confirm_delete_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self
            .tree
            .multiple
            .iter()
            .filter_map(|path| self.find_visible_row(path))
            .collect::<Vec<_>>();
        if rows.is_empty() {
            if let Some(row) = self.selected_row() {
                self.confirm_delete(&row.path, row.is_directory, window, cx);
            }
            return;
        }
        let Some(expected_epoch) = self.project_epoch.clone() else {
            return;
        };
        let expected_generation = self.project_generation;
        let targets = topmost_targets(&rows);
        let list_scroll = ScrollHandle::new();
        let panel = cx.entity();
        window.open_app_dialog(cx, move |_, cx| {
            let panel = panel.clone();
            let targets = targets.clone();
            let expected_epoch = expected_epoch.clone();
            let list_scroll = list_scroll.clone();
            let listed = targets.iter().take(DELETE_LIST_LIMIT);
            let remaining = targets.len().saturating_sub(DELETE_LIST_LIMIT);
            let theme = SharedAppTheme::get(cx);
            AppDialog::new("file-tree-delete-many")
                .variant(DialogVariant::Destructive)
                .size(DialogSize::Small)
                .title(localize_count("file_tree.delete_many.title", targets.len()))
                .subtitle(t!("file_tree.delete_many.body"))
                .child(
                    typography(
                        v_flex()
                            .id("file-tree-delete-list")
                            .w_full()
                            .max_h(DELETE_LIST_HEIGHT)
                            .overflow_y_scroll()
                            .track_scroll(&list_scroll)
                            .on_scroll({
                                let list_scroll = list_scroll.clone();
                                move |event, window, cx| {
                                    contain_vertical_scroll(&list_scroll, event, window, cx)
                                }
                            })
                            .gap(theme.style.space.field_detail_gap),
                        TypographyRole::Code,
                        Size::Small,
                        cx,
                    )
                    .children(listed.map(|(path, _)| {
                        div()
                            .w_full()
                            .flex_shrink_0()
                            .whitespace_normal()
                            .child(path.clone())
                    }))
                    .when(remaining > 0, |list| {
                        list.child(localize_count("file_tree.delete_many.more", remaining))
                    }),
                )
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(localize_count("file_tree.delete_many.confirm", targets.len())),
                )
                .on_confirm(move |_, window, cx| {
                    panel.update(cx, |this, cx| {
                        this.delete_entries(
                            targets.clone(),
                            expected_generation,
                            expected_epoch.clone(),
                            window,
                            cx,
                        );
                    });
                    true
                })
        });
    }

    fn delete_entries(
        &mut self,
        targets: Vec<(String, bool)>,
        expected_generation: u64,
        expected_epoch: app::ProjectEpoch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.project_generation != expected_generation
            || self.project_epoch.as_ref() != Some(&expected_epoch)
        {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn_in(window, async move |this, cx| {
            let single = targets.len() == 1;
            let mut deleted = Vec::with_capacity(targets.len());
            let mut failures = Vec::new();
            for (path, is_directory) in targets {
                let result = match app::WorkspacePath::parse(&path) {
                    Ok(target) => {
                        handle
                            .delete_project_entry_for_epoch(
                                expected_epoch.clone(),
                                &target,
                                is_directory,
                            )
                            .await
                    }
                    Err(error) => Err(error.into()),
                };
                match result {
                    Ok(()) => deleted.push(path),
                    Err(error) => failures.push((path, error)),
                }
            }
            let updated = this.update_in(cx, |panel, window, cx| {
                if panel.project_generation != expected_generation {
                    return;
                }
                for path in &deleted {
                    panel.tree.prune_directory(path);
                }
                panel.update_creation_directory();
                let parents = deleted
                    .iter()
                    .map(|path| directory_of(path, false))
                    .collect::<HashSet<_>>();
                if !parents.is_empty() {
                    panel.refresh_directories(parents, cx);
                }
                cx.notify();
                if single {
                    for (_, error) in failures {
                        ErrorCenter::report("workspace.file_tree", error, cx);
                    }
                } else if !failures.is_empty() {
                    let failures = failures
                        .into_iter()
                        .map(|(path, error)| (path, localize_error(&error).message))
                        .collect::<Vec<_>>();
                    Toast::error(t!(
                        "file_tree.delete_many.partial",
                        deleted = crate::format::integer(deleted.len() as i64),
                        failed = crate::format::integer(failures.len() as i64)
                    ))
                    .action(t!("assets.action.view_failures"), move |window, cx| {
                        open_failure_dialog(
                            t!("file_tree.delete_many.failures").into(),
                            failures.clone(),
                            window,
                            cx,
                        );
                    })
                    .push(window, cx);
                }
            });
            if let Err(error) = updated {
                logging::warn!(reason = ?error, "file tree delete window unavailable");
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
        let row_count = self.visible_row_count();
        let selection_count = self.tree.multiple.len();
        let scroll = self.scroll.clone();
        let panel = cx.entity();
        let semantic_labels = self.semantic_labels.clone();
        let region_focused = self.focus_handle.contains_focused(window, cx);
        let empty_state = file_tree_empty_state(
            &self.filter_query,
            self.tree.root_loaded(),
            self.tree.root_loading(),
        );
        let filter_text = self.filter.read(cx).value().to_string();
        let refreshing = self.refresh_feedback_visible(cx.background_executor().now());
        let new_file_directory = self.cached_creation_directory.clone();
        let new_folder_directory = new_file_directory.clone();
        let new_file_label = t!("file_tree.action.new_file");
        let new_folder_label = t!("file_tree.action.new_folder");
        let refresh_label = if refreshing {
            t!("file_tree.action.refreshing")
        } else {
            t!("file_tree.action.refresh")
        };
        let theme = SharedAppTheme::get(cx);
        let gap = theme.style.space.control_gap;
        v_flex()
            .flex_1()
            .min_h_0()
            .gap(gap)
            .child(
                v_flex()
                    .w_full()
                    .gap(gap)
                    .child(
                        div()
                            .w_full()
                            .child(SearchField::new(&self.filter).with_size(Size::Small)),
                    )
                    .child(if selection_count > 0 {
                        SelectionBar::new("file-tree-selection", selection_count)
                            .h(scaled(
                                theme.style.size_metrics(Size::Small).button_height,
                                cx,
                            ))
                            .on_clear(cx.listener(|this, _, _, cx| {
                                this.clear_multiple_selection(cx);
                            }))
                            .danger(
                                IconButton::new(
                                    "file-tree-delete-selection",
                                    concept(Concept::Delete),
                                    localize_count("file_tree.action.delete_many", selection_count),
                                )
                                .with_size(Size::Small)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.confirm_delete_selection(window, cx);
                                })),
                            )
                            .into_any_element()
                    } else {
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap(gap)
                            .child(
                                IconButton::new(
                                    "file-tree-new-file",
                                    concept(Concept::NewFile),
                                    new_file_label,
                                )
                                .with_size(Size::Small)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.create_entry(&new_file_directory, false, cx);
                                })),
                            )
                            .child(
                                IconButton::new(
                                    "file-tree-new-folder",
                                    concept(Concept::NewFolder),
                                    new_folder_label,
                                )
                                .with_size(Size::Small)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.create_entry(&new_folder_directory, true, cx);
                                })),
                            )
                            .child(
                                IconButton::new(
                                    "file-tree-refresh",
                                    concept(Concept::Retry),
                                    refresh_label,
                                )
                                .disabled(refreshing)
                                .loading(refreshing)
                                .with_size(Size::Small)
                                .on_click(cx.listener(|this, _, _, cx| this.refresh(false, cx))),
                            )
                            .child(
                                IconButton::new(
                                    "file-tree-show-hidden",
                                    concept(Concept::ShowHidden),
                                    t!("file_tree.action.show_hidden").into_owned(),
                                )
                                .with_size(Size::Small)
                                .selected(self.show_hidden)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.show_hidden = !this.show_hidden;
                                    this.rebuild_filtered_rows_async(cx);
                                    cx.notify();
                                })),
                            )
                            .into_any_element()
                    }),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .track_focus(&self.focus_handle)
                    .id("file-tree")
                    .on_action(cx.listener(|this, _: &RenameEntry, window, cx| {
                        if let Some(row) = this.selected_row()
                            && this.tree.multiple.is_empty()
                        {
                            this.start_rename(&row.path, window, cx);
                        }
                    }))
                    .on_action(cx.listener(|this, _: &DeleteEntry, window, cx| {
                        this.confirm_delete_selection(window, cx);
                    }))
                    .on_key_down(cx.listener(|this, event, _window, cx| {
                        this.handle_key(event, cx);
                    }))
                    .when(row_count == 0, |state| {
                        state
                            .size_full()
                            .items_center()
                            .justify_center()
                            .px(theme.style.space.control_padding_x)
                            .child(match empty_state {
                                FileTreeEmptyState::Loading => typography(
                                    Label::new(t!("file_tree.filter.loading")),
                                    TypographyRole::Caption,
                                    theme.style.default_size,
                                    cx,
                                )
                                .text_color(theme.colors.text.muted)
                                .into_any_element(),
                                FileTreeEmptyState::EmptyProject => typography(
                                    Label::new(t!("file_tree.filter.empty_project")),
                                    TypographyRole::Caption,
                                    theme.style.default_size,
                                    cx,
                                )
                                .text_color(theme.colors.text.muted)
                                .into_any_element(),
                                FileTreeEmptyState::NoMatches => EmptyState::new(
                                    "file-tree-filter-empty",
                                    Icon::new(concept(Concept::Search)),
                                    t!("file_tree.filter.empty"),
                                )
                                .variant(EmptyStateVariant::Inline)
                                .description(
                                    t!(
                                        "file_tree.filter.no_matches_description",
                                        query = filter_text
                                    )
                                    .into_owned(),
                                )
                                .action(
                                    action_button_sized(
                                        "file-tree-filter-clear",
                                        true,
                                        Size::Small,
                                        cx,
                                    )
                                    .label(t!("file_tree.filter.clear"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.clear_filter(window, cx);
                                    })),
                                )
                                .into_any_element(),
                            })
                    })
                    .when(row_count > 0, |state| {
                        state.child(
                            uniform_list("file-tree-rows", row_count, move |range, window, cx| {
                                let visible_rows = panel.read(cx).visible_rows_in_range(range);
                                visible_rows
                                    .iter()
                                    .map(|row| {
                                        file_row(
                                            row,
                                            panel.read(cx).is_row_selected(&row.path),
                                            region_focused,
                                            panel.clone(),
                                            semantic_labels.get(&row.path),
                                            window,
                                            cx,
                                        )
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
                    .gap(theme.style.space.control_gap)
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
                .gap(cx.global::<AppTheme>().style.space.control_gap)
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .child(self.assets.clone().cached(full_size())),
                )
                .child(
                    h_flex().w_full().justify_center().child(
                        action_button_sized(
                            "file-tree-assets-open",
                            true,
                            Size::Small,
                            cx,
                        )
                        .ghost()
                        .icon(Icon::new(concept(Concept::AssetLibrary)))
                        .label(t!("file_tree.assets.open_library"))
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(FileTreeEvent::OpenAssetLibrary);
                        })),
                    ),
                )
                .into_any_element(),
            LeftTab::Library => self.library.clone().cached(full_size()).into_any_element(),
            LeftTab::Templates => self.templates_tab(cx),
            LeftTab::Skills => self.skills_tab(window, cx),
        };
        let theme = SharedAppTheme::get(cx);
        let index = tabs
            .iter()
            .position(|(tab, _)| *tab == self.tab)
            .unwrap_or_default();
        let tab_choices = tabs;
        let tabs = tabs
            .iter()
            .fold(
                Tabs::new("file-tree-tabs")
                    .variant(TabsVariant::Underline)
                    .menu(true)
                    .menu_label(t!("file_tree.tabs.more"))
                    .selected_index(Some(index)),
                |tabs, (_, key)| tabs.item(TabItem::new(t!(*key))),
            )
            .on_select(cx.processor(move |this, index: usize, _, cx| {
                if let Some((tab, _)) = tab_choices.get(index) {
                    this.tab = *tab;
                    this.assets
                        .update(cx, |assets, cx| assets.set_active(*tab == LeftTab::Assets, cx));
                    cx.emit(FileTreeEvent::TabChanged(tab.key().to_owned()));
                    cx.notify();
                }
            }));
        v_flex()
            .size_full()
            .min_h_0()
            .px(theme.style.space.panel_padding)
            .pb(theme.style.space.control_gap)
            .gap(theme.style.space.control_gap)
            .bg(theme.colors.surface.panel)
            .child(tabs)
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

fn template_heading_height(theme: &AppTheme, size: Size, first: bool, cx: &App) -> Pixels {
    let top_padding = if first {
        theme.style.space.control_gap
    } else {
        theme.style.space.section_gap
    };
    top_padding
        + crate::design::scaled(
            theme.style.typography(TypographyRole::Eyebrow, size).line_height,
            cx,
        )
        + theme.style.space.control_gap
}

fn template_entry_height(theme: &AppTheme, size: Size, has_description: bool, cx: &App) -> Pixels {
    let title = crate::design::scaled(
        theme.style.typography(TypographyRole::Navigation, size).line_height,
        cx,
    );
    let caption = if has_description {
        crate::design::scaled(
            theme.style.typography(TypographyRole::Caption, size).line_height,
            cx,
        ) + theme.style.space.field_detail_gap
    } else {
        Pixels::ZERO
    };
    let padding = theme.style.space.control_gap * 2.;
    let minimum = theme.style.size_metrics(size).list_row_height;
    let height = title + caption + padding;
    if height > minimum { height } else { minimum }
}

fn skill_icon(name: &str) -> Concept {
    match name {
        "workflow" => Concept::Run,
        "asset-design" => Concept::Personalization,
        "storyboard-shot" => Concept::Scene,
        "video-prompting" => Concept::Video,
        "image-prompting" => Concept::Image,
        "long-video-chaining" => Concept::Group,
        "project-migration" => Concept::Branch,
        "template-authoring" => Concept::Document,
        "visual-review" => Concept::Preview,
        "shot-craft" => Concept::MediaModels,
        "continuity" => Concept::Compare,
        _ => Concept::Generate,
    }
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
    is_selected: bool,
    region_focused: bool,
    panel: Entity<LeftSidebarPanel>,
    semantic: Option<&(String, String)>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = SharedAppTheme::get(cx);
    let click_panel = panel.clone();
    let click_path = row.path.clone();
    let menu_panel = panel;
    let menu_path = row.path.clone();
    let menu_is_directory = row.is_directory;
    let chevron = row.is_directory.then(|| {
        Icon::new(concept(Concept::Expand))
            .with_size(Size::Small)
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
                .gap(theme.style.space.field_detail_gap)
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
        .on_click(move |event, window, cx| {
            let modifiers = event.modifiers();
            click_panel.update(cx, |this, cx| {
                this.focus_handle.focus(window, cx);
                this.click_row(&click_path, modifiers, cx);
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
            let selection_count = menu_panel.update(cx, |panel, cx| {
                if !panel.tree.multiple.contains(&menu_path) {
                    panel.set_selected_path(Some(menu_path.clone()));
                    cx.notify();
                }
                panel.tree.multiple.len()
            });
            if selection_count > 0 {
                let panel = menu_panel.clone();
                return AppMenu::new()
                    .item(
                        AppMenuItem::new(localize_count(
                            "file_tree.action.delete_many",
                            selection_count,
                        ))
                        .concept(Concept::Delete)
                        .danger()
                        .action(Box::new(DeleteEntry))
                        .on_select(move |_, window, cx| {
                            panel.update(cx, |this, cx| {
                                this.confirm_delete_selection(window, cx);
                            });
                        }),
                    )
                    .build(menu);
            }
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
        crate::design::icons::asset_type(crate::workspace::media_asset_type(path)).0
    }
}

#[cfg(test)]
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

fn filter_rows_from_snapshot(
    snapshot: &[Arc<Vec<TreeEntry>>],
    filter: &str,
    show_hidden: bool,
) -> Vec<TreeRow> {
    crate::perf::global_counters().file_tree_global_sorted();
    let mut rows = Vec::new();
    for entries in snapshot {
        for entry in entries.iter() {
            if !show_hidden && entry.is_hidden {
                continue;
            }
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
    }
    rows.sort_by(|left, right| left.path.cmp(&right.path));
    rows
}

#[cfg(test)]
fn filter_rows(cache: &HashMap<String, Vec<TreeEntry>>, filter: &str) -> Vec<TreeRow> {
    crate::perf::global_counters().file_tree_global_sorted();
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

#[cfg(test)]
fn flatten_visible_rows(
    cache: &HashMap<String, Vec<TreeEntry>>,
    expanded: &HashSet<String>,
    filter: &str,
) -> Vec<TreeRow> {
    crate::perf::global_counters().file_tree_full_flattened();
    if filter.is_empty() {
        let mut rows = Vec::new();
        collect_rows(cache, "", 0, expanded, &mut rows);
        rows
    } else {
        filter_rows(cache, filter)
    }
}

#[cfg(test)]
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
    let Some(rest) = path.strip_prefix("canvases/") else {
        return false;
    };
    let Some((canvas, leaf)) = rest.split_once('/') else {
        return false;
    };
    leaf == "canvas.json" && app::SymbolId::parse(canvas).is_ok()
}

fn valid_rename(source: &str, name: &str) -> bool {
    let name = name.trim();
    name != leaf_name(source).trim()
        && app::WorkspacePath::parse(&directory_of(source, false))
            .and_then(|parent| parent.join(name))
            .is_ok()
}

fn topmost_targets(rows: &[TreeRow]) -> Vec<(String, bool)> {
    let selected = rows
        .iter()
        .map(|row| Path::new(&row.path))
        .collect::<HashSet<_>>();
    rows.iter()
        .filter(|row| {
            !Path::new(&row.path)
                .ancestors()
                .skip(1)
                .any(|ancestor| selected.contains(ancestor))
        })
        .map(|row| (row.path.clone(), row.is_directory))
        .collect()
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
    use std::time::{Duration, Instant};

    use app::test_support::TestAppHarness;
    use app::{CreativeDefaults, NewSemanticProject};
    use gpui_kit::base::v_flex;
    use gpui_kit::component::{Root, WindowExt};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        App, AppContext as _, Context, Entity, IntoElement, Modifiers, ParentElement as _, Render,
        Styled as _, TestAppContext, Window, div, px,
    };
    use theme::{AppTheme, ThemePreference, ThemeRegistry};

    use super::{
        DirectoryListing, DirectoryTree, FileTreeEmptyState, LeftSidebarPanel, LoadOutcome,
        REFRESH_FEEDBACK_MINIMUM, TreeEntry, TreeRow, chevron_angle, file_tree_empty_state,
        flatten_visible_rows, is_canvas_path, is_hidden_path, leaf_name, refresh_feedback_active,
        replace_path_prefix, skill_icon, sort_entries, template_icon, template_scope_tag,
        topmost_targets, unique_name, visible_rows,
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
    fn clear_filter_resets_the_query_and_rows(cx: &mut TestAppContext) {
        let (runtime, harness, _project) = start_project();
        cx.update(install_theme);
        let handle = harness.handle();
        let (panel, window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let library = cx.new(|cx| SemanticLibrary::new(app_state.clone(), window, cx));
            LeftSidebarPanel::new(app_state, library, window, cx)
        });
        window.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel
                    .filter
                    .update(cx, |input, cx| input.set_value("missing", window, cx));
                panel.filter_query = "missing".to_owned();
                panel.clear_filter(window, cx);
                assert!(panel.filter_query.is_empty());
                assert!(panel.filter.read(cx).value().is_empty());
            });
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn assets_tab_embeds_the_asset_browser_with_open_library_action(cx: &mut TestAppContext) {
        let (runtime, harness, _project) = start_project();
        cx.update(install_theme);
        let handle = harness.handle();
        let (panel, window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let library = cx.new(|cx| SemanticLibrary::new(app_state.clone(), window, cx));
            LeftSidebarPanel::new(app_state, library, window, cx)
        });
        window.update(|window, cx| {
            window.activate_window();
            panel.update(cx, |panel, cx| panel.set_tab_key("assets", cx));
            assert!(!panel.read(cx).snapshot_assets_ready(cx));
            window.render_frame(cx);
            assert!(window.try_find("assets-sidebar-import").is_some());
            assert!(window.try_find("assets-sidebar-type").is_some());
            assert!(window.try_find("file-tree-assets-open").is_some());
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn snapshot_replaced_does_not_reload_directories(cx: &mut TestAppContext) {
        let (runtime, harness, _project) = start_project();
        cx.update(install_theme);
        let (panel, app_state) = file_tree_panel(cx, &harness.handle());
        cx.update(|cx| {
            panel.update(cx, |panel, _| {
                panel.tree.reset();
                panel.tree.children.insert(
                    String::new(),
                    super::DirectoryNode {
                        entries: std::sync::Arc::new(vec![TreeEntry::new("a.md", false)]),
                        visible_descendants_all: 0,
                        visible_descendants_non_hidden: 0,
                    },
                );
                panel.tree.recompute_counts_from("");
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
    fn file_tree_toolbar_actions_fit_and_empty_states_offer_next_steps() {
        let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
        let style = &theme.style;
        let row_width = style.size_metrics(Size::Small).button_height * 4.
            + style.space.control_gap * 3.;
        let available = px(232.) - style.space.control_padding_x * 2.;
        assert!(row_width <= available);
        let source = include_str!("file_tree.rs");
        assert!(source.contains("file-tree-filter-clear"));
        assert!(source.contains("file_tree.filter.no_matches_description"));
        assert!(source.contains("file_tree.assets.open_library"));
        assert!(source.contains("FileTreeEvent::OpenAssetLibrary"));
        let locales = include_str!("../../locales/file_tree.yml");
        assert!(locales.contains("file_tree.filter.clear:"));
        assert!(locales.contains("file_tree.assets.open_library:"));
        assert!(locales.contains("file_tree.action.delete:\n  en: 'Delete…'\n  zh-CN: '删除…'"));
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
            ("canvases/main/canvas.json", Concept::Canvas),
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
        assert!(is_canvas_path("canvases/main/canvas.json"));
        assert!(is_canvas_path("canvases/story/canvas.json"));
        assert!(!is_canvas_path("canvases/main.json"));
        assert!(!is_canvas_path("data/notes.json"));
        assert!(!is_canvas_path("canvases/main.md"));
        assert!(!is_canvas_path("main.json"));
        let entries = [
            TreeEntry::new("canvases/main/canvas.json", false),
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
    fn standalone_creative_skill_icons_use_existing_concepts() {
        for name in ["visual-review", "shot-craft", "continuity"] {
            assert_ne!(skill_icon(name), Concept::Generate, "{name}");
        }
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
                    .with_size(Size::Small)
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

    fn flat_tree(paths: &[(&str, bool)]) -> DirectoryTree {
        let mut tree = DirectoryTree::default();
        let token = tree.begin_load("", true).expect("root load token");
        tree.finish_load("", token, listing(paths));
        tree
    }

    #[test]
    fn toggling_rows_builds_and_dissolves_a_multiple_selection() {
        let mut tree = flat_tree(&[("a.md", false), ("b.md", false), ("c.md", false)]);
        tree.select_only(Some("a.md".to_owned()));
        tree.toggle_selected("c.md");
        assert_eq!(tree.multiple.iter().collect::<Vec<_>>(), ["a.md", "c.md"]);
        assert_eq!(tree.selected.as_deref(), Some("c.md"));
        tree.toggle_selected("c.md");
        assert!(tree.multiple.is_empty());
        assert_eq!(tree.selected.as_deref(), Some("a.md"));
        tree.toggle_selected("a.md");
        assert_eq!(tree.selected, None);
    }

    #[test]
    fn deleted_rows_leave_the_multiple_selection() {
        let mut tree = flat_tree(&[("a.md", false), ("b.md", false), ("c.md", false)]);
        tree.select_only(Some("a.md".to_owned()));
        tree.toggle_selected("b.md");
        tree.toggle_selected("c.md");
        tree.prune_directory("c.md");
        assert_eq!(tree.multiple.iter().collect::<Vec<_>>(), ["a.md", "b.md"]);
        tree.prune_directory("b.md");
        assert!(tree.multiple.is_empty());
        assert_eq!(tree.selected.as_deref(), Some("a.md"));
    }

    #[test]
    fn batch_delete_skips_entries_inside_a_selected_folder() {
        let row = |path: &str, is_directory| TreeRow {
            path: path.to_owned(),
            name: leaf_name(path).to_owned(),
            depth: 0,
            is_directory,
            is_canvas: false,
            expanded: is_directory,
        };
        assert_eq!(
            topmost_targets(&[
                row("docs", true),
                row("docs/deep/a.md", false),
                row("docs-old.md", false),
            ]),
            [("docs".to_owned(), true), ("docs-old.md".to_owned(), false)]
        );
    }

    #[gpui_kit::test]
    fn range_selection_follows_visible_rows_and_drops_hidden_ones(cx: &mut TestAppContext) {
        let (_runtime, harness, _project) = start_project();
        cx.update(install_theme);
        let (panel, _state) = file_tree_panel(cx, &harness.handle());
        cx.update(|cx| {
            panel.update(cx, |panel, cx| {
                panel.tree.reset();
                let token = panel.tree.begin_load("", true).expect("root token");
                panel.tree.finish_load(
                    "",
                    token,
                    listing(&[("docs", true), ("a.md", false), ("b.md", false)]),
                );
                panel.tree.set_expanded("docs", true);
                let token = panel.tree.begin_load("docs", true).expect("docs token");
                panel
                    .tree
                    .finish_load("docs", token, listing(&[("docs/one.md", false)]));
                panel.set_selected_path(Some("docs/one.md".to_owned()));
                panel.click_row("b.md", Modifiers::shift(), cx);
                assert_eq!(
                    panel.tree.multiple.iter().collect::<Vec<_>>(),
                    ["a.md", "b.md", "docs/one.md"]
                );
                panel.move_selection(-1, true, cx);
                assert_eq!(
                    panel.tree.multiple.iter().collect::<Vec<_>>(),
                    ["a.md", "docs/one.md"]
                );
                panel.click_row("b.md", Modifiers::secondary_key(cx), cx);
                panel.tree.set_expanded("docs", false);
                panel.drop_hidden_selection();
                assert_eq!(
                    panel.tree.multiple.iter().collect::<Vec<_>>(),
                    ["a.md", "b.md"]
                );
                panel.clear_multiple_selection(cx);
                assert!(panel.tree.multiple.is_empty());
                assert_eq!(panel.tree.selected.as_deref(), Some("b.md"));
            });
        });
    }

    #[gpui_kit::test]
    fn batch_delete_removes_only_the_selection_after_confirmation(cx: &mut TestAppContext) {
        let (runtime, harness, project) = start_project();
        cx.update(install_theme);
        let handle = harness.handle();
        let file = |name: &str| project.path().join(name);
        for name in ["a.md", "b.md", "keep.md"] {
            std::fs::write(file(name), name).expect("write file");
        }
        let captured = Rc::new(std::cell::RefCell::new(None));
        let host_panel = captured.clone();
        let (_, window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let library = cx.new(|cx| SemanticLibrary::new(app_state.clone(), window, cx));
            let panel = cx.new(|cx| LeftSidebarPanel::new(app_state, library, window, cx));
            *host_panel.borrow_mut() = Some(panel.clone());
            Root::new(panel, window, cx)
        });
        let panel: Entity<LeftSidebarPanel> = captured.borrow().clone().expect("panel");
        window.run_until_parked();
        window.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.tree.reset();
                let token = panel.tree.begin_load("", true).expect("root token");
                panel.tree.finish_load(
                    "",
                    token,
                    listing(&[("a.md", false), ("b.md", false), ("keep.md", false)]),
                );
                panel.set_selected_path(Some("a.md".to_owned()));
                panel.click_row("b.md", Modifiers::secondary_key(cx), cx);
                panel.confirm_delete_selection(window, cx);
            });
            assert!(WindowExt::has_active_dialog(window, cx));
        });
        window.run_until_parked();
        window.update(|window, cx| window.press("enter", cx));
        window.run_until_parked();
        for _ in 0..20 {
            runtime.block_on(async { tokio::time::sleep(Duration::from_millis(5)).await });
            window.run_until_parked();
        }
        assert!(file("a.md").exists() && file("b.md").exists());
        window.update(|window, cx| {
            assert!(!WindowExt::has_active_dialog(window, cx));
            panel.update(cx, |panel, cx| panel.confirm_delete_selection(window, cx));
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.press("tab", cx);
            window.press("enter", cx);
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        while (file("a.md").exists() || file("b.md").exists()) && Instant::now() < deadline {
            window.run_until_parked();
            runtime.block_on(async { tokio::time::sleep(Duration::from_millis(5)).await });
        }
        assert!(!file("a.md").exists() && !file("b.md").exists());
        assert!(file("keep.md").exists());
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[test]
    fn ten_thousand_entries_arrow_down_has_zero_flattens_sorts_or_index_rebuilds() {
        let mut tree = DirectoryTree::default();
        let mut root_entries = Vec::with_capacity(100);
        for directory_index in 0..100usize {
            let directory_path = format!("dir_{directory_index:03}");
            root_entries.push(TreeEntry::new(directory_path, true));
        }
        sort_entries(&mut root_entries);
        let root_token = tree.begin_load("", true).expect("root load token");
        assert_eq!(
            tree.finish_load("", root_token, DirectoryListing::Entries(root_entries)),
            LoadOutcome::Applied
        );
        for directory_index in 0..100usize {
            let directory_path = format!("dir_{directory_index:03}");
            let mut files = Vec::with_capacity(99);
            for file_index in 0..99usize {
                files.push(TreeEntry::new(
                    format!("{directory_path}/file_{file_index:03}.md"),
                    false,
                ));
            }
            sort_entries(&mut files);
            tree.set_expanded(&directory_path, true);
            let token = tree
                .begin_load(&directory_path, true)
                .expect("child load token");
            assert_eq!(
                tree.finish_load(&directory_path, token, DirectoryListing::Entries(files)),
                LoadOutcome::Applied
            );
        }
        assert_eq!(tree.visible_count(false), 10_000);

        let baseline = crate::perf::global_counters().snapshot();
        let mut last_index = 0usize;
        for step in 0..100usize {
            let (index, row) = tree.step_selection(1, false).expect("next row");
            assert_eq!(index, step);
            assert_eq!(tree.row_index_of(&row.path, false), Some(step));
            last_index = index;
        }
        assert_eq!(last_index, 99);

        let range_rows = tree.rows_in_range(95..105, false);
        assert_eq!(range_rows.len(), 10);
        assert_eq!(
            range_rows[4].path,
            tree.row_at(99, false).expect("row 99").path
        );

        let diff = crate::perf::global_counters().diff(baseline);
        assert_eq!(diff.file_tree_full_flattens, 0);
        assert_eq!(diff.file_tree_global_sorts, 0);
        assert_eq!(diff.file_tree_path_index_rebuilds, 0);
    }

    #[gpui_kit::test]
    fn select_in_tree_switches_tabs_expands_ancestors_and_selects_nested_path(
        cx: &mut TestAppContext,
    ) {
        let (_runtime, harness, _project) = start_project();
        cx.update(install_theme);
        let handle = harness.handle();
        let (panel, window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let library = cx.new(|cx| SemanticLibrary::new(app_state.clone(), window, cx));
            LeftSidebarPanel::new(app_state, library, window, cx)
        });
        let path = app::WorkspacePath::parse("media/imports/portrait.png").expect("media path");
        window.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.tree.reset();
                let root_token = panel.tree.begin_load("", false).expect("root load");
                panel
                    .tree
                    .finish_load("", root_token, listing(&[("media", true)]));
                let media_token = panel.tree.begin_load("media", false).expect("media load");
                panel.tree.finish_load(
                    "media",
                    media_token,
                    listing(&[("media/imports", true)]),
                );
                let imports_token = panel
                    .tree
                    .begin_load("media/imports", false)
                    .expect("imports load");
                panel.tree.finish_load(
                    "media/imports",
                    imports_token,
                    listing(&[("media/imports/portrait.png", false)]),
                );
                panel
                    .filter
                    .update(cx, |input, cx| input.set_value("elsewhere", window, cx));
                panel.filter_query = "elsewhere".to_owned();
                panel.set_tab_key("library", cx);
                panel.select_in_tree(&path, window, cx);
                assert_eq!(panel.tab_key(), "files");
                assert!(panel.filter_query.is_empty());
                assert!(panel.filter.read(cx).value().is_empty());
                assert!(panel.tree.expanded.contains("media"));
                assert!(panel.tree.expanded.contains("media/imports"));
                assert_eq!(
                    panel.tree.selected.as_deref(),
                    Some("media/imports/portrait.png")
                );
                assert_eq!(panel.visible_row_index("media/imports/portrait.png"), Some(2));
                assert!(panel.pending_reveal.is_none());
            });
        });
    }
}
