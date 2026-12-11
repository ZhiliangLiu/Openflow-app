use std::sync::Arc;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::{Disableable as _, Sizable, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{StatefulInteractiveElement as _, *};
use rich_text::{EditorEvent, RichTextEditor};
use rust_i18n::t;

use theme::{AppTheme, FocusRingPlacement, TypographyRole};

use crate::design::{
    ActionState, MentionAcceptance, MentionPicker, MentionState, MultiStateButton, action_button,
    apply_mention, check_menu_item, completion, insert_reference, reference_addresses,
    reference_catalog_for, typography,
};
use crate::format;
use crate::workspace::semantic_library::SemanticLibraryDrag;

pub const COMPOSER_MIN_ROWS: usize = 1;
pub const COMPOSER_MAX_ROWS: usize = 8;
const CONTEXT_WARNING_PERCENT: f64 = 80.;

fn context_warning(percent: f64) -> bool {
    percent >= CONTEXT_WARNING_PERCENT
}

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
    ReferenceActivated(String),
    ReferenceJumpRequested(String),
}

impl EventEmitter<ComposerEvent> for Composer {}

pub struct Composer {
    input: Option<Entity<RichTextEditor>>,
    mention: MentionState,
    snapshot: Option<Arc<app::SemanticSnapshot>>,
    running: bool,
    models: Vec<ComposerModel>,
    selected_model: Option<usize>,
    context_usage: Option<app::ContextUsage>,
    _input_subscription: Option<Subscription>,
}

impl Composer {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = match RichTextEditor::open("", window, cx) {
            Ok(editor) => Some(editor),
            Err(error) => {
                logging::warn!(reason = ?error, "composer editor unavailable");
                None
            }
        };
        let input_subscription = input.as_ref().map(|input| {
            cx.subscribe(input, |_, _, event: &EditorEvent, cx| match event {
                EditorEvent::Changed => {
                    let composer = cx.weak_entity();
                    cx.defer(move |cx| {
                        if let Some(composer) = composer.upgrade() {
                            composer.update(cx, |composer, cx| {
                                composer.refresh_mention(cx);
                                cx.notify();
                            });
                        }
                    });
                }
                EditorEvent::ReferenceActivated(source) => {
                    cx.emit(ComposerEvent::ReferenceActivated(source.clone()));
                }
                EditorEvent::ReferenceJumpRequested(source) => {
                    cx.emit(ComposerEvent::ReferenceJumpRequested(source.clone()));
                }
                EditorEvent::LinkActivated(_)
                | EditorEvent::ImageRequested(_)
                | EditorEvent::PasteRequested { .. } => {}
                _ => {}
            })
        });
        Self {
            input,
            mention: MentionState::default(),
            snapshot: None,
            running: false,
            models: Vec::new(),
            selected_model: None,
            context_usage: None,
            _input_subscription: input_subscription,
        }
    }

    pub fn input(&self) -> Option<&Entity<RichTextEditor>> {
        self.input.as_ref()
    }

    pub fn text(&self, cx: &App) -> String {
        self.input
            .as_ref()
            .map(|input| input.read(cx).source_text().to_owned())
            .unwrap_or_default()
    }

    pub fn set_semantic_snapshot(
        &mut self,
        snapshot: Option<Arc<app::SemanticSnapshot>>,
        cx: &mut Context<Self>,
    ) {
        self.snapshot = snapshot;
        self.refresh_references(cx);
        self.refresh_mention(cx);
    }

    pub(crate) fn refresh_references(&mut self, cx: &mut Context<Self>) {
        let Some(input) = self.input.clone() else {
            return;
        };
        let snapshot = self.snapshot.clone();
        let catalog = snapshot.as_ref().map(|snapshot| {
            let sources = reference_addresses(input.read(cx).source_text());
            reference_catalog_for(snapshot.core(), &sources)
        });
        let project_id = snapshot
            .as_ref()
            .map(|snapshot| snapshot.project_id().to_owned());
        input.update(cx, |input, cx| {
            input.set_reference_project(project_id);
            input.set_references(catalog.unwrap_or_default(), cx);
        });
    }

    fn refresh_mention(&mut self, cx: &mut Context<Self>) {
        let Some(input) = self.input.clone() else {
            self.mention.clear();
            cx.notify();
            return;
        };
        let Some(snapshot) = self.snapshot.clone() else {
            self.mention.clear();
            cx.notify();
            return;
        };
        let Some(caret) = input.read(cx).caret_source() else {
            self.mention.clear();
            cx.notify();
            return;
        };
        if caret.in_code() {
            self.mention.clear();
            cx.notify();
            return;
        }
        let result = completion(snapshot.core(), caret.text(), caret.offset());
        if result.candidates().is_empty() {
            self.mention.clear();
        } else {
            self.mention
                .refresh(result.candidates().to_vec(), result.range().clone());
        }
        cx.notify();
    }

    fn apply_mention(
        &mut self,
        acceptance: MentionAcceptance,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(input) = self.input.clone() else {
            return;
        };
        if let Err(error) = apply_mention(&input, &acceptance, window, cx) {
            logging::warn!(reason = ?error, "composer reference insertion refused");
        }
        self.refresh_references(cx);
        self.refresh_mention(cx);
    }

    fn drop_reference(&mut self, address: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.input.clone() else {
            return;
        };
        if let Err(error) = insert_reference(&input, address, window, cx) {
            logging::warn!(reason = ?error, "composer reference drop refused");
        }
        self.refresh_references(cx);
        self.refresh_mention(cx);
        self.focus(window, cx);
    }

    fn handle_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = event.keystroke.key.as_str();
        let shift = event.keystroke.modifiers.shift;
        if self.mention.is_active() {
            if key == "up" {
                self.mention.move_up();
                cx.notify();
                return true;
            }
            if key == "down" {
                self.mention.move_down();
                cx.notify();
                return true;
            }
            if key == "escape" {
                self.mention.clear();
                cx.notify();
                return true;
            }
            if key == "enter" {
                if let Some(acceptance) = self.mention.acceptance() {
                    self.apply_mention(acceptance, window, cx);
                }
                return true;
            }
            let marker = if key == "/" || key == "slash" {
                Some('/')
            } else if key == "#" || (key == "3" && shift) {
                Some('#')
            } else {
                None
            };
            if let Some(marker) = marker {
                if let Some(acceptance) = self.mention.refinement(marker) {
                    self.apply_mention(acceptance, window, cx);
                }
                return true;
            }
        }
        if key != "enter" {
            return false;
        }
        if let Some(input) = self.input.as_ref()
            && let Some(source) = input.read(cx).selected_reference_source()
        {
            cx.emit(ComposerEvent::ReferenceActivated(source));
            return true;
        }
        let empty = self.text(cx).trim().is_empty();
        let composing = self
            .input
            .as_ref()
            .is_some_and(|input| input.read(cx).is_composing());
        match enter_action(shift, composing, empty) {
            EnterAction::Send => {
                self.submit(window, cx);
                true
            }
            EnterAction::InsertNewline | EnterAction::Ignore => false,
        }
    }

    pub fn value(&self, cx: &App) -> SharedString {
        SharedString::from(self.text(cx))
    }

    pub fn set_value(
        &mut self,
        text: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = text.into();
        let Some(input) = self.input.clone() else {
            return;
        };
        if let Err(error) = input.update(cx, |input, cx| input.set_source_text(&text, window, cx)) {
            logging::warn!(reason = ?error, "composer text replaced");
        }
        self.refresh_references(cx);
    }

    pub fn insert_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.text(cx);
        let next = if current.trim().is_empty() {
            text.to_owned()
        } else {
            format!("{current} {text}")
        };
        self.set_value(next, window, cx);
        self.focus(window, cx);
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(input) = self.input.clone() {
            input.update(cx, |input, cx| input.focus(window, cx));
        }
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
        let text = SharedString::from(self.text(cx));
        if text.trim().is_empty() {
            return;
        }
        let selection = self.selection();
        self.mention.clear();
        self.set_value("", window, cx);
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
        action_button("agent-composer-model", true, cx)
            .outline()
            .xsmall()
            .flex_auto()
            .min_w_0()
            .justify_start()
            .dropdown_caret(true)
            .tooltip(label.clone())
            .accessibility_label(label.clone())
            .child(div().truncate().min_w_0().child(label))
            .dropdown_menu(move |menu, _, cx| {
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
                    check_menu_item(default_label, selected.is_none(), None, cx)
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
                        check_menu_item(entry_label.clone(), selected == Some(*index), None, cx)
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
            action_button("agent-composer-reasoning", true, cx)
                .outline()
                .xsmall()
                .flex_shrink_0()
                .dropdown_caret(true)
                .label(label)
                .dropdown_menu(move |menu, _, cx| {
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
                            check_menu_item(entry_label.clone(), current == *level, None, cx)
                                .on_click(on_select),
                        )
                    })
                })
                .into_any_element(),
        )
    }

    fn render_context_usage(&self, cx: &mut App) -> Option<AnyElement> {
        let usage = self.context_usage.as_ref()?;
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let percent_value = usage.percent.clamp(0., 100.);
        let percent = format::percentage(percent_value.round() as u32);
        let warning = context_warning(usage.percent);
        let accessibility_label = t!(
            "agent.context.label",
            percent = percent,
            used = format::tokens(usage.tokens),
            limit = format::tokens(usage.context_window)
        )
        .into_owned();
        let readout_color = if warning {
            theme.colors.status.warning
        } else {
            theme.colors.text.muted
        };
        Some(
            h_flex()
                .items_center()
                .gap_1()
                .flex_shrink_0()
                .child(
                    ProgressCircle::new("agent-composer-context")
                        .small()
                        .value(percent_value as f32)
                        .color(readout_color)
                        .accessibility_label(accessibility_label),
                )
                .child(
                    typography(div(), TypographyRole::Metadata, size, cx)
                        .text_color(readout_color)
                        .child(SharedString::from(percent)),
                )
                .into_any_element(),
        )
    }

    fn render_action(&self, cx: &mut Context<Self>) -> AnyElement {
        let running = self.running;
        let has_text = !self.text(cx).trim().is_empty();
        let state = if running {
            ActionState::Running { progress: None }
        } else {
            ActionState::Idle
        };
        MultiStateButton::new("agent-composer-send", state)
            .variant(ButtonVariant::Primary)
            .with_size(Size::Medium)
            .label(ActionState::Idle, t!("agent.composer.send"))
            .label(
                ActionState::Running { progress: None },
                t!("agent.composer.stop"),
            )
            .disabled(!running && !has_text)
            .on_click(cx.listener(|composer, _, window, cx| {
                if composer.running {
                    cx.emit(ComposerEvent::Stop);
                } else {
                    composer.submit(window, cx);
                }
            }))
            .into_any_element()
    }
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let colors = &theme.colors;
        let size = theme.style.default_size;
        let focused = self
            .input
            .as_ref()
            .is_some_and(|input| input.read(cx).focus_handle(cx).is_focused(window));
        let empty = self.text(cx).is_empty();
        let composer_border = if focused {
            colors.border.focus
        } else {
            colors.border.default
        };
        let picker = self.mention.is_active().then(|| {
            let composer = cx.weak_entity();
            MentionPicker::new("agent-composer-mention", &self.mention).on_pick(
                move |index, window, cx| {
                    if let Some(composer) = composer.upgrade() {
                        let input = composer.read(cx).input.clone();
                        let acceptance = composer.update(cx, |composer, _cx| {
                            composer.mention.select(index);
                            composer.mention.acceptance()
                        });
                        if let (Some(input), Some(acceptance)) = (input, acceptance)
                            && let Err(error) = apply_mention(&input, &acceptance, window, cx)
                        {
                            logging::warn!(
                                reason = ?error,
                                "composer reference insertion refused"
                            );
                        }
                    }
                },
            )
        });
        v_flex()
            .id("agent-composer")
            .w_full()
            .gap_2()
            .p(theme.style.space.panel_padding)
            .bg(colors.surface.panel)
            .border_t(theme.style.border.width)
            .border_color(colors.border.subtle)
            .capture_key_down(cx.listener(|composer, event: &KeyDownEvent, window, cx| {
                if composer.handle_key(event, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_drop::<SemanticLibraryDrag>(cx.listener(
                |composer, drag: &SemanticLibraryDrag, window, cx| {
                    composer.drop_reference(drag.address(), window, cx);
                },
            ))
            .child(
                v_flex()
                    .relative()
                    .w_full()
                    .min_h(theme.style.size_metrics(Size::Medium).input_height)
                    .rounded(theme.style.radius.md)
                    .bg(colors.surface.sunken)
                    .border(theme.style.border.width)
                    .border_color(composer_border)
                    .when(focused, |composer| {
                        composer.shadow(
                            theme.focus_ring(FocusRingPlacement::Inset, colors.surface.sunken),
                        )
                    })
                    .when(empty, |composer| {
                        composer.child(
                            div()
                                .id("agent-composer-placeholder")
                                .absolute()
                                .top(theme.style.space.control_padding_x)
                                .left(theme.style.space.control_padding_x)
                                .on_click(
                                    cx.listener(|composer, _, window, cx| {
                                        composer.focus(window, cx)
                                    }),
                                )
                                .child(
                                    typography(div(), TypographyRole::Control, size, cx)
                                        .text_color(colors.text.muted)
                                        .child(t!("agent.composer.placeholder").into_owned()),
                                ),
                        )
                    })
                    .when_some(self.input.clone(), |composer, input| composer.child(input)),
            )
            .when_some(picker, |column, picker| column.child(picker))
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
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
                    .when_some(self.render_context_usage(cx), |row, usage| row.child(usage))
                    .child(self.render_action(cx)),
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

    use theme::{ThemePreference, ThemeRegistry};

    use super::{Composer, ComposerEvent, EnterAction, context_warning, enter_action};

    #[test]
    fn context_usage_warns_from_eighty_percent() {
        assert!(!context_warning(79.9));
        assert!(context_warning(80.));
        assert!(context_warning(100.));
    }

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
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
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
