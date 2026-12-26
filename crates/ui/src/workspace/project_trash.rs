use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use app::AssetType;
use app::TrashEntry;
use app::TrashId;
use app::TrashPurgeApproval;
use app::TrashQuery;
use app::TrashReason;
use chrono::DateTime;
use chrono::Local;
use chrono::NaiveDate;
use chrono::Utc;
use gpui_kit::Size as GeometrySize;
use gpui_kit::base::{ElementExt as _, h_flex, v_flex};
use gpui_kit::{ListAlignment, ListState};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, FocusRingPlacement, TypographyRole};

use crate::design::dialog::{
    AppDialog, AppDialogWindowExt, DialogActions, DialogSize, DialogVariant,
};
use crate::design::icons::{Concept, asset_type, concept};
use crate::design::media::cache::{DecodeTier, ThumbnailCache, ThumbnailRequest};
use crate::design::media::card::frame_presentation;
use crate::design::media::extract::ExtractionService;
use crate::design::media::frame::{MediaFit, MediaFrame, MediaItem, MediaSource, MediaState};
use crate::design::media::viewer::{MediaViewer, ViewerOpenResult, ViewerOrigin};
use crate::design::toast::Toast;
use crate::design::{
    CheckboxField, EmptyState, EmptyStateVariant, InlineAlert, Row, SegmentedControl,
    SegmentedItem, StatusDot, StatusTone, action_button_sized, typography,
};
use crate::i18n::{localize_count, localize_error};
use crate::state::runtime::{run_task, runtime_unavailable};
use crate::state::{AppState, AppStateEvent};

const SECONDS_PER_DAY: i64 = 86_400;
const TRASH_INTEREST_OVERSCAN_ROWS: usize = 1;
const TRASH_THUMBNAIL_CACHE_BYTES: usize = 32 << 20;
const LIST_THUMBNAIL_SIDE: f32 = 40.;
const MAX_PATH_CHARS: usize = 26;
const SKELETON_IDS: [&str; 6] = [
    "project-trash-skeleton-one",
    "project-trash-skeleton-two",
    "project-trash-skeleton-three",
    "project-trash-skeleton-four",
    "project-trash-skeleton-five",
    "project-trash-skeleton-six",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrashFilter {
    #[default]
    All,
    Candidates,
    Media,
    Other,
}

impl TrashFilter {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::All => "project_trash.filter.all",
            Self::Candidates => "project_trash.filter.candidates",
            Self::Media => "project_trash.filter.media",
            Self::Other => "project_trash.filter.other",
        }
    }

    fn includes(self, entry: &TrashEntry) -> bool {
        match self {
            Self::All => true,
            Self::Candidates => trash_category(entry) == TrashCategory::Candidates,
            Self::Media => trash_category(entry) == TrashCategory::Media,
            Self::Other => trash_category(entry) == TrashCategory::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrashCategory {
    Candidates,
    Media,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrashDateGroup {
    Today,
    Yesterday,
    Earlier,
}

impl TrashDateGroup {
    const ALL: [Self; 3] = [Self::Today, Self::Yesterday, Self::Earlier];

    fn label_key(self) -> &'static str {
        match self {
            Self::Today => "project_trash.group.today",
            Self::Yesterday => "project_trash.group.yesterday",
            Self::Earlier => "project_trash.group.earlier",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Today => "today",
            Self::Yesterday => "yesterday",
            Self::Earlier => "earlier",
        }
    }
}

#[derive(Clone)]
struct TrashRowModel {
    entry: TrashEntry,
    asset_type: AssetType,
    title: SharedString,
    path: SharedString,
    removed: SharedString,
    caption: SharedString,
    meta_tooltip: SharedString,
    caption_warning: bool,
}

#[derive(Clone)]
enum TrashListRow {
    Header(TrashDateGroup),
    Entry(usize),
}

#[derive(Clone)]
struct TrashRowContext {
    panel: WeakEntity<ProjectTrashPanel>,
    thumbnail_cache: Entity<ThumbnailCache>,
    extraction: Entity<ExtractionService>,
    selected: Arc<HashSet<TrashId>>,
    focused: Option<TrashId>,
    panel_focused: bool,
    busy: bool,
}

#[derive(Clone, Copy)]
struct TrashRowClick {
    click_count: usize,
    modifiers: Modifiers,
}

type FocusNodeHandler = dyn Fn(app::NodeKey, &mut Window, &mut App);
type FocusPathHandler = dyn Fn(app::WorkspacePath, &mut Window, &mut App);

pub struct ProjectTrashPanel {
    app_state: Entity<AppState>,
    project: Option<PathBuf>,
    entries: Vec<TrashEntry>,
    used_bytes: u64,
    digest: String,
    load_generation: u64,
    selected: HashSet<TrashId>,
    focused: Option<TrashId>,
    anchor: Option<TrashId>,
    filter: TrashFilter,
    loading: bool,
    busy: bool,
    active: bool,
    notice: Option<SharedString>,
    error: Option<SharedString>,
    focus_handle: FocusHandle,
    window_handle: AnyWindowHandle,
    thumbnail_cache: Entity<ThumbnailCache>,
    extraction: Entity<ExtractionService>,
    grid_list: ListState,
    focus_node_handler: Option<Rc<FocusNodeHandler>>,
    focus_path_handler: Option<Rc<FocusPathHandler>>,
    _subscriptions: Vec<Subscription>,
}

impl ProjectTrashPanel {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle().tab_stop(true);
        let window_handle = window.window_handle();
        let project = app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        let handle = app_state.read(cx).handle().clone();
        let thumbnail_cache = cx.new(|cx| {
            ThumbnailCache::new(handle.clone(), TRASH_THUMBNAIL_CACHE_BYTES, cx)
        });
        let extraction = ExtractionService::ensure(cx, Some(handle));
        let subscription = cx.subscribe(&app_state, |this, _, event: &AppStateEvent, cx| {
            this.sync_project(cx);
            if this.active
                && matches!(
                    event,
                    AppStateEvent::ProjectChanged
                        | AppStateEvent::SnapshotReplaced
                        | AppStateEvent::TrashChanged
                )
            {
                this.refresh(cx);
            }
            cx.notify();
        });
        let cache_observation = cx.observe(&thumbnail_cache, |_, _, cx| cx.notify());
        let extraction_observation = cx.observe(&extraction, |_, _, cx| cx.notify());
        let mut panel = Self {
            app_state,
            project,
            entries: Vec::new(),
            used_bytes: 0,
            digest: String::new(),
            load_generation: 0,
            selected: HashSet::new(),
            focused: None,
            anchor: None,
            filter: TrashFilter::All,
            loading: false,
            busy: false,
            active: false,
            notice: None,
            error: None,
            focus_handle,
            window_handle,
            thumbnail_cache,
            extraction,
            grid_list: ListState::new(0, ListAlignment::Top, px(0.)),
            focus_node_handler: None,
            focus_path_handler: None,
            _subscriptions: vec![
                subscription,
                cache_observation,
                extraction_observation,
            ],
        };
        panel.sync_project(cx);
        panel
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub fn set_focus_node_handler(
        &mut self,
        handler: impl Fn(app::NodeKey, &mut Window, &mut App) + 'static,
    ) {
        self.focus_node_handler = Some(Rc::new(handler));
    }

    pub fn set_focus_path_handler(
        &mut self,
        handler: impl Fn(app::WorkspacePath, &mut Window, &mut App) + 'static,
    ) {
        self.focus_path_handler = Some(Rc::new(handler));
    }

    pub fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
        self.active = active;
        if active {
            self.refresh(cx);
        }
    }

    fn sync_project(&mut self, cx: &App) {
        let project = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        if project != self.project {
            self.project = project;
            self.clear_project_state();
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.sync_project(cx);
        if self.project.is_none() {
            self.clear_project_state();
            cx.notify();
            return;
        }
        self.load_generation = self.load_generation.wrapping_add(1);
        let generation = self.load_generation;
        let handle = self.app_state.read(cx).handle().clone();
        self.loading = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let receiver = run_task(handle.project_trash(TrashQuery::new()));
            let result = match receiver.await {
                Ok(result) => result,
                Err(_) => Err(runtime_unavailable()),
            };
            if let Err(error) = this.update(cx, |panel, cx| {
                if panel.load_generation != generation {
                    return;
                }
                panel.loading = false;
                match result {
                    Ok(page) => {
                        panel.entries = page.entries().to_vec();
                        panel.used_bytes = page.used_bytes();
                        panel.digest = page.digest().to_owned();
                        panel.error = None;
                        panel.prune_selection_to_entries();
                        panel.prune_selection_to_filter();
                    }
                    Err(error) => {
                        panel.error = Some(localize_error(&error).message.into());
                    }
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "trash refresh failed");
            }
        })
        .detach();
    }

    fn clear_project_state(&mut self) {
        self.load_generation = self.load_generation.wrapping_add(1);
        self.entries.clear();
        self.used_bytes = 0;
        self.digest.clear();
        self.selected.clear();
        self.focused = None;
        self.anchor = None;
        self.filter = TrashFilter::All;
        self.loading = false;
        self.busy = false;
        self.notice = None;
        self.error = None;
        self.grid_list.reset(0);
    }

    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub fn entry_ids(&self) -> Vec<TrashId> {
        self.entries
            .iter()
            .map(|entry| entry.id().clone())
            .collect()
    }

    pub fn used_bytes(&self) -> u64 {
        self.used_bytes
    }

    pub fn filter(&self) -> TrashFilter {
        self.filter
    }

    pub fn filter_count(&self, filter: TrashFilter) -> usize {
        self.entries
            .iter()
            .filter(|entry| filter.includes(entry))
            .count()
    }

    pub fn selected_count(&self) -> usize {
        self.selected.len()
    }

    pub fn selected_entry_id(&self) -> Option<&TrashId> {
        self.focused
            .as_ref()
            .filter(|id| self.selected.contains(*id))
            .or_else(|| self.selected.iter().next())
    }

    pub fn focused_entry_id(&self) -> Option<&TrashId> {
        self.focused.as_ref()
    }

    pub fn select_entry(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(entry) = self.entries.get(index) else {
            return;
        };
        let id = entry.id().clone();
        self.selected.clear();
        self.selected.insert(id.clone());
        self.focused = Some(id.clone());
        self.anchor = Some(id);
        cx.notify();
    }

    pub fn set_filter(&mut self, filter: TrashFilter, cx: &mut Context<Self>) {
        if self.filter == filter {
            return;
        }
        self.filter = filter;
        self.prune_selection_to_filter();
        cx.notify();
    }

    fn prune_selection_to_entries(&mut self) {
        let existing: HashSet<TrashId> = self.entries.iter().map(|entry| entry.id().clone()).collect();
        self.selected.retain(|id| existing.contains(id));
        self.focused = self.focused.take().filter(|id| existing.contains(id));
        self.anchor = self.anchor.take().filter(|id| existing.contains(id));
    }

    fn prune_selection_to_filter(&mut self) {
        let visible: HashSet<TrashId> = self
            .entries
            .iter()
            .filter(|entry| self.filter.includes(entry))
            .map(|entry| entry.id().clone())
            .collect();
        self.selected.retain(|id| visible.contains(id));
        self.focused = self.focused.take().filter(|id| visible.contains(id));
        self.anchor = self.anchor.take().filter(|id| visible.contains(id));
    }

    fn visible_ids(&self) -> Vec<TrashId> {
        ordered_visible_ids(&self.entries, self.filter, Local::now().date_naive())
    }

    fn selected_ids_in_order(&self) -> Vec<TrashId> {
        self.visible_ids()
            .into_iter()
            .filter(|id| self.selected.contains(id))
            .collect()
    }

    fn select_all_filtered(&mut self, cx: &mut Context<Self>) {
        let visible = self.visible_ids();
        if visible.is_empty() {
            return;
        }
        let first = visible.first().cloned();
        self.selected = visible.into_iter().collect();
        if self.anchor.is_none() {
            self.anchor = first.clone();
        }
        if self.focused.is_none() {
            self.focused = first;
        }
        cx.notify();
    }

    fn move_focus(&mut self, delta: isize, cx: &mut Context<Self>) {
        let ids = self.visible_ids();
        if ids.is_empty() {
            return;
        }
        let current = self
            .focused
            .as_ref()
            .and_then(|focused| ids.iter().position(|id| id == focused));
        let target = match current {
            Some(index) => {
                let next = index as isize + delta;
                if next < 0 || next >= ids.len() as isize {
                    return;
                }
                next as usize
            }
            None if delta < 0 => ids.len() - 1,
            None => 0,
        };
        let Some(id) = ids.get(target).cloned() else {
            return;
        };
        self.focused = Some(id.clone());
        if let Some(row) =
            row_index_for(&self.entries, self.filter, &id, Local::now().date_naive())
        {
            self.grid_list.scroll_to_reveal_item(row);
        }
        cx.notify();
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus_handle.is_focused(window) {
            return;
        }
        let key = event.keystroke.key.as_str();
        if key == "a"
            && event.keystroke.modifiers.secondary(cx)
            && !event.keystroke.modifiers.shift
            && !event.keystroke.modifiers.alt
        {
            cx.stop_propagation();
            self.select_all_filtered(cx);
            return;
        }
        if event.keystroke.modifiers.modified() {
            return;
        }
        match key {
            "left" | "right" => {
                cx.stop_propagation();
            }
            "up" => {
                cx.stop_propagation();
                self.move_focus(-1, cx);
            }
            "down" => {
                cx.stop_propagation();
                self.move_focus(1, cx);
            }
            "space" => {
                if let Some(id) = self.focused.clone() {
                    cx.stop_propagation();
                    self.preview_entry(id, window, cx);
                }
            }
            "enter" => {
                if !self.selected.is_empty() {
                    cx.stop_propagation();
                    self.restore_selected(cx);
                } else if let Some(id) = self.focused.clone() {
                    cx.stop_propagation();
                    self.restore_entry(id, cx);
                }
            }
            "delete" | "backspace" => {
                if !self.selected.is_empty() {
                    cx.stop_propagation();
                    self.confirm_delete_selected(window, cx);
                } else if let Some(id) = self.focused.clone() {
                    cx.stop_propagation();
                    self.confirm_purge_entries(vec![id], window, cx);
                }
            }
            _ => {}
        }
    }

    fn handle_row_click(
        &mut self,
        id: TrashId,
        click: TrashRowClick,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.entries.iter().any(|entry| entry.id() == &id) {
            return;
        }
        let previous_focus = self.focused.clone();
        self.focused = Some(id.clone());
        self.focus_handle.focus(window, cx);
        let double_click = click.click_count >= 2;
        if click.modifiers.shift {
            let visible = self.visible_ids();
            let anchor = self
                .anchor
                .clone()
                .or(previous_focus)
                .unwrap_or_else(|| id.clone());
            if let (Some(anchor_index), Some(target_index)) = (
                visible.iter().position(|visible_id| visible_id == &anchor),
                visible.iter().position(|visible_id| visible_id == &id),
            ) {
                let (start, end) = if anchor_index <= target_index {
                    (anchor_index, target_index)
                } else {
                    (target_index, anchor_index)
                };
                self.selected = visible[start..=end].iter().cloned().collect();
            } else {
                self.selected.clear();
                self.selected.insert(id.clone());
                self.anchor = Some(id.clone());
            }
        } else if click.modifiers.secondary(cx) {
            if !self.selected.remove(&id) {
                self.selected.insert(id.clone());
            }
            self.anchor = Some(id.clone());
        } else {
            self.selected.clear();
            self.selected.insert(id.clone());
            self.anchor = Some(id.clone());
        }
        if double_click {
            self.preview_entry(id, window, cx);
        }
        cx.notify();
    }

    fn entry_title(&self, entry: &TrashEntry, cx: &App) -> SharedString {
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        let file_name = SharedString::from(trash_file_name(entry.original_path().as_str()).to_owned());
        let Some(snapshot) = snapshot else {
            return file_name;
        };
        let Some(node) = entry.node() else {
            return file_name;
        };
        let Some(display_name) = node_display_name(snapshot.as_ref(), node) else {
            return file_name;
        };
        let Some(index) = entry.candidate_index() else {
            return file_name;
        };
        let number = crate::format::integer(i64::from(index) + 1);
        SharedString::from(format!("{display_name} · #{number}"))
    }

    fn preview_item(entry: &TrashEntry, title: SharedString) -> Option<MediaItem> {
        let asset_type = entry_asset_type(entry.original_path().as_str());
        if !matches!(
            asset_type,
            AssetType::Image | AssetType::Video | AssetType::Audio
        ) {
            return None;
        }
        let source = entry
            .file_path()
            .ok()
            .map(MediaSource::ProjectFile)
            .unwrap_or(MediaSource::Placeholder(MediaState::Missing));
        Some(MediaItem::new(
            ElementId::Name(format!("trash-preview-{}", entry.id().as_str()).into()),
            title,
            asset_type,
            source,
        ))
    }

    fn preview_entry(&mut self, id: TrashId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.entries.iter().find(|entry| entry.id() == &id).cloned() else {
            return;
        };
        let asset_type = entry_asset_type(entry.original_path().as_str());
        if !matches!(
            asset_type,
            AssetType::Image | AssetType::Video | AssetType::Audio
        ) {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let result = if asset_type == AssetType::Image {
            let mut items = Vec::new();
            let mut target_index = None;
            for visible in self.entries.iter().filter(|item| self.filter.includes(item)) {
                if entry_asset_type(visible.original_path().as_str()) != AssetType::Image {
                    continue;
                }
                let title = self.entry_title(visible, cx);
                if let Some(item) = Self::preview_item(visible, title) {
                    if visible.id() == &id {
                        target_index = Some(items.len());
                    }
                    items.push(item);
                }
            }
            let Some(index) = target_index else {
                return;
            };
            let Some(item) = items.get(index).cloned() else {
                return;
            };
            let mut origin = ViewerOrigin::new(
                item.id().clone(),
                Bounds::default(),
                self.focus_handle.clone(),
            );
            if let Some(presentation) = self.thumbnail_cache.read(cx).best_contained(&item) {
                origin = origin.thumbnail(presentation);
            }
            MediaViewer::open(handle, items, index, Some(origin), window, cx)
        } else {
            let title = self.entry_title(&entry, cx);
            let Some(item) = Self::preview_item(&entry, title) else {
                return;
            };
            let origin = ViewerOrigin::new(
                item.id().clone(),
                Bounds::default(),
                self.focus_handle.clone(),
            );
            MediaViewer::open(handle, vec![item], 0, Some(origin), window, cx)
        };
        if matches!(result, ViewerOpenResult::HostUnavailable) {
            Toast::error(t!("project_trash.preview_unavailable").into_owned()).push(window, cx);
        }
    }

    pub fn restore_entry(&mut self, id: TrashId, cx: &mut Context<Self>) {
        self.restore_entries(vec![id], cx);
    }

    pub fn restore_selected(&mut self, cx: &mut Context<Self>) {
        let ids = self.selected_ids_in_order();
        if ids.is_empty() {
            return;
        }
        self.restore_entries(ids, cx);
    }

    fn restore_entries(&mut self, ids: Vec<TrashId>, cx: &mut Context<Self>) {
        if self.busy || ids.is_empty() {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let project = self.project.clone();
        let window_handle = self.window_handle;
        let focus_node_handler = self.focus_node_handler.clone();
        let focus_path_handler = self.focus_path_handler.clone();
        let known_candidates: HashMap<TrashId, bool> = self
            .entries
            .iter()
            .map(|entry| (entry.id().clone(), restores_as_candidate(entry)))
            .collect();
        let batch = ids.len() > 1;
        self.busy = true;
        self.error = None;
        self.notice = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = handle.restore_trash_entries(ids).await;
            let toasts = match this.update(cx, |panel, cx| {
                if panel.project != project {
                    return Vec::new();
                }
                panel.busy = false;
                match result {
                    Ok(report) => {
                        panel.selected.clear();
                        panel.focused = None;
                        panel.anchor = None;
                        let snapshot = panel.app_state.read(cx).semantic_snapshot().cloned();
                        let report_toasts = restore_toasts(
                            report.outcomes(),
                            batch,
                            &known_candidates,
                            &snapshot,
                            &focus_node_handler,
                            &focus_path_handler,
                        );
                        panel.refresh(cx);
                        report_toasts
                    }
                    Err(error) => {
                        let message = localize_error(&error).message;
                        panel.error = Some(message.clone().into());
                        vec![Toast::error(message)]
                    }
                }
            }) {
                Ok(toasts) => toasts,
                Err(error) => {
                    logging::warn!(reason = ?error, "trash restore update failed");
                    return;
                }
            };
            push_toasts(window_handle, cx, toasts);
        })
        .detach();
    }

    pub fn confirm_purge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self
            .entries
            .iter()
            .map(|entry| entry.id().clone())
            .collect::<Vec<_>>();
        self.confirm_purge_entries(ids, window, cx);
    }

    pub fn confirm_delete_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.selected_ids_in_order();
        if ids.is_empty() {
            return;
        }
        self.confirm_purge_entries(ids, window, cx);
    }

    fn confirm_purge_entries(
        &mut self,
        ids: Vec<TrashId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.entries.is_empty() || self.busy || ids.is_empty() {
            return;
        }
        let ids_set: HashSet<&TrashId> = ids.iter().collect();
        let count = ids.len();
        let bytes = self
            .entries
            .iter()
            .filter(|entry| ids_set.contains(entry.id()))
            .map(TrashEntry::size)
            .fold(0u64, u64::saturating_add);
        let title = localize_count("project_trash.purge.title", count);
        let body = t!(
            "project_trash.purge.body",
            size = crate::format::size(bytes)
        )
        .into_owned();
        let panel = cx.entity();
        let panel_project = self.project.clone();
        let digest = self.digest.clone();
        window.open_app_dialog(cx, move |_, _| {
            let panel = panel.clone();
            let panel_project = panel_project.clone();
            let digest = digest.clone();
            let entries = ids.clone();
            AppDialog::new("project-trash-purge")
                .variant(DialogVariant::Destructive)
                .size(DialogSize::Small)
                .title(title.clone())
                .subtitle(body.clone())
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("project_trash.purge.confirm")),
                )
                .on_confirm(move |_, _, cx| {
                    panel.update(cx, |panel, cx| {
                        panel.purge_entries(
                            panel_project.clone(),
                            entries.clone(),
                            digest.clone(),
                            cx,
                        );
                    });
                    true
                })
        });
    }

    fn purge_entries(
        &mut self,
        panel_project: Option<PathBuf>,
        entries: Vec<TrashId>,
        digest: String,
        cx: &mut Context<Self>,
    ) {
        if self.busy || entries.is_empty() || self.project != panel_project {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let project = match handle.project_epoch() {
            Ok(epoch) => epoch.project().clone(),
            Err(error) => {
                self.error = Some(localize_error(&error).message.into());
                cx.notify();
                return;
            }
        };
        let approval = TrashPurgeApproval::new(project, entries, digest);
        self.busy = true;
        self.error = None;
        self.notice = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let receiver = run_task(handle.purge_project_trash(approval));
            let result = match receiver.await {
                Ok(result) => result,
                Err(_) => Err(runtime_unavailable()),
            };
            if let Err(error) = this.update(cx, |panel, cx| {
                if panel.project != panel_project {
                    return;
                }
                panel.busy = false;
                match result {
                    Ok(report) => {
                        let mut notice = t!(
                            "project_trash.purge.done",
                            size = crate::format::size(report.bytes())
                        )
                        .into_owned();
                        if !report.retained().is_empty() {
                            notice.push(' ');
                            notice.push_str(&localize_count(
                                "project_trash.purge.retained",
                                report.retained().len(),
                            ));
                        }
                        panel.notice = Some(notice.into());
                        panel.selected.clear();
                        panel.focused = None;
                        panel.anchor = None;
                        panel.refresh(cx);
                    }
                    Err(error) => {
                        panel.error = Some(localize_error(&error).message.into());
                    }
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "trash purge update failed");
            }
        })
        .detach();
    }
}

fn push_toasts(window_handle: AnyWindowHandle, cx: &mut gpui_kit::AsyncApp, toasts: Vec<Toast>) {
    if toasts.is_empty() {
        return;
    }
    cx.update(|cx| {
        if let Err(error) = window_handle.update(cx, move |_, window, cx| {
            for toast in toasts {
                toast.push(window, cx);
            }
        }) {
            logging::warn!(reason = ?error, "trash toast window unavailable");
        }
    });
}

fn restore_toasts(
    outcomes: &[app::TrashRestoreOutcome],
    batch: bool,
    known_candidates: &HashMap<TrashId, bool>,
    snapshot: &Option<Arc<app::SemanticSnapshot>>,
    focus_node_handler: &Option<Rc<FocusNodeHandler>>,
    focus_path_handler: &Option<Rc<FocusPathHandler>>,
) -> Vec<Toast> {
    if outcomes.is_empty() {
        return Vec::new();
    }
    if batch {
        let total = outcomes.len();
        let failed = outcomes
            .iter()
            .filter(|outcome| matches!(outcome, app::TrashRestoreOutcome::Failed { .. }))
            .count();
        let restored = total.saturating_sub(failed);
        let message = if failed == 0 {
            localize_count("project_trash.restore.batch", restored)
        } else {
            t!(
                "project_trash.restore.batch_partial",
                restored = crate::format::integer(restored as i64),
                total = crate::format::integer(total as i64),
                failed = crate::format::integer(failed as i64)
            )
            .into_owned()
        };
        let toast = if restored > 0 {
            Toast::success(message)
        } else {
            Toast::error(message)
        };
        return vec![toast];
    }
    outcomes
        .iter()
        .filter_map(|outcome| match outcome {
            app::TrashRestoreOutcome::ToCandidates { node, .. } => {
                let snapshot_ref = snapshot.as_deref();
                let node_name = key_display_name(snapshot_ref, node)
                    .unwrap_or_else(|| node.id().as_str().to_owned());
                let message = t!("project_trash.restore.to_candidates", node = node_name)
                    .into_owned();
                let handler = focus_node_handler.clone();
                let target = node.clone();
                Some(
                    Toast::success(message).action(
                        t!("project_trash.restore.show").into_owned(),
                        move |window: &mut Window, cx: &mut App| {
                            if let Some(handler) = &handler {
                                handler(target.clone(), window, cx);
                            }
                        },
                    ),
                )
            }
            app::TrashRestoreOutcome::ToPath { entry, path } => {
                let candidate = known_candidates.get(entry).copied().unwrap_or(false);
                let message = if candidate {
                    t!(
                        "project_trash.restore.orphaned",
                        path = path.as_str()
                    )
                    .into_owned()
                } else {
                    t!("project_trash.restored", path = path.as_str()).into_owned()
                };
                let handler = focus_path_handler.clone();
                let target = path.clone();
                Some(
                    Toast::success(message).action(
                        t!("project_trash.restore.show").into_owned(),
                        move |window: &mut Window, cx: &mut App| {
                            if let Some(handler) = &handler {
                                handler(target.clone(), window, cx);
                            }
                        },
                    ),
                )
            }
            app::TrashRestoreOutcome::Failed { error, .. } => {
                Some(Toast::error(localize_error(error).message))
            }
            _ => None,
        })
        .collect()
}

fn trash_file_name(path: &str) -> &str {
    path.rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(path)
}

fn path_display(path: &str) -> String {
    crate::format::middle_ellipsis(path, MAX_PATH_CHARS)
}

fn removed_time_label(removed_at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    crate::format::date_time(
        u64::try_from(removed_at.timestamp_millis()).unwrap_or_default(),
        u64::try_from(now.timestamp_millis()).unwrap_or_default(),
    )
}

fn deletes_time_label(expires_at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let time = crate::format::date_time(
        u64::try_from(expires_at.timestamp_millis()).unwrap_or_default(),
        u64::try_from(now.timestamp_millis()).unwrap_or_default(),
    );
    t!("project_trash.deletes_at", time = time).into_owned()
}

fn is_candidate_entry(entry: &TrashEntry) -> bool {
    matches!(
        entry.reason(),
        TrashReason::CandidateDiscarded
            | TrashReason::CandidateNotAdopted
            | TrashReason::TakeSuperseded
    ) || entry.candidate().is_some()
}

fn restores_as_candidate(entry: &TrashEntry) -> bool {
    matches!(
        entry.reason(),
        TrashReason::CandidateDiscarded | TrashReason::CandidateNotAdopted
    ) && entry.node().is_some()
        && entry.candidate_index().is_some()
}

fn trash_category(entry: &TrashEntry) -> TrashCategory {
    if is_candidate_entry(entry) {
        return TrashCategory::Candidates;
    }
    match entry_asset_type(entry.original_path().as_str()) {
        AssetType::Image | AssetType::Video | AssetType::Audio | AssetType::Model3d => {
            TrashCategory::Media
        }
        AssetType::Directory
        | AssetType::Document
        | AssetType::Other => TrashCategory::Other,
        _ => TrashCategory::Other,
    }
}

fn date_group(removed_at: DateTime<Utc>, today: NaiveDate) -> TrashDateGroup {
    let date = removed_at.with_timezone(&Local).date_naive();
    if date == today {
        TrashDateGroup::Today
    } else if date == today - chrono::Duration::days(1) {
        TrashDateGroup::Yesterday
    } else {
        TrashDateGroup::Earlier
    }
}

fn ordered_visible_ids(
    entries: &[TrashEntry],
    filter: TrashFilter,
    today: NaiveDate,
) -> Vec<TrashId> {
    let mut ids = Vec::new();
    for group in TrashDateGroup::ALL {
        ids.extend(
            entries
                .iter()
                .filter(|entry| {
                    filter.includes(entry) && date_group(entry.removed_at(), today) == group
                })
                .map(|entry| entry.id().clone()),
        );
    }
    ids
}

fn node_display_name(snapshot: &app::SemanticSnapshot, node: &str) -> Option<String> {
    let node = node.trim();
    if node.is_empty() {
        return None;
    }
    if let Some((scope, id)) = node.split_once("::")
        && let (Ok(scope), Ok(id)) = (
            app::SymbolScope::parse(scope),
            app::SymbolId::parse(id),
        )
        && let Some(row) = snapshot.core().row_in_scope(&scope, id.as_str())
    {
        return Some(row.display_name().to_owned());
    }
    if let Ok(id) = app::SymbolId::parse(node) {
        if let Some(row) = snapshot.core().generation_nodes().find(|row| row.root() == &id) {
            return Some(row.display_name().to_owned());
        }
        if let Some(row) = snapshot.resolve_row(node) {
            return Some(row.display_name().to_owned());
        }
    }
    None
}

fn key_display_name(snapshot: Option<&app::SemanticSnapshot>, node: &app::NodeKey) -> Option<String> {
    let snapshot = snapshot?;
    if let Some(row) = snapshot
        .core()
        .row_in_scope(node.scope(), node.id().as_str())
    {
        return Some(row.display_name().to_owned());
    }
    node_display_name(snapshot, &node.qualified_address())
}

fn build_trash_list(
    entries: &[TrashEntry],
    filter: TrashFilter,
    today: NaiveDate,
    snapshot: Option<&app::SemanticSnapshot>,
    now: DateTime<Utc>,
) -> (Arc<Vec<TrashRowModel>>, Arc<Vec<TrashListRow>>) {
    let mut models = Vec::new();
    let mut rows = Vec::new();
    for group in TrashDateGroup::ALL {
        let group_entries: Vec<&TrashEntry> = entries
            .iter()
            .filter(|entry| {
                filter.includes(entry) && date_group(entry.removed_at(), today) == group
            })
            .collect();
        if group_entries.is_empty() {
            continue;
        }
        rows.push(TrashListRow::Header(group));
        for entry in group_entries {
            models.push(row_model(entry, snapshot, now));
            rows.push(TrashListRow::Entry(models.len() - 1));
        }
    }
    (Arc::new(models), Arc::new(rows))
}

fn row_model(
    entry: &TrashEntry,
    snapshot: Option<&app::SemanticSnapshot>,
    now: DateTime<Utc>,
) -> TrashRowModel {
    let original_path = entry.original_path().as_str();
    let file_name = trash_file_name(original_path);
    let fallback_title = SharedString::from(file_name.to_owned());
    let title = entry
        .node()
        .and_then(|node| {
            let snapshot = snapshot?;
            let display_name = node_display_name(snapshot, node)?;
            let index = entry.candidate_index()?;
            let number = crate::format::integer(i64::from(index) + 1);
            Some(SharedString::from(format!("{display_name} · #{number}")))
        })
        .unwrap_or(fallback_title);
    let reason = reason_label(entry.reason());
    let (expiry, caption_warning) = expiry_caption(entry, now);
    let caption = SharedString::from(
        t!(
            "project_trash.row_meta",
            reason = reason.as_str(),
            size = crate::format::size(entry.size()),
            expiry = expiry.as_str()
        )
        .into_owned(),
    );
    let removed = SharedString::from(
        t!(
            "project_trash.removed_at",
            time = removed_time_label(entry.removed_at(), now)
        )
        .into_owned(),
    );
    let meta_tooltip = SharedString::from(
        deletes_time_label(entry.expires_at(), now),
    );
    TrashRowModel {
        entry: entry.clone(),
        asset_type: entry_asset_type(original_path),
        title,
        path: SharedString::from(original_path.to_owned()),
        removed,
        caption,
        meta_tooltip,
        caption_warning,
    }
}

fn row_index_for(
    entries: &[TrashEntry],
    filter: TrashFilter,
    target: &TrashId,
    today: NaiveDate,
) -> Option<usize> {
    let mut row = 0usize;
    for group in TrashDateGroup::ALL {
        let ids: Vec<&TrashId> = entries
            .iter()
            .filter(|entry| {
                filter.includes(entry) && date_group(entry.removed_at(), today) == group
            })
            .map(TrashEntry::id)
            .collect();
        if ids.is_empty() {
            continue;
        }
        row += 1;
        if let Some(position) = ids.iter().position(|id| *id == target) {
            return Some(row + position);
        }
        row += ids.len();
    }
    None
}

fn reason_label(reason: TrashReason) -> SharedString {
    match reason {
        TrashReason::Replaced => t!("project_trash.reason.replaced").into(),
        TrashReason::VariantRemoved => t!("project_trash.reason.variant_removed").into(),
        TrashReason::SourceDeleted => t!("project_trash.reason.source_deleted").into(),
        TrashReason::TakeSuperseded => t!("project_trash.reason.take_superseded").into(),
        TrashReason::CandidateNotAdopted => {
            t!("project_trash.reason.candidate_not_adopted").into()
        }
        TrashReason::CandidateDiscarded => {
            t!("project_trash.reason.candidate_discarded").into()
        }
        TrashReason::Manual => t!("project_trash.reason.manual").into(),
        TrashReason::Unknown => t!("project_trash.reason.unknown").into(),
        _ => t!("project_trash.reason.unknown").into(),
    }
}

fn remaining_days(expires_at: DateTime<Utc>, now: DateTime<Utc>) -> i64 {
    let seconds = (expires_at - now).num_seconds();
    if seconds <= 0 {
        seconds / SECONDS_PER_DAY
    } else {
        seconds.saturating_add(SECONDS_PER_DAY - 1) / SECONDS_PER_DAY
    }
}

fn expiry_caption(entry: &TrashEntry, now: DateTime<Utc>) -> (String, bool) {
    let days = remaining_days(entry.expires_at(), now);
    if days <= 0 {
        (t!("project_trash.cleans_soon").into_owned(), true)
    } else if days == 1 {
        (t!("project_trash.cleans_in_days_one").into_owned(), true)
    } else {
        let count = usize::try_from(days).unwrap_or(usize::MAX);
        (localize_count("project_trash.cleans_in_days", count), false)
    }
}

fn entry_asset_type(path: &str) -> AssetType {
    let extension = path
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "bmp" | "svg" => AssetType::Image,
        "mp4" | "webm" | "mov" => AssetType::Video,
        "mp3" | "wav" | "ogg" | "flac" | "m4a" | "weba" => AssetType::Audio,
        "glb" | "gltf" | "obj" | "fbx" | "stl" | "usdz" => AssetType::Model3d,
        "md" | "txt" | "csv" | "log" | "json" | "xml" | "html" | "css" | "js" | "ts" | "pdf" => {
            AssetType::Document
        }
        _ => AssetType::Other,
    }
}

fn trash_media_item(entry: &TrashEntry, title: SharedString) -> Option<MediaItem> {
    ProjectTrashPanel::preview_item(entry, title)
}

fn media_source_for_entry(entry: &TrashEntry) -> MediaSource {
    entry
        .file_path()
        .ok()
        .map(MediaSource::ProjectFile)
        .unwrap_or(MediaSource::Placeholder(MediaState::Missing))
}

fn trash_row_leading(
    model: &TrashRowModel,
    context: &TrashRowContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>().clone();
    let side = px(LIST_THUMBNAIL_SIDE);
    let frame_size = GeometrySize {
        width: side,
        height: side,
    };
    let thumbnail_id =
        ElementId::Name(format!("project-trash-thumbnail-{}", model.entry.id().as_str()).into());
    let source = media_source_for_entry(&model.entry);
    match model.asset_type {
        AssetType::Image => {
            let presentation = trash_media_item(&model.entry, model.title.clone()).map(|item| {
                let request = ThumbnailRequest::new(
                    item,
                    frame_size,
                    window.scale_factor(),
                    MediaFit::Cover,
                    DecodeTier::Thumbnail,
                );
                context.thumbnail_cache.read(cx).presentation(&request)
            });
            MediaFrame::new(thumbnail_id, source)
                .asset_type(AssetType::Image)
                .fit(MediaFit::Cover)
                .aspect(Some(1.))
                .paint_size(Some(frame_size))
                .corner_radius(theme.style.radius.xs)
                .when_some(presentation, MediaFrame::presentation)
                .into_any_element()
        }
        AssetType::Video => {
            let item = trash_media_item(&model.entry, model.title.clone());
            let (poster, failed) = match &item {
                Some(item) => {
                    let extraction = context.extraction.read(cx);
                    (extraction.poster(item), extraction.poster_failed(item))
                }
                None => (None, true),
            };
            let loading = poster.is_none() && !failed;
            let presentation = poster.as_ref().map(frame_presentation);
            MediaFrame::new(thumbnail_id, source)
                .asset_type(AssetType::Video)
                .fit(MediaFit::Cover)
                .aspect(Some(1.))
                .paint_size(Some(frame_size))
                .corner_radius(theme.style.radius.xs)
                .when_some(presentation, MediaFrame::presentation)
                .when(failed, |frame| frame.state(MediaState::PosterUnavailable))
                .when(loading, |frame| {
                    frame
                        .state(MediaState::Loading)
                        .show_state_icon(false)
                        .show_state_copy(false)
                })
                .into_any_element()
        }
        AssetType::Directory
        | AssetType::Audio
        | AssetType::Document
        | AssetType::Model3d
        | AssetType::Other
        | _ => {
            let (icon, category) = asset_type(model.asset_type);
            let icon_color = category.map_or(theme.colors.text.muted, |category| {
                theme.category(category)
            });
            div()
                .id(thumbnail_id)
                .test_support()
                .flex_shrink_0()
                .size(side)
                .rounded(theme.style.radius.xs)
                .bg(theme.colors.surface.sunken)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(icon)
                        .with_size(theme.style.size_metrics(Size::Medium).icon)
                        .text_color(icon_color),
                )
                .into_any_element()
        }
    }
}

fn trash_row_element(
    model: &TrashRowModel,
    context: &TrashRowContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>().clone();
    let size = Size::Small;
    let selected = context.selected.contains(model.entry.id());
    let focused = context.panel_focused && context.focused.as_ref() == Some(model.entry.id());
    let leading = trash_row_leading(model, context, window, cx);
    let entry_id = model.entry.id().clone();
    let title_tooltip = model.title.clone();
    let title = typography(
        div().w_full().min_w_0().truncate(),
        TypographyRole::Control,
        size,
        cx,
    )
    .font_weight(FontWeight::MEDIUM)
    .text_color(theme.colors.text.primary)
    .id(ElementId::Name(
        format!("project-trash-title-{}", entry_id.as_str()).into(),
    ))
    .tooltip(move |window, cx| Tooltip::new(title_tooltip.clone()).build(window, cx))
    .child(model.title.clone());
    let path_tooltip = model.path.clone();
    let path = typography(
        div().flex_1().min_w_0().truncate(),
        TypographyRole::Code,
        size,
        cx,
    )
    .text_color(theme.colors.text.secondary)
    .id(ElementId::Name(
        format!("project-trash-path-{}", entry_id.as_str()).into(),
    ))
    .tooltip(move |window, cx| Tooltip::new(path_tooltip.clone()).build(window, cx))
    .child(SharedString::from(path_display(model.path.as_str())));
    let removed = typography(div().flex_shrink_0(), TypographyRole::Caption, size, cx)
        .text_color(theme.colors.text.muted)
        .child(model.removed.clone());
    let meta_tooltip = model.meta_tooltip.clone();
    let caption = typography(
        div().w_full().min_w_0().truncate(),
        TypographyRole::Caption,
        size,
        cx,
    )
    .text_color(if model.caption_warning {
        theme.colors.status.warning
    } else {
        theme.colors.text.secondary
    })
    .id(ElementId::Name(
        format!("project-trash-meta-{}", entry_id.as_str()).into(),
    ))
    .tooltip(move |window, cx| Tooltip::new(meta_tooltip.clone()).build(window, cx))
    .child(model.caption.clone());
    let accessible_label = SharedString::from(format!(
        "{} · {} · {} · {}",
        model.title, model.path, model.caption, model.removed
    ));
    let row_id = SharedString::from(format!("project-trash-row-{}", entry_id.as_str()));
    let restore_id = SharedString::from(format!("project-trash-restore-{}", entry_id.as_str()));
    let delete_id = SharedString::from(format!("project-trash-delete-{}", entry_id.as_str()));
    let busy_reason = SharedString::from(t!("project_trash.busy_reason").into_owned());
    let restore_label = SharedString::from(t!("project_trash.restore_action").into_owned());
    let delete_label =
        SharedString::from(t!("project_trash.delete_permanently").into_owned());
    let busy = context.busy;
    let on_click = {
        let panel = context.panel.clone();
        let id = entry_id.clone();
        move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
            let click = TrashRowClick {
                click_count: event.click_count(),
                modifiers: event.modifiers(),
            };
            if let Some(panel) = panel.upgrade() {
                panel.update(cx, |panel, cx| {
                    panel.handle_row_click(id.clone(), click, window, cx);
                });
            }
        }
    };
    let on_restore = {
        let panel = context.panel.clone();
        let id = entry_id.clone();
        move |_: &ClickEvent, _window: &mut Window, cx: &mut App| {
            cx.stop_propagation();
            if let Some(panel) = panel.upgrade() {
                panel.update(cx, |panel, cx| {
                    panel.restore_entry(id.clone(), cx);
                });
            }
        }
    };
    let on_delete = {
        let panel = context.panel.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            cx.stop_propagation();
            if let Some(panel) = panel.upgrade() {
                panel.update(cx, |panel, cx| {
                    panel.confirm_purge_entries(vec![entry_id.clone()], window, cx);
                });
            }
        }
    };
    let restore = action_button_sized(restore_id, !busy, size, cx)
        .primary()
        .icon(Icon::new(concept(Concept::Restore)))
        .label(restore_label)
        .when(busy, |button| button.tooltip(busy_reason.clone()))
        .on_click(on_restore);
    let delete = action_button_sized(delete_id, !busy, size, cx)
        .danger()
        .outline()
        .icon(Icon::new(concept(Concept::Delete)))
        .label(delete_label)
        .when(busy, |button| button.tooltip(busy_reason))
        .on_click(on_delete);
    let row = Row::new(row_id)
        .with_size(size)
        .multiline()
        .leading(leading)
        .label(accessible_label)
        .hide_label()
        .child(
            v_flex()
                .w_full()
                .flex_1()
                .min_w_0()
                .gap(theme.style.space.field_detail_gap)
                .child(title)
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap(theme.style.space.control_gap)
                        .child(path)
                        .child(removed),
                )
                .child(caption),
        )
        .trailing_actions(
            h_flex()
                .items_center()
                .gap(theme.style.space.control_gap)
                .child(restore)
                .child(delete),
        )
        .selected(selected)
        .region_focused(context.panel_focused)
        .on_click(on_click);
    div()
        .w_full()
        .min_w_0()
        .rounded(theme.style.radius.sm)
        .when(focused, |wrapper| {
            wrapper.shadow(theme.focus_ring(
                FocusRingPlacement::Inset,
                theme.colors.surface.raised,
            ))
        })
        .child(row)
        .into_any_element()
}

fn visible_row_range_for_interest(
    list: &ListState,
    row_count: usize,
) -> Option<std::ops::Range<usize>> {
    if row_count == 0 || list.item_count() != row_count {
        return None;
    }
    let viewport = list.viewport_bounds();
    if viewport.size.width <= px(0.) || viewport.size.height <= px(0.) {
        return None;
    }
    let start = list.logical_scroll_top().item_ix.min(row_count);
    let mut visible_start = None;
    let mut visible_end = None;
    for row in start..row_count {
        let Some(bounds) = list.bounds_for_item(row) else {
            if visible_start.is_some() {
                break;
            }
            continue;
        };
        if bounds.bottom() <= viewport.top() {
            continue;
        }
        if bounds.top() >= viewport.bottom() {
            break;
        }
        visible_start.get_or_insert(row);
        visible_end = Some(row + 1);
    }
    let visible_start = visible_start?;
    let visible_end = visible_end?;
    Some(
        visible_start.saturating_sub(TRASH_INTEREST_OVERSCAN_ROWS)
            ..(visible_end + TRASH_INTEREST_OVERSCAN_ROWS).min(row_count),
    )
}

fn trash_interest_requests(
    rows: &[TrashListRow],
    models: &[TrashRowModel],
    range: std::ops::Range<usize>,
    scale: f32,
) -> (Vec<ThumbnailRequest>, Vec<MediaItem>) {
    let side = px(LIST_THUMBNAIL_SIDE);
    let mut image_requests = Vec::new();
    let mut extraction_items = Vec::new();
    let Some(rows) = rows.get(range) else {
        return (image_requests, extraction_items);
    };
    for row in rows {
        let TrashListRow::Entry(index) = row else {
            continue;
        };
        let Some(model) = models.get(*index) else {
            continue;
        };
        match model.asset_type {
            AssetType::Image => {
                if let Some(item) = trash_media_item(&model.entry, model.title.clone()) {
                    image_requests.push(ThumbnailRequest::new(
                        item,
                        GeometrySize {
                            width: side,
                            height: side,
                        },
                        scale,
                        MediaFit::Cover,
                        DecodeTier::Thumbnail,
                    ));
                }
            }
            AssetType::Video => {
                if let Some(item) = trash_media_item(&model.entry, model.title.clone()) {
                    extraction_items.push(item);
                }
            }
            AssetType::Directory
            | AssetType::Audio
            | AssetType::Document
            | AssetType::Model3d
            | AssetType::Other => {}
            _ => {}
        }
    }
    (image_requests, extraction_items)
}

fn skeleton_rows(theme: &AppTheme) -> AnyElement {
    let size = Size::Small;
    let side = px(LIST_THUMBNAIL_SIDE);
    let title_height = theme.style.typography(TypographyRole::Control, size).line_height;
    let caption_height = theme.style.typography(TypographyRole::Caption, size).line_height;
    let rows = SKELETON_IDS.iter().map(|id| {
        Row::new(SharedString::from(*id))
            .with_size(size)
            .multiline()
            .leading(
                Skeleton::new()
                    .w(side)
                    .h(side)
                    .rounded(theme.style.radius.xs),
            )
            .hide_label()
            .child(
                v_flex()
                    .w_full()
                    .flex_1()
                    .min_w_0()
                    .gap(theme.style.space.field_detail_gap)
                    .child(
                        Skeleton::new()
                            .w(relative(0.52))
                            .h(title_height)
                            .rounded(theme.style.radius.xs),
                    )
                    .child(
                        Skeleton::new()
                            .w(relative(0.6))
                            .h(caption_height)
                            .rounded(theme.style.radius.xs),
                    )
                    .child(
                        Skeleton::new()
                            .w(relative(0.34))
                            .h(caption_height)
                            .rounded(theme.style.radius.xs),
                    ),
            )
            .into_any_element()
    });
    v_flex().w_full().children(rows).into_any_element()
}

impl Render for ProjectTrashPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let region_focused = self.focus_handle.contains_focused(window, cx);
        let entry_count = self.entries.len();
        let loading = self.loading;
        let summary_key = if entry_count == 1 {
            "project_trash.summary_one"
        } else {
            "project_trash.summary"
        };
        let summary = if loading && entry_count == 0 {
            t!("project_trash.loading").into_owned()
        } else {
            t!(
                summary_key,
                count = crate::format::integer(entry_count as i64),
                size = crate::format::size(self.used_bytes)
            )
            .into_owned()
        };
        let now = Utc::now();
        let today = Local::now().date_naive();
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        let (models, rows) = build_trash_list(
            &self.entries,
            self.filter,
            today,
            snapshot.as_deref(),
            now,
        );
        let all_count = entry_count;
        let candidate_count = self.filter_count(TrashFilter::Candidates);
        let media_count = self.filter_count(TrashFilter::Media);
        let other_count = self.filter_count(TrashFilter::Other);
        let visible_ids = self.visible_ids();
        let all_selected =
            !visible_ids.is_empty() && visible_ids.iter().all(|id| self.selected.contains(id));
        let some_selected = visible_ids.iter().any(|id| self.selected.contains(id));
        let selected_count = self.selected.len();
        let busy = self.busy;
        let selected_arc = Arc::new(self.selected.clone());
        let context = TrashRowContext {
            panel: cx.entity().downgrade(),
            thumbnail_cache: self.thumbnail_cache.clone(),
            extraction: self.extraction.clone(),
            selected: selected_arc,
            focused: self.focused.clone(),
            panel_focused: region_focused,
            busy,
        };
        let rows_for_list = rows.clone();
        let rows_for_interest = rows.clone();
        let models_for_list = models.clone();
        let models_for_interest = models.clone();
        let context_for_list = context.clone();
        let list_for_interest = self.grid_list.clone();
        let list_for_layout = self.grid_list.clone();
        let cache_for_interest = self.thumbnail_cache.clone();
        let extraction_for_interest = self.extraction.clone();
        let root_weak = cx.entity().downgrade();
        let target_rows = rows.len();
        let error = self.error.clone();
        let notice = self.notice.clone();
        let has_entries = entry_count > 0;
        let retry = action_button_sized(
            "project-trash-retry",
            !loading && !busy,
            Size::Small,
            cx,
        )
        .label(t!("project_trash.retry"))
        .when(loading || busy, |button| {
            button.tooltip(t!("project_trash.busy_reason"))
        })
        .on_click(cx.listener(|this, _, _, cx| this.refresh(cx)));
        let purge_tooltip = if busy {
            Some(SharedString::from(t!("project_trash.busy_reason").into_owned()))
        } else if !has_entries {
            Some(SharedString::from(t!("project_trash.purge.empty_reason").into_owned()))
        } else {
            None
        };
        let filter_labels = [
            (
                TrashFilter::All,
                SharedString::from(
                    t!("project_trash.filter.all", count = crate::format::integer(all_count as i64))
                        .into_owned(),
                ),
                "project-trash-filter-all",
            ),
            (
                TrashFilter::Candidates,
                SharedString::from(
                    t!(
                        "project_trash.filter.candidates",
                        count = crate::format::integer(candidate_count as i64)
                    )
                    .into_owned(),
                ),
                "project-trash-filter-candidates",
            ),
            (
                TrashFilter::Media,
                SharedString::from(
                    t!(
                        "project_trash.filter.media",
                        count = crate::format::integer(media_count as i64)
                    )
                    .into_owned(),
                ),
                "project-trash-filter-media",
            ),
            (
                TrashFilter::Other,
                SharedString::from(
                    t!(
                        "project_trash.filter.other",
                        count = crate::format::integer(other_count as i64)
                    )
                    .into_owned(),
                ),
                "project-trash-filter-other",
            ),
        ];
        let filter = self
            .filter
            .clone();
        let segmented = filter_labels
            .into_iter()
            .fold(
                SegmentedControl::new("project-trash-filter", filter)
                    .small()
                    .full_width(true)
                    .on_change(cx.listener(|this, next: &TrashFilter, _, cx| {
                        this.set_filter(*next, cx);
                    })),
                |control, (value, label, id)| {
                    control.item(SegmentedItem::text(value, label).id(id))
                },
            );
        let select_all_tooltip = if visible_ids.is_empty() {
            Some(SharedString::from(t!("project_trash.select_none_reason").into_owned()))
        } else {
            None
        };
        let select_all = CheckboxField::new("project-trash-select-all", all_selected)
            .indeterminate(some_selected && !all_selected)
            .label(t!("project_trash.select_all"))
            .with_size(Size::Small)
            .disabled(visible_ids.is_empty())
            .when_some(select_all_tooltip, |checkbox, tooltip| checkbox.tooltip(tooltip))
            .on_change(cx.listener(|this, checked: &bool, _, cx| {
                if *checked {
                    this.select_all_filtered(cx);
                } else {
                    this.selected.clear();
                    this.focused = None;
                    this.anchor = None;
                    cx.notify();
                }
            }));
        let selected_summary = SharedString::from(
            t!(
                "design.selection.count",
                count = crate::format::integer(selected_count as i64)
            )
            .into_owned(),
        );
        let deselect = action_button_sized("project-trash-deselect", true, Size::Small, cx)
            .ghost()
            .label(t!("design.selection.deselect"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.selected.clear();
                this.focused = None;
                this.anchor = None;
                cx.notify();
            }));
        let restore_selected_label = SharedString::from(
            t!(
                "project_trash.restore_selected",
                count = crate::format::integer(selected_count as i64)
            )
            .into_owned(),
        );
        let restore_selected = action_button_sized(
            "project-trash-restore-selected",
            !busy,
            Size::Small,
            cx,
        )
        .primary()
        .icon(Icon::new(concept(Concept::Restore)))
        .label(restore_selected_label)
        .when(busy, |button| {
            button.tooltip(t!("project_trash.busy_reason"))
        })
        .on_click(cx.listener(|this, _, _, cx| this.restore_selected(cx)));
        let delete_selected = action_button_sized(
            "project-trash-delete-selected",
            !busy,
            Size::Small,
            cx,
        )
        .danger()
        .outline()
        .icon(Icon::new(concept(Concept::Delete)))
        .label(t!("project_trash.delete_permanently"))
        .when(busy, |button| {
            button.tooltip(t!("project_trash.busy_reason"))
        })
        .on_click(cx.listener(|this, _, window, cx| {
            this.confirm_delete_selected(window, cx);
        }));
        let empty_trash = action_button_sized(
            "project-trash-purge-all",
            !busy && has_entries,
            Size::Small,
            cx,
        )
        .danger()
        .outline()
        .icon(Icon::new(concept(Concept::Delete)))
        .label(t!("project_trash.purge.action"))
        .when_some(purge_tooltip, |button, tooltip| button.tooltip(tooltip))
        .on_click(cx.listener(|this, _, window, cx| {
            this.confirm_purge(window, cx);
        }));
        let actions = if selected_count > 0 {
            h_flex()
                .items_center()
                .gap(theme.style.space.control_gap)
                .child(restore_selected)
                .child(delete_selected)
                .into_any_element()
        } else {
            empty_trash.into_any_element()
        };
        let error_state = error.clone().filter(|_| !has_entries && !loading);
        let body: AnyElement = if loading && !has_entries {
            v_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(skeleton_rows(&theme))
                .into_any_element()
        } else if let Some(error) = error_state {
            v_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .items_center()
                .justify_center()
                .child(
                    InlineAlert::new("project-trash-error", error)
                        .tone(StatusTone::Danger)
                        .title(t!("project_trash.error.title"))
                        .action(retry),
                )
                .into_any_element()
        } else if !has_entries {
            v_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(
                    EmptyState::new(
                        "project-trash-empty",
                        Icon::new(concept(Concept::Delete)),
                        t!("project_trash.empty_title"),
                    )
                    .variant(EmptyStateVariant::Page)
                    .description(t!("project_trash.empty_body")),
                )
                .into_any_element()
        } else if models.is_empty() {
            v_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .justify_center()
                .child(
                    EmptyState::new(
                        "project-trash-no-matches",
                        Icon::new(concept(Concept::Search)),
                        t!("project_trash.no_matches_title"),
                    )
                    .variant(EmptyStateVariant::Inline)
                    .description(t!("project_trash.no_matches_body"))
                    .action(
                        action_button_sized(
                            "project-trash-show-all",
                            true,
                            Size::Small,
                            cx,
                        )
                        .label(t!("project_trash.show_all"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_filter(TrashFilter::All, cx);
                        })),
                    ),
                )
                .into_any_element()
        } else {
            let list_rows = rows_for_list;
            let list_models = models_for_list;
            let list_context = context_for_list;
            let list_theme = theme.clone();
            let list_size = size;
            let grid = list(self.grid_list.clone(), move |index, window, cx| {
                let Some(row) = list_rows.get(index) else {
                    return div().into_any_element();
                };
                match row {
                    TrashListRow::Header(group) => v_flex()
                        .id(ElementId::Name(
                            format!("project-trash-group-{}", group.key()).into(),
                        ))
                        .test_support()
                        .w_full()
                        .pt(list_theme.style.space.control_gap)
                        .pb(list_theme.style.space.control_gap * 0.5)
                        .child(
                            typography(
                                div(),
                                TypographyRole::Caption,
                                list_size,
                                cx,
                            )
                            .text_color(list_theme.colors.text.secondary)
                            .child(SharedString::from(
                                t!(group.label_key()).into_owned(),
                            )),
                        )
                        .into_any_element(),
                    TrashListRow::Entry(model_index) => {
                        let Some(model) = list_models.get(*model_index) else {
                            return div().into_any_element();
                        };
                        div()
                            .w_full()
                            .min_w_0()
                            .pb(list_theme.style.space.field_detail_gap)
                            .child(trash_row_element(
                                model,
                                &list_context,
                                window,
                                cx,
                            ))
                            .into_any_element()
                    }
                }
            });
            v_flex()
                .w_full()
                .flex_1()
                .min_h_0()
                .on_children_prepainted(move |_, window, cx| {
                    let Some(range) = visible_row_range_for_interest(
                        &list_for_interest,
                        rows_for_interest.len(),
                    ) else {
                        return;
                    };
                    let (requests, items) = trash_interest_requests(
                        rows_for_interest.as_slice(),
                        models_for_interest.as_slice(),
                        range,
                        window.scale_factor(),
                    );
                    let ids = items
                        .iter()
                        .map(|item| item.id().clone())
                        .collect::<Vec<_>>();
                    let cache = cache_for_interest.clone();
                    let extraction = extraction_for_interest.clone();
                    window.defer(cx, move |window, cx| {
                        if !cache.read(cx).matches_interest(&requests, &[]) {
                            cache.update(cx, |cache, cx| {
                                cache.replace_interest(requests, Vec::new(), window, cx);
                            });
                        }
                        extraction.update(cx, |extraction, cx| {
                            extraction.set_active("project-trash", ids, cx);
                            extraction.request_items(&items, cx);
                        });
                    });
                })
                .id("project-trash-grid")
                .child(grid.w_full().flex_1().min_h_0())
                .into_any_element()
        };
        let error_banner = error.filter(|_| has_entries).map(|error| {
            InlineAlert::new("project-trash-error", error)
                .tone(StatusTone::Danger)
                .title(t!("project_trash.error.title"))
                .action(
                    action_button_sized(
                        "project-trash-retry-banner",
                        !loading && !busy,
                        Size::Small,
                        cx,
                    )
                    .label(t!("project_trash.retry"))
                    .when(loading || busy, |button| {
                        button.tooltip(t!("project_trash.busy_reason"))
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                )
        });
        v_flex()
            .id("project-trash")
            .test_support()
            .size_full()
            .min_h_0()
            .gap(theme.style.space.section_gap)
            .track_focus(&self.focus_handle)
            .on_prepaint(move |_, window, cx| {
                let needs_update = list_for_layout.item_count() != target_rows;
                if !needs_update {
                    return;
                }
                let root_weak = root_weak.clone();
                let list_state = list_for_layout.clone();
                window.defer(cx, move |_, cx| {
                    if list_state.item_count() != target_rows {
                        let current = list_state.item_count();
                        if current == 0 || target_rows == 0 {
                            list_state.reset(target_rows);
                        } else {
                            list_state.splice(0..current, target_rows);
                        }
                        if let Some(panel) = root_weak.upgrade() {
                            panel.update(cx, |_, cx| cx.notify());
                        }
                    }
                });
            })
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(
                v_flex()
                    .w_full()
                    .gap(theme.style.space.control_gap)
                    .pb(theme.style.space.control_gap)
                    .border_b(theme.style.border.width)
                    .border_color(theme.border_hairline())
                    .child(
                        typography(div().w_full().min_w_0().truncate(), TypographyRole::Control, size, cx)
                            .text_color(theme.colors.text.primary)
                            .child(summary),
                    )
                    .child(
                        typography(div().w_full().min_w_0(), TypographyRole::Caption, size, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(t!("project_trash.retention_hint")),
                    )
                    .when(busy, |header| {
                        header.child(
                            h_flex()
                                .items_center()
                                .gap(theme.style.space.control_gap)
                                .child(StatusDot::new(StatusTone::Running))
                                .child(
                                    typography(div().min_w_0(), TypographyRole::Caption, size, cx)
                                        .text_color(theme.colors.text.secondary)
                                        .child(t!("project_trash.busy_status")),
                                ),
                        )
                    }),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap(theme.style.space.control_gap)
                    .child(segmented)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .flex_wrap()
                            .gap(theme.style.space.control_gap)
                            .child(
                                h_flex()
                                    .min_w_0()
                                    .items_center()
                                    .gap(theme.style.space.control_gap)
                                    .flex_wrap()
                                    .child(select_all)
                                    .when(selected_count > 0, |controls| {
                                        controls
                                            .child(
                                                typography(
                                                    div(),
                                                    TypographyRole::Caption,
                                                    size,
                                                    cx,
                                                )
                                                .text_color(theme.colors.text.secondary)
                                                .child(selected_summary),
                                            )
                                            .child(deselect)
                                    }),
                            )
                            .child(actions),
                    ),
            )
            .when_some(error_banner, |panel, banner| panel.child(banner))
            .when_some(notice, |panel, notice| {
                panel.child(
                    InlineAlert::new("project-trash-notice", notice).tone(StatusTone::Success),
                )
            })
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::{Duration as StdDuration, Instant};

    use app::test_support::TestAppHarness;
    use app::{
        AssetType, CreativeDefaults, FileRevision, MediaTrashCandidate, MediaTrashRequest,
        NewSemanticProject, TrashReason, WorkspacePath,
    };
    use chrono::DateTime;
    use chrono::Duration;
    use gpui_kit::component::Root;
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext, px, size};
    use rust_i18n::t;
    use theme::{ThemePreference, ThemeRegistry};

    use super::{
        ProjectTrashPanel, TrashDateGroup, date_group, entry_asset_type, path_display,
        remaining_days, removed_time_label,
    };
    use crate::design::toast::ToastLayer;
    use crate::state::AppState;

    fn wait_for_trash_ui(
        runtime: &tokio::runtime::Runtime,
        window: &mut VisualTestContext,
        mut ready: impl FnMut(&mut VisualTestContext) -> bool,
    ) {
        let deadline = Instant::now() + StdDuration::from_secs(30);
        loop {
            window.run_until_parked();
            if ready(window) {
                return;
            }
            assert!(Instant::now() < deadline, "trash UI condition was not reached");
            runtime.block_on(async {
                tokio::time::sleep(StdDuration::from_millis(5)).await;
            });
            std::thread::sleep(StdDuration::from_millis(5));
        }
    }

    #[test]
    fn entry_asset_type_classifies_a_trashed_path_by_extension() {
        assert_eq!(entry_asset_type("media/old.PNG"), AssetType::Image);
        assert_eq!(entry_asset_type("media/clip.mp4"), AssetType::Video);
        assert_eq!(entry_asset_type("media/voice.wav"), AssetType::Audio);
        assert_eq!(entry_asset_type("media/model.glb"), AssetType::Model3d);
        assert_eq!(entry_asset_type("docs/notes.md"), AssetType::Document);
        assert_eq!(entry_asset_type("media/archive.zip"), AssetType::Other);
        assert_eq!(entry_asset_type("media/no-extension"), AssetType::Other);
    }

    #[test]
    fn removed_time_label_uses_millisecond_timestamps() {
        let _locale = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let moment = DateTime::from_timestamp(1_772_000_000, 0).expect("moment");
        let label = removed_time_label(moment, moment);
        assert!(!label.is_empty());
        assert!(!label.contains("1970"));
    }

    #[test]
    fn path_display_elides_long_paths_but_keeps_the_file_name() {
        let path = "media/imports/very-long-folder-name/old-take.png";
        let label = path_display(path);
        assert!(label.contains('…'));
        assert!(label.ends_with("old-take.png"));
        assert_eq!(path_display("media/old.png"), "media/old.png");
    }

    #[test]
    fn translated_trash_metadata_uses_caption_typography() {
        let source = include_str!("project_trash.rs");
        let production = source.split("#[cfg(test)]").next().unwrap_or(source);
        assert!(!production.contains("TypographyRole::Metadata"));
    }

    #[test]
    fn remaining_days_rounds_partial_days_up() {
        let now = DateTime::from_timestamp(0, 0).expect("timestamp");
        assert_eq!(remaining_days(now + Duration::days(7), now), 7);
        assert_eq!(
            remaining_days(now + Duration::seconds(7 * 86_400 - 1), now),
            7
        );
        assert_eq!(remaining_days(now + Duration::seconds(86_400 + 1), now), 2);
        assert_eq!(remaining_days(now + Duration::seconds(86_400), now), 1);
        assert_eq!(remaining_days(now, now), 0);
        assert_eq!(remaining_days(now - Duration::seconds(1), now), 0);
        assert_eq!(remaining_days(now - Duration::days(1), now), -1);
        assert_eq!(remaining_days(now - Duration::days(8), now), -8);
    }

    #[test]
    fn restore_toasts_cover_candidate_orphan_failure_and_batch_outcomes() {
        use std::collections::HashMap;
        use std::rc::Rc;

        use app::{AppError, ErrorCode, NodeKey, SymbolId, SymbolScope, TrashId, TrashRestoreOutcome, WorkspacePath};

        use super::restore_toasts;

        let _locale = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let id_a = TrashId::parse("00000000-0000-4000-8000-000000000001").expect("trash id");
        let id_b = TrashId::parse("00000000-0000-4000-8000-000000000002").expect("trash id");
        let node = NodeKey::new(
            SymbolScope::Canvas(SymbolId::parse("main").expect("canvas")),
            SymbolId::parse("shot").expect("node"),
        );
        let handler: Rc<super::FocusNodeHandler> = Rc::new(|_, _, _| {});
        let path_handler: Rc<super::FocusPathHandler> = Rc::new(|_, _, _| {});
        let candidate_outcome = TrashRestoreOutcome::ToCandidates {
            entry: id_a.clone(),
            node: node.clone(),
        };
        let with_handler = restore_toasts(
            std::slice::from_ref(&candidate_outcome),
            false,
            &HashMap::new(),
            &None,
            &Some(handler.clone()),
            &None,
        );
        assert_eq!(with_handler.len(), 1);
        assert_eq!(with_handler[0].message_text(), "Back in shot's candidates");
        assert_eq!(with_handler[0].action_labels(), vec!["Show".to_owned()]);
        let without_handler = restore_toasts(
            std::slice::from_ref(&candidate_outcome),
            false,
            &HashMap::new(),
            &None,
            &None,
            &None,
        );
        assert_eq!(without_handler[0].action_labels(), vec!["Show".to_owned()]);

        let orphan_path = WorkspacePath::parse("media/outputs/orphan.png").expect("path");
        let mut candidates = HashMap::new();
        candidates.insert(id_a.clone(), true);
        let orphan = restore_toasts(
            &[TrashRestoreOutcome::ToPath {
                entry: id_a.clone(),
                path: orphan_path,
            }],
            false,
            &candidates,
            &None,
            &None,
            &Some(path_handler.clone()),
        );
        assert_eq!(
            orphan[0].message_text(),
            "Node was deleted — restored to Assets (media/outputs/orphan.png)"
        );
        assert_eq!(orphan[0].action_labels(), vec!["Show".to_owned()]);

        let normal_path = WorkspacePath::parse("media/imports/old.png").expect("path");
        let normal = restore_toasts(
            &[TrashRestoreOutcome::ToPath {
                entry: id_b.clone(),
                path: normal_path,
            }],
            false,
            &candidates,
            &None,
            &None,
            &Some(path_handler),
        );
        assert_eq!(normal[0].message_text(), "Restored “media/imports/old.png”");
        assert_eq!(normal[0].action_labels(), vec!["Show".to_owned()]);

        let failed = restore_toasts(
            &[TrashRestoreOutcome::Failed {
                entry: id_a.clone(),
                error: AppError::new(ErrorCode::from_static("project_model.media_purged")),
            }],
            false,
            &candidates,
            &None,
            &None,
            &None,
        );
        assert_eq!(
            failed[0].message_text(),
            "This media was permanently deleted and can no longer be restored."
        );

        let batch = restore_toasts(
            &[
                TrashRestoreOutcome::ToPath {
                    entry: id_b,
                    path: WorkspacePath::parse("media/imports/ok.png").expect("path"),
                },
                TrashRestoreOutcome::Failed {
                    entry: id_a,
                    error: AppError::new(ErrorCode::from_static("app.not_found")),
                },
            ],
            true,
            &candidates,
            &None,
            &None,
            &None,
        );
        assert_eq!(batch.len(), 1);
        assert_eq!(
            batch[0].message_text(),
            "Restored 1 of 2 items, 1 failed"
        );
    }

    #[gpui_kit::test]
    fn panel_restore_shows_restored_and_orphaned_candidate_toasts(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        crate::state::runtime::install(runtime.handle().clone());
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(handle.create_semantic_project(
                NewSemanticProject::new(directory.path().to_path_buf(), "Trash")
                    .with_creative_defaults(CreativeDefaults::default()),
            ))
            .expect("project created");
        runtime
            .block_on(async {
                let old_path = WorkspacePath::parse("media/imports/old.png").expect("path");
                let orphan_path =
                    WorkspacePath::parse("media/imports/orphan-take.png").expect("path");
                handle
                    .write_project_file(&old_path, "old image", None)
                    .await
                    .expect("old media written");
                handle
                    .write_project_file(&orphan_path, "orphan image", None)
                    .await
                    .expect("orphan media written");
                let old = MediaTrashCandidate::new(
                    old_path,
                    FileRevision::from_bytes(b"old image"),
                    TrashReason::Replaced,
                );
                handle
                    .trash_media(
                        MediaTrashRequest::new().with_candidate(old).without_undo(),
                        Default::default(),
                    )
                    .await
                    .expect("old media trashed");
                let orphan = MediaTrashCandidate::new(
                    orphan_path,
                    FileRevision::from_bytes(b"orphan image"),
                    TrashReason::CandidateNotAdopted,
                )
                .with_symbol("deleted-shot")
                .with_candidate("task-orphan:0");
                handle
                    .trash_media(
                        MediaTrashRequest::new()
                            .with_candidate(orphan)
                            .without_undo(),
                        Default::default(),
                    )
                    .await
                    .expect("orphan candidate trashed");
            });
        let _locale = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
            ToastLayer::register(cx);
        });
        let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let slot = Rc::new(RefCell::new(None));
        let slot_inner = slot.clone();
        let (_, window) = cx.add_window_view(move |window, cx| {
            let panel = cx.new(|cx| ProjectTrashPanel::new(state.clone(), window, cx));
            *slot_inner.borrow_mut() = Some(panel.clone());
            Root::new(panel, window, cx)
        });
        let panel = slot.borrow().clone().expect("trash panel");
        window.update(|window, cx| {
            window.resize(size(px(960.), px(720.)));
            window.bounds_changed(cx);
            panel.update(cx, |panel, cx| panel.set_active(true, cx));
            window.render_frame(cx);
        });
        wait_for_trash_ui(&runtime, window, |window| {
            window.update(|_, cx| panel.read(cx).entry_count() == 2)
        });
        let (old_id, orphan_id) = window.update(|_, cx| {
            let panel = panel.read(cx);
            let old = panel
                .entries
                .iter()
                .find(|entry| entry.original_path().as_str() == "media/imports/old.png")
                .expect("old entry")
                .id()
                .clone();
            let orphan = panel
                .entries
                .iter()
                .find(|entry| entry.original_path().as_str() == "media/imports/orphan-take.png")
                .expect("orphan entry")
                .id()
                .clone();
            (old, orphan)
        });
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| panel.restore_entry(old_id, cx));
        });
        let restored_label = t!("project_trash.restored", path = "media/imports/old.png")
            .into_owned();
        wait_for_trash_ui(&runtime, window, |window| {
            window.update(|window, cx| {
                window.render_frame(cx);
                window.try_find_by_label(&restored_label).is_some()
            })
        });
        window.cx
            .background_executor
            .advance_clock(StdDuration::from_millis(450));
        window.run_until_parked();
        let restored = runtime
            .block_on(handle.read_project_file(
                &WorkspacePath::parse("media/imports/old.png").expect("path"),
            ))
            .expect("restored media");
        assert_eq!(restored.as_slice(), b"old image");
        window.update(|_, cx| {
            panel.update(cx, |panel, cx| panel.restore_entry(orphan_id, cx));
        });
        let orphan_label = t!(
            "project_trash.restore.orphaned",
            path = "media/outputs/orphan-take.png"
        )
        .into_owned();
        wait_for_trash_ui(&runtime, window, |window| {
            window.update(|window, cx| {
                window.render_frame(cx);
                window.try_find_by_label(&orphan_label).is_some()
            })
        });
        let orphan_restored = runtime
            .block_on(handle.read_project_file(
                &WorkspacePath::parse("media/outputs/orphan-take.png").expect("path"),
            ))
            .expect("orphan restored media");
        assert_eq!(orphan_restored.as_slice(), b"orphan image");
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[test]
    fn date_group_buckets_today_yesterday_and_earlier() {
        let base = DateTime::from_timestamp(86_400 * 3, 0).expect("date");
        let today = base.with_timezone(&chrono::Local).date_naive();
        assert_eq!(date_group(base, today), TrashDateGroup::Today);
        let yesterday = base - Duration::days(1);
        assert_eq!(date_group(yesterday, today), TrashDateGroup::Yesterday);
        let earlier = base - Duration::days(8);
        assert_eq!(date_group(earlier, today), TrashDateGroup::Earlier);
    }
}
