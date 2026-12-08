use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::{Disableable, Selectable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::state::AppState;

pub struct TextModelsPage {
    app_state: Entity<AppState>,
    settings: Option<app::TextProviderSettings>,
    selected: Option<String>,
    editing: Option<String>,
    provider_id: Entity<InputState>,
    provider_label: Entity<InputState>,
    provider_url: Entity<InputState>,
    provider_key: Entity<InputState>,
    protocol: app::Protocol,
    model_id: Entity<InputState>,
    model_label: Entity<InputState>,
    discovered: Vec<app::DiscoveredModel>,
    discovering: bool,
    notice: Option<String>,
    error: Option<app::AppError>,
}

impl TextModelsPage {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let provider_id = cx.new(|cx| InputState::new(window, cx));
        let provider_label = cx.new(|cx| InputState::new(window, cx));
        let provider_url = cx.new(|cx| InputState::new(window, cx));
        let provider_key = cx.new(|cx| InputState::new(window, cx).masked(true));
        let model_id = cx.new(|cx| InputState::new(window, cx));
        let model_label = cx.new(|cx| InputState::new(window, cx));
        let mut page = Self {
            app_state: app_state.clone(),
            settings: None,
            selected: None,
            editing: None,
            provider_id,
            provider_label,
            provider_url,
            provider_key,
            protocol: app::Protocol::OpenAiCompletions,
            model_id,
            model_label,
            discovered: Vec::new(),
            discovering: false,
            notice: None,
            error: None,
        };
        page.reload(cx);
        page
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle.text_provider_settings().await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    match result {
                        Ok(settings) => {
                            let selected_ok = page.selected.as_deref().is_some_and(|selected| {
                                settings
                                    .providers()
                                    .iter()
                                    .any(|entry| entry.config().id == selected)
                            });
                            if !selected_ok {
                                page.selected = settings
                                    .providers()
                                    .first()
                                    .map(|entry| entry.config().id.clone());
                            }
                            page.settings = Some(settings);
                        }
                        Err(error) => page.error = Some(error),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn clear_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.provider_id
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.provider_label
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.provider_url
            .update(cx, |input, cx| input.set_value("https://", window, cx));
        self.provider_key
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.protocol = app::Protocol::OpenAiCompletions;
        self.editing = None;
        self.discovered.clear();
        self.notice = None;
    }

    fn fill_form(
        &mut self,
        config: &app::ProviderConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.provider_id.update(cx, |input, cx| {
            input.set_value(config.id.clone(), window, cx);
        });
        self.provider_label.update(cx, |input, cx| {
            input.set_value(config.label.clone(), window, cx);
        });
        self.provider_url.update(cx, |input, cx| {
            input.set_value(config.api_url.to_string(), window, cx);
        });
        self.provider_key
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.protocol = config.protocol;
        self.editing = Some(config.id.clone());
        self.discovered.clear();
        self.notice = None;
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let id = self.provider_id.read(cx).value().trim().to_owned();
        let label = self.provider_label.read(cx).value().trim().to_owned();
        let url = self.provider_url.read(cx).value().trim().to_owned();
        let key = self.provider_key.read(cx).value().to_string();
        if id.is_empty() || label.is_empty() {
            self.error = Some(app::AppError::new(app::ErrorCode::from_static(
                "providers.invalid_config",
            )));
            cx.notify();
            return;
        }
        let Ok(api_url) = url.parse::<url::Url>() else {
            self.error = Some(app::AppError::new(app::ErrorCode::from_static(
                "providers.invalid_config",
            )));
            cx.notify();
            return;
        };
        let existing = self.settings.as_ref().and_then(|settings| {
            settings
                .providers()
                .iter()
                .find(|entry| entry.config().id == id)
                .map(|entry| entry.config().clone())
        });
        let mut config = existing.unwrap_or_else(|| {
            app::ProviderConfig::new(id.clone(), api_url.clone(), self.protocol)
        });
        config.id = id;
        config.label = label;
        config.api_url = api_url;
        config.protocol = self.protocol;
        let api_key = if key.trim().is_empty() {
            None
        } else {
            Some(key)
        };
        self.apply(app::TextProviderChange::Upsert { config, api_key }, cx);
    }

    fn apply(&mut self, change: app::TextProviderChange, cx: &mut Context<Self>) {
        let Some(settings) = self.settings.as_ref() else {
            return;
        };
        let revision = settings.revision().clone();
        let handle = self.app_state.read(cx).handle().clone();
        self.notice = None;
        cx.spawn(async move |this, cx| {
            let result = handle.apply_text_provider_settings(revision, change).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    match result {
                        Ok(settings) => {
                            page.selected = settings
                                .providers()
                                .iter()
                                .find(|entry| {
                                    page.provider_id.read(cx).value() == entry.config().id
                                })
                                .map(|entry| entry.config().id.clone())
                                .or_else(|| {
                                    settings
                                        .providers()
                                        .first()
                                        .map(|entry| entry.config().id.clone())
                                });
                            page.settings = Some(settings);
                            page.notice = Some(t!("models.text.saved").into_owned());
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

    fn delete(&mut self, provider: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(settings) = self.settings.as_ref() else {
            return;
        };
        let revision = settings.revision().clone();
        let name = provider.clone();
        let handle = self.app_state.read(cx).handle().clone();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let handle = handle.clone();
            let provider = provider.clone();
            let revision = revision.clone();
            alert
                .title(t!("models.delete_provider.title", name = name.clone()).into_owned())
                .description(t!("models.delete_provider.body").into_owned())
                .confirm()
                .ok_text(t!("local_models.delete.confirm"))
                .on_ok(move |_, _, cx| {
                    let handle = handle.clone();
                    let provider = provider.clone();
                    let revision = revision.clone();
                    cx.spawn(async move |cx| {
                        let result = handle
                            .apply_text_provider_settings(
                                revision,
                                app::TextProviderChange::Remove { provider },
                            )
                            .await;
                        if let Err(error) = result {
                            logging::warn!(reason = ?error, "text provider removal failed");
                            crate::i18n::notify_async_error(cx, &error);
                        }
                        cx.update(|cx| cx.refresh_windows());
                    })
                    .detach();
                    true
                })
        });
    }

    fn discover(&mut self, cx: &mut Context<Self>) {
        let id = self.provider_id.read(cx).value().trim().to_owned();
        let label = self.provider_label.read(cx).value().trim().to_owned();
        let url = self.provider_url.read(cx).value().trim().to_owned();
        let key = self.provider_key.read(cx).value().to_string();
        let Ok(api_url) = url.parse::<url::Url>() else {
            self.error = Some(app::AppError::new(app::ErrorCode::from_static(
                "providers.invalid_config",
            )));
            cx.notify();
            return;
        };
        let config = app::ProviderConfig::new(id, api_url, self.protocol).with_label(label);
        let mut draft = app::TextProviderDraft::new(config);
        if !key.trim().is_empty() {
            draft = draft.with_api_key(key);
        }
        let handle = self.app_state.read(cx).handle().clone();
        self.discovering = true;
        self.error = None;
        cx.spawn(async move |this, cx| {
            let result = match handle.discover_text_models(draft) {
                Ok(task) => task.result().await,
                Err(error) => Err(error),
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    page.discovering = false;
                    match result {
                        Ok(models) => page.discovered = models,
                        Err(error) => page.error = Some(error),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn add_discovered(&mut self, cx: &mut Context<Self>) {
        let id = self.provider_id.read(cx).value().trim().to_owned();
        let Some(entry) = self.settings.as_ref().and_then(|settings| {
            settings
                .providers()
                .iter()
                .find(|entry| entry.config().id == id)
        }) else {
            return;
        };
        let mut config = entry.config().clone();
        for discovered in &self.discovered {
            if config.models.iter().all(|model| model.id != discovered.id) {
                config.models.push(
                    app::ModelConfig::new(discovered.id.clone(), discovered.label.clone())
                        .with_output_limits(
                            discovered.context_window,
                            discovered.max_output_tokens,
                        ),
                );
            }
        }
        self.apply(
            app::TextProviderChange::Upsert {
                config,
                api_key: None,
            },
            cx,
        );
    }

    fn add_model(&mut self, cx: &mut Context<Self>) {
        let id = self.selected.clone().unwrap_or_default();
        let model_id = self.model_id.read(cx).value().trim().to_owned();
        let model_label = self.model_label.read(cx).value().trim().to_owned();
        let Some(entry) = self.settings.as_ref().and_then(|settings| {
            settings
                .providers()
                .iter()
                .find(|entry| entry.config().id == id)
        }) else {
            return;
        };
        if model_id.is_empty()
            || model_label.is_empty()
            || entry
                .config()
                .models
                .iter()
                .any(|model| model.id == model_id)
        {
            self.error = Some(app::AppError::new(app::ErrorCode::from_static(
                "providers.invalid_config",
            )));
            cx.notify();
            return;
        }
        let mut config = entry.config().clone();
        config
            .models
            .push(app::ModelConfig::new(model_id, model_label));
        self.apply(
            app::TextProviderChange::Upsert {
                config,
                api_key: None,
            },
            cx,
        );
    }

    fn render_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let providers = self
            .settings
            .as_ref()
            .map(|settings| settings.providers().to_vec())
            .unwrap_or_default();
        let selected = self.selected.clone();
        let model_count = providers
            .iter()
            .map(|entry| entry.config().models.len())
            .sum::<usize>();
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Label::new(t!("models.count", count = model_count).into_owned()).text_sm(),
                    )
                    .child(
                        Button::new("text-provider-add")
                            .primary()
                            .label(t!("models.text.add_provider"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.clear_form(window, cx);
                                cx.notify();
                            })),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .children(providers.iter().map(|entry| {
                        let config = entry.config().clone();
                        let id = config.id.clone();
                        let form_config = config.clone();
                        Button::new(format!("text-provider-{}", config.id))
                            .ghost()
                            .label(config.label.clone())
                            .when(selected.as_deref() == Some(id.as_str()), |button| {
                                button.selected(true)
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.selected = Some(id.clone());
                                this.fill_form(&form_config, window, cx);
                                cx.notify();
                            }))
                    })),
            )
            .child(
                v_flex()
                    .gap_2()
                    .p_3()
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded(cx.theme().radius)
                    .child(Label::new(t!("models.text.provider_editor")).text_sm())
                    .child(Label::new("Provider ID").text_xs())
                    .child(Input::new(&self.provider_id).readonly(self.editing.is_some()))
                    .child(Label::new(t!("models.text.label")).text_xs())
                    .child(Input::new(&self.provider_label))
                    .child(Label::new(t!("models.text.base_url")).text_xs())
                    .child(Input::new(&self.provider_url))
                    .child(Label::new(t!("models.text.api_key")).text_xs())
                    .child(Input::new(&self.provider_key).mask_toggle())
                    .child(
                        h_flex().gap_1().children(
                            [
                                (app::Protocol::OpenAiCompletions, "openai-completions"),
                                (app::Protocol::OpenAiResponses, "openai-responses"),
                                (app::Protocol::AnthropicMessages, "anthropic-messages"),
                            ]
                            .into_iter()
                            .map(|(protocol, label)| {
                                Button::new(format!("text-protocol-{label}"))
                                    .ghost()
                                    .compact()
                                    .label(label)
                                    .when(self.protocol == protocol, |button| button.selected(true))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.protocol = protocol;
                                        cx.notify();
                                    }))
                            }),
                        ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("text-provider-save")
                                    .primary()
                                    .label(t!("doc.action.save"))
                                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                            )
                            .child(
                                Button::new("text-provider-discover")
                                    .ghost()
                                    .label(if self.discovering {
                                        t!("models.text.fetching")
                                    } else {
                                        t!("models.text.fetch_models")
                                    })
                                    .disabled(self.discovering)
                                    .on_click(cx.listener(|this, _, _, cx| this.discover(cx))),
                            )
                            .when_some(selected.clone(), |row, id| {
                                row.child(
                                    Button::new(format!("text-provider-delete-{id}"))
                                        .ghost()
                                        .label(t!("models.delete_provider.action"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.delete(id.clone(), window, cx);
                                        })),
                                )
                            }),
                    )
                    .when(!self.discovered.is_empty(), |view| {
                        view.child(
                            Label::new(
                                t!("models.text.found_models", count = self.discovered.len())
                                    .into_owned(),
                            )
                            .text_sm(),
                        )
                        .child(
                            v_flex()
                                .gap_1()
                                .children(self.discovered.iter().map(|model| {
                                    Label::new(format!("{} · {}", model.label, model.id)).text_xs()
                                })),
                        )
                        .child(
                            Button::new("text-provider-add-discovered")
                                .primary()
                                .label(
                                    t!("models.text.add_selected", count = self.discovered.len())
                                        .into_owned(),
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.add_discovered(cx);
                                })),
                        )
                    }),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(Label::new(t!("models.text.add_model")).text_sm())
                    .child(
                        h_flex()
                            .gap_2()
                            .child(Input::new(&self.model_id))
                            .child(Input::new(&self.model_label))
                            .child(
                                Button::new("text-model-add")
                                    .ghost()
                                    .label(t!("models.text.add_model"))
                                    .on_click(cx.listener(|this, _, _, cx| this.add_model(cx))),
                            ),
                    ),
            )
            .when_some(self.notice.as_ref(), |view, notice| {
                view.child(
                    Label::new(notice.clone())
                        .text_xs()
                        .text_color(cx.theme().success),
                )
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

impl Render for TextModelsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .gap_3()
            .child(Label::new(t!("settings.section.text_models")).text_2xl())
            .child(self.render_page(cx))
    }
}

pub struct MediaModelsPage {
    app_state: Entity<AppState>,
    settings: Option<app::MediaProviderSettings>,
    selected: Option<String>,
    media_type: Option<app::MediaType>,
    key: Entity<InputState>,
    reminder_amount: Entity<InputState>,
    balance: Option<app::ProviderBalance>,
    legacy_target: Option<String>,
    legacy_confirmation: Entity<InputState>,
    notice: Option<String>,
    error: Option<app::AppError>,
}

impl MediaModelsPage {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let key = cx.new(|cx| InputState::new(window, cx).masked(true));
        let reminder_amount = cx.new(|cx| InputState::new(window, cx));
        let legacy_confirmation = cx.new(|cx| InputState::new(window, cx));
        let mut page = Self {
            app_state: app_state.clone(),
            settings: None,
            selected: None,
            media_type: None,
            key,
            reminder_amount,
            balance: None,
            legacy_target: None,
            legacy_confirmation,
            notice: None,
            error: None,
        };
        page.reload(cx);
        page
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle.media_provider_settings().await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    match result {
                        Ok(settings) => {
                            let selected_ok = page.selected.as_deref().is_some_and(|selected| {
                                settings
                                    .providers()
                                    .iter()
                                    .any(|entry| entry.descriptor().id == selected)
                            });
                            if !selected_ok {
                                page.selected = settings
                                    .providers()
                                    .first()
                                    .map(|entry| entry.descriptor().id.clone());
                            }
                            page.settings = Some(settings);
                        }
                        Err(error) => page.error = Some(error),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn selected_entry(&self) -> Option<&app::MediaProviderEntry> {
        let selected = self.selected.as_deref()?;
        self.settings
            .as_ref()?
            .providers()
            .iter()
            .find(|entry| entry.descriptor().id == selected)
    }

    fn save_provider(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = self.selected_entry() else {
            return;
        };
        let provider = entry.descriptor().id.clone();
        let values = entry.settings().clone();
        let key = self.key.read(cx).value().to_string();
        let api_key = if key.trim().is_empty() {
            None
        } else {
            Some(key)
        };
        let Some(settings) = self.settings.as_ref() else {
            return;
        };
        let revision = settings.revision().clone();
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle
                .apply_media_provider_settings(
                    revision,
                    app::MediaProviderChange::Configure {
                        provider,
                        settings: values,
                        api_key,
                    },
                )
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    match result {
                        Ok(settings) => {
                            page.settings = Some(settings);
                            page.notice = Some(t!("models.media.saved").into_owned());
                        }
                        Err(error) => page.error = Some(error),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn save_reminder(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = self.selected_entry() else {
            return;
        };
        let provider = entry.descriptor().id.clone();
        let amount = self
            .reminder_amount
            .read(cx)
            .value()
            .parse::<f64>()
            .unwrap_or(entry.cost_reminder().amount);
        if !amount.is_finite() || amount < 0.0 {
            self.error = Some(app::AppError::new(app::ErrorCode::from_static(
                "providers.invalid_config",
            )));
            cx.notify();
            return;
        }
        let reminder = app::CostReminder::new(entry.cost_reminder().enabled, amount);
        let Some(settings) = self.settings.as_ref() else {
            return;
        };
        let revision = settings.revision().clone();
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle
                .apply_media_provider_settings(
                    revision,
                    app::MediaProviderChange::SetCostReminder { provider, reminder },
                )
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    match result {
                        Ok(settings) => {
                            page.settings = Some(settings);
                            page.notice = Some(t!("models.media.saved").into_owned());
                        }
                        Err(error) => page.error = Some(error),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn set_reminder_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let Some(entry) = self.selected_entry() else {
            return;
        };
        let provider = entry.descriptor().id.clone();
        let mut reminder = entry.cost_reminder();
        reminder.enabled = enabled;
        if let Ok(amount) = self.reminder_amount.read(cx).value().trim().parse::<f64>() {
            reminder.amount = amount.max(0.0);
        }
        let Some(settings) = self.settings.as_ref() else {
            return;
        };
        let revision = settings.revision().clone();
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle
                .apply_media_provider_settings(
                    revision,
                    app::MediaProviderChange::SetCostReminder { provider, reminder },
                )
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    match result {
                        Ok(settings) => page.settings = Some(settings),
                        Err(error) => page.error = Some(error),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn refresh_balance(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = self.selected_entry() else {
            return;
        };
        let provider = entry.descriptor().id.clone();
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = match handle.media_balance(&provider, true) {
                Ok(task) => task.result().await,
                Err(error) => Err(error),
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    match result {
                        Ok(balance) => page.balance = Some(balance.balance().clone()),
                        Err(error) => page.error = Some(error),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn delete_legacy(&mut self, cx: &mut Context<Self>) {
        let Some(file_name) = self.legacy_target.clone() else {
            return;
        };
        let confirmation = self.legacy_confirmation.read(cx).value().to_string();
        if confirmation != file_name {
            self.error = Some(app::AppError::new(app::ErrorCode::from_static(
                "app.legacy_provider_invalid",
            )));
            cx.notify();
            return;
        }
        let Some(settings) = self.settings.as_ref() else {
            return;
        };
        let revision = settings.revision().clone();
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle
                .apply_media_provider_settings(
                    revision,
                    app::MediaProviderChange::RemoveLegacy {
                        file_name,
                        confirmation,
                    },
                )
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |page, cx| {
                    match result {
                        Ok(settings) => {
                            page.settings = Some(settings);
                            page.legacy_target = None;
                        }
                        Err(error) => page.error = Some(error),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn render_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let providers = self
            .settings
            .as_ref()
            .map(|settings| settings.providers().to_vec())
            .unwrap_or_default();
        let selected = self.selected.clone();
        let entry = self.selected_entry().cloned();
        let models: Vec<(String, String, app::MediaType)> = entry
            .as_ref()
            .map(|entry| {
                entry
                    .descriptor()
                    .models
                    .iter()
                    .filter_map(|model| {
                        Some((
                            model.label.clone(),
                            entry.descriptor().label.clone(),
                            match model.model_type {
                                app::ProviderModelType::Image => app::MediaType::Image,
                                app::ProviderModelType::Video => app::MediaType::Video,
                                app::ProviderModelType::Audio => app::MediaType::Audio,
                                app::ProviderModelType::Text => return None,
                                _ => return None,
                            },
                        ))
                    })
                    .filter(|(_, _, media_type)| {
                        self.media_type.is_none_or(|filter| filter == *media_type)
                    })
                    .collect()
            })
            .unwrap_or_default();
        v_flex()
            .gap_3()
            .child(Label::new(t!("models.count", count = models.len()).into_owned()).text_sm())
            .child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .children(providers.iter().map(|entry| {
                        let id = entry.descriptor().id.clone();
                        Button::new(format!("media-provider-{}", entry.descriptor().id))
                            .ghost()
                            .label(entry.descriptor().label.clone())
                            .when(selected.as_deref() == Some(id.as_str()), |button| {
                                button.selected(true)
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.selected = Some(id.clone());
                                this.balance = None;
                                if let Some(entry) = this.selected_entry() {
                                    let reminder = entry.cost_reminder();
                                    this.reminder_amount.update(cx, |input, cx| {
                                        input.set_value(
                                            format!("{:.2}", reminder.amount),
                                            window,
                                            cx,
                                        );
                                    });
                                }
                                cx.notify();
                            }))
                    })),
            )
            .child(
                h_flex().gap_1().children(
                    [
                        (None, "models.media.type.all"),
                        (Some(app::MediaType::Image), "models.media.type.image"),
                        (Some(app::MediaType::Video), "models.media.type.video"),
                        (Some(app::MediaType::Audio), "models.media.type.audio"),
                    ]
                    .into_iter()
                    .map(|(media_type, key)| {
                        Button::new(format!("media-filter-{key}"))
                            .ghost()
                            .compact()
                            .label(t!(key))
                            .when(self.media_type == media_type, |button| {
                                button.selected(true)
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.media_type = media_type;
                                cx.notify();
                            }))
                    }),
                ),
            )
            .child(v_flex().gap_1().children(models.into_iter().map(
                |(label, provider, media_type)| {
                    h_flex()
                        .gap_2()
                        .child(Label::new(label).text_sm())
                        .child(Label::new(provider).text_xs())
                        .child(Label::new(media_type.as_str()).text_xs())
                        .into_any_element()
                },
            )))
            .when_some(entry, |view, entry| {
                view.child(
                    v_flex()
                        .gap_2()
                        .p_3()
                        .border_1()
                        .border_color(cx.theme().border)
                        .rounded(cx.theme().radius)
                        .child(
                            Label::new(if entry.has_api_key() {
                                t!("models.media.status_ready")
                            } else {
                                t!("models.media.status_unconfigured")
                            })
                            .text_xs(),
                        )
                        .child(
                            Label::new(
                                entry
                                    .settings()
                                    .keys()
                                    .cloned()
                                    .collect::<Vec<_>>()
                                    .join(", "),
                            )
                            .text_xs(),
                        )
                        .child(Input::new(&self.key).mask_toggle())
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    Button::new("media-provider-save")
                                        .primary()
                                        .label(t!("models.media.configure"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.save_provider(cx);
                                        })),
                                )
                                .child(
                                    Button::new("media-balance-refresh")
                                        .ghost()
                                        .label(t!("models.media.refresh_balance"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.refresh_balance(cx);
                                        })),
                                ),
                        )
                        .when_some(self.balance.as_ref(), |view, balance| {
                            view.child(
                                Label::new(format!("{} {}", balance.balance, balance.unit))
                                    .text_sm(),
                            )
                        })
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    Checkbox::new("media-reminder-enabled")
                                        .label(t!("models.media.cost_reminder").into_owned())
                                        .checked(entry.cost_reminder().enabled)
                                        .on_click(cx.listener(|this, checked, _, cx| {
                                            this.set_reminder_enabled(*checked, cx);
                                        })),
                                )
                                .child(Input::new(&self.reminder_amount))
                                .child(
                                    Button::new("media-reminder-save")
                                        .ghost()
                                        .label(t!("doc.action.save"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.save_reminder(cx);
                                        })),
                                ),
                        ),
                )
            })
            .when_some(
                self.settings
                    .as_ref()
                    .filter(|settings| !settings.legacy_providers().is_empty()),
                |view, settings| {
                    let legacy = settings.legacy_providers().to_vec();
                    view.child(Label::new(t!("models.media.legacy_title")).text_sm())
                        .children(legacy.iter().map(|provider| {
                            let file_name = provider.file_name().to_owned();
                            Button::new(format!("legacy-provider-{file_name}"))
                                .ghost()
                                .compact()
                                .label(file_name.clone())
                                .when(
                                    self.legacy_target.as_deref() == Some(file_name.as_str()),
                                    |button| button.selected(true),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.legacy_target = Some(file_name.clone());
                                    cx.notify();
                                }))
                        }))
                        .when_some(self.legacy_target.as_ref(), |view, file_name| {
                            view.child(
                                Label::new(
                                    t!("models.media.legacy_delete_hint", file = file_name)
                                        .into_owned(),
                                )
                                .text_xs(),
                            )
                            .child(Input::new(&self.legacy_confirmation))
                            .child(
                                Button::new("legacy-provider-delete")
                                    .danger()
                                    .label(t!("models.delete_provider.action"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.delete_legacy(cx);
                                    })),
                            )
                        })
                },
            )
            .when_some(self.notice.as_ref(), |view, notice| {
                view.child(
                    Label::new(notice.clone())
                        .text_xs()
                        .text_color(cx.theme().success),
                )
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

impl Render for MediaModelsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .gap_3()
            .child(Label::new(t!("settings.section.media_models")).text_2xl())
            .child(self.render_page(cx))
    }
}
