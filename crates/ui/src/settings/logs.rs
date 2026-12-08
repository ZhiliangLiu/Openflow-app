use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::{Disableable, Selectable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::state::AppState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TimeRange {
    FifteenMinutes,
    OneHour,
    TwentyFourHours,
    SevenDays,
}

impl TimeRange {
    fn duration(self) -> Duration {
        match self {
            Self::FifteenMinutes => Duration::from_secs(15 * 60),
            Self::OneHour => Duration::from_secs(60 * 60),
            Self::TwentyFourHours => Duration::from_secs(24 * 60 * 60),
            Self::SevenDays => Duration::from_secs(7 * 24 * 60 * 60),
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::FifteenMinutes => "logs.range.15m",
            Self::OneHour => "logs.range.1h",
            Self::TwentyFourHours => "logs.range.24h",
            Self::SevenDays => "logs.range.7d",
        }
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
    fn level(self) -> logging::Level {
        match self {
            Self::All => logging::Level::TRACE,
            Self::Error => logging::Level::ERROR,
            Self::Warn => logging::Level::WARN,
            Self::Info => logging::Level::INFO,
            Self::Debug => logging::Level::DEBUG,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Error => "Error",
            Self::Warn => "Warn",
            Self::Info => "Info",
            Self::Debug => "Debug",
        }
    }
}

pub struct LogsDiagnosticsPage {
    app_state: Entity<AppState>,
    search: Entity<InputState>,
    range: TimeRange,
    level: LevelFilter,
    records: Vec<logging::LogRecord>,
    expanded: Option<i64>,
    query_generation: u64,
    exporting: bool,
    cancel: Arc<AtomicBool>,
    last_export: Option<logging::DiagnosticsReport>,
    error: Option<app::AppError>,
    _subscription: Subscription,
}

impl LogsDiagnosticsPage {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("logs.search.placeholder").into_owned())
        });
        let subscription = cx.subscribe_in(
            &search,
            window,
            |this, _, event: &gpui_kit::component::input::InputEvent, window, cx| {
                if matches!(event, gpui_kit::component::input::InputEvent::Change) {
                    this.queue_query(window, cx);
                }
            },
        );
        let mut page = Self {
            app_state,
            search,
            range: TimeRange::OneHour,
            level: LevelFilter::All,
            records: Vec::new(),
            expanded: None,
            query_generation: 0,
            exporting: false,
            cancel: Arc::new(AtomicBool::new(false)),
            last_export: None,
            error: None,
            _subscription: subscription,
        };
        page.query(cx);
        page
    }

    fn queue_query(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.query_generation = self.query_generation.saturating_add(1);
        let generation = self.query_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    if page.query_generation == generation {
                        page.query(cx);
                    }
                });
            }
        })
        .detach();
    }

    fn query(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let Some(log_handle) = handle.logs().handle().cloned() else {
            return;
        };
        let query_text = self.search.read(cx).value().to_string();
        let from = SystemTime::now()
            .checked_sub(self.range.duration())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        let level = self.level.level();
        let generation = self.query_generation;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let mut query = logging::LogQuery::new()
                        .with_from(from)
                        .with_min_level(level)
                        .with_newest_first(true)
                        .with_limit(500);
                    if !query_text.trim().is_empty() {
                        query = query.with_text(query_text);
                    }
                    log_handle.query(query)
                })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    if page.query_generation != generation {
                        return;
                    }
                    match result {
                        Ok(page_result) => page.records = page_result.records().to_vec(),
                        Err(error) => {
                            logging::warn!(reason = ?error, "log query failed");
                            page.error = Some(app::AppError::new(app::ErrorCode::from_static(
                                "app.logging_unavailable",
                            )));
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        if self.exporting {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let Some(log_handle) = handle.logs().handle().cloned() else {
            return;
        };
        let from = SystemTime::now()
            .checked_sub(self.range.duration())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        let cancel = self.cancel.clone();
        cancel.store(false, Ordering::Relaxed);
        self.exporting = true;
        self.error = None;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    log_handle
                        .export_diagnostics(logging::ExportRange::new().with_from(from), &|| {
                            cancel.load(Ordering::Relaxed)
                        })
                })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    page.exporting = false;
                    match result {
                        Ok(report) => {
                            logging::debug!(
                                action = "logs.export",
                                cancelled = false,
                                "diagnostics exported"
                            );
                            page.last_export = Some(report);
                        }
                        Err(error) => {
                            logging::warn!(
                                reason = ?error,
                                action = "logs.export",
                                "diagnostics export failed"
                            );
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn reveal_export(&mut self, cx: &mut Context<Self>) {
        let Some(report) = self.last_export.as_ref() else {
            return;
        };
        let directory = report.directory().to_path_buf();
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle.reveal_storage_path(directory).await;
            if let Some(this) = this.upgrade()
                && let Err(error) = result
            {
                this.update(cx, |page, cx| {
                    page.error = Some(error);
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

impl Render for LogsDiagnosticsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let records = self.records.clone();
        v_flex()
            .gap_3()
            .child(Label::new(t!("settings.section.logs")).text_2xl())
            .child(
                h_flex().gap_1().children(
                    [
                        TimeRange::FifteenMinutes,
                        TimeRange::OneHour,
                        TimeRange::TwentyFourHours,
                        TimeRange::SevenDays,
                    ]
                    .into_iter()
                    .map(|range| {
                        Button::new(format!("logs-range-{}", range.key()))
                            .ghost()
                            .compact()
                            .label(t!(range.key()))
                            .when(self.range == range, |button| button.selected(true))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.range = range;
                                this.query_generation = this.query_generation.saturating_add(1);
                                this.query(cx);
                            }))
                    }),
                ),
            )
            .child(
                h_flex()
                    .gap_1()
                    .children(
                        [
                            LevelFilter::All,
                            LevelFilter::Error,
                            LevelFilter::Warn,
                            LevelFilter::Info,
                            LevelFilter::Debug,
                        ]
                        .into_iter()
                        .map(|level| {
                            Button::new(format!("logs-level-{}", level.label()))
                                .ghost()
                                .compact()
                                .label(level.label())
                                .when(self.level == level, |button| button.selected(true))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.level = level;
                                    this.query(cx);
                                }))
                        }),
                    )
                    .child(Input::new(&self.search).w(px(240.0)))
                    .child(
                        Button::new("logs-export")
                            .ghost()
                            .label(t!("logs.export.button"))
                            .disabled(self.exporting)
                            .on_click(cx.listener(|this, _, _, cx| this.export(cx))),
                    )
                    .when(self.exporting, |row| {
                        row.child(
                            Button::new("logs-export-cancel")
                                .ghost()
                                .label(t!("shell.action.cancel"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.cancel.store(true, Ordering::Relaxed);
                                    logging::debug!(
                                        action = "logs.export",
                                        cancelled = true,
                                        "diagnostics export cancellation requested"
                                    );
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .child(v_flex().gap_1().children(records.into_iter().map(|record| {
                let id = record.id().unwrap_or_default();
                let expanded = self.expanded == Some(id);
                v_flex()
                    .gap_1()
                    .p_1()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        h_flex()
                            .gap_2()
                            .child(Label::new(format!("{:?}", record.level())).text_xs())
                            .child(Label::new(record.target().to_owned()).text_xs())
                            .child(Label::new(record.message().to_owned()).text_xs())
                            .child(
                                Button::new(format!("log-row-{id}"))
                                    .ghost()
                                    .compact()
                                    .label(t!("logs.row.detail"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.expanded = (this.expanded != Some(id)).then_some(id);
                                        cx.notify();
                                    })),
                            ),
                    )
                    .when(expanded, |view| {
                        view.child(v_flex().gap_1().children(
                            record.fields().iter().map(|(key, value)| {
                                Label::new(format!("{key}: {value}")).text_xs()
                            }),
                        ))
                    })
            })))
            .when_some(self.last_export.as_ref(), |view, report| {
                view.child(
                    h_flex()
                        .gap_2()
                        .child(
                            Label::new(
                                report
                                    .files()
                                    .last()
                                    .map(|file| {
                                        file.file_name()
                                            .map(|name| name.to_string_lossy().into_owned())
                                            .unwrap_or_default()
                                    })
                                    .unwrap_or_else(|| report.directory().display().to_string()),
                            )
                            .text_xs(),
                        )
                        .child(
                            Button::new("logs-reveal")
                                .ghost()
                                .label(t!("logs.export.reveal"))
                                .on_click(cx.listener(|this, _, _, cx| this.reveal_export(cx))),
                        ),
                )
            })
            .when_some(self.error.as_ref(), |view, error| {
                view.child(
                    Label::new(crate::i18n::localize_error(error).message)
                        .text_xs()
                        .text_color(cx.theme().danger),
                )
            })
    }
}
