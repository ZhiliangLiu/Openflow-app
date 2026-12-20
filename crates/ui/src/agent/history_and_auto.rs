use std::ops::Range;
use std::rc::Rc;

use app::{AppError, AppHandle, SessionFile, SessionSummary};
use chrono::{DateTime, Local};
use gpui_kit::base::{Scrollbar, VirtualListScrollHandle, h_flex, v_flex, v_virtual_list};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    Disableable as _, Icon, Selectable as _, Sizable as _, Size as ControlSize,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::agent::panel::{AgentPanel, NewChat};
use crate::design::dialog::{
    AppDialog, AppDialogWindowExt, DialogActions, DialogSize, DialogVariant,
};
use crate::design::icons::{Concept, concept};
use crate::design::{
    AppMenu, AppMenuItem, EmptyState, EmptyStateVariant, IconButton, InlineAlert, Row, SearchField,
    StatusBadge, StatusBadgeVariant, StatusTone, action_button, typography,
};
use crate::i18n::localize_error;
use crate::state::{AppState, ErrorCenter};

pub struct AutomationSheet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HistoryGroup {
    Today,
    Yesterday,
    LastSevenDays,
    Older,
}

impl HistoryGroup {
    fn label(self) -> SharedString {
        match self {
            Self::Today => t!("agent.history.group.today").into_owned().into(),
            Self::Yesterday => t!("agent.history.group.yesterday").into_owned().into(),
            Self::LastSevenDays => t!("agent.history.group.last_seven_days")
                .into_owned()
                .into(),
            Self::Older => t!("agent.history.group.older").into_owned().into(),
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Today => "today",
            Self::Yesterday => "yesterday",
            Self::LastSevenDays => "last-seven-days",
            Self::Older => "older",
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum HistoryItem {
    Group(HistoryGroup),
    Session(usize),
}

const RENAME_MAX_CHARS: usize = 120;

struct RenameState {
    file: SessionFile,
    original: String,
    input: Entity<InputState>,
    restore_focus: Option<FocusHandle>,
    saving: bool,
    _subscription: Subscription,
}

pub struct HistoryView {
    app_state: Entity<AppState>,
    panel: WeakEntity<AgentPanel>,
    search: Entity<InputState>,
    focus: FocusHandle,
    scroll: VirtualListScrollHandle,
    sessions: Vec<SessionSummary>,
    highlighted: Option<SessionFile>,
    renaming: Option<RenameState>,
    loading: bool,
    error: Option<AppError>,
    refresh_generation: u64,
    session_generation: u64,
    refresh_task: Option<Task<()>>,
    forking: bool,
    fork_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl HistoryView {
    pub fn new(
        app_state: Entity<AppState>,
        panel: WeakEntity<AgentPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("agent.history.search").into_owned())
        });
        let subscription = cx.subscribe_in(&search, window, |this, _, event, _, cx| match event {
            InputEvent::Change => {
                this.highlighted = None;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.open_highlighted(cx),
            _ => {}
        });
        Self {
            app_state,
            panel,
            search,
            focus: cx.focus_handle(),
            scroll: VirtualListScrollHandle::new(),
            sessions: Vec::new(),
            highlighted: None,
            renaming: None,
            loading: false,
            error: None,
            refresh_generation: 0,
            session_generation: 0,
            refresh_task: None,
            forking: false,
            fork_task: None,
            _subscriptions: vec![subscription],
        }
    }

    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.refresh_generation = self.refresh_generation.wrapping_add(1);
        let generation = self.refresh_generation;
        let handle = self.app_state.read(cx).handle().clone();
        self.loading = true;
        self.error = None;
        cx.notify();
        self.refresh_task = Some(cx.spawn(async move |this, cx| {
            let result = handle.list_agent_sessions().await;
            if let Err(error) = this.update(cx, |view, cx| {
                if view.refresh_generation != generation {
                    return;
                }
                view.loading = false;
                match result {
                    Ok(sessions) => {
                        view.sessions = sessions;
                        view.error = None;
                    }
                    Err(error) => {
                        view.error = Some(error);
                    }
                }
                view.clamp_highlight();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "history view released before sessions loaded");
            }
        }));
    }

    pub(crate) fn reset(&mut self, cx: &mut Context<Self>) {
        self.refresh_generation = self.refresh_generation.wrapping_add(1);
        self.session_generation = self.session_generation.wrapping_add(1);
        self.refresh_task = None;
        self.forking = false;
        self.fork_task = None;
        self.sessions.clear();
        self.highlighted = None;
        self.renaming = None;
        self.loading = false;
        self.error = None;
        cx.notify();
    }

    pub(crate) fn snapshot_seed(
        &mut self,
        current: Option<SessionFile>,
        cx: &mut Context<Self>,
    ) -> SessionFile {
        let current = current.unwrap_or_default();
        let now = crate::snapshot::snapshot_now_millis() as i64;
        let day = 86_400_000;
        let summary = |file: Option<SessionFile>,
                       name: &str,
                       modified_ms: i64,
                       message_count: usize,
                       readonly: bool,
                       running: bool| {
            SessionSummary {
                file: file.unwrap_or_default(),
                session_id: app::SessionId::new(),
                name: Some(name.to_owned()),
                modified_ms,
                message_count,
                readonly,
                parent_file: None,
                running,
                run_id: None,
            }
        };
        self.refresh_generation = self.refresh_generation.wrapping_add(1);
        self.session_generation = self.session_generation.wrapping_add(1);
        self.refresh_task = None;
        self.loading = false;
        self.error = None;
        self.highlighted = None;
        self.sessions = vec![
            summary(
                Some(current.clone()),
                "雨夜推门的三个分镜",
                now - 4 * 60_000,
                6,
                false,
                false,
            ),
            summary(
                None,
                "青石板巷的追光方案",
                now - day - 60 * 60_000,
                12,
                false,
                true,
            ),
            summary(None, "客栈大厅调度", now - 3 * day, 9, true, false),
            summary(None, "开场镜头备选", now - 10 * day, 3, false, false),
        ];
        cx.notify();
        current
    }

    pub(crate) fn set_search(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let search = self.search.clone();
        search.update(cx, |input, cx| input.set_value(text, window, cx));
        self.highlighted = None;
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn sessions(&self) -> &[SessionSummary] {
        &self.sessions
    }

    pub(crate) fn renaming_input_for(&self, file: &SessionFile) -> Option<&Entity<InputState>> {
        self.renaming
            .as_ref()
            .filter(|rename| &rename.file == file)
            .map(|rename| &rename.input)
    }

    pub(crate) fn apply_session_name(
        &mut self,
        file: &SessionFile,
        name: SharedString,
        cx: &mut Context<Self>,
    ) {
        let name = name.to_string();
        let updated = self
            .sessions
            .iter_mut()
            .find(|summary| &summary.file == file)
            .is_some_and(|summary| {
                if summary.name.as_deref() == Some(name.as_str()) {
                    return false;
                }
                summary.name = Some(name.clone());
                true
            });
        if updated {
            cx.notify();
        }
    }

    #[cfg(test)]
    pub(crate) fn renaming_input(&self) -> Option<&Entity<InputState>> {
        self.renaming.as_ref().map(|rename| &rename.input)
    }

    #[cfg(test)]
    pub(crate) fn search_focus_handle(&self, cx: &App) -> FocusHandle {
        self.search.read(cx).focus_handle(cx)
    }

    #[cfg(test)]
    pub(crate) fn is_loaded(&self) -> bool {
        !self.loading && self.error.is_none()
    }

    #[cfg(test)]
    pub(crate) fn group_count(&self, cx: &App) -> usize {
        self.layout(cx)
            .iter()
            .filter(|item| matches!(item, HistoryItem::Group(_)))
            .count()
    }

    pub(crate) fn visible_sessions(&self, cx: &App) -> Vec<usize> {
        filtered_sessions(&self.sessions, self.search.read(cx).value().as_str())
    }

    fn clamp_highlight(&mut self) {
        if self
            .highlighted
            .as_ref()
            .is_some_and(|file| !self.sessions.iter().any(|summary| &summary.file == file))
        {
            self.highlighted = None;
        }
    }

    fn layout(&self, cx: &App) -> Vec<HistoryItem> {
        layout_items(&self.sessions, &self.visible_sessions(cx))
    }

    fn move_highlight(&mut self, delta: isize, cx: &mut Context<Self>) {
        let visible = self.visible_sessions(cx);
        if visible.is_empty() {
            self.highlighted = None;
            cx.notify();
            return;
        }
        let current = self.highlighted.as_ref().and_then(|file| {
            visible
                .iter()
                .position(|index| &self.sessions[*index].file == file)
        });
        let next = match current {
            Some(position) => (position as isize + delta)
                .clamp(0, visible.len().saturating_sub(1) as isize)
                as usize,
            None if delta < 0 => visible.len() - 1,
            None => 0,
        };
        let session = visible.get(next).copied();
        self.highlighted =
            session.and_then(|index| self.sessions.get(index).map(|summary| summary.file.clone()));
        if let Some(index) = session
            && let Some(item) = self
                .layout(cx)
                .iter()
                .position(|item| matches!(item, HistoryItem::Session(row) if *row == index))
        {
            self.scroll.scroll_to_item(item, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn open_highlighted(&mut self, cx: &mut Context<Self>) {
        let Some(file) = self.highlighted.clone() else {
            return;
        };
        self.open_file(file, cx);
    }

    #[cfg(test)]
    pub(crate) fn open_row(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(summary) = self.sessions.get(index) else {
            return;
        };
        let file = summary.file.clone();
        self.open_file(file, cx);
    }

    fn open_file(&mut self, file: SessionFile, cx: &mut Context<Self>) {
        let Some(panel) = self.panel.upgrade() else {
            return;
        };
        panel.update(cx, |panel, cx| panel.open_history_session(file, cx));
    }

    fn open_forked_session(&mut self, forked: app::ForkedSession, cx: &mut Context<Self>) {
        let Some(panel) = self.panel.upgrade() else {
            return;
        };
        panel.update(cx, |panel, cx| panel.open_forked_session(forked, cx));
    }

    fn start_rename(&mut self, file: SessionFile, window: &mut Window, cx: &mut Context<Self>) {
        if self.renaming.is_some() {
            return;
        }
        let Some(summary) = self
            .sessions
            .iter()
            .find(|summary| summary.file == file)
            .cloned()
        else {
            return;
        };
        if summary.running || summary.readonly {
            return;
        }
        let restore_focus = self.focus.clone();
        self.begin_rename(
            file,
            session_title(&summary).to_string(),
            Some(restore_focus),
            window,
            cx,
        );
    }

    pub(crate) fn start_header_rename(
        &mut self,
        file: SessionFile,
        title: SharedString,
        restore_focus: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.renaming.is_some() {
            return;
        }
        self.begin_rename(file, title.to_string(), restore_focus, window, cx);
    }

    fn begin_rename(
        &mut self,
        file: SessionFile,
        original: String,
        restore_focus: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let original: String = original.chars().take(RENAME_MAX_CHARS).collect();
        let prefill = original.clone();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(prefill.clone()));
        let range = 0..prefill.len();
        input.update(cx, |input, cx| input.set_selected_range(range, cx));
        let focus = input.read(cx).focus_handle(cx);
        let subscription =
            cx.subscribe_in(
                &input,
                window,
                |this, input, event, window, cx| match event {
                    InputEvent::Change => {
                        let value = input.read(cx).value().to_string();
                        let limited: String = value.chars().take(RENAME_MAX_CHARS).collect();
                        if limited != value {
                            input.update(cx, |input, cx| input.set_value(limited, window, cx));
                        }
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } | InputEvent::Blur => {
                        this.finish_rename(window, cx);
                    }
                    InputEvent::Focus => {}
                },
            );
        self.renaming = Some(RenameState {
            file,
            original,
            input,
            restore_focus,
            saving: false,
            _subscription: subscription,
        });
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(crate) fn clear_rename(&mut self, cx: &mut Context<Self>) {
        if self.renaming.as_ref().is_some_and(|rename| rename.saving) {
            return;
        }
        if self.renaming.take().is_some() {
            cx.notify();
        }
    }

    fn finish_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rename) = self.renaming.as_ref() else {
            return;
        };
        if rename.saving {
            return;
        }
        let value = rename.input.read(cx).value().to_string();
        let name = value.trim().to_string();
        let original = rename.original.clone();
        let file = rename.file.clone();
        let input = rename.input.clone();
        let restore_focus = rename.restore_focus.clone();
        if name.is_empty() || name.chars().count() > RENAME_MAX_CHARS || name == original.trim() {
            self.cancel_rename(window, cx);
            return;
        }
        if let Some(rename) = self.renaming.as_mut() {
            rename.saving = true;
        }
        cx.notify();
        let generation = self.session_generation;
        let handle = self.app_state.read(cx).handle().clone();
        let panel = self.panel.clone();
        cx.spawn(async move |this, cx| {
            let result = handle.rename_agent_session(&file, &name).await;
            let updated = this.update_in(cx, |view, window, cx| {
                if view.session_generation != generation {
                    return;
                }
                let input_focused = input.read(cx).focus_handle(cx).is_focused(window);
                if view
                    .renaming
                    .as_ref()
                    .is_some_and(|active| active.file == file)
                {
                    view.renaming = None;
                }
                match result {
                    Ok(snapshot) => {
                        let renamed = snapshot.name.unwrap_or_else(|| name.clone());
                        if let Some(summary) = view
                            .sessions
                            .iter_mut()
                            .find(|summary| summary.file == file)
                        {
                            summary.name = Some(renamed.clone());
                        }
                        if let Some(panel) = panel.upgrade() {
                            panel.update(cx, |panel, cx| {
                                panel.apply_session_rename(&file, SharedString::from(renamed), cx);
                            });
                        }
                    }
                    Err(error) => ErrorCenter::report("agent.history", error, cx),
                }
                if input_focused && let Some(focus) = restore_focus {
                    window.focus(&focus, cx);
                }
                cx.notify();
            });
            if let Err(error) = updated {
                logging::warn!(reason = ?error, "history view released before a rename finished");
            }
        })
        .detach();
    }

    pub(crate) fn cancel_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rename) = self.renaming.as_ref() else {
            return;
        };
        if rename.saving {
            return;
        }
        let focused = rename.input.read(cx).focus_handle(cx).is_focused(window);
        let restore_focus = rename.restore_focus.clone();
        self.renaming = None;
        if focused && let Some(focus) = restore_focus {
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.panel.upgrade() else {
            return;
        };
        panel.update(cx, |panel, cx| panel.close_history(window, cx));
    }

    fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.panel.upgrade() else {
            return;
        };
        panel.update(cx, |panel, cx| panel.new_chat(window, cx));
    }

    #[cfg(test)]
    pub(crate) fn confirm_delete_row(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(summary) = self.sessions.get(index) else {
            return;
        };
        if !can_delete(summary) {
            return;
        }
        let file = summary.file.clone();
        let generation = self.session_generation;
        let handle = self.app_state.read(cx).handle().clone();
        spawn_delete(cx.weak_entity(), handle, file, generation, cx);
    }

    pub(crate) fn fork_row(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(summary) = self.sessions.get(index) else {
            return;
        };
        if self.forking || !can_fork(summary) {
            return;
        }
        let file = summary.file.clone();
        let handle = self.app_state.read(cx).handle().clone();
        self.forking = true;
        cx.notify();
        self.fork_task = Some(cx.spawn(async move |this, cx| {
            let result = handle.fork_agent_session_at_end(&file).await;
            if let Err(error) = this.update(cx, |view, cx| {
                view.forking = false;
                match result {
                    Ok(forked) => view.open_forked_session(forked, cx),
                    Err(error) => ErrorCenter::report("agent.history", error, cx),
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "history view released before a fork finished");
            }
        }));
    }

    fn request_delete(
        &mut self,
        file: SessionFile,
        title: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.weak_entity();
        let generation = self.session_generation;
        let handle = self.app_state.read(cx).handle().clone();
        let epoch = handle.project_epoch().ok();
        window.open_app_dialog(cx, move |_, _| {
            let view = view.clone();
            let handle = handle.clone();
            let epoch = epoch.clone();
            let file = file.clone();
            AppDialog::new("agent-history-delete")
                .variant(DialogVariant::Destructive)
                .size(DialogSize::Small)
                .title(t!("agent.history.delete_title", name = title.clone()))
                .subtitle(t!("agent.history.delete_body"))
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("agent.history.delete")),
                )
                .on_confirm(move |_, _, cx| {
                    let still_current = handle.project_epoch().ok() == epoch
                        && view
                            .upgrade()
                            .is_some_and(|entity| entity.read(cx).session_generation == generation);
                    if still_current {
                        spawn_delete(view.clone(), handle.clone(), file.clone(), generation, cx);
                    }
                    true
                })
        });
    }

    fn finish_delete(
        &mut self,
        file: SessionFile,
        generation: u64,
        result: Result<(), AppError>,
        cx: &mut Context<Self>,
    ) {
        if self.session_generation != generation {
            return;
        }
        match result {
            Ok(()) => {
                if self
                    .renaming
                    .as_ref()
                    .is_some_and(|active| active.file == file)
                {
                    self.renaming = None;
                }
                self.sessions.retain(|summary| summary.file != file);
                self.clamp_highlight();
                let open_file = self
                    .panel
                    .upgrade()
                    .and_then(|panel| panel.read(cx).current_file());
                if open_file.as_ref() == Some(&file)
                    && let Some(panel) = self.panel.upgrade()
                {
                    panel.update(cx, |panel, cx| panel.start_new_chat(cx));
                }
                self.refresh(cx);
            }
            Err(error) => ErrorCenter::report("agent.history", error, cx),
        }
    }

    fn render_item(
        &mut self,
        item: HistoryItem,
        current_file: Option<SessionFile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match item {
            HistoryItem::Group(group) => self.render_group(group, cx),
            HistoryItem::Session(session_index) => {
                self.render_session(session_index, current_file, window, cx)
            }
        }
    }

    fn render_group(&self, group: HistoryGroup, cx: &App) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        div()
            .id(ElementId::Name(SharedString::from(format!(
                "agent-history-group-{}",
                group.key()
            ))))
            .flex()
            .items_end()
            .w_full()
            .h(theme
                .style
                .size_metrics(theme.style.default_size)
                .table_row_height)
            .px(theme.style.space.panel_padding)
            .pb(theme.style.space.control_gap)
            .child(
                typography(div(), TypographyRole::Eyebrow, theme.style.default_size, cx)
                    .text_color(theme.colors.text.muted)
                    .child(group.label()),
            )
            .into_any_element()
    }

    fn render_session(
        &mut self,
        session_index: usize,
        current_file: Option<SessionFile>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(summary) = self.sessions.get(session_index).cloned() else {
            return div().into_any_element();
        };
        session_row(
            &summary,
            current_file.as_ref(),
            self.highlighted.as_ref() == Some(&summary.file),
            self.renaming
                .as_ref()
                .filter(|rename| rename.file == summary.file),
            cx.weak_entity(),
            cx,
        )
    }
}

fn session_row(
    summary: &SessionSummary,
    current_file: Option<&SessionFile>,
    is_highlighted: bool,
    rename: Option<&RenameState>,
    view: WeakEntity<HistoryView>,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let title = session_title(summary);
    let tooltip_title = title.clone();
    let is_current = current_file == Some(&summary.file);
    let file = summary.file.clone();
    let now = crate::snapshot::snapshot_now_millis();
    let modified = u64::try_from(summary.modified_ms).unwrap_or_default();
    let relative = crate::format::relative_time(modified, now);
    let exact_timestamp = SharedString::from(crate::format::date_time(modified, now));
    let meta_key = if summary.message_count == 1 {
        "agent.history.meta_one"
    } else {
        "agent.history.meta"
    };
    let meta = t!(
        meta_key,
        time = relative,
        count = crate::format::integer(i64::try_from(summary.message_count).unwrap_or(i64::MAX))
    )
    .into_owned();

    let open_view = view.clone();
    let open_file = file.clone();
    let rename_view = view.clone();
    let rename_file = file.clone();
    let fork_view = view.clone();
    let fork_file = file.clone();
    let delete_view = view.clone();
    let delete_file = file.clone();
    let delete_title = title.clone();
    let editing = rename.is_some();
    let rename_enabled = !summary.running && !summary.readonly && !editing;
    let fork_enabled = can_fork(summary);
    let delete_enabled = can_delete(summary);
    let running = summary.running;
    let readonly = summary.readonly;
    let cancel_view = view.clone();

    let menu = IconButton::new(
        ElementId::Name(SharedString::from(format!(
            "agent-history-menu-{}",
            summary.file
        ))),
        concept(Concept::More),
        t!("agent.history.menu"),
    )
    .with_size(ControlSize::Small)
    .dropdown_menu(move |menu, window, cx| {
        let open_view = open_view.clone();
        let open_file = open_file.clone();
        let rename_view = rename_view.clone();
        let rename_file = rename_file.clone();
        let fork_view = fork_view.clone();
        let fork_file = fork_file.clone();
        let delete_view = delete_view.clone();
        let delete_file = delete_file.clone();
        let delete_title = delete_title.clone();
        AppMenu::new()
            .item(
                AppMenuItem::new(t!("agent.history.open"))
                    .concept(Concept::Expand)
                    .on_select(move |_, _, cx| {
                        if let Some(view) = open_view.upgrade() {
                            view.update(cx, |view, cx| {
                                view.open_file(open_file.clone(), cx);
                            });
                        }
                    }),
            )
            .item(
                AppMenuItem::new(t!("agent.history.rename"))
                    .concept(Concept::Personalization)
                    .disabled(!rename_enabled)
                    .on_select(move |_, window, cx| {
                        if let Some(view) = rename_view.upgrade() {
                            view.update(cx, |view, cx| {
                                view.start_rename(rename_file.clone(), window, cx);
                            });
                        }
                    }),
            )
            .item(
                AppMenuItem::new(t!("agent.history.fork"))
                    .concept(Concept::Fork)
                    .disabled(!fork_enabled)
                    .on_select(move |_, _, cx| {
                        if let Some(view) = fork_view.upgrade() {
                            view.update(cx, |view, cx| {
                                if let Some(index) = view
                                    .sessions
                                    .iter()
                                    .position(|summary| summary.file == fork_file)
                                {
                                    view.fork_row(index, cx);
                                }
                            });
                        }
                    }),
            )
            .separator()
            .item(
                AppMenuItem::new(t!("agent.history.delete"))
                    .concept(Concept::Delete)
                    .danger()
                    .disabled(!delete_enabled)
                    .on_select(move |_, window, cx| {
                        if let Some(view) = delete_view.upgrade() {
                            view.update(cx, |view, cx| {
                                view.request_delete(
                                    delete_file.clone(),
                                    delete_title.clone(),
                                    window,
                                    cx,
                                );
                            });
                        }
                    }),
            )
            .build_in(menu, window, cx)
    });

    let mut badges = h_flex()
        .flex_shrink_0()
        .items_center()
        .gap(theme.style.space.control_gap);
    if running {
        badges = badges.child(
            StatusBadge::new(
                StatusTone::Running,
                t!("agent.history.running").into_owned(),
            )
            .variant(StatusBadgeVariant::Soft),
        );
    }
    if readonly {
        badges = badges.child(
            StatusBadge::new(
                StatusTone::Neutral,
                t!("agent.history.readonly").into_owned(),
            )
            .variant(StatusBadgeVariant::Soft),
        );
    }
    if is_current {
        badges = badges.child(
            StatusBadge::new(StatusTone::Info, t!("agent.history.current").into_owned())
                .variant(StatusBadgeVariant::Soft),
        );
    }

    let title_id = ElementId::Name(SharedString::from(format!(
        "agent-history-row-title-{}",
        summary.file
    )));
    let meta_id = ElementId::Name(SharedString::from(format!(
        "agent-history-row-meta-{}",
        summary.file
    )));
    let title_line_height = theme
        .style
        .typography(TypographyRole::Control, size)
        .line_height
        * crate::design::text_scale(cx);
    let title_element: AnyElement = match rename {
        Some(rename) => {
            let input = typography(
                Input::new(&rename.input)
                    .aria_label(t!("agent.history.rename").into_owned())
                    .appearance(false)
                    .bordered(false)
                    .focus_bordered(false)
                    .h(title_line_height)
                    .px_0()
                    .py_0(),
                TypographyRole::Control,
                size,
                cx,
            )
            .text_color(theme.colors.text.primary);
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "agent-history-rename-{}",
                    summary.file
                ))))
                .test_support()
                .flex_1()
                .min_w_0()
                .on_action(move |_: &Escape, window, cx| {
                    if let Some(view) = cancel_view.upgrade() {
                        view.update(cx, |view, cx| view.cancel_rename(window, cx));
                    }
                    cx.stop_propagation();
                })
                .on_key_down(|event: &KeyDownEvent, _, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "escape") {
                        cx.stop_propagation();
                    }
                })
                .child(input)
                .into_any_element()
        }
        None => typography(
            div()
                .id(title_id)
                .test_support()
                .flex_1()
                .min_w_0()
                .truncate(),
            TypographyRole::Control,
            size,
            cx,
        )
        .font_weight(FontWeight::MEDIUM)
        .child(title)
        .tooltip(move |window, cx| Tooltip::new(tooltip_title.clone()).build(window, cx))
        .into_any_element(),
    };
    let has_badges = running || readonly || is_current;

    div()
        .w_full()
        .min_w_0()
        .child(
            Row::new(ElementId::Name(SharedString::from(format!(
                "agent-history-row-{}",
                summary.file
            ))))
            .with_size(ControlSize::Size(
                theme.style.size_metrics(size).list_row_height,
            ))
            .multiline()
            .reserve_trailing_actions()
            .selected(is_highlighted)
            .on_click(move |_, _, cx| {
                if editing {
                    return;
                }
                if let Some(view) = view.upgrade() {
                    view.update(cx, |view, cx| view.open_file(file.clone(), cx));
                }
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(theme.style.space.control_gap)
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap(theme.style.space.control_gap)
                            .child(title_element)
                            .when(has_badges, |line| line.child(badges)),
                    )
                    .child(
                        h_flex()
                            .id(meta_id)
                            .test_support()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .child(
                                typography(
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "agent-history-row-meta-text-{}",
                                            summary.file
                                        ))))
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .tooltip(move |window, cx| {
                                            Tooltip::new(exact_timestamp.clone())
                                                .build(window, cx)
                                        }),
                                    TypographyRole::Caption,
                                    size,
                                    cx,
                                )
                                .text_color(theme.colors.text.muted)
                                .child(SharedString::from(meta)),
                            ),
                    ),
            )
            .trailing_actions(menu),
        )
        .into_any_element()
}

fn history_session_row_height(theme: &AppTheme, size: ControlSize, cx: &App) -> Pixels {
    let scale = crate::design::text_scale(cx);
    let title = theme
        .style
        .typography(TypographyRole::Control, size)
        .line_height
        * scale;
    let caption = theme
        .style
        .typography(TypographyRole::Caption, size)
        .line_height;
    let tag = theme
        .style
        .typography(TypographyRole::Tag, size)
        .line_height;
    let meta = caption.max(tag) * scale;
    let spacing = theme.style.space.control_gap;
    let content = title + meta + spacing * 3.;
    let minimum = theme.style.size_metrics(size).list_row_height;
    if content > minimum { content } else { minimum }
}

impl Render for HistoryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let metrics = theme.style.size_metrics(size);
        let padding = theme.style.space.panel_padding;
        let session_row_height = history_session_row_height(&theme, size, cx);
        let items = self.layout(cx);
        let sizes: Rc<Vec<Size<Pixels>>> = Rc::new(
            items
                .iter()
                .map(|item| match item {
                    HistoryItem::Group(_) => Size::new(Pixels::ZERO, metrics.table_row_height),
                    HistoryItem::Session(_) => Size::new(Pixels::ZERO, session_row_height),
                })
                .collect(),
        );
        let list_items = Rc::new(items);
        let scroll = self.scroll.clone();
        let current_file = self
            .panel
            .upgrade()
            .and_then(|panel| panel.read(cx).current_file());
        let list = v_virtual_list(
            cx.entity(),
            "agent-history-list",
            sizes,
            move |view, range, window, cx| {
                render_history_range(view, range, &list_items, current_file.clone(), window, cx)
            },
        )
        .track_scroll(&scroll)
        .size_full()
        .into_any_element();
        let body: AnyElement = if self.loading && self.sessions.is_empty() {
            centered_body(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(theme.colors.text.muted)
                    .child(t!("agent.history.loading"))
                    .into_any_element(),
            )
        } else if let Some(error) = &self.error {
            let localized = localize_error(error);
            let retry = action_button("agent-history-retry", true, cx)
                .label(t!("shell.action.retry"))
                .on_click(cx.listener(|view, _, _, cx| view.refresh(cx)));
            centered_body(
                div()
                    .w_full()
                    .child(
                        InlineAlert::new("agent-history-error", localized.message)
                            .tone(StatusTone::Danger)
                            .action(retry),
                    )
                    .into_any_element(),
            )
        } else if self.sessions.is_empty() {
            centered_body(
                EmptyState::new(
                    "agent-history-empty",
                    Icon::new(concept(Concept::History)),
                    t!("agent.history.empty"),
                )
                .variant(EmptyStateVariant::Inline)
                .description(t!("agent.history.empty_body"))
                .into_any_element(),
            )
        } else if self.layout(cx).is_empty() {
            centered_body(
                EmptyState::new(
                    "agent-history-no-results",
                    Icon::new(concept(Concept::Search)),
                    t!("agent.history.no_results"),
                )
                .variant(EmptyStateVariant::Inline)
                .action(
                    action_button("agent-history-clear-search", true, cx)
                        .label(t!("agent.history.clear_search"))
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.set_search("", window, cx);
                        })),
                )
                .into_any_element(),
            )
        } else {
            div()
                .id("agent-history-viewport")
                .flex_1()
                .min_h_0()
                .w_full()
                .relative()
                .child(list)
                .child(Scrollbar::vertical(&scroll))
                .into_any_element()
        };

        let history_title = SharedString::from(t!("agent.history.short").into_owned());
        let history_title_tooltip = SharedString::from(t!("agent.history").into_owned());
        v_flex()
            .id("agent-history")
            .size_full()
            .min_h_0()
            .min_w_0()
            .bg(theme.colors.surface.panel)
            .key_context("AgentPanel")
            .on_action(cx.listener(|view, _: &NewChat, window, cx| view.new_chat(window, cx)))
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key.as_str() == "escape" {
                    if view.renaming.is_some() {
                        view.cancel_rename(window, cx);
                    } else {
                        view.close(window, cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                if view.renaming.is_some() {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "up" => view.move_highlight(-1, cx),
                    "down" => view.move_highlight(1, cx),
                    "enter" => view.open_highlighted(cx),
                    "f2" => {
                        if view.search.read(cx).focus_handle(cx).is_focused(window) {
                            return;
                        }
                        if let Some(file) = view.highlighted.clone() {
                            view.start_rename(file, window, cx);
                        } else {
                            return;
                        }
                    }
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(
                h_flex()
                    .h(theme.style.layout.panel_header_height)
                    .flex_shrink_0()
                    .items_center()
                    .gap(theme.style.layout.panel_header_gap)
                    .px(theme.style.layout.panel_header_padding_x)
                    .border_b(theme.style.border.width)
                    .border_color(theme.colors.border.subtle)
                    .child(
                        IconButton::new(
                            "agent-history-back",
                            concept(Concept::Back),
                            t!("agent.history.back"),
                        )
                        .on_click(cx.listener(|view, _, window, cx| view.close(window, cx))),
                    )
                    .child(
                        typography(
                            div()
                                .id("agent-history-title")
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .tooltip(move |window, cx| {
                                    Tooltip::new(history_title_tooltip.clone()).build(window, cx)
                                }),
                            TypographyRole::PanelTitle,
                            size,
                            cx,
                        )
                        .child(history_title),
                    )
                    .child(
                        action_button("agent-history-new-chat", true, cx)
                            .flex_shrink_0()
                            .icon(Icon::new(concept(Concept::Add)))
                            .label(t!("agent.new_chat"))
                            .on_click(cx.listener(|view, _, window, cx| view.new_chat(window, cx))),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .px(padding)
                    .pt(theme.style.space.control_gap)
                    .pb(theme.style.space.control_gap)
                    .child(SearchField::new(&self.search).placeholder(
                        t!("agent.history.search").into_owned(),
                        window,
                        cx,
                    )),
            )
            .child(body)
    }
}

fn render_history_range(
    view: &mut HistoryView,
    range: Range<usize>,
    items: &Rc<Vec<HistoryItem>>,
    current_file: Option<SessionFile>,
    window: &mut Window,
    cx: &mut Context<HistoryView>,
) -> Vec<AnyElement> {
    items
        .iter()
        .take(range.end)
        .skip(range.start)
        .map(|item| view.render_item(*item, current_file.clone(), window, cx))
        .collect()
}

fn centered_body(body: AnyElement) -> AnyElement {
    v_flex()
        .flex_1()
        .min_h_0()
        .w_full()
        .items_center()
        .justify_center()
        .p_4()
        .child(body)
        .into_any_element()
}

fn session_title(summary: &SessionSummary) -> SharedString {
    summary
        .name
        .as_deref()
        .map(|name| name.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|name| !name.is_empty())
        .map(SharedString::from)
        .unwrap_or_else(|| t!("agent.history.untitled").into_owned().into())
}

pub(crate) fn can_fork(summary: &SessionSummary) -> bool {
    !summary.running && !summary.readonly && summary.message_count > 0
}

pub(crate) fn can_delete(summary: &SessionSummary) -> bool {
    !summary.running
}

fn spawn_delete(
    view: WeakEntity<HistoryView>,
    handle: AppHandle,
    file: SessionFile,
    generation: u64,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        let result = handle.delete_agent_session(&file).await;
        if let Some(view) = view.upgrade() {
            view.update(cx, |view, cx| {
                view.finish_delete(file, generation, result, cx);
            });
        }
    })
    .detach();
}

fn filtered_sessions(sessions: &[SessionSummary], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    sessions
        .iter()
        .enumerate()
        .filter(|(_, summary)| {
            query.is_empty() || session_title(summary).to_lowercase().contains(&query)
        })
        .map(|(index, _)| index)
        .collect()
}

fn layout_items(sessions: &[SessionSummary], visible: &[usize]) -> Vec<HistoryItem> {
    let now = crate::snapshot::snapshot_now_millis() as i64;
    let mut items = Vec::with_capacity(visible.len() + 4);
    let mut current = None;
    for index in visible {
        let Some(summary) = sessions.get(*index) else {
            continue;
        };
        let group = group_for(summary.modified_ms, now);
        if current != Some(group) {
            items.push(HistoryItem::Group(group));
            current = Some(group);
        }
        items.push(HistoryItem::Session(*index));
    }
    items
}

fn group_for(modified_ms: i64, now_ms: i64) -> HistoryGroup {
    let Some(modified) = DateTime::from_timestamp_millis(modified_ms) else {
        return HistoryGroup::Older;
    };
    let modified = modified.with_timezone(&Local).date_naive();
    let today = DateTime::from_timestamp_millis(now_ms)
        .map(|now| now.with_timezone(&Local).date_naive())
        .unwrap_or(modified);
    let days = today.signed_duration_since(modified).num_days();
    match days {
        i64::MIN..=0 => HistoryGroup::Today,
        1 => HistoryGroup::Yesterday,
        2..=7 => HistoryGroup::LastSevenDays,
        _ => HistoryGroup::Older,
    }
}

#[cfg(test)]
mod tests {
    use app::{SessionFile, SessionId, SessionSummary};
    use chrono::TimeZone as _;
    use gpui_kit::base::v_flex;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render,
        Styled as _, TestAppContext, TestSupportExt as _, WeakEntity, Window, px,
    };
    use theme::{AppTheme, ThemePreference, ThemeRegistry};

    use super::{
        HistoryGroup, can_delete, can_fork, filtered_sessions, group_for,
        history_session_row_height, layout_items, session_row, session_title,
    };

    struct HistoryRowHost {
        summary: SessionSummary,
        current: bool,
    }

    impl Render for HistoryRowHost {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let padding = cx.global::<AppTheme>().style.space.control_padding_x;
            v_flex()
                .id("agent-history-row-host")
                .test_support()
                .w(px(240.))
                .p(padding)
                .child(session_row(
                    &self.summary,
                    self.current.then_some(&self.summary.file),
                    false,
                    None,
                    WeakEntity::new_invalid(),
                    cx,
                ))
        }
    }

    fn summary(name: Option<&str>, modified_ms: i64, running: bool) -> SessionSummary {
        SessionSummary {
            file: SessionFile::new(),
            session_id: SessionId::new(),
            name: name.map(str::to_owned),
            modified_ms,
            message_count: 2,
            readonly: false,
            parent_file: None,
            running,
            run_id: None,
        }
    }

    #[test]
    fn groups_follow_local_calendar_days() {
        let now = chrono::Local
            .with_ymd_and_hms(2026, 7, 15, 12, 0, 0)
            .single()
            .expect("local noon")
            .timestamp_millis();
        assert_eq!(group_for(now, now), HistoryGroup::Today);
        assert_eq!(group_for(now - 86_400_000, now), HistoryGroup::Yesterday);
        assert_eq!(
            group_for(now - 3 * 86_400_000, now),
            HistoryGroup::LastSevenDays
        );
        assert_eq!(
            group_for(now - 7 * 86_400_000, now),
            HistoryGroup::LastSevenDays
        );
        assert_eq!(group_for(now - 8 * 86_400_000, now), HistoryGroup::Older);
        assert_eq!(group_for(now + 86_400_000, now), HistoryGroup::Today);
    }

    #[test]
    fn layout_places_one_group_header_before_each_day_bucket() {
        let now = crate::snapshot::snapshot_now_millis() as i64;
        let sessions = vec![
            summary(Some("Latest"), now - 30_000, false),
            summary(Some("Earlier"), now - 60_000, false),
        ];
        let items = layout_items(&sessions, &[0, 1]);
        assert_eq!(items.len(), 3);
        assert!(matches!(
            items[0],
            super::HistoryItem::Group(HistoryGroup::Today)
        ));
        assert!(matches!(items[1], super::HistoryItem::Session(0)));
        assert!(matches!(items[2], super::HistoryItem::Session(1)));
    }

    #[test]
    fn search_matches_titles_ignoring_case_and_missing_text() {
        let long_title = format!("{}尾注", "长标题".repeat(40));
        let sessions = vec![
            summary(Some("Rainy Gate"), 3_000, false),
            summary(Some("雨夜推门"), 2_000, false),
            summary(Some(long_title.as_str()), 1_500, false),
            summary(None, 1_000, false),
        ];
        assert_eq!(filtered_sessions(&sessions, "raint"), Vec::<usize>::new());
        assert_eq!(filtered_sessions(&sessions, "rain"), vec![0]);
        assert_eq!(filtered_sessions(&sessions, "雨夜"), vec![1]);
        assert_eq!(filtered_sessions(&sessions, "尾注"), vec![2]);
        assert_eq!(filtered_sessions(&sessions, ""), vec![0, 1, 2, 3]);
    }

    #[test]
    fn running_sessions_disable_fork_and_delete() {
        let running = summary(Some("Running"), 3_000, true);
        assert!(!can_fork(&running));
        assert!(!can_delete(&running));
        let mut empty = summary(Some("Empty"), 3_000, false);
        empty.message_count = 0;
        assert!(!can_fork(&empty));
        assert!(can_delete(&empty));
        let mut readonly = summary(Some("Readonly"), 3_000, false);
        readonly.readonly = true;
        assert!(!can_fork(&readonly));
        assert!(can_delete(&readonly));
        let ready = summary(Some("Ready"), 3_000, false);
        assert!(can_fork(&ready));
        assert!(can_delete(&ready));
    }

    #[test]
    fn session_titles_collapse_line_breaks_and_repeated_whitespace() {
        let summary = summary(Some("  第一行\n\n第二行\t 第三行  "), 0, false);
        assert_eq!(session_title(&summary).as_ref(), "第一行 第二行 第三行");
    }

    #[gpui_kit::test]
    fn long_multiline_titles_stay_inside_a_narrow_history_row(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let now = crate::snapshot::snapshot_now_millis() as i64;
        let title = format!(
            "本会话进入虚构叙事改编模式。\n你现在的身份不是普通 AI 助手，而是…{}",
            "长标题".repeat(24)
        );
        let summary = summary(Some(title.as_str()), now - 24 * 60_000, true);
        let file = summary.file.clone();
        let theme = cx.update(|cx| cx.global::<AppTheme>().clone());
        let size = theme.style.default_size;
        let expected_height = cx.update(|cx| history_session_row_height(&theme, size, cx));
        let (_, window) = cx.add_window_view(|_, _| HistoryRowHost {
            summary,
            current: false,
        });

        window.update(|window, cx| {
            window.render_frame(cx);
            assert_history_row_bounds(window, &file, expected_height);
        });
    }

    #[gpui_kit::test]
    fn two_line_row_height_tracks_scaled_text_and_badges(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
            gpui_kit::component::Theme::update(cx, |theme| theme.font_size = px(21.));
        });
        let now = crate::snapshot::snapshot_now_millis() as i64;
        let title = "长标题".repeat(30);
        let summary = summary(Some(title.as_str()), now - 60_000, true);
        let file = summary.file.clone();
        let theme = cx.update(|cx| cx.global::<AppTheme>().clone());
        let size = theme.style.default_size;
        let expected_height = cx.update(|cx| history_session_row_height(&theme, size, cx));
        assert!(
            expected_height > theme.style.size_metrics(size).list_row_height,
            "the scaled two-line row outgrows the one-line list height"
        );
        let (_, window) = cx.add_window_view(|_, _| HistoryRowHost {
            summary,
            current: true,
        });

        window.update(|window, cx| {
            window.render_frame(cx);
            assert_history_row_bounds(window, &file, expected_height);
        });
    }

    fn assert_history_row_bounds(window: &mut Window, file: &SessionFile, expected_height: Pixels) {
        let host = window.find("agent-history-row-host").bounds();
        let row = window.find(format!("agent-history-row-{file}")).bounds();
        let title = window
            .find(format!("agent-history-row-title-{file}"))
            .bounds();
        let meta = window
            .find(format!("agent-history-row-meta-{file}"))
            .bounds();
        let menu = window.find(format!("agent-history-menu-{file}")).bounds();

        assert!(row.left() >= host.left());
        assert!(row.right() <= host.right());
        assert!(title.left() >= row.left());
        assert!(title.right() <= row.right());
        assert!(meta.left() >= row.left());
        assert!(meta.right() <= row.right());
        assert!(menu.left() >= row.left());
        assert!(menu.right() <= row.right());
        assert!(!menu.intersects(&title));
        assert!(!menu.intersects(&meta));
        assert!(title.bottom() <= meta.top());
        assert_eq!(row.size.height, expected_height);
        assert!(
            (menu.center().y - row.center().y).abs() <= px(1.),
            "the menu keeps to the vertical center of the two-line row"
        );
    }
}
