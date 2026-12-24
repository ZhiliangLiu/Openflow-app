use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IndexPath, Sizable as _, Size, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, StyleTokens, TypographyRole};

use crate::design::dialog::AppDialogWindowExt;
use crate::design::icons::{Concept, concept};
use crate::design::{
    ActionState, AppDialog, DialogActions, DialogSize, DialogVariant, EmptyState,
    EmptyStateVariant, Field, FilterChip, IconButton, InlineAlert, MultiStateButton, SearchField,
    SelectField, StatusBadge, StatusBadgeVariant, StatusDot, StatusTone, Surface, SwitchField,
    action_button, link_button, typography,
};
use crate::i18n::localize_count;
use crate::settings::{SettingsChoice, caption, choice_select, is_select_confirm, page_header};
use crate::state::{AppState, ErrorCenter, UiPreferences};

const PAGE_SIZE: u32 = 200;
const QUERY_DEBOUNCE: Duration = Duration::from_millis(200);
const EXPORT_PROGRESS_TICK: Duration = Duration::from_millis(120);
const SUMMARY_SLOW_THRESHOLD_MS: u64 = 1_000;
const SUMMARY_HOTSPOT_PREVIEW: usize = 2;
const DEFAULT_TIME_RANGE: TimeRange = TimeRange::OneHour;
const TIME_COLUMN_FRACTION: f32 = 0.25;
const LEVEL_COLUMN_FRACTION: f32 = 0.15;
const SOURCE_COLUMN_FRACTION: f32 = 0.24;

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
enum RunScopeFilter {
    AllRuns,
    CurrentRun,
}

impl RunScopeFilter {
    const ALL: [RunScopeFilter; 2] = [RunScopeFilter::AllRuns, RunScopeFilter::CurrentRun];

    fn key(self) -> &'static str {
        match self {
            Self::AllRuns => "logs.scope.all",
            Self::CurrentRun => "logs.scope.current",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExportScope {
    AllRecords,
    CurrentRun,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CorrelationKind {
    RunId,
    SessionId,
    TaskId,
    ProjectId,
}

impl CorrelationKind {
    const ALL: [CorrelationKind; 4] = [
        CorrelationKind::RunId,
        CorrelationKind::SessionId,
        CorrelationKind::TaskId,
        CorrelationKind::ProjectId,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::RunId => "logs.detail.run_id",
            Self::SessionId => "logs.detail.session_id",
            Self::TaskId => "logs.detail.task_id",
            Self::ProjectId => "logs.detail.project_id",
        }
    }

    fn element_tag(self) -> &'static str {
        match self {
            Self::RunId => "run",
            Self::SessionId => "session",
            Self::TaskId => "task",
            Self::ProjectId => "project",
        }
    }

    fn value(self, record: &logging::LogRecord) -> Option<&str> {
        match self {
            Self::RunId => (!record.run_id().is_empty()).then_some(record.run_id()),
            Self::SessionId => record.session_id(),
            Self::TaskId => record.task_id(),
            Self::ProjectId => record.project_id(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LogRow {
    Record(usize),
    Message {
        record: usize,
    },
    Correlation {
        record: usize,
        kind: CorrelationKind,
    },
    Span {
        record: usize,
        span: usize,
    },
    Field {
        record: usize,
        field: usize,
    },
}

fn wrapped_tooltip(text: SharedString) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |window: &mut Window, cx: &mut App| -> AnyView {
        let tooltip_text = text.clone();
        Tooltip::element(move |_: &mut Window, cx: &mut App| -> AnyElement {
            let theme = cx.global::<AppTheme>().clone();
            let width = theme.style.layout.popover_width;
            let size = theme.style.default_size;
            let wrapped = crate::design::wrap_text(
                tooltip_text.as_ref(),
                TypographyRole::Body,
                size,
                width,
                cx,
            );
            typography(
                div().max_w(width).whitespace_normal(),
                TypographyRole::Body,
                size,
                cx,
            )
            .text_color(theme.colors.text.primary)
            .child(wrapped)
            .into_any_element()
        })
        .build(window, cx)
    }
}

fn format_span_fields(fields: &[(String, String)]) -> String {
    if fields.is_empty() {
        return "-".to_owned();
    }
    fields
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn log_table_width(style: &StyleTokens) -> Pixels {
    (style.layout.reading_width - style.border.width * 2.).max(Pixels::ZERO)
}

fn log_column_widths(style: &StyleTokens) -> [Pixels; 4] {
    let width = log_table_width(style);
    let time = (width * TIME_COLUMN_FRACTION).floor();
    let level = (width * LEVEL_COLUMN_FRACTION).floor();
    let source = (width * SOURCE_COLUMN_FRACTION).floor();
    let event = (width - time - level - source).max(Pixels::ZERO);
    [time, level, source, event]
}

fn log_detail_indent(style: &StyleTokens) -> Pixels {
    log_column_widths(style)[0]
}

fn log_detail_key_width(style: &StyleTokens) -> Pixels {
    log_column_widths(style)[1]
}

fn log_row_height(style: &StyleTokens, text_scale: f32) -> Pixels {
    let row = style.size_metrics(style.default_size).table_row_height * text_scale;
    let copy_action =
        style.size_metrics(Size::Small).button_height * text_scale + style.focus_ring_width() * 2.;
    row.max(copy_action)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EmptyStateKind {
    NoData,
    Recent,
    Filtered,
    QueryFailed,
}

fn filters_are_active(
    scope: RunScopeFilter,
    range: TimeRange,
    level: LevelFilter,
    search: &str,
) -> bool {
    scope != RunScopeFilter::AllRuns
        || range != DEFAULT_TIME_RANGE
        || level != LevelFilter::All
        || !search.trim().is_empty()
}

fn empty_state_kind(
    has_any_logs: bool,
    filters_active: bool,
    query_failed: bool,
) -> EmptyStateKind {
    if query_failed {
        EmptyStateKind::QueryFailed
    } else if !has_any_logs {
        EmptyStateKind::NoData
    } else if filters_active {
        EmptyStateKind::Filtered
    } else {
        EmptyStateKind::Recent
    }
}

fn can_load_more(next_cursor: Option<i64>, loading_more: bool, page_failed: bool) -> bool {
    next_cursor.is_some() && !loading_more && !page_failed
}

fn total_dropped_count(status: &logging::LogStatus) -> u64 {
    [
        logging::Level::ERROR,
        logging::Level::WARN,
        logging::Level::INFO,
        logging::Level::DEBUG,
        logging::Level::TRACE,
    ]
    .into_iter()
    .map(|level| status.dropped(level))
    .fold(0_u64, u64::saturating_add)
}

struct LogsDelegate {
    records: Vec<logging::LogRecord>,
    rows: Vec<LogRow>,
    expanded: Option<i64>,
    next_cursor: Option<i64>,
    loading_more: bool,
    page_failed: bool,
    query_generation: u64,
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
            page_failed: false,
            query_generation: 0,
            handle,
            query: None,
        }
    }

    fn invalidate_query(&mut self) {
        self.query_generation = self.query_generation.saturating_add(1);
        self.loading_more = false;
        self.page_failed = false;
    }

    fn set_page(
        &mut self,
        records: Vec<logging::LogRecord>,
        next_cursor: Option<i64>,
        query: logging::LogQuery,
    ) {
        self.query_generation = self.query_generation.saturating_add(1);
        self.records = records;
        self.next_cursor = next_cursor;
        self.expanded = None;
        self.loading_more = false;
        self.page_failed = false;
        self.query = Some(query);
        self.rebuild_rows();
    }

    fn append_page(&mut self, page: logging::LogPage) {
        self.records.extend(page.records().iter().cloned());
        self.next_cursor = page.next_cursor();
        self.loading_more = false;
        self.page_failed = false;
        self.rebuild_rows();
    }

    fn rebuild_rows(&mut self) {
        self.rows.clear();
        for (index, record) in self.records.iter().enumerate() {
            self.rows.push(LogRow::Record(index));
            let is_expanded = record.id().is_some_and(|id| self.expanded == Some(id));
            if is_expanded {
                self.rows.push(LogRow::Message { record: index });
                for kind in CorrelationKind::ALL {
                    if kind.value(record).is_some() {
                        self.rows.push(LogRow::Correlation {
                            record: index,
                            kind,
                        });
                    }
                }
                for span in 0..record.spans().len() {
                    self.rows.push(LogRow::Span {
                        record: index,
                        span,
                    });
                }
                for field in 0..record.fields().len() {
                    self.rows.push(LogRow::Field {
                        record: index,
                        field,
                    });
                }
            }
        }
    }

    fn row_element_id(&self, row_ix: usize) -> ElementId {
        let key = match self.rows.get(row_ix) {
            Some(LogRow::Record(index)) => self
                .records
                .get(*index)
                .and_then(logging::LogRecord::id)
                .map(|id| format!("log-row-{id}")),
            Some(LogRow::Message { record }) => self
                .records
                .get(*record)
                .and_then(logging::LogRecord::id)
                .map(|id| format!("log-message-row-{id}")),
            Some(LogRow::Correlation { record, kind }) => self
                .records
                .get(*record)
                .and_then(logging::LogRecord::id)
                .map(|id| format!("log-corr-row-{id}-{}", kind.element_tag())),
            Some(LogRow::Span { record, span }) => self
                .records
                .get(*record)
                .and_then(logging::LogRecord::id)
                .map(|id| format!("log-span-row-{id}-{span}")),
            Some(LogRow::Field { record, field }) => self
                .records
                .get(*record)
                .and_then(logging::LogRecord::id)
                .map(|id| format!("log-field-row-{id}-{field}")),
            None => None,
        };
        ElementId::Name(key.unwrap_or_else(|| format!("log-row-{row_ix}")).into())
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
            Some(
                LogRow::Message { .. }
                | LogRow::Correlation { .. }
                | LogRow::Span { .. }
                | LogRow::Field { .. },
            ) => self.expanded = None,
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

    fn column(&self, col_ix: usize, cx: &App) -> Column {
        let widths = log_column_widths(&cx.global::<AppTheme>().style);
        match col_ix {
            0 => Column::new("time", t!("logs.column.time"))
                .width(widths[0])
                .resizable(false),
            1 => Column::new("level", t!("logs.column.level"))
                .width(widths[1])
                .resizable(false),
            2 => Column::new("source", t!("logs.column.source"))
                .width(widths[2])
                .resizable(false),
            _ => Column::new("event", t!("logs.column.event"))
                .width(widths[3])
                .resizable(false),
        }
    }

    fn render_th(
        &mut self,
        col_ix: usize,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let style = &cx.global::<AppTheme>().style;
        div()
            .w_full()
            .when(col_ix == 0, |header| {
                header.pl(style.size_metrics(style.default_size).icon + style.space.control_gap)
            })
            .child(self.column(col_ix, cx).name)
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
                    let cell_id = ElementId::NamedChild(
                        Arc::new(self.row_element_id(row_ix)),
                        format!("cell-{col_ix}").into(),
                    );
                    render_record_cell(record, col_ix, self.expanded == record.id(), cell_id, cx)
                }
                None => div().into_any_element(),
            },
            Some(
                LogRow::Message { .. }
                | LogRow::Correlation { .. }
                | LogRow::Span { .. }
                | LogRow::Field { .. },
            ) => div().into_any_element(),
            None => div().into_any_element(),
        }
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let theme = cx.global::<AppTheme>().clone();
        let detail_pair = match self.rows.get(row_ix).copied() {
            Some(LogRow::Message { record }) => self.records.get(record).map(|record| {
                (
                    t!("logs.column.event").to_string(),
                    record.message().to_owned(),
                    t!("logs.action.copy_event").to_string(),
                )
            }),
            Some(LogRow::Correlation { record, kind }) => {
                self.records.get(record).and_then(|record| {
                    kind.value(record).map(|value| {
                        let key = t!(kind.key()).to_string();
                        let copy_label =
                            t!("logs.action.copy_named", name = key.clone()).to_string();
                        (key, value.to_owned(), copy_label)
                    })
                })
            }
            Some(LogRow::Span { record, span }) => self
                .records
                .get(record)
                .and_then(|record| record.spans().get(span))
                .map(|span| {
                    let key = format!("span.{}", span.name());
                    let copy_label = t!("logs.action.copy_named", name = key.clone()).to_string();
                    (key, format_span_fields(span.fields()), copy_label)
                }),
            Some(LogRow::Field { record, field }) => self
                .records
                .get(record)
                .and_then(|record| record.fields().get(field))
                .map(|(key, value)| {
                    let copy_label = t!("logs.action.copy_named", name = key.clone()).to_string();
                    (key.clone(), value.clone(), copy_label)
                }),
            Some(LogRow::Record(_)) | None => None,
        };
        let row_id = Arc::new(self.row_element_id(row_ix));
        let field_detail = detail_pair.map(|(key, value, copy_label)| {
            let key_tooltip = wrapped_tooltip(SharedString::from(key.clone()));
            let value_tooltip = wrapped_tooltip(SharedString::from(value.clone()));
            let copy_value = value.clone();
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap(theme.style.space.control_gap)
                .child(
                    caption(key, cx)
                        .id(ElementId::NamedChild(row_id.clone(), "key".into()))
                        .w(log_detail_key_width(&theme.style))
                        .flex_shrink_0()
                        .truncate()
                        .text_color(theme.colors.text.muted)
                        .tooltip(key_tooltip),
                )
                .child(
                    div()
                        .id(ElementId::NamedChild(row_id.clone(), "value".into()))
                        .flex_1()
                        .min_w_0()
                        .tooltip(value_tooltip)
                        .child(
                            typography(
                                div().truncate(),
                                TypographyRole::Caption,
                                theme.style.default_size,
                                cx,
                            )
                            .text_color(theme.colors.text.primary)
                            .child(value),
                        ),
                )
                .child(
                    div().flex_shrink_0().child(
                        IconButton::new(
                            ElementId::NamedChild(row_id.clone(), "copy".into()),
                            concept(Concept::Copy),
                            copy_label,
                        )
                        .with_size(Size::Small)
                        .confirming(concept(Concept::Copied))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            cx.write_to_clipboard(ClipboardItem::new_string(copy_value.clone()));
                        }),
                    ),
                )
                .into_any_element()
        });
        div()
            .id((*row_id).clone())
            .when_some(field_detail, |row, detail| {
                row.relative().bg(theme.colors.surface.sunken).child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right_0()
                        .left(log_detail_indent(&theme.style))
                        .flex()
                        .items_center()
                        .border_l(theme.style.border.width * 2.)
                        .border_color(theme.colors.border.default)
                        .pl(theme.style.space.panel_padding)
                        .pr(theme.style.space.panel_padding)
                        .child(detail),
                )
            })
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
            Some(LogRow::Message { record }) => {
                let record = self.records.get(record)?;
                match col_ix {
                    2 => Some(t!("logs.column.event").to_string().into()),
                    3 => Some(record.message().to_owned().into()),
                    _ => None,
                }
            }
            Some(LogRow::Correlation { record, kind }) => {
                let record = self.records.get(record)?;
                let value = kind.value(record)?;
                match col_ix {
                    2 => Some(t!(kind.key()).to_string().into()),
                    3 => Some(value.to_owned().into()),
                    _ => None,
                }
            }
            Some(LogRow::Span { record, span }) => {
                let span = self.records.get(record)?.spans().get(span)?;
                match col_ix {
                    2 => Some(format!("span.{}", span.name()).into()),
                    3 => Some(format_span_fields(span.fields()).into()),
                    _ => None,
                }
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
        can_load_more(self.next_cursor, self.loading_more, self.page_failed)
    }

    fn load_more(&mut self, _window: &mut Window, cx: &mut Context<TableState<Self>>) {
        if self.loading_more || self.page_failed {
            return;
        }
        let (Some(cursor), Some(handle), Some(query)) =
            (self.next_cursor, self.handle.clone(), self.query.clone())
        else {
            return;
        };
        self.loading_more = true;
        let generation = self.query_generation;
        let query = query.with_cursor(cursor);
        cx.spawn(async move |table, cx| {
            let result = cx
                .background_spawn(async move { handle.query(query) })
                .await;
            let outcome = table.update(cx, |state, cx| {
                if state.delegate_mut().query_generation != generation {
                    return;
                }
                match result {
                    Ok(page) => state.delegate_mut().append_page(page),
                    Err(_) => {
                        logging::warn!(action = "logs.page", "ui.logs_page_failed");
                        state.delegate_mut().loading_more = false;
                        state.delegate_mut().page_failed = true;
                        cx.notify();
                        return;
                    }
                }
                state.refresh(cx);
                cx.notify();
            });
            if outcome.is_err() {
                logging::warn!(action = "logs.page", "ui.logs_table_update_failed");
            }
        })
        .detach();
    }

    fn render_empty(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        EmptyState::new(
            "logs-table-empty",
            Icon::new(concept(Concept::Logs)),
            t!("logs.empty"),
        )
        .variant(EmptyStateVariant::Compact)
    }

    fn render_last_empty_col(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div().flex_shrink_0()
    }
}

fn render_record_cell(
    record: &logging::LogRecord,
    col_ix: usize,
    expanded: bool,
    cell_id: ElementId,
    cx: &Context<TableState<LogsDelegate>>,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    match col_ix {
        0 => {
            let metrics = theme.style.size_metrics(size);
            let timestamp = format_log_time(record.time());
            let tooltip_time = SharedString::from(timestamp.clone());
            h_flex()
                .id(cell_id)
                .gap(theme.style.space.control_gap)
                .items_center()
                .tooltip(wrapped_tooltip(tooltip_time))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(metrics.icon)
                        .flex_shrink_0()
                        .when_some(record.id(), |slot, _| {
                            slot.child(
                                Icon::new(if expanded {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                })
                                .with_size(Size::Small),
                            )
                        }),
                )
                .child(
                    typography(div(), TypographyRole::Metadata, size, cx)
                        .text_color(theme.colors.text.secondary)
                        .child(timestamp),
                )
                .into_any_element()
        }
        1 => level_badge(record.level()).into_any_element(),
        2 => {
            let target = record.target().to_owned();
            let tooltip_target = SharedString::from(target.clone());
            caption(target, cx)
                .id(cell_id)
                .text_color(theme.colors.text.secondary)
                .truncate()
                .tooltip(wrapped_tooltip(tooltip_target))
                .into_any_element()
        }
        _ => {
            let message = record.message().to_owned();
            let tooltip_message = SharedString::from(message.clone());
            typography(
                div().truncate(),
                TypographyRole::Caption,
                theme.style.default_size,
                cx,
            )
            .id(cell_id)
            .text_color(theme.colors.text.primary)
            .child(message)
            .tooltip(wrapped_tooltip(tooltip_message))
            .into_any_element()
        }
    }
}

fn level_tone(level: logging::Level) -> StatusTone {
    if level == logging::Level::ERROR {
        StatusTone::Danger
    } else if level == logging::Level::WARN {
        StatusTone::Warning
    } else if level == logging::Level::INFO {
        StatusTone::Info
    } else {
        StatusTone::Neutral
    }
}

fn level_badge(level: logging::Level) -> StatusBadge {
    StatusBadge::new(level_tone(level), localize_level(level)).variant(StatusBadgeVariant::Soft)
}

fn format_log_time(time: SystemTime) -> String {
    crate::snapshot::snapshot_log_time(time)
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
    scope_select: Entity<SelectState<Vec<SettingsChoice<ExportScope>>>>,
    range_select: Entity<SelectState<Vec<SettingsChoice<TimeRange>>>>,
    _subscriptions: Vec<Subscription>,
}

impl ExportForm {
    fn new(range: TimeRange, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let scope_select = choice_select(
            vec![
                SettingsChoice::new(t!("logs.export.scope_all"), ExportScope::AllRecords),
                SettingsChoice::new(t!("logs.export.scope_current"), ExportScope::CurrentRun),
            ],
            Some(0),
            window,
            cx,
        );
        let ranges = TimeRange::ALL
            .into_iter()
            .map(|range| SettingsChoice::new(t!(range.key()), range))
            .collect::<Vec<_>>();
        let selected = TimeRange::ALL
            .iter()
            .position(|candidate| *candidate == range)
            .unwrap_or(2);
        let range_select = choice_select(ranges, Some(selected), window, cx);
        let scope_subscription = cx.subscribe(
            &scope_select,
            |this, _, event: &SelectEvent<Vec<SettingsChoice<ExportScope>>>, cx| {
                if let Some(scope) = is_select_confirm(event) {
                    this.scope = *scope;
                    cx.notify();
                }
            },
        );
        let range_subscription = cx.subscribe(
            &range_select,
            |this, _, event: &SelectEvent<Vec<SettingsChoice<TimeRange>>>, cx| {
                if let Some(range) = is_select_confirm(event) {
                    this.range = *range;
                    cx.notify();
                }
            },
        );
        Self {
            scope: ExportScope::AllRecords,
            range,
            scope_select,
            range_select,
            _subscriptions: vec![scope_subscription, range_subscription],
        }
    }
}

impl Render for ExportForm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let style = &theme.style;
        v_flex()
            .w_full()
            .min_w_0()
            .gap(style.space.field_gap)
            .child(
                Field::new(t!("logs.export.scope"))
                    .child(SelectField::new(&self.scope_select).w_full()),
            )
            .child(
                Field::new(t!("logs.export.range"))
                    .child(SelectField::new(&self.range_select).w_full()),
            )
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(style.space.control_gap)
                    .child(caption(t!("logs.export.hint"), cx))
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_start()
                            .gap(style.space.control_gap)
                            .child(
                                Icon::new(concept(Concept::PermissionAuto))
                                    .with_size(Size::Small)
                                    .flex_shrink_0()
                                    .text_color(theme.colors.text.muted),
                            )
                            .child(
                                typography(
                                    div().flex_1().min_w_0().whitespace_normal(),
                                    TypographyRole::Caption,
                                    style.default_size,
                                    cx,
                                )
                                .text_color(theme.colors.text.secondary)
                                .child(t!("logs.export.redaction")),
                            ),
                    ),
            )
    }
}

pub struct LogsDiagnosticsPage {
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    search: Entity<InputState>,
    scope: RunScopeFilter,
    range: TimeRange,
    level: LevelFilter,
    detailed: bool,
    scope_select: Entity<SelectState<Vec<SettingsChoice<RunScopeFilter>>>>,
    range_select: Entity<SelectState<Vec<SettingsChoice<TimeRange>>>>,
    level_select: Entity<SelectState<Vec<SettingsChoice<LevelFilter>>>>,
    table: Entity<TableState<LogsDelegate>>,
    summary: Option<logging::LogSummary>,
    status: Option<logging::LogStatus>,
    has_any_logs: bool,
    summary_expanded: bool,
    query_generation: u64,
    debounce: Option<Task<()>>,
    unavailable: bool,
    query_failed: bool,
    page_failed: bool,
    exporting: bool,
    export_generation: u64,
    export_ticker: Option<Task<()>>,
    export_state: ActionState,
    cancel: Arc<AtomicBool>,
    window_handle: AnyWindowHandle,
    _subscriptions: Vec<Subscription>,
}

impl LogsDiagnosticsPage {
    pub fn new(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("logs.search.placeholder").into_owned())
        });
        let log_handle = app_state.read(cx).handle().logs().handle().cloned();
        let unavailable = log_handle.is_none();
        let detailed = prefs.read(cx).canvas_perf_detailed();
        let table = cx.new(|cx| TableState::new(LogsDelegate::new(log_handle), window, cx));
        let scope = RunScopeFilter::AllRuns;
        let range = DEFAULT_TIME_RANGE;
        let level = LevelFilter::All;
        let scopes = RunScopeFilter::ALL
            .into_iter()
            .map(|scope| SettingsChoice::new(t!(scope.key()), scope))
            .collect::<Vec<_>>();
        let scope_select = choice_select(scopes, Some(0), window, cx);
        let ranges = TimeRange::ALL
            .into_iter()
            .map(|range| SettingsChoice::new(t!(range.key()), range))
            .collect::<Vec<_>>();
        let range_index = TimeRange::ALL
            .iter()
            .position(|candidate| *candidate == DEFAULT_TIME_RANGE)
            .unwrap_or(2);
        let range_select = choice_select(ranges, Some(range_index), window, cx);
        let levels = LevelFilter::ALL
            .into_iter()
            .map(|level| SettingsChoice::new(t!(level.key()), level))
            .collect::<Vec<_>>();
        let level_select = choice_select(levels, Some(0), window, cx);
        let mut subscriptions = vec![cx.subscribe_in(
            &search,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.queue_query(window, cx);
                }
            },
        )];
        subscriptions.push(cx.subscribe(
            &scope_select,
            |this, _, event: &SelectEvent<Vec<SettingsChoice<RunScopeFilter>>>, cx| {
                if let Some(scope) = is_select_confirm(event) {
                    this.select_scope(*scope, cx);
                }
            },
        ));
        subscriptions.push(cx.subscribe(
            &range_select,
            |this, _, event: &SelectEvent<Vec<SettingsChoice<TimeRange>>>, cx| {
                if let Some(range) = is_select_confirm(event) {
                    this.select_range(*range, cx);
                }
            },
        ));
        subscriptions.push(cx.subscribe(
            &level_select,
            |this, _, event: &SelectEvent<Vec<SettingsChoice<LevelFilter>>>, cx| {
                if let Some(level) = is_select_confirm(event) {
                    this.select_level(*level, cx);
                }
            },
        ));
        subscriptions.push(cx.observe(&prefs, |this, prefs, cx| {
            let detailed = prefs.read(cx).canvas_perf_detailed();
            if this.detailed != detailed {
                this.detailed = detailed;
                cx.notify();
            }
        }));
        subscriptions.push(cx.observe(&table, |this, table, cx| {
            let failed = table.read(cx).delegate().page_failed;
            if this.page_failed != failed {
                this.page_failed = failed;
                cx.notify();
            }
        }));
        let mut page = Self {
            app_state,
            prefs,
            search,
            scope,
            range,
            level,
            detailed,
            scope_select,
            range_select,
            level_select,
            table: table.clone(),
            summary: None,
            status: None,
            has_any_logs: true,
            summary_expanded: false,
            query_generation: 0,
            debounce: None,
            unavailable,
            query_failed: false,
            page_failed: false,
            exporting: false,
            export_generation: 0,
            export_ticker: None,
            export_state: ActionState::Idle,
            cancel: Arc::new(AtomicBool::new(false)),
            window_handle: window.window_handle(),
            _subscriptions: subscriptions,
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
                        cx.notify();
                    }
                });
            }
        }));
    }

    fn query(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let Some(log_handle) = handle.logs().handle().cloned() else {
            self.unavailable = true;
            self.query_failed = false;
            self.page_failed = false;
            self.summary = None;
            self.status = None;
            self.table
                .update(cx, |state, _| state.delegate_mut().invalidate_query());
            cx.notify();
            return;
        };
        let from = self.range.start_time(SystemTime::now());
        let status = log_handle.status();
        let mut query = logging::LogQuery::new()
            .with_from(from)
            .with_min_level(self.level.level())
            .with_newest_first(true)
            .with_limit(PAGE_SIZE);
        let mut summary_query = logging::LogQuery::new()
            .with_from(from)
            .with_min_level(logging::Level::TRACE);
        if matches!(self.scope, RunScopeFilter::CurrentRun) {
            let run_id = status.run_id().to_owned();
            query = query.with_run_id(run_id.clone());
            summary_query = summary_query.with_run_id(run_id);
        }
        let text = self.search.read(cx).value().trim().to_owned();
        if !text.is_empty() {
            query = query.with_text(text.clone());
            summary_query = summary_query.with_text(text);
        }
        self.table
            .update(cx, |state, _| state.delegate_mut().invalidate_query());
        self.page_failed = false;
        let generation = self.query_generation;
        let table = self.table.clone();
        let template = query.clone();
        let background_handle = log_handle.clone();
        cx.spawn(async move |this, cx| {
            let (result, summary_result, live_status, has_any_logs) = cx
                .background_spawn(async move {
                    let page = background_handle.query(query);
                    let has_any_logs = match &page {
                        Ok(result) if result.records().is_empty() => background_handle
                            .query(logging::LogQuery::new().with_limit(1))
                            .map(|probe| !probe.records().is_empty())
                            .unwrap_or(true),
                        _ => true,
                    };
                    let summary =
                        background_handle.summary(summary_query, SUMMARY_SLOW_THRESHOLD_MS);
                    let status = background_handle.status();
                    (page, summary, status, has_any_logs)
                })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    if page.query_generation != generation {
                        return;
                    }
                    page.status = Some(live_status);
                    match result {
                        Ok(result) => {
                            page.unavailable = false;
                            page.query_failed = false;
                            page.has_any_logs = has_any_logs;
                            page.summary = match summary_result {
                                Ok(summary) => Some(summary),
                                Err(error) => {
                                    logging::warn!(
                                        reason = ?error,
                                        action = "logs.summary",
                                        "ui.logs_summary_failed"
                                    );
                                    None
                                }
                            };
                            table.update(cx, |state, cx| {
                                state.delegate_mut().set_page(
                                    result.records().to_vec(),
                                    result.next_cursor(),
                                    template.clone(),
                                );
                                state.refresh(cx);
                            });
                        }
                        Err(_) => {
                            logging::warn!(action = "logs.query", "ui.logs_query_failed");
                            page.unavailable = false;
                            page.query_failed = true;
                            page.summary = None;
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.debounce = None;
        self.query_generation = self.query_generation.saturating_add(1);
        self.query(cx);
        cx.notify();
    }

    fn retry_older_records(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let started = self.table.update(cx, |state, cx| {
            let delegate = state.delegate_mut();
            if !delegate.page_failed
                || delegate.loading_more
                || delegate.next_cursor.is_none()
                || delegate.handle.is_none()
                || delegate.query.is_none()
            {
                return false;
            }
            delegate.page_failed = false;
            delegate.load_more(window, cx);
            true
        });
        if started {
            self.page_failed = false;
            cx.notify();
        }
    }

    fn select_scope(&mut self, scope: RunScopeFilter, cx: &mut Context<Self>) {
        if self.scope == scope {
            return;
        }
        self.scope = scope;
        self.refresh(cx);
    }

    fn select_range(&mut self, range: TimeRange, cx: &mut Context<Self>) {
        if self.range == range {
            return;
        }
        self.range = range;
        self.refresh(cx);
    }

    fn select_level(&mut self, level: LevelFilter, cx: &mut Context<Self>) {
        if self.level == level {
            return;
        }
        self.level = level;
        self.refresh(cx);
    }

    fn apply_level_filter(
        &mut self,
        level: LevelFilter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = if self.level == level {
            LevelFilter::All
        } else {
            level
        };
        if let Some(index) = LevelFilter::ALL
            .iter()
            .position(|candidate| *candidate == next)
        {
            self.level_select.update(cx, |select, cx| {
                select.set_selected_index(Some(IndexPath::default().row(index)), window, cx);
            });
        }
        self.select_level(next, cx);
    }

    fn apply_search_filter(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let next = if self.search.read(cx).value().trim() == text {
            String::new()
        } else {
            text
        };
        self.debounce = None;
        self.search.update(cx, |input, cx| {
            input.set_value(next, window, cx);
        });
        self.debounce = None;
        self.refresh(cx);
    }

    fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.scope = RunScopeFilter::AllRuns;
        self.range = DEFAULT_TIME_RANGE;
        self.level = LevelFilter::All;
        self.scope_select.update(cx, |select, cx| {
            select.set_selected_index(Some(IndexPath::default().row(0)), window, cx);
        });
        let range_index = TimeRange::ALL
            .iter()
            .position(|candidate| *candidate == DEFAULT_TIME_RANGE)
            .unwrap_or(2);
        self.range_select.update(cx, |select, cx| {
            select.set_selected_index(Some(IndexPath::default().row(range_index)), window, cx);
        });
        self.level_select.update(cx, |select, cx| {
            select.set_selected_index(Some(IndexPath::default().row(0)), window, cx);
        });
        self.debounce = None;
        self.search.update(cx, |input, cx| {
            input.set_value(String::new(), window, cx);
        });
        self.debounce = None;
        self.refresh(cx);
    }

    fn widen_time_range(&mut self, range: TimeRange, window: &mut Window, cx: &mut Context<Self>) {
        self.range = range;
        if let Some(index) = TimeRange::ALL
            .iter()
            .position(|candidate| *candidate == range)
        {
            self.range_select.update(cx, |select, cx| {
                select.set_selected_index(Some(IndexPath::default().row(index)), window, cx);
            });
        }
        self.refresh(cx);
    }

    fn export(&mut self, range: TimeRange, scope: ExportScope, cx: &mut Context<Self>) {
        if self.exporting {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let logs = handle.logs();
        let Some(log_handle) = logs.handle().cloned() else {
            self.unavailable = true;
            self.export_state = ActionState::Failed;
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
        self.export_generation = self.export_generation.wrapping_add(1);
        let generation = self.export_generation;
        self.export_state = ActionState::Running { progress: Some(0.) };
        cx.notify();
        let progress = Arc::new(AtomicU32::new(0f32.to_bits()));
        let ticker_progress = progress.clone();
        self.export_ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(EXPORT_PROGRESS_TICK).await;
                let Some(this) = this.upgrade() else {
                    break;
                };
                let bits = ticker_progress.load(Ordering::Relaxed);
                let running = this.update(cx, |page, cx| {
                    if !page.exporting || page.export_generation != generation {
                        return false;
                    }
                    page.export_state = ActionState::Running {
                        progress: Some(f32::from_bits(bits)),
                    };
                    cx.notify();
                    true
                });
                if !running {
                    break;
                }
            }
        }));
        let reveal_handle = handle.clone();
        cx.spawn(async move |this, cx| {
            let progress = progress.clone();
            let result = cx
                .background_spawn(async move {
                    logs.export_diagnostics(
                        export_range,
                        &|| cancel.load(Ordering::Relaxed),
                        &|value| progress.store(value.to_bits(), Ordering::Relaxed),
                    )
                })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    if page.export_generation != generation {
                        return;
                    }
                    page.exporting = false;
                    page.export_ticker = None;
                    match result {
                        Ok(report) => {
                            page.export_state = ActionState::Done;
                            logging::debug!(
                                action = "logs.export",
                                records = report.record_count(),
                                "diagnostics exported"
                            );
                            open_export_done_dialog(page.window_handle, &reveal_handle, report, cx);
                        }
                        Err(logging::LogError::ExportCancelled) => {
                            page.export_state = ActionState::Idle;
                            logging::debug!(
                                action = "logs.export",
                                cancelled = true,
                                "diagnostics export cancelled"
                            );
                        }
                        Err(_) => {
                            page.export_state = ActionState::Failed;
                            logging::warn!(action = "logs.export", "ui.logs_export_failed");
                            ErrorCenter::report("settings.logs", logging_unavailable(), cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(crate) fn snapshot_set_first_row_expanded(
        &mut self,
        expanded: bool,
        cx: &mut Context<Self>,
    ) {
        self.table.update(cx, |table, cx| {
            let newest = table
                .delegate()
                .records
                .first()
                .and_then(logging::LogRecord::id);
            table.delegate_mut().expanded = if expanded { newest } else { None };
            table.delegate_mut().rebuild_rows();
            table.refresh(cx);
        });
        cx.notify();
    }

    pub(crate) fn open_export_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = cx.new(|cx| ExportForm::new(self.range, window, cx));
        let page = cx.entity();
        window.open_app_dialog(cx, move |_, _| {
            let form = form.clone();
            let page = page.clone();
            AppDialog::new("logs-export")
                .variant(DialogVariant::Form)
                .size(DialogSize::Medium)
                .title(t!("logs.export.title"))
                .child(form.clone())
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("logs.export.start")),
                )
                .on_confirm(move |_, _, cx| {
                    let choice = form.read(cx);
                    let scope = choice.scope;
                    let range = choice.range;
                    page.update(cx, |page, cx| {
                        page.export(range, scope, cx);
                    });
                    true
                })
        });
    }

    fn render_header(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let style = &theme.style;
        let search_text = self.search.read(cx).value().trim().to_owned();
        let filters_active = filters_are_active(self.scope, self.range, self.level, &search_text);
        let selectors = h_flex()
            .w_full()
            .min_w_0()
            .items_end()
            .gap(style.space.field_gap)
            .child(
                div().flex_1().min_w_0().child(
                    Field::new(t!("logs.filter.scope")).child(
                        SelectField::new(&self.scope_select)
                            .w_full()
                            .accessibility_label(t!("logs.filter.scope").into_owned()),
                    ),
                ),
            )
            .child(
                div().flex_1().min_w_0().child(
                    Field::new(t!("logs.filter.range")).child(
                        SelectField::new(&self.range_select)
                            .w_full()
                            .accessibility_label(t!("logs.filter.range").into_owned()),
                    ),
                ),
            )
            .child(
                div().flex_1().min_w_0().child(
                    Field::new(t!("logs.filter.level")).child(
                        SelectField::new(&self.level_select)
                            .w_full()
                            .accessibility_label(t!("logs.filter.level").into_owned()),
                    ),
                ),
            );
        let search_row = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap(style.space.control_gap)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(SearchField::new(&self.search).clearable(true)),
            )
            .when(filters_active, |row| {
                row.child(
                    link_button("logs-clear-filters", true, cx)
                        .label(t!("logs.empty.clear_filters"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.clear_filters(window, cx);
                        })),
                )
            })
            .child(
                action_button("logs-refresh", true, cx)
                    .label(t!("logs.action.refresh"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.refresh(cx);
                    })),
            );
        v_flex()
            .w_full()
            .min_w_0()
            .gap(style.space.field_gap)
            .child(selectors)
            .child(search_row)
            .into_any_element()
    }

    fn render_summary_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.unavailable {
            return None;
        }
        let summary = self.summary.as_ref()?;
        let theme = cx.global::<AppTheme>().clone();
        let gap = theme.style.space.control_gap;
        let slow_badge = if summary.slow_count() > 0 {
            StatusBadge::new(
                StatusTone::Warning,
                t!(
                    "logs.summary.slow_max",
                    count = summary.slow_count(),
                    max_ms = summary.max_duration_ms().unwrap_or(0)
                ),
            )
        } else {
            StatusBadge::new(StatusTone::Success, t!("logs.summary.slow", count = 0_u64))
        };
        let pipeline_warning = self.status.as_ref().and_then(|status| {
            let dropped = total_dropped_count(status);
            let failures = status.write_failures();
            (dropped > 0 || failures > 0 || status.bridge_degraded() || status.fallback_failed())
                .then(|| {
                    StatusBadge::new(
                        StatusTone::Danger,
                        t!(
                            "logs.summary.pipeline_degraded",
                            dropped = dropped,
                            failures = failures
                        ),
                    )
                })
        });
        let has_hotspots = !summary.top_errors().is_empty() || !summary.top_slow().is_empty();
        let has_more_hotspots = summary.top_errors().len() > SUMMARY_HOTSPOT_PREVIEW
            || summary.top_slow().len() > SUMMARY_HOTSPOT_PREVIEW;
        let hotspot_limit = if self.summary_expanded {
            usize::MAX
        } else {
            SUMMARY_HOTSPOT_PREVIEW
        };
        let expanded = self.summary_expanded;
        let search_text = self.search.read(cx).value().trim().to_owned();
        let error_selected = self.level == LevelFilter::Error;
        let warn_selected = self.level == LevelFilter::Warn;
        let stats = h_flex()
            .min_w_0()
            .flex_wrap()
            .items_center()
            .gap(gap)
            .child(StatusBadge::new(
                StatusTone::Neutral,
                t!("logs.summary.total", count = summary.total_records()),
            ))
            .child(
                FilterChip::new(
                    "logs-summary-errors",
                    localize_count("logs.summary.errors", summary.error_count()),
                )
                .selected(error_selected)
                .leading(StatusDot::new(StatusTone::Danger))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.apply_level_filter(LevelFilter::Error, window, cx);
                })),
            )
            .child(
                FilterChip::new(
                    "logs-summary-warns",
                    localize_count("logs.summary.warns", summary.warn_count()),
                )
                .selected(warn_selected)
                .leading(StatusDot::new(StatusTone::Warning))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.apply_level_filter(LevelFilter::Warn, window, cx);
                })),
            )
            .child(slow_badge)
            .when(summary.sampled(), |row| {
                row.child(caption(t!("logs.summary.sampled"), cx))
            })
            .when(has_more_hotspots, |row| {
                row.child(
                    link_button("logs-summary-more", true, cx)
                        .label(if expanded {
                            t!("logs.summary.show_less").into_owned()
                        } else {
                            t!("logs.summary.show_all").into_owned()
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.summary_expanded = !this.summary_expanded;
                            cx.notify();
                        })),
                )
            });
        let mut hotspots = v_flex().w_full().min_w_0().gap(gap);
        if !summary.top_errors().is_empty() {
            let mut chips = h_flex()
                .flex_1()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .gap(gap);
            for issue in summary.top_errors().iter().take(hotspot_limit) {
                let key = issue.key().to_owned();
                chips = chips.child(
                    FilterChip::new(
                        SharedString::from(format!("logs-top-err-{}", issue.key())),
                        format!("{} ({})", issue.key(), issue.count()),
                    )
                    .selected(search_text == key)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_search_filter(key.clone(), window, cx);
                    })),
                );
            }
            hotspots = hotspots.child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap(gap)
                    .child(caption(t!("logs.summary.top_errors"), cx).flex_shrink_0())
                    .child(chips),
            );
        }
        if !summary.top_slow().is_empty() {
            let mut chips = h_flex()
                .flex_1()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .gap(gap);
            for op in summary.top_slow().iter().take(hotspot_limit) {
                let message = op.message().to_owned();
                chips = chips.child(
                    FilterChip::new(
                        SharedString::from(format!(
                            "logs-top-slow-{}-{}",
                            op.target(),
                            op.message()
                        )),
                        format!("{} ({}ms)", op.message(), op.max_duration_ms()),
                    )
                    .selected(search_text == message)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_search_filter(message.clone(), window, cx);
                    })),
                );
            }
            hotspots = hotspots.child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap(gap)
                    .child(caption(t!("logs.summary.top_slow"), cx).flex_shrink_0())
                    .child(chips),
            );
        }
        Some(
            Surface::new()
                .w_full()
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .gap(gap)
                        .child(
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap(gap)
                                .child(stats)
                                .when_some(pipeline_warning, |row, warning| row.child(warning)),
                        )
                        .when(has_hotspots, |container| container.child(hotspots)),
                )
                .into_any_element(),
        )
    }

    fn render_empty_state(&self, cx: &mut Context<Self>) -> AnyElement {
        let search_text = self.search.read(cx).value().trim().to_owned();
        let filters_active = filters_are_active(self.scope, self.range, self.level, &search_text);
        let kind = empty_state_kind(self.has_any_logs, filters_active, self.query_failed);
        match kind {
            EmptyStateKind::QueryFailed => EmptyState::new(
                "logs-empty",
                Icon::new(concept(Concept::Logs)),
                t!("logs.error.title"),
            )
            .variant(EmptyStateVariant::Inline)
            .description(t!("logs.error.hint"))
            .action(
                action_button("logs-error-retry", true, cx)
                    .label(t!("shell.action.retry"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.refresh(cx);
                    })),
            )
            .into_any_element(),
            EmptyStateKind::NoData => EmptyState::new(
                "logs-empty",
                Icon::new(concept(Concept::Logs)),
                t!("logs.empty.no_data"),
            )
            .variant(EmptyStateVariant::Inline)
            .description(t!("logs.empty.no_data_hint"))
            .into_any_element(),
            EmptyStateKind::Recent => EmptyState::new(
                "logs-empty",
                Icon::new(concept(Concept::Logs)),
                t!("logs.empty.recent_title"),
            )
            .variant(EmptyStateVariant::Inline)
            .description(t!("logs.empty.recent_hint"))
            .action(
                action_button("logs-empty-widen", true, cx)
                    .label(t!("logs.empty.show_week"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.widen_time_range(TimeRange::SevenDays, window, cx);
                    })),
            )
            .into_any_element(),
            EmptyStateKind::Filtered => {
                let filters = t!(
                    "logs.empty.filters",
                    scope = t!(self.scope.key()),
                    range = t!(self.range.key()),
                    level = t!(self.level.key())
                )
                .into_owned();
                let description = if search_text.is_empty() {
                    filters
                } else {
                    t!(
                        "logs.empty.with_keyword",
                        filters = filters,
                        text = search_text
                    )
                    .into_owned()
                };
                EmptyState::new(
                    "logs-empty",
                    Icon::new(concept(Concept::Logs)),
                    t!("logs.empty"),
                )
                .variant(EmptyStateVariant::Inline)
                .description(description)
                .action(
                    action_button("logs-empty-clear-filters", true, cx)
                        .label(t!("logs.empty.clear_filters"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.clear_filters(window, cx);
                        })),
                )
                .into_any_element()
            }
        }
    }

    fn render_unavailable(&self, _cx: &App) -> AnyElement {
        EmptyState::new(
            "logs-unavailable",
            Icon::new(concept(Concept::Logs)),
            t!("logs.unavailable.title"),
        )
        .variant(EmptyStateVariant::Inline)
        .description(t!("logs.unavailable.hint"))
        .into_any_element()
    }

    fn render_more_error(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let page_failed = self.table.read(cx).delegate().page_failed;
        if !page_failed || self.unavailable || self.query_failed {
            return None;
        }
        Some(
            InlineAlert::new("logs-more-error", t!("logs.error.older_records"))
                .tone(StatusTone::Danger)
                .action(
                    action_button("logs-more-retry", true, cx)
                        .label(t!("shell.action.retry"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.retry_older_records(window, cx);
                        })),
                )
                .into_any_element(),
        )
    }

    fn render_canvas_perf_switch(&self, cx: &mut Context<Self>) -> AnyElement {
        Surface::new()
            .w_full()
            .child(
                SwitchField::new("logs-canvas-perf", self.detailed)
                    .label(t!("logs.canvas_perf.title").into_owned())
                    .description(t!("logs.canvas_perf.hint"))
                    .divider(false)
                    .on_change({
                        let page = cx.weak_entity();
                        move |checked, _, cx| {
                            let Some(page) = page.upgrade() else {
                                return;
                            };
                            page.update(cx, |this, cx| {
                                this.detailed = *checked;
                                this.prefs.update(cx, |prefs, cx| {
                                    prefs.set_canvas_perf_detailed(*checked, cx);
                                });
                                cx.notify();
                            });
                        }
                    }),
            )
            .into_any_element()
    }
}

impl Render for LogsDiagnosticsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let row_height = log_row_height(&theme.style, crate::design::text_scale(cx));
        let export_action = h_flex()
            .gap(theme.style.space.control_gap)
            .items_center()
            .when(self.exporting, |row| {
                row.child(caption(t!("logs.export.in_progress"), cx))
            })
            .when(
                self.export_state == ActionState::Failed && !self.exporting,
                |row| {
                    row.child(
                        caption(t!("logs.export.failed"), cx)
                            .text_color(theme.colors.status.danger),
                    )
                },
            )
            .child(
                MultiStateButton::new("logs-export", self.export_state)
                    .variant(ButtonVariant::Primary)
                    .disabled(self.exporting)
                    .label(ActionState::Idle, t!("logs.export.button"))
                    .label(
                        ActionState::Running { progress: None },
                        t!("logs.export.running"),
                    )
                    .label(ActionState::Done, t!("logs.export.done"))
                    .label(ActionState::Failed, t!("logs.export.retry"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        if !this.exporting {
                            this.open_export_dialog(window, cx);
                        }
                    })),
            )
            .when(self.exporting, |row| {
                row.child(
                    action_button("logs-export-cancel", true, cx)
                        .label(t!("shell.action.cancel"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel.store(true, Ordering::Relaxed);
                            cx.notify();
                        })),
                )
            });
        let row_count = self.table.read(cx).delegate().rows.len();
        let body = if self.unavailable {
            div()
                .w_full()
                .flex_1()
                .min_h_0()
                .p(theme.style.space.panel_padding)
                .child(self.render_unavailable(cx))
                .into_any_element()
        } else if self.query_failed || row_count == 0 {
            div()
                .w_full()
                .flex_1()
                .min_h_0()
                .p(theme.style.space.panel_padding)
                .child(self.render_empty_state(cx))
                .into_any_element()
        } else {
            div()
                .w_full()
                .min_w_0()
                .flex_1()
                .min_h_0()
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if event.is_held
                        || event.keystroke.modifiers.modified()
                        || !matches!(event.keystroke.key.as_str(), "enter" | "space")
                    {
                        return;
                    }
                    if !this.table.read(cx).focus_handle(cx).is_focused(window) {
                        return;
                    }
                    let Some(row_ix) = this.table.read(cx).selected_row() else {
                        return;
                    };
                    this.table.update(cx, |state, cx| {
                        state.delegate_mut().toggle_row(row_ix);
                        state.refresh(cx);
                        cx.notify();
                    });
                    cx.stop_propagation();
                }))
                .child(
                    DataTable::new(&self.table)
                        .with_size(Size::Size(row_height))
                        .bordered(false)
                        .accessibility_label(t!("settings.section.logs")),
                )
                .into_any_element()
        };
        let more_error = self.render_more_error(cx);
        v_flex()
            .w_full()
            .min_w_0()
            .flex_1()
            .min_h_0()
            .gap(theme.style.space.control_gap)
            .child(page_header(
                t!("settings.section.logs"),
                None,
                Some(export_action.into_any_element()),
                cx,
            ))
            .child(self.render_canvas_perf_switch(cx))
            .when_some(self.render_summary_strip(cx), |page, strip| {
                page.child(strip)
            })
            .child(
                Surface::new()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .padding(Pixels::ZERO)
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .flex_1()
                            .min_h_0()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .p(theme.style.space.panel_padding)
                                    .child(self.render_header(cx)),
                            )
                            .when_some(more_error, |card, alert| {
                                card.child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .flex_shrink_0()
                                        .px(theme.style.space.panel_padding)
                                        .pb(theme.style.space.control_gap)
                                        .child(alert),
                                )
                            })
                            .child(body),
                    ),
            )
    }
}

fn open_export_done_dialog(
    window_handle: AnyWindowHandle,
    handle: &app::AppHandle,
    report: logging::DiagnosticsReport,
    cx: &mut Context<LogsDiagnosticsPage>,
) {
    let file_name = report
        .files()
        .last()
        .and_then(|path| path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| report.directory().display().to_string());
    let directory = report.directory().to_path_buf();
    let record_count = report.record_count();
    let handle = handle.clone();
    let result = window_handle.update(cx, |_, window, cx| {
        window.open_app_dialog(cx, move |_, cx| {
            let handle = handle.clone();
            let directory = directory.clone();
            let reveal = action_button("logs-export-reveal", true, cx)
                .label(t!("logs.export.reveal"))
                .on_click(move |_, window, cx| {
                    let handle = handle.clone();
                    let directory = directory.clone();
                    cx.spawn(async move |cx| {
                        if let Err(error) = handle.reveal_storage_path(directory).await {
                            cx.update(|cx| {
                                ErrorCenter::report("settings.logs", error, cx);
                            });
                        }
                    })
                    .detach();
                    window.close_dialog(cx);
                });
            AppDialog::new("logs-export-done")
                .variant(DialogVariant::Form)
                .size(DialogSize::Small)
                .title(t!("logs.export.done_title"))
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .gap(cx.global::<AppTheme>().style.space.field_detail_gap)
                        .child(
                            typography(
                                div(),
                                TypographyRole::Control,
                                cx.global::<AppTheme>().style.default_size,
                                cx,
                            )
                            .child(t!("logs.export.saved", name = file_name.clone())),
                        )
                        .child(caption(
                            localize_count("logs.export.records", record_count),
                            cx,
                        )),
                )
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.close"))
                        .leading(reveal),
                )
        });
    });
    if result.is_err() {
        logging::warn!(action = "logs.export", "ui.logs_export_dialog_unavailable");
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{
        EmptyStateKind, LevelFilter, RunScopeFilter, TimeRange, can_load_more, empty_state_kind,
        filters_are_active, level_key, level_tone, localize_level, log_column_widths,
        log_detail_indent, log_detail_key_width, log_row_height, log_table_width,
    };
    use crate::design::StatusTone;
    use crate::i18n::localize_count;
    use gpui_kit::component::Size;
    use theme::StyleTokens;

    #[test]
    fn levels_map_to_status_tones() {
        assert_eq!(level_tone(logging::Level::ERROR), StatusTone::Danger);
        assert_eq!(level_tone(logging::Level::WARN), StatusTone::Warning);
        assert_eq!(level_tone(logging::Level::INFO), StatusTone::Info);
        assert_eq!(level_tone(logging::Level::DEBUG), StatusTone::Neutral);
        assert_eq!(level_tone(logging::Level::TRACE), StatusTone::Neutral);
    }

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
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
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

    #[test]
    fn run_scope_filters_have_distinct_keys() {
        let keys = super::RunScopeFilter::ALL.map(super::RunScopeFilter::key);
        let mut unique = keys.to_vec();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), keys.len());
    }

    #[test]
    fn log_columns_fill_the_table_width_and_share_detail_geometry() {
        for style in [
            StyleTokens::for_style(theme::StyleTheme::Precision),
            StyleTokens::for_style(theme::StyleTheme::Tactile),
        ] {
            let widths = log_column_widths(&style);
            assert_eq!(
                widths[0] + widths[1] + widths[2] + widths[3],
                log_table_width(&style)
            );
            assert!(widths.iter().all(|width| *width > gpui_kit::Pixels::ZERO));
            assert_eq!(log_detail_indent(&style), widths[0]);
            assert_eq!(log_detail_key_width(&style), widths[1]);
        }
    }

    #[test]
    fn virtualized_row_height_fits_scaled_controls() {
        for style in [
            StyleTokens::for_style(theme::StyleTheme::Precision),
            StyleTokens::for_style(theme::StyleTheme::Tactile),
        ] {
            for scale in [0.85_f32, 1., 1.25] {
                let row = log_row_height(&style, scale);
                let action = style.size_metrics(Size::Small).button_height * scale
                    + style.focus_ring_width() * 2.;
                assert!(row >= style.size_metrics(style.default_size).table_row_height * scale);
                assert!(row >= action);
            }
            assert_eq!(
                log_row_height(&style, 1.),
                style.size_metrics(style.default_size).table_row_height
            );
        }
    }

    #[test]
    fn empty_states_distinguish_no_data_recent_filtered_and_query_failure() {
        assert_eq!(
            empty_state_kind(false, false, false),
            EmptyStateKind::NoData
        );
        assert_eq!(empty_state_kind(false, true, false), EmptyStateKind::NoData);
        assert_eq!(empty_state_kind(true, false, false), EmptyStateKind::Recent);
        assert_eq!(
            empty_state_kind(true, true, false),
            EmptyStateKind::Filtered
        );
        assert_eq!(
            empty_state_kind(false, false, true),
            EmptyStateKind::QueryFailed
        );
        assert_eq!(
            empty_state_kind(true, true, true),
            EmptyStateKind::QueryFailed
        );
        assert!(!filters_are_active(
            RunScopeFilter::AllRuns,
            TimeRange::OneHour,
            LevelFilter::All,
            "  "
        ));
        assert!(filters_are_active(
            RunScopeFilter::CurrentRun,
            TimeRange::OneHour,
            LevelFilter::All,
            ""
        ));
        assert!(filters_are_active(
            RunScopeFilter::AllRuns,
            TimeRange::SevenDays,
            LevelFilter::All,
            ""
        ));
        assert!(filters_are_active(
            RunScopeFilter::AllRuns,
            TimeRange::OneHour,
            LevelFilter::Error,
            ""
        ));
        assert!(filters_are_active(
            RunScopeFilter::AllRuns,
            TimeRange::OneHour,
            LevelFilter::All,
            "canvas.perf"
        ));
    }

    #[test]
    fn load_more_waits_until_failure_is_retried() {
        assert!(!can_load_more(None, false, false));
        assert!(can_load_more(Some(42), false, false));
        assert!(!can_load_more(Some(42), true, false));
        assert!(!can_load_more(Some(42), false, true));
    }

    #[test]
    fn summary_counts_use_singular_forms() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        assert_eq!(localize_count("logs.summary.errors", 1_u64), "1 error");
        assert_eq!(localize_count("logs.summary.errors", 2_u64), "2 errors");
        assert_eq!(localize_count("logs.summary.warns", 1_u64), "1 warning");
        assert_eq!(localize_count("logs.summary.warns", 2_u64), "2 warnings");

        crate::i18n::apply_locale(crate::i18n::LocalePreference::ZhCn, None);
        assert_eq!(localize_count("logs.summary.errors", 1_u64), "1 错误");
        assert_eq!(localize_count("logs.summary.warns", 1_u64), "1 警告");
    }

    #[test]
    fn format_span_fields_formats_empty_and_pairs() {
        assert_eq!(super::format_span_fields(&[]), "-");
        assert_eq!(
            super::format_span_fields(&[
                ("plugin_id".into(), "demo".into()),
                ("operation".into(), "node_action".into()),
            ]),
            "plugin_id=demo, operation=node_action"
        );
    }
}
