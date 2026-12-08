use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::label::Label;
use gpui_kit::component::{Selectable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::state::AppState;

pub struct ConnectorsPage {
    app_state: Entity<AppState>,
    snapshot: Option<app::ConnectorSettingsSnapshot>,
    name: Entity<InputState>,
    transport_http: bool,
    command: Entity<InputState>,
    args: Entity<InputState>,
    cwd: Entity<InputState>,
    env: Entity<InputState>,
    url: Entity<InputState>,
    headers: Entity<InputState>,
    import: Entity<TextareaState>,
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
    error: Option<app::AppError>,
}

impl ConnectorsPage {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx));
        let command = cx.new(|cx| InputState::new(window, cx));
        let args = cx.new(|cx| InputState::new(window, cx));
        let cwd = cx.new(|cx| InputState::new(window, cx));
        let env = cx.new(|cx| InputState::new(window, cx));
        let url = cx.new(|cx| InputState::new(window, cx));
        let headers = cx.new(|cx| InputState::new(window, cx));
        let import = cx.new(|cx| TextareaState::new(window, cx));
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
            name,
            transport_http: false,
            command,
            args,
            cwd,
            env,
            url,
            headers,
            import,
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
            error: None,
        };
        page.reload(cx);
        page
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle.connector_settings().await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    match result {
                        Ok(snapshot) => page.snapshot = Some(snapshot),
                        Err(error) => page.error = Some(error),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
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
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    match result {
                        Ok(snapshot) => {
                            page.snapshot = Some(snapshot);
                            page.notice = Some(t!("connectors.saved").into_owned());
                        }
                        Err(error) => {
                            page.error = Some(error);
                            page.reload(cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn save_server(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().to_string();
        if name.trim().is_empty() {
            self.error = Some(app::AppError::new(app::ErrorCode::from_static(
                "connectors.invalid_config",
            )));
            cx.notify();
            return;
        }
        let transport = if self.transport_http {
            app::McpTransportInput::streamable_http(
                self.url.read(cx).value().to_string(),
                parse_pairs(&self.headers.read(cx).value()),
            )
        } else {
            app::McpTransportInput::stdio(
                self.command.read(cx).value().to_string(),
                self.args
                    .read(cx)
                    .value()
                    .lines()
                    .filter(|line| !line.trim().is_empty())
                    .map(|line| line.trim().to_owned())
                    .collect(),
                parse_pairs(&self.env.read(cx).value()),
                None,
            )
        };
        self.apply(
            app::ConnectorSettingsCommand::UpsertMcpServer {
                server: app::McpServerInput::new(name, transport),
            },
            cx,
        );
    }

    fn import_servers(&mut self, cx: &mut Context<Self>) {
        let source = self.import.read(cx).value().to_string();
        self.apply(
            app::ConnectorSettingsCommand::ImportMcpServers { source },
            cx,
        );
    }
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

impl Render for ConnectorsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return v_flex()
                .gap_2()
                .child(Label::new(t!("settings.section.connectors")).text_2xl())
                .when_some(self.error.as_ref(), |view, error| {
                    view.child(
                        Label::new(crate::i18n::localize_error(error).message)
                            .text_xs()
                            .text_color(cx.theme().danger),
                    )
                })
                .into_any_element();
        };
        let view = snapshot.view().clone();
        let servers = view.mcp_servers.clone();
        let teams = view.remote_teams.clone();
        let browser = view.browser.clone();
        let search = view.web_search.clone();
        let fetch = view.web_fetch.clone();
        v_flex()
            .gap_3()
            .child(Label::new(t!("settings.section.connectors")).text_2xl())
            .child(Label::new(t!("connectors.mcp.title")).text_sm())
            .child(
                v_flex()
                    .gap_1()
                    .children(servers.into_iter().map(|server| {
                        let id = server.id.clone();
                        let enabled = server.enabled;
                        let name = server.name.clone();
                        v_flex()
                            .gap_1()
                            .p_2()
                            .border_1()
                            .border_color(cx.theme().border)
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(Label::new(server.name.clone()).text_sm())
                                    .child(Label::new(server.transport.clone()).text_xs())
                                    .child(
                                        Label::new(if enabled {
                                            t!("connectors.mcp.running")
                                        } else {
                                            t!("connectors.mcp.stopped")
                                        })
                                        .text_xs(),
                                    )
                                    .child(
                                        Checkbox::new(format!("connector-enabled-{id}"))
                                            .label(t!("connectors.mcp.enabled").into_owned())
                                            .checked(enabled)
                                            .on_click(cx.listener({
                                                let id = id.clone();
                                                move |this, checked, _, cx| {
                                                    if let Some(server) =
                                                        app::mcp_server_id_from_host(&id)
                                                    {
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
                                    .child(
                                        Button::new(format!("connector-delete-{id}"))
                                            .ghost()
                                            .compact()
                                            .label(t!("connectors.mcp.delete_title", name = name.clone()))
                                            .on_click(cx.listener({
                                                let id = id.clone();
                                                let name = name.clone();
                                                move |this, _, window, cx| {
                                                    let Some(server) =
                                                        app::mcp_server_id_from_host(&id)
                                                    else {
                                                        return;
                                                    };
                                                    let Some(snapshot) = this.snapshot.as_ref()
                                                    else {
                                                        return;
                                                    };
                                                    let revision = snapshot.revision().clone();
                                                    let handle = this
                                                        .app_state
                                                        .read(cx)
                                                        .handle()
                                                        .clone();
                                                    let title = t!("connectors.mcp.delete_title", name = name).into_owned();
                                                    window.open_alert_dialog(cx, move |alert, _, _| {
                                                        let handle = handle.clone();
                                                        let server = server;
                                                        let revision = revision.clone();
                                                        alert
                                                            .title(title.clone())
                                                            .description(t!("connectors.mcp.delete_body").into_owned())
                                                            .confirm()
                                                            .ok_text(t!("local_models.delete.confirm"))
                                                            .on_ok(move |_, _, cx| {
                                                                let handle = handle.clone();
                                                                let server = server;
                                                                let revision = revision.clone();
                                                                cx.spawn(async move |cx| {
                                                                    let result = handle.apply_connector_command(
                                                                        revision,
                                                                        app::ConnectorSettingsCommand::RemoveMcpServer { server },
                                                                    ).await;
                                                                    if let Err(error) = result {
                                                                        logging::warn!(reason = ?error, "mcp server removal failed");
                                                                        crate::i18n::notify_async_error(cx, &error);
                                                                    }
                                                                    cx.update(|cx| cx.refresh_windows());
                                                                })
                                                                .detach();
                                                                true
                                                            })
                                                    });
                                                }
                                            })),
                                    ),
                            )
                            .when_some(server.command.clone().or(server.url.clone()), |row, target| {
                                row.child(Label::new(target).text_xs())
                            })
                    })),
            )
            .child(Label::new(t!("connectors.mcp.add")).text_sm())
            .child(
                h_flex()
                    .gap_2()
                    .child(Input::new(&self.name))
                    .child(
                        Button::new("connector-transport-stdio")
                            .ghost()
                            .compact()
                            .label("stdio")
                            .when(!self.transport_http, |button| button.selected(true))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.transport_http = false;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("connector-transport-http")
                            .ghost()
                            .compact()
                            .label("Streamable HTTP")
                            .when(self.transport_http, |button| button.selected(true))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.transport_http = true;
                                cx.notify();
                            })),
                    ),
            )
            .child(if self.transport_http {
                v_flex()
                    .gap_2()
                    .child(Input::new(&self.url))
                    .child(Input::new(&self.headers))
                    .into_any_element()
            } else {
                v_flex()
                    .gap_2()
                    .child(Input::new(&self.command))
                    .child(Input::new(&self.args))
                    .child(Input::new(&self.cwd))
                    .child(Input::new(&self.env))
                    .into_any_element()
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("connector-save")
                            .primary()
                            .label(t!("connectors.mcp.add"))
                            .on_click(cx.listener(|this, _, _, cx| this.save_server(cx))),
                    )
                    .child(
                        Label::new(t!("connectors.mcp.next_turn_hint"))
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .child(Label::new(t!("connectors.mcp.import_json")).text_xs())
            .child(Textarea::new(&self.import).h(px(120.0)))
            .child(
                Button::new("connector-import")
                    .ghost()
                    .label(t!("connectors.mcp.import"))
                    .on_click(cx.listener(|this, _, _, cx| this.import_servers(cx))),
            )
            .child(Label::new(t!("connectors.a2a.title")).text_sm())
            .child(
                v_flex()
                    .gap_1()
                    .children(teams.into_iter().map(|(name, team)| {
                        h_flex()
                            .gap_2()
                            .child(Label::new(name.clone()).text_sm())
                            .child(Label::new(team.card_url.clone()).text_xs())
                            .child(
                                Button::new(format!("team-toggle-{name}"))
                                    .ghost()
                                    .compact()
                                    .label(if team.enabled {
                                        t!("connectors.a2a.disconnect")
                                    } else {
                                        t!("connectors.a2a.connect")
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.apply(
                                            app::ConnectorSettingsCommand::SetRemoteTeamEnabled {
                                                name: name.clone(),
                                                enabled: !team.enabled,
                                            },
                                            cx,
                                        );
                                    })),
                            )
                            .into_any_element()
                    })),
            )
            .child(Label::new(t!("connectors.browser.title")).text_sm())
            .child(
                h_flex()
                    .gap_2()
                    .child(Input::new(&self.browser_path))
                    .child(
                        Button::new("connector-browser-save")
                            .ghost()
                            .label(t!("doc.action.save"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let path = this.browser_path.read(cx).value().to_string();
                                this.apply(
                                    app::ConnectorSettingsCommand::ReplaceBrowser {
                                        executable_path: if path.trim().is_empty() {
                                            None
                                        } else {
                                            Some(path.trim().into())
                                        },
                                    },
                                    cx,
                                );
                            })),
                    ),
            )
            .when_some(browser.executable_path, |view, path| {
                view.child(Label::new(path.display().to_string()).text_xs())
            })
            .child(Label::new(t!("connectors.web_search.title")).text_sm())
            .child(
                h_flex()
                    .gap_2()
                    .child(Input::new(&self.search_provider))
                    .child(Input::new(&self.search_max))
                    .child(Input::new(&self.search_timeout))
                    .child(Input::new(&self.search_deepseek_key).mask_toggle())
                    .child(Input::new(&self.search_tavily_key).mask_toggle())
                    .child(
                        Button::new("connector-search-save")
                            .ghost()
                            .label(t!("doc.action.save"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let Ok(max_results) =
                                    this.search_max.read(cx).value().parse::<u8>()
                                else {
                                    return;
                                };
                                let Ok(timeout_ms) =
                                    this.search_timeout.read(cx).value().parse::<u64>()
                                else {
                                    return;
                                };
                                let deepseek = this
                                    .search_deepseek_key
                                    .read(cx)
                                    .value()
                                    .to_string();
                                let tavily =
                                    this.search_tavily_key.read(cx).value().to_string();
                                this.apply(
                                    app::ConnectorSettingsCommand::ReplaceWebSearch {
                                        provider: this
                                            .search_provider
                                            .read(cx)
                                            .value()
                                            .to_string(),
                                        max_results,
                                        timeout_ms,
                                        deepseek_api_key: (!deepseek.is_empty())
                                            .then_some(deepseek),
                                        tavily_api_key: (!tavily.is_empty())
                                            .then_some(tavily),
                                    },
                                    cx,
                                );
                            })),
                    ),
            )
            .child(
                Label::new(format!(
                    "{} · {} · {} {}",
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
                    .child(Input::new(&self.fetch_chars))
                    .child(Input::new(&self.fetch_timeout))
                    .child(Input::new(&self.fetch_network))
                    .child(
                        Button::new("connector-fetch-save")
                            .ghost()
                            .label(t!("doc.action.save"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let Ok(max_chars) =
                                    this.fetch_chars.read(cx).value().parse::<usize>()
                                else {
                                    return;
                                };
                                let Ok(timeout_ms) =
                                    this.fetch_timeout.read(cx).value().parse::<u64>()
                                else {
                                    return;
                                };
                                this.apply(
                                    app::ConnectorSettingsCommand::ReplaceWebFetch {
                                        max_chars,
                                        timeout_ms,
                                        network: this
                                            .fetch_network
                                            .read(cx)
                                            .value()
                                            .to_string(),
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
                view.child(Label::new(notice.clone()).text_xs())
            })
            .when_some(self.error.as_ref(), |view, error| {
                view.child(
                    Label::new(crate::i18n::localize_error(error).message)
                        .text_xs()
                        .text_color(cx.theme().danger),
                )
            })
            .into_any_element()
    }
}
