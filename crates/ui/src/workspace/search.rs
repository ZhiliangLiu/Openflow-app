use std::collections::BTreeSet;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::base::{Scrollbar, h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Escape, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{SharedAppTheme, TypographyRole};

use crate::design::icons::{Concept, concept};
use crate::design::{
    CheckboxField, IconButton, InputField, PanelHeader, Row, SearchField, action_button_sized,
    typography,
};
use crate::i18n::localize_count;

use crate::shell::root::control_size;
use crate::state::{AppState, AppStateEvent, ErrorCenter};

#[derive(Clone, Debug, PartialEq, Eq)]
enum SearchRow {
    File {
        file_index: usize,
        path: String,
        match_count: usize,
        exceeded_cap: bool,
    },
    Match {
        file_index: usize,
        path: String,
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
    exceeded_cap: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SearchFileMeta {
    path: String,
    match_count: usize,
    exceeded_cap: bool,
}

#[derive(Clone, Debug, Default)]
struct SearchResultsState {
    files: Vec<SearchFileMeta>,
    rows: Arc<Vec<SearchRow>>,
    selected: BTreeSet<String>,
    selected_file_count: usize,
    selected_match_count: usize,
}

impl SearchResultsState {
    fn from_summaries(summaries: &[SearchFileSummary]) -> Self {
        let mut files = Vec::with_capacity(summaries.len());
        let mut selected = BTreeSet::new();
        let mut selected_file_count = 0usize;
        let mut selected_match_count = 0usize;
        for file in summaries {
            let match_count = file.matches.len();
            if !file.exceeded_cap && selected.insert(file.path.clone()) {
                selected_file_count += 1;
                selected_match_count += match_count;
            }
            files.push(SearchFileMeta {
                path: file.path.clone(),
                match_count,
                exceeded_cap: file.exceeded_cap,
            });
        }
        Self {
            files,
            rows: Arc::new(flatten_search_rows(summaries)),
            selected,
            selected_file_count,
            selected_match_count,
        }
    }

    fn from_report(report: &app::TextSearchReport) -> Self {
        let summaries = report
            .files()
            .iter()
            .enumerate()
            .map(|(file_index, file)| SearchFileSummary {
                file_index,
                path: file.path().as_str().to_owned(),
                exceeded_cap: file.exceeded_cap(),
                matches: file
                    .matches()
                    .iter()
                    .map(|matched| SearchMatchSummary {
                        line: matched.line(),
                        column: matched.column(),
                        before: matched.snippet().before().to_owned(),
                        matched: matched.snippet().matched().to_owned(),
                        after: matched.snippet().after().to_owned(),
                    })
                    .collect(),
            })
            .collect::<Vec<_>>();
        Self::from_summaries(&summaries)
    }

    fn clear(&mut self) {
        self.files.clear();
        self.rows = Arc::new(Vec::new());
        self.selected.clear();
        self.selected_file_count = 0;
        self.selected_match_count = 0;
    }

    fn toggle_file(&mut self, file_index: usize, checked: bool, replacing: bool) -> bool {
        if replacing {
            return false;
        }
        let Some(meta) = self.files.get(file_index) else {
            return false;
        };
        if meta.exceeded_cap {
            return false;
        }
        if checked {
            if self.selected.insert(meta.path.clone()) {
                self.selected_file_count += 1;
                self.selected_match_count += meta.match_count;
                true
            } else {
                false
            }
        } else if self.selected.remove(&meta.path) {
            self.selected_file_count = self.selected_file_count.saturating_sub(1);
            self.selected_match_count = self.selected_match_count.saturating_sub(meta.match_count);
            true
        } else {
            false
        }
    }

    fn is_file_selected(&self, path: &str, exceeded_cap: bool) -> bool {
        !exceeded_cap && self.selected.contains(path)
    }

    fn selected_counts(&self) -> (usize, usize) {
        (self.selected_file_count, self.selected_match_count)
    }

    fn selected_paths(&self) -> &BTreeSet<String> {
        &self.selected
    }

    fn has_selected(&self) -> bool {
        !self.selected.is_empty()
    }

    fn rows(&self) -> Arc<Vec<SearchRow>> {
        self.rows.clone()
    }
}

fn flatten_search_rows(files: &[SearchFileSummary]) -> Vec<SearchRow> {
    let total_rows = files.iter().map(|file| 1 + file.matches.len()).sum();
    let mut rows = Vec::with_capacity(total_rows);
    for file in files {
        rows.push(SearchRow::File {
            file_index: file.file_index,
            path: file.path.clone(),
            match_count: file.matches.len(),
            exceeded_cap: file.exceeded_cap,
        });
        rows.extend(file.matches.iter().map(|matched| SearchRow::Match {
            file_index: file.file_index,
            path: file.path.clone(),
            line: matched.line,
            column: matched.column,
            before: matched.before.clone(),
            matched: matched.matched.clone(),
            after: matched.after.clone(),
        }));
    }
    rows
}

pub struct ProjectSearchPanel {
    app_state: Entity<AppState>,
    query: Entity<InputState>,
    replacement: Entity<InputState>,
    case_sensitive: bool,
    report: Option<app::TextSearchReport>,
    results: SearchResultsState,
    scroll: UniformListScrollHandle,
    running: bool,
    replacing: bool,
    replace_generation: u64,
    task: Option<Task<()>>,
    app_task: Option<app::TaskId>,
    notice: Option<String>,
    _subscriptions: Vec<Subscription>,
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
        let mut subscriptions: Vec<Subscription> = [&query, &replacement]
            .into_iter()
            .map(|input| {
                cx.subscribe(input, |this, input, event: &InputEvent, cx| match event {
                    InputEvent::Change if input == this.query => this.clear_search(cx),
                    InputEvent::PressEnter { .. } if input == this.query => this.search(cx),
                    InputEvent::Change | InputEvent::PressEnter { .. } => {}
                    InputEvent::Focus | InputEvent::Blur => cx.notify(),
                })
            })
            .collect();
        subscriptions.push(
            cx.subscribe(&app_state, |this, _, event: &AppStateEvent, cx| {
                if matches!(event, AppStateEvent::ProjectChanged) {
                    this.replace_generation = this.replace_generation.wrapping_add(1);
                    this.replacing = false;
                    this.clear_search(cx);
                }
            }),
        );
        Self {
            app_state,
            query,
            replacement,
            case_sensitive: false,
            report: None,
            results: SearchResultsState::default(),
            scroll: UniformListScrollHandle::new(),
            running: false,
            replacing: false,
            replace_generation: 0,
            task: None,
            app_task: None,
            notice: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn focus_query(&self, window: &mut Window, cx: &mut App) {
        self.query.read(cx).focus_handle(cx).focus(window, cx);
    }

    pub(crate) fn snapshot_seed_search(
        &mut self,
        query: &str,
        replacement: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query_value = query.to_owned();
        let replacement_value = replacement.to_owned();
        self.query.update(cx, |input, cx| {
            input.set_value(query_value, window, cx);
        });
        self.replacement.update(cx, |input, cx| {
            input.set_value(replacement_value, window, cx);
        });
        self.search(cx);
        self.focus_query(window, cx);
    }

    pub(crate) fn snapshot_search_ready(&self) -> bool {
        !self.running && self.report.is_some()
    }

    fn clear_search(&mut self, cx: &mut Context<Self>) {
        self.stop(cx);
        self.notice = None;
        self.report = None;
        self.results.clear();
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        if self.replacing {
            return;
        }
        self.clear_search(cx);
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
        let origin_project = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        let handle = self.app_state.read(cx).handle().clone();
        self.running = true;
        let task = match handle.search_project_text(request) {
            Ok(task) => task,
            Err(error) => {
                self.running = false;
                ErrorCenter::report("workspace.search", error, cx);
                cx.notify();
                return;
            }
        };
        let task_id = task.id().clone();
        self.app_task = Some(task_id.clone());
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = task.result().await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    if panel.app_task.as_ref() != Some(&task_id) {
                        return;
                    }
                    panel.running = false;
                    panel.app_task = None;
                    let current_project = panel
                        .app_state
                        .read(cx)
                        .project()
                        .map(|project| project.directory().to_path_buf());
                    if current_project != origin_project {
                        panel.results.clear();
                        panel.report = None;
                        cx.notify();
                        return;
                    }
                    match result {
                        Ok(report) => {
                            panel.results = SearchResultsState::from_report(&report);
                            panel.report = Some(report);
                            panel.scroll.scroll_to_item(0, ScrollStrategy::Top);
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

    fn toggle_file(&mut self, file_index: usize, checked: bool, cx: &mut Context<Self>) {
        if self
            .results
            .toggle_file(file_index, checked, self.replacing)
        {
            cx.notify();
        }
    }

    fn is_file_selected(&self, path: &str, exceeded_cap: bool) -> bool {
        self.results.is_file_selected(path, exceeded_cap)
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
        if self.replacing || !self.results.has_selected() {
            return;
        }
        let Some(report) = self.report.as_ref() else {
            return;
        };
        let query = self.query.read(cx).value().to_string();
        if query.is_empty() {
            return;
        }
        let replacement = self.replacement.read(cx).value().to_string();
        let selected_paths = self.results.selected_paths();
        let files = report
            .files()
            .iter()
            .filter(|file| !file.exceeded_cap() && selected_paths.contains(file.path().as_str()))
            .map(|file| {
                let matches = file
                    .matches()
                    .iter()
                    .map(|matched| {
                        app::TextReplaceExpectedMatch::new(
                            matched.match_range(),
                            matched.snippet().matched().to_owned(),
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
        let origin_project = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        let handle = self.app_state.read(cx).handle().clone();
        self.replace_generation = self.replace_generation.wrapping_add(1);
        let generation = self.replace_generation;
        self.replacing = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = match handle.replace_project_text(request) {
                Ok(task) => task.result().await,
                Err(error) => Err(error),
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    let current_project = panel
                        .app_state
                        .read(cx)
                        .project()
                        .map(|project| project.directory().to_path_buf());
                    if panel.replace_generation != generation || current_project != origin_project {
                        return;
                    }
                    panel.replacing = false;
                    match result {
                        Ok(report) => {
                            panel.search(cx);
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
    row: &SearchRow,
    panel: Entity<ProjectSearchPanel>,
    replacing: bool,
    cx: &mut App,
) -> AnyElement {
    let theme = SharedAppTheme::get(cx);
    let muted = theme.colors.text.muted;
    match row {
        SearchRow::File {
            file_index,
            path,
            match_count,
            exceeded_cap,
        } => {
            let file_index = *file_index;
            let selected = panel.read(cx).is_file_selected(path, *exceeded_cap);
            let icon = if path.ends_with(".canvas.json") {
                concept(Concept::Canvas)
            } else {
                concept(Concept::Document)
            };
            let tooltip_path = path.clone();
            Row::new(SharedString::from(format!("search-file-row-{path}")))
                .leading(
                    h_flex()
                        .items_center()
                        .gap(theme.style.space.control_gap)
                        .child(
                            CheckboxField::new(
                                SharedString::from(format!("search-file-check-{path}")),
                                selected,
                            )
                            .disabled(*exceeded_cap || replacing)
                            .when(*exceeded_cap, |checkbox| {
                                checkbox.tooltip(t!("doc.search.over_cap_excluded"))
                            })
                            .accessibility_label(path.clone())
                            .on_change({
                                let panel = panel.clone();
                                move |checked, _, cx| {
                                    panel.update(cx, |panel, cx| {
                                        panel.toggle_file(file_index, *checked, cx);
                                    });
                                }
                            }),
                        )
                        .child(Icon::new(icon).small().text_color(muted)),
                )
                .label(path.clone())
                .hide_label()
                .child(
                    typography(
                        div()
                            .id(SharedString::from(format!("search-file-path-{path}")))
                            .flex_1()
                            .min_w_0()
                            .whitespace_nowrap()
                            .text_ellipsis_middle()
                            .tooltip(move |window, cx| {
                                Tooltip::new(SharedString::from(tooltip_path.clone()))
                                    .build(window, cx)
                            }),
                        TypographyRole::Control,
                        theme.style.default_size,
                        cx,
                    )
                    .text_color(theme.colors.text.primary)
                    .child(path.clone()),
                )
                .trailing(
                    typography(
                        Label::new(localize_count("doc.search.matches", *match_count)),
                        TypographyRole::Metadata,
                        theme.style.default_size,
                        cx,
                    )
                    .text_color(muted),
                )
                .into_any_element()
        }
        SearchRow::Match {
            file_index,
            path,
            line,
            column,
            before,
            matched,
            after,
        } => {
            let file_index = *file_index;
            let before_text = before.trim_start();
            let accessible_label =
                format!("{path} {line}:{column} {before_text}{matched}{after}");
            let tooltip_text =
                SharedString::from(format!("{line}:{column} {before_text}{matched}{after}"));
            Row::new(SharedString::from(format!(
                "search-match-row-{path}-{line}-{column}"
            )))
            .depth(1)
            .label(accessible_label)
            .hide_label()
            .on_click({
                let panel = panel.clone();
                move |_, _, cx| {
                    panel.update(cx, |panel, cx| panel.open_result(file_index, cx));
                }
            })
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap(theme.style.space.control_padding_x)
                    .child(
                        typography(
                            div()
                                .min_w(theme.style.size_metrics(theme.style.default_size).text * 4.)
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .text_right(),
                            TypographyRole::Metadata,
                            theme.style.default_size,
                            cx,
                        )
                        .text_color(muted)
                        .child(format!("{line}:{column}")),
                    )
                    .child(
                        h_flex()
                            .id(SharedString::from(format!(
                                "search-match-snippet-{path}-{line}-{column}"
                            )))
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .items_center()
                            .tooltip(move |window, cx| {
                                Tooltip::new(tooltip_text.clone()).build(window, cx)
                            })
                            .child(
                                typography(
                                    h_flex()
                                        .max_w(relative(0.35))
                                        .min_w_0()
                                        .justify_end()
                                        .overflow_hidden()
                                        .whitespace_nowrap(),
                                    TypographyRole::Code,
                                    theme.style.default_size,
                                    cx,
                                )
                                .text_color(theme.colors.text.secondary)
                                .child(div().flex_shrink_0().child(before_text.to_owned())),
                            )
                            .child(
                                typography(
                                    div().min_w_0().truncate(),
                                    TypographyRole::Code,
                                    theme.style.default_size,
                                    cx,
                                )
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.colors.text.primary)
                                .child(matched.clone()),
                            )
                            .child(
                                typography(
                                    div().flex_1().min_w_0().truncate(),
                                    TypographyRole::Code,
                                    theme.style.default_size,
                                    cx,
                                )
                                .text_color(theme.colors.text.secondary)
                                .child(after.clone()),
                            ),
                    ),
            )
            .into_any_element()
        }
    }
}

#[derive(Clone, Debug)]
pub struct OpenSearchDocument(pub app::WorkspacePath);

impl gpui_kit::EventEmitter<OpenSearchDocument> for ProjectSearchPanel {}

#[derive(Clone, Debug)]
pub struct CloseSearch;

impl gpui_kit::EventEmitter<CloseSearch> for ProjectSearchPanel {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SearchEscape {
    Ignore,
    Close,
    Clear,
}

fn search_escape(composing: bool, query: &str) -> SearchEscape {
    if composing {
        SearchEscape::Ignore
    } else if query.is_empty() {
        SearchEscape::Close
    } else {
        SearchEscape::Clear
    }
}

impl Render for ProjectSearchPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.results.rows();
        let (file_count, match_count) = self.results.selected_counts();
        let panel = cx.entity();
        let case_view = panel.downgrade();
        let replacing = self.replacing;
        let can_search = !replacing && !self.query.read(cx).value().is_empty();
        let theme = SharedAppTheme::get(cx);
        let muted = theme.colors.text.muted;
        let empty_message = if self.running {
            t!("doc.search.running")
        } else if self.report.is_some() {
            t!("doc.search.no_results")
        } else {
            t!("doc.search.empty")
        };
        let size = control_size(cx);
        let gap = theme.style.space.control_gap;
        let scroll = self.scroll.clone();
        v_flex()
            .size_full()
            .min_w_0()
            .min_h_0()
            .bg(theme.colors.surface.panel)
            .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                let (composing, query) = {
                    let input = this.query.read(cx);
                    (input.is_composing(), input.value())
                };
                if search_escape(composing, query.as_str()) == SearchEscape::Close {
                    cx.stop_propagation();
                    cx.emit(CloseSearch);
                }
            }))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key != "escape" {
                    return;
                }
                let (composing, query) = {
                    let input = this.query.read(cx);
                    (input.is_composing(), input.value())
                };
                cx.stop_propagation();
                match search_escape(composing, query.as_str()) {
                    SearchEscape::Ignore => {}
                    SearchEscape::Close => cx.emit(CloseSearch),
                    SearchEscape::Clear => {
                        this.query.update(cx, |input, cx| input.clean(window, cx));
                        this.clear_search(cx);
                        this.focus_query(window, cx);
                    }
                }
            }))
            .child(
                PanelHeader::new("workspace-search-title")
                    .title(t!("doc.search.title").into_owned())
                    .trailing(
                        IconButton::new(
                            "search-close",
                            concept(Concept::Close),
                            t!("doc.search.close"),
                        )
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(CloseSearch))),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .min_w_0()
                    .gap(theme.style.space.section_gap)
                    .p(theme.style.space.panel_padding)
                    .child(
                        h_flex()
                            .w_full()
                            .gap(gap)
                            .items_center()
                            .flex_wrap()
                            .child(
                                div().flex_1().min_w_32().child(
                                    SearchField::new(&self.query)
                                        .with_size(size)
                                        .disabled(replacing),
                                ),
                            )
                            .child(
                                CheckboxField::new("search-case-sensitive", self.case_sensitive)
                                    .label(t!("doc.search.case_sensitive").into_owned())
                                    .disabled(self.replacing)
                                    .on_change(move |checked, _, cx| {
                                        if let Some(view) = case_view.upgrade() {
                                            view.update(cx, |this, cx| {
                                                this.case_sensitive = *checked;
                                                this.clear_search(cx);
                                            });
                                        }
                                    }),
                            )
                            .child(
                                action_button_sized("search-run", can_search, size, cx)
                                    .primary()
                                    .label(t!("doc.search.run"))
                                    .on_click(cx.listener(|this, _, _, cx| this.search(cx))),
                            )
                            .when(self.running, |row| {
                                row.child(
                                    IconButton::new(
                                        "search-stop",
                                        concept(Concept::Stop),
                                        t!("doc.search.stop"),
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                                )
                                .child(Icon::new(IconName::LoaderCircle).small().text_color(muted))
                                .child(
                                    typography(
                                        Label::new(t!("doc.search.running")),
                                        TypographyRole::Caption,
                                        size,
                                        cx,
                                    )
                                    .text_color(muted),
                                )
                            }),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .gap(theme.style.space.field_label_gap)
                            .child(
                                typography(div(), TypographyRole::FieldLabel, size, cx)
                                    .text_color(theme.colors.text.primary)
                                    .child(t!("doc.search.replace_label").into_owned()),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .gap(gap)
                                    .items_center()
                                    .flex_wrap()
                                    .child(
                                        InputField::new(&self.replacement)
                                            .with_size(size)
                                            .disabled(replacing)
                                            .flex_1()
                                            .min_w_32(),
                                    )
                                    .child(
                                        action_button_sized(
                                            "search-replace",
                                            !self.replacing && self.results.has_selected(),
                                            size,
                                            cx,
                                        )
                                        .label(if self.replacing {
                                            t!("doc.search.replacing")
                                        } else {
                                            t!(
                                                "doc.search.confirm_replace",
                                                matches =
                                                    localize_count("doc.search.match_count", match_count),
                                                files = localize_count("doc.search.file_count", file_count)
                                            )
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| this.replace(cx))),
                                    ),
                            ),
                    )
                    .when_some(self.notice.as_ref(), |view, notice| {
                        view.child(typography(
                            Label::new(notice.clone()),
                            TypographyRole::Caption,
                            size,
                            cx,
                        ))
                    })
                    .when_some(self.report.as_ref(), |view, report| {
                        view.child(
                            typography(
                                Label::new(t!(
                                    "doc.search.summary",
                                    matches =
                                        localize_count("doc.search.result_count", report.total_matches()),
                                    files = localize_count("doc.search.file_count", report.files().len())
                                )),
                                TypographyRole::Caption,
                                size,
                                cx,
                            )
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
                                    .gap(gap)
                                    .child(
                                        Icon::new(concept(Concept::Search))
                                            .large()
                                            .text_color(muted),
                                    )
                                    .child(
                                        typography(
                                            Label::new(empty_message),
                                            TypographyRole::Control,
                                            size,
                                            cx,
                                        )
                                        .text_color(muted),
                                    )
                            })
                            .when(!rows.is_empty(), |state| {
                                state.child(
                                    div()
                                        .relative()
                                        .flex_1()
                                        .min_w_0()
                                        .min_h_0()
                                        .w_full()
                                        .child(
                                            uniform_list(
                                                "project-search-results",
                                                rows.len(),
                                                move |range, _, cx| {
                                                    range
                                                        .filter_map(|index| {
                                                            rows.get(index).map(|row| {
                                                                result_row(
                                                                    row,
                                                                    panel.clone(),
                                                                    replacing,
                                                                    cx,
                                                                )
                                                            })
                                                        })
                                                        .collect::<Vec<AnyElement>>()
                                                },
                                            )
                                            .track_scroll(&scroll)
                                            .size_full(),
                                        )
                                        .child(Scrollbar::vertical(&scroll)),
                                )
                            }),
                    )
            )
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::Arc;

    use super::{
        SearchEscape, SearchFileSummary, SearchMatchSummary, SearchResultsState, SearchRow,
        flatten_search_rows, search_escape,
    };

    fn summary(file_index: usize, path: &str, lines: &[(usize, usize)]) -> SearchFileSummary {
        SearchFileSummary {
            file_index,
            path: path.to_owned(),
            exceeded_cap: false,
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
    fn panel_exposes_close_and_labeled_replace_field() {
        let source = include_str!("search.rs");
        assert!(source.contains("CloseSearch"));
        assert!(source.contains("\"search-close\""));
        assert!(source.contains("doc.search.replace_label"));
        assert!(source.contains("doc.search.close"));
        assert!(source.contains("capture_action"));
        assert!(source.contains("capture_key_down"));
        assert!(source.contains("KeyDownEvent"));
    }

    #[test]
    fn flatten_puts_each_match_under_its_file_header() {
        let files = vec![
            summary(0, "notes.md", &[(2, 5), (9, 1)]),
            summary(1, "scene.canvas.json", &[(1, 1)]),
        ];

        let rows = flatten_search_rows(&files);

        let expected = vec![
            SearchRow::File {
                file_index: 0,
                path: "notes.md".to_owned(),
                match_count: 2,
                exceeded_cap: false,
            },
            SearchRow::Match {
                file_index: 0,
                path: "notes.md".to_owned(),
                line: 2,
                column: 5,
                before: "before ".to_owned(),
                matched: "needle".to_owned(),
                after: " after".to_owned(),
            },
            SearchRow::Match {
                file_index: 0,
                path: "notes.md".to_owned(),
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
                exceeded_cap: false,
            },
            SearchRow::Match {
                file_index: 1,
                path: "scene.canvas.json".to_owned(),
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
    fn replacement_counts_only_checked_files_with_complete_results() {
        let mut capped = summary(1, "large.md", &[(1, 1)]);
        capped.exceeded_cap = true;
        let files = [
            summary(0, "notes.md", &[(2, 5), (9, 1)]),
            capped,
            summary(2, "unchecked.md", &[(1, 1)]),
        ];
        let mut state = SearchResultsState::from_summaries(&files);
        assert_eq!(state.selected_counts(), (2, 3));
        assert!(state.toggle_file(2, false, false));
        assert!(!state.toggle_file(1, true, false));
        assert_eq!(state.selected_counts(), (1, 2));
        assert_eq!(
            state.selected_paths(),
            &BTreeSet::from(["notes.md".to_owned()])
        );
    }

    #[test]
    fn toggling_file_checkbox_does_not_rebuild_rows_and_preserves_replacement_set() {
        let mut capped = summary(2, "capped.md", &[(4, 1)]);
        capped.exceeded_cap = true;
        let files = vec![
            summary(0, "alpha.md", &[(1, 1), (2, 2)]),
            summary(1, "beta.md", &[(3, 4), (5, 6), (7, 8)]),
            capped,
        ];
        let mut state = SearchResultsState::from_summaries(&files);
        let rows_before = state.rows();
        assert_eq!(state.selected_counts(), (2, 5));

        assert!(state.toggle_file(0, false, false));
        assert!(Arc::ptr_eq(&rows_before, &state.rows()));
        assert_eq!(state.selected_counts(), (1, 3));
        assert!(!state.is_file_selected("alpha.md", false));
        assert!(state.is_file_selected("beta.md", false));
        assert_eq!(
            state.selected_paths(),
            &BTreeSet::from(["beta.md".to_owned()])
        );

        assert!(!state.toggle_file(1, false, true));
        assert!(Arc::ptr_eq(&rows_before, &state.rows()));
        assert_eq!(state.selected_counts(), (1, 3));

        assert!(state.toggle_file(0, true, false));
        assert!(Arc::ptr_eq(&rows_before, &state.rows()));
        assert_eq!(state.selected_counts(), (2, 5));
        assert_eq!(
            state.selected_paths(),
            &BTreeSet::from(["alpha.md".to_owned(), "beta.md".to_owned()])
        );
    }

    #[test]
    fn flatten_keeps_a_file_without_matches_as_a_single_row() {
        let files = vec![summary(3, "empty.md", &[])];

        let rows = flatten_search_rows(&files);

        assert_eq!(
            rows,
            vec![SearchRow::File {
                file_index: 3,
                path: "empty.md".to_owned(),
                match_count: 0,
                exceeded_cap: false,
            }]
        );
    }

    #[test]
    fn escape_leaves_ime_composition_alone_then_clears_before_closing() {
        assert_eq!(search_escape(true, ""), SearchEscape::Ignore);
        assert_eq!(search_escape(true, "lin"), SearchEscape::Ignore);
        assert_eq!(search_escape(false, ""), SearchEscape::Close);
        assert_eq!(search_escape(false, "linxiao"), SearchEscape::Clear);
    }
}
