use std::sync::Arc;

use app::CreativeWorkflowService;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{Size as ControlSize, Sizable as _};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use project_model::{CanvasSelectionPrompt, Diagnostic, SemanticSnapshot};
use rust_i18n::t;
use theme::AppTheme;

use crate::design::{
    InlineAlert, InputField, StatusBadge, StatusTone, Surface, SurfaceVariant, action_button,
};
use crate::format;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CanvasInlinePromptState {
    pub open: bool,
    pub selected_nodes: Vec<String>,
    pub draft_instruction: String,
    pub respect_locked_nodes: bool,
    pub error: Option<String>,
}

impl CanvasInlinePromptState {
    pub fn open_for_selection(&mut self, selected_nodes: Vec<String>) {
        self.open = !selected_nodes.is_empty();
        self.selected_nodes = selected_nodes;
        self.respect_locked_nodes = true;
        self.error = None;
        if !self.open {
            self.draft_instruction.clear();
        }
    }

    pub fn close(&mut self) {
        self.open = false;
        self.draft_instruction.clear();
        self.error = None;
    }

    pub fn compile_checked(
        &self,
        snapshot: &SemanticSnapshot,
    ) -> Result<String, Diagnostic> {
        let prompt = CanvasSelectionPrompt {
            selected_nodes: self.selected_nodes.clone(),
            instruction: self.draft_instruction.clone(),
            respect_locked_nodes: self.respect_locked_nodes,
        };
        CreativeWorkflowService::compile_canvas_inline_prompt(&prompt, snapshot)
    }

    pub fn compile(&self, snapshot: &SemanticSnapshot) -> Option<String> {
        self.compile_checked(snapshot).ok()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlinePromptEvent {
    Closed,
    Submit { compiled_prompt: String },
}

pub struct CanvasInlinePromptPanel {
    state: CanvasInlinePromptState,
    input: Entity<InputState>,
    snapshot: Option<Arc<SemanticSnapshot>>,
    reset_inputs: bool,
    _subscriptions: Vec<Subscription>,
}

impl CanvasInlinePromptPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("inline_prompt.placeholder").to_string())
        });
        let source = input.clone();
        let subscription = cx.subscribe_in(
            &input,
            window,
            move |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.state.draft_instruction = source.read(cx).value().to_string();
                    this.state.error = None;
                    cx.notify();
                }
                InputEvent::PressEnter { shift, .. } if !shift => {
                    this.submit_inline_prompt(window, cx);
                }
                InputEvent::PressEnter { .. } => {}
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
            },
        );
        Self {
            state: CanvasInlinePromptState::default(),
            input,
            snapshot: None,
            reset_inputs: false,
            _subscriptions: vec![subscription],
        }
    }

    pub fn state(&self) -> &CanvasInlinePromptState {
        &self.state
    }

    pub fn is_open(&self) -> bool {
        self.state.open
    }

    pub fn sync_panel_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reset_inputs {
            self.reset_inputs = false;
            self.input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    pub fn reset_project_state(&mut self, cx: &mut Context<Self>) {
        self.state = CanvasInlinePromptState::default();
        self.snapshot = None;
        self.reset_inputs = true;
        cx.notify();
    }

    pub fn open_for_selection(
        &mut self,
        selected_nodes: Vec<String>,
        snapshot: Arc<SemanticSnapshot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.open_for_selection(selected_nodes);
        self.snapshot = Some(snapshot);
        if self.state.open {
            let value = self.state.draft_instruction.clone();
            self.input.update(cx, |input, cx| {
                input.set_value(value, window, cx);
                input.focus(window, cx);
            });
        }
        cx.notify();
    }

    fn submit_inline_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return;
        };
        self.state.draft_instruction = self.input.read(cx).value().to_string();
        let compiled = match self.state.compile_checked(snapshot) {
            Ok(compiled) => compiled,
            Err(diagnostic) => {
                let message = match diagnostic.code().as_str() {
                    "project_model.canvas_prompt.all_locked" => {
                        t!("inline_prompt.all_locked").to_string()
                    }
                    "project_model.canvas_prompt.empty_selection" => {
                        t!("inline_prompt.empty_selection").to_string()
                    }
                    _ => t!("inline_prompt.invalid").to_string(),
                };
                self.state.error = Some(message);
                cx.notify();
                return;
            }
        };
        self.state.close();
        self.snapshot = None;
        self.input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        cx.emit(InlinePromptEvent::Submit { compiled_prompt: compiled });
        cx.notify();
    }

    pub fn render_bar_for_entity(
        panel: &Entity<Self>,
        drawer_open: bool,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let (count, locked_guard, can_submit, error, input) = {
            let view = panel.read(cx);
            if !view.state.open {
                return None;
            }
            (
                view.state.selected_nodes.len(),
                view.state.respect_locked_nodes,
                !view.state.draft_instruction.trim().is_empty(),
                view.state.error.clone(),
                view.input.clone(),
            )
        };
        let theme = cx.global::<AppTheme>();
        let space = theme.style.space.clone();
        let submit_panel = panel.clone();
        let dismiss_panel = panel.clone();
        let escape_panel = panel.clone();

        let content = Surface::new()
            .variant(SurfaceVariant::Floating)
            .padding(space.control_gap)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(space.control_gap)
                    .child(
                        h_flex()
                            .items_center()
                            .gap(space.control_gap)
                            .child(StatusBadge::new(
                                StatusTone::Running,
                                t!(
                                    "inline_prompt.nodes",
                                    count = format::integer(count as i64)
                                )
                                .to_string(),
                            ))
                            .when(locked_guard, |element| {
                                element.child(StatusBadge::new(
                                    StatusTone::Neutral,
                                    t!("inline_prompt.locked").to_string(),
                                ))
                            }),
                    )
                    .child(
                        div().flex_1().min_w_0().child(
                            InputField::new(&input)
                                .aria_label(t!("inline_prompt.placeholder").to_string())
                                .with_size(ControlSize::Small),
                        ),
                    )
                    .child(
                        action_button("inline-prompt-submit", can_submit, cx)
                            .label(t!("agent.composer.send").to_string())
                            .when(!drawer_open, |button| button.primary())
                            .with_size(ControlSize::Small)
                            .on_click(move |_, window, cx| {
                                submit_panel.update(cx, |this, cx| {
                                    this.submit_inline_prompt(window, cx);
                                });
                            }),
                    )
                    .child(
                        action_button("inline-prompt-dismiss", true, cx)
                            .label(t!("shell.action.cancel").to_string())
                            .ghost()
                            .with_size(ControlSize::Small)
                            .on_click(move |_, _, cx| {
                                dismiss_panel.update(cx, |this, cx| {
                                    this.state.close();
                                    this.snapshot = None;
                                    cx.emit(InlinePromptEvent::Closed);
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .into_any_element();

        let bar = v_flex()
            .w_full()
            .gap(space.control_gap)
            .child(content)
            .when_some(error, |element, error| {
                element
                    .child(InlineAlert::new("inline-prompt-error", error).tone(StatusTone::Danger))
            })
            .into_any_element();

        Some(
            div()
                .on_key_down(move |event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key != "escape" {
                        return;
                    }
                    escape_panel.update(cx, |this, cx| {
                        this.state.close();
                        this.snapshot = None;
                        cx.emit(InlinePromptEvent::Closed);
                        cx.stop_propagation();
                        cx.notify();
                    });
                })
                .child(bar)
                .into_any_element(),
        )
    }
}

impl EventEmitter<InlinePromptEvent> for CanvasInlinePromptPanel {}

#[cfg(test)]
mod tests {
    use super::*;
    use ::core::prelude::v1::test;

    #[test]
    fn inline_prompt_opens_for_selection_and_compiles() {
        let mut state = CanvasInlinePromptState::default();
        state.open_for_selection(vec!["shot_01".into(), "shot_02".into()]);
        state.draft_instruction = "Add warm sunset rim light".into();
        let compiled = state
            .compile(&SemanticSnapshot::empty())
            .expect("compiled prompt");
        assert!(compiled.contains("@{shot_01}"));
        assert!(compiled.contains("warm sunset rim light"));
    }
}
