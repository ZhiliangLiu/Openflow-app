use gpui_kit::assets::IconName;
use std::collections::BTreeMap;

use gpui_kit::TestSupportExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::IndexPath;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{Icon, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::{
    action_button, closable_dialog, confirm_footer, dialog_footer, focusable_row, select_style,
    selection_switch, settings_card, settings_field, settings_row, typography,
};
use crate::settings::{
    SettingsChoice, caption, card_header, card_row, card_rows, choice_select, detail_row,
    detail_rows, field, field_label, form_actions, input_field, is_select_confirm, page_header,
    styled_alert, styled_dialog, table_head, table_head_cell, table_row, table_surface,
    textarea_field, two_column_field,
};
use crate::shell::root::control_size;
use crate::state::{AppState, ErrorCenter};

const MAX_NAME_LENGTH: usize = 100;
const MAX_JSON_BYTES: usize = 1024 * 1024;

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

fn transport_label(transport: &str) -> String {
    match transport {
        "stdio" => t!("connectors.mcp.transport_stdio").into_owned(),
        "streamable_http" => t!("connectors.mcp.transport_http").into_owned(),
        other => other.to_owned(),
    }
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

struct AddConnectorDialog {
    page: WeakEntity<ConnectorsPage>,
    name: Entity<InputState>,
    command: Entity<InputState>,
    args: Entity<InputState>,
    cwd: Entity<InputState>,
    env: Entity<InputState>,
    url: Entity<InputState>,
    headers: Entity<InputState>,
    import: Entity<TextareaState>,
    transport: Entity<SelectState<Vec<SettingsChoice<bool>>>>,
    transport_http: bool,
    _transport_subscription: Subscription,
}

impl AddConnectorDialog {
    fn new(page: WeakEntity<ConnectorsPage>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx));
        let command = cx.new(|cx| InputState::new(window, cx));
        let args = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("connectors.mcp.arguments_hint").into_owned())
        });
        let cwd = cx.new(|cx| InputState::new(window, cx));
        let env = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("connectors.mcp.environment_hint").into_owned())
        });
        let url = cx.new(|cx| InputState::new(window, cx));
        let headers = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("connectors.mcp.headers_hint").into_owned())
        });
        let import = cx.new(|cx| TextareaState::new(window, cx));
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
                    cx.notify();
                }
            },
        );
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
            _transport_subscription: transport_subscription,
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_owned();
        if name.is_empty() || name.chars().count() > MAX_NAME_LENGTH {
            ErrorCenter::report("settings.connectors", invalid_config(), cx);
            return;
        }
        let transport = if self.transport_http {
            let url = self.url.read(cx).value().trim().to_owned();
            if url.is_empty() {
                ErrorCenter::report("settings.connectors", invalid_config(), cx);
                return;
            }
            app::McpTransportInput::streamable_http(
                url,
                parse_pairs(&self.headers.read(cx).value()),
            )
        } else {
            let command = self.command.read(cx).value().trim().to_owned();
            if command.is_empty() {
                ErrorCenter::report("settings.connectors", invalid_config(), cx);
                return;
            }
            let cwd = self.cwd.read(cx).value().trim().to_owned();
            app::McpTransportInput::stdio(
                command,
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
            return;
        };
        page.update(cx, |page, cx| {
            page.apply(
                app::ConnectorSettingsCommand::UpsertMcpServer {
                    server: app::McpServerInput::new(name, transport),
                },
                cx,
            );
        });
        window.close_dialog(cx);
    }

    fn import_json(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let source = self.import.read(cx).value().to_string();
        if source.len() > MAX_JSON_BYTES {
            ErrorCenter::report("settings.connectors", invalid_config(), cx);
            return;
        }
        let Some(page) = self.page.upgrade() else {
            return;
        };
        page.update(cx, |page, cx| {
            page.apply(
                app::ConnectorSettingsCommand::ImportMcpServers { source },
                cx,
            );
        });
        window.close_dialog(cx);
    }
}

impl Render for AddConnectorDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .child(two_column_field(
                t!("connectors.mcp.name"),
                input_field(&self.name, true, false, window, cx)
                    .aria_label(t!("connectors.mcp.name").into_owned()),
                cx,
            ))
            .child(two_column_field(
                t!("connectors.mcp.transport"),
                select_style(
                    Select::new(&self.transport)
                        .w_full()
                        .accessibility_label(t!("connectors.mcp.transport").into_owned()),
                    control_size(cx),
                    true,
                    cx,
                ),
                cx,
            ))
            .when(self.transport_http, |form| {
                form.child(two_column_field(
                    t!("connectors.mcp.service_url"),
                    input_field(&self.url, true, false, window, cx),
                    cx,
                ))
                .child(two_column_field(
                    t!("connectors.mcp.request_headers"),
                    input_field(&self.headers, true, false, window, cx),
                    cx,
                ))
            })
            .when(!self.transport_http, |form| {
                form.child(two_column_field(
                    t!("connectors.mcp.command"),
                    input_field(&self.command, true, false, window, cx),
                    cx,
                ))
                .child(two_column_field(
                    t!("connectors.mcp.arguments"),
                    input_field(&self.args, true, false, window, cx),
                    cx,
                ))
                .child(two_column_field(
                    t!("connectors.mcp.working_directory"),
                    input_field(&self.cwd, true, false, window, cx),
                    cx,
                ))
                .child(two_column_field(
                    t!("connectors.mcp.environment"),
                    input_field(&self.env, true, false, window, cx),
                    cx,
                ))
            })
            .child(
                settings_field(cx)
                    .child(field_label(t!("connectors.mcp.import_json"), cx))
                    .child(textarea_field(&self.import, true, false, window, cx).h(px(96.0))),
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
}

impl ConnectorsPage {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let browser_path = cx.new(|cx| InputState::new(window, cx));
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
        };
        page.reload(cx);
        page
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle.connector_settings().await;
            let grants = handle.connector_grants();
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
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
                            if page.snapshot.is_none() {
                                page.fill_inputs(&snapshot, cx);
                            }
                            page.snapshot = Some(snapshot);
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

    fn apply(&mut self, command: app::ConnectorSettingsCommand, cx: &mut Context<Self>) {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return;
        };
        let revision = snapshot.revision().clone();
        let handle = self.app_state.read(cx).handle().clone();
        self.notice = None;
        cx.spawn(async move |this, cx| {
            let result = handle.apply_connector_command(revision, command).await;
            let grants = handle.connector_grants();
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    if let Ok(grants) = grants {
                        page.grants = grants;
                    }
                    match result {
                        Ok(snapshot) => {
                            page.snapshot = Some(snapshot);
                            page.notice = Some(t!("connectors.saved").into_owned());
                        }
                        Err(error) => {
                            ErrorCenter::report("settings.connectors", error, cx);
                            page.reload(cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(crate) fn open_add_connector(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let form = cx.new(|cx| AddConnectorDialog::new(page, window, cx));
        window.open_dialog(cx, move |dialog, window, cx| {
            let import_form = form.clone();
            let add_form = form.clone();
            styled_dialog(
                closable_dialog(
                    dialog
                        .title(t!("connectors.mcp.add_title").into_owned())
                        .child(form.clone())
                        .footer(dialog_footer(
                            DialogFooter::new()
                                .child(
                                    action_button("connector-import", true, cx)
                                        .outline()
                                        .label(t!("connectors.mcp.import"))
                                        .on_click(move |_, window, cx| {
                                            import_form.update(cx, |form, cx| {
                                                form.import_json(window, cx);
                                            });
                                        }),
                                )
                                .child(div().flex_1())
                                .child(
                                    action_button("connector-add-cancel", true, cx)
                                        .outline()
                                        .label(t!("shell.action.cancel"))
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    action_button("connector-add-confirm", true, cx)
                                        .primary()
                                        .label(t!("connectors.mcp.add_confirm"))
                                        .on_click(move |_, window, cx| {
                                            add_form.update(cx, |form, cx| {
                                                form.submit(window, cx);
                                            });
                                        }),
                                ),
                            cx,
                        )),
                ),
                460.,
                window,
                cx,
            )
        });
    }

    fn test_server(&mut self, id: app::McpServerId, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let started =
            handle.start_connector_operation(app::ConnectorOperation::McpTest { server: id });
        match started {
            Ok(task) => {
                cx.spawn(async move |this, cx| {
                    let result = task.result().await;
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |_, cx| match result {
                            Ok(app::ConnectorOperationResult::McpTest(report)) => {
                                logging::info!(
                                    tools = report.tools().len(),
                                    action = "connectors.test",
                                    "connector test completed"
                                );
                            }
                            Ok(_) => {
                                logging::warn!(action = "connectors.test", "unexpected test result")
                            }
                            Err(error) => ErrorCenter::report("settings.connectors", error, cx),
                        });
                    }
                })
                .detach();
            }
            Err(error) => ErrorCenter::report("settings.connectors", error, cx),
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
        let Some(snapshot) = self.snapshot.as_ref() else {
            return;
        };
        let revision = snapshot.revision().clone();
        let handle = self.app_state.read(cx).handle().clone();
        let page = cx.entity();
        let title = t!("connectors.mcp.delete_title", name = server.name.clone()).into_owned();
        window.open_alert_dialog(cx, move |alert, window, cx| {
            let page = page.clone();
            let handle = handle.clone();
            let revision = revision.clone();
            styled_alert(
                alert
                    .title(title.clone())
                    .description(t!("connectors.mcp.delete_body").into_owned())
                    .confirm()
                    .footer(confirm_footer(
                        t!("settings.cancel"),
                        t!("local_models.delete.confirm"),
                        true,
                        cx,
                    ))
                    .on_ok(move |_, _, cx| {
                        let page = page.clone();
                        let handle = handle.clone();
                        let revision = revision.clone();
                        let server = id;
                        cx.spawn(async move |cx| {
                            let result = handle
                                .apply_connector_command(
                                    revision,
                                    app::ConnectorSettingsCommand::RemoveMcpServer { server },
                                )
                                .await;
                            match result {
                                Ok(_) => page.update(cx, |page, cx| page.reload(cx)),
                                Err(error) => {
                                    cx.update(|cx| {
                                        ErrorCenter::report("settings.connectors", error, cx)
                                    });
                                }
                            }
                        })
                        .detach();
                        true
                    }),
                440.,
                window,
                cx,
            )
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
                            .child(server_status(server.enabled, cx)),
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
                                action_button(format!("connector-test-{id}"), true, cx)
                                    .outline()
                                    .label(t!("connectors.mcp.test"))
                                    .on_click(cx.listener({
                                        let id = server.id.clone();
                                        move |this, _, _, cx| {
                                            if let Some(server) = app::mcp_server_id_from_host(&id)
                                            {
                                                this.test_server(server, cx);
                                            }
                                        }
                                    })),
                            )
                            .child(
                                action_button(format!("connector-delete-{id}"), true, cx)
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
                detail_rows()
                    .child(detail_row(
                        t!("connectors.mcp.kind"),
                        transport_label(&server.transport),
                        cx,
                    ))
                    .when(!target.is_empty(), |view| {
                        view.child(detail_row(t!("connectors.mcp.target"), target, cx))
                    })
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
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(field_label(t!("connectors.mcp.authorization"), cx))
                    .when(grant_labels.is_empty(), |view| {
                        view.child(caption(t!("connectors.mcp.unauthorized"), cx))
                    })
                    .children(grant_labels.into_iter().map(|label| caption(label, cx))),
            )
            .child(caption(t!("connectors.mcp.next_turn_hint"), cx))
            .into_any_element()
    }

    fn render_servers(&self, servers: &[app::McpServerView], cx: &mut Context<Self>) -> AnyElement {
        let selected = self
            .selected
            .as_deref()
            .and_then(|id| servers.iter().find(|server| server.id == id));
        let mut rows = v_flex().w_full();
        for server in servers {
            let id = server.id.clone();
            let is_selected = self.selected.as_deref() == Some(id.as_str());
            rows = rows.child(
                focusable_row(
                    table_row(format!("connector-server-{id}"), is_selected, cx),
                    server.name.clone(),
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selected = Some(id.clone());
                    cx.notify();
                }))
                .child(
                    typography(
                        div().flex_1().min_w_0(),
                        TypographyRole::Control,
                        cx.global::<AppTheme>().style.default_size,
                        cx,
                    )
                    .child(server.name.clone()),
                )
                .child(
                    div()
                        .w(px(160.))
                        .flex_shrink_0()
                        .child(caption(transport_label(&server.transport), cx)),
                )
                .child(
                    div()
                        .w(px(120.))
                        .flex_shrink_0()
                        .child(server_status(server.enabled, cx)),
                )
                .test_support(),
            );
        }
        v_flex()
            .w_full()
            .min_w_0()
            .gap_4()
            .when(servers.is_empty(), |view| {
                view.child(caption(t!("connectors.mcp.empty"), cx))
            })
            .when(!servers.is_empty(), |view| {
                view.child(
                    table_surface(cx)
                        .child(
                            table_head(cx)
                                .child(
                                    table_head_cell(None, true, cx)
                                        .child(t!("connectors.mcp.name")),
                                )
                                .child(
                                    table_head_cell(Some(px(160.)), false, cx)
                                        .child(t!("connectors.mcp.transport")),
                                )
                                .child(
                                    table_head_cell(Some(px(120.)), false, cx)
                                        .child(t!("models.media.status")),
                                ),
                        )
                        .child(rows),
                )
            })
            .when_some(selected, |view, server| {
                view.child(self.render_server_details(server, cx))
            })
            .into_any_element()
    }

    fn render_teams(
        &self,
        teams: &BTreeMap<String, app::RemoteTeamView>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
                                    cx.global::<AppTheme>().style.default_size,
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
                            .child(server_status(enabled, cx))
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
        v_flex()
            .w_full()
            .min_w_0()
            .when(teams.is_empty(), |view| {
                view.child(caption(t!("connectors.a2a.empty"), cx))
            })
            .when(!teams.is_empty(), |view| view.child(rows))
            .into_any_element()
    }
}

fn server_status(enabled: bool, cx: &App) -> Div {
    let theme = cx.global::<AppTheme>();
    h_flex()
        .gap_1p5()
        .items_center()
        .child(div().size(px(6.)).rounded_full().bg(if enabled {
            theme.colors.status.success
        } else {
            theme.colors.text.muted
        }))
        .child(caption(
            if enabled {
                t!("connectors.mcp.running")
            } else {
                t!("connectors.mcp.stopped")
            },
            cx,
        ))
}

impl Render for ConnectorsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return v_flex()
                .w_full()
                .gap_5()
                .child(page_header(t!("settings.section.connectors"), None, cx))
                .child(caption(t!("connectors.loading"), cx))
                .into_any_element();
        };
        let view = snapshot.view();
        let browser = view.browser.clone();
        let search = view.web_search.clone();
        let fetch = view.web_fetch.clone();
        let add_button = action_button("connector-add", true, cx)
            .primary()
            .icon(Icon::new(IconName::Plus))
            .label(t!("connectors.mcp.add"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_add_connector(window, cx);
            }));
        let mcp_card = settings_card(cx)
            .child(card_header(t!("connectors.mcp.title"), None, None, cx))
            .child(self.render_servers(&view.mcp_servers, cx));
        let teams_card = settings_card(cx)
            .child(card_header(t!("connectors.a2a.title"), None, None, cx))
            .child(self.render_teams(&view.remote_teams, cx));
        let browser_card = settings_card(cx)
            .child(card_header(t!("connectors.browser.title"), None, None, cx))
            .child(field(
                t!("connectors.browser.path"),
                input_field(&self.browser_path, true, false, window, cx)
                    .aria_label(t!("connectors.browser.path").into_owned()),
                cx,
            ))
            .when_some(browser.executable_path, |card, path| {
                card.child(caption(path.display().to_string(), cx))
            })
            .child(
                form_actions(cx).child(
                    action_button("connector-browser-save", true, cx)
                        .primary()
                        .label(t!("doc.action.save"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let path = this.browser_path.read(cx).value().trim().to_owned();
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
            );
        let search_card = settings_card(cx)
            .child(card_header(
                t!("connectors.web_search.title"),
                None,
                None,
                cx,
            ))
            .child(field(
                t!("connectors.web_search.provider"),
                select_style(
                    Select::new(&self.search_provider)
                        .w_full()
                        .accessibility_label(t!("connectors.web_search.provider").into_owned()),
                    control_size(cx),
                    true,
                    cx,
                ),
                cx,
            ))
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap_3()
                    .child(
                        div().flex_1().min_w_0().child(field(
                            t!("connectors.web_search.max_results"),
                            input_field(&self.search_max, true, false, window, cx)
                                .aria_label(t!("connectors.web_search.max_results").into_owned()),
                            cx,
                        )),
                    )
                    .child(
                        div().flex_1().min_w_0().child(field(
                            t!("connectors.web_search.timeout"),
                            input_field(&self.search_timeout, true, false, window, cx)
                                .aria_label(t!("connectors.web_search.timeout").into_owned()),
                            cx,
                        )),
                    ),
            )
            .child(field(
                t!("connectors.web_search.deepseek_key"),
                input_field(&self.search_deepseek_key, true, false, window, cx)
                    .mask_toggle()
                    .aria_label(t!("connectors.web_search.deepseek_key").into_owned()),
                cx,
            ))
            .child(field(
                t!("connectors.web_search.tavily_key"),
                input_field(&self.search_tavily_key, true, false, window, cx)
                    .mask_toggle()
                    .aria_label(t!("connectors.web_search.tavily_key").into_owned()),
                cx,
            ))
            .child(caption(
                format!(
                    "{} · {} · {} · {}",
                    search.provider,
                    search.max_results,
                    search.timeout_ms,
                    if search.deepseek_configured {
                        t!("connectors.web_search.deepseek_ready")
                    } else {
                        t!("connectors.web_search.deepseek_missing")
                    }
                ),
                cx,
            ))
            .child(
                form_actions(cx).child(
                    action_button("connector-search-save", true, cx)
                        .primary()
                        .label(t!("doc.action.save"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let Ok(max_results) = this.search_max.read(cx).value().parse::<u8>()
                            else {
                                ErrorCenter::report("settings.connectors", invalid_config(), cx);
                                return;
                            };
                            let Ok(timeout_ms) =
                                this.search_timeout.read(cx).value().parse::<u64>()
                            else {
                                ErrorCenter::report("settings.connectors", invalid_config(), cx);
                                return;
                            };
                            let deepseek = this.search_deepseek_key.read(cx).value().to_string();
                            let tavily = this.search_tavily_key.read(cx).value().to_string();
                            this.apply(
                                app::ConnectorSettingsCommand::ReplaceWebSearch {
                                    provider: this
                                        .search_provider
                                        .read(cx)
                                        .selected_value()
                                        .cloned()
                                        .unwrap_or_else(|| "duckduckgo".to_owned()),
                                    max_results,
                                    timeout_ms,
                                    deepseek_api_key: (!deepseek.is_empty()).then_some(deepseek),
                                    tavily_api_key: (!tavily.is_empty()).then_some(tavily),
                                },
                                cx,
                            );
                        })),
                ),
            );
        let fetch_card = settings_card(cx)
            .child(card_header(
                t!("connectors.web_fetch.title"),
                None,
                None,
                cx,
            ))
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap_3()
                    .child(
                        div().flex_1().min_w_0().child(field(
                            t!("connectors.web_fetch.max_chars"),
                            input_field(&self.fetch_chars, true, false, window, cx)
                                .aria_label(t!("connectors.web_fetch.max_chars").into_owned()),
                            cx,
                        )),
                    )
                    .child(
                        div().flex_1().min_w_0().child(field(
                            t!("connectors.web_fetch.timeout"),
                            input_field(&self.fetch_timeout, true, false, window, cx)
                                .aria_label(t!("connectors.web_fetch.timeout").into_owned()),
                            cx,
                        )),
                    ),
            )
            .child(field(
                t!("connectors.web_fetch.network"),
                select_style(
                    Select::new(&self.fetch_network)
                        .w_full()
                        .accessibility_label(t!("connectors.web_fetch.network").into_owned()),
                    control_size(cx),
                    true,
                    cx,
                ),
                cx,
            ))
            .child(caption(
                format!(
                    "{} · {} ms · {}",
                    fetch.max_chars,
                    fetch.timeout_ms,
                    network_label(&fetch.network)
                ),
                cx,
            ))
            .child(
                form_actions(cx).child(
                    action_button("connector-fetch-save", true, cx)
                        .primary()
                        .label(t!("doc.action.save"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let Ok(max_chars) = this.fetch_chars.read(cx).value().parse::<usize>()
                            else {
                                ErrorCenter::report("settings.connectors", invalid_config(), cx);
                                return;
                            };
                            let Ok(timeout_ms) = this.fetch_timeout.read(cx).value().parse::<u64>()
                            else {
                                ErrorCenter::report("settings.connectors", invalid_config(), cx);
                                return;
                            };
                            this.apply(
                                app::ConnectorSettingsCommand::ReplaceWebFetch {
                                    max_chars,
                                    timeout_ms,
                                    network: this
                                        .fetch_network
                                        .read(cx)
                                        .selected_value()
                                        .cloned()
                                        .unwrap_or_else(|| "direct".to_owned()),
                                },
                                cx,
                            );
                        })),
                ),
            );
        v_flex()
            .w_full()
            .min_w_0()
            .gap_5()
            .child(page_header(
                t!("settings.section.connectors"),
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
                    typography(
                        div(),
                        TypographyRole::Caption,
                        cx.global::<AppTheme>().style.default_size,
                        cx,
                    )
                    .text_color(cx.global::<AppTheme>().colors.status.success)
                    .child(notice.clone()),
                )
            })
            .into_any_element()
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

    use app::test_support::TestAppHarness;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, Role, TestAppContext};
    use theme::{ThemePreference, ThemeRegistry};

    use super::ConnectorsPage;
    use crate::state::AppState;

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
        let first_name = first.name.clone();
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
            window.press("space", cx);
            assert_eq!(page.read(cx).selected.as_deref(), Some(second.as_str()));

            let row_id = format!("connector-server-{first}");
            let row = window.find(row_id.clone());
            assert_eq!(row.role(), Some(Role::Button));
            assert_eq!(row.label(), Some(first_name.as_str()));
            window.click(row_id, cx);
            assert_eq!(page.read(cx).selected.as_deref(), Some(first.as_str()));
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }
}
