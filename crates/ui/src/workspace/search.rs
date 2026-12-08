use std::collections::BTreeSet;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Disableable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::state::AppState;

pub struct ProjectSearchPanel {
    app_state: Entity<AppState>,
    query: Entity<InputState>,
    replacement: Entity<InputState>,
    case_sensitive: bool,
    report: Option<app::TextSearchReport>,
    selected: BTreeSet<String>,
    running: bool,
    replacing: bool,
    generation: u64,
    error: Option<app::AppError>,
    notice: Option<String>,
}

impl ProjectSearchPanel {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("doc.search.query_placeholder").into_owned())
        });
        let replacement = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("doc.search.replace_placeholder").into_owned())
        });
        Self {
            app_state,
            query,
            replacement,
            case_sensitive: false,
            report: None,
            selected: BTreeSet::new(),
            running: false,
            replacing: false,
            generation: 0,
            error: None,
            notice: None,
        }
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let query = self.query.read(cx).value().to_string();
        if query.is_empty() {
            return;
        }
        let request = app::TextSearchRequest::new(query);
        let request = if self.case_sensitive {
            request.with_case_sensitive(true)
        } else {
            request
        };
        let handle = self.app_state.read(cx).handle().clone();
        self.running = true;
        self.error = None;
        self.notice = None;
        self.generation = self.generation.saturating_add(1);
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let result = match handle.search_project_text(request) {
                Ok(task) => task.result().await,
                Err(error) => Err(error),
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    if panel.generation != generation {
                        return;
                    }
                    panel.running = false;
                    match result {
                        Ok(report) => {
                            panel.selected = report
                                .files()
                                .iter()
                                .map(|file| file.path().as_str().to_owned())
                                .collect();
                            panel.report = Some(report);
                        }
                        Err(error) => panel.error = Some(error),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn replace(&mut self, cx: &mut Context<Self>) {
        let Some(report) = self.report.as_ref() else {
            return;
        };
        let query = self.query.read(cx).value().to_string();
        if query.is_empty() {
            return;
        }
        let replacement = self.replacement.read(cx).value().to_string();
        let files = report
            .files()
            .iter()
            .filter(|file| self.selected.contains(file.path().as_str()))
            .map(|file| {
                let matches = file
                    .matches()
                    .iter()
                    .map(|mat| {
                        app::TextReplaceExpectedMatch::new(
                            mat.match_range(),
                            mat.snippet().matched().to_owned(),
                        )
                    })
                    .collect();
                app::TextReplaceFile::new(file.path().clone(), file.revision().clone(), matches)
                    .with_exceeded_cap(file.exceeded_cap())
            })
            .collect();
        let request = app::TextReplaceRequest::new(query, replacement, files);
        let request = if self.case_sensitive {
            request.with_case_sensitive(true)
        } else {
            request
        };
        let handle = self.app_state.read(cx).handle().clone();
        self.replacing = true;
        self.error = None;
        cx.spawn(async move |this, cx| {
            let result = match handle.replace_project_text(request) {
                Ok(task) => task.result().await,
                Err(error) => Err(error),
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    panel.replacing = false;
                    match result {
                        Ok(report) => {
                            panel.notice = Some(
                                t!(
                                    "doc.search.replaced",
                                    files = report.replaced_files(),
                                    matches = report.replaced_matches()
                                )
                                .into_owned(),
                            );
                            if !report.stopped() {
                                panel.search(cx);
                            }
                        }
                        Err(error) => panel.error = Some(error),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

#[derive(Clone, Debug)]
pub struct OpenSearchDocument(pub app::WorkspacePath);

impl gpui_kit::EventEmitter<OpenSearchDocument> for ProjectSearchPanel {}

impl Render for ProjectSearchPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let files = self
            .report
            .as_ref()
            .map(|report| report.files().to_vec())
            .unwrap_or_default();
        v_flex()
            .size_full()
            .gap_2()
            .p_4()
            .child(Label::new(t!("doc.search.title")).text_2xl())
            .child(
                h_flex()
                    .gap_2()
                    .child(Input::new(&self.query).w(px(320.0)))
                    .child(
                        Checkbox::new("search-case-sensitive")
                            .label(t!("doc.search.case_sensitive").into_owned())
                            .checked(self.case_sensitive)
                            .on_click(cx.listener(|this, checked, _, cx| {
                                this.case_sensitive = *checked;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("search-run")
                            .primary()
                            .label(if self.running {
                                t!("doc.search.running")
                            } else {
                                t!("doc.search.run")
                            })
                            .disabled(self.running)
                            .on_click(cx.listener(|this, _, _, cx| this.search(cx))),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(Input::new(&self.replacement).w(px(320.0)))
                    .child(
                        Button::new("search-replace")
                            .ghost()
                            .label(if self.replacing {
                                t!("doc.search.replacing")
                            } else {
                                t!("doc.search.confirm_replace")
                            })
                            .disabled(self.replacing || self.selected.is_empty())
                            .on_click(cx.listener(|this, _, _, cx| this.replace(cx))),
                    ),
            )
            .when_some(self.notice.as_ref(), |view, notice| {
                view.child(Label::new(notice.clone()).text_xs())
            })
            .when_some(self.error.as_ref(), |view, error| {
                view.child(
                    Label::new(crate::i18n::localize_error(error).message)
                        .text_xs()
                        .text_color(cx.theme().danger),
                )
            })
            .child(v_flex().gap_1().children(files.into_iter().map(|file| {
                let key = file.path().as_str().to_owned();
                let selected = self.selected.contains(&key);
                v_flex()
                    .gap_1()
                    .p_2()
                    .border_1()
                    .border_color(cx.theme().border)
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Checkbox::new(format!("search-file-{key}"))
                                    .checked(selected)
                                    .label(file.path().as_str().to_owned())
                                    .on_click(cx.listener({
                                        let key = key.clone();
                                        move |this, checked, _, cx| {
                                            if *checked {
                                                this.selected.insert(key.clone());
                                            } else {
                                                this.selected.remove(&key);
                                            }
                                            cx.notify();
                                        }
                                    })),
                            )
                            .child(
                                Label::new(
                                    t!("doc.search.matches", count = file.matches().len())
                                        .into_owned(),
                                )
                                .text_xs(),
                            ),
                    )
                    .children(file.matches().iter().take(20).map(|mat| {
                        let before = mat.snippet().before();
                        let matched = mat.snippet().matched();
                        let after = mat.snippet().after();
                        Label::new(format!(
                            "{}:{}  {before}{matched}{after}",
                            mat.line(),
                            mat.column()
                        ))
                        .text_xs()
                    }))
            })))
    }
}
