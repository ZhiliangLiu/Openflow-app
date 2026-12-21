use std::collections::HashSet;
use std::path::PathBuf;
use std::str::from_utf8;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use app::CheckpointOrigin;
use app::CommitId;
use app::HistoryEntry;
use app::HistoryQuery;
use app::RestoreAction;
use app::RestoreMediaStatus;
use app::RestorePlan;
use app::RestoreTarget;
use app::WorkspacePath;
use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, Icon, Selectable as _, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::dialog::{
    AppDialog, AppDialogWindowExt, DialogActions, DialogSize, DialogVariant,
};
use crate::design::icons::{Concept, concept};
use crate::design::{
    DiffLine as ViewDiffLine, DiffLineTone as ViewDiffLineTone, DiffView, EmptyState,
    EmptyStateVariant, InlineAlert, InputField, Row, ScrollRegion, StatusBadge,
    StatusBadgeVariant, StatusTone, action_button, action_button_sized, typography,
};
use crate::format::{date_time, exact_timestamp, middle_ellipsis};
use crate::i18n::{localize_count, localize_error};
use crate::state::runtime::{run_task, runtime_unavailable};
use crate::state::{AppState, AppStateEvent};

const HISTORY_PAGE_LIMIT: usize = 50;
const MAX_DIFF_LINES: usize = 80;
const MAX_DIFF_LINE_CHARS: usize = 400;
const MAX_DIFF_SCAN_LINES: usize = 4000;
const MAX_AUTHOR_CHARS: usize = 24;
const MAX_CHANGE_PATH_CHARS: usize = 24;

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum HistoryRow {
    Entry(HistoryEntry),
    AutomaticRun {
        key: CommitId,
        count: usize,
        time: SystemTime,
    },
}

impl HistoryRow {
    fn matches(&self, selection: &HistorySelection) -> bool {
        match (self, selection) {
            (HistoryRow::Entry(entry), HistorySelection::Entry(commit)) => {
                entry.commit().id() == commit
            }
            (HistoryRow::AutomaticRun { key, .. }, HistorySelection::Run(run)) => key == run,
            (HistoryRow::Entry(_), HistorySelection::Run(_))
            | (HistoryRow::AutomaticRun { .. }, HistorySelection::Entry(_)) => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum HistorySelection {
    Entry(CommitId),
    Run(CommitId),
}

impl HistorySelection {
    fn commit(&self) -> &CommitId {
        match self {
            HistorySelection::Entry(commit) | HistorySelection::Run(commit) => commit,
        }
    }
}

pub fn history_rows(
    entries: &[HistoryEntry],
    expanded_runs: &HashSet<CommitId>,
) -> Vec<HistoryRow> {
    let mut rows = Vec::new();
    let mut index = 0;
    while index < entries.len() {
        if !entries[index].origin().is_automatic() {
            rows.push(HistoryRow::Entry(entries[index].clone()));
            index += 1;
            continue;
        }
        let mut end = index + 1;
        while end < entries.len() && entries[end].origin().is_automatic() {
            end += 1;
        }
        let count = end - index;
        if count == 1 {
            rows.push(HistoryRow::Entry(entries[index].clone()));
        } else {
            let key = entries[index].commit().id().clone();
            let time = entries[index].commit().time();
            rows.push(HistoryRow::AutomaticRun {
                key: key.clone(),
                count,
                time,
            });
            if expanded_runs.contains(&key) {
                rows.extend(entries[index..end].iter().cloned().map(HistoryRow::Entry));
            }
        }
        index = end;
    }
    rows
}

pub fn automatic_run_keys(entries: &[HistoryEntry]) -> HashSet<CommitId> {
    let mut keys = HashSet::new();
    let mut index = 0;
    while index < entries.len() {
        if !entries[index].origin().is_automatic() {
            index += 1;
            continue;
        }
        let mut end = index + 1;
        while end < entries.len() && entries[end].origin().is_automatic() {
            end += 1;
        }
        if end - index > 1 {
            keys.insert(entries[index].commit().id().clone());
        }
        index = end;
    }
    keys
}

fn run_key_containing<'a>(
    entries: impl IntoIterator<Item = (&'a CommitId, bool)>,
    commit: &CommitId,
) -> Option<CommitId> {
    let mut run_start = None;
    let mut run_len = 0;
    let mut run_contains = false;
    for (id, automatic) in entries {
        if automatic {
            if run_start.is_none() {
                run_start = Some(id);
            }
            run_len += 1;
            run_contains |= id == commit;
        } else {
            if run_len > 1 && run_contains {
                return run_start.cloned();
            }
            run_start = None;
            run_len = 0;
            run_contains = false;
        }
    }
    if run_len > 1 && run_contains {
        return run_start.cloned();
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DiffLineTone {
    Added,
    Removed,
    Context,
}

#[derive(Clone, Debug)]
struct DiffLine {
    tone: DiffLineTone,
    line: Option<u32>,
    text: String,
}

#[derive(Clone, Debug)]
struct DiffPreview {
    lines: Vec<DiffLine>,
    binary: bool,
    truncated: bool,
}

impl DiffPreview {
    fn binary() -> Self {
        Self {
            lines: Vec::new(),
            binary: true,
            truncated: false,
        }
    }
}

pub struct ProjectHistoryPanel {
    app_state: Entity<AppState>,
    project: Option<PathBuf>,
    entries: Vec<HistoryEntry>,
    next: Option<CommitId>,
    expanded_runs: HashSet<CommitId>,
    selected: Option<HistorySelection>,
    plan: Option<RestorePlan>,
    selected_change: Option<WorkspacePath>,
    diff: Option<DiffPreview>,
    checkpoint_title: Entity<InputState>,
    loading: bool,
    previewing: bool,
    restoring: bool,
    saving_checkpoint: bool,
    restored: Option<CommitId>,
    notice: Option<SharedString>,
    error: Option<SharedString>,
    active: bool,
    load_generation: u64,
    preview_generation: u64,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl ProjectHistoryPanel {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let checkpoint_title = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("project_history.checkpoint.placeholder").into_owned())
        });
        let focus_handle = cx.focus_handle().tab_stop(true);
        let project = app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        let mut panel = Self {
            app_state: app_state.clone(),
            project,
            entries: Vec::new(),
            next: None,
            expanded_runs: HashSet::new(),
            selected: None,
            plan: None,
            selected_change: None,
            diff: None,
            checkpoint_title,
            loading: false,
            previewing: false,
            restoring: false,
            saving_checkpoint: false,
            restored: None,
            notice: None,
            error: None,
            active: false,
            load_generation: 0,
            preview_generation: 0,
            focus_handle,
            _subscriptions: Vec::new(),
        };
        let subscription = cx.subscribe(&app_state, |this, _, event: &AppStateEvent, cx| {
            this.sync_project(cx);
            if this.active
                && matches!(
                    event,
                    AppStateEvent::ProjectChanged
                        | AppStateEvent::SnapshotReplaced
                        | AppStateEvent::RepositoryChanged
                )
            {
                this.refresh(cx);
            }
            cx.notify();
        });
        panel._subscriptions.push(subscription);
        let checkpoint_subscription = cx.subscribe_in(
            &panel.checkpoint_title,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.create_checkpoint(window, cx),
                InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
            },
        );
        panel._subscriptions.push(checkpoint_subscription);
        panel
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
        cx.notify();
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
        self.load_generation = self.load_generation.wrapping_add(1);
        self.sync_project(cx);
        if self.project.is_none() {
            self.clear_project_state();
            cx.notify();
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.load_generation;
        self.loading = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let receiver = run_task(handle.project_history(HistoryQuery::new(HISTORY_PAGE_LIMIT)));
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
                        panel.apply_page(&page);
                        if let Some(HistorySelection::Entry(commit)) = panel.selected.clone()
                            && panel.restored.is_none()
                        {
                            panel.start_preview(commit, cx);
                        }
                    }
                    Err(error) => {
                        panel.error = Some(localize_error(&error).message.into());
                    }
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "history refresh failed");
            }
        })
        .detach();
    }

    fn clear_project_state(&mut self) {
        self.load_generation = self.load_generation.wrapping_add(1);
        self.entries.clear();
        self.next = None;
        self.selected = None;
        self.plan = None;
        self.selected_change = None;
        self.diff = None;
        self.expanded_runs.clear();
        self.restored = None;
        self.notice = None;
        self.error = None;
        self.loading = false;
        self.previewing = false;
        self.restoring = false;
        self.saving_checkpoint = false;
        self.preview_generation = self.preview_generation.wrapping_add(1);
    }

    fn apply_page(&mut self, page: &app::HistoryPage) {
        self.entries = page.entries().to_vec();
        self.next = page.next().cloned();
        self.error = None;
        self.plan = None;
        self.selected_change = None;
        self.diff = None;
        self.previewing = false;
        self.preview_generation = self.preview_generation.wrapping_add(1);
        if let Some(selection) = self.selected.as_ref()
            && !self
                .entries
                .iter()
                .any(|entry| entry.commit().id() == selection.commit())
        {
            self.selected = None;
        }
    }

    pub fn load_more(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let Some(after) = self.next.clone() else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.load_generation;
        let project = self.project.clone();
        self.loading = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let receiver = run_task(
                handle.project_history(HistoryQuery::new(HISTORY_PAGE_LIMIT).with_after(after)),
            );
            let result = match receiver.await {
                Ok(result) => result,
                Err(_) => Err(runtime_unavailable()),
            };
            if let Err(error) = this.update(cx, |panel, cx| {
                if panel.load_generation != generation || panel.project != project {
                    return;
                }
                panel.loading = false;
                match result {
                    Ok(page) => {
                        panel.entries.extend(page.entries().iter().cloned());
                        panel.next = page.next().cloned();
                    }
                    Err(error) => {
                        panel.error = Some(localize_error(&error).message.into());
                    }
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "history page load failed");
            }
        })
        .detach();
    }

    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub fn visible_row_count(&self) -> usize {
        self.rows().len()
    }

    pub fn automatic_run_count(&self) -> usize {
        automatic_run_keys(&self.entries).len()
    }

    pub fn expand_automatic_runs(&mut self, cx: &mut Context<Self>) {
        self.expanded_runs = automatic_run_keys(&self.entries);
        cx.notify();
    }

    pub fn collapse_automatic_runs(&mut self, cx: &mut Context<Self>) {
        self.expanded_runs.clear();
        cx.notify();
    }

    fn selected_commit(&self) -> Option<&CommitId> {
        self.selected.as_ref().map(HistorySelection::commit)
    }

    pub fn plan(&self) -> Option<&RestorePlan> {
        self.plan.as_ref()
    }

    pub fn is_restored(&self) -> bool {
        self.restored.is_some()
    }

    pub fn set_checkpoint_title(
        &mut self,
        title: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.checkpoint_title.update(cx, |input, cx| {
            input.set_value(title, window, cx);
        });
        cx.notify();
    }

    fn rows(&self) -> Vec<HistoryRow> {
        history_rows(&self.entries, &self.expanded_runs)
    }

    fn toggle_run(&mut self, key: CommitId, cx: &mut Context<Self>) {
        if !self.expanded_runs.remove(&key) {
            self.expanded_runs.insert(key);
        }
        cx.notify();
    }

    fn move_selection(&mut self, step: isize, cx: &mut Context<Self>) {
        let rows = self.rows();
        if rows.is_empty() {
            return;
        }
        let current = self
            .selected
            .as_ref()
            .and_then(|selection| rows.iter().position(|row| row.matches(selection)));
        let index = match current {
            Some(index) if step < 0 => index.saturating_sub(1),
            Some(index) => (index + 1).min(rows.len() - 1),
            None => 0,
        };
        let Some(row) = rows.get(index) else {
            return;
        };
        match row {
            HistoryRow::Entry(entry) => {
                let commit = entry.commit().id().clone();
                self.select_commit(commit, cx);
            }
            HistoryRow::AutomaticRun { key, .. } => {
                self.selected = Some(HistorySelection::Run(key.clone()));
                self.plan = None;
                self.selected_change = None;
                self.diff = None;
                self.previewing = false;
                self.preview_generation = self.preview_generation.wrapping_add(1);
                cx.notify();
            }
        }
    }

    fn activate_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(HistorySelection::Run(key)) = self.selected.clone() {
            self.toggle_run(key, cx);
        }
    }

    pub fn select_entry(&mut self, index: usize, cx: &mut Context<Self>) {
        let commit = self
            .entries
            .get(index)
            .map(|entry| entry.commit().id().clone());
        if let Some(commit) = commit {
            self.select_commit(commit, cx);
        }
    }

    fn select_commit(&mut self, commit: CommitId, cx: &mut Context<Self>) {
        let run_key = run_key_containing(
            self.entries
                .iter()
                .map(|entry| (entry.commit().id(), entry.origin().is_automatic())),
            &commit,
        );
        if let Some(key) = run_key {
            self.expanded_runs.insert(key);
        }
        self.selected = Some(HistorySelection::Entry(commit.clone()));
        self.plan = None;
        self.selected_change = None;
        self.diff = None;
        self.restored = None;
        self.notice = None;
        self.error = None;
        self.start_preview(commit, cx);
    }

    fn start_preview(&mut self, commit: CommitId, cx: &mut Context<Self>) {
        self.previewing = true;
        self.preview_generation = self.preview_generation.wrapping_add(1);
        let generation = self.preview_generation;
        cx.notify();
        let handle = self.app_state.read(cx).handle().clone();
        let target = RestoreTarget::project(commit);
        cx.spawn(async move |this, cx| {
            let receiver = run_task(handle.preview_project_restore(target));
            let result = match receiver.await {
                Ok(result) => result,
                Err(_) => Err(runtime_unavailable()),
            };
            if let Err(error) = this.update(cx, |panel, cx| {
                if panel.preview_generation != generation {
                    return;
                }
                panel.previewing = false;
                match result {
                    Ok(plan) => panel.plan = Some(plan),
                    Err(error) => {
                        panel.error = Some(localize_error(&error).message.into());
                    }
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "history preview failed");
            }
        })
        .detach();
    }

    fn select_change(&mut self, path: WorkspacePath, cx: &mut Context<Self>) {
        self.diff = self
            .plan
            .as_ref()
            .and_then(|plan| plan.changes().iter().find(|change| change.path() == &path))
            .map(preview_diff);
        self.selected_change = Some(path);
        cx.notify();
    }

    pub fn create_checkpoint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.checkpoint_title.read(cx).value().trim().to_owned();
        if title.is_empty() || self.saving_checkpoint {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let project = self.project.clone();
        self.saving_checkpoint = true;
        self.notice = None;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let receiver = run_task(handle.checkpoint_project(title.clone()));
            let result = match receiver.await {
                Ok(result) => result,
                Err(_) => Err(runtime_unavailable()),
            };
            if let Err(error) = this.update_in(cx, |panel, window, cx| {
                if panel.project != project {
                    return;
                }
                panel.saving_checkpoint = false;
                match result {
                    Ok(Some(_)) => {
                        panel.notice = Some(
                            t!("project_history.checkpoint.created", title = title.clone())
                                .into_owned()
                                .into(),
                        );
                        panel.checkpoint_title.update(cx, |input, cx| {
                            input.set_value("", window, cx);
                        });
                        panel.refresh(cx);
                    }
                    Ok(None) => {
                        panel.notice = Some(
                            t!("project_history.checkpoint.unchanged")
                                .into_owned()
                                .into(),
                        );
                    }
                    Err(error) => {
                        panel.error = Some(localize_error(&error).message.into());
                    }
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "history checkpoint update failed");
            }
        })
        .detach();
    }

    fn confirm_restore_project(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(plan) = self.plan.as_ref() else {
            return;
        };
        let commit = plan.target().clone();
        let project = self.project.clone();
        let counts = change_counts(plan);
        let generation = self.preview_generation;
        let panel = cx.entity();
        window.open_app_dialog(cx, move |_, _| {
            let panel = panel.clone();
            let commit = commit.clone();
            let project = project.clone();
            project_restore_dialog(&commit, counts).on_confirm(move |_, _, cx| {
                panel.update(cx, |panel, cx| {
                    if panel.project == project
                        && panel.preview_generation == generation
                        && panel
                            .plan
                            .as_ref()
                            .is_some_and(|current| current.target() == &commit)
                    {
                        panel.restore_project(cx);
                    }
                });
                true
            })
        });
    }

    pub fn restore_project(&mut self, cx: &mut Context<Self>) {
        let Some(plan) = self.plan.clone() else {
            return;
        };
        if self.restoring {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let commit = plan.target().clone();
        let project = self.project.clone();
        self.restoring = true;
        self.error = None;
        self.notice = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = handle.restore_project(plan, Default::default()).await;
            if let Err(error) = this.update(cx, |panel, cx| {
                if panel.project != project {
                    return;
                }
                panel.restoring = false;
                match result {
                    Ok(_) => {
                        panel.restored = Some(commit.clone());
                        panel.plan = None;
                        panel.selected_change = None;
                        panel.diff = None;
                        panel.refresh(cx);
                    }
                    Err(error) => {
                        panel.error = Some(localize_error(&error).message.into());
                    }
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "history restore update failed");
            }
        })
        .detach();
    }

    fn confirm_restore_file(
        &mut self,
        path: WorkspacePath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(commit) = self.selected_commit().cloned() else {
            return;
        };
        let panel = cx.entity();
        let project = self.project.clone();
        let dialog_path = path.clone();
        window.open_app_dialog(cx, move |_, _| {
            let panel = panel.clone();
            let project = project.clone();
            let commit = commit.clone();
            let path = dialog_path.clone();
            let title = t!(
                "project_history.restore.file_title",
                path = dialog_path.as_str().to_owned()
            )
            .into_owned();
            AppDialog::new("project-history-restore-file")
                .variant(DialogVariant::Confirm)
                .size(DialogSize::Small)
                .title(title)
                .subtitle(t!("project_history.restore.file_body"))
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("project_history.restore.action")),
                )
                .on_confirm(move |_, _, cx| {
                    panel.update(cx, |panel, cx| {
                        panel.restore_file(project.clone(), commit.clone(), path.clone(), cx)
                    });
                    true
                })
        });
    }

    fn restore_file(
        &mut self,
        project: Option<PathBuf>,
        commit: CommitId,
        path: WorkspacePath,
        cx: &mut Context<Self>,
    ) {
        if self.restoring || self.project != project || self.selected_commit() != Some(&commit) {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let restored_commit = commit.clone();
        let task_project = project.clone();
        self.restoring = true;
        self.error = None;
        self.notice = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = async {
                let receiver = run_task(
                    handle.preview_project_restore(RestoreTarget::paths(commit, vec![path])),
                );
                let plan = match receiver.await {
                    Ok(result) => result?,
                    Err(_) => return Err(runtime_unavailable()),
                };
                handle.restore_project(plan, Default::default()).await
            }
            .await;
            if let Err(error) = this.update(cx, |panel, cx| {
                if panel.project != task_project {
                    return;
                }
                panel.restoring = false;
                match result {
                    Ok(_) => {
                        panel.restored = Some(restored_commit.clone());
                        panel.plan = None;
                        panel.selected_change = None;
                        panel.diff = None;
                        panel.refresh(cx);
                    }
                    Err(error) => {
                        panel.error = Some(localize_error(&error).message.into());
                    }
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "history file restore update failed");
            }
        })
        .detach();
    }

    pub fn create_restore_checkpoint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(commit) = self.restored.clone() else {
            return;
        };
        if self.saving_checkpoint {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let project = self.project.clone();
        self.saving_checkpoint = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let receiver = run_task(handle.checkpoint_after_restore(commit));
            let result = match receiver.await {
                Ok(result) => result,
                Err(_) => Err(runtime_unavailable()),
            };
            if let Err(error) = this.update_in(cx, |panel, _, cx| {
                if panel.project != project {
                    return;
                }
                panel.saving_checkpoint = false;
                match result {
                    Ok(Some(summary)) => {
                        panel.notice = Some(
                            t!(
                                "project_history.checkpoint.created",
                                title = summary.message().to_owned()
                            )
                            .into_owned()
                            .into(),
                        );
                        panel.restored = None;
                        panel.refresh(cx);
                    }
                    Ok(None) => {
                        panel.notice = Some(
                            t!("project_history.checkpoint.unchanged")
                                .into_owned()
                                .into(),
                        );
                        panel.restored = None;
                    }
                    Err(error) => {
                        panel.error = Some(localize_error(&error).message.into());
                    }
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "history restore checkpoint update failed");
            }
        })
        .detach();
    }
}

fn checkpoint_title(entry: &HistoryEntry) -> SharedString {
    let title = entry.commit().title();
    match entry.origin() {
        CheckpointOrigin::Initialize => t!("project_history.history.origin.initialize").into(),
        CheckpointOrigin::Manual => title
            .strip_prefix("Checkpoint: ")
            .map(|title| SharedString::from(title.to_owned()))
            .unwrap_or_else(|| SharedString::from(title.to_owned())),
        CheckpointOrigin::Automatic => match title {
            "Auto: before assistant edit" => {
                t!("project_history.history.trigger.before_assistant_edit").into()
            }
            "Auto: on close" => t!("project_history.history.trigger.on_close").into(),
            "Auto: on idle" => t!("project_history.history.trigger.on_idle").into(),
            "Auto: before cascade" => t!("project_history.history.trigger.before_cascade").into(),
            _ => t!("project_history.history.origin.automatic").into(),
        },
        CheckpointOrigin::Restore => t!(
            "project_history.history.origin.restore",
            commit = title
                .strip_prefix("Restore: ")
                .unwrap_or_default()
                .to_owned()
        )
        .into(),
        CheckpointOrigin::External => SharedString::from(title.to_owned()),
        _ => SharedString::from(title.to_owned()),
    }
}

fn checkpoint_icon(origin: CheckpointOrigin) -> IconName {
    match origin {
        CheckpointOrigin::Initialize => IconName::GitCommitHorizontal,
        CheckpointOrigin::Automatic => concept(Concept::History),
        CheckpointOrigin::Manual => IconName::GitCommitHorizontal,
        CheckpointOrigin::Restore => IconName::ArchiveRestore,
        CheckpointOrigin::External => IconName::GitBranch,
        _ => concept(Concept::History),
    }
}

fn system_time_millis(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|duration| u64::try_from(duration.as_millis()).ok())
        .unwrap_or_default()
}

fn time_label(time: SystemTime) -> String {
    date_time(
        system_time_millis(time),
        system_time_millis(SystemTime::now()),
    )
}

fn entry_time_tooltip(time: SystemTime) -> Option<SharedString> {
    exact_timestamp(system_time_millis(time)).map(|time| {
        SharedString::from(
            t!("project_history.history.entry_time_tooltip", time = time).into_owned(),
        )
    })
}

fn change_path_display(path: &WorkspacePath) -> String {
    middle_ellipsis(path.as_str(), MAX_CHANGE_PATH_CHARS)
}

fn author_label(name: &str) -> SharedString {
    let mut characters = name.chars();
    let label = characters
        .by_ref()
        .take(MAX_AUTHOR_CHARS)
        .collect::<String>();
    if characters.next().is_some() {
        SharedString::from(format!("{label}…"))
    } else {
        SharedString::from(label)
    }
}

fn preview_diff(change: &app::RestoreChange) -> DiffPreview {
    let before = match change.before_bytes() {
        Some(bytes) => match from_utf8(bytes) {
            Ok(text) => Some(text),
            Err(_) => return DiffPreview::binary(),
        },
        None => None,
    };
    let after = match change.after_bytes() {
        Some(bytes) => match from_utf8(bytes) {
            Ok(text) => Some(text),
            Err(_) => return DiffPreview::binary(),
        },
        None => None,
    };
    let before_lines = before
        .map(|text| text.lines().collect::<Vec<_>>())
        .unwrap_or_default();
    let after_lines = after
        .map(|text| text.lines().collect::<Vec<_>>())
        .unwrap_or_default();
    let mut preview = diff_lines(&before_lines, &after_lines);
    preview.truncated |=
        before_lines.len() > MAX_DIFF_SCAN_LINES || after_lines.len() > MAX_DIFF_SCAN_LINES;
    preview
}

fn clip_diff_line(line: &str) -> (String, bool) {
    match line.char_indices().nth(MAX_DIFF_LINE_CHARS) {
        Some((index, _)) => (line[..index].to_owned(), true),
        None => (line.to_owned(), false),
    }
}

fn push_diff_line(
    lines: &mut Vec<DiffLine>,
    tone: DiffLineTone,
    line: Option<u32>,
    text: &str,
    truncated: &mut bool,
) {
    if lines.len() >= MAX_DIFF_LINES {
        *truncated = true;
        return;
    }
    let (text, clipped) = clip_diff_line(text);
    *truncated |= clipped;
    lines.push(DiffLine {
        tone,
        line,
        text,
    });
}

fn diff_lines(before: &[&str], after: &[&str]) -> DiffPreview {
    let before = &before[..before.len().min(MAX_DIFF_SCAN_LINES)];
    let after = &after[..after.len().min(MAX_DIFF_SCAN_LINES)];
    let mut prefix = 0;
    while prefix < before.len() && prefix < after.len() && before[prefix] == after[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < before.len().saturating_sub(prefix)
        && suffix < after.len().saturating_sub(prefix)
        && before[before.len() - 1 - suffix] == after[after.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let removed = &before[prefix..before.len() - suffix];
    let added = &after[prefix..after.len() - suffix];
    let mut lines = Vec::new();
    let mut truncated = false;
    if prefix > 0
        && let Some(line) = before.get(prefix - 1)
    {
        push_diff_line(
            &mut lines,
            DiffLineTone::Context,
            u32::try_from(prefix).ok(),
            line,
            &mut truncated,
        );
    }
    for (offset, line) in removed.iter().enumerate() {
        if lines.len() >= MAX_DIFF_LINES {
            truncated = true;
            break;
        }
        push_diff_line(
            &mut lines,
            DiffLineTone::Removed,
            u32::try_from(prefix + offset + 1).ok(),
            line,
            &mut truncated,
        );
    }
    for (offset, line) in added.iter().enumerate() {
        if lines.len() >= MAX_DIFF_LINES {
            truncated = true;
            break;
        }
        push_diff_line(
            &mut lines,
            DiffLineTone::Added,
            u32::try_from(prefix + offset + 1).ok(),
            line,
            &mut truncated,
        );
    }
    if suffix > 0
        && let Some(line) = after.get(after.len() - suffix)
    {
        push_diff_line(
            &mut lines,
            DiffLineTone::Context,
            u32::try_from(after.len() - suffix + 1).ok(),
            line,
            &mut truncated,
        );
    }
    DiffPreview {
        lines,
        binary: false,
        truncated,
    }
}

fn change_tone(action: RestoreAction) -> StatusTone {
    match action {
        RestoreAction::Write => StatusTone::Info,
        RestoreAction::Delete => StatusTone::Danger,
        _ => StatusTone::Neutral,
    }
}

fn change_label(change: &app::RestoreChange) -> SharedString {
    match change.action() {
        RestoreAction::Delete => t!("project_history.history.change.deleted").into(),
        RestoreAction::Write if change.before().is_some() => {
            t!("project_history.history.change.modified").into()
        }
        RestoreAction::Write => t!("project_history.history.change.added").into(),
        _ => t!("project_history.history.change.modified").into(),
    }
}

fn change_counts(plan: &RestorePlan) -> (usize, usize, usize) {
    let mut added = 0;
    let mut modified = 0;
    let mut deleted = 0;
    for change in plan.changes() {
        match change.action() {
            RestoreAction::Delete => deleted += 1,
            RestoreAction::Write if change.before().is_none() => added += 1,
            RestoreAction::Write => modified += 1,
            _ => {}
        }
    }
    (added, modified, deleted)
}

fn media_counts(plan: &RestorePlan) -> (usize, usize, usize) {
    let mut from_trash = 0;
    let mut missing = 0;
    let mut conflicted = 0;
    for media in plan.media() {
        match media.status() {
            RestoreMediaStatus::Present => {}
            RestoreMediaStatus::FromTrash => from_trash += 1,
            RestoreMediaStatus::Missing => missing += 1,
            RestoreMediaStatus::Conflicted => conflicted += 1,
            _ => {}
        }
    }
    (from_trash, missing, conflicted)
}

fn has_restorable_changes(change_count: usize, media_from_trash: usize) -> bool {
    change_count > 0 || media_from_trash > 0
}

impl Render for ProjectHistoryPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let region_focused = self.focus_handle.contains_focused(window, cx);
        let rows = self.rows();
        let row_count = rows.len();
        let entry_count = self.entries.len();
        let selected = self.selected.clone();
        let selected_change = self.selected_change.clone();
        let selected_entry = selected.as_ref().and_then(|selection| match selection {
            HistorySelection::Entry(commit) => self
                .entries
                .iter()
                .find(|entry| entry.commit().id() == commit)
                .cloned(),
            HistorySelection::Run(_) => None,
        });
        let preview_target = selected_entry.as_ref().map(|entry| {
            SharedString::from(
                t!(
                    "project_history.history.preview_target",
                    title = checkpoint_title(entry).to_string(),
                    commit = entry.commit().id().short().to_owned()
                )
                .into_owned(),
            )
        });
        let saving_checkpoint = self.saving_checkpoint;
        let title_empty = self.checkpoint_title.read(cx).value().trim().is_empty();
        let checkpoint_enabled = !title_empty && !saving_checkpoint;
        let checkpoint_hint = if saving_checkpoint {
            t!("project_history.checkpoint.saving").into_owned()
        } else if title_empty {
            t!("project_history.checkpoint.disabled_hint").into_owned()
        } else {
            t!("project_history.checkpoint.action").into_owned()
        };
        let has_more = self.next.is_some();
        let restored = self.restored.clone();
        let plan = self.plan.clone();
        let has_plan = plan.is_some();
        let has_restored = restored.is_some();
        let error = self.error.clone();
        let has_error = error.is_some();
        let notice = self.notice.clone();
        let previewing = self.previewing;
        let restoring = self.restoring;
        let loading = self.loading;
        let diff = self.diff.clone();

        let mut expanded_run = false;
        let list_rows = rows
            .iter()
            .map(|row| match row {
                HistoryRow::AutomaticRun { key, count, time } => {
                    let expanded = self.expanded_runs.contains(key);
                    expanded_run = expanded;
                    history_run_row(
                        key,
                        *count,
                        *time,
                        expanded,
                        matches!(&selected, Some(HistorySelection::Run(run)) if run == key),
                        region_focused,
                        cx,
                    )
                }
                HistoryRow::Entry(entry) => {
                    let nested = expanded_run && entry.origin().is_automatic();
                    if !entry.origin().is_automatic() {
                        expanded_run = false;
                    }
                    let commit = entry.commit().id().clone();
                    let selected =
                        matches!(&selected, Some(HistorySelection::Entry(id)) if id == &commit);
                    history_entry_row(entry, selected, nested, region_focused, cx)
                }
            })
            .collect::<Vec<AnyElement>>();

        let changes = plan
            .as_ref()
            .map(|plan| {
                plan.changes()
                    .iter()
                    .map(|change| {
                        let selected = selected_change
                            .as_ref()
                            .is_some_and(|path| path == change.path());
                        history_change_row(change, selected, restoring, region_focused, cx)
                    })
                    .collect::<Vec<AnyElement>>()
            })
            .unwrap_or_default();

        let checkpoints_section = v_flex()
            .w_full()
            .gap(theme.style.space.field_detail_gap)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(theme.style.space.control_gap)
                    .child(
                        typography(div(), TypographyRole::PanelTitle, size, cx)
                            .text_color(theme.colors.text.primary)
                            .child(t!("project_history.history.heading")),
                    )
                    .child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(theme.colors.text.muted)
                            .child(localize_count(
                                "project_history.history.count",
                                entry_count,
                            )),
                    ),
            )
            .when(loading, |list| {
                list.child(
                    typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(theme.colors.text.muted)
                        .child(t!("project_history.history.loading")),
                )
            })
            .when(!loading && entry_count == 0 && !has_error, |list| {
                list.child(
                    EmptyState::new(
                        "project-history-empty",
                        Icon::new(concept(Concept::History)),
                        t!("project_history.history.empty_title"),
                    )
                    .variant(EmptyStateVariant::Inline)
                    .description(t!("project_history.history.empty_body")),
                )
            })
            .when(row_count > 0, |list| {
                list.children(list_rows).when(has_more, |list| {
                    list.child(
                        action_button("project-history-load-more", !loading, cx)
                            .ghost()
                            .label(t!("project_history.history.load_more"))
                            .when(loading, |button| {
                                button.tooltip(t!("project_history.history.loading"))
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.load_more(cx);
                            })),
                    )
                })
            });

        let preview_section = v_flex()
            .w_full()
            .gap(theme.style.space.control_gap)
            .child(
                typography(div(), TypographyRole::PanelTitle, size, cx)
                    .text_color(theme.colors.text.primary)
                    .child(t!("project_history.history.preview_heading")),
            )
            .when_some(preview_target, |detail, target| {
                detail.child(
                    typography(
                        div().w_full().min_w_0().whitespace_normal(),
                        TypographyRole::Caption,
                        size,
                        cx,
                    )
                    .text_color(theme.colors.text.secondary)
                    .child(target),
                )
            })
            .when(
                selected_entry.is_none() && !previewing && !has_plan && !has_restored,
                |detail| {
                    detail.child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(theme.colors.text.muted)
                            .child(t!("project_history.history.select_hint")),
                    )
                },
            )
            .when(previewing, |detail| {
                detail.child(
                    typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(theme.colors.text.muted)
                        .child(t!("project_history.history.preview_loading")),
                )
            })
            .when_some(plan.clone(), |detail, plan| {
                detail
                    .child(render_plan(&plan, cx))
                    .when(!changes.is_empty(), |detail| {
                        detail.child(render_change_list(changes, cx))
                    })
                    .when_some(diff.clone(), |detail, diff| {
                        detail.child(render_diff(&diff, selected_change.as_ref(), cx))
                    })
            })
            .when_some(restored.clone(), |detail, commit| {
                detail.child(
                    InlineAlert::new(
                        "project-history-restored",
                        t!(
                            "project_history.restore.done",
                            commit = commit.short().to_owned()
                        ),
                    )
                    .tone(StatusTone::Success)
                    .action(
                        action_button(
                            "project-history-restore-checkpoint",
                            !saving_checkpoint,
                            cx,
                        )
                        .label(t!("project_history.restore.checkpoint_action"))
                        .when(saving_checkpoint, |button| {
                            button.tooltip(t!(
                                "project_history.restore.checkpoint_loading"
                            ))
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.create_restore_checkpoint(window, cx);
                        })),
                    ),
                )
            });

        v_flex()
            .id("project-history")
            .test_support()
            .size_full()
            .min_h_0()
            .gap(theme.style.space.section_gap)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.modifiers.modified()
                    || this
                        .checkpoint_title
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window)
                {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "up" => {
                        this.move_selection(-1, cx);
                        cx.stop_propagation();
                    }
                    "down" => {
                        this.move_selection(1, cx);
                        cx.stop_propagation();
                    }
                    "enter" => {
                        this.activate_selected(cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(
                v_flex()
                    .gap(theme.style.space.field_label_gap)
                    .child(
                        typography(div(), TypographyRole::FieldLabel, size, cx)
                            .text_color(theme.colors.text.primary)
                            .child(t!("project_history.checkpoint.title")),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap(theme.style.space.control_gap)
                            .child(
                                div().flex_1().min_w_0().child(
                                    InputField::new(&self.checkpoint_title)
                                        .disabled(saving_checkpoint)
                                        .aria_label(
                                            t!("project_history.checkpoint.title").into_owned(),
                                        )
                                        .w_full(),
                                ),
                            )
                            .child(
                                action_button("project-history-checkpoint", checkpoint_enabled, cx)
                                    .when(checkpoint_enabled, |button| button.primary())
                                    .icon(Icon::new(concept(Concept::Add)))
                                    .label(t!("project_history.checkpoint.action"))
                                    .tooltip(checkpoint_hint)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.create_checkpoint(window, cx);
                                    })),
                            ),
                    ),
            )
            .when_some(error, |panel, error| {
                panel.child(
                    InlineAlert::new("project-history-error", error)
                        .tone(StatusTone::Danger)
                        .title(t!("project_history.error.title"))
                        .action(
                            action_button("project-history-retry", !loading, cx)
                                .label(t!("project_history.error.retry"))
                                .when(loading, |button| {
                                    button.tooltip(t!("project_history.history.loading"))
                                })
                                .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                        ),
                )
            })
            .when_some(notice, |panel, notice| {
                panel.child(
                    InlineAlert::new("project-history-notice", notice).tone(StatusTone::Success),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        ScrollRegion::new("project-history-scroll")
                            .restore_key("project-history-scroll")
                            .scrollbar(true)
                            .child(
                                v_flex()
                                    .w_full()
                                    .gap(theme.style.space.field_gap)
                                    .child(checkpoints_section)
                                    .when(entry_count > 0 || has_restored, |body| {
                                        body.child(
                                            div()
                                                .w_full()
                                                .h(theme.style.border.divider_width)
                                                .bg(theme.colors.border.subtle),
                                        )
                                        .child(preview_section)
                                    }),
                            ),
                    ),
            )
            .when_some(plan, |panel, plan| {
                panel.child(
                    v_flex()
                        .flex_shrink_0()
                        .w_full()
                        .child(render_restore(&plan, restoring, cx)),
                )
            })
    }
}

fn render_plan(plan: &RestorePlan, cx: &mut Context<ProjectHistoryPanel>) -> AnyElement {
    let theme = cx.global::<AppTheme>().clone();
    let size = theme.style.default_size;
    let (added, modified, deleted) = change_counts(plan);
    let (from_trash, missing, conflicted) = media_counts(plan);
    let has_changes = has_restorable_changes(added + modified + deleted, from_trash);
    let blocked = conflicted > 0;
    v_flex()
        .w_full()
        .gap(theme.style.space.control_gap)
        .child(
            typography(
                div().w_full().min_w_0().whitespace_normal(),
                TypographyRole::Caption,
                size,
                cx,
            )
            .text_color(theme.colors.text.secondary)
            .child(t!("project_history.history.preview_safety")),
        )
        .child(
            h_flex()
                .w_full()
                .items_center()
                .gap(theme.style.space.control_gap)
                .flex_wrap()
                .child(
                    StatusBadge::new(
                        if added > 0 {
                            StatusTone::Success
                        } else {
                            StatusTone::Neutral
                        },
                        localize_count("project_history.history.summary.added", added),
                    )
                    .variant(StatusBadgeVariant::Soft),
                )
                .child(
                    StatusBadge::new(
                        if modified > 0 {
                            StatusTone::Info
                        } else {
                            StatusTone::Neutral
                        },
                        localize_count("project_history.history.summary.modified", modified),
                    )
                    .variant(StatusBadgeVariant::Soft),
                )
                .child(
                    StatusBadge::new(
                        if deleted > 0 {
                            StatusTone::Danger
                        } else {
                            StatusTone::Neutral
                        },
                        localize_count("project_history.history.summary.deleted", deleted),
                    )
                    .variant(StatusBadgeVariant::Soft),
                ),
        )
        .when(!has_changes, |detail| {
            detail.child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(theme.colors.text.muted)
                    .child(t!("project_history.history.no_changes")),
            )
        })
        .when(deleted > 0, |detail| {
            detail.child(
                InlineAlert::new(
                    "project-history-deletion-warning",
                    localize_count("project_history.history.deletions_warning", deleted),
                )
                .tone(StatusTone::Warning),
            )
        })
        .when(from_trash > 0, |detail| {
            detail.child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(theme.colors.text.secondary)
                    .child(localize_count(
                        "project_history.history.media_from_trash",
                        from_trash,
                    )),
            )
        })
        .when(missing > 0, |detail| {
            detail.child(
                InlineAlert::new(
                    "project-history-media-missing",
                    localize_count("project_history.history.media_missing", missing),
                )
                .tone(StatusTone::Warning),
            )
        })
        .when(conflicted > 0, |detail| {
            detail.child(
                InlineAlert::new(
                    "project-history-media-conflict",
                    localize_count("project_history.history.media_conflicted", conflicted),
                )
                .tone(StatusTone::Danger),
            )
        })
        .when(blocked, |detail| {
            detail.child(
                InlineAlert::new(
                    "project-history-restore-conflict",
                    t!("project_history.restore.conflict"),
                )
                .tone(StatusTone::Danger),
            )
        })
        .into_any_element()
}

fn render_change_list(rows: Vec<AnyElement>, cx: &mut Context<ProjectHistoryPanel>) -> AnyElement {
    let theme = cx.global::<AppTheme>().clone();
    let size = theme.style.default_size;
    v_flex()
        .w_full()
        .bg(theme.colors.surface.panel)
        .border(theme.style.border.width)
        .border_color(theme.colors.border.subtle)
        .rounded(theme.style.radius.md)
        .overflow_hidden()
        .child(
            h_flex()
                .w_full()
                .px(theme.style.space.control_padding_x)
                .py(theme.style.space.control_gap)
                .child(
                    typography(div(), TypographyRole::FieldLabel, size, cx)
                        .text_color(theme.colors.text.secondary)
                        .child(t!("project_history.history.files_heading")),
                ),
        )
        .children(rows)
        .into_any_element()
}

fn project_restore_dialog(
    commit: &CommitId,
    (added, modified, deleted): (usize, usize, usize),
) -> AppDialog {
    AppDialog::new("project-history-restore-project")
        .variant(if deleted > 0 {
            DialogVariant::Destructive
        } else {
            DialogVariant::Confirm
        })
        .size(DialogSize::Small)
        .title(
            t!(
                "project_history.restore.project_title",
                commit = commit.short().to_owned()
            )
            .into_owned(),
        )
        .subtitle(
            t!(
                "project_history.restore.project_body",
                added = crate::format::integer(added as i64),
                modified = crate::format::integer(modified as i64),
                deleted = crate::format::integer(deleted as i64)
            )
            .into_owned(),
        )
        .actions(
            DialogActions::new()
                .cancel(t!("shell.action.cancel"))
                .primary(t!("project_history.restore.project_confirm")),
        )
}

fn render_restore(
    plan: &RestorePlan,
    restoring: bool,
    cx: &mut Context<ProjectHistoryPanel>,
) -> AnyElement {
    let theme = cx.global::<AppTheme>().clone();
    let size = theme.style.default_size;
    let (added, modified, deleted) = change_counts(plan);
    let (from_trash, _, conflicted) = media_counts(plan);
    let blocked = conflicted > 0;
    let destructive = deleted > 0;
    let has_changes = has_restorable_changes(added + modified + deleted, from_trash);
    let restore = {
        let button = action_button(
            "project-history-restore",
            !restoring && !blocked && has_changes,
            cx,
        )
        .icon(Icon::new(concept(Concept::Restore)))
        .label(t!("project_history.restore.project_action"))
        .when(!has_changes, |button| {
            button.tooltip(t!("project_history.history.no_changes"))
        })
        .when(blocked, |button| {
            button.tooltip(t!("project_history.restore.conflict"))
        })
        .when(restoring, |button| {
            button.tooltip(t!("project_history.restore.loading"))
        })
        .on_click(cx.listener(|this, _, window, cx| this.confirm_restore_project(window, cx)));
        if destructive {
            button.danger().outline()
        } else {
            button.primary()
        }
    };
    v_flex()
        .w_full()
        .gap(theme.style.space.control_gap)
        .child(
            div()
                .w_full()
                .h(theme.style.border.divider_width)
                .bg(theme.colors.border.subtle),
        )
        .child(
            v_flex()
                .w_full()
                .gap(theme.style.space.control_gap)
                .child(h_flex().w_full().child(restore))
                .when(restoring, |block| {
                    block.child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(theme.colors.text.muted)
                            .child(t!("project_history.restore.loading")),
                    )
                }),
        )
        .into_any_element()
}

fn history_run_row(
    key: &CommitId,
    count: usize,
    time: SystemTime,
    expanded: bool,
    selected: bool,
    region_focused: bool,
    cx: &mut Context<ProjectHistoryPanel>,
) -> AnyElement {
    let theme = cx.global::<AppTheme>().clone();
    let size = Size::Small;
    let key = key.clone();
    let icon = if expanded {
        IconName::ChevronUp
    } else {
        IconName::ChevronDown
    };
    let time_tooltip = entry_time_tooltip(time);
    let run_id = SharedString::from(format!("project-history-run-{}", key.as_str()));
    Row::new(run_id)
        .with_size(size)
        .leading(
            Icon::new(concept(Concept::History))
                .small()
                .text_color(theme.colors.text.muted),
        )
        .label(localize_count(
            "project_history.history.automatic_run",
            count,
        ))
        .trailing(
            h_flex()
                .items_center()
                .gap(theme.style.space.control_gap)
                .child(
                    typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(theme.colors.text.muted)
                        .id(ElementId::Name(
                            format!("project-history-run-time-{}", key.as_str()).into(),
                        ))
                        .when_some(time_tooltip, |label, tooltip| {
                            label.tooltip(move |window, cx| {
                                Tooltip::new(tooltip.clone()).build(window, cx)
                            })
                        })
                        .child(time_label(time)),
                )
                .child(Icon::new(icon).small().text_color(theme.colors.text.muted)),
        )
        .region_focused(region_focused)
        .selected(selected)
        .on_click(cx.listener(move |this, _, _, cx| this.toggle_run(key.clone(), cx)))
        .into_any_element()
}

fn history_entry_row(
    entry: &HistoryEntry,
    selected: bool,
    nested: bool,
    region_focused: bool,
    cx: &mut Context<ProjectHistoryPanel>,
) -> AnyElement {
    let theme = cx.global::<AppTheme>().clone();
    let size = Size::Small;
    let commit = entry.commit().id().clone();
    let row_id = SharedString::from(format!("project-history-entry-{}", commit.as_str()));
    let title = checkpoint_title(entry);
    let title_tooltip = title.clone();
    let author = author_label(entry.commit().author().name());
    let time = time_label(entry.commit().time());
    let time_tooltip = entry_time_tooltip(entry.commit().time());
    let short = entry.commit().id().short().to_owned();
    let head = entry.is_head();
    Row::new(row_id)
        .with_size(size)
        .depth(if nested { 1 } else { 0 })
        .multiline()
        .leading(
            Icon::new(checkpoint_icon(entry.origin()))
                .small()
                .text_color(theme.colors.text.muted),
        )
        .label(title.clone())
        .hide_label()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(theme.style.space.field_detail_gap)
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap(theme.style.space.control_gap)
                        .child(
                            typography(
                                div().flex_1().min_w_0().truncate(),
                                TypographyRole::Control,
                                size,
                                cx,
                            )
                            .text_color(theme.colors.text.primary)
                            .id(ElementId::Name(
                                format!("project-history-entry-title-{}", commit.as_str()).into(),
                            ))
                            .tooltip(move |window, cx| {
                                Tooltip::new(title_tooltip.clone()).build(window, cx)
                            })
                            .child(title),
                        )
                        .when(head, |line| {
                            line.child(
                                StatusBadge::new(
                                    StatusTone::Info,
                                    t!("project_history.history.head"),
                                )
                                .variant(StatusBadgeVariant::Soft),
                            )
                        }),
                )
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap(theme.style.space.control_gap)
                        .child(
                            typography(
                                div().flex_1().min_w_0().truncate(),
                                TypographyRole::Caption,
                                size,
                                cx,
                            )
                            .text_color(theme.colors.text.muted)
                            .id(ElementId::Name(
                                format!("project-history-entry-meta-{}", commit.as_str()).into(),
                            ))
                            .when_some(time_tooltip, |label, tooltip| {
                                label.tooltip(move |window, cx| {
                                    Tooltip::new(tooltip.clone()).build(window, cx)
                                })
                            })
                            .child(format!("{author} · {time}")),
                        )
                        .child(
                            typography(div().flex_shrink_0(), TypographyRole::Code, size, cx)
                                .text_color(theme.colors.text.muted)
                                .child(short),
                        ),
                ),
        )
        .region_focused(region_focused)
        .selected(selected)
        .on_click(cx.listener(move |this, _, _, cx| this.select_commit(commit.clone(), cx)))
        .into_any_element()
}

fn history_change_row(
    change: &app::RestoreChange,
    selected: bool,
    restoring: bool,
    region_focused: bool,
    cx: &mut Context<ProjectHistoryPanel>,
) -> AnyElement {
    let theme = cx.global::<AppTheme>().clone();
    let size = Size::Small;
    let path = change.path().clone();
    let path_tooltip = SharedString::from(path.as_str().to_owned());
    let path_display = SharedString::from(change_path_display(&path));
    let row_id = SharedString::from(format!("project-history-change-{}", path.as_str()));
    let restore_id =
        SharedString::from(format!("project-history-change-restore-{}", path.as_str()));
    let click_path = path.clone();
    let restore_path = path.clone();
    Row::new(row_id)
        .with_size(size)
        .multiline()
        .leading(
            Icon::new(concept(Concept::Document))
                .small()
                .text_color(theme.colors.text.muted),
        )
        .label(path.as_str().to_owned())
        .hide_label()
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap(theme.style.space.control_gap)
                .child(
                    typography(div().flex_1().min_w_0().truncate(), TypographyRole::Code, size, cx)
                        .text_color(theme.colors.text.primary)
                        .id(ElementId::Name(
                            format!("project-history-change-path-{}", path.as_str()).into(),
                        ))
                        .tooltip(move |window, cx| {
                            Tooltip::new(path_tooltip.clone()).build(window, cx)
                        })
                        .child(path_display),
                )
                .child(
                    StatusBadge::new(change_tone(change.action()), change_label(change))
                        .variant(StatusBadgeVariant::Soft),
                ),
        )
        .trailing_actions(
            action_button_sized(restore_id, !restoring, Size::Small, cx)
                .label(t!("project_history.restore.file_action"))
                .when(restoring, |button| {
                    button.tooltip(t!("project_history.restore.loading"))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.confirm_restore_file(restore_path.clone(), window, cx);
                })),
        )
        .reserve_trailing_actions()
        .region_focused(region_focused)
        .selected(selected)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.select_change(click_path.clone(), cx);
        }))
        .into_any_element()
}

fn render_diff(
    diff: &DiffPreview,
    path: Option<&WorkspacePath>,
    cx: &mut Context<ProjectHistoryPanel>,
) -> AnyElement {
    let theme = cx.global::<AppTheme>().clone();
    let size = Size::Small;
    let body: AnyElement = if diff.binary {
        typography(div(), TypographyRole::Caption, size, cx)
            .text_color(theme.colors.text.muted)
            .child(t!("project_history.diff.binary"))
            .into_any_element()
    } else {
        let lines = diff.lines.iter().map(|line| {
            let tone = match line.tone {
                DiffLineTone::Added => ViewDiffLineTone::Added,
                DiffLineTone::Removed => ViewDiffLineTone::Removed,
                DiffLineTone::Context => ViewDiffLineTone::Context,
            };
            ViewDiffLine::new(tone, line.line, line.text.clone(), 0)
        });
        DiffView::new("project-history-diff", lines)
            .with_size(size)
            .into_any_element()
    };
    v_flex()
        .w_full()
        .min_w_0()
        .gap(theme.style.space.field_detail_gap)
        .when_some(path, |preview, path| {
            preview.child(
                typography(
                    div().w_full().min_w_0().whitespace_normal(),
                    TypographyRole::FieldLabel,
                    size,
                    cx,
                )
                .text_color(theme.colors.text.secondary)
                .child(
                    t!(
                        "project_history.diff.heading",
                        path = path.as_str()
                    )
                    .into_owned(),
                ),
            )
        })
        .child(body)
        .when(diff.truncated, |preview| {
            preview.child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(theme.colors.text.muted)
                    .child(t!("project_history.diff.truncated")),
            )
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use app::{CommitId, WorkspacePath};

    use super::{DiffLineTone, change_path_display, diff_lines, run_key_containing};

    use crate::design::dialog::AppDialogWindowExt as _;
    use crate::i18n::{LocalePreference, scope_locale};
    use gpui_kit::component::{Root, WindowExt as _};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, IntoElement, Render, Styled as _, TestAppContext, Window, div,
    };

    struct RestoreHost;

    impl Render for RestoreHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }

    #[gpui_kit::test]
    fn cancelling_project_restore_never_submits(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
        });
        let (_, window) =
            cx.add_window_view(|window, cx| Root::new(cx.new(|_| RestoreHost), window, cx));
        for deleted in [0, 1] {
            let calls = std::rc::Rc::new(std::cell::Cell::new(0));
            let submitted = calls.clone();
            window.update(|window, cx| {
                window.open_app_dialog(cx, move |_, _| {
                    let submitted = submitted.clone();
                    super::project_restore_dialog(&commit_id('a'), (1, 2, deleted)).on_confirm(
                        move |_, _, _| {
                            submitted.set(submitted.get() + 1);
                            true
                        },
                    )
                });
            });
            window.run_until_parked();
            window.update(|window, cx| {
                window.draw(cx).clear(cx);
                assert!(window.has_active_dialog(cx));
                window.press("escape", cx);
            });
            window.run_until_parked();
            window.update(|window, cx| assert!(!window.has_active_dialog(cx)));
            assert_eq!(calls.get(), 0);
        }
    }

    fn commit_id(hex: char) -> CommitId {
        CommitId::parse(&hex.to_string().repeat(40)).expect("commit id")
    }

    #[test]
    fn run_key_containing_finds_the_run_for_a_member_commit() {
        let run = commit_id('a');
        let first = commit_id('b');
        let second = commit_id('c');
        let manual = commit_id('d');
        let entries = [
            (&run, true),
            (&first, true),
            (&second, true),
            (&manual, false),
        ];
        assert_eq!(run_key_containing(entries, &second), Some(run));
    }

    #[test]
    fn run_key_containing_ignores_a_commit_outside_the_run() {
        let run = commit_id('a');
        let member = commit_id('b');
        let manual = commit_id('c');
        let entries = [(&run, true), (&member, true), (&manual, false)];
        assert_eq!(run_key_containing(entries, &manual), None);
    }

    #[test]
    fn run_key_containing_returns_none_for_a_single_automatic_checkpoint() {
        let single = commit_id('a');
        let manual = commit_id('b');
        let entries = [(&single, true), (&manual, false)];
        assert_eq!(run_key_containing(entries, &single), None);
    }

    #[test]
    fn history_rows_nest_automatic_run_children_and_unify_section_headings() {
        let source = include_str!("project_history.rs");
        assert!(source.contains(".depth(if nested { 1 } else { 0 })"));
        assert!(source.contains(".when(checkpoint_enabled, |button| button.primary())"));
        assert!(source.contains("TypographyRole::FieldLabel"));
        let locales = include_str!("../../locales/project_history.yml");
        assert!(locales.contains("project_history.checkpoint.placeholder:\n  en: 'e.g. Episode 1 storyboard final'\n  zh-CN: '例如：第一集分镜定稿'"));
    }

    #[test]
    fn diff_keeps_a_context_line_around_the_change() {
        let preview = diff_lines(&["a", "b", "c"], &["a", "B", "c"]);
        assert!(!preview.binary);
        assert_eq!(preview.lines.len(), 4);
        assert_eq!(preview.lines[0].tone, DiffLineTone::Context);
        assert_eq!(preview.lines[0].line, Some(1));
        assert_eq!(preview.lines[1].tone, DiffLineTone::Removed);
        assert_eq!(preview.lines[1].line, Some(2));
        assert_eq!(preview.lines[2].tone, DiffLineTone::Added);
        assert_eq!(preview.lines[2].line, Some(2));
        assert_eq!(preview.lines[3].tone, DiffLineTone::Context);
        assert_eq!(preview.lines[3].line, Some(3));
    }

    #[test]
    fn restore_requires_file_changes_or_media_from_trash() {
        assert!(!super::has_restorable_changes(0, 0));
        assert!(super::has_restorable_changes(1, 0));
        assert!(super::has_restorable_changes(0, 1));
    }

    #[test]
    fn time_label_uses_millisecond_timestamps() {
        let _locale = scope_locale(LocalePreference::En, None);
        let moment = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_772_000_000);
        let label = super::time_label(moment);
        assert!(!label.is_empty());
        assert!(!label.contains("1970"));
    }

    #[test]
    fn change_path_display_keeps_the_file_name_when_elided() {
        let path =
            WorkspacePath::parse("entities/characters/a-very-long-file-name.xml").expect("path");
        let label = change_path_display(&path);
        assert!(label.contains('…'));
        assert!(label.ends_with("file-name.xml"));
        let short = WorkspacePath::parse("entities/inn.xml").expect("path");
        assert_eq!(change_path_display(&short), "entities/inn.xml");
    }

    #[test]
    fn diff_caps_the_rendered_lines() {
        let before = vec!["a"; 200];
        let after = vec!["b"; 200];
        let preview = diff_lines(&before, &after);
        assert!(preview.truncated);
        assert!(preview.lines.len() <= super::MAX_DIFF_LINES);
    }

    #[test]
    fn diff_clips_a_long_line_to_the_character_cap() {
        let long = "x".repeat(super::MAX_DIFF_LINE_CHARS + 20);
        let preview = diff_lines(&[long.as_str()], &[]);
        assert!(preview.truncated);
        assert_eq!(preview.lines.len(), 1);
        assert_eq!(
            preview.lines[0].text.chars().count(),
            super::MAX_DIFF_LINE_CHARS
        );
    }

    #[test]
    fn diff_clipping_keeps_unicode_lines_on_character_boundaries() {
        let long = "🎬".repeat(super::MAX_DIFF_LINE_CHARS + 10);
        let preview = diff_lines(&[], &[long.as_str()]);
        assert!(preview.truncated);
        assert_eq!(preview.lines.len(), 1);
        assert_eq!(
            preview.lines[0].text.chars().count(),
            super::MAX_DIFF_LINE_CHARS
        );
    }
}
