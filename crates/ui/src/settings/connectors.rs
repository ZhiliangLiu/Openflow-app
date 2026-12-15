use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::IndexPath;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{Icon, Selectable as _, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::dialog::AppDialogWindowExt;
use crate::design::icons::{Concept, concept};
use crate::design::{
    AppDialog, ColumnWidth, DialogActions, DialogSize, DialogVariant, EmptyState,
    EmptyStateVariant, Field, FieldRow, FormActions, FormSection, InlineAlert, SectionHeader,
    SimpleTable, StatusBadge, StatusTone, Surface, TableColumn, TableRow, action_button,
    select_style, selection_switch, settings_row, typography,
};
use crate::format;
use crate::i18n::{localize_count, localize_error};
use crate::settings::{
    SettingsChoice, caption, card_row, card_rows, choice_select, detail_row, detail_rows,
    input_field, is_select_confirm, page_header, textarea_field,
};
use crate::shell::root::control_size;
use crate::state::{AppState, ErrorCenter};

const MAX_NAME_LENGTH: usize = 100;
const MAX_JSON_BYTES: usize = 1_048_576;
const TRANSPORT_COLUMN: Pixels = px(160.);
const STATUS_COLUMN: Pixels = px(120.);

fn invalid_config() -> app::AppError {
    app::AppError::new(app::ErrorCode::from_static("connectors.invalid_config"))
}

fn parse_pairs(value: &SharedString) -> Vec<(String, Option<String>)> {
    value
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() {
                return None;
            }
            match line.split_once('=') {
                Some((key, value)) => Some((key.trim().to_owned(), Some(value.trim().to_owned()))),
                None => Some((line.to_owned(), None)),
            }
        })
        .collect()
}

fn parse_headers(value: &SharedString) -> Option<Vec<(String, Option<String>)>> {
    let text = value.trim();
    if text.is_empty() {
        return Some(Vec::new());
    }
    if text.starts_with('{') {
        let headers = serde_json::from_str::<BTreeMap<String, String>>(text).ok()?;
        if headers.keys().any(|key| key.trim().is_empty()) {
            return None;
        }
        return Some(
            headers
                .into_iter()
                .map(|(key, value)| (key, Some(value)))
                .collect(),
        );
    }
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .all(|line| {
            line.split_once('=')
                .is_some_and(|(key, _)| !key.trim().is_empty())
        })
        .then(|| parse_pairs(value))
}

fn transport_label(transport: &str) -> String {
    match transport {
        "stdio" => t!("connectors.mcp.transport_stdio").into_owned(),
        "streamable_http" => t!("connectors.mcp.transport_http").into_owned(),
        other => other.to_owned(),
    }
}

#[derive(Default)]
struct ConnectorFormErrors {
    name: Option<SharedString>,
    connection: Option<SharedString>,
    headers: Option<SharedString>,
    import: Option<SharedString>,
}

fn name_error(name: &str) -> Option<SharedString> {
    (name.is_empty() || name.chars().count() > MAX_NAME_LENGTH)
        .then_some(t!("connectors.mcp.error_name").into_owned().into())
}

fn command_error(command: &str) -> Option<SharedString> {
    command
        .is_empty()
        .then_some(t!("connectors.mcp.error_command").into_owned().into())
}

fn url_error(url: &str) -> Option<SharedString> {
    url.is_empty()
        .then_some(t!("connectors.mcp.error_url").into_owned().into())
}

fn import_error(bytes: usize) -> Option<SharedString> {
    (bytes > MAX_JSON_BYTES).then_some(t!("connectors.mcp.error_import").into_owned().into())
}

fn set_input_text(input: &Entity<InputState>, text: String, cx: &mut Context<ConnectorsPage>) {
    let Some(window) = cx.active_window() else {
        return;
    };
    let input = input.clone();
    if let Err(error) = window.update(cx, |_, window, cx| {
        input.update(cx, |input, cx| input.set_value(text, window, cx));
    }) {
        logging::warn!(reason = ?error, "connectors input window unavailable");
    }
}

fn set_select_choice<T: Clone + PartialEq + 'static>(
    state: &Entity<SelectState<Vec<SettingsChoice<T>>>>,
    index: usize,
    cx: &mut Context<ConnectorsPage>,
) {
    let Some(window) = cx.active_window() else {
        return;
    };
    let state = state.clone();
    let selected = Some(IndexPath::default().row(index));
    if let Err(error) = window.update(cx, |_, window, cx| {
        state.update(cx, |state, cx| {
            state.set_selected_index(selected, window, cx);
        });
    }) {
        logging::warn!(reason = ?error, "connectors select window unavailable");
    }
}

fn selected_choice<T: Clone + PartialEq + 'static>(
    state: &SelectState<Vec<SettingsChoice<T>>>,
    fallback: T,
) -> T {
    state.selected_value().cloned().unwrap_or(fallback)
}

fn notify_on_input(input: &Entity<InputState>, cx: &mut Context<ConnectorsPage>) -> Subscription {
    cx.subscribe(input, |_, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Change) {
            cx.notify();
        }
    })
}

fn notify_on_select<T: Clone + PartialEq + 'static>(
    select: &Entity<SelectState<Vec<SettingsChoice<T>>>>,
    cx: &mut Context<ConnectorsPage>,
) -> Subscription {
    cx.subscribe(
        select,
        |_, _, _: &SelectEvent<Vec<SettingsChoice<T>>>, cx| cx.notify(),
    )
}

fn secret_value(input: &Entity<InputState>, cx: &App) -> Option<String> {
    let value = input.read(cx).value().to_string();
    (!value.is_empty()).then_some(value)
}

fn browser_dirty(saved_path: Option<&Path>, current_path: &str) -> bool {
    let saved_path = saved_path
        .map(|path| path.display().to_string())
        .unwrap_or_default();
    current_path.trim() != saved_path
}

fn parsed_dirty<T: std::str::FromStr + PartialEq>(current: &str, saved: T) -> bool {
    current
        .trim()
        .parse::<T>()
        .ok()
        .is_none_or(|value| value != saved)
}

struct SearchDirty<'a> {
    saved_provider: &'a str,
    saved_max_results: u8,
    saved_timeout_ms: u64,
    provider: &'a str,
    max_results: &'a str,
    timeout_ms: &'a str,
    deepseek_key: &'a str,
    tavily_key: &'a str,
}

fn search_dirty(draft: SearchDirty<'_>) -> bool {
    let active_key = match draft.provider {
        "deepseek" => draft.deepseek_key,
        "tavily" => draft.tavily_key,
        _ => "",
    };
    draft.provider != draft.saved_provider
        || parsed_dirty(draft.max_results, draft.saved_max_results)
        || parsed_dirty(draft.timeout_ms, draft.saved_timeout_ms)
        || !active_key.is_empty()
}

fn fetch_dirty(
    saved_max_chars: usize,
    saved_timeout_ms: u64,
    saved_network: &str,
    max_chars: &str,
    timeout_ms: &str,
    network: &str,
) -> bool {
    parsed_dirty(max_chars, saved_max_chars)
        || parsed_dirty(timeout_ms, saved_timeout_ms)
        || network != saved_network
}

fn metadata_input(input: Input, cx: &App) -> Input {
    let theme = cx.global::<AppTheme>();
    input.font_family(
        theme
            .style
            .typography(TypographyRole::Metadata, theme.style.default_size)
            .family,
    )
}

fn code_input(input: Input, cx: &App) -> Input {
    let theme = cx.global::<AppTheme>();
    input.font_family(
        theme
            .style
            .typography(TypographyRole::Code, theme.style.default_size)
            .family,
    )
}

fn code_textarea(input: Textarea, cx: &App) -> Textarea {
    let theme = cx.global::<AppTheme>();
    input.font_family(
        theme
            .style
            .typography(TypographyRole::Code, theme.style.default_size)
            .family,
    )
}

struct AddConnectorDialog {
    page: WeakEntity<ConnectorsPage>,
    name: Entity<InputState>,
    command: Entity<InputState>,
    args: Entity<TextareaState>,
    cwd: Entity<InputState>,
    env: Entity<TextareaState>,
    url: Entity<InputState>,
    headers: Entity<TextareaState>,
    import: Entity<TextareaState>,
    transport: Entity<SelectState<Vec<SettingsChoice<bool>>>>,
    transport_http: bool,
    validated: bool,
    errors: ConnectorFormErrors,
    _subscriptions: Vec<Subscription>,
}

impl AddConnectorDialog {
    fn new(page: WeakEntity<ConnectorsPage>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("connectors.mcp.name_hint").into_owned())
        });
        let command = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("connectors.mcp.command_hint").into_owned())
        });
        let args = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t!("connectors.mcp.arguments_hint").into_owned())
        });
        let cwd = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("connectors.mcp.working_directory_hint").into_owned())
        });
        let env = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t!("connectors.mcp.environment_hint").into_owned())
        });
        let url = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("connectors.mcp.service_url_hint").into_owned())
        });
        let headers = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t!("connectors.mcp.headers_json_hint").into_owned())
        });
        let import = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t!("connectors.mcp.import_hint").into_owned())
        });
        let transport = choice_select(
            vec![
                SettingsChoice::new(t!("connectors.mcp.transport_stdio"), false),
                SettingsChoice::new(t!("connectors.mcp.transport_http"), true),
            ],
            Some(0),
            window,
            cx,
        );
        let transport_subscription = cx.subscribe(
            &transport,
            |this, _, event: &SelectEvent<Vec<SettingsChoice<bool>>>, cx| {
                if let Some(http) = is_select_confirm(event) {
                    this.transport_http = *http;
                    this.refresh_errors(cx);
                    cx.notify();
                }
            },
        );
        let mut subscriptions = vec![transport_subscription];
        for input in [name.clone(), command.clone(), url.clone()] {
            subscriptions.push(cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.refresh_errors(cx);
                }
            }));
        }
        subscriptions.push(cx.subscribe(&headers, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.refresh_errors(cx);
            }
        }));
        subscriptions.push(cx.subscribe(&cwd, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        }));
        for textarea in [args.clone(), env.clone()] {
            subscriptions.push(cx.subscribe(&textarea, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }));
        }
        subscriptions.push(cx.subscribe(&import, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let source = this.import.read(cx).value().to_string();
                this.errors.import = import_error(source.len());
                cx.notify();
            }
        }));
        Self {
            page,
            name,
            command,
            args,
            cwd,
            env,
            url,
            headers,
            import,
            transport,
            transport_http: false,
            validated: false,
            errors: ConnectorFormErrors::default(),
            _subscriptions: subscriptions,
        }
    }

    fn dirty(&self, cx: &App) -> bool {
        self.transport_http
            || [&self.name, &self.command, &self.cwd, &self.url]
                .iter()
                .any(|input| !input.read(cx).value().is_empty())
            || [&self.args, &self.env, &self.headers, &self.import]
                .iter()
                .any(|input| !input.read(cx).value().is_empty())
    }

    fn refresh_errors(&mut self, cx: &mut Context<Self>) {
        if self.validated {
            self.validate(cx);
        }
    }

    fn validate(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_owned();
        let connection = if self.transport_http {
            url_error(self.url.read(cx).value().trim())
        } else {
            command_error(self.command.read(cx).value().trim())
        };
        let import = import_error(self.import.read(cx).value().len());
        self.errors = ConnectorFormErrors {
            name: name_error(&name),
            connection,
            headers: (self.transport_http
                && parse_headers(&self.headers.read(cx).value()).is_none())
            .then(|| t!("connectors.mcp.error_headers").into_owned().into()),
            import,
        };
        cx.notify();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.validated = true;
        self.validate(cx);
        let invalid = if self.errors.name.is_some() {
            Some(self.name.clone())
        } else if self.errors.connection.is_some() {
            Some(if self.transport_http {
                self.url.clone()
            } else {
                self.command.clone()
            })
        } else {
            None
        };
        if let Some(input) = invalid {
            let handle = input.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
            return false;
        }
        let name = self.name.read(cx).value().trim().to_owned();
        let transport = if self.transport_http {
            let Some(headers) = parse_headers(&self.headers.read(cx).value()) else {
                window.focus(&self.headers.read(cx).focus_handle(cx), cx);
                return false;
            };
            app::McpTransportInput::streamable_http(
                self.url.read(cx).value().trim().to_owned(),
                headers,
            )
        } else {
            let cwd = self.cwd.read(cx).value().trim().to_owned();
            app::McpTransportInput::stdio(
                self.command.read(cx).value().trim().to_owned(),
                self.args
                    .read(cx)
                    .value()
                    .lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .map(str::to_owned)
                    .collect(),
                parse_pairs(&self.env.read(cx).value()),
                if cwd.is_empty() {
                    None
                } else {
                    Some(cwd.into())
                },
            )
        };
        let Some(page) = self.page.upgrade() else {
            return false;
        };
        page.update(cx, |page, cx| {
            page.apply(
                app::ConnectorSettingsCommand::UpsertMcpServer {
                    server: app::McpServerInput::new(name, transport),
                },
                cx,
            );
        });
        true
    }

    fn import_json(&mut self, cx: &mut Context<Self>) -> bool {
        let source = self.import.read(cx).value().to_string();
        self.errors.import = if source.trim().is_empty() {
            Some(t!("connectors.mcp.empty_import").into_owned().into())
        } else {
            import_error(source.len())
        };
        if self.errors.import.is_some() {
            cx.notify();
            return false;
        }
        let Some(page) = self.page.upgrade() else {
            return false;
        };
        page.update(cx, |page, cx| {
            page.apply(
                app::ConnectorSettingsCommand::ImportMcpServers { source },
                cx,
            );
        });
        true
    }
}

impl Render for AddConnectorDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let form = cx.entity().downgrade();
        let style = &cx.global::<AppTheme>().style;
        let line = style
            .typography(TypographyRole::Multiline, style.default_size)
            .line_height
            * crate::design::text_scale(cx);
        let height = line * 2. + style.space.control_gap * 2.;
        v_flex()
            .w_full()
            .min_w_0()
            .gap(cx.global::<AppTheme>().style.space.section_gap)
            .child(
                FieldRow::new()
                    .child(
                        Field::new(t!("connectors.mcp.name"))
                            .required()
                            .error(self.errors.name.clone())
                            .child(
                                input_field(
                                    &self.name,
                                    true,
                                    self.errors.name.is_some(),
                                    window,
                                    cx,
                                )
                                .aria_label(t!("connectors.mcp.name").into_owned()),
                            ),
                    )
                    .child(
                        Field::new(t!("connectors.mcp.transport")).child(select_style(
                            Select::new(&self.transport)
                                .w_full()
                                .accessibility_label(t!("connectors.mcp.transport").into_owned()),
                            control_size(cx),
                            true,
                            cx,
                        )),
                    ),
            )
            .when(self.transport_http, |form| {
                form.child(
                    Field::new(t!("connectors.mcp.service_url"))
                        .required()
                        .error(self.errors.connection.clone())
                        .child(code_input(
                            input_field(
                                &self.url,
                                true,
                                self.errors.connection.is_some(),
                                window,
                                cx,
                            )
                            .aria_label(t!("connectors.mcp.service_url").into_owned()),
                            cx,
                        )),
                )
                .child(
                    Field::new(t!("connectors.mcp.request_headers"))
                        .error(self.errors.headers.clone())
                        .child(code_textarea(
                            textarea_field(
                                &self.headers,
                                true,
                                self.errors.headers.is_some(),
                                window,
                                cx,
                            )
                            .aria_label(t!("connectors.mcp.request_headers").into_owned())
                            .h(height),
                            cx,
                        )),
                )
            })
            .when(!self.transport_http, |form| {
                form.child(
                    Field::new(t!("connectors.mcp.command"))
                        .required()
                        .error(self.errors.connection.clone())
                        .child(code_input(
                            input_field(
                                &self.command,
                                true,
                                self.errors.connection.is_some(),
                                window,
                                cx,
                            )
                            .aria_label(t!("connectors.mcp.command").into_owned()),
                            cx,
                        )),
                )
                .child(
                    Field::new(t!("connectors.mcp.arguments")).child(code_textarea(
                        textarea_field(&self.args, true, false, window, cx)
                            .aria_label(t!("connectors.mcp.arguments").into_owned())
                            .h(height),
                        cx,
                    )),
                )
                .child(
                    Field::new(t!("connectors.mcp.working_directory")).child(code_input(
                        input_field(&self.cwd, true, false, window, cx)
                            .aria_label(t!("connectors.mcp.working_directory").into_owned()),
                        cx,
                    )),
                )
                .child(
                    Field::new(t!("connectors.mcp.environment")).child(code_textarea(
                        textarea_field(&self.env, true, false, window, cx)
                            .aria_label(t!("connectors.mcp.environment").into_owned())
                            .h(height),
                        cx,
                    )),
                )
            })
            .child(
                FormSection::new("connector-import-json")
                    .title(t!("connectors.mcp.import_json"))
                    .collapsible(true)
                    .when_some(self.errors.import.clone(), |section, error| {
                        section.child(
                            InlineAlert::new("connector-import-error", error)
                                .tone(StatusTone::Danger),
                        )
                    })
                    .child(code_textarea(
                        textarea_field(
                            &self.import,
                            true,
                            self.errors.import.is_some(),
                            window,
                            cx,
                        )
                        .aria_label(t!("connectors.mcp.import_json").into_owned())
                        .h(height + line),
                        cx,
                    ))
                    .child(
                        h_flex().w_full().justify_end().child(
                            action_button("connector-import", true, cx)
                                .outline()
                                .label(t!("connectors.mcp.import"))
                                .on_click(move |_, window, cx| {
                                    let imported = form
                                        .update(cx, |form, cx| form.import_json(cx))
                                        .unwrap_or(false);
                                    if imported {
                                        window.close_dialog(cx);
                                    }
                                }),
                        ),
                    ),
            )
            .child(caption(t!("connectors.mcp.next_turn_hint"), cx))
    }
}

pub struct ConnectorsPage {
    app_state: Entity<AppState>,
    snapshot: Option<app::ConnectorSettingsSnapshot>,
    grants: Vec<app::ConnectorGrant>,
    selected: Option<String>,
    browser_path: Entity<InputState>,
    search_provider: Entity<SelectState<Vec<SettingsChoice<String>>>>,
    search_max: Entity<InputState>,
    search_timeout: Entity<InputState>,
    search_deepseek_key: Entity<InputState>,
    search_tavily_key: Entity<InputState>,
    fetch_chars: Entity<InputState>,
    fetch_timeout: Entity<InputState>,
    fetch_network: Entity<SelectState<Vec<SettingsChoice<String>>>>,
    notice: Option<String>,
    test_error: Option<(String, SharedString)>,
    test_generation: BTreeMap<String, u64>,
    test_rejection: u64,
    reload_generation: u64,
    apply_busy: bool,
    apply_generation: u64,
    _subscriptions: Vec<Subscription>,
}

impl ConnectorsPage {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let browser_path = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("connectors.browser.path_placeholder").into_owned())
        });
        let search_provider = choice_select(
            vec![
                SettingsChoice::new("DuckDuckGo", "duckduckgo".to_owned()),
                SettingsChoice::new("DeepSeek", "deepseek".to_owned()),
                SettingsChoice::new("Tavily", "tavily".to_owned()),
            ],
            Some(0),
            window,
            cx,
        );
        let search_max = cx.new(|cx| InputState::new(window, cx));
        let search_timeout = cx.new(|cx| InputState::new(window, cx));
        let search_deepseek_key = cx.new(|cx| InputState::new(window, cx).masked(true));
        let search_tavily_key = cx.new(|cx| InputState::new(window, cx).masked(true));
        let fetch_chars = cx.new(|cx| InputState::new(window, cx));
        let fetch_timeout = cx.new(|cx| InputState::new(window, cx));
        let fetch_network = choice_select(
            vec![
                SettingsChoice::new(network_label("direct"), "direct".to_owned()),
                SettingsChoice::new(network_label("system_proxy"), "system_proxy".to_owned()),
            ],
            Some(0),
            window,
            cx,
        );
        let subscriptions = vec![
            notify_on_select(&search_provider, cx),
            notify_on_select(&fetch_network, cx),
            notify_on_input(&browser_path, cx),
            notify_on_input(&search_max, cx),
            notify_on_input(&search_timeout, cx),
            notify_on_input(&search_deepseek_key, cx),
            notify_on_input(&search_tavily_key, cx),
            notify_on_input(&fetch_chars, cx),
            notify_on_input(&fetch_timeout, cx),
        ];
        let mut page = Self {
            app_state,
            snapshot: None,
            grants: Vec::new(),
            selected: None,
            browser_path,
            search_provider,
            search_max,
            search_timeout,
            search_deepseek_key,
            search_tavily_key,
            fetch_chars,
            fetch_timeout,
            fetch_network,
            notice: None,
            test_error: None,
            test_generation: BTreeMap::new(),
            test_rejection: 0,
            reload_generation: 0,
            apply_busy: false,
            apply_generation: 0,
            _subscriptions: subscriptions,
        };
        page.reload(cx);
        page
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.reload_with_inputs(false, cx);
    }

    fn reload_with_inputs(&mut self, reset_inputs: bool, cx: &mut Context<Self>) {
        self.reload_generation = self.reload_generation.wrapping_add(1);
        let generation = self.reload_generation;
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle.connector_settings().await;
            let grants = handle.connector_grants();
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    if page.reload_generation != generation {
                        return;
                    }
                    match result {
                        Ok(snapshot) => {
                            let selected_valid = page.selected.as_deref().is_some_and(|selected| {
                                snapshot
                                    .view()
                                    .mcp_servers
                                    .iter()
                                    .any(|server| server.id == selected)
                            });
                            if !selected_valid {
                                page.selected = None;
                            }
                            if reset_inputs || page.snapshot.is_none() {
                                page.fill_inputs(&snapshot, cx);
                            }
                            page.snapshot = Some(snapshot);
                            page.prune_test_generations();
                        }
                        Err(error) => ErrorCenter::report("settings.connectors", error, cx),
                    }
                    match grants {
                        Ok(grants) => page.grants = grants,
                        Err(error) => ErrorCenter::report("settings.connectors", error, cx),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn fill_inputs(&self, snapshot: &app::ConnectorSettingsSnapshot, cx: &mut Context<Self>) {
        let view = snapshot.view();
        let browser_path = view
            .browser
            .executable_path
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        set_input_text(&self.browser_path, browser_path, cx);
        let provider_index = match view.web_search.provider.as_str() {
            "deepseek" => 1,
            "tavily" => 2,
            _ => 0,
        };
        set_select_choice(&self.search_provider, provider_index, cx);
        set_input_text(
            &self.search_max,
            view.web_search.max_results.to_string(),
            cx,
        );
        set_input_text(
            &self.search_timeout,
            view.web_search.timeout_ms.to_string(),
            cx,
        );
        set_input_text(&self.fetch_chars, view.web_fetch.max_chars.to_string(), cx);
        set_input_text(
            &self.fetch_timeout,
            view.web_fetch.timeout_ms.to_string(),
            cx,
        );
        let network_index = if view.web_fetch.network == "system_proxy" {
            1
        } else {
            0
        };
        set_select_choice(&self.fetch_network, network_index, cx);
    }

    fn selected_search_provider(&self, cx: &App) -> String {
        selected_choice(self.search_provider.read(cx), "duckduckgo".to_owned())
    }

    fn selected_network(&self, cx: &App) -> String {
        selected_choice(self.fetch_network.read(cx), "direct".to_owned())
    }

    fn clear_search_keys(&self, cx: &mut Context<Self>) {
        set_input_text(&self.search_deepseek_key, String::new(), cx);
        set_input_text(&self.search_tavily_key, String::new(), cx);
    }

    fn choose_browser_path(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle.select_file().await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| match result {
                    Ok(Some(path)) => {
                        set_input_text(&page.browser_path, path.display().to_string(), cx);
                        cx.notify();
                    }
                    Ok(None) => {}
                    Err(error) => ErrorCenter::report("settings.connectors", error, cx),
                });
            }
        })
        .detach();
    }

    fn prune_test_generations(&mut self) {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return;
        };
        let servers = &snapshot.view().mcp_servers;
        self.test_generation
            .retain(|host_id, _| servers.iter().any(|server| &server.id == host_id));
    }

    fn apply(&mut self, command: app::ConnectorSettingsCommand, cx: &mut Context<Self>) {
        if self.apply_busy {
            return;
        }
        let Some(snapshot) = self.snapshot.as_ref() else {
            return;
        };
        let revision = snapshot.revision().clone();
        let handle = self.app_state.read(cx).handle().clone();
        let clears_search_keys = matches!(
            &command,
            app::ConnectorSettingsCommand::ReplaceWebSearch { .. }
        );
        self.apply_busy = true;
        self.apply_generation = self.apply_generation.wrapping_add(1);
        let generation = self.apply_generation;
        self.notice = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = handle.apply_connector_command(revision, command).await;
            let grants = handle.connector_grants();
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    if page.apply_generation != generation {
                        return;
                    }
                    page.apply_busy = false;
                    if let Ok(grants) = grants {
                        page.grants = grants;
                    }
                    match result {
                        Ok(snapshot) => {
                            page.snapshot = Some(snapshot);
                            if clears_search_keys {
                                page.clear_search_keys(cx);
                            }
                            page.prune_test_generations();
                            page.notice = Some(t!("connectors.saved").into_owned());
                        }
                        Err(error) => {
                            ErrorCenter::report("settings.connectors", error, cx);
                            page.reload_with_inputs(true, cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    #[cfg(test)]
    pub(crate) fn browser_path_input(&self) -> &Entity<InputState> {
        &self.browser_path
    }

    pub(crate) fn open_add_connector(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let form = cx.new(|cx| AddConnectorDialog::new(page, window, cx));
        window.open_app_dialog(cx, move |_, cx| {
            let confirm = form.clone();
            AppDialog::new("connectors-add")
                .dirty(form.read(cx).dirty(cx))
                .variant(DialogVariant::Form)
                .size(DialogSize::Large)
                .title(t!("connectors.mcp.add_title"))
                .child(form.clone())
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("connectors.mcp.add_confirm")),
                )
                .on_confirm(move |_, window, cx| {
                    confirm.update(cx, |form, cx| form.submit(window, cx))
                })
        });
    }

    fn test_server(&mut self, server: app::McpServerView, cx: &mut Context<Self>) {
        let Some(id) = app::mcp_server_id_from_host(&server.id) else {
            return;
        };
        let host_id = server.id.clone();
        self.test_error = None;
        let generation = {
            let slot = self.test_generation.entry(host_id.clone()).or_insert(0);
            *slot = slot.saturating_add(1);
            *slot
        };
        cx.notify();
        let handle = self.app_state.read(cx).handle().clone();
        let started =
            handle.start_connector_operation(app::ConnectorOperation::McpTest { server: id });
        match started {
            Ok(task) => {
                cx.spawn(async move |this, cx| {
                    let result = task.result().await;
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |page, cx| {
                            if page.test_generation.get(&host_id).copied() != Some(generation) {
                                return;
                            }
                            match result {
                                Ok(app::ConnectorOperationResult::McpTest(report)) => {
                                    page.test_error = None;
                                    logging::info!(
                                        tools = report.tools().len(),
                                        action = "connectors.test",
                                        "connector test completed"
                                    );
                                }
                                Ok(_) => {
                                    logging::warn!(
                                        action = "connectors.test",
                                        "unexpected test result"
                                    )
                                }
                                Err(error) => {
                                    page.test_error = Some((
                                        host_id.clone(),
                                        localize_error(&error).message.into(),
                                    ));
                                    page.test_rejection = page.test_rejection.saturating_add(1);
                                }
                            }
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
            Err(error) => {
                self.test_error = Some((host_id, localize_error(&error).message.into()));
                self.test_rejection = self.test_rejection.saturating_add(1);
                cx.notify();
            }
        }
    }

    fn delete_server(
        &mut self,
        server: app::McpServerView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = app::mcp_server_id_from_host(&server.id) else {
            return;
        };
        if self.snapshot.is_none() {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let page = cx.entity();
        let title = t!("connectors.mcp.delete_title", name = server.name.clone()).into_owned();
        window.open_app_dialog(cx, move |_, _| {
            let page = page.clone();
            let handle = handle.clone();
            AppDialog::new("connectors-delete")
                .variant(DialogVariant::Destructive)
                .size(DialogSize::Small)
                .title(title.clone())
                .subtitle(t!("connectors.mcp.delete_body"))
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("connectors.mcp.delete")),
                )
                .on_confirm(move |_, _, cx| {
                    let Some(revision) = page
                        .read(cx)
                        .snapshot
                        .as_ref()
                        .map(|snapshot| snapshot.revision().clone())
                    else {
                        return true;
                    };
                    let page = page.clone();
                    let handle = handle.clone();
                    let server = id;
                    cx.spawn(async move |cx| {
                        let result = handle
                            .apply_connector_command(
                                revision,
                                app::ConnectorSettingsCommand::RemoveMcpServer { server },
                            )
                            .await;
                        match result {
                            Ok(_) => page.update(cx, |page, cx| page.reload_with_inputs(true, cx)),
                            Err(error) => {
                                cx.update(|cx| {
                                    ErrorCenter::report("settings.connectors", error, cx)
                                });
                                page.update(cx, |page, cx| page.reload_with_inputs(true, cx));
                            }
                        }
                    })
                    .detach();
                    true
                })
        });
    }

    fn render_server_details(
        &self,
        server: &app::McpServerView,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let grant_labels = self
            .grants
            .iter()
            .filter(|grant| {
                app::mcp_server_id_from_host(&server.id).is_some_and(|id| grant.server() == &id)
            })
            .filter_map(|grant| match grant.scope() {
                app::ConnectorGrantScope::ProcessLaunch => {
                    Some(t!("connectors.mcp.authorized_process").into_owned())
                }
                app::ConnectorGrantScope::NonLoopbackHttp => {
                    Some(t!("connectors.mcp.authorized_http").into_owned())
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        let target = match (server.command.clone(), server.url.clone()) {
            (Some(command), _) => {
                let mut parts = vec![command];
                parts.extend(server.args.iter().cloned());
                parts.join(" ")
            }
            (None, Some(url)) => url,
            (None, None) => String::new(),
        };
        let environment = server.env.keys().cloned().collect::<Vec<_>>().join(", ");
        let headers = server
            .headers
            .keys()
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        let id = server.id.clone();
        let test_error = self
            .test_error
            .as_ref()
            .filter(|(host_id, _)| host_id == &id)
            .map(|(_, message)| message.clone());
        let view = cx.entity().downgrade();
        let switch_id = server.id.clone();
        let enabled = selection_switch(
            format!("connector-enabled-{id}"),
            t!("connectors.mcp.enabled").into_owned(),
            control_size(cx),
            true,
            server.enabled,
            cx,
        )
        .on_change(move |checked, _, _, cx| {
            let switch_id = switch_id.clone();
            if let Some(view) = view.upgrade() {
                view.update(cx, |page, cx| {
                    if let Some(server) = app::mcp_server_id_from_host(&switch_id) {
                        page.apply(
                            app::ConnectorSettingsCommand::SetMcpServerEnabled {
                                server,
                                enabled: checked,
                            },
                            cx,
                        );
                    }
                });
            }
        });
        v_flex()
            .w_full()
            .min_w_0()
            .gap_4()
            .pt_4()
            .border_t(cx.global::<AppTheme>().style.border.width)
            .border_color(cx.global::<AppTheme>().colors.border.subtle)
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_3()
                            .items_center()
                            .child(
                                typography(
                                    div().min_w_0(),
                                    TypographyRole::SectionTitle,
                                    cx.global::<AppTheme>().style.default_size,
                                    cx,
                                )
                                .child(server.name.clone()),
                            )
                            .child(server_status(server.enabled)),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .gap_3()
                            .items_center()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(caption(t!("connectors.mcp.enabled"), cx))
                                    .child(enabled),
                            )
                            .child(
                                action_button(format!("connector-delete-{id}"), true, cx)
                                    .outline()
                                    .danger()
                                    .label(t!("connectors.mcp.delete"))
                                    .on_click(cx.listener({
                                        let server = server.clone();
                                        move |this, _, window, cx| {
                                            this.delete_server(server.clone(), window, cx);
                                        }
                                    })),
                            ),
                    ),
            )
            .child(
                Field::new(t!("connectors.mcp.target"))
                    .id(format!("connector-test-field-{id}"))
                    .rejection_generation(self.test_rejection)
                    .error(test_error)
                    .child(
                        h_flex()
                            .gap_3()
                            .when(!target.is_empty(), |row| {
                                row.child(read_only_value(target, cx))
                            })
                            .child(
                                action_button(format!("connector-test-{id}"), true, cx)
                                    .outline()
                                    .label(t!("connectors.mcp.test"))
                                    .on_click(cx.listener({
                                        let server = server.clone();
                                        move |this, _, _, cx| {
                                            this.test_server(server.clone(), cx);
                                        }
                                    })),
                            ),
                    ),
            )
            .child(
                detail_rows()
                    .child(detail_row(
                        t!("connectors.mcp.kind"),
                        transport_label(&server.transport),
                        cx,
                    ))
                    .when_some(server.cwd.clone(), |view, cwd| {
                        view.child(detail_row(
                            t!("connectors.mcp.working_directory"),
                            cwd.display().to_string(),
                            cx,
                        ))
                    })
                    .when(!environment.is_empty(), |view| {
                        view.child(detail_row(
                            t!("connectors.mcp.environment"),
                            environment,
                            cx,
                        ))
                    })
                    .when(!headers.is_empty(), |view| {
                        view.child(detail_row(
                            t!("connectors.mcp.request_headers"),
                            headers,
                            cx,
                        ))
                    })
                    .when_some(server.bundle_id.clone(), |view, bundle| {
                        view.child(detail_row(t!("connectors.mcp.bundle"), bundle, cx))
                    }),
            )
            .child(
                Field::new(t!("connectors.mcp.authorization")).child(
                    v_flex()
                        .w_full()
                        .gap_1()
                        .when(grant_labels.is_empty(), |view| {
                            view.child(caption(t!("connectors.mcp.unauthorized"), cx))
                        })
                        .children(grant_labels.into_iter().map(|label| caption(label, cx))),
                ),
            )
            .child(caption(t!("connectors.mcp.next_turn_hint"), cx))
            .into_any_element()
    }

    fn render_servers(&self, servers: &[app::McpServerView], cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let selected = self
            .selected
            .as_deref()
            .and_then(|id| servers.iter().find(|server| server.id == id));
        if servers.is_empty() {
            return div()
                .px(theme.style.space.panel_padding)
                .pb(theme.style.space.panel_padding)
                .child(
                    EmptyState::new(
                        "connectors-mcp-empty",
                        Icon::new(concept(Concept::Connector)),
                        t!("connectors.mcp.empty"),
                    )
                    .variant(EmptyStateVariant::Inline)
                    .description(t!("connectors.mcp.empty_hint"))
                    .action(
                        h_flex().child(
                            action_button("connector-empty-add", true, cx)
                                .outline()
                                .label(t!("connectors.mcp.add"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_add_connector(window, cx);
                                })),
                        ),
                    ),
                )
                .into_any_element();
        }
        let mut table = SimpleTable::new("connectors-mcp-table")
            .flush(true)
            .column(
                TableColumn::new("name", t!("connectors.mcp.name")).width(ColumnWidth::Flex(1.)),
            )
            .column(
                TableColumn::new("transport", t!("connectors.mcp.transport"))
                    .width(ColumnWidth::Fixed(TRANSPORT_COLUMN)),
            )
            .column(
                TableColumn::new("status", t!("connectors.mcp.status"))
                    .width(ColumnWidth::Fixed(STATUS_COLUMN)),
            );
        for server in servers {
            let id = server.id.clone();
            let is_selected = self.selected.as_deref() == Some(id.as_str());
            table = table.row(
                TableRow::new(format!("connector-server-{id}"))
                    .cell(server.name.clone())
                    .cell(transport_label(&server.transport))
                    .cell(server_status(server.enabled))
                    .selected(is_selected)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = Some(id.clone());
                        cx.notify();
                    })),
            );
        }
        v_flex()
            .w_full()
            .min_w_0()
            .child(table)
            .when_some(selected, |view, server| {
                view.child(
                    div()
                        .px(theme.style.space.panel_padding)
                        .pb(theme.style.space.panel_padding)
                        .child(self.render_server_details(server, cx)),
                )
            })
            .into_any_element()
    }

    fn render_teams(
        &self,
        teams: &BTreeMap<String, app::RemoteTeamView>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        if teams.is_empty() {
            return EmptyState::new(
                "connectors-a2a-empty",
                Icon::new(concept(Concept::Assistant)),
                t!("connectors.a2a.empty"),
            )
            .variant(EmptyStateVariant::Inline)
            .description(t!("connectors.a2a.empty_hint"))
            .action(
                action_button("connector-teams-reload", true, cx)
                    .outline()
                    .label(t!("shell.action.reload"))
                    .on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
            )
            .into_any_element();
        }
        let mut rows = card_rows();
        let count = teams.len();
        for (index, (name, team)) in teams.iter().enumerate() {
            let name = name.clone();
            let enabled = team.enabled;
            rows = rows.child(card_row(
                settings_row(cx)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                typography(
                                    div(),
                                    TypographyRole::Control,
                                    theme.style.default_size,
                                    cx,
                                )
                                .child(name.clone()),
                            )
                            .child(caption(team.card_url.clone(), cx)),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .gap_3()
                            .items_center()
                            .child(server_status(enabled))
                            .child(
                                action_button(format!("team-toggle-{name}"), true, cx)
                                    .outline()
                                    .label(if enabled {
                                        t!("connectors.a2a.disconnect")
                                    } else {
                                        t!("connectors.a2a.connect")
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.apply(
                                            app::ConnectorSettingsCommand::SetRemoteTeamEnabled {
                                                name: name.clone(),
                                                enabled: !enabled,
                                            },
                                            cx,
                                        );
                                    })),
                            ),
                    ),
                index + 1 == count,
                cx,
            ));
        }
        rows.into_any_element()
    }
}

fn server_status(enabled: bool) -> StatusBadge {
    StatusBadge::new(
        if enabled {
            StatusTone::Success
        } else {
            StatusTone::Neutral
        },
        if enabled {
            t!("connectors.mcp.running")
        } else {
            t!("connectors.mcp.stopped")
        },
    )
}

impl Render for ConnectorsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return v_flex()
                .w_full()
                .gap(cx.global::<AppTheme>().style.layout.section_gap)
                .child(page_header(
                    t!("settings.section.connectors"),
                    None,
                    None,
                    cx,
                ))
                .child(caption(t!("connectors.loading"), cx))
                .into_any_element();
        };
        let theme = cx.global::<AppTheme>().clone();
        let view = snapshot.view();
        let browser = view.browser.clone();
        let search = view.web_search.clone();
        let fetch = view.web_fetch.clone();
        let provider = self.selected_search_provider(cx);
        let network = self.selected_network(cx);
        let browser_path = self.browser_path.read(cx).value();
        let search_max = self.search_max.read(cx).value();
        let search_timeout = self.search_timeout.read(cx).value();
        let search_deepseek_key = self.search_deepseek_key.read(cx).value();
        let search_tavily_key = self.search_tavily_key.read(cx).value();
        let fetch_chars = self.fetch_chars.read(cx).value();
        let fetch_timeout = self.fetch_timeout.read(cx).value();
        let browser_changed = browser_dirty(browser.executable_path.as_deref(), &browser_path);
        let search_changed = search_dirty(SearchDirty {
            saved_provider: &search.provider,
            saved_max_results: search.max_results,
            saved_timeout_ms: search.timeout_ms,
            provider: &provider,
            max_results: &search_max,
            timeout_ms: &search_timeout,
            deepseek_key: &search_deepseek_key,
            tavily_key: &search_tavily_key,
        });
        let fetch_changed = fetch_dirty(
            fetch.max_chars,
            fetch.timeout_ms,
            &fetch.network,
            &fetch_chars,
            &fetch_timeout,
            &network,
        );
        let add_button = action_button("connector-add", true, cx)
            .primary()
            .icon(Icon::new(concept(Concept::Add)))
            .label(t!("connectors.mcp.add"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_add_connector(window, cx);
            }));
        let mcp_card = Surface::new()
            .w_full()
            .padding(Pixels::ZERO)
            .child(
                div()
                    .p(theme.style.space.panel_padding)
                    .child(SectionHeader::new(t!("connectors.mcp.title"))),
            )
            .child(self.render_servers(&view.mcp_servers, cx));
        let teams_card = settings_card_with(
            SectionHeader::new(t!("connectors.a2a.title")),
            self.render_teams(&view.remote_teams, cx),
            &theme,
        );
        let browser_card = settings_card_with(
            SectionHeader::new(t!("connectors.browser.title")),
            v_flex()
                .w_full()
                .min_w_0()
                .gap(theme.style.space.section_gap)
                .child(
                    Field::new(t!("connectors.browser.path")).child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .gap(theme.style.space.control_gap)
                            .child(
                                div().flex_1().min_w_0().child(
                                    input_field(&self.browser_path, true, false, window, cx)
                                        .aria_label(t!("connectors.browser.path").into_owned()),
                                ),
                            )
                            .child(
                                action_button("connector-browser-choose", true, cx)
                                    .outline()
                                    .label(t!("connectors.browser.choose"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.choose_browser_path(cx);
                                    })),
                            ),
                    ),
                )
                .when_some(browser.executable_path, |card, path| {
                    card.child(caption(path.display().to_string(), cx))
                })
                .child(
                    div()
                        .w_full()
                        .border_t(theme.style.border.width)
                        .border_color(theme.border_hairline())
                        .child(
                            FormActions::new().secondary(
                                action_button("connector-browser-save", browser_changed, cx)
                                    .when(!browser_changed, |button| {
                                        button.tooltip(t!("connectors.no_changes").into_owned())
                                    })
                                    .outline()
                                    .label(t!("doc.action.save"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let path =
                                            this.browser_path.read(cx).value().trim().to_owned();
                                        this.apply(
                                            app::ConnectorSettingsCommand::ReplaceBrowser {
                                                executable_path: if path.is_empty() {
                                                    None
                                                } else {
                                                    Some(path.into())
                                                },
                                            },
                                            cx,
                                        );
                                    })),
                            ),
                        ),
                )
                .into_any_element(),
            &theme,
        );
        let search_card = settings_card_with(
            SectionHeader::new(t!("connectors.web_search.title")),
            v_flex()
                .w_full()
                .min_w_0()
                .gap(theme.style.space.section_gap)
                .child(
                    Field::new(t!("connectors.web_search.provider")).child(select_style(
                        Select::new(&self.search_provider)
                            .w_full()
                            .accessibility_label(t!("connectors.web_search.provider").into_owned()),
                        control_size(cx),
                        true,
                        cx,
                    )),
                )
                .child(
                    FieldRow::new()
                        .child(Field::new(t!("connectors.web_search.max_results")).child(
                            metadata_input(
                                input_field(&self.search_max, true, false, window, cx).aria_label(
                                    t!("connectors.web_search.max_results").into_owned(),
                                ),
                                cx,
                            ),
                        ))
                        .child(
                            Field::new(t!("connectors.web_search.timeout")).child(metadata_input(
                                input_field(&self.search_timeout, true, false, window, cx)
                                    .aria_label(t!("connectors.web_search.timeout").into_owned()),
                                cx,
                            )),
                        ),
                )
                .when(provider == "deepseek", |card| {
                    card.child(
                        div()
                            .id("connector-search-deepseek-key")
                            .test_support()
                            .w_full()
                            .min_w_0()
                            .child(
                                Field::new(t!("connectors.web_search.deepseek_key"))
                                    .description(if search.deepseek_configured {
                                        t!("connectors.web_search.deepseek_ready").into_owned()
                                    } else {
                                        t!("connectors.web_search.deepseek_missing").into_owned()
                                    })
                                    .child(
                                        input_field(
                                            &self.search_deepseek_key,
                                            true,
                                            false,
                                            window,
                                            cx,
                                        )
                                        .mask_toggle()
                                        .aria_label(
                                            t!("connectors.web_search.deepseek_key").into_owned(),
                                        ),
                                    ),
                            ),
                    )
                })
                .when(provider == "tavily", |card| {
                    card.child(
                        div()
                            .id("connector-search-tavily-key")
                            .test_support()
                            .w_full()
                            .min_w_0()
                            .child(
                                Field::new(t!("connectors.web_search.tavily_key"))
                                    .description(if search.tavily_configured {
                                        t!("connectors.web_search.tavily_ready").into_owned()
                                    } else {
                                        t!("connectors.web_search.tavily_missing").into_owned()
                                    })
                                    .child(
                                        input_field(
                                            &self.search_tavily_key,
                                            true,
                                            false,
                                            window,
                                            cx,
                                        )
                                        .mask_toggle()
                                        .aria_label(
                                            t!("connectors.web_search.tavily_key").into_owned(),
                                        ),
                                    ),
                            ),
                    )
                })
                .when(search_changed, |card| {
                    card.child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .gap(theme.style.space.section_gap)
                            .child(summary_item(
                                t!("connectors.web_search.provider"),
                                read_only_value(provider_label(&search.provider), cx),
                            ))
                            .child(summary_item(
                                t!("connectors.web_search.max_results"),
                                read_only_metadata(
                                    localize_count(
                                        "connectors.web_search.results_value",
                                        usize::from(search.max_results),
                                    ),
                                    cx,
                                ),
                            ))
                            .child(summary_item(
                                t!("connectors.timeout"),
                                read_only_metadata(
                                    format::elapsed(Duration::from_millis(search.timeout_ms)),
                                    cx,
                                ),
                            )),
                    )
                })
                .child(
                    div()
                        .w_full()
                        .border_t(theme.style.border.width)
                        .border_color(theme.border_hairline())
                        .child(
                            FormActions::new().secondary(
                                action_button("connector-search-save", search_changed, cx)
                                    .when(!search_changed, |button| {
                                        button.tooltip(t!("connectors.no_changes").into_owned())
                                    })
                                    .outline()
                                    .label(t!("doc.action.save"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let Ok(max_results) =
                                            this.search_max.read(cx).value().trim().parse::<u8>()
                                        else {
                                            ErrorCenter::report(
                                                "settings.connectors",
                                                invalid_config(),
                                                cx,
                                            );
                                            return;
                                        };
                                        let Ok(timeout_ms) = this
                                            .search_timeout
                                            .read(cx)
                                            .value()
                                            .trim()
                                            .parse::<u64>()
                                        else {
                                            ErrorCenter::report(
                                                "settings.connectors",
                                                invalid_config(),
                                                cx,
                                            );
                                            return;
                                        };
                                        let provider = this.selected_search_provider(cx);
                                        let deepseek_api_key = if provider == "deepseek" {
                                            secret_value(&this.search_deepseek_key, cx)
                                        } else {
                                            None
                                        };
                                        let tavily_api_key = if provider == "tavily" {
                                            secret_value(&this.search_tavily_key, cx)
                                        } else {
                                            None
                                        };
                                        this.apply(
                                            app::ConnectorSettingsCommand::ReplaceWebSearch {
                                                provider,
                                                max_results,
                                                timeout_ms,
                                                deepseek_api_key,
                                                tavily_api_key,
                                            },
                                            cx,
                                        );
                                    })),
                            ),
                        ),
                )
                .into_any_element(),
            &theme,
        );
        let fetch_card = settings_card_with(
            SectionHeader::new(t!("connectors.web_fetch.title")),
            v_flex()
                .w_full()
                .min_w_0()
                .gap(theme.style.space.section_gap)
                .child(
                    FieldRow::new()
                        .child(
                            Field::new(t!("connectors.web_fetch.max_chars")).child(metadata_input(
                                input_field(&self.fetch_chars, true, false, window, cx)
                                    .aria_label(t!("connectors.web_fetch.max_chars").into_owned()),
                                cx,
                            )),
                        )
                        .child(
                            Field::new(t!("connectors.web_fetch.timeout")).child(metadata_input(
                                input_field(&self.fetch_timeout, true, false, window, cx)
                                    .aria_label(t!("connectors.web_fetch.timeout").into_owned()),
                                cx,
                            )),
                        ),
                )
                .child(
                    Field::new(t!("connectors.web_fetch.network")).child(select_style(
                        Select::new(&self.fetch_network)
                            .w_full()
                            .accessibility_label(t!("connectors.web_fetch.network").into_owned()),
                        control_size(cx),
                        true,
                        cx,
                    )),
                )
                .when(fetch_changed, |card| {
                    card.child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .gap(theme.style.space.section_gap)
                            .child(summary_item(
                                t!("connectors.web_fetch.max_chars"),
                                read_only_metadata(
                                    format::integer(
                                        i64::try_from(fetch.max_chars).unwrap_or_default(),
                                    ),
                                    cx,
                                ),
                            ))
                            .child(summary_item(
                                t!("connectors.timeout"),
                                read_only_metadata(
                                    format::elapsed(Duration::from_millis(fetch.timeout_ms)),
                                    cx,
                                ),
                            ))
                            .child(summary_item(
                                t!("connectors.web_fetch.network"),
                                read_only_value(network_label(&fetch.network), cx),
                            )),
                    )
                })
                .child(
                    div()
                        .w_full()
                        .border_t(theme.style.border.width)
                        .border_color(theme.border_hairline())
                        .child(
                            FormActions::new().secondary(
                                action_button("connector-fetch-save", fetch_changed, cx)
                                    .when(!fetch_changed, |button| {
                                        button.tooltip(t!("connectors.no_changes").into_owned())
                                    })
                                    .outline()
                                    .label(t!("doc.action.save"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let Ok(max_chars) = this
                                            .fetch_chars
                                            .read(cx)
                                            .value()
                                            .trim()
                                            .parse::<usize>()
                                        else {
                                            ErrorCenter::report(
                                                "settings.connectors",
                                                invalid_config(),
                                                cx,
                                            );
                                            return;
                                        };
                                        let Ok(timeout_ms) = this
                                            .fetch_timeout
                                            .read(cx)
                                            .value()
                                            .trim()
                                            .parse::<u64>()
                                        else {
                                            ErrorCenter::report(
                                                "settings.connectors",
                                                invalid_config(),
                                                cx,
                                            );
                                            return;
                                        };
                                        this.apply(
                                            app::ConnectorSettingsCommand::ReplaceWebFetch {
                                                max_chars,
                                                timeout_ms,
                                                network: this.selected_network(cx),
                                            },
                                            cx,
                                        );
                                    })),
                            ),
                        ),
                )
                .into_any_element(),
            &theme,
        );
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.layout.section_gap)
            .child(page_header(
                t!("settings.section.connectors"),
                None,
                Some(add_button.into_any_element()),
                cx,
            ))
            .child(mcp_card)
            .child(teams_card)
            .child(browser_card)
            .child(search_card)
            .child(fetch_card)
            .when_some(self.notice.as_ref(), |view, notice| {
                view.child(
                    InlineAlert::new("connectors-notice", notice.clone()).tone(StatusTone::Success),
                )
            })
            .into_any_element()
    }
}

fn settings_card_with(header: SectionHeader, body: AnyElement, theme: &AppTheme) -> Surface {
    Surface::new().w_full().child(
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.section_gap)
            .child(header)
            .child(body),
    )
}

fn read_only_value(value: String, cx: &App) -> Div {
    typography(
        div(),
        TypographyRole::Body,
        cx.global::<AppTheme>().style.default_size,
        cx,
    )
    .text_color(cx.global::<AppTheme>().colors.text.primary)
    .child(value)
}

fn read_only_metadata(value: String, cx: &App) -> Div {
    typography(
        div(),
        TypographyRole::Metadata,
        cx.global::<AppTheme>().style.default_size,
        cx,
    )
    .text_color(cx.global::<AppTheme>().colors.text.primary)
    .child(value)
}

fn summary_item(label: impl Into<SharedString>, value: Div) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .child(Field::new(label).child(value.truncate()))
}

fn provider_label(provider: &str) -> String {
    match provider {
        "duckduckgo" => "DuckDuckGo".to_owned(),
        "deepseek" => "DeepSeek".to_owned(),
        "tavily" => "Tavily".to_owned(),
        other => other.to_owned(),
    }
}

fn network_label(network: &str) -> String {
    match network {
        "direct" => t!("connectors.web_fetch.network_direct").into_owned(),
        "system_proxy" => t!("connectors.web_fetch.network_system_proxy").into_owned(),
        other => other.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use std::path::Path;

    use app::test_support::TestAppHarness;
    use gpui_kit::component::IndexPath;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, Role, TestAppContext};
    use rust_i18n::t;
    use theme::{ThemePreference, ThemeRegistry};

    use super::{
        ConnectorsPage, MAX_JSON_BYTES, MAX_NAME_LENGTH, SearchDirty, browser_dirty, command_error,
        fetch_dirty, import_error, name_error, search_dirty, url_error,
    };
    use crate::state::AppState;

    #[test]
    fn request_headers_accept_json_and_legacy_pairs() {
        let pairs = Some(vec![("X-Client".to_owned(), Some("a=b".to_owned()))]);
        assert_eq!(super::parse_headers(&r#"{"X-Client":"a=b"}"#.into()), pairs);
        assert_eq!(super::parse_headers(&"X-Client=a=b".into()), pairs);
        assert_eq!(super::parse_headers(&" ".into()), Some(Vec::new()));
        assert!(super::parse_headers(&"{".into()).is_none());
        assert!(super::parse_headers(&r#"{"X-Client":3}"#.into()).is_none());
    }

    fn search_draft<'a>(
        provider: &'a str,
        max_results: &'a str,
        timeout_ms: &'a str,
        deepseek_key: &'a str,
        tavily_key: &'a str,
    ) -> SearchDirty<'a> {
        search_draft_for(
            "duckduckgo",
            provider,
            max_results,
            timeout_ms,
            deepseek_key,
            tavily_key,
        )
    }

    fn search_draft_for<'a>(
        saved_provider: &'a str,
        provider: &'a str,
        max_results: &'a str,
        timeout_ms: &'a str,
        deepseek_key: &'a str,
        tavily_key: &'a str,
    ) -> SearchDirty<'a> {
        SearchDirty {
            saved_provider,
            saved_max_results: 8,
            saved_timeout_ms: 30_000,
            provider,
            max_results,
            timeout_ms,
            deepseek_key,
            tavily_key,
        }
    }

    #[test]
    fn form_validation_reports_each_invalid_field() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        assert_eq!(
            name_error("").as_deref(),
            Some("Enter a name of at most 100 characters.")
        );
        assert!(name_error(&"a".repeat(MAX_NAME_LENGTH)).is_none());
        assert!(name_error(&"a".repeat(MAX_NAME_LENGTH + 1)).is_some());
        assert_eq!(
            command_error("").as_deref(),
            Some("Enter a launch command.")
        );
        assert!(command_error("npx").is_none());
        assert_eq!(url_error("").as_deref(), Some("Enter a service URL."));
        assert!(url_error("https://example.com").is_none());
        assert!(import_error(MAX_JSON_BYTES).is_none());
        assert!(import_error(MAX_JSON_BYTES + 1).is_some());
    }

    #[test]
    fn card_dirty_predicates_follow_the_saved_values_and_secrets() {
        assert!(!browser_dirty(None, ""));
        assert!(!browser_dirty(
            Some(Path::new("/usr/bin/chromium")),
            "/usr/bin/chromium"
        ));
        assert!(browser_dirty(
            Some(Path::new("/usr/bin/chromium")),
            "/usr/bin/chrome"
        ));

        assert!(!search_dirty(search_draft(
            "duckduckgo",
            "8",
            "30000",
            "",
            ""
        )));
        assert!(!search_dirty(search_draft(
            "duckduckgo",
            "08",
            "030000",
            "",
            ""
        )));
        assert!(search_dirty(search_draft("deepseek", "8", "30000", "", "")));
        assert!(search_dirty(search_draft(
            "duckduckgo",
            "9",
            "30000",
            "",
            ""
        )));
        assert!(search_dirty(search_draft(
            "duckduckgo",
            "8",
            "31000",
            "",
            ""
        )));
        assert!(!search_dirty(search_draft(
            "duckduckgo",
            "8",
            "30000",
            "deepseek-secret",
            "tavily-secret"
        )));
        assert!(!search_dirty(search_draft_for(
            "deepseek",
            "deepseek",
            "8",
            "30000",
            "",
            "tavily-secret"
        )));
        assert!(search_dirty(search_draft_for(
            "deepseek",
            "deepseek",
            "8",
            "30000",
            "deepseek-secret",
            ""
        )));
        assert!(!search_dirty(search_draft_for(
            "tavily",
            "tavily",
            "8",
            "30000",
            "deepseek-secret",
            ""
        )));
        assert!(search_dirty(search_draft_for(
            "tavily",
            "tavily",
            "8",
            "30000",
            "",
            "tavily-secret"
        )));

        assert!(!fetch_dirty(
            20_000, 30_000, "direct", "20000", "30000", "direct"
        ));
        assert!(fetch_dirty(
            20_000, 30_000, "direct", "30000", "30000", "direct"
        ));
        assert!(fetch_dirty(
            20_000, 30_000, "direct", "20000", "31000", "direct"
        ));
        assert!(fetch_dirty(
            20_000,
            30_000,
            "direct",
            "20000",
            "30000",
            "system_proxy"
        ));
    }

    #[test]
    fn browser_path_placeholder_is_localized() {
        let locale = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        assert_eq!(
            t!("connectors.browser.path_placeholder").into_owned(),
            "System default"
        );
        drop(locale);
        let locale = crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
        assert_eq!(
            t!("connectors.browser.path_placeholder").into_owned(),
            "系统默认"
        );
        drop(locale);
    }

    #[gpui_kit::test]
    fn search_keys_follow_the_selected_provider(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        let snapshot = runtime
            .block_on(handle.connector_settings())
            .expect("read connectors");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let (page, window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle, cx));
            let mut page = ConnectorsPage::new(app_state, window, cx);
            page.snapshot = Some(snapshot);
            page
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("connector-search-deepseek-key").is_none());
            assert!(window.try_find("connector-search-tavily-key").is_none());

            page.update(cx, |page, cx| {
                page.search_provider.update(cx, |state, cx| {
                    state.set_selected_index(Some(IndexPath::default().row(1)), window, cx);
                });
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("connector-search-deepseek-key").is_some());
            assert!(window.try_find("connector-search-tavily-key").is_none());

            page.update(cx, |page, cx| {
                page.search_provider.update(cx, |state, cx| {
                    state.set_selected_index(Some(IndexPath::default().row(2)), window, cx);
                });
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("connector-search-deepseek-key").is_none());
            assert!(window.try_find("connector-search-tavily-key").is_some());
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn mcp_server_rows_select_with_the_keyboard_and_pointer(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        let snapshot = runtime.block_on(async {
            let mut snapshot = handle.connector_settings().await.expect("read connectors");
            for name in ["Build Tools", "Project Tools"] {
                snapshot = handle
                    .apply_connector_command(
                        snapshot.revision().clone(),
                        app::ConnectorSettingsCommand::UpsertMcpServer {
                            server: app::McpServerInput::new(
                                name,
                                app::McpTransportInput::stdio("test-only", vec![], vec![], None),
                            )
                            .with_enabled(false),
                        },
                    )
                    .await
                    .expect("seed test connector");
            }
            snapshot
        });
        let servers = &snapshot.view().mcp_servers;
        let first = servers.first().expect("first server");
        let first = first.id.clone();
        let second = servers.get(1).expect("second server").id.clone();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let (page, window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle, cx));
            let mut page = ConnectorsPage::new(app_state, window, cx);
            page.snapshot = Some(snapshot);
            page
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.focus_next(cx);
            window.focus_next(cx);
            window.press("enter", cx);
            assert_eq!(page.read(cx).selected.as_deref(), Some(first.as_str()));

            window.focus_next(cx);
            window.press("enter", cx);
            assert_eq!(page.read(cx).selected.as_deref(), Some(second.as_str()));

            let row_id = format!("connector-server-{first}");
            let row = window.find(row_id.clone());
            assert_eq!(row.role(), Some(Role::Row));
            window.click(row_id.clone(), cx);
            assert_eq!(page.read(cx).selected.as_deref(), Some(first.as_str()));
            window.render_frame(cx);
            assert_eq!(window.find(row_id).selected(), Some(true));
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }
}
