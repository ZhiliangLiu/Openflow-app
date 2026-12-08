use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants, DropdownButton};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::shell::root::control_size;

pub const COMPOSER_MIN_ROWS: usize = 1;
pub const COMPOSER_MAX_ROWS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnterAction {
    Send,
    InsertNewline,
    Ignore,
}

pub fn enter_action(shift: bool, composing: bool, empty: bool) -> EnterAction {
    if composing {
        EnterAction::Ignore
    } else if shift {
        EnterAction::InsertNewline
    } else if empty {
        EnterAction::Ignore
    } else {
        EnterAction::Send
    }
}

#[derive(Clone, Debug)]
pub struct ComposerModel {
    label: SharedString,
    selection: app::ModelSelection,
    thinking_levels: Vec<app::ThinkingLevel>,
}

impl ComposerModel {
    pub fn new(
        label: impl Into<SharedString>,
        selection: app::ModelSelection,
        thinking_levels: Vec<app::ThinkingLevel>,
    ) -> Self {
        Self {
            label: label.into(),
            selection,
            thinking_levels,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComposerEvent {
    Send {
        text: SharedString,
        selection: Option<app::ModelSelection>,
    },
    Stop,
}

impl EventEmitter<ComposerEvent> for Composer {}

pub struct Composer {
    input: Entity<TextareaState>,
    running: bool,
    models: Vec<ComposerModel>,
    selected_model: Option<usize>,
    context_usage: Option<app::ContextUsage>,
}

impl Composer {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t!("agent.composer.placeholder").into_owned())
                .submit_on_enter(true)
                .auto_grow(COMPOSER_MIN_ROWS, COMPOSER_MAX_ROWS)
        });
        Self {
            input,
            running: false,
            models: Vec::new(),
            selected_model: None,
            context_usage: None,
        }
    }

    pub fn input(&self) -> &Entity<TextareaState> {
        &self.input
    }

    pub fn value(&self, cx: &App) -> SharedString {
        self.input.read(cx).value()
    }

    pub fn set_value(
        &mut self,
        text: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = text.into();
        self.input
            .update(cx, |state, cx| state.set_value(text, window, cx));
    }

    pub fn insert_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.input.read(cx).value();
        let next = if current.trim().is_empty() {
            text.to_owned()
        } else {
            format!("{current} {text}")
        };
        self.input
            .update(cx, |state, cx| state.set_value(next, window, cx));
        self.focus(window, cx);
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |state, cx| state.focus(window, cx));
    }

    pub fn set_running(&mut self, running: bool, cx: &mut Context<Self>) {
        if self.running == running {
            return;
        }
        self.running = running;
        cx.notify();
    }

    pub fn set_models(&mut self, models: Vec<ComposerModel>, cx: &mut Context<Self>) {
        self.models = models;
        if self
            .selected_model
            .is_some_and(|index| index >= self.models.len())
        {
            self.selected_model = None;
        }
        cx.notify();
    }

    pub fn set_context_usage(&mut self, usage: Option<app::ContextUsage>, cx: &mut Context<Self>) {
        self.context_usage = usage;
        cx.notify();
    }

    fn select_model(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.models.len() {
            self.selected_model = Some(index);
            cx.notify();
        }
    }

    fn select_default_model(&mut self, cx: &mut Context<Self>) {
        if self.selected_model.is_some() {
            self.selected_model = None;
            cx.notify();
        }
    }

    fn select_reasoning_level(&mut self, level: app::ThinkingLevel, cx: &mut Context<Self>) {
        let Some(index) = self.selected_model else {
            return;
        };
        let Some(model) = self.models.get_mut(index) else {
            return;
        };
        if model.thinking_levels.contains(&level) {
            model.selection.thinking_level = level;
            cx.notify();
        }
    }

    fn selection(&self) -> Option<app::ModelSelection> {
        let index = self.selected_model?;
        self.models.get(index).map(|model| model.selection.clone())
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value();
        if text.trim().is_empty() {
            return;
        }
        let selection = self.selection();
        self.input
            .update(cx, |state, cx| state.set_value("", window, cx));
        cx.emit(ComposerEvent::Send { text, selection });
    }

    fn render_model_selector(&self, cx: &mut Context<Self>) -> AnyElement {
        let composer = cx.entity().downgrade();
        let selected = self.selected_model;
        let label = selected
            .and_then(|index| self.models.get(index))
            .map(|model| model.label.clone())
            .unwrap_or_else(|| SharedString::from(t!("agent.model.default").into_owned()));
        let entries = self
            .models
            .iter()
            .enumerate()
            .map(|(index, model)| (index, model.label.clone()))
            .collect::<Vec<_>>();
        DropdownButton::new("agent-composer-model")
            .button(
                Button::new("agent-composer-model-label")
                    .ghost()
                    .label(label),
            )
            .with_size(control_size(cx))
            .dropdown_menu(move |menu, _, _| {
                let default_label = SharedString::from(t!("agent.model.default").into_owned());
                let default_handler = {
                    let composer = composer.clone();
                    move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                        if let Err(error) =
                            composer.update(cx, |composer, cx| composer.select_default_model(cx))
                        {
                            logging::warn!(
                                reason = %error,
                                "composer closed before the model selection was cleared"
                            );
                        }
                    }
                };
                let menu = menu.item(
                    PopupMenuItem::new(default_label)
                        .checked(selected.is_none())
                        .on_click(default_handler),
                );
                entries.iter().fold(menu, |menu, (index, entry_label)| {
                    let on_select = {
                        let composer = composer.clone();
                        let index = *index;
                        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                            if let Err(error) =
                                composer.update(cx, |composer, cx| composer.select_model(index, cx))
                            {
                                logging::warn!(
                                    reason = %error,
                                    "composer closed before the model selection was applied"
                                );
                            }
                        }
                    };
                    menu.item(
                        PopupMenuItem::new(entry_label.clone())
                            .checked(selected == Some(*index))
                            .on_click(on_select),
                    )
                })
            })
            .into_any_element()
    }

    fn render_reasoning_selector(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let index = self.selected_model?;
        let model = self.models.get(index)?;
        let current = model.selection.thinking_level;
        let levels = model.thinking_levels.clone();
        if levels.len() < 2 {
            return None;
        }
        let composer = cx.entity().downgrade();
        let label = reasoning_label(current);
        let entries = levels
            .iter()
            .map(|level| (*level, reasoning_label(*level)))
            .collect::<Vec<_>>();
        Some(
            DropdownButton::new("agent-composer-reasoning")
                .button(
                    Button::new("agent-composer-reasoning-label")
                        .ghost()
                        .label(label),
                )
                .with_size(control_size(cx))
                .dropdown_menu(move |menu, _, _| {
                    entries.iter().fold(menu, |menu, (level, entry_label)| {
                        let on_select = {
                            let composer = composer.clone();
                            let level = *level;
                            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                                if let Err(error) = composer.update(cx, |composer, cx| {
                                    composer.select_reasoning_level(level, cx)
                                }) {
                                    logging::warn!(
                                        reason = %error,
                                        "composer closed before the reasoning level was applied"
                                    );
                                }
                            }
                        };
                        menu.item(
                            PopupMenuItem::new(entry_label.clone())
                                .checked(current == *level)
                                .on_click(on_select),
                        )
                    })
                })
                .into_any_element(),
        )
    }

    fn render_context_usage(&self, cx: &mut App) -> Option<AnyElement> {
        let usage = self.context_usage.as_ref()?;
        let percent = format!("{:.0}", usage.percent);
        let accessibility_label = t!(
            "agent.context.label",
            percent = percent,
            used = usage.tokens,
            limit = usage.context_window
        )
        .into_owned();
        Some(
            h_flex()
                .items_center()
                .gap_1()
                .flex_shrink_0()
                .child(
                    ProgressCircle::new("agent-composer-context")
                        .small()
                        .value(usage.percent as f32)
                        .accessibility_label(accessibility_label),
                )
                .child(
                    Label::new(t!("agent.context.percent", percent = percent).into_owned())
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                )
                .into_any_element(),
        )
    }

    fn render_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        let send_label = SharedString::from(t!("agent.composer.send").into_owned());
        let stop_label = SharedString::from(t!("agent.composer.stop").into_owned());
        h_flex()
            .gap_2()
            .items_center()
            .flex_shrink_0()
            .when_some(self.render_context_usage(cx), |row, ring| row.child(ring))
            .child(if self.running {
                Button::new("agent-composer-stop")
                    .danger()
                    .outline()
                    .with_size(control_size(cx))
                    .icon(Icon::new(IconName::Square))
                    .label(stop_label)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ComposerEvent::Stop)))
                    .into_any_element()
            } else {
                Button::new("agent-composer-send")
                    .primary()
                    .with_size(control_size(cx))
                    .icon(Icon::new(IconName::Send))
                    .label(send_label)
                    .on_click(cx.listener(|composer, _, window, cx| composer.submit(window, cx)))
                    .into_any_element()
            })
            .into_any_element()
    }
}

impl Render for Composer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .w_full()
            .gap_2()
            .p_3()
            .border_t_1()
            .border_color(cx.theme().border)
            .on_key_down(cx.listener(|composer, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key != "enter" {
                    return;
                }
                let empty = composer.input.read(cx).value().trim().is_empty();
                let composing = composer.input.read(cx).is_composing();
                match enter_action(event.keystroke.modifiers.shift, composing, empty) {
                    EnterAction::Send => {
                        composer.submit(window, cx);
                        cx.stop_propagation();
                    }
                    EnterAction::InsertNewline | EnterAction::Ignore => {}
                }
            }))
            .child(Textarea::new(&self.input).w_full())
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .items_center()
                            .when(!self.models.is_empty(), |row| {
                                row.child(self.render_model_selector(cx))
                            })
                            .when_some(self.render_reasoning_selector(cx), |row, selector| {
                                row.child(selector)
                            }),
                    )
                    .child(self.render_actions(cx)),
            )
    }
}

fn reasoning_label(level: app::ThinkingLevel) -> SharedString {
    SharedString::from(
        match level {
            app::ThinkingLevel::Off => t!("agent.reasoning.off"),
            app::ThinkingLevel::Minimal => t!("agent.reasoning.minimal"),
            app::ThinkingLevel::Low => t!("agent.reasoning.low"),
            app::ThinkingLevel::Medium => t!("agent.reasoning.medium"),
            app::ThinkingLevel::High => t!("agent.reasoning.high"),
            app::ThinkingLevel::Xhigh => t!("agent.reasoning.xhigh"),
            app::ThinkingLevel::Max => t!("agent.reasoning.max"),
            _ => t!("agent.reasoning.other"),
        }
        .into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::{
        AppContext, Context, Entity, IntoElement, Render, Subscription, TestAppContext, Window,
    };

    use super::{Composer, ComposerEvent, EnterAction, enter_action};

    #[test]
    fn enter_sends_and_shift_enter_inserts_a_newline() {
        assert_eq!(enter_action(false, false, false), EnterAction::Send);
        assert_eq!(enter_action(true, false, false), EnterAction::InsertNewline);
    }

    #[test]
    fn enter_does_nothing_while_composing_or_when_empty() {
        assert_eq!(enter_action(false, true, false), EnterAction::Ignore);
        assert_eq!(enter_action(false, false, true), EnterAction::Ignore);
    }

    struct Host {
        composer: Entity<Composer>,
        sent: Rc<RefCell<Vec<String>>>,
        _subscription: Subscription,
    }

    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            self.composer.clone()
        }
    }

    #[gpui_kit::test]
    fn sending_clears_the_input(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let sent = Rc::new(RefCell::new(Vec::new()));
        let (host, cx) = cx.add_window_view({
            let sent = sent.clone();
            move |window, cx| {
                let composer = cx.new(|cx| Composer::new(window, cx));
                let subscription = cx.subscribe(&composer, {
                    let sent = sent.clone();
                    move |_: &mut Host, _, event: &ComposerEvent, _| {
                        if let ComposerEvent::Send { text, .. } = event {
                            sent.borrow_mut().push(text.to_string());
                        }
                    }
                });
                Host {
                    composer,
                    sent: sent.clone(),
                    _subscription: subscription,
                }
            }
        });
        let composer = host.read_with(cx, |host, _| host.composer.clone());
        composer.update_in(cx, |composer, window, cx| {
            composer.set_value("hello", window, cx);
            composer.submit(window, cx);
            assert!(composer.value(cx).to_string().is_empty());
        });
        assert_eq!(
            host.read_with(cx, |host, _| host.sent.borrow().as_slice().to_vec()),
            vec!["hello".to_string()]
        );
    }
}
