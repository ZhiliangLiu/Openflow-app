use std::collections::HashSet;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::{Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::state::{AppState, AppStateEvent, UiPreferences};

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

pub struct LeftSidebarPanel {
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    filter: Entity<InputState>,
    entries: Vec<app::ProjectEntry>,
    expanded: HashSet<String>,
    tab: LeftTab,
    skills: Vec<app::SkillEntry>,
    error: Option<app::AppError>,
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
                this.refresh(cx);
            }
        });
        let mut panel = Self {
            app_state: app_state.clone(),
            prefs,
            filter,
            entries: Vec::new(),
            expanded: HashSet::new(),
            tab: LeftTab::Files,
            skills: Vec::new(),
            error: None,
            _subscriptions: vec![subscription],
        };
        let subscription = cx.subscribe(&app_state, |this, _, event: &AppStateEvent, cx| {
            if matches!(
                event,
                AppStateEvent::ProjectChanged | AppStateEvent::SnapshotReplaced
            ) {
                this.refresh(cx);
                this.load_skills(cx);
            }
        });
        panel._subscriptions.push(subscription);
        panel.refresh(cx);
        panel.load_skills(cx);
        panel
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        if self.app_state.read(cx).project().is_none() {
            self.entries.clear();
            cx.notify();
            return;
        }
        let root = app::WorkspacePath::parse("").ok();
        let Some(root) = root else {
            return;
        };
        cx.spawn(async move |this, cx| {
            if let Ok(entries) = handle.list_project_entries(&root).await
                && let Some(this) = this.upgrade()
            {
                this.update(cx, |panel, cx| {
                    panel.entries = entries;
                    cx.notify();
                });
            }
        })
        .detach();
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

    pub fn reveal_path(&mut self, _path: &app::WorkspacePath, _cx: &mut Context<Self>) {}

    fn filtered_entries(&self, cx: &Context<Self>) -> Vec<app::ProjectEntry> {
        let query = self.filter.read(cx).value().to_ascii_lowercase();
        self.entries
            .iter()
            .filter(|entry| {
                query.is_empty() || entry.path().as_str().to_ascii_lowercase().contains(&query)
            })
            .cloned()
            .collect()
    }

    fn open_entry(&mut self, entry: app::ProjectEntry, cx: &mut Context<Self>) {
        if entry.is_directory() {
            let path = entry.path().as_str().to_owned();
            if !self.expanded.insert(path.clone()) {
                self.expanded.remove(&path);
            }
            cx.notify();
        } else if entry.path().as_str().ends_with(".canvas.json")
            || entry.path().as_str().ends_with(".json")
        {
            cx.emit(FileTreeEvent::OpenCanvas(entry.path().clone()));
        } else {
            cx.emit(FileTreeEvent::OpenDocument(entry.path().clone()));
        }
    }

    fn create_file(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let path = app::WorkspacePath::parse("文档.md").ok();
        let Some(path) = path else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = handle.create_project_file(&path).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    match result {
                        Ok(()) => panel.refresh(cx),
                        Err(error) => panel.error = Some(error),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn create_directory(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let path = app::WorkspacePath::parse("新建文件夹").ok();
        let Some(path) = path else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = handle.create_project_directory(&path).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    match result {
                        Ok(()) => panel.refresh(cx),
                        Err(error) => panel.error = Some(error),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn insert_skill(&mut self, skill: &app::SkillEntry, cx: &mut Context<Self>) {
        let _ = skill;
        let _ = cx;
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
        let entries = self.filtered_entries(cx);
        let mut body = v_flex().gap_1();
        match self.tab {
            LeftTab::Files => {
                for entry in entries {
                    let name = entry
                        .path()
                        .as_str()
                        .rsplit('/')
                        .next()
                        .unwrap_or(entry.path().as_str())
                        .to_owned();
                    let is_dir = entry.is_directory();
                    body = body.child(
                        Button::new(format!("file-tree-{}", entry.path().as_str()))
                            .ghost()
                            .w_full()
                            .label(if is_dir { format!("▸ {name}") } else { name })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_entry(entry.clone(), cx);
                            })),
                    );
                }
            }
            LeftTab::Outline => {
                body = body.child(
                    Label::new(t!("file_tree.outline.empty"))
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                );
            }
            LeftTab::Assets => {
                body = body.child(
                    Label::new(t!("file_tree.assets.empty"))
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                );
            }
            LeftTab::Skills => {
                for skill in &self.skills {
                    let name = skill.name.clone();
                    body = body.child(
                        Button::new(format!("skill-{name}"))
                            .ghost()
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
            }
        }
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
                            .small()
                            .label(t!(key))
                            .when(self.tab == tab, |button| button.selected(true))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.tab = tab;
                                cx.notify();
                            }))
                    })),
            )
            .child(
                h_flex()
                    .gap_1()
                    .child(Input::new(&self.filter).xsmall())
                    .child(
                        Button::new("file-tree-new-file")
                            .ghost()
                            .xsmall()
                            .label("+")
                            .on_click(cx.listener(|this, _, _, cx| this.create_file(cx))),
                    )
                    .child(
                        Button::new("file-tree-new-folder")
                            .ghost()
                            .xsmall()
                            .label("▱")
                            .on_click(cx.listener(|this, _, _, cx| this.create_directory(cx))),
                    ),
            )
            .child(v_flex().flex_1().min_h_0().gap_1().child(body))
            .when_some(self.error.as_ref(), |view, error| {
                view.child(
                    Label::new(crate::i18n::localize_error(error).message)
                        .text_xs()
                        .text_color(cx.theme().danger),
                )
            })
    }
}

pub struct OutlineView;

impl Render for OutlineView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}
