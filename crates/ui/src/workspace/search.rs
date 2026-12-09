use std::collections::BTreeSet;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::{action_button, clickable, icon_button, input_style, list_row, typography};
use crate::i18n::localize_count;

use crate::shell::root::control_size;
use crate::state::{AppState, ErrorCenter};

#[derive(Clone, Debug, PartialEq, Eq)]
enum SearchRow {
    File {
        file_index: usize,
        path: String,
        match_count: usize,
        selected: bool,
    },
    Match {
        file_index: usize,
        line: usize,
        column: usize,
        before: String,
        matched: String,
        after: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SearchMatchSummary {
    line: usize,
    column: usize,
    before: String,
    matched: String,
    after: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SearchFileSummary {
    file_index: usize,
    path: String,
    matches: Vec<SearchMatchSummary>,
}

fn flatten_search_rows(files: &[SearchFileSummary], selected: &BTreeSet<String>) -> Vec<SearchRow> {
    let mut rows = Vec::new();
    for file in files {
        rows.push(SearchRow::File {
            file_index: file.file_index,
            path: file.path.clone(),
            match_count: file.matches.len(),
            selected: selected.contains(&file.path),
        });
        rows.extend(file.matches.iter().map(|mat| SearchRow::Match {
            file_index: file.file_index,
            line: mat.line,
            column: mat.column,
            before: mat.before.clone(),
            matched: mat.matched.clone(),
            after: mat.after.clone(),
        }));
    }
    rows
}

fn search_rows(report: &app::TextSearchReport, selected: &BTreeSet<String>) -> Vec<SearchRow> {
    let files = report
        .files()
        .iter()
        .enumerate()
        .map(|(file_index, file)| SearchFileSummary {
            file_index,
            path: file.path().as_str().to_owned(),
            matches: file
                .matches()
                .iter()
                .map(|mat| SearchMatchSummary {
                    line: mat.line(),
                    column: mat.column(),
                    before: mat.snippet().before().to_owned(),
                    matched: mat.snippet().matched().to_owned(),
                    after: mat.snippet().after().to_owned(),
                })
                .collect(),
        })
        .collect::<Vec<_>>();
    flatten_search_rows(&files, selected)
}

fn file_icon(path: &str) -> IconName {
    if path.ends_with(".canvas.json") {
        IconName::Workflow
    } else {
        IconName::FileText
    }
}

pub struct ProjectSearchPanel {
    app_state: Entity<AppState>,
    query: Entity<InputState>,
    replacement: Entity<InputState>,
    case_sensitive: bool,
    report: Option<app::TextSearchReport>,
    selected: BTreeSet<String>,
    rows: Arc<Vec<SearchRow>>,
    running: bool,
    replacing: bool,
    task: Option<Task<()>>,
    app_task: Option<app::TaskId>,
    notice: Option<String>,
    _subscriptions: [Subscription; 2],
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
        let subscriptions = [&query, &replacement].map(|input| {
            cx.subscribe(input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Focus | InputEvent::Blur) {
                    cx.notify();
                }
            })
        });
        Self {
            app_state,
            query,
            replacement,
            case_sensitive: false,
            report: None,
            selected: BTreeSet::new(),
            rows: Arc::new(Vec::new()),
            running: false,
            replacing: false,
            task: None,
            app_task: None,
            notice: None,
            _subscriptions: subscriptions,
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
        self.cancel_app_task(cx);
        self.running = true;
        self.notice = None;
        self.report = None;
        self.selected.clear();
        self.rows = Arc::new(Vec::new());
        let task = match handle.search_project_text(request) {
            Ok(task) => task,
            Err(error) => {
                self.running = false;
                ErrorCenter::report("workspace.search", error, cx);
                cx.notify();
                return;
            }
        };
        self.app_task = Some(task.id().clone());
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = task.result().await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    panel.running = false;
                    panel.app_task = None;
                    match result {
                        Ok(report) => {
                            panel.selected = report
                                .files()
                                .iter()
                                .map(|file| file.path().as_str().to_owned())
                                .collect();
                            let rows = search_rows(&report, &panel.selected);
                            panel.rows = Arc::new(rows);
                            panel.report = Some(report);
                        }
                        Err(error) => ErrorCenter::report("workspace.search", error, cx),
                    }
                    cx.notify();
                });
            }
        }));
    }

    fn cancel_app_task(&mut self, cx: &mut Context<Self>) {
        let Some(task_id) = self.app_task.take() else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        match handle.cancel(&task_id) {
            Ok(()) => {}
            Err(error) if error.code().as_str() == "app.task_not_found" => {}
            Err(error) => {
                logging::warn!(reason = ?error, "project search task could not be cancelled")
            }
        }
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        self.cancel_app_task(cx);
        self.task = None;
        self.running = false;
        cx.notify();
    }

    fn rebuild_rows(&mut self) {
        self.rows = Arc::new(
            self.report
                .as_ref()
                .map(|report| search_rows(report, &self.selected))
                .unwrap_or_default(),
        );
    }

    fn toggle_file(&mut self, file_index: usize, checked: bool, cx: &mut Context<Self>) {
        let path = self
            .report
            .as_ref()
            .and_then(|report| report.files().get(file_index))
            .map(|file| file.path().as_str().to_owned());
        let Some(path) = path else {
            return;
        };
        if checked {
            self.selected.insert(path);
        } else {
            self.selected.remove(&path);
        }
        self.rebuild_rows();
        cx.notify();
    }

    fn open_result(&mut self, file_index: usize, cx: &mut Context<Self>) {
        let path = self
            .report
            .as_ref()
            .and_then(|report| report.files().get(file_index))
            .map(|file| file.path().clone());
        let Some(path) = path else {
            return;
        };
        cx.emit(OpenSearchDocument(path));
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
                            if !report.stopped() {
                                panel.search(cx);
                            }
                            panel.notice = Some(
                                t!(
                                    "doc.search.replaced",
                                    files = localize_count(
                                        "doc.search.file_count",
                                        report.replaced_files()
                                    ),
                                    matches = localize_count(
                                        "doc.search.match_count",
                                        report.replaced_matches()
                                    )
                                )
                                .into_owned(),
                            );
                        }
                        Err(error) => ErrorCenter::report("workspace.search.replace", error, cx),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

fn result_row(
    index: usize,
    row: &SearchRow,
    panel: Entity<ProjectSearchPanel>,
    cx: &mut App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    match row {
        SearchRow::File {
            file_index,
            path,
            match_count,
            selected,
        } => {
            let file_index = *file_index;
            let colors = &cx.global::<AppTheme>().colors;
            h_flex()
                .id(SharedString::from(format!("search-file-row-{path}")))
                .w_full()
                .gap_2()
                .px_2()
                .py_1()
                .items_center()
                .bg(colors.surface.sunken)
                .when(*selected, |row| {
                    row.bg(colors.surface.sunken.blend(colors.state.selected))
                })
                .child(
                    clickable(
                        Checkbox::new(SharedString::from(format!("search-file-check-{path}"))),
                        true,
                    )
                    .checked(*selected)
                    .accessibility_label(path.clone())
                    .on_click({
                        let panel = panel.clone();
                        move |checked, _, cx| {
                            panel.update(cx, |panel, cx| {
                                panel.toggle_file(file_index, *checked, cx);
                            });
                        }
                    }),
                )
                .child(Icon::new(file_icon(path)).small().text_color(muted))
                .child(Label::new(path.clone()).text_sm().truncate().flex_1())
                .child(
                    Label::new(localize_count("doc.search.matches", *match_count))
                        .text_xs()
                        .text_color(muted),
                )
                .into_any_element()
        }
        SearchRow::Match {
            file_index,
            line,
            column,
            before,
            matched,
            after,
        } => {
            let file_index = *file_index;
            list_row(
                ElementId::named_usize("search-match-row", index),
                true,
                false,
                cx,
            )
            .accessibility_label(format!("{line}:{column} {before}{matched}{after}"))
            .w_full()
            .gap_2()
            .px_2()
            .py_1()
            .items_center()
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(
                        Label::new(format!("{line}:{column}"))
                            .text_xs()
                            .text_color(muted),
                    )
                    .child(
                        Label::new(format!("{before}{matched}{after}"))
                            .text_sm()
                            .truncate()
                            .flex_1()
                            .highlights(matched.clone()),
                    ),
            )
            .on_click({
                let panel = panel.clone();
                move |_, _, cx| {
                    panel.update(cx, |panel, cx| panel.open_result(file_index, cx));
                }
            })
            .into_any_element()
        }
    }
}

#[derive(Clone, Debug)]
pub struct OpenSearchDocument(pub app::WorkspacePath);

impl gpui_kit::EventEmitter<OpenSearchDocument> for ProjectSearchPanel {}

impl Render for ProjectSearchPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows.clone();
        let panel = cx.entity();
        let muted = cx.theme().muted_foreground;
        let empty_message = if self.running {
            t!("doc.search.running")
        } else if self.report.is_some() {
            t!("doc.search.no_results")
        } else {
            t!("doc.search.empty")
        };
        let size = control_size(cx);
        let theme = cx.global::<AppTheme>();
        v_flex()
            .size_full()
            .gap_2()
            .p_4()
            .bg(theme.colors.surface.panel)
            .child(
                typography(div(), TypographyRole::PanelTitle, size, cx)
                    .child(t!("doc.search.title").into_owned()),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(
                        input_style(
                            Input::new(&self.query).prefix(Icon::new(IconName::Search).small()),
                            size,
                            true,
                            self.query.read(cx).focus_handle(cx).is_focused(window),
                            false,
                            cx,
                        )
                        .flex_1()
                        .min_w_32(),
                    )
                    .child(
                        clickable(Checkbox::new("search-case-sensitive"), true)
                            .label(t!("doc.search.case_sensitive").into_owned())
                            .checked(self.case_sensitive)
                            .on_click(cx.listener(|this, checked, _, cx| {
                                this.case_sensitive = *checked;
                                cx.notify();
                            })),
                    )
                    .child(
                        action_button("search-run", true, cx)
                            .primary()
                            .with_size(control_size(cx))
                            .label(t!("doc.search.run"))
                            .on_click(cx.listener(|this, _, _, cx| this.search(cx))),
                    )
                    .when(self.running, |row| {
                        row.child(
                            icon_button(
                                "search-stop",
                                IconName::Square,
                                t!("doc.search.stop"),
                                true,
                                cx,
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                        )
                        .child(Icon::new(IconName::LoaderCircle).small().text_color(muted))
                        .child(
                            Label::new(t!("doc.search.running"))
                                .text_xs()
                                .text_color(muted),
                        )
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(
                        input_style(
                            Input::new(&self.replacement),
                            size,
                            true,
                            self.replacement
                                .read(cx)
                                .focus_handle(cx)
                                .is_focused(window),
                            false,
                            cx,
                        )
                        .flex_1()
                        .min_w_32(),
                    )
                    .child(
                        action_button(
                            "search-replace",
                            !self.replacing && !self.selected.is_empty(),
                            cx,
                        )
                        .ghost()
                        .with_size(control_size(cx))
                        .label(if self.replacing {
                            t!("doc.search.replacing")
                        } else {
                            t!("doc.search.confirm_replace")
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.replace(cx))),
                    ),
            )
            .when_some(self.notice.as_ref(), |view, notice| {
                view.child(Label::new(notice.clone()).text_xs())
            })
            .when_some(self.report.as_ref(), |view, report| {
                view.child(
                    Label::new(t!(
                        "doc.search.summary",
                        matches = localize_count("doc.search.result_count", report.total_matches()),
                        files = localize_count("doc.search.file_count", report.files().len())
                    ))
                    .text_xs()
                    .text_color(muted),
                )
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .when(rows.is_empty(), |state| {
                        state
                            .size_full()
                            .items_center()
                            .justify_center()
                            .gap_2()
                            .child(Icon::new(IconName::Search).large().text_color(muted))
                            .child(Label::new(empty_message).text_sm().text_color(muted))
                    })
                    .when(!rows.is_empty(), |state| {
                        state.child(
                            uniform_list(
                                "project-search-results",
                                rows.len(),
                                move |range, _, cx| {
                                    range
                                        .filter_map(|index| {
                                            rows.get(index).map(|row| {
                                                result_row(index, row, panel.clone(), cx)
                                            })
                                        })
                                        .collect::<Vec<AnyElement>>()
                                },
                            )
                            .flex_1()
                            .min_h_0(),
                        )
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use gpui_kit::assets::IconName;

    use super::{SearchFileSummary, SearchMatchSummary, SearchRow, file_icon, flatten_search_rows};

    fn summary(file_index: usize, path: &str, lines: &[(usize, usize)]) -> SearchFileSummary {
        SearchFileSummary {
            file_index,
            path: path.to_owned(),
            matches: lines
                .iter()
                .map(|(line, column)| SearchMatchSummary {
                    line: *line,
                    column: *column,
                    before: "before ".to_owned(),
                    matched: "needle".to_owned(),
                    after: " after".to_owned(),
                })
                .collect(),
        }
    }

    #[test]
    fn flatten_puts_each_match_under_its_file_header() {
        let files = vec![
            summary(0, "notes.md", &[(2, 5), (9, 1)]),
            summary(1, "scene.canvas.json", &[(1, 1)]),
        ];
        let selected = BTreeSet::from(["notes.md".to_owned()]);

        let rows = flatten_search_rows(&files, &selected);

        let expected = vec![
            SearchRow::File {
                file_index: 0,
                path: "notes.md".to_owned(),
                match_count: 2,
                selected: true,
            },
            SearchRow::Match {
                file_index: 0,
                line: 2,
                column: 5,
                before: "before ".to_owned(),
                matched: "needle".to_owned(),
                after: " after".to_owned(),
            },
            SearchRow::Match {
                file_index: 0,
                line: 9,
                column: 1,
                before: "before ".to_owned(),
                matched: "needle".to_owned(),
                after: " after".to_owned(),
            },
            SearchRow::File {
                file_index: 1,
                path: "scene.canvas.json".to_owned(),
                match_count: 1,
                selected: false,
            },
            SearchRow::Match {
                file_index: 1,
                line: 1,
                column: 1,
                before: "before ".to_owned(),
                matched: "needle".to_owned(),
                after: " after".to_owned(),
            },
        ];
        assert_eq!(rows, expected);
    }

    #[test]
    fn flatten_keeps_a_file_without_matches_as_a_single_row() {
        let files = vec![summary(3, "empty.md", &[])];

        let rows = flatten_search_rows(&files, &BTreeSet::new());

        assert_eq!(
            rows,
            vec![SearchRow::File {
                file_index: 3,
                path: "empty.md".to_owned(),
                match_count: 0,
                selected: false,
            }]
        );
    }

    #[test]
    fn file_icon_follows_the_file_kind() {
        assert_eq!(file_icon("notes.md"), IconName::FileText);
        assert_eq!(file_icon("scene.canvas.json"), IconName::Workflow);
    }
}
