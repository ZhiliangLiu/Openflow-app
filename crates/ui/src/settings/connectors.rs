use gpui_kit::assets::IconName;
use std::collections::BTreeMap;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::label::Label;
use gpui_kit::component::{Icon, Selectable, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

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
    transport_http: bool,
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
            transport_http: false,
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .gap_2()
            .child(Label::new(t!("connectors.mcp.name")).text_sm())
            .child(Input::new(&self.name))
            .child(Label::new(t!("connectors.mcp.transport")).text_sm())
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("connector-transport-stdio")
                            .ghost()
                            .with_size(control_size(cx))
                            .label(t!("connectors.mcp.transport_stdio"))
                            .when(!self.transport_http, |button| button.selected(true))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.transport_http = false;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("connector-transport-http")
                            .ghost()
                            .with_size(control_size(cx))
                            .label(t!("connectors.mcp.transport_http"))
                            .when(self.transport_http, |button| button.selected(true))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.transport_http = true;
                                cx.notify();
                            })),
                    ),
            )
            .when(self.transport_http, |form| {
                form.child(Label::new(t!("connectors.mcp.service_url")).text_sm())
                    .child(Input::new(&self.url))
                    .child(Label::new(t!("connectors.mcp.request_headers")).text_sm())
                    .child(Input::new(&self.headers))
            })
            .when(!self.transport_http, |form| {
                form.child(Label::new(t!("connectors.mcp.command")).text_sm())
                    .child(Input::new(&self.command))
                    .child(Label::new(t!("connectors.mcp.arguments")).text_sm())
                    .child(Input::new(&self.args))
                    .child(Label::new(t!("connectors.mcp.working_directory")).text_sm())
                    .child(Input::new(&self.cwd))
                    .child(Label::new(t!("connectors.mcp.environment")).text_sm())
                    .child(Input::new(&self.env))
            })
            .child(Label::new(t!("connectors.mcp.import_json")).text_sm())
            .child(Textarea::new(&self.import).h(px(120.0)))
            .child(
                Label::new(t!("connectors.mcp.next_turn_hint"))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("connector-import")
                            .ghost()
                            .with_size(control_size(cx))
                            .label(t!("connectors.mcp.import"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.import_json(window, cx)),
                            ),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("connector-add-cancel")
                            .outline()
                            .with_size(control_size(cx))
                            .label(t!("shell.action.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("connector-add-confirm")
                            .primary()
                            .with_size(control_size(cx))
                            .label(t!("connectors.mcp.add_confirm"))
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    ),
            )
    }
}

pub struct ConnectorsPage {
    app_state: Entity<AppState>,
    snapshot: Option<app::ConnectorSettingsSnapshot>,
    grants: Vec<app::ConnectorGrant>,
    selected: Option<String>,
    browser_path: Entity<InputState>,
    search_provider: Entity<InputState>,
    search_max: Entity<InputState>,
    search_timeout: Entity<InputState>,
    search_deepseek_key: Entity<InputState>,
    search_tavily_key: Entity<InputState>,
    fetch_chars: Entity<InputState>,
    fetch_timeout: Entity<InputState>,
    fetch_network: Entity<InputState>,
    notice: Option<String>,
}

impl ConnectorsPage {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let browser_path = cx.new(|cx| InputState::new(window, cx));
        let search_provider = cx.new(|cx| InputState::new(window, cx));
        let search_max = cx.new(|cx| InputState::new(window, cx));
        let search_timeout = cx.new(|cx| InputState::new(window, cx));
        let search_deepseek_key = cx.new(|cx| InputState::new(window, cx).masked(true));
        let search_tavily_key = cx.new(|cx| InputState::new(window, cx).masked(true));
        let fetch_chars = cx.new(|cx| InputState::new(window, cx));
        let fetch_timeout = cx.new(|cx| InputState::new(window, cx));
        let fetch_network = cx.new(|cx| InputState::new(window, cx));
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
        set_input_text(&self.search_provider, view.web_search.provider.clone(), cx);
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
        set_input_text(&self.fetch_network, view.web_fetch.network.clone(), cx);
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
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title(t!("connectors.mcp.add_title"))
                .child(form.clone())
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
        window.open_alert_dialog(cx, move |alert, _, _| {
            let page = page.clone();
            let handle = handle.clone();
            let revision = revision.clone();
            alert
                .title(title.clone())
                .description(t!("connectors.mcp.delete_body").into_owned())
                .confirm()
                .ok_text(t!("local_models.delete.confirm"))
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
        v_flex()
            .gap_2()
            .p_3()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(Label::new(server.name.clone()).text_sm().flex_1())
                    .child(
                        Label::new(if server.enabled {
                            t!("connectors.mcp.running")
                        } else {
                            t!("connectors.mcp.stopped")
                        })
                        .text_xs()
                        .text_color(if server.enabled {
                            cx.theme().success
                        } else {
                            cx.theme().muted_foreground
                        }),
                    ),
            )
            .child(detail_line(
                t!("connectors.mcp.kind").into_owned(),
                transport_label(&server.transport),
                cx,
            ))
            .when(!target.is_empty(), |view| {
                view.child(detail_line(
                    t!("connectors.mcp.target").into_owned(),
                    target,
                    cx,
                ))
            })
            .when_some(server.cwd.clone(), |view, cwd| {
                view.child(detail_line(
                    t!("connectors.mcp.working_directory").into_owned(),
                    cwd.display().to_string(),
                    cx,
                ))
            })
            .when(!environment.is_empty(), |view| {
                view.child(detail_line(
                    t!("connectors.mcp.environment").into_owned(),
                    environment,
                    cx,
                ))
            })
            .when(!headers.is_empty(), |view| {
                view.child(detail_line(
                    t!("connectors.mcp.request_headers").into_owned(),
                    headers,
                    cx,
                ))
            })
            .when_some(server.bundle_id.clone(), |view, bundle| {
                view.child(detail_line(
                    t!("connectors.mcp.bundle").into_owned(),
                    bundle,
                    cx,
                ))
            })
            .child(
                v_flex()
                    .gap_1()
                    .child(Label::new(t!("connectors.mcp.authorization")).text_xs())
                    .when(grant_labels.is_empty(), |view| {
                        view.child(
                            Label::new(t!("connectors.mcp.unauthorized"))
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        )
                    })
                    .children(
                        grant_labels
                            .into_iter()
                            .map(|label| Label::new(label).text_xs()),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Checkbox::new(format!("connector-enabled-{id}"))
                            .label(t!("connectors.mcp.enabled").into_owned())
                            .checked(server.enabled)
                            .on_click(cx.listener({
                                let id = server.id.clone();
                                move |this, checked, _, cx| {
                                    if let Some(server) = app::mcp_server_id_from_host(&id) {
                                        this.apply(
                                            app::ConnectorSettingsCommand::SetMcpServerEnabled {
                                                server,
                                                enabled: *checked,
                                            },
                                            cx,
                                        );
                                    }
                                }
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new(format!("connector-test-{id}"))
                            .ghost()
                            .with_size(control_size(cx))
                            .label(t!("connectors.mcp.test"))
                            .on_click(cx.listener({
                                let id = server.id.clone();
                                move |this, _, _, cx| {
                                    if let Some(server) = app::mcp_server_id_from_host(&id) {
                                        this.test_server(server, cx);
                                    }
                                }
                            })),
                    )
                    .child(
                        Button::new(format!("connector-delete-{id}"))
                            .danger()
                            .with_size(control_size(cx))
                            .label(t!("connectors.mcp.delete"))
                            .on_click(cx.listener({
                                let server = server.clone();
                                move |this, _, window, cx| {
                                    this.delete_server(server.clone(), window, cx);
                                }
                            })),
                    ),
            )
            .child(
                Label::new(t!("connectors.mcp.next_turn_hint"))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            )
            .into_any_element()
    }

    fn render_servers(&self, servers: &[app::McpServerView], cx: &mut Context<Self>) -> AnyElement {
        let selected = self
            .selected
            .as_deref()
            .and_then(|id| servers.iter().find(|server| server.id == id));
        v_flex()
            .gap_2()
            .when(servers.is_empty(), |view| {
                view.child(
                    Label::new(t!("connectors.mcp.empty"))
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                )
            })
            .child(v_flex().gap_1().children(servers.iter().map(|server| {
                let id = server.id.clone();
                let is_selected = self.selected.as_deref() == Some(id.as_str());
                Button::new(format!("connector-server-{id}"))
                    .ghost()
                    .w_full()
                    .justify_start()
                    .with_size(control_size(cx))
                    .selected(is_selected)
                    .accessibility_label(server.name.clone())
                    .on_click(cx.listener({
                        let id = id.clone();
                        move |this, _, _, cx| {
                            this.selected = Some(id.clone());
                            cx.notify();
                        }
                    }))
                    .child(
                        h_flex()
                            .w_full()
                            .gap_3()
                            .items_center()
                            .child(Label::new(server.name.clone()).text_sm())
                            .child(
                                Label::new(transport_label(&server.transport))
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            )
                            .child(div().flex_1())
                            .child(
                                Label::new(if server.enabled {
                                    t!("connectors.mcp.running")
                                } else {
                                    t!("connectors.mcp.stopped")
                                })
                                .text_xs()
                                .text_color(if server.enabled {
                                    cx.theme().success
                                } else {
                                    cx.theme().muted_foreground
                                }),
                            ),
                    )
            })))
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
        v_flex()
            .gap_1()
            .when(teams.is_empty(), |view| {
                view.child(
                    Label::new(t!("connectors.a2a.empty"))
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                )
            })
            .children(teams.iter().map(|(name, team)| {
                let name = name.clone();
                let enabled = team.enabled;
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(Label::new(name.clone()).text_sm())
                    .child(
                        Label::new(team.card_url.clone())
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .child(div().flex_1())
                    .child(
                        Label::new(if enabled {
                            t!("connectors.a2a.online")
                        } else {
                            t!("connectors.a2a.offline")
                        })
                        .text_xs()
                        .text_color(if enabled {
                            cx.theme().success
                        } else {
                            cx.theme().muted_foreground
                        }),
                    )
                    .child(
                        Button::new(format!("team-toggle-{name}"))
                            .ghost()
                            .with_size(control_size(cx))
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
                    )
                    .into_any_element()
            }))
            .into_any_element()
    }
}

fn detail_line(label: String, value: String, cx: &Context<ConnectorsPage>) -> AnyElement {
    h_flex()
        .gap_2()
        .items_start()
        .child(
            Label::new(label)
                .text_xs()
                .text_color(cx.theme().muted_foreground),
        )
        .child(Label::new(value).text_xs())
        .into_any_element()
}

impl Render for ConnectorsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return v_flex()
                .gap_2()
                .child(
                    Label::new(t!("connectors.loading"))
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                )
                .into_any_element();
        };
        let view = snapshot.view();
        let browser = view.browser.clone();
        let search = view.web_search.clone();
        let fetch = view.web_fetch.clone();
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(Label::new(t!("connectors.mcp.title")).text_sm().flex_1())
                    .child(
                        Button::new("connector-add")
                            .with_size(control_size(cx))
                            .icon(Icon::new(IconName::Plus))
                            .label(t!("connectors.mcp.add"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_add_connector(window, cx)
                            })),
                    ),
            )
            .child(self.render_servers(&view.mcp_servers, cx))
            .child(Label::new(t!("connectors.a2a.title")).text_sm())
            .child(self.render_teams(&view.remote_teams, cx))
            .child(Label::new(t!("connectors.browser.title")).text_sm())
            .child(
                h_flex()
                    .gap_2()
                    .child(Label::new(t!("connectors.browser.path")).text_xs())
                    .child(Input::new(&self.browser_path))
                    .child(
                        Button::new("connector-browser-save")
                            .ghost()
                            .with_size(control_size(cx))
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
            )
            .when_some(browser.executable_path, |view, path| {
                view.child(
                    Label::new(path.display().to_string())
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                )
            })
            .child(Label::new(t!("connectors.web_search.title")).text_sm())
            .child(
                h_flex()
                    .gap_2()
                    .child(Label::new(t!("connectors.web_search.provider")).text_xs())
                    .child(Input::new(&self.search_provider))
                    .child(Label::new(t!("connectors.web_search.max_results")).text_xs())
                    .child(Input::new(&self.search_max))
                    .child(Label::new(t!("connectors.web_search.timeout")).text_xs())
                    .child(Input::new(&self.search_timeout))
                    .child(Label::new(t!("connectors.web_search.deepseek_key")).text_xs())
                    .child(Input::new(&self.search_deepseek_key).mask_toggle())
                    .child(Label::new(t!("connectors.web_search.tavily_key")).text_xs())
                    .child(Input::new(&self.search_tavily_key).mask_toggle())
                    .child(
                        Button::new("connector-search-save")
                            .ghost()
                            .with_size(control_size(cx))
                            .label(t!("doc.action.save"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let Ok(max_results) =
                                    this.search_max.read(cx).value().parse::<u8>()
                                else {
                                    ErrorCenter::report(
                                        "settings.connectors",
                                        invalid_config(),
                                        cx,
                                    );
                                    return;
                                };
                                let Ok(timeout_ms) =
                                    this.search_timeout.read(cx).value().parse::<u64>()
                                else {
                                    ErrorCenter::report(
                                        "settings.connectors",
                                        invalid_config(),
                                        cx,
                                    );
                                    return;
                                };
                                let deepseek =
                                    this.search_deepseek_key.read(cx).value().to_string();
                                let tavily = this.search_tavily_key.read(cx).value().to_string();
                                this.apply(
                                    app::ConnectorSettingsCommand::ReplaceWebSearch {
                                        provider: this.search_provider.read(cx).value().to_string(),
                                        max_results,
                                        timeout_ms,
                                        deepseek_api_key: (!deepseek.is_empty())
                                            .then_some(deepseek),
                                        tavily_api_key: (!tavily.is_empty()).then_some(tavily),
                                    },
                                    cx,
                                );
                            })),
                    ),
            )
            .child(
                Label::new(format!(
                    "{} · {} · {} · {}",
                    search.provider,
                    search.max_results,
                    search.timeout_ms,
                    if search.deepseek_configured {
                        t!("connectors.web_search.deepseek_ready")
                    } else {
                        t!("connectors.web_search.deepseek_missing")
                    }
                ))
                .text_xs()
                .text_color(cx.theme().muted_foreground),
            )
            .child(Label::new(t!("connectors.web_fetch.title")).text_sm())
            .child(
                h_flex()
                    .gap_2()
                    .child(Label::new(t!("connectors.web_fetch.max_chars")).text_xs())
                    .child(Input::new(&self.fetch_chars))
                    .child(Label::new(t!("connectors.web_fetch.timeout")).text_xs())
                    .child(Input::new(&self.fetch_timeout))
                    .child(Label::new(t!("connectors.web_fetch.network")).text_xs())
                    .child(Input::new(&self.fetch_network))
                    .child(
                        Button::new("connector-fetch-save")
                            .ghost()
                            .with_size(control_size(cx))
                            .label(t!("doc.action.save"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let Ok(max_chars) =
                                    this.fetch_chars.read(cx).value().parse::<usize>()
                                else {
                                    ErrorCenter::report(
                                        "settings.connectors",
                                        invalid_config(),
                                        cx,
                                    );
                                    return;
                                };
                                let Ok(timeout_ms) =
                                    this.fetch_timeout.read(cx).value().parse::<u64>()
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
                                        network: this.fetch_network.read(cx).value().to_string(),
                                    },
                                    cx,
                                );
                            })),
                    ),
            )
            .child(
                Label::new(format!(
                    "{} · {} ms · {}",
                    fetch.max_chars, fetch.timeout_ms, fetch.network
                ))
                .text_xs()
                .text_color(cx.theme().muted_foreground),
            )
            .when_some(self.notice.as_ref(), |view, notice| {
                view.child(
                    Label::new(notice.clone())
                        .text_xs()
                        .text_color(cx.theme().success),
                )
            })
            .into_any_element()
    }
}
