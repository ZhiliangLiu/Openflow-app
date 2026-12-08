use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::{DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Selectable, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::shell::root::control_size;
use crate::state::{AppState, AppStateEvent, ErrorCenter, UiPreferences};

#[derive(Clone, Debug)]
pub enum FileTreeEvent {
    OpenCanvas(app::WorkspacePath),
    OpenDocument(app::WorkspacePath),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LeftTab {
    Files,
    Outline,
    Assets,
    Skills,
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

pub struct LeftSidebarPanel {
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    filter: Entity<InputState>,
    children: HashMap<String, Vec<TreeEntry>>,
    loading: HashSet<String>,
    expanded: HashSet<String>,
    selected: Option<String>,
    filter_query: String,
    filter_task: Option<Task<()>>,
    generation: u64,
    focus_handle: FocusHandle,
    scroll: UniformListScrollHandle,
    tab: LeftTab,
    skills: Vec<app::SkillEntry>,
    _subscriptions: Vec<Subscription>,
}

impl LeftSidebarPanel {
    pub fn new(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("file_tree.filter.placeholder").into_owned())
        });
        let subscription = cx.subscribe_in(&filter, window, |this, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.schedule_filter(cx);
            }
        });
        let mut panel = Self {
            app_state: app_state.clone(),
            prefs,
            filter,
            children: HashMap::new(),
            loading: HashSet::new(),
            expanded: HashSet::new(),
            selected: None,
            filter_query: String::new(),
            filter_task: None,
            generation: 0,
            focus_handle: cx.focus_handle().tab_stop(true),
            scroll: UniformListScrollHandle::new(),
            tab: LeftTab::Files,
            skills: Vec::new(),
            _subscriptions: vec![subscription],
        };
        let subscription = cx.subscribe(
            &app_state,
            |this, _, event: &AppStateEvent, cx| match event {
                AppStateEvent::ProjectChanged => {
                    this.refresh(true, cx);
                    this.load_skills(cx);
                }
                AppStateEvent::SnapshotReplaced => {
                    this.refresh(false, cx);
                    this.load_skills(cx);
                }
                AppStateEvent::ExternalChange { path, .. } => this.invalidate_external(path, cx),
                AppStateEvent::ProjectsListChanged
                | AppStateEvent::CanvasChanged { .. }
                | AppStateEvent::CanvasSaveStateChanged { .. }
                | AppStateEvent::DocumentChanged
                | AppStateEvent::NodeRunBatchUpdated { .. }
                | AppStateEvent::TasksUpdated
                | AppStateEvent::PendingInteractionsUpdated
                | AppStateEvent::CapabilitiesChanged
                | AppStateEvent::LocalModelsChanged
                | AppStateEvent::SettingsChanged
                | AppStateEvent::UpdateChanged => {}
            },
        );
        panel._subscriptions.push(subscription);
        panel.refresh(true, cx);
        panel.load_skills(cx);
        panel
    }

    fn schedule_filter(&mut self, cx: &mut Context<Self>) {
        self.filter_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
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
        self.children.clear();
        self.loading.clear();
        self.generation = self.generation.wrapping_add(1);
        if reset_expansion {
            self.expanded.clear();
            self.selected = None;
        }
        if self.app_state.read(cx).project().is_none() {
            cx.notify();
            return;
        }
        let directories = std::iter::once(String::new())
            .chain(self.expanded.iter().cloned())
            .collect::<Vec<_>>();
        for directory in directories {
            self.ensure_directory_loaded(&directory, cx);
        }
        cx.notify();
    }

    fn ensure_directory_loaded(&mut self, directory: &str, cx: &mut Context<Self>) {
        if self.children.contains_key(directory) || self.loading.contains(directory) {
            return;
        }
        let path = match app::WorkspacePath::parse(directory) {
            Ok(path) => path,
            Err(error) => {
                ErrorCenter::report("workspace.file_tree", error.into(), cx);
                return;
            }
        };
        let handle = self.app_state.read(cx).handle().clone();
        let directory = directory.to_owned();
        let generation = self.generation;
        self.loading.insert(directory.clone());
        cx.spawn(async move |this, cx| {
            let result = handle.list_project_entries(&path).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    if panel.generation != generation {
                        return;
                    }
                    panel.loading.remove(&directory);
                    match result {
                        Ok(entries) => {
                            panel
                                .children
                                .insert(directory.clone(), cache_entries(entries));
                        }
                        Err(error) => {
                            if error.code().as_str() == "workspace.not_found" {
                                panel.expanded.remove(&directory);
                                if panel
                                    .selected
                                    .as_deref()
                                    .is_some_and(|selected| is_under(selected, &directory))
                                {
                                    panel.selected = None;
                                }
                            }
                            ErrorCenter::report("workspace.file_tree", error, cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn invalidate_external(&mut self, path: &app::WorkspacePath, cx: &mut Context<Self>) {
        let changed = path.as_str().to_owned();
        let parent = directory_of(&changed, false);
        for directory in [parent.as_str(), changed.as_str()] {
            self.children.remove(directory);
            self.loading.remove(directory);
            if directory.is_empty() || self.expanded.contains(directory) {
                self.ensure_directory_loaded(directory, cx);
            }
        }
        cx.notify();
    }

    fn load_skills(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            if let Ok(skills) = handle.list_skills().await
                && let Some(this) = this.upgrade()
            {
                this.update(cx, |panel, cx| {
                    panel.skills = skills;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn visible_rows(&self) -> Vec<TreeRow> {
        flatten_visible_rows(&self.children, &self.expanded, &self.filter_query)
    }

    fn find_entry(&self, path: &str) -> Option<TreeEntry> {
        self.children
            .values()
            .flat_map(|entries| entries.iter())
            .find(|entry| entry.path == path)
            .cloned()
    }

    fn creation_directory(&self) -> String {
        let Some(selected) = self.selected.as_deref() else {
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
        self.selected = Some(row.path.clone());
        if row.is_directory {
            if row.expanded {
                self.expanded.remove(&row.path);
            } else {
                self.expanded.insert(row.path.clone());
                self.ensure_directory_loaded(&row.path, cx);
            }
            cx.notify();
        } else if let Ok(path) = app::WorkspacePath::parse(&row.path) {
            if row.is_canvas {
                cx.emit(FileTreeEvent::OpenCanvas(path));
            } else {
                cx.emit(FileTreeEvent::OpenDocument(path));
            }
        }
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
        self.selected = Some(row.path.clone());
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
        let selected = self.selected.as_deref()?;
        self.visible_rows()
            .into_iter()
            .find(|row| row.path == selected)
    }

    fn expand_selected(&mut self, cx: &mut Context<Self>) {
        let Some(row) = self.selected_row() else {
            return;
        };
        if row.is_directory && !row.expanded {
            self.expanded.insert(row.path.clone());
            self.ensure_directory_loaded(&row.path, cx);
            cx.notify();
        }
    }

    fn collapse_selected(&mut self, cx: &mut Context<Self>) {
        let Some(row) = self.selected_row() else {
            return;
        };
        if row.is_directory && row.expanded {
            self.expanded.remove(&row.path);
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
        self.selected = Some(parent);
        cx.notify();
    }

    fn open_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(row) = self.selected_row() {
            self.activate_row_data(row, cx);
        }
    }

    fn create_entry(&mut self, directory: &str, is_directory: bool, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let directory = directory.to_owned();
        let default_name = if is_directory {
            t!("file_tree.default_folder_name").to_string()
        } else {
            t!("file_tree.default_file_name").to_string()
        };
        cx.spawn(async move |this, cx| {
            let result =
                create_unique_entry(&handle, &directory, &default_name, is_directory).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    match result {
                        Ok(path) => {
                            panel.expanded.insert(directory.clone());
                            panel.selected = Some(path);
                            panel.refresh(false, cx);
                        }
                        Err(error) => ErrorCenter::report("workspace.file_tree", error, cx),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn start_rename(&mut self, source: &str, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(leaf_name(source)));
        let title = t!("file_tree.rename.title", name = leaf_name(source)).into_owned();
        let panel = cx.entity();
        let source = source.to_owned();
        window.open_dialog(cx, move |dialog, _, builder_cx| {
            let input = input.clone();
            let panel = panel.clone();
            let source = source.clone();
            dialog
                .title(title.clone())
                .child(Input::new(&input))
                .footer(
                    DialogFooter::new()
                        .gap_2()
                        .child(DialogClose::new().trigger(|button| {
                            button
                                .outline()
                                .with_size(control_size(builder_cx))
                                .label(t!("shell.action.cancel"))
                        }))
                        .child(
                            Button::new("file-tree-rename-save")
                                .primary()
                                .with_size(control_size(builder_cx))
                                .label(t!("doc.action.save"))
                                .on_click(move |_, window, cx| {
                                    let name = input.read(cx).value().trim().to_owned();
                                    if name.is_empty() {
                                        return;
                                    }
                                    panel.update(cx, |this, cx| {
                                        this.rename_entry(&source, &name, cx);
                                    });
                                    window.close_dialog(cx);
                                }),
                        ),
                )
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
        let handle = self.app_state.read(cx).handle().clone();
        let source = source.to_owned();
        cx.spawn(async move |this, cx| {
            let result = handle.rename_project_entry(&from, &to).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    match result {
                        Ok(()) => {
                            panel.rekey_paths(&source, &target);
                            panel.refresh(false, cx);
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
        self.expanded = self
            .expanded
            .iter()
            .map(|path| replace_path_prefix(path, from, to))
            .collect();
        if let Some(selected) = self.selected.as_deref() {
            self.selected = Some(replace_path_prefix(selected, from, to));
        }
    }

    fn confirm_delete(
        &mut self,
        path: &str,
        is_directory: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = leaf_name(path).to_owned();
        let title = t!("file_tree.delete.title", name = name).into_owned();
        let panel = cx.entity();
        let target = path.to_owned();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let panel = panel.clone();
            let target = target.clone();
            alert
                .title(title.clone())
                .confirm()
                .ok_text(t!("file_tree.delete.confirm"))
                .cancel_text(t!("shell.action.cancel"))
                .on_ok(move |_, _, cx| {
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
        let handle = self.app_state.read(cx).handle().clone();
        let path = path.to_owned();
        cx.spawn(async move |this, cx| {
            let result = handle.delete_project_entry(&target, is_directory).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    match result {
                        Ok(()) => {
                            panel.expanded.retain(|expanded| !is_under(expanded, &path));
                            if panel
                                .selected
                                .as_deref()
                                .is_some_and(|selected| is_under(selected, &path))
                            {
                                panel.selected = None;
                            }
                            panel.refresh(false, cx);
                        }
                        Err(error) => ErrorCenter::report("workspace.file_tree", error, cx),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn reveal_entry(&mut self, path: &str, cx: &mut Context<Self>) {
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

    fn insert_skill(&mut self, skill: &app::SkillEntry, cx: &mut Context<Self>) {
        let _ = skill;
        let _ = cx;
    }

    fn files_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let rows = Rc::new(self.visible_rows());
        let row_count = rows.len();
        let selected = self.selected.clone();
        let scroll = self.scroll.clone();
        let panel = cx.entity();
        let muted = cx.theme().muted_foreground;
        let empty_message = t!("file_tree.filter.empty").to_string();
        let new_file_directory = self.creation_directory();
        let new_folder_directory = new_file_directory.clone();
        let new_file_label = t!("file_tree.action.new_file");
        let new_folder_label = t!("file_tree.action.new_folder");
        let refresh_label = t!("file_tree.action.refresh");
        v_flex()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(Input::new(&self.filter).xsmall().flex_1().min_w_0())
                    .child(
                        Button::new("file-tree-new-file")
                            .ghost()
                            .with_size(control_size(cx))
                            .icon(Icon::new(IconName::FilePlus))
                            .tooltip(new_file_label.clone())
                            .accessibility_label(new_file_label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.create_entry(&new_file_directory, false, cx);
                            })),
                    )
                    .child(
                        Button::new("file-tree-new-folder")
                            .ghost()
                            .with_size(control_size(cx))
                            .icon(Icon::new(IconName::FolderPlus))
                            .tooltip(new_folder_label.clone())
                            .accessibility_label(new_folder_label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.create_entry(&new_folder_directory, true, cx);
                            })),
                    )
                    .child(
                        Button::new("file-tree-refresh")
                            .ghost()
                            .with_size(control_size(cx))
                            .icon(Icon::new(IconName::RefreshCw))
                            .tooltip(refresh_label.clone())
                            .accessibility_label(refresh_label)
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(false, cx))),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .track_focus(&self.focus_handle)
                    .id("file-tree")
                    .on_key_down(cx.listener(|this, event, _window, cx| {
                        this.handle_key(event, cx);
                    }))
                    .when(row_count == 0, |state| {
                        state
                            .size_full()
                            .items_center()
                            .justify_center()
                            .child(Label::new(empty_message).text_xs().text_color(muted))
                    })
                    .when(row_count > 0, |state| {
                        state.child(
                            uniform_list("file-tree-rows", row_count, move |range, _window, cx| {
                                range
                                    .filter_map(|index| {
                                        rows.get(index).map(|row| {
                                            file_row(row, selected.as_deref(), panel.clone(), cx)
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = &self.prefs;
        let tabs = [
            (LeftTab::Files, "file_tree.tab.files"),
            (LeftTab::Outline, "file_tree.tab.outline"),
            (LeftTab::Assets, "file_tree.tab.assets"),
            (LeftTab::Skills, "file_tree.tab.skills"),
        ];
        let content = match self.tab {
            LeftTab::Files => self.files_tab(cx),
            LeftTab::Outline => Label::new(t!("file_tree.outline.empty"))
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .into_any_element(),
            LeftTab::Assets => Label::new(t!("file_tree.assets.empty"))
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .into_any_element(),
            LeftTab::Skills => {
                let mut list = v_flex().flex_1().min_h_0().gap_1();
                for skill in &self.skills {
                    let name = skill.name.clone();
                    list = list.child(
                        Button::new(format!("skill-{name}"))
                            .ghost()
                            .with_size(control_size(cx))
                            .w_full()
                            .label(name.clone())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let skill =
                                    this.skills.iter().find(|skill| skill.name == name).cloned();
                                if let Some(skill) = skill {
                                    this.insert_skill(&skill, cx);
                                }
                            })),
                    );
                }
                list.into_any_element()
            }
        };
        v_flex()
            .w(px(240.0))
            .h_full()
            .min_h_0()
            .p_2()
            .gap_2()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .gap_1()
                    .children(tabs.into_iter().map(|(tab, key)| {
                        Button::new(format!("file-tree-tab-{key}"))
                            .ghost()
                            .with_size(control_size(cx))
                            .label(t!(key))
                            .when(self.tab == tab, |button| button.selected(true))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.tab = tab;
                                cx.notify();
                            }))
                    })),
            )
            .child(content)
    }
}

fn file_row(
    row: &TreeRow,
    selected: Option<&str>,
    panel: Entity<LeftSidebarPanel>,
    cx: &mut App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let hover = cx.theme().accent;
    let selected_background = cx.theme().secondary;
    let is_selected = selected == Some(row.path.as_str());
    let click_panel = panel.clone();
    let click_path = row.path.clone();
    let menu_panel = panel;
    let menu_path = row.path.clone();
    let menu_is_directory = row.is_directory;
    h_flex()
        .id(SharedString::from(format!("file-tree-row-{}", row.path)))
        .h_7()
        .w_full()
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .pl(rems(0.5 + 0.75 * row.depth as f32))
        .pr_2()
        .rounded(cx.theme().radius)
        .text_sm()
        .when(is_selected, |element| element.bg(selected_background))
        .when(!is_selected, |element| {
            element.hover(move |style| style.bg(hover))
        })
        .child(
            h_flex()
                .w_4()
                .flex_shrink_0()
                .justify_center()
                .when(row.is_directory, |element| {
                    element.child(
                        Icon::new(if row.expanded {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .xsmall()
                        .text_color(muted),
                    )
                }),
        )
        .child(
            Icon::new(entry_icon(row))
                .small()
                .flex_shrink_0()
                .text_color(muted),
        )
        .child(
            Label::new(row.name.clone())
                .text_sm()
                .truncate()
                .flex_1()
                .min_w_0(),
        )
        .on_click(move |_, _, cx| {
            click_panel.update(cx, |this, cx| this.activate_row(&click_path, cx));
        })
        .context_menu(move |menu, _, _| {
            file_row_menu(
                menu,
                menu_panel.clone(),
                menu_path.clone(),
                menu_is_directory,
            )
        })
        .into_any_element()
}

fn file_row_menu(
    menu: PopupMenu,
    panel: Entity<LeftSidebarPanel>,
    path: String,
    is_directory: bool,
) -> PopupMenu {
    let directory = directory_of(&path, is_directory);
    let new_file = {
        let panel = panel.clone();
        let directory = directory.clone();
        action_item(
            t!("file_tree.action.new_file"),
            IconName::FilePlus,
            move |_, cx| {
                panel.update(cx, |this, cx| this.create_entry(&directory, false, cx));
            },
        )
    };
    let new_folder = {
        let panel = panel.clone();
        let directory = directory.clone();
        action_item(
            t!("file_tree.action.new_folder"),
            IconName::FolderPlus,
            move |_, cx| {
                panel.update(cx, |this, cx| this.create_entry(&directory, true, cx));
            },
        )
    };
    let rename = {
        let panel = panel.clone();
        let path = path.clone();
        action_item(
            t!("file_tree.action.rename"),
            IconName::Pencil,
            move |window, cx| {
                panel.update(cx, |this, cx| this.start_rename(&path, window, cx));
            },
        )
    };
    let delete = {
        let panel = panel.clone();
        let path = path.clone();
        action_item(
            t!("file_tree.action.delete"),
            IconName::Trash,
            move |window, cx| {
                panel.update(cx, |this, cx| {
                    this.confirm_delete(&path, is_directory, window, cx);
                });
            },
        )
    };
    let reveal = {
        let panel = panel.clone();
        action_item(
            t!("file_tree.action.reveal"),
            IconName::FolderOpen,
            move |_, cx| {
                panel.update(cx, |this, cx| this.reveal_entry(&path, cx));
            },
        )
    };
    let refresh = {
        let panel = panel.clone();
        action_item(
            t!("file_tree.action.refresh"),
            IconName::RefreshCw,
            move |_, cx| {
                panel.update(cx, |this, cx| this.refresh(false, cx));
            },
        )
    };
    menu.item(new_file)
        .item(new_folder)
        .separator()
        .item(rename)
        .item(delete)
        .separator()
        .item(reveal)
        .item(refresh)
}

fn action_item(
    label: impl Into<SharedString>,
    icon: IconName,
    action: impl Fn(&mut Window, &mut App) + 'static,
) -> PopupMenuItem {
    PopupMenuItem::new(label)
        .icon(Icon::new(icon))
        .on_click(move |_, window, cx| action(window, cx))
}

fn entry_icon(row: &TreeRow) -> IconName {
    if row.is_directory {
        if row.expanded {
            IconName::FolderOpen
        } else {
            IconName::Folder
        }
    } else if row.is_canvas {
        IconName::Workflow
    } else if is_document_path(&row.path) {
        IconName::FileText
    } else {
        IconName::File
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
    directory: &str,
    default_name: &str,
    is_directory: bool,
) -> Result<String, app::AppError> {
    let parent = app::WorkspacePath::parse(directory)?;
    let entries = handle.list_project_entries(&parent).await?;
    let existing = entries
        .iter()
        .map(|entry| leaf_name(entry.path().as_str()).to_owned())
        .collect::<Vec<_>>();
    let name = unique_name(default_name, &existing);
    let path = parent.join(&name)?;
    if is_directory {
        handle.create_project_directory(&path).await?;
    } else {
        handle.create_project_file(&path).await?;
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

fn is_canvas_path(path: &str) -> bool {
    path.to_lowercase().ends_with(".json")
}

fn is_document_path(path: &str) -> bool {
    matches!(extension_of(path).as_str(), "md" | "markdown" | "txt")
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
    path == ancestor
        || path
            .strip_prefix(ancestor)
            .is_some_and(|rest| rest.starts_with('/'))
}

pub struct OutlineView;

impl Render for OutlineView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use super::{TreeEntry, flatten_visible_rows, replace_path_prefix, sort_entries, unique_name};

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
        assert!(rows.first().is_some_and(|row| row.is_canvas));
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
}
