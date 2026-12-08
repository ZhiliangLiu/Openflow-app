use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::empty::{
    Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle,
};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableState};
use gpui_kit::component::{Disableable, Icon, Selectable, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::shell::root::control_size;
use crate::state::{AppState, ErrorCenter};

const PAGE_SIZE: u32 = 200;
const QUERY_DEBOUNCE: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TimeRange {
    FifteenMinutes,
    ThirtyMinutes,
    OneHour,
    TwentyFourHours,
    SevenDays,
}

impl TimeRange {
    const ALL: [TimeRange; 5] = [
        TimeRange::FifteenMinutes,
        TimeRange::ThirtyMinutes,
        TimeRange::OneHour,
        TimeRange::TwentyFourHours,
        TimeRange::SevenDays,
    ];

    fn duration(self) -> Duration {
        match self {
            Self::FifteenMinutes => Duration::from_secs(15 * 60),
            Self::ThirtyMinutes => Duration::from_secs(30 * 60),
            Self::OneHour => Duration::from_secs(60 * 60),
            Self::TwentyFourHours => Duration::from_secs(24 * 60 * 60),
            Self::SevenDays => Duration::from_secs(7 * 24 * 60 * 60),
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::FifteenMinutes => "logs.range.15m",
            Self::ThirtyMinutes => "logs.range.30m",
            Self::OneHour => "logs.range.1h",
            Self::TwentyFourHours => "logs.range.24h",
            Self::SevenDays => "logs.range.7d",
        }
    }

    fn start_time(self, now: SystemTime) -> SystemTime {
        now.checked_sub(self.duration())
            .unwrap_or(SystemTime::UNIX_EPOCH)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LevelFilter {
    All,
    Error,
    Warn,
    Info,
    Debug,
}

impl LevelFilter {
    const ALL: [LevelFilter; 5] = [
        LevelFilter::All,
        LevelFilter::Error,
        LevelFilter::Warn,
        LevelFilter::Info,
        LevelFilter::Debug,
    ];

    fn level(self) -> logging::Level {
        match self {
            Self::All => logging::Level::TRACE,
            Self::Error => logging::Level::ERROR,
            Self::Warn => logging::Level::WARN,
            Self::Info => logging::Level::INFO,
            Self::Debug => logging::Level::DEBUG,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::All => "logs.level.all",
            Self::Error => "logs.level.error",
            Self::Warn => "logs.level.warn",
            Self::Info => "logs.level.info",
            Self::Debug => "logs.level.debug",
        }
    }
}

fn level_key(level: logging::Level) -> &'static str {
    if level == logging::Level::ERROR {
        "logs.level.error"
    } else if level == logging::Level::WARN {
        "logs.level.warn"
    } else if level == logging::Level::INFO {
        "logs.level.info"
    } else if level == logging::Level::DEBUG {
        "logs.level.debug"
    } else {
        "logs.level.trace"
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExportScope {
    AllRecords,
    CurrentRun,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LogRow {
    Record(usize),
    Field { record: usize, field: usize },
}

struct LogsDelegate {
    records: Vec<logging::LogRecord>,
    rows: Vec<LogRow>,
    expanded: Option<i64>,
    next_cursor: Option<i64>,
    loading_more: bool,
    handle: Option<logging::LogHandle>,
    query: Option<logging::LogQuery>,
}

impl LogsDelegate {
    fn new(handle: Option<logging::LogHandle>) -> Self {
        Self {
            records: Vec::new(),
            rows: Vec::new(),
            expanded: None,
            next_cursor: None,
            loading_more: false,
            handle,
            query: None,
        }
    }

    fn set_page(
        &mut self,
        records: Vec<logging::LogRecord>,
        next_cursor: Option<i64>,
        query: logging::LogQuery,
    ) {
        self.records = records;
        self.next_cursor = next_cursor;
        self.expanded = None;
        self.loading_more = false;
        self.query = Some(query);
        self.rebuild_rows();
    }

    fn append_page(&mut self, page: logging::LogPage) {
        self.records.extend(page.records().iter().cloned());
        self.next_cursor = page.next_cursor();
        self.loading_more = false;
        self.rebuild_rows();
    }

    fn rebuild_rows(&mut self) {
        self.rows.clear();
        for (index, record) in self.records.iter().enumerate() {
            self.rows.push(LogRow::Record(index));
            let is_expanded = record.id().is_some_and(|id| self.expanded == Some(id));
            if is_expanded {
                for field in 0..record.fields().len() {
                    self.rows.push(LogRow::Field {
                        record: index,
                        field,
                    });
                }
            }
        }
    }

    fn toggle_row(&mut self, row_ix: usize) {
        match self.rows.get(row_ix).copied() {
            Some(LogRow::Record(index)) => {
                let id = self.records.get(index).and_then(logging::LogRecord::id);
                self.expanded = if id.is_some() && id == self.expanded {
                    None
                } else {
                    id
                };
            }
            Some(LogRow::Field { .. }) => self.expanded = None,
            None => return,
        }
        self.rebuild_rows();
    }
}

impl TableDelegate for LogsDelegate {
    fn columns_count(&self, _cx: &App) -> usize {
        4
    }

    fn rows_count(&self, _cx: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col_ix: usize, _cx: &App) -> Column {
        match col_ix {
            0 => Column::new("time", t!("logs.column.time"))
                .width(px(158.0))
                .resizable(false),
            1 => Column::new("level", t!("logs.column.level"))
                .width(px(76.0))
                .resizable(false),
            2 => Column::new("source", t!("logs.column.source"))
                .width(px(220.0))
                .resizable(false),
            _ => Column::new("event", t!("logs.column.event")).width(px(900.0)),
        }
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        match self.rows.get(row_ix).copied() {
            Some(LogRow::Record(index)) => match self.records.get(index) {
                Some(record) => {
                    render_record_cell(record, col_ix, self.expanded == record.id(), cx)
                }
                None => div().into_any_element(),
            },
            Some(LogRow::Field { record, field }) => {
                let pair = self
                    .records
                    .get(record)
                    .and_then(|record| record.fields().get(field));
                match pair {
                    Some((key, value)) => render_field_cell(key, value, col_ix, cx),
                    None => div().into_any_element(),
                }
            }
            None => div().into_any_element(),
        }
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        div()
            .id(("log-row", row_ix))
            .on_click(cx.listener(move |state, _, _, cx| {
                state.delegate_mut().toggle_row(row_ix);
                state.refresh(cx);
                cx.notify();
            }))
    }

    fn cell_label(&self, row_ix: usize, col_ix: usize, _cx: &App) -> Option<SharedString> {
        match self.rows.get(row_ix).copied() {
            Some(LogRow::Record(index)) => {
                let record = self.records.get(index)?;
                let text = match col_ix {
                    0 => format_log_time(record.time()),
                    1 => t!(level_key(record.level())).to_string(),
                    2 => record.target().to_owned(),
                    _ => record.message().to_owned(),
                };
                Some(text.into())
            }
            Some(LogRow::Field { record, field }) => {
                let (key, value) = self.records.get(record)?.fields().get(field)?;
                match col_ix {
                    2 => Some(key.clone().into()),
                    3 => Some(value.clone().into()),
                    _ => None,
                }
            }
            None => None,
        }
    }

    fn has_more(&self, _cx: &App) -> bool {
        self.next_cursor.is_some() && !self.loading_more
    }

    fn load_more(&mut self, _window: &mut Window, cx: &mut Context<TableState<Self>>) {
        if self.loading_more {
            return;
        }
        let (Some(cursor), Some(handle), Some(query)) =
            (self.next_cursor, self.handle.clone(), self.query.clone())
        else {
            return;
        };
        self.loading_more = true;
        let query = query.with_cursor(cursor);
        cx.spawn(async move |table, cx| {
            let result = cx
                .background_spawn(async move { handle.query(query) })
                .await;
            let outcome = table.update(cx, |state, cx| {
                match result {
                    Ok(page) => state.delegate_mut().append_page(page),
                    Err(error) => {
                        logging::warn!(reason = ?error, "log paging failed");
                        state.delegate_mut().loading_more = false;
                        return;
                    }
                }
                state.refresh(cx);
                cx.notify();
            });
            if let Err(error) = outcome {
                logging::warn!(reason = ?error, "logs table update failed");
            }
        })
        .detach();
    }

    fn render_empty(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_1()
            .text_color(cx.theme().muted_foreground)
            .child(Icon::new(IconName::Logs))
            .child(Label::new(t!("logs.empty")).text_sm())
    }
}

fn render_record_cell(
    record: &logging::LogRecord,
    col_ix: usize,
    expanded: bool,
    cx: &Context<TableState<LogsDelegate>>,
) -> AnyElement {
    match col_ix {
        0 => Label::new(format_log_time(record.time()))
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .into_any_element(),
        1 => Label::new(localize_level(record.level()))
            .text_xs()
            .text_color(level_color(record.level(), cx))
            .into_any_element(),
        2 => Label::new(record.target().to_owned())
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .truncate()
            .into_any_element(),
        _ => h_flex()
            .gap_2()
            .items_center()
            .child(Icon::new(if expanded {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            }))
            .child(Label::new(record.message().to_owned()).text_xs().truncate())
            .into_any_element(),
    }
}

fn render_field_cell(
    key: &str,
    value: &str,
    col_ix: usize,
    cx: &Context<TableState<LogsDelegate>>,
) -> AnyElement {
    match col_ix {
        2 => Label::new(key.to_owned())
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .into_any_element(),
        3 => Label::new(value.to_owned())
            .text_xs()
            .truncate()
            .into_any_element(),
        _ => div().into_any_element(),
    }
}

fn level_color(level: logging::Level, cx: &Context<TableState<LogsDelegate>>) -> Hsla {
    if level == logging::Level::ERROR {
        cx.theme().danger
    } else if level == logging::Level::WARN {
        cx.theme().warning
    } else if level == logging::Level::INFO {
        cx.theme().foreground
    } else {
        cx.theme().muted_foreground
    }
}

fn format_log_time(time: SystemTime) -> String {
    chrono::DateTime::<chrono::Local>::from(time)
        .format("%Y-%m-%d %H:%M:%S")
        .to_string()
}

fn localize_level(level: logging::Level) -> String {
    t!(level_key(level)).to_string()
}

fn logging_unavailable() -> app::AppError {
    app::AppError::new(app::ErrorCode::from_static("app.logging_unavailable"))
}

struct ExportForm {
    scope: ExportScope,
    range: TimeRange,
}

impl Render for ExportForm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .gap_3()
            .child(Label::new(t!("logs.export.scope")).text_sm())
            .child(
                h_flex().gap_2().children(
                    [
                        (ExportScope::AllRecords, "logs.export.scope_all"),
                        (ExportScope::CurrentRun, "logs.export.scope_current"),
                    ]
                    .into_iter()
                    .map(|(scope, key)| {
                        Button::new(format!("logs-export-scope-{key}"))
                            .ghost()
                            .with_size(control_size(cx))
                            .label(t!(key))
                            .when(self.scope == scope, |button| button.selected(true))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.scope = scope;
                                cx.notify();
                            }))
                    }),
                ),
            )
            .child(Label::new(t!("logs.export.range")).text_sm())
            .child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .children(TimeRange::ALL.into_iter().map(|range| {
                        Button::new(format!("logs-export-range-{}", range.key()))
                            .ghost()
                            .with_size(control_size(cx))
                            .label(t!(range.key()))
                            .when(self.range == range, |button| button.selected(true))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.range = range;
                                cx.notify();
                            }))
                    })),
            )
            .child(
                Label::new(t!("logs.export.hint"))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            )
    }
}

pub struct LogsDiagnosticsPage {
    app_state: Entity<AppState>,
    search: Entity<InputState>,
    range: TimeRange,
    level: LevelFilter,
    table: Entity<TableState<LogsDelegate>>,
    query_generation: u64,
    debounce: Option<Task<()>>,
    unavailable: bool,
    exporting: bool,
    cancel: Arc<AtomicBool>,
    _subscription: Subscription,
}

impl LogsDiagnosticsPage {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("logs.search.placeholder").into_owned())
        });
        let log_handle = app_state.read(cx).handle().logs().handle().cloned();
        let unavailable = log_handle.is_none();
        let table = cx.new(|cx| TableState::new(LogsDelegate::new(log_handle), window, cx));
        let subscription = cx.subscribe_in(
            &search,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.queue_query(window, cx);
                }
            },
        );
        let mut page = Self {
            app_state,
            search,
            range: TimeRange::OneHour,
            level: LevelFilter::All,
            table: table.clone(),
            query_generation: 0,
            debounce: None,
            unavailable,
            exporting: false,
            cancel: Arc::new(AtomicBool::new(false)),
            _subscription: subscription,
        };
        page.query(cx);
        page
    }

    fn queue_query(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.query_generation = self.query_generation.saturating_add(1);
        let generation = self.query_generation;
        self.debounce = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(QUERY_DEBOUNCE).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    if page.query_generation == generation {
                        page.query(cx);
                    }
                });
            }
        }));
    }

    fn query(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let Some(log_handle) = handle.logs().handle().cloned() else {
            self.unavailable = true;
            cx.notify();
            return;
        };
        let from = self.range.start_time(SystemTime::now());
        let mut query = logging::LogQuery::new()
            .with_from(from)
            .with_min_level(self.level.level())
            .with_newest_first(true)
            .with_limit(PAGE_SIZE);
        let text = self.search.read(cx).value().trim().to_owned();
        if !text.is_empty() {
            query = query.with_text(text);
        }
        let generation = self.query_generation;
        let table = self.table.clone();
        let template = query.clone();
        let background_handle = log_handle.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { background_handle.query(query) })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    if page.query_generation != generation {
                        return;
                    }
                    match result {
                        Ok(result) => {
                            page.unavailable = false;
                            table.update(cx, |state, cx| {
                                state.delegate_mut().set_page(
                                    result.records().to_vec(),
                                    result.next_cursor(),
                                    template.clone(),
                                );
                                state.refresh(cx);
                            });
                        }
                        Err(error) => {
                            logging::warn!(reason = ?error, "log query failed");
                            page.unavailable = true;
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn select_range(&mut self, range: TimeRange, cx: &mut Context<Self>) {
        if self.range == range {
            return;
        }
        self.range = range;
        self.query_generation = self.query_generation.saturating_add(1);
        self.query(cx);
    }

    fn select_level(&mut self, level: LevelFilter, cx: &mut Context<Self>) {
        if self.level == level {
            return;
        }
        self.level = level;
        self.query_generation = self.query_generation.saturating_add(1);
        self.query(cx);
    }

    fn export(&mut self, range: TimeRange, scope: ExportScope, cx: &mut Context<Self>) {
        if self.exporting {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let Some(log_handle) = handle.logs().handle().cloned() else {
            self.unavailable = true;
            ErrorCenter::report("settings.logs", logging_unavailable(), cx);
            cx.notify();
            return;
        };
        let from = range.start_time(SystemTime::now());
        let mut export_range = logging::ExportRange::new().with_from(from);
        if matches!(scope, ExportScope::CurrentRun) {
            export_range = export_range.with_run(log_handle.status().run_id().to_owned());
        }
        let cancel = self.cancel.clone();
        cancel.store(false, Ordering::Relaxed);
        self.exporting = true;
        let reveal_handle = handle.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    log_handle.export_diagnostics(export_range, &|| cancel.load(Ordering::Relaxed))
                })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    page.exporting = false;
                    match result {
                        Ok(report) => {
                            logging::debug!(
                                action = "logs.export",
                                records = report.record_count(),
                                "diagnostics exported"
                            );
                            open_export_done_dialog(&reveal_handle, report, cx);
                        }
                        Err(logging::LogError::ExportCancelled) => {
                            logging::debug!(
                                action = "logs.export",
                                cancelled = true,
                                "diagnostics export cancelled"
                            );
                        }
                        Err(error) => {
                            logging::warn!(reason = ?error, action = "logs.export", "diagnostics export failed");
                            ErrorCenter::report("settings.logs", logging_unavailable(), cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn open_export_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = cx.new(|_| ExportForm {
            scope: ExportScope::AllRecords,
            range: self.range,
        });
        let page = cx.entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let form = form.clone();
            let page = page.clone();
            dialog
                .title(t!("logs.export.title"))
                .child(form.clone())
                .footer(
                    DialogFooter::new()
                        .gap_2()
                        .child(
                            Button::new("logs-export-cancel")
                                .outline()
                                .with_size(control_size(cx))
                                .label(t!("shell.action.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("logs-export-start")
                                .primary()
                                .with_size(control_size(cx))
                                .label(t!("logs.export.start"))
                                .on_click(move |_, window, cx| {
                                    let choice = form.read(cx);
                                    let scope = choice.scope;
                                    let range = choice.range;
                                    window.close_dialog(cx);
                                    page.update(cx, |page, cx| page.export(range, scope, cx));
                                }),
                        ),
                )
        });
    }

    fn render_header(&mut self, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .flex_wrap()
            .gap_2()
            .items_center()
            .children(TimeRange::ALL.into_iter().map(|range| {
                Button::new(format!("logs-range-{}", range.key()))
                    .ghost()
                    .with_size(control_size(cx))
                    .label(t!(range.key()))
                    .when(self.range == range, |button| button.selected(true))
                    .on_click(cx.listener(move |this, _, _, cx| this.select_range(range, cx)))
            }))
            .child(div().flex_1())
            .children(LevelFilter::ALL.into_iter().map(|level| {
                Button::new(format!("logs-level-{}", level.key()))
                    .ghost()
                    .with_size(control_size(cx))
                    .label(t!(level.key()))
                    .when(self.level == level, |button| button.selected(true))
                    .on_click(cx.listener(move |this, _, _, cx| this.select_level(level, cx)))
            }))
            .child(Input::new(&self.search).w(px(220.0)))
            .child(
                Button::new("logs-export")
                    .with_size(control_size(cx))
                    .label(t!("logs.export.button"))
                    .disabled(self.exporting)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.open_export_dialog(window, cx)),
                    ),
            )
            .when(self.exporting, |row| {
                row.child(
                    Button::new("logs-export-cancel-task")
                        .ghost()
                        .with_size(control_size(cx))
                        .label(t!("shell.action.cancel"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel.store(true, Ordering::Relaxed);
                            cx.notify();
                        })),
                )
            })
            .into_any_element()
    }

    fn render_unavailable(&self) -> AnyElement {
        let reason = crate::i18n::localize_error(&logging_unavailable()).message;
        Empty::new()
            .header(
                EmptyHeader::new()
                    .media(
                        EmptyMedia::new()
                            .with_variant(EmptyMediaVariant::Icon)
                            .child(Icon::new(IconName::Logs)),
                    )
                    .title(EmptyTitle::new().child(Label::new(t!("logs.unavailable.title"))))
                    .description(EmptyDescription::new().child(Label::new(reason))),
            )
            .into_any_element()
    }
}

impl Render for LogsDiagnosticsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .gap_3()
            .child(self.render_header(cx))
            .when(self.unavailable, |view| {
                view.child(self.render_unavailable())
            })
            .when(!self.unavailable, |view| {
                view.child(
                    div()
                        .h(rems(26.0))
                        .w_full()
                        .child(DataTable::new(&self.table).stripe(true)),
                )
            })
    }
}

fn open_export_done_dialog(
    handle: &app::AppHandle,
    report: logging::DiagnosticsReport,
    cx: &mut Context<LogsDiagnosticsPage>,
) {
    let Some(window) = cx.active_window() else {
        logging::warn!("diagnostics export dialog needs an active window");
        return;
    };
    let file_name = report
        .files()
        .last()
        .and_then(|path| path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| report.directory().display().to_string());
    let directory = report.directory().to_path_buf();
    let record_count = report.record_count();
    let handle = handle.clone();
    let result = window.update(cx, |_, window, cx| {
        window.open_dialog(cx, move |dialog, _, cx| {
            let handle = handle.clone();
            let directory = directory.clone();
            dialog
                .title(t!("logs.export.done_title"))
                .child(
                    v_flex()
                        .gap_1()
                        .child(Label::new(
                            t!("logs.export.saved", name = file_name.clone()).into_owned(),
                        ))
                        .child(
                            Label::new(t!("logs.export.records", count = record_count))
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        ),
                )
                .footer(
                    DialogFooter::new()
                        .gap_2()
                        .child(
                            Button::new("logs-export-reveal")
                                .outline()
                                .with_size(control_size(cx))
                                .label(t!("logs.export.reveal"))
                                .on_click(move |_, window, cx| {
                                    let handle = handle.clone();
                                    let directory = directory.clone();
                                    cx.spawn(async move |cx| {
                                        if let Err(error) =
                                            handle.reveal_storage_path(directory).await
                                        {
                                            cx.update(|cx| {
                                                ErrorCenter::report("settings.logs", error, cx);
                                            });
                                        }
                                    })
                                    .detach();
                                    window.close_dialog(cx);
                                }),
                        )
                        .child(
                            Button::new("logs-export-done")
                                .primary()
                                .with_size(control_size(cx))
                                .label(t!("logs.export.done"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        ),
                )
        });
    });
    if let Err(error) = result {
        logging::warn!(reason = ?error, "diagnostics export dialog window unavailable");
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{LevelFilter, TimeRange, level_key, localize_level};

    #[test]
    fn time_ranges_map_to_durations() {
        assert_eq!(
            TimeRange::FifteenMinutes.duration(),
            Duration::from_secs(15 * 60)
        );
        assert_eq!(
            TimeRange::ThirtyMinutes.duration(),
            Duration::from_secs(30 * 60)
        );
        assert_eq!(TimeRange::OneHour.duration(), Duration::from_secs(60 * 60));
        assert_eq!(
            TimeRange::TwentyFourHours.duration(),
            Duration::from_secs(24 * 60 * 60)
        );
        assert_eq!(
            TimeRange::SevenDays.duration(),
            Duration::from_secs(7 * 24 * 60 * 60)
        );
        assert!(TimeRange::ALL.contains(&TimeRange::ThirtyMinutes));
    }

    #[test]
    fn levels_map_to_localized_names() {
        crate::i18n::apply_locale(crate::i18n::LocalePreference::En, None);
        assert_eq!(level_key(logging::Level::ERROR), "logs.level.error");
        assert_eq!(localize_level(logging::Level::ERROR), "Error");
        assert_eq!(localize_level(logging::Level::WARN), "Warn");
        assert_eq!(localize_level(logging::Level::INFO), "Info");
        assert_eq!(localize_level(logging::Level::DEBUG), "Debug");
        assert_eq!(localize_level(logging::Level::TRACE), "Trace");

        crate::i18n::apply_locale(crate::i18n::LocalePreference::ZhCn, None);
        assert_eq!(localize_level(logging::Level::ERROR), "错误");
        assert_eq!(localize_level(logging::Level::WARN), "警告");
        assert_eq!(localize_level(logging::Level::INFO), "信息");
    }

    #[test]
    fn level_filters_have_distinct_keys() {
        let keys = LevelFilter::ALL.map(LevelFilter::key);
        let mut unique = keys.to_vec();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), keys.len());
    }
}
