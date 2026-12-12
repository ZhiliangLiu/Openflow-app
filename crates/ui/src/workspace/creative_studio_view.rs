use std::sync::Arc;

use app::NleExportFormat;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Selectable as _, Sizable as _, Size as ControlSize};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use project_model::{
    AnnotationCategory, BudgetStatus, ProjectBudgetLedger, SemanticSnapshot, ShotSourceKind,
    TakeDecision,
};
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::icons::{Concept, concept};
use crate::design::{
    EmptyState, EmptyStateVariant, InlineAlert, ScrollRegion, StatusBadge, StatusTone, Surface,
    SurfaceVariant, action_button, icon_button, input_style, typography,
};
use crate::format;
use crate::workspace::creative_studio::{CreativeStudioDrawer, CreativeStudioState};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CreativeStudioEvent {
    CloseDrawer,
    InlinePromptClosed,
    ExportRoughCut(NleExportFormat),
    RenderRoughCutPreview,
    AdoptTake {
        node_id: String,
        take_id: String,
    },
    SubmitInlinePrompt {
        compiled_prompt: String,
    },
    SelectCanvasNode(String),
    DispatchMatrixShoot,
    RerunStaleUnlockedNodes,
    InstantiateRecipe {
        recipe_id: String,
    },
    RunContinuityCheck {
        node_id: String,
        take_id: String,
        media_path: String,
        reference_entity: Option<String>,
    },
    SynthesizeScratchAudio,
    ExportDialogueSrt,
    BindEntityDefaultVoice {
        entity_id: String,
    },
}

pub struct CreativeStudioPanel {
    state: CreativeStudioState,
    inline_prompt_input: Entity<InputState>,
    pin_to_fix_input: Entity<InputState>,
    inline_prompt_snapshot: Option<Arc<SemanticSnapshot>>,
    reset_inputs: bool,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl CreativeStudioPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let inline_prompt_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("studio.inline_prompt.placeholder").to_string())
        });
        let input = inline_prompt_input.clone();
        let mut subscriptions = Vec::new();
        subscriptions.push(cx.subscribe_in(
            &inline_prompt_input,
            window,
            move |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.state.inline_prompt.draft_instruction = input.read(cx).value().to_string();
                    this.state.inline_prompt.error = None;
                    cx.notify();
                }
                InputEvent::PressEnter { shift, .. } if !shift => {
                    this.submit_inline_prompt(window, cx);
                }
                InputEvent::PressEnter { .. } => {}
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
            },
        ));
        let pin_to_fix_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("studio.lightbox.pin_to_fix.placeholder").to_string())
        });
        let pin_input = pin_to_fix_input.clone();
        subscriptions.push(cx.subscribe_in(
            &pin_to_fix_input,
            window,
            move |this, _, event: &InputEvent, _, cx| match event {
                InputEvent::Change => {
                    this.state.pin_to_fix_note = pin_input.read(cx).value().to_string();
                    cx.notify();
                }
                InputEvent::PressEnter { .. } | InputEvent::Focus | InputEvent::Blur => cx.notify(),
            },
        ));
        Self {
            state: CreativeStudioState::new(),
            inline_prompt_input,
            pin_to_fix_input,
            inline_prompt_snapshot: None,
            reset_inputs: false,
            focus_handle: cx.focus_handle().tab_stop(true),
            _subscriptions: subscriptions,
        }
    }

    pub fn state(&self) -> &CreativeStudioState {
        &self.state
    }

    pub fn state_mut(&mut self) -> &mut CreativeStudioState {
        &mut self.state
    }

    pub fn open_drawer(&mut self, drawer: CreativeStudioDrawer, cx: &mut Context<Self>) {
        self.state.active_drawer = drawer;
        cx.notify();
    }

    pub fn toggle_drawer(&mut self, drawer: CreativeStudioDrawer, cx: &mut Context<Self>) {
        if self.state.active_drawer == drawer {
            self.state.active_drawer = CreativeStudioDrawer::Closed;
        } else {
            self.state.active_drawer = drawer;
        }
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
    }

    pub fn reset_project_state(&mut self, cx: &mut Context<Self>) {
        self.state = CreativeStudioState::new();
        self.inline_prompt_snapshot = None;
        self.reset_inputs = true;
        cx.notify();
    }

    pub fn set_project_studio_state(
        &mut self,
        ledger: ProjectBudgetLedger,
        recipes: Vec<project_model::SubgraphRecipe>,
        cx: &mut Context<Self>,
    ) {
        self.state.budget_ledger = ledger;
        self.state.subgraph_recipes = recipes;
        cx.notify();
    }

    pub fn open_inline_prompt_for_selection(
        &mut self,
        selected_nodes: Vec<String>,
        snapshot: Arc<SemanticSnapshot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.inline_prompt.open_for_selection(selected_nodes);
        self.inline_prompt_snapshot = Some(snapshot);
        if self.state.inline_prompt.open {
            let value = self.state.inline_prompt.draft_instruction.clone();
            self.inline_prompt_input.update(cx, |input, cx| {
                input.set_value(value, window, cx);
                input.focus(window, cx);
            });
        }
        cx.notify();
    }

    fn submit_inline_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(snapshot) = self.inline_prompt_snapshot.as_ref() else {
            return;
        };
        self.state.inline_prompt.draft_instruction =
            self.inline_prompt_input.read(cx).value().to_string();
        let compiled = match self.state.inline_prompt.compile_checked(snapshot) {
            Ok(compiled) => compiled,
            Err(diagnostic) => {
                let message = match diagnostic.code().as_str() {
                    "project_model.canvas_prompt.all_locked" => {
                        t!("studio.inline_prompt.all_locked").to_string()
                    }
                    "project_model.canvas_prompt.empty_selection" => {
                        t!("studio.inline_prompt.empty_selection").to_string()
                    }
                    _ => t!("studio.inline_prompt.invalid").to_string(),
                };
                self.state.inline_prompt.error = Some(message);
                cx.notify();
                return;
            }
        };
        self.state.inline_prompt.close();
        self.inline_prompt_snapshot = None;
        self.inline_prompt_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        cx.emit(CreativeStudioEvent::SubmitInlinePrompt {
            compiled_prompt: compiled,
        });
        cx.notify();
    }

    pub fn is_drawer_open(&self) -> bool {
        self.state.active_drawer != CreativeStudioDrawer::Closed
    }

    pub fn is_inline_prompt_open(&self) -> bool {
        self.state.inline_prompt.open
    }

    pub fn render_inline_prompt_bar(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.state.inline_prompt.open {
            return None;
        }
        let theme = cx.global::<AppTheme>();
        let space = theme.style.space.clone();
        let count = self.state.inline_prompt.selected_nodes.len();
        let locked_guard = self.state.inline_prompt.respect_locked_nodes;
        let focused = self
            .inline_prompt_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let can_submit = !self.state.inline_prompt.draft_instruction.trim().is_empty();
        let error = self.state.inline_prompt.error.clone();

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
                                    "studio.inline_prompt.nodes",
                                    count = format::integer(count as i64)
                                )
                                .to_string(),
                            ))
                            .when(locked_guard, |el| {
                                el.child(StatusBadge::new(
                                    StatusTone::Neutral,
                                    t!("studio.staleness.locked_protected").to_string(),
                                ))
                            }),
                    )
                    .child(
                        div().flex_1().min_w_0().child(input_style(
                            Input::new(&self.inline_prompt_input)
                                .aria_label(t!("studio.inline_prompt.placeholder").to_string()),
                            ControlSize::Small,
                            true,
                            focused,
                            false,
                            cx,
                        )),
                    )
                    .child(
                        action_button("studio-inline-submit", can_submit, cx)
                            .label(t!("agent.composer.send").to_string())
                            .primary()
                            .with_size(ControlSize::Small)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.submit_inline_prompt(window, cx);
                            })),
                    )
                    .child(
                        action_button("studio-inline-dismiss", true, cx)
                            .label(t!("shell.action.cancel").to_string())
                            .ghost()
                            .with_size(ControlSize::Small)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.inline_prompt.close();
                                this.inline_prompt_snapshot = None;
                                cx.emit(CreativeStudioEvent::InlinePromptClosed);
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element();

        let bar = v_flex()
            .w_full()
            .gap(space.control_gap)
            .child(content)
            .when_some(error, |el, error| {
                el.child(InlineAlert::new("studio-inline-error", error).tone(StatusTone::Danger))
            })
            .into_any_element();

        Some(
            div()
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key != "escape" {
                        return;
                    }
                    this.state.inline_prompt.close();
                    this.inline_prompt_snapshot = None;
                    cx.emit(CreativeStudioEvent::InlinePromptClosed);
                    cx.stop_propagation();
                    cx.notify();
                }))
                .child(bar)
                .into_any_element(),
        )
    }

    fn render_drawer_header(&self, title: String, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let border_subtle = theme.colors.border.subtle;
        let space = theme.style.space.clone();
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .px(space.control_padding_x)
            .py(space.control_gap)
            .border_b_1()
            .border_color(border_subtle)
            .child(typography(
                div().child(title),
                TypographyRole::SectionTitle,
                ControlSize::Medium,
                cx,
            ))
            .child(
                icon_button(
                    "studio-drawer-close",
                    concept(Concept::Close),
                    t!("shell.action.cancel").to_string(),
                    true,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.state.active_drawer = CreativeStudioDrawer::Closed;
                    cx.emit(CreativeStudioEvent::CloseDrawer);
                    cx.notify();
                })),
            )
            .into_any_element()
    }

    fn render_drawer_nav(&self, cx: &mut Context<Self>) -> AnyElement {
        let space = cx.global::<AppTheme>().style.space.clone();
        let entries = [
            (
                "studio-nav-rough-cut",
                CreativeStudioDrawer::RoughCutStrip,
                Concept::Video,
                "studio.rough_cut.title",
            ),
            (
                "studio-nav-lightbox",
                CreativeStudioDrawer::LightboxTriage,
                Concept::Image,
                "studio.lightbox.title",
            ),
            (
                "studio-nav-matrix",
                CreativeStudioDrawer::MatrixShoot,
                Concept::MediaModels,
                "studio.matrix.title",
            ),
            (
                "studio-nav-contact-sheet",
                CreativeStudioDrawer::EntityContactSheet,
                Concept::AssetLibrary,
                "studio.contact_sheet.title",
            ),
            (
                "studio-nav-audio-first",
                CreativeStudioDrawer::AudioFirstPlanner,
                Concept::Audio,
                "studio.audio_first.title",
            ),
            (
                "studio-nav-staleness",
                CreativeStudioDrawer::StalenessInspector,
                Concept::Retry,
                "studio.staleness.title",
            ),
            (
                "studio-nav-recipes",
                CreativeStudioDrawer::RecipeLibrary,
                Concept::Canvas,
                "studio.recipes.title",
            ),
            (
                "studio-nav-script-sync",
                CreativeStudioDrawer::ScriptCanvasSync,
                Concept::Document,
                "studio.script_sync.title",
            ),
        ];
        let mut row = h_flex()
            .w_full()
            .gap(space.control_gap)
            .px(space.control_padding_x)
            .py(space.control_gap);
        for (id, drawer, icon, label) in entries {
            let selected = self.state.active_drawer == drawer;
            row = row.child(
                icon_button(id, concept(icon), t!(label).to_string(), true, cx)
                    .selected(selected)
                    .with_size(ControlSize::Small)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_drawer(drawer, cx);
                        this.focus(window, cx);
                    })),
            );
        }
        row.into_any_element()
    }

    fn render_rough_cut(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let space = theme.style.space.clone();
        let Some(tl) = self.state.rough_cut.as_ref() else {
            return EmptyState::new(
                "studio-rough-cut-empty",
                concept(Concept::Video),
                t!("studio.rough_cut.title").to_string(),
            )
            .variant(EmptyStateVariant::Inline)
            .into_any_element();
        };

        let coverage_pct = (tl.adopted_video_coverage() * 100.0).round() as u32;
        let total_secs = format::media_duration(duration_from_milliseconds(tl.total_duration_ms));

        let mut list = v_flex().w_full().gap(space.control_gap);
        for shot in &tl.shots {
            let (tone, badge_text) = match shot.source_kind {
                ShotSourceKind::AdoptedVideo => (
                    StatusTone::Success,
                    t!("studio.rough_cut.source.video").to_string(),
                ),
                ShotSourceKind::AnimaticKeyframe => (
                    StatusTone::Warning,
                    t!("studio.rough_cut.source.animatic").to_string(),
                ),
                ShotSourceKind::Placeholder => (
                    StatusTone::Neutral,
                    t!("studio.rough_cut.source.placeholder").to_string(),
                ),
                _ => (
                    StatusTone::Neutral,
                    t!("studio.rough_cut.source.unknown").to_string(),
                ),
            };
            let node_id = shot.node_id.clone();
            let dur_s = format::media_duration(duration_from_milliseconds(shot.duration_ms));
            list = list.child(
                Surface::new()
                    .variant(SurfaceVariant::Card)
                    .padding(space.control_gap)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(space.control_gap)
                            .child(
                                v_flex()
                                    .gap(space.control_gap)
                                    .child(typography(
                                        div().child(format!("#{} {}", shot.order + 1, shot.title)),
                                        TypographyRole::Body,
                                        ControlSize::Medium,
                                        cx,
                                    ))
                                    .child(typography(
                                        div().child(format!("{} · {dur_s}", shot.node_id)),
                                        TypographyRole::Caption,
                                        ControlSize::Small,
                                        cx,
                                    )),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(space.control_gap)
                                    .child(StatusBadge::new(tone, badge_text))
                                    .child(
                                        action_button(
                                            SharedString::from(format!(
                                                "rough-cut-focus-{node_id}"
                                            )),
                                            true,
                                            cx,
                                        )
                                        .label(t!("studio.rough_cut.focus").to_string())
                                        .ghost()
                                        .with_size(ControlSize::XSmall)
                                        .on_click(
                                            cx.listener(move |_this, _, _, cx| {
                                                cx.emit(CreativeStudioEvent::SelectCanvasNode(
                                                    node_id.clone(),
                                                ));
                                            }),
                                        ),
                                    ),
                            ),
                    ),
            );
        }

        let cut_section = self.state.selected_cut_index.and_then(|idx| {
            tl.cut_points
                .iter()
                .find(|c| c.cut_index == idx)
                .map(|cut| {
                    Surface::new()
                        .variant(SurfaceVariant::Inset)
                        .padding(space.control_gap)
                        .child(
                            v_flex()
                                .gap(space.control_gap)
                                .child(typography(
                                    div().child(t!("studio.rough_cut.cut_inspector").to_string()),
                                    TypographyRole::Eyebrow,
                                    ControlSize::Small,
                                    cx,
                                ))
                                .child(typography(
                                    div().child(format!(
                                        "{}  ->  {}",
                                        cut.left_tail_ref, cut.right_head_ref
                                    )),
                                    TypographyRole::Code,
                                    ControlSize::Small,
                                    cx,
                                )),
                        )
                })
        });

        let mut cut_picker = h_flex().w_full().gap(space.control_gap);
        for cut in &tl.cut_points {
            let cut_index = cut.cut_index;
            let selected = self.state.selected_cut_index == Some(cut_index);
            let button = action_button(
                SharedString::from(format!("rough-cut-point-{cut_index}")),
                true,
                cx,
            )
            .label(t!("studio.rough_cut.cut", index = cut_index + 1).to_string())
            .with_size(ControlSize::XSmall);
            let button = if selected {
                button.primary()
            } else {
                button.ghost()
            };
            cut_picker = cut_picker.child(button.on_click(cx.listener(move |this, _, _, cx| {
                this.state.selected_cut_index = Some(cut_index);
                cx.notify();
            })));
        }

        v_flex()
            .w_full()
            .gap(space.section_gap)
            .p(space.panel_padding)
            .child(typography(
                div().child(format!(
                    "{} · {}",
                    tl.title,
                    t!(
                        "studio.rough_cut.summary",
                        shots = tl.shots.len(),
                        duration = total_secs,
                        coverage = format::percentage(coverage_pct)
                    )
                )),
                TypographyRole::Caption,
                ControlSize::Small,
                cx,
            ))
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap(space.control_gap)
                    .child(
                        action_button("export-otio", true, cx)
                            .label(t!("studio.rough_cut.export.otio").to_string())
                            .outline()
                            .with_size(ControlSize::Small)
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(CreativeStudioEvent::ExportRoughCut(NleExportFormat::Otio));
                            })),
                    )
                    .child(
                        action_button("export-fcpxml", true, cx)
                            .label(t!("studio.rough_cut.export.fcpxml").to_string())
                            .outline()
                            .with_size(ControlSize::Small)
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(CreativeStudioEvent::ExportRoughCut(
                                    NleExportFormat::Fcpxml,
                                ));
                            })),
                    )
                    .child(
                        action_button("export-capcut", true, cx)
                            .label(t!("studio.rough_cut.export.capcut").to_string())
                            .outline()
                            .with_size(ControlSize::Small)
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(CreativeStudioEvent::ExportRoughCut(
                                    NleExportFormat::CapCutDraft,
                                ));
                            })),
                    )
                    .child(
                        action_button("render-rough-cut-mp4", true, cx)
                            .label(t!("studio.rough_cut.render_preview").to_string())
                            .primary()
                            .with_size(ControlSize::Small)
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(CreativeStudioEvent::RenderRoughCutPreview);
                            })),
                    ),
            )
            .when_some(self.state.last_preview_path.clone(), |el, preview_path| {
                el.child(typography(
                    div().child(t!("studio.rough_cut.preview_ready", path = preview_path)),
                    TypographyRole::Caption,
                    ControlSize::Small,
                    cx,
                ))
            })
            .when(tl.cut_points.len() > 1, |el| el.child(cut_picker))
            .when_some(cut_section, |el, cut| el.child(cut))
            .child(list)
            .into_any_element()
    }

    fn render_lightbox(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let space = theme.style.space.clone();
        let Some(session) = self.state.lightbox.as_ref() else {
            return EmptyState::new(
                "studio-lightbox-empty",
                concept(Concept::AssetLibrary),
                t!("studio.lightbox.title").to_string(),
            )
            .variant(EmptyStateVariant::Inline)
            .into_any_element();
        };

        let mut cards = v_flex().w_full().gap(space.control_gap);
        for (idx, take) in session.takes.iter().enumerate() {
            let (tone, status_label) = match take.decision {
                TakeDecision::Adopted => (
                    StatusTone::Success,
                    t!("studio.lightbox.status.adopted").to_string(),
                ),
                TakeDecision::Shortlisted => (
                    StatusTone::Running,
                    t!("studio.lightbox.status.shortlisted").to_string(),
                ),
                TakeDecision::Rejected => (
                    StatusTone::Danger,
                    t!("studio.lightbox.status.rejected").to_string(),
                ),
                TakeDecision::Pending => (
                    StatusTone::Neutral,
                    t!("studio.lightbox.status.pending").to_string(),
                ),
            };
            let is_active = idx == session.active_index;
            let can_adopt = take.decision != TakeDecision::Adopted;
            let node_id = session.node_id.clone();

            cards = cards.child(
                Surface::new()
                    .variant(if is_active {
                        SurfaceVariant::Raised
                    } else {
                        SurfaceVariant::Card
                    })
                    .padding(space.control_gap)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(space.control_gap)
                            .child(
                                v_flex()
                                    .gap(space.control_gap)
                                    .child(typography(
                                        div().child(format!("[{}] {}", idx + 1, take.label)),
                                        TypographyRole::Body,
                                        ControlSize::Medium,
                                        cx,
                                    ))
                                    .child(typography(
                                        div().child(format!(
                                            "{} · {}",
                                            take.media_path,
                                            t!(
                                                "studio.lightbox.annotations",
                                                count = take.annotations.len()
                                            )
                                        )),
                                        TypographyRole::Caption,
                                        ControlSize::Small,
                                        cx,
                                    )),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(space.control_gap)
                                    .child(StatusBadge::new(tone, status_label))
                                    .child(
                                        action_button(
                                            SharedString::from(format!("lightbox-adopt-{idx}")),
                                            can_adopt,
                                            cx,
                                        )
                                        .label(t!("studio.lightbox.adopt").to_string())
                                        .primary()
                                        .with_size(ControlSize::XSmall)
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                if !can_adopt {
                                                    return;
                                                }
                                                if let Some(adopted_take_id) =
                                                    this.state.adopt_lightbox_slot(idx)
                                                {
                                                    cx.emit(CreativeStudioEvent::AdoptTake {
                                                        node_id: node_id.clone(),
                                                        take_id: adopted_take_id,
                                                    });
                                                }
                                                cx.notify();
                                            }),
                                        ),
                                    ),
                            ),
                    ),
            );
        }

        let active_take = session.active_take().cloned();
        let active_node_id = session.node_id.clone();
        let active_report = active_take
            .as_ref()
            .and_then(|take| self.state.continuity_by_take.get(&take.take_id))
            .cloned();
        let mut grid = v_flex().gap(space.control_gap);
        for row_idx in 0u8..3 {
            let mut row_el = h_flex().gap(space.control_gap);
            for col_idx in 0u8..3 {
                let selected = self.state.pin_to_fix_zone == (col_idx, row_idx);
                row_el = row_el.child(
                    action_button(
                        SharedString::from(format!("pin-zone-{col_idx}-{row_idx}")),
                        true,
                        cx,
                    )
                    .label(format!("{},{}", col_idx + 1, row_idx + 1))
                    .outline()
                    .selected(selected)
                    .with_size(ControlSize::XSmall)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.pin_to_fix_zone = (col_idx, row_idx);
                        cx.notify();
                    })),
                );
            }
            grid = grid.child(row_el);
        }

        let (zone_col, zone_row) = self.state.pin_to_fix_zone;
        let has_annotations = active_take
            .as_ref()
            .is_some_and(|take| !take.annotations.is_empty());
        let pin_section = Surface::new()
            .variant(SurfaceVariant::Card)
            .padding(space.control_gap)
            .child(
                v_flex()
                    .w_full()
                    .gap(space.control_gap)
                    .child(typography(
                        div().child(t!("studio.lightbox.pin_to_fix.title").to_string()),
                        TypographyRole::Eyebrow,
                        ControlSize::Small,
                        cx,
                    ))
                    .child(typography(
                        div().child(t!(
                            "studio.lightbox.pin_to_fix.zone",
                            col = zone_col + 1,
                            row = zone_row + 1
                        )),
                        TypographyRole::Caption,
                        ControlSize::Small,
                        cx,
                    ))
                    .child(grid)
                    .child(Input::new(&self.pin_to_fix_input).small())
                    .child(
                        h_flex()
                            .w_full()
                            .gap(space.control_gap)
                            .child(
                                action_button("pin-to-fix-add", true, cx)
                                    .label(t!("studio.lightbox.pin_to_fix.add").to_string())
                                    .outline()
                                    .with_size(ControlSize::Small)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if this
                                            .state
                                            .add_pin_to_fix_annotation_on_active_take(
                                                AnnotationCategory::Artifact,
                                            )
                                            .is_some()
                                        {
                                            this.pin_to_fix_input.update(cx, |input, cx| {
                                                input.set_value("", window, cx);
                                            });
                                        }
                                        cx.notify();
                                    })),
                            )
                            .when(has_annotations, |el| {
                                el.child(
                                    action_button("pin-to-fix-send", true, cx)
                                        .label(
                                            t!("studio.lightbox.pin_to_fix.send_fix").to_string(),
                                        )
                                        .primary()
                                        .with_size(ControlSize::Small)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(prompt) =
                                                this.state.compile_active_take_pin_to_fix_prompt()
                                            {
                                                cx.emit(CreativeStudioEvent::SubmitInlinePrompt {
                                                    compiled_prompt: prompt,
                                                });
                                            }
                                        })),
                                )
                            })
                            .when_some(active_take.clone(), |el, take| {
                                let node_id = active_node_id.clone();
                                el.child(
                                    action_button("lightbox-continuity-check", true, cx)
                                        .label(t!("studio.lightbox.continuity.run").to_string())
                                        .outline()
                                        .with_size(ControlSize::Small)
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.emit(CreativeStudioEvent::RunContinuityCheck {
                                                node_id: node_id.clone(),
                                                take_id: take.take_id.clone(),
                                                media_path: take.media_path.clone(),
                                                reference_entity: None,
                                            });
                                        })),
                                )
                            }),
                    )
                    .when_some(active_report, |el, report| {
                        let (tone, label) = if report.passed {
                            (
                                StatusTone::Success,
                                t!("studio.lightbox.continuity.passed").to_string(),
                            )
                        } else {
                            (
                                StatusTone::Warning,
                                t!(
                                    "studio.lightbox.continuity.issues",
                                    count = report.issues.len()
                                )
                                .to_string(),
                            )
                        };
                        el.child(StatusBadge::new(tone, label))
                    }),
            );

        v_flex()
            .w_full()
            .gap(space.section_gap)
            .p(space.panel_padding)
            .child(typography(
                div().child(t!("studio.lightbox.shortcuts").to_string()),
                TypographyRole::Caption,
                ControlSize::Small,
                cx,
            ))
            .child(cards)
            .child(pin_section)
            .into_any_element()
    }

    fn render_matrix_shoot(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let space = theme.style.space.clone();
        let Some(planned) = self.state.matrix_plan.as_ref() else {
            return EmptyState::new(
                "studio-matrix-empty",
                concept(Concept::MediaModels),
                t!("studio.matrix.title").to_string(),
            )
            .variant(EmptyStateVariant::Inline)
            .into_any_element();
        };

        let budget_alert = match &planned.budget_status {
            BudgetStatus::WithinBudget => None,
            BudgetStatus::ApproachingCap {
                projected_total_cents,
                cap_cents,
            } => Some(
                InlineAlert::new(
                    "studio-budget-warn",
                    t!(
                        "studio.matrix.projected",
                        projected =
                            format::cost((*projected_total_cents as f64) / 100.0, "$", true),
                        cap = format::cost((*cap_cents as f64) / 100.0, "$", false)
                    )
                    .to_string(),
                )
                .tone(StatusTone::Warning),
            ),
            BudgetStatus::ExceedsPerRunCap { .. } => Some(
                InlineAlert::new(
                    "studio-budget-run-cap",
                    t!("studio.budget.exceeded_run").to_string(),
                )
                .tone(StatusTone::Danger),
            ),
            BudgetStatus::ExceedsProjectCap { .. } => Some(
                InlineAlert::new(
                    "studio-budget-project-cap",
                    t!("studio.budget.exceeded_project").to_string(),
                )
                .tone(StatusTone::Danger),
            ),
            _ => None,
        };

        let mut cells = v_flex().w_full().gap(space.control_gap);
        for cell in &planned.plan.cells {
            cells = cells.child(
                Surface::new()
                    .variant(SurfaceVariant::Card)
                    .padding(space.control_gap)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(typography(
                                div().child(cell.label.clone()),
                                TypographyRole::Body,
                                ControlSize::Medium,
                                cx,
                            ))
                            .child(typography(
                                div().child(format::cost(
                                    (cell.estimated_cost_cents as f64) / 100.0,
                                    "$",
                                    true,
                                )),
                                TypographyRole::Code,
                                ControlSize::Small,
                                cx,
                            )),
                    ),
            );
        }

        v_flex()
            .w_full()
            .gap(space.section_gap)
            .p(space.panel_padding)
            .child(typography(
                div().child(t!(
                    "studio.matrix.total",
                    total = format::cost(
                        (planned.plan.total_estimated_cost_cents as f64) / 100.0,
                        "$",
                        true
                    ),
                    cells = planned.plan.cells.len()
                )),
                TypographyRole::SectionTitle,
                ControlSize::Small,
                cx,
            ))
            .when_some(budget_alert, |el, alert| el.child(alert))
            .child({
                let blocked = matches!(
                    planned.budget_status,
                    BudgetStatus::ExceedsPerRunCap { .. } | BudgetStatus::ExceedsProjectCap { .. }
                );
                let label = if blocked {
                    t!("studio.matrix.budget_blocked").to_string()
                } else {
                    t!("studio.matrix.dispatch").to_string()
                };
                action_button("matrix-dispatch-run", !blocked, cx)
                    .label(label)
                    .primary()
                    .with_size(ControlSize::Small)
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(CreativeStudioEvent::DispatchMatrixShoot);
                    }))
            })
            .child(cells)
            .into_any_element()
    }

    fn render_contact_sheet(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let space = theme.style.space.clone();
        let Some(sheet) = self.state.contact_sheet.as_ref() else {
            return EmptyState::new(
                "studio-contact-sheet-empty",
                concept(Concept::Image),
                t!("studio.contact_sheet.title").to_string(),
            )
            .variant(EmptyStateVariant::Inline)
            .into_any_element();
        };

        let mut rows = v_flex().w_full().gap(space.control_gap);
        for entry in &sheet.entries {
            let node_id = entry.node_id.clone();
            rows = rows.child(
                Surface::new()
                    .variant(SurfaceVariant::Card)
                    .padding(space.control_gap)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                v_flex()
                                    .gap(space.control_gap)
                                    .child(typography(
                                        div().child(entry.display_name.clone()),
                                        TypographyRole::Body,
                                        ControlSize::Medium,
                                        cx,
                                    ))
                                    .child(typography(
                                        div().child(
                                            entry
                                                .adopted_media_path
                                                .clone()
                                                .unwrap_or_else(|| entry.file.clone()),
                                        ),
                                        TypographyRole::Caption,
                                        ControlSize::Small,
                                        cx,
                                    )),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(space.control_gap)
                                    .when(entry.locked, |el| {
                                        el.child(StatusBadge::new(
                                            StatusTone::Neutral,
                                            t!("studio.contact_sheet.locked").to_string(),
                                        ))
                                    })
                                    .child(
                                        action_button(
                                            SharedString::from(format!("contact-focus-{node_id}")),
                                            true,
                                            cx,
                                        )
                                        .label(t!("studio.contact_sheet.locate").to_string())
                                        .ghost()
                                        .with_size(ControlSize::XSmall)
                                        .on_click(
                                            cx.listener(move |_, _, _, cx| {
                                                cx.emit(CreativeStudioEvent::SelectCanvasNode(
                                                    node_id.clone(),
                                                ));
                                            }),
                                        ),
                                    ),
                            ),
                    ),
            );
        }

        let entity_id = sheet.entity_id.clone();
        v_flex()
            .w_full()
            .gap(space.section_gap)
            .p(space.panel_padding)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(space.control_gap)
                    .child(typography(
                        div().child(t!(
                            "studio.contact_sheet.summary",
                            name = sheet.entity_name,
                            count = sheet.entries.len()
                        )),
                        TypographyRole::SectionTitle,
                        ControlSize::Small,
                        cx,
                    ))
                    .child(
                        action_button("contact-bind-voice", true, cx)
                            .label(t!("studio.contact_sheet.bind_voice").to_string())
                            .outline()
                            .with_size(ControlSize::XSmall)
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(CreativeStudioEvent::BindEntityDefaultVoice {
                                    entity_id: entity_id.clone(),
                                });
                            })),
                    ),
            )
            .child(rows)
            .into_any_element()
    }

    fn render_audio_first(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let space = theme.style.space.clone();
        let Some(plan) = self.state.audio_first.as_ref() else {
            return EmptyState::new(
                "studio-audio-first-empty",
                concept(Concept::Audio),
                t!("studio.audio_first.title").to_string(),
            )
            .variant(EmptyStateVariant::Inline)
            .into_any_element();
        };

        let mut shots = v_flex().w_full().gap(space.control_gap);
        for est in &plan.shot_estimates {
            let (tone, tag) = if est.used_measured_audio {
                (
                    StatusTone::Success,
                    t!("studio.audio_first.measured").to_string(),
                )
            } else {
                (
                    StatusTone::Neutral,
                    t!("studio.audio_first.estimated").to_string(),
                )
            };
            shots = shots.child(
                Surface::new()
                    .variant(SurfaceVariant::Card)
                    .padding(space.control_gap)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                v_flex()
                                    .gap(space.control_gap)
                                    .child(typography(
                                        div().child(est.shot_heading.clone()),
                                        TypographyRole::Body,
                                        ControlSize::Medium,
                                        cx,
                                    ))
                                    .child(typography(
                                        div().child(t!(
                                            "studio.audio_first.shot_summary",
                                            lines = est.line_count,
                                            duration =
                                                format::media_duration(duration_from_milliseconds(
                                                    est.recommended_video_duration_ms
                                                ))
                                        )),
                                        TypographyRole::Caption,
                                        ControlSize::Small,
                                        cx,
                                    )),
                            )
                            .child(StatusBadge::new(tone, tag)),
                    ),
            );
        }

        v_flex()
            .w_full()
            .gap(space.section_gap)
            .p(space.panel_padding)
            .child(typography(
                div().child(t!(
                    "studio.audio_first.summary",
                    lines = plan.dialogue_lines.len(),
                    shots = plan.shot_estimates.len()
                )),
                TypographyRole::SectionTitle,
                ControlSize::Small,
                cx,
            ))
            .child(
                h_flex()
                    .w_full()
                    .gap(space.control_gap)
                    .child(
                        action_button("audio-first-synthesize", true, cx)
                            .label(t!("studio.audio_first.synthesize_scratch").to_string())
                            .primary()
                            .with_size(ControlSize::Small)
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(CreativeStudioEvent::SynthesizeScratchAudio);
                            })),
                    )
                    .child(
                        action_button("audio-first-export-srt", true, cx)
                            .label(t!("studio.audio_first.export_srt").to_string())
                            .outline()
                            .with_size(ControlSize::Small)
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(CreativeStudioEvent::ExportDialogueSrt);
                            })),
                    ),
            )
            .when(!self.state.scratch_audio_tracks.is_empty(), |el| {
                el.child(typography(
                    div().child(t!(
                        "studio.audio_first.tracks_ready",
                        count = self.state.scratch_audio_tracks.len()
                    )),
                    TypographyRole::Caption,
                    ControlSize::Small,
                    cx,
                ))
            })
            .child(shots)
            .when(!plan.srt_preview.is_empty(), |el| {
                el.child(
                    v_flex()
                        .w_full()
                        .gap(space.control_gap)
                        .child(typography(
                            div().child(t!("studio.audio_first.srt_preview").to_string()),
                            TypographyRole::Eyebrow,
                            ControlSize::Small,
                            cx,
                        ))
                        .child(typography(
                            div().child(plan.srt_preview.clone()),
                            TypographyRole::Code,
                            ControlSize::Small,
                            cx,
                        )),
                )
            })
            .into_any_element()
    }

    fn render_staleness_inspector(&self, cx: &mut Context<Self>) -> AnyElement {
        let space = cx.global::<AppTheme>().style.space.clone();
        let stale_entries: Vec<_> = self
            .state
            .staleness_by_node
            .iter()
            .filter(|(_, exp)| !exp.causes.is_empty())
            .collect();
        if stale_entries.is_empty() {
            return EmptyState::new(
                "studio-staleness-empty",
                concept(Concept::Retry),
                t!("studio.staleness.empty").to_string(),
            )
            .variant(EmptyStateVariant::Inline)
            .into_any_element();
        }

        let mut list = v_flex().w_full().gap(space.control_gap);
        for (node_id, explanation) in &stale_entries {
            let target = (*node_id).clone();
            list = list.child(
                Surface::new()
                    .variant(SurfaceVariant::Card)
                    .padding(space.control_gap)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(space.control_gap)
                            .child(
                                v_flex()
                                    .gap(space.control_gap)
                                    .child(typography(
                                        div().child(target.clone()),
                                        TypographyRole::Body,
                                        ControlSize::Medium,
                                        cx,
                                    ))
                                    .child(typography(
                                        div().child(t!(
                                            "studio.staleness.reasons_count",
                                            count = explanation.causes.len()
                                        )),
                                        TypographyRole::Caption,
                                        ControlSize::Small,
                                        cx,
                                    )),
                            )
                            .child(
                                action_button(
                                    SharedString::from(format!("stale-focus-{target}")),
                                    true,
                                    cx,
                                )
                                .label(t!("studio.contact_sheet.locate").to_string())
                                .ghost()
                                .with_size(ControlSize::XSmall)
                                .on_click(cx.listener(
                                    move |_, _, _, cx| {
                                        cx.emit(CreativeStudioEvent::SelectCanvasNode(
                                            target.clone(),
                                        ));
                                    },
                                )),
                            ),
                    ),
            );
        }

        v_flex()
            .w_full()
            .gap(space.section_gap)
            .p(space.panel_padding)
            .child(typography(
                div().child(t!("studio.staleness.summary", count = stale_entries.len())),
                TypographyRole::SectionTitle,
                ControlSize::Small,
                cx,
            ))
            .child(
                action_button("staleness-rerun-unlocked", true, cx)
                    .label(t!("studio.staleness.rerun_unlocked").to_string())
                    .primary()
                    .with_size(ControlSize::Small)
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(CreativeStudioEvent::RerunStaleUnlockedNodes);
                    })),
            )
            .child(list)
            .into_any_element()
    }

    fn render_recipe_library(&self, cx: &mut Context<Self>) -> AnyElement {
        let space = cx.global::<AppTheme>().style.space.clone();
        if self.state.subgraph_recipes.is_empty() {
            return EmptyState::new(
                "studio-recipes-empty",
                concept(Concept::Canvas),
                t!("studio.recipes.empty").to_string(),
            )
            .variant(EmptyStateVariant::Inline)
            .into_any_element();
        }

        let mut list = v_flex().w_full().gap(space.control_gap);
        for recipe in &self.state.subgraph_recipes {
            let recipe_id = recipe.id.clone();
            list = list.child(
                Surface::new()
                    .variant(SurfaceVariant::Card)
                    .padding(space.control_gap)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(space.control_gap)
                            .child(
                                v_flex()
                                    .gap(space.control_gap)
                                    .child(typography(
                                        div().child(recipe.name.clone()),
                                        TypographyRole::Body,
                                        ControlSize::Medium,
                                        cx,
                                    ))
                                    .child(typography(
                                        div().child(t!(
                                            "studio.recipes.node_count",
                                            nodes = recipe.nodes.len(),
                                            edges = recipe.edges.len()
                                        )),
                                        TypographyRole::Caption,
                                        ControlSize::Small,
                                        cx,
                                    )),
                            )
                            .child(
                                action_button(
                                    SharedString::from(format!("recipe-apply-{recipe_id}")),
                                    true,
                                    cx,
                                )
                                .label(t!("studio.recipes.instantiate").to_string())
                                .primary()
                                .with_size(ControlSize::XSmall)
                                .on_click(cx.listener(
                                    move |_, _, _, cx| {
                                        cx.emit(CreativeStudioEvent::InstantiateRecipe {
                                            recipe_id: recipe_id.clone(),
                                        });
                                    },
                                )),
                            ),
                    ),
            );
        }

        v_flex()
            .w_full()
            .gap(space.section_gap)
            .p(space.panel_padding)
            .child(list)
            .into_any_element()
    }

    fn render_script_canvas_sync(&self, cx: &mut Context<Self>) -> AnyElement {
        let space = cx.global::<AppTheme>().style.space.clone();
        let anchors = self.state.script_canvas_index.anchors();
        if anchors.is_empty() {
            return EmptyState::new(
                "studio-script-sync-empty",
                concept(Concept::Document),
                t!("studio.script_sync.empty").to_string(),
            )
            .variant(EmptyStateVariant::Inline)
            .into_any_element();
        }

        let mut list = v_flex().w_full().gap(space.control_gap);
        for (idx, anchor) in anchors.iter().enumerate() {
            let mut chips = h_flex().gap(space.control_gap);
            for node_id in &anchor.linked_nodes {
                let target = node_id.clone();
                let highlighted = self.state.highlighted_canvas_nodes.contains(node_id);
                chips = chips.child(
                    action_button(
                        SharedString::from(format!("sync-anchor-{idx}-{target}")),
                        true,
                        cx,
                    )
                    .label(target.clone())
                    .outline()
                    .selected(highlighted)
                    .with_size(ControlSize::XSmall)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(CreativeStudioEvent::SelectCanvasNode(target.clone()));
                    })),
                );
            }
            list = list.child(
                Surface::new()
                    .variant(SurfaceVariant::Card)
                    .padding(space.control_gap)
                    .child(
                        v_flex()
                            .w_full()
                            .gap(space.control_gap)
                            .child(typography(
                                div().child(anchor.heading.clone()),
                                TypographyRole::Body,
                                ControlSize::Medium,
                                cx,
                            ))
                            .child(typography(
                                div().child(anchor.doc_path.clone()),
                                TypographyRole::Caption,
                                ControlSize::Small,
                                cx,
                            ))
                            .child(chips),
                    ),
            );
        }

        v_flex()
            .w_full()
            .gap(space.section_gap)
            .p(space.panel_padding)
            .child(typography(
                div().child(t!("studio.script_sync.summary", count = anchors.len())),
                TypographyRole::SectionTitle,
                ControlSize::Small,
                cx,
            ))
            .child(list)
            .into_any_element()
    }
}

fn duration_from_milliseconds(milliseconds: u64) -> std::time::Duration {
    std::time::Duration::new(
        milliseconds / 1000,
        ((milliseconds % 1000) * 1_000_000) as u32,
    )
}

impl EventEmitter<CreativeStudioEvent> for CreativeStudioPanel {}

impl CreativeStudioPanel {
    fn handle_studio_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if self.state.inline_prompt.open
            || self.state.active_drawer != CreativeStudioDrawer::LightboxTriage
            || self.state.lightbox.is_none()
        {
            return;
        }
        let modifiers = event.keystroke.modifiers;
        if modifiers.control || modifiers.platform || modifiers.alt {
            return;
        }
        let key = event.keystroke.key.as_str();
        if !matches!(
            key,
            "1" | "2"
                | "3"
                | "4"
                | "s"
                | "S"
                | "x"
                | "X"
                | "enter"
                | "Enter"
                | "space"
                | " "
                | ","
                | "."
        ) {
            return;
        }
        let fps = self
            .state
            .rough_cut
            .as_ref()
            .map(|timeline| timeline.fps)
            .unwrap_or(24);
        let adopted = if matches!(key, "enter" | "Enter") {
            self.state.lightbox.as_ref().and_then(|session| {
                let take = session.active_take()?;
                if take.decision == TakeDecision::Adopted {
                    return None;
                }
                Some((session.node_id.clone(), take.take_id.clone()))
            })
        } else {
            None
        };
        self.state.handle_lightbox_key(key, fps);
        if let Some((node_id, take_id)) = adopted {
            cx.emit(CreativeStudioEvent::AdoptTake { node_id, take_id });
        }
        cx.stop_propagation();
        cx.notify();
    }
}

impl Render for CreativeStudioPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.reset_inputs {
            self.reset_inputs = false;
            self.inline_prompt_input
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.pin_to_fix_input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        let colors = cx.global::<AppTheme>().colors.clone();
        let (title, body) = match self.state.active_drawer {
            CreativeStudioDrawer::Closed => return div().into_any_element(),
            CreativeStudioDrawer::RoughCutStrip => (
                t!("studio.rough_cut.title").to_string(),
                self.render_rough_cut(cx),
            ),
            CreativeStudioDrawer::LightboxTriage => (
                t!("studio.lightbox.title").to_string(),
                self.render_lightbox(cx),
            ),
            CreativeStudioDrawer::MatrixShoot => (
                t!("studio.matrix.title").to_string(),
                self.render_matrix_shoot(cx),
            ),
            CreativeStudioDrawer::EntityContactSheet => (
                t!("studio.contact_sheet.title").to_string(),
                self.render_contact_sheet(cx),
            ),
            CreativeStudioDrawer::AudioFirstPlanner => (
                t!("studio.audio_first.title").to_string(),
                self.render_audio_first(cx),
            ),
            CreativeStudioDrawer::StalenessInspector => (
                t!("studio.staleness.title").to_string(),
                self.render_staleness_inspector(cx),
            ),
            CreativeStudioDrawer::RecipeLibrary => (
                t!("studio.recipes.title").to_string(),
                self.render_recipe_library(cx),
            ),
            CreativeStudioDrawer::ScriptCanvasSync => (
                t!("studio.script_sync.title").to_string(),
                self.render_script_canvas_sync(cx),
            ),
        };

        v_flex()
            .size_full()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event, _, cx| this.handle_studio_key(event, cx)))
            .bg(colors.surface.panel)
            .border_l_1()
            .border_color(colors.border.subtle)
            .child(self.render_drawer_header(title, cx))
            .child(self.render_drawer_nav(cx))
            .when_some(
                self.state
                    .status_message
                    .clone()
                    .filter(|message| !message.trim().is_empty()),
                |el, message| {
                    el.child(
                        InlineAlert::new("studio-status-banner", message)
                            .tone(StatusTone::Info)
                            .dismissible(true)
                            .on_close(cx.listener(|this, _, _, cx| {
                                this.state.status_message = None;
                                cx.notify();
                            })),
                    )
                },
            )
            .child(ScrollRegion::new("creative-studio-scroll").child(body))
            .into_any_element()
    }
}
