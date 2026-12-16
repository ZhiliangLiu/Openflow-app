use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

use app::{AssetType, NleExportFormat, WorkspacePath};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, Size as ControlSize};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use project_model::{
    AnnotationCategory, BudgetStatus, ContinuityCheck, ContinuityIssue, ContinuityIssueKind,
    ContinuityReport, CutPointPair, LightboxTake, MatrixCell, ProjectBudgetLedger, RecipeParamKind,
    RoughCutShot, RoughCutTimeline, SemanticSnapshot, ShotSourceKind, StalenessCause,
    SubgraphRecipe, SymbolCategory, TakeDecision, TriageCommand,
};
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::icons::{Concept, concept};
use crate::design::media::cache::{DecodeTier, ThumbnailCache, ThumbnailRequest};
use crate::design::media::card::frame_presentation;
use crate::design::media::extract::ExtractionService;
use crate::design::media::frame::{MediaFit, MediaFrame, MediaItem, MediaSource, MediaState};
use crate::design::{
    CheckboxField, ColumnAlign, ColumnWidth, EmptyState, EmptyStateVariant, InlineAlert,
    InputField, ScrollRegion, SimpleTable, StatusBadge, StatusDot, StatusTone, Surface,
    SurfaceVariant, TableColumn, TableRow, TabItem, Tabs, TabsVariant, ToggleChip, IconButton,
    SelectTrigger, action_button, action_button_sized, check_menu_item, menu_item,
    reference_source_address, typography,
};
use crate::format;
use crate::state::AppState;
use crate::workspace::creative_studio::{
    CreativeStudioDrawer, CreativeStudioState, media_asset_type,
};

const LIGHTBOX_MEDIA_ASPECT: f32 = 16.0 / 9.0;
const LIGHTBOX_CARD_MIN_WIDTH: Pixels = px(200.);
const ROUGH_CUT_THUMBNAIL_WIDTH: Pixels = px(64.);
const ROUGH_CUT_CUT_FRAME_WIDTH: Pixels = px(96.);
const MATRIX_SELECTION_COLUMN_WIDTH: Pixels = px(40.);
const MATRIX_COST_COLUMN_WIDTH: Pixels = px(96.);
const MATRIX_BADGE_LIMIT: usize = 3;
const THUMBNAIL_CACHE_BYTES: usize = 64 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DrawerNavEntry {
    drawer: CreativeStudioDrawer,
    icon: Concept,
    label: &'static str,
}

const PRODUCTION_DRAWERS: [DrawerNavEntry; 3] = [
    DrawerNavEntry {
        drawer: CreativeStudioDrawer::RoughCutStrip,
        icon: Concept::Video,
        label: "studio.rough_cut.title",
    },
    DrawerNavEntry {
        drawer: CreativeStudioDrawer::LightboxTriage,
        icon: Concept::Image,
        label: "studio.lightbox.title",
    },
    DrawerNavEntry {
        drawer: CreativeStudioDrawer::MatrixShoot,
        icon: Concept::MediaModels,
        label: "studio.matrix.title",
    },
];

const REVIEW_DRAWERS: [DrawerNavEntry; 5] = [
    DrawerNavEntry {
        drawer: CreativeStudioDrawer::EntityContactSheet,
        icon: Concept::AssetLibrary,
        label: "studio.contact_sheet.title",
    },
    DrawerNavEntry {
        drawer: CreativeStudioDrawer::AudioFirstPlanner,
        icon: Concept::Audio,
        label: "studio.audio_first.title",
    },
    DrawerNavEntry {
        drawer: CreativeStudioDrawer::StalenessInspector,
        icon: Concept::Retry,
        label: "studio.staleness.title",
    },
    DrawerNavEntry {
        drawer: CreativeStudioDrawer::RecipeLibrary,
        icon: Concept::Canvas,
        label: "studio.recipes.title",
    },
    DrawerNavEntry {
        drawer: CreativeStudioDrawer::ScriptCanvasSync,
        icon: Concept::Document,
        label: "studio.script_sync.title",
    },
];

fn drawer_nav_groups() -> [&'static [DrawerNavEntry]; 2] {
    [&PRODUCTION_DRAWERS, &REVIEW_DRAWERS]
}

const ROUGH_CUT_EXPORTS: [(NleExportFormat, &str, &str); 3] = [
    (
        NleExportFormat::Otio,
        "export-otio",
        "studio.rough_cut.export.otio",
    ),
    (
        NleExportFormat::Fcpxml,
        "export-fcpxml",
        "studio.rough_cut.export.fcpxml",
    ),
    (
        NleExportFormat::CapCutDraft,
        "export-capcut",
        "studio.rough_cut.export.capcut",
    ),
];

const ANNOTATION_CATEGORIES: [AnnotationCategory; 8] = [
    AnnotationCategory::Anatomy,
    AnnotationCategory::Wardrobe,
    AnnotationCategory::FaceDrift,
    AnnotationCategory::Lighting,
    AnnotationCategory::Composition,
    AnnotationCategory::Motion,
    AnnotationCategory::Artifact,
    AnnotationCategory::Other,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TakeAdoptAction {
    Hidden,
    Primary,
    Secondary,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CutSide {
    title: String,
    node_id: String,
    frame_index: u64,
    media: Option<(WorkspacePath, AssetType)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CreativeStudioEvent {
    CloseDrawer,
    InlinePromptClosed,
    DrawerOpened(CreativeStudioDrawer),
    ExportRoughCut(NleExportFormat),
    RenderRoughCutPreview,
    OpenTakeMedia {
        label: String,
        path: String,
    },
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
        params: BTreeMap<String, String>,
    },
    RunContinuityCheck {
        node_id: String,
        take_id: String,
        media_path: String,
        reference_media_path: Option<String>,
        expected_aspect_ratio: Option<(u32, u32)>,
        reference_entity: Option<String>,
    },
    SynthesizeScratchAudio,
    ExportDialogueSrt,
}

#[derive(Default)]
struct StudioInterest {
    visible: Vec<ThumbnailRequest>,
    prefetch: Vec<ThumbnailRequest>,
}

#[derive(Clone)]
struct StudioPosters {
    service: Entity<ExtractionService>,
    active: Rc<Cell<bool>>,
}

impl StudioPosters {
    fn replace(&self, videos: &[MediaItem], cx: &mut App) {
        let was_active = self.active.replace(!videos.is_empty());
        if was_active || !videos.is_empty() {
            self.service.update(cx, |service, cx| {
                service.set_active(
                    "creative-studio",
                    videos.iter().map(|item| item.id().clone()).collect(),
                    cx,
                );
                service.request_items(videos, cx);
            });
        }
    }
}

struct StudioFrames {
    project: Option<String>,
    revision: u64,
    cache: Entity<ThumbnailCache>,
    posters: StudioPosters,
    interest: Rc<RefCell<StudioInterest>>,
    scale: f32,
}

impl StudioFrames {
    fn frame(
        &self,
        id: SharedString,
        source: MediaSource,
        kind: AssetType,
        fit: MediaFit,
        width: Pixels,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let size = Size {
            width,
            height: width / LIGHTBOX_MEDIA_ASPECT,
        };
        let source = match source {
            MediaSource::ProjectFile(_) if self.project.is_none() => {
                MediaSource::Placeholder(MediaState::Missing)
            }
            source => source,
        };
        let key = match &source {
            MediaSource::ProjectFile(path) => SharedString::from(format!(
                "studio-file-{}-{}",
                self.project.as_deref().unwrap_or_default(),
                path.as_str()
            )),
            _ => id.clone(),
        };
        let item = MediaItem::new(key, id.clone(), kind, source.clone()).revision(self.revision);
        let request = ThumbnailRequest::new(item, size, self.scale, fit, DecodeTier::Thumbnail);
        let presentation = self
            .posters
            .service
            .read(cx)
            .poster(&request.item)
            .as_ref()
            .map(frame_presentation)
            .unwrap_or_else(|| self.cache.read(cx).presentation(&request));
        let interest = self.interest.clone();
        div()
            .relative()
            .w_full()
            .child(
                MediaFrame::new(id, source)
                    .asset_type(kind)
                    .presentation(presentation)
                    .fit(fit)
                    .aspect(Some(LIGHTBOX_MEDIA_ASPECT))
                    .paint_size((width == ROUGH_CUT_THUMBNAIL_WIDTH).then_some(size))
                    .filmstrip(width == ROUGH_CUT_THUMBNAIL_WIDTH),
            )
            .child(
                canvas(
                    move |bounds, window, _| {
                        let mut viewport = window.content_mask().bounds;
                        let mut request = request;
                        request.frame = bounds.size;
                        request.scale = window.scale_factor();
                        if bounds.intersects(&viewport) {
                            interest.borrow_mut().visible.push(request);
                        } else {
                            viewport.origin.y -= bounds.size.height;
                            viewport.size.height += bounds.size.height * 2.;
                            if bounds.intersects(&viewport) {
                                interest.borrow_mut().prefetch.push(request);
                            }
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
    }

    fn commit(self) -> impl IntoElement {
        canvas(
            move |_, window, cx| {
                let Self {
                    cache,
                    posters,
                    interest,
                    ..
                } = self;
                window.defer(cx, move |window, cx| {
                    let StudioInterest { visible, prefetch } = interest.take();
                    let videos: Vec<_> = visible
                        .iter()
                        .chain(&prefetch)
                        .filter(|r| {
                            r.item.asset_type() == AssetType::Video
                                && matches!(r.item.source(), MediaSource::ProjectFile(_))
                        })
                        .map(|r| r.item.clone())
                        .collect();
                    cache.update(cx, |cache, cx| {
                        cache.replace_interest(visible, prefetch, window, cx)
                    });
                    posters.replace(&videos, cx);
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }
}

pub struct CreativeStudioPanel {
    app_state: Entity<AppState>,
    cache: Entity<ThumbnailCache>,
    posters: StudioPosters,
    state: CreativeStudioState,
    inline_prompt_input: Entity<InputState>,
    pin_to_fix_input: Entity<InputState>,
    recipe_inputs: BTreeMap<String, Entity<InputState>>,
    recipe_subscriptions: Vec<Subscription>,
    inline_prompt_snapshot: Option<Arc<SemanticSnapshot>>,
    reset_inputs: bool,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl CreativeStudioPanel {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let inline_prompt_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("studio.inline_prompt.placeholder").to_string())
        });
        let input = inline_prompt_input.clone();
        let handle = app_state.read(cx).handle().clone();
        let cache = cx.new(|cx| ThumbnailCache::new(handle.clone(), THUMBNAIL_CACHE_BYTES, cx));
        let extractor = ExtractionService::ensure(cx, Some(handle));
        let mut subscriptions = vec![
            cx.observe(&cache, |_, _, cx| cx.notify()),
            cx.observe(&extractor, |_, _, cx| cx.notify()),
        ];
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
            app_state,
            cache,
            posters: StudioPosters {
                service: extractor,
                active: Rc::default(),
            },
            state: CreativeStudioState::new(),
            inline_prompt_input,
            pin_to_fix_input,
            recipe_inputs: BTreeMap::new(),
            recipe_subscriptions: Vec::new(),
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

    pub fn request_drawer(&mut self, drawer: CreativeStudioDrawer, cx: &mut Context<Self>) {
        self.state.active_drawer = drawer;
        cx.emit(CreativeStudioEvent::DrawerOpened(drawer));
        cx.notify();
    }

    pub fn toggle_drawer(&mut self, drawer: CreativeStudioDrawer, cx: &mut Context<Self>) {
        if self.state.active_drawer == drawer {
            self.state.active_drawer = CreativeStudioDrawer::Closed;
        } else {
            self.request_drawer(drawer, cx);
        }
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
    }

    pub fn sync_panel_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reset_inputs {
            self.reset_inputs = false;
            self.inline_prompt_input
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.pin_to_fix_input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        if !self.is_drawer_open() {
            self.posters.replace(&[], cx);
            self.cache.update(cx, |cache, cx| {
                cache.replace_interest(Vec::new(), Vec::new(), window, cx)
            });
        }
    }

    pub fn reset_project_state(&mut self, cx: &mut Context<Self>) {
        self.state = CreativeStudioState::new();
        self.recipe_inputs.clear();
        self.recipe_subscriptions.clear();
        self.inline_prompt_snapshot = None;
        self.cache.update(cx, |cache, cx| cache.clear(cx));
        self.reset_inputs = true;
        cx.notify();
    }

    pub fn set_project_studio_state(
        &mut self,
        ledger: ProjectBudgetLedger,
        recipes: Vec<SubgraphRecipe>,
        cx: &mut Context<Self>,
    ) {
        self.state.budget_ledger = ledger;
        self.state.subgraph_recipes = recipes;
        if let Some(active) = self.state.active_recipe.clone()
            && !self
                .state
                .subgraph_recipes
                .iter()
                .any(|recipe| recipe.id == active)
        {
            self.state.active_recipe = None;
            self.state.recipe_param_values.clear();
            self.state.recipe_issues.clear();
            self.recipe_inputs.clear();
            self.recipe_subscriptions.clear();
        }
        cx.notify();
    }

    pub fn configure_recipe(
        &mut self,
        recipe_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(recipe) = self
            .state
            .subgraph_recipes
            .iter()
            .find(|recipe| recipe.id == recipe_id)
            .cloned()
        else {
            return;
        };
        self.state.select_recipe(&recipe);
        self.recipe_inputs.clear();
        self.recipe_subscriptions.clear();
        for param in &recipe.params {
            let default = self
                .state
                .recipe_param_values
                .get(&param.key)
                .cloned()
                .unwrap_or_default();
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(default)
                    .placeholder(param.label.clone())
            });
            let key = param.key.clone();
            let source = input.clone();
            self.recipe_subscriptions.push(cx.subscribe_in(
                &input,
                window,
                move |this, _, event: &InputEvent, _, cx| match event {
                    InputEvent::Change => {
                        this.state
                            .recipe_param_values
                            .insert(key.clone(), source.read(cx).value().to_string());
                        this.state.recipe_issues.clear();
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } | InputEvent::Focus | InputEvent::Blur => {
                        cx.notify()
                    }
                },
            ));
            self.recipe_inputs.insert(param.key.clone(), input);
        }
        cx.notify();
    }

    pub fn set_recipe_param(
        &mut self,
        key: &str,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(input) = self.recipe_inputs.get(key) {
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
        self.state
            .recipe_param_values
            .insert(key.to_owned(), value.to_owned());
        cx.notify();
    }

    fn recipe_issue_message(
        &self,
        issue: &crate::workspace::creative_studio::RecipeValidationIssue,
    ) -> String {
        let field = issue.param.clone().unwrap_or_default();
        match issue.code.as_str() {
            "project_model.recipe.missing_param" => {
                t!("studio.recipes.error.missing_param", field = field).to_string()
            }
            "project_model.recipe.invalid_choice" => {
                t!("studio.recipes.error.invalid_choice", field = field).to_string()
            }
            _ => crate::i18n::localize_code(&issue.code, &serde_json::Map::new()),
        }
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

    pub fn render_inline_prompt_bar_for_entity(
        panel: &Entity<Self>,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let (open, count, locked_guard, can_submit, error, drawer_open, inline_prompt_input) = {
            let view = panel.read(cx);
            if !view.state.inline_prompt.open {
                return None;
            }
            (
                view.state.inline_prompt.open,
                view.state.inline_prompt.selected_nodes.len(),
                view.state.inline_prompt.respect_locked_nodes,
                !view.state.inline_prompt.draft_instruction.trim().is_empty(),
                view.state.inline_prompt.error.clone(),
                view.is_drawer_open(),
                view.inline_prompt_input.clone(),
            )
        };
        if !open {
            return None;
        }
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
                                    "studio.inline_prompt.nodes",
                                    count = format::integer(count as i64)
                                )
                                .to_string(),
                            ))
                            .when(locked_guard, |element| {
                                element.child(StatusBadge::new(
                                    StatusTone::Neutral,
                                    t!("studio.staleness.locked_protected").to_string(),
                                ))
                            }),
                    )
                    .child(
                        div().flex_1().min_w_0().child(
                            InputField::new(&inline_prompt_input)
                                .aria_label(t!("studio.inline_prompt.placeholder").to_string())
                                .with_size(ControlSize::Small),
                        ),
                    )
                    .child(
                        action_button("studio-inline-submit", can_submit, cx)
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
                        action_button("studio-inline-dismiss", true, cx)
                            .label(t!("shell.action.cancel").to_string())
                            .ghost()
                            .with_size(ControlSize::Small)
                            .on_click(move |_, _, cx| {
                                dismiss_panel.update(cx, |this, cx| {
                                    this.state.inline_prompt.close();
                                    this.inline_prompt_snapshot = None;
                                    cx.emit(CreativeStudioEvent::InlinePromptClosed);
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
                    .child(InlineAlert::new("studio-inline-error", error).tone(StatusTone::Danger))
            })
            .into_any_element();

        Some(
            div()
                .on_key_down(move |event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key != "escape" {
                        return;
                    }
                    escape_panel.update(cx, |this, cx| {
                        this.state.inline_prompt.close();
                        this.inline_prompt_snapshot = None;
                        cx.emit(CreativeStudioEvent::InlinePromptClosed);
                        cx.stop_propagation();
                        cx.notify();
                    });
                })
                .child(bar)
                .into_any_element(),
        )
    }

    pub fn render_inline_prompt_bar(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.state.inline_prompt.open {
            return None;
        }
        let theme = cx.global::<AppTheme>();
        let space = theme.style.space.clone();
        let count = self.state.inline_prompt.selected_nodes.len();
        let locked_guard = self.state.inline_prompt.respect_locked_nodes;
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
                        div().flex_1().min_w_0().child(
                            InputField::new(&self.inline_prompt_input)
                                .aria_label(t!("studio.inline_prompt.placeholder").to_string())
                                .with_size(ControlSize::Small),
                        ),
                    )
                    .child(
                        action_button("studio-inline-submit", can_submit, cx)
                            .label(t!("agent.composer.send").to_string())
                            .when(!self.is_drawer_open(), |button| button.primary())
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
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .gap(space.control_gap)
            .py(space.control_gap)
            .border_b(theme.style.border.width)
            .border_color(border_subtle)
            .child(div().flex_1().min_w_0().child(typography(
                div().truncate().child(title),
                TypographyRole::PanelTitle,
                theme.style.default_size,
                cx,
            )))
            .child(
                IconButton::new(
                    "studio-drawer-close",
                    concept(Concept::Close),
                    t!("shell.action.close").to_string(),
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
        let theme = cx.global::<AppTheme>();
        let space = theme.style.space.clone();
        let entries = drawer_nav_groups()
            .into_iter()
            .flat_map(|group| group.iter().copied())
            .collect::<Vec<_>>();
        let selected_index = entries
            .iter()
            .position(|entry| entry.drawer == self.state.active_drawer);
        let nav_entries = entries.clone();
        let tabs = entries
            .iter()
            .fold(
                Tabs::new("studio-drawer-tabs").variant(TabsVariant::Solid)
                    .menu(true)
                    .menu_label(t!("studio.drawer.more"))
                    .selected_index(selected_index),
                |tabs, entry| {
                    tabs.item(TabItem::new(t!(entry.label).to_string()).icon(concept(entry.icon)))
                },
            )
            .on_select(cx.processor(move |this, index: usize, window, cx| {
                if let Some(entry) = nav_entries.get(index) {
                    this.request_drawer(entry.drawer, cx);
                    this.focus(window, cx);
                }
            }));
        v_flex()
            .w_full()
            .flex_shrink_0()
            .py(space.control_gap)
            .child(tabs)
            .into_any_element()
    }

    fn render_rough_cut(&self, frames: &StudioFrames, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let space = theme.style.space.clone();
        let Some(tl) = self.state.rough_cut.as_ref() else {
            return EmptyState::new(
                "studio-rough-cut-empty",
                concept(Concept::Video),
                t!("studio.rough_cut.no_nodes").to_string(),
            )
            .description(t!("studio.rough_cut.no_nodes_hint").to_string())
            .variant(EmptyStateVariant::Inline)
            .into_any_element();
        };
        if tl.shots.is_empty() {
            return EmptyState::new(
                "studio-rough-cut-empty",
                concept(Concept::Video),
                t!("studio.rough_cut.empty").to_string(),
            )
            .description(t!("studio.rough_cut.no_nodes_hint").to_string())
            .variant(EmptyStateVariant::Inline)
            .into_any_element();
        }

        let coverage = tl.adopted_video_coverage();
        let coverage_pct = (coverage * 100.0).round() as u32;
        let total_secs = format::media_duration(duration_from_milliseconds(tl.total_duration_ms));
        let summary_label = format!(
            "{} · {}",
            tl.title,
            t!(
                "studio.rough_cut.summary",
                shots = tl.shots.len(),
                duration = total_secs,
                coverage = format::percentage(coverage_pct)
            )
        );
        let max_shot_duration = tl
            .shots
            .iter()
            .map(|shot| shot.duration_ms)
            .max()
            .unwrap_or_default();

        let mut list = v_flex().w_full().gap(space.control_gap);
        for shot in &tl.shots {
            let node_id = shot.node_id.clone();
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
            let media_source = studio_media_source(shot.visual_path.as_deref());
            let media_id = SharedString::from(format!("rough-cut-media-{}", shot.node_id));
            let duration_fraction = if max_shot_duration == 0 {
                0.
            } else {
                shot.duration_ms as f32 / max_shot_duration as f32
            };
            let card_id = SharedString::from(format!("rough-cut-shot-{}", shot.node_id));
            list = list.child(
                div().id(card_id).test_support().child(
                    Surface::new()
                        .variant(SurfaceVariant::Card)
                        .padding(space.control_gap)
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .gap(space.control_gap)
                                .child(div().w(ROUGH_CUT_THUMBNAIL_WIDTH).flex_shrink_0().child(
                                    frames.frame(
                                        media_id,
                                        media_source,
                                        media_asset_type(
                                            shot.visual_path.as_deref().unwrap_or_default(),
                                        ),
                                        MediaFit::Cover,
                                        ROUGH_CUT_THUMBNAIL_WIDTH,
                                        cx,
                                    ),
                                ))
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap(space.control_gap)
                                        .child(typography(
                                            div().truncate().child(shot_heading(shot)),
                                            TypographyRole::Body,
                                            ControlSize::Medium,
                                            cx,
                                        ))
                                        .child(typography(
                                            div().truncate().child(shot_meta(shot)),
                                            TypographyRole::Caption,
                                            ControlSize::Small,
                                            cx,
                                        ))
                                        .child(
                                            div()
                                                .w_full()
                                                .h(theme.style.border.width * 2.)
                                                .bg(theme.colors.surface.sunken)
                                                .child(
                                                    div()
                                                        .h_full()
                                                        .w(relative(
                                                            duration_fraction.clamp(0., 1.),
                                                        ))
                                                        .bg(theme.colors.text.muted),
                                                ),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .flex_shrink_0()
                                        .items_center()
                                        .gap(space.control_gap)
                                        .child(StatusBadge::new(tone, badge_text))
                                        .child(
                                            action_button_sized(
                                                SharedString::from(format!(
                                                    "rough-cut-focus-{node_id}"
                                                )),
                                                true,
                                                ControlSize::Small,
                                                cx,
                                            )
                                            .label(t!("studio.rough_cut.focus").to_string())
                                            .icon(concept(Concept::Focus))
                                            .ghost()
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
                ),
            );
        }

        let selected_cut = self
            .state
            .effective_cut_index()
            .and_then(|index| tl.cut_points.iter().find(|cut| cut.cut_index == index));
        let cut_section = selected_cut.map(|cut| {
            div().id("rough-cut-cut-inspector").test_support().child(
                Surface::new()
                    .variant(SurfaceVariant::Inset)
                    .padding(space.control_gap)
                    .child(
                        v_flex()
                            .w_full()
                            .gap(space.control_gap)
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .gap(space.control_gap)
                                    .child(typography(
                                        div().child(t!("studio.rough_cut.cut_inspector").to_string()),
                                        TypographyRole::Eyebrow,
                                        ControlSize::Small,
                                        cx,
                                    ))
                                    .when_some(cut_time_label(cut), |row, label| {
                                        row.child(typography(
                                            div().child(label),
                                            TypographyRole::Caption,
                                            ControlSize::Small,
                                            cx,
                                        ))
                                    }),
                            )
                            .child(cut_side_row(tl, cut, frames, cx))
                            .when(!cut.warnings.is_empty(), |el| {
                                el.child(
                                    h_flex()
                                        .w_full()
                                        .flex_wrap()
                                        .gap(space.control_gap)
                                        .children(cut.warnings.iter().map(|warning| {
                                            let key = cut_warning_key(warning);
                                            StatusBadge::new(
                                                StatusTone::Warning,
                                                t!(key).to_string(),
                                            )
                                        })),
                                )
                            }),
                    ),
            )
        });

        let mut cut_picker = h_flex()
            .id("rough-cut-cut-points")
            .test_support()
            .w_full()
            .flex_wrap()
            .gap(space.control_gap);
        for cut in &tl.cut_points {
            let cut_index = cut.cut_index;
            let selected = self.state.effective_cut_index() == Some(cut_index);
            cut_picker = cut_picker.child(
                ToggleChip::new(
                    SharedString::from(format!("rough-cut-point-{cut_index}")),
                    t!("studio.rough_cut.cut", index = cut_index + 1).to_string(),
                )
                .selected(selected)
                .on_change(cx.processor(move |this, _: bool, _, cx| {
                    this.state.selected_cut_index = Some(cut_index);
                    cx.notify();
                })),
            );
        }

        let export_menu_panel = cx.entity().downgrade();
        let export_bar = h_flex()
            .id("rough-cut-export-bar")
            .test_support()
            .w_full()
            .items_center()
            .justify_end()
            .flex_wrap()
            .gap(space.control_gap)
            .child(
                SelectTrigger::new("rough-cut-export-menu")
                    .label(t!("studio.rough_cut.export.label").to_string())
                    .with_size(ControlSize::Small)
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, cx| {
                        for (export_format, _, label) in ROUGH_CUT_EXPORTS {
                            let panel = export_menu_panel.clone();
                            menu = menu.item(menu_item(t!(label).to_string(), true, cx).on_click(
                                move |_, _, cx| {
                                    if panel
                                        .update(cx, |_, cx| {
                                            cx.emit(CreativeStudioEvent::ExportRoughCut(
                                                export_format,
                                            ));
                                        })
                                        .is_err()
                                    {
                                        logging::warn!(
                                            error.code = "ui.entity_update_failed",
                                            "creative studio export action is unavailable"
                                        );
                                    }
                                },
                            ));
                        }
                        menu
                    }),
            )
            .child(
                action_button("render-rough-cut-mp4", true, cx)
                    .label(t!("studio.rough_cut.render_preview").to_string())
                    .primary()
                    .with_size(ControlSize::Small)
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(CreativeStudioEvent::RenderRoughCutPreview);
                    })),
            );

        v_flex()
            .w_full()
            .size_full()
            .min_h_0()
            .gap(space.control_gap)
            .child(
                div().id("rough-cut-summary").test_support().w_full().child(
                    v_flex()
                        .w_full()
                        .gap(space.control_gap)
                        .child(typography(
                            div().truncate().child(summary_label.clone()),
                            TypographyRole::Caption,
                            ControlSize::Small,
                            cx,
                        ))
                        .child(
                            Progress::new("rough-cut-coverage")
                                .small()
                                .value((coverage * 100.).clamp(0., 100.))
                                .accessibility_label(summary_label),
                        ),
                ),
            )
            .child(export_bar)
            .when_some(self.state.last_preview_path.clone(), |el, preview_path| {
                el.child(div().w_full().min_w_0().truncate().child(typography(
                    div().child(t!("studio.rough_cut.preview_ready", path = preview_path)),
                    TypographyRole::Caption,
                    ControlSize::Small,
                    cx,
                )))
            })
            .when(tl.cut_points.len() > 1, |el| el.child(cut_picker))
            .when_some(cut_section, |el, cut| el.child(cut))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(ScrollRegion::new("studio-rough-cut-shots").child(list)),
            )
            .into_any_element()
    }

    fn render_lightbox(
        &self,
        frames: &StudioFrames,
        _window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let space = theme.style.space.clone();
        if self.state.lightbox.is_none() && self.state.lightbox_loading {
            return EmptyState::new(
                "studio-lightbox-loading",
                concept(Concept::AssetLibrary),
                t!("studio.lightbox.loading").to_string(),
            )
            .variant(EmptyStateVariant::Inline)
            .into_any_element();
        }
        let Some(session) = self.state.lightbox.as_ref() else {
            return EmptyState::new(
                "studio-lightbox-empty",
                concept(Concept::AssetLibrary),
                t!("studio.lightbox.select_node").to_string(),
            )
            .variant(EmptyStateVariant::Inline)
            .into_any_element();
        };
        if session.takes.is_empty() {
            return EmptyState::new(
                "studio-lightbox-empty",
                concept(Concept::AssetLibrary),
                t!("studio.lightbox.empty").to_string(),
            )
            .variant(EmptyStateVariant::Inline)
            .into_any_element();
        }

        let adoption_in_flight = self.state.adoption_in_flight.clone();
        let adoption_error = self.state.adoption_error.clone();
        let mut cards = h_flex().w_full().flex_wrap().gap(space.control_gap);
        for (idx, take) in session.takes.iter().enumerate() {
            let (tone, status_label) = match take.decision {
                TakeDecision::Adopted => (
                    StatusTone::Success,
                    t!("studio.lightbox.status.adopted").to_string(),
                ),
                TakeDecision::Shortlisted => (
                    StatusTone::Info,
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
            let in_flight = adoption_in_flight.as_deref() == Some(take.take_id.as_str());
            let can_adopt = !in_flight;
            let adopt_label = if in_flight {
                t!("studio.lightbox.adopting").to_string()
            } else {
                t!("studio.lightbox.adopt").to_string()
            };
            let adopt_action =
                take_adopt_action(take.decision, is_active, !take.annotations.is_empty());
            let node_id = session.node_id.clone();
            let take_id = take.take_id.clone();
            let (media_source, asset_type, can_open_media) = lightbox_media_source(take);
            let media_id = SharedString::from(format!("lightbox-media-{}", take.take_id));
            let preview_label = take.label.clone();
            let preview_path = take.media_path.clone();
            let caption = take_caption(take, can_open_media);
            let title_text = format!("[{}] {}", idx + 1, take.label);
            let title_tooltip = SharedString::from(title_text.clone());
            let annotation_label = t!(
                "studio.lightbox.annotations",
                count = take.annotations.len()
            )
            .to_string();
            let annotation_tooltip = SharedString::from(annotation_label.clone());
            let caption_tooltip =
                SharedString::from(format!("{caption} · {annotation_label}"));
            let frame = div().relative().w_full().child(frames.frame(
                media_id,
                media_source,
                asset_type,
                MediaFit::Contain,
                LIGHTBOX_CARD_MIN_WIDTH,
                cx,
            ));
            let frame = if is_active {
                frame.child(render_region_grid(self.state.pin_to_fix_zone, cx))
            } else {
                frame
            };
            let shortlisted = take.decision == TakeDecision::Shortlisted;
            let shortlist_tip =
                SharedString::from(t!("studio.lightbox.action.shortlist_tooltip").to_string());
            let reject_tip =
                SharedString::from(t!("studio.lightbox.action.reject_tooltip").to_string());
            let shortlist_button = IconButton::new(
                SharedString::from(format!("lightbox-shortlist-{}", take.take_id)),
                concept(Concept::Focus),
                t!("studio.lightbox.action.shortlist").to_string(),
            )
            .with_size(ControlSize::Small)
            .selected(shortlisted)
            .toggled(shortlisted)
            .tooltip(shortlist_tip)
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(session) = this.state.lightbox.as_mut() {
                    session.apply(TriageCommand::FocusSlot(idx));
                    session.apply(TriageCommand::ToggleShortlistActive);
                }
                this.focus(window, cx);
                cx.notify();
            }));
            let reject_button = IconButton::new(
                SharedString::from(format!("lightbox-reject-{}", take.take_id)),
                concept(Concept::Close),
                t!("studio.lightbox.action.reject").to_string(),
            )
            .with_size(ControlSize::Small)
            .tooltip(reject_tip)
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(session) = this.state.lightbox.as_mut() {
                    session.apply(TriageCommand::FocusSlot(idx));
                    session.apply(TriageCommand::RejectActive);
                }
                this.focus(window, cx);
                cx.notify();
            }));

            cards = cards.child(
                div()
                    .flex_basis(relative(0.45))
                    .min_w(LIGHTBOX_CARD_MIN_WIDTH)
                    .flex_grow(1.)
                    .child(
                        Surface::new()
                            .variant(take_card_variant(take.decision, is_active))
                            .padding(space.control_gap)
                            .interactive(SharedString::from(format!(
                                "lightbox-card-{}",
                                take.take_id
                            )))
                            .selected(is_active)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(session) = this.state.lightbox.as_mut() {
                                    session.apply(project_model::TriageCommand::FocusSlot(idx));
                                }
                                this.focus(window, cx);
                                cx.notify();
                            }))
                            .child(
                                v_flex()
                                    .w_full()
                                    .min_w_0()
                                    .gap(space.control_gap)
                                    .child(frame)
                                    .child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "lightbox-title-{}",
                                                take.take_id
                                            )))
                                            .w_full()
                                            .min_w_0()
                                            .tooltip(move |window, cx| {
                                                Tooltip::new(title_tooltip.clone())
                                                    .build(window, cx)
                                            })
                                            .child(typography(
                                                div().truncate().child(title_text),
                                                TypographyRole::Body,
                                                ControlSize::Medium,
                                                cx,
                                            )),
                                    )
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(space.control_gap)
                                            .when(is_active, |row| {
                                                row.child(StatusBadge::new(
                                                    StatusTone::Info,
                                                    t!("studio.lightbox.current").to_string(),
                                                ))
                                            })
                                            .child(StatusBadge::new(tone, status_label)),
                                    )
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .min_w_0()
                                            .items_center()
                                            .justify_between()
                                            .gap(space.control_gap)
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "lightbox-caption-{}",
                                                        take.take_id
                                                    )))
                                                    .flex_1()
                                                    .min_w_0()
                                                    .tooltip(move |window, cx| {
                                                        Tooltip::new(caption_tooltip.clone())
                                                            .build(window, cx)
                                                    })
                                                    .child(typography(
                                                        div().truncate().child(caption),
                                                        TypographyRole::Caption,
                                                        ControlSize::Small,
                                                        cx,
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "lightbox-annotations-{}",
                                                        take.take_id
                                                    )))
                                                    .flex_shrink_0()
                                                    .tooltip(move |window, cx| {
                                                        Tooltip::new(annotation_tooltip.clone())
                                                            .build(window, cx)
                                                    })
                                                    .child(typography(
                                                        div().child(annotation_label),
                                                        TypographyRole::Caption,
                                                        ControlSize::Small,
                                                        cx,
                                                    )),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .items_center()
                                            .justify_between()
                                            .flex_wrap()
                                            .gap(space.control_gap)
                                            .child(
                                                h_flex()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap(space.control_gap)
                                                    .child(shortlist_button)
                                                    .child(reject_button)
                                                    .when(can_open_media, |row| {
                                                        row.child(
                                                            action_button_sized(
                                                                SharedString::from(format!(
                                                                    "lightbox-open-{}",
                                                                    take.take_id
                                                                )),
                                                                true,
                                                                ControlSize::Small,
                                                                cx,
                                                            )
                                                            .label(
                                                                t!("studio.lightbox.open_preview")
                                                                    .to_string(),
                                                            )
                                                            .icon(concept(Concept::Expand))
                                                            .ghost()
                                                            .on_click(cx.listener(
                                                                move |_, _, _, cx| {
                                                                    cx.emit(
                                                                        CreativeStudioEvent::OpenTakeMedia {
                                                                            label: preview_label
                                                                                .clone(),
                                                                            path: preview_path
                                                                                .clone(),
                                                                        },
                                                                    );
                                                                },
                                                            )),
                                                        )
                                                    })
                                                    .when(!can_open_media, |row| {
                                                        row.child(typography(
                                                            div().child(
                                                                t!("studio.lightbox.no_preview")
                                                                    .to_string(),
                                                            ),
                                                            TypographyRole::Caption,
                                                            ControlSize::Small,
                                                            cx,
                                                        ))
                                                    }),
                                            )
                                            .when(adopt_action != TakeAdoptAction::Hidden, |row| {
                                                let button = action_button_sized(
                                                    SharedString::from(format!(
                                                        "lightbox-adopt-{}",
                                                        take.take_id
                                                    )),
                                                    can_adopt,
                                                    ControlSize::Small,
                                                    cx,
                                                )
                                                .label(adopt_label.clone());
                                                let button = match adopt_action {
                                                    TakeAdoptAction::Primary => button.primary(),
                                                    TakeAdoptAction::Secondary => button,
                                                    TakeAdoptAction::Hidden => button,
                                                };
                                                row.child(button.on_click(cx.listener(
                                                    move |_, _, _, cx| {
                                                        if !can_adopt {
                                                            return;
                                                        }
                                                        cx.emit(CreativeStudioEvent::AdoptTake {
                                                            node_id: node_id.clone(),
                                                            take_id: take_id.clone(),
                                                        });
                                                    },
                                                )))
                                            }),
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
                let region_label = t!(
                    "studio.lightbox.pin_to_fix.region",
                    row = row_idx + 1,
                    col = col_idx + 1
                )
                .to_string();
                let button = ToggleChip::new(
                    SharedString::from(format!("pin-zone-{col_idx}-{row_idx}")),
                    region_label.clone(),
                )
                .with_size(ControlSize::Small)
                .selected(selected)
                .accessibility_label(region_label.clone())
                .tooltip(region_label)
                .on_change(cx.processor(move |this, _: bool, _, cx| {
                    this.state.pin_to_fix_zone = (col_idx, row_idx);
                    cx.notify();
                }));
                row_el = row_el.child(button);
            }
            grid = grid.child(row_el);
        }

        let (zone_col, zone_row) = self.state.pin_to_fix_zone;
        let continuity_context = self.state.continuity_context.clone();
        let note_present = !self.state.pin_to_fix_note.trim().is_empty();
        let selected_category = self
            .state
            .pin_to_fix_category
            .unwrap_or(AnnotationCategory::Artifact);
        let category_label = annotation_category_label(selected_category);
        let category_panel = cx.entity().downgrade();
        let has_annotations = active_take
            .as_ref()
            .is_some_and(|take| !take.annotations.is_empty());
        let add_button = action_button("pin-to-fix-add", note_present, cx)
            .label(t!("studio.lightbox.pin_to_fix.add").to_string())
            .with_size(ControlSize::Small)
            .when(!note_present, |button| {
                button.tooltip(t!("studio.lightbox.pin_to_fix.note_required").to_string())
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if !note_present {
                    return;
                }
                if this
                    .state
                    .add_pin_to_fix_annotation_on_active_take(selected_category)
                    .is_some()
                {
                    this.pin_to_fix_input.update(cx, |input, cx| {
                        input.set_value("", window, cx);
                    });
                }
                cx.notify();
            }));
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
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .flex_wrap()
                            .gap(space.control_gap)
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
                            .child(
                                SelectTrigger::new("pin-to-fix-category")
                                    .label(category_label)
                                    .dropdown_menu(move |mut menu, _, cx| {
                                        for category in ANNOTATION_CATEGORIES {
                                            let panel = category_panel.clone();
                                            menu = menu.item(
                                                menu_item(
                                                    annotation_category_label(category),
                                                    true,
                                                    cx,
                                                )
                                                .on_click(move |_, _, cx| {
                                                    if panel
                                                        .update(cx, |this, cx| {
                                                            this.state.pin_to_fix_category =
                                                                Some(category);
                                                            cx.notify();
                                                        })
                                                        .is_err()
                                                    {
                                                        logging::warn!(
                                                            error.code = "ui.entity_update_failed",
                                                            "pin category unavailable"
                                                        );
                                                    }
                                                }),
                                            );
                                        }
                                        menu
                                    }),
                            ),
                    )
                    .child(grid)
                    .child(
                        InputField::new(&self.pin_to_fix_input)
                            .aria_label(t!("studio.lightbox.pin_to_fix.placeholder").to_string()),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .flex_wrap()
                            .gap(space.control_gap)
                            .child(add_button)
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
                                let continuity_context = continuity_context.clone();
                                el.child(
                                    action_button("lightbox-continuity-check", true, cx)
                                        .label(t!("studio.lightbox.continuity.run").to_string())
                                        .with_size(ControlSize::Small)
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.emit(CreativeStudioEvent::RunContinuityCheck {
                                                node_id: node_id.clone(),
                                                take_id: take.take_id.clone(),
                                                media_path: take.media_path.clone(),
                                                reference_media_path: continuity_context
                                                    .reference_media_path
                                                    .clone(),
                                                expected_aspect_ratio: continuity_context
                                                    .expected_aspect_ratio,
                                                reference_entity: continuity_context
                                                    .reference_entity
                                                    .clone(),
                                            });
                                        })),
                                )
                            }),
                    )
                    .when_some(active_report, |el, report| {
                        el.child(render_continuity_report(&report, cx))
                    }),
            );

        let fps = self
            .state
            .rough_cut
            .as_ref()
            .map(|timeline| timeline.fps)
            .unwrap_or(24);
        let active_media = session.active_take().and_then(|take| {
            (!take.media_path.is_empty()).then(|| (take.label.clone(), take.media_path.clone()))
        });
        let timecode = lightbox_timecode(session.playhead_ms, fps);
        let transport = h_flex()
            .id("lightbox-transport")
            .test_support()
            .w_full()
            .flex_shrink_0()
            .items_center()
            .flex_wrap()
            .gap(space.control_gap)
            .child(
                action_button_sized(
                    "lightbox-toggle-play",
                    active_media.is_some(),
                    ControlSize::Small,
                    cx,
                )
                .label(t!("studio.lightbox.open_preview").to_string())
                .icon(concept(Concept::Expand))
                .when(active_media.is_none(), |button| {
                    button.tooltip(t!("studio.lightbox.no_preview").to_string())
                })
                .on_click(cx.listener(move |_, _, _, cx| {
                    if let Some((label, path)) = active_media.clone() {
                        cx.emit(CreativeStudioEvent::OpenTakeMedia { label, path });
                    }
                })),
            )
            .child(
                action_button_sized("lightbox-step-back", true, ControlSize::Small, cx)
                    .label(t!("studio.lightbox.step_back").to_string())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.handle_lightbox_key(",", fps);
                        cx.notify();
                    })),
            )
            .child(
                action_button_sized("lightbox-step-forward", true, ControlSize::Small, cx)
                    .label(t!("studio.lightbox.step_forward").to_string())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.handle_lightbox_key(".", fps);
                        cx.notify();
                    })),
            )
            .child(typography(
                div().child(t!("studio.lightbox.playhead", position = timecode)),
                TypographyRole::Code,
                ControlSize::Small,
                cx,
            ));
        let retry_node_id = session.node_id.clone();

        let shortcuts = h_flex()
            .id("lightbox-shortcuts")
            .test_support()
            .w_full()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .gap(space.section_gap)
            .border_t(theme.style.border.width)
            .border_color(theme.colors.border.subtle)
            .pt(space.control_gap)
            .child(typography(
                div().child(t!("studio.lightbox.shortcuts").to_string()),
                TypographyRole::Caption,
                ControlSize::Small,
                cx,
            ))
            .child(shortcut_hint(
                "1-4",
                t!("studio.lightbox.shortcut.focus").to_string(),
                cx,
            ))
            .child(shortcut_hint(
                "S",
                t!("studio.lightbox.shortcut.shortlist").to_string(),
                cx,
            ))
            .child(shortcut_hint(
                "X",
                t!("studio.lightbox.shortcut.reject").to_string(),
                cx,
            ))
            .child(shortcut_hint(
                "Enter",
                t!("studio.lightbox.shortcut.adopt").to_string(),
                cx,
            ))
            .child(shortcut_hint(
                "Space",
                t!("studio.lightbox.shortcut.play").to_string(),
                cx,
            ))
            .child(shortcut_hint(
                ", .",
                t!("studio.lightbox.shortcut.step").to_string(),
                cx,
            ));

        v_flex()
            .w_full()
            .size_full()
            .min_h_0()
            .gap(space.section_gap)
            .child(transport)
            .child(
                div().flex_1().min_h_0().child(
                    ScrollRegion::new("studio-lightbox-scroll").child(
                        v_flex()
                            .w_full()
                            .gap(space.section_gap)
                            .pb(space.control_gap)
                            .child(cards)
                            .when_some(adoption_error, |el, (failed_take_id, message)| {
                                el.child(
                                    v_flex()
                                        .w_full()
                                        .gap(space.control_gap)
                                        .child(
                                            InlineAlert::new("studio-adopt-error", message)
                                                .tone(StatusTone::Danger),
                                        )
                                        .child(
                                            action_button_sized(
                                                "lightbox-adopt-retry",
                                                true,
                                                ControlSize::Small,
                                                cx,
                                            )
                                                .label(t!("studio.lightbox.retry").to_string())
                                                .on_click(cx.listener(move |_, _, _, cx| {
                                                    cx.emit(CreativeStudioEvent::AdoptTake {
                                                        node_id: retry_node_id.clone(),
                                                        take_id: failed_take_id.clone(),
                                                    });
                                                })),
                                        ),
                                )
                            })
                            .child(pin_section),
                    ),
                ),
            )
            .child(shortcuts)
            .into_any_element()
    }

    fn render_matrix_shoot(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let space = theme.style.space.clone();
        let Some(planned) = self.state.matrix_plan.as_ref() else {
            return v_flex()
                .w_full()
                .size_full()
                .child(
                    EmptyState::new(
                        "studio-matrix-empty",
                        concept(Concept::MediaModels),
                        t!("studio.matrix.title").to_string(),
                    )
                    .description(t!("studio.matrix.no_target").to_string())
                    .variant(EmptyStateVariant::Inline),
                )
                .into_any_element();
        };

        let total_cells = planned.plan.cells.len();
        let selected_indices = self.state.selected_matrix_indices();
        let selected_count = selected_indices.len();
        let selected_total = self.state.selected_matrix_total_cents();
        let selected_total_label = format::cost(selected_total as f64 / 100.0, "$", false);
        let budget_status = self
            .state
            .budget_ledger
            .evaluate_planned_run(selected_total);
        let budget_alert = matrix_budget_alert(&budget_status);
        let blocked = budget_blocks_dispatch(&budget_status);
        let all_selected = total_cells > 0 && selected_count == total_cells;
        let partially_selected = selected_count > 0 && !all_selected;
        let select_all_label = t!("studio.matrix.select_all").to_string();
        let clear_selection_label = t!("studio.matrix.select_none").to_string();
        let target_node = planned.plan.target_node.clone();
        let target_display = self
            .app_state
            .read(cx)
            .semantic_snapshot()
            .and_then(|snapshot| snapshot.resolve_row(&target_node))
            .map(|row| row.display_name().trim().to_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| target_node.clone());

        let header = v_flex()
            .id("matrix-header")
            .test_support()
            .w_full()
            .flex_shrink_0()
            .gap(space.control_gap)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap(space.control_gap)
                    .child(typography(
                        div().child(t!("studio.matrix.summary", cells = total_cells)),
                        TypographyRole::SectionTitle,
                        ControlSize::Small,
                        cx,
                    ))
                    .child(
                        v_flex()
                            .min_w_0()
                            .items_end()
                            .gap(space.field_detail_gap)
                            .child(typography(
                                div().truncate().child(t!(
                                    "studio.matrix.target",
                                    node = target_display
                                )),
                                TypographyRole::Caption,
                                ControlSize::Small,
                                cx,
                            ))
                            .when(target_display != target_node, |col| {
                                col.child(typography(
                                    div().truncate().child(target_node.clone()),
                                    TypographyRole::Code,
                                    ControlSize::Small,
                                    cx,
                                ))
                            }),
                    ),
            )
            .when_some(budget_alert, |el, alert| el.child(alert))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap(space.control_gap)
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap(space.control_gap)
                            .child(
                                CheckboxField::new("matrix-select-all", all_selected)
                                    .indeterminate(partially_selected)
                                    .accessibility_label(select_all_label.clone())
                                    .on_change(cx.listener(|this, checked, _, cx| {
                                        this.state.set_all_matrix_cells(*checked);
                                        cx.notify();
                                    })),
                            )
                            .child(typography(
                                div().child(select_all_label),
                                TypographyRole::Caption,
                                ControlSize::Small,
                                cx,
                            ))
                            .when(selected_count > 0, |row| {
                                row.child(
                                    action_button_sized(
                                        "matrix-clear-selection",
                                        true,
                                        ControlSize::Small,
                                        cx,
                                    )
                                    .ghost()
                                    .label(clear_selection_label)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.set_all_matrix_cells(false);
                                        cx.notify();
                                    })),
                                )
                            }),
                    ),
            );

        let mut table = SimpleTable::new("matrix-cells-table")
            .with_size(ControlSize::Large)
            .region_focused(self.focus_handle.contains_focused(window, cx))
            .column(
                TableColumn::new("matrix-column-selection", "")
                    .width(ColumnWidth::Fixed(MATRIX_SELECTION_COLUMN_WIDTH)),
            )
            .column(
                TableColumn::new(
                    "matrix-column-model",
                    t!("studio.matrix.column.model").to_string(),
                )
                .width(ColumnWidth::Flex(1.)),
            )
            .column(
                TableColumn::new(
                    "matrix-column-cost",
                    t!("studio.matrix.column.cost").to_string(),
                )
                .width(ColumnWidth::Fixed(MATRIX_COST_COLUMN_WIDTH))
                .align(ColumnAlign::End)
                .mono(),
            );
        for cell in &planned.plan.cells {
            let selected = self.state.matrix_selected_cells.contains(&cell.index);
            let model_label = matrix_cell_model_label(cell);
            let suffix = self
                .state
                .active_matrix_spec
                .as_ref()
                .map(|spec| cell.prompt_suffix(spec))
                .unwrap_or_default();
            let mut badges = matrix_badges(cell);
            if !suffix.is_empty() && badges.first() == Some(&cell.label) {
                badges.clear();
            }
            let label = if suffix.is_empty() {
                model_label.clone()
            } else {
                format!("{model_label} · {suffix}")
            };
            let cell_index = cell.index;
            table = table.row(
                TableRow::new(SharedString::from(format!("matrix-cell-{cell_index}")))
                    .selected(selected)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.toggle_matrix_cell(cell_index);
                        cx.notify();
                    }))
                    .cell(
                        CheckboxField::new(
                            SharedString::from(format!("matrix-cell-check-{cell_index}")),
                            selected,
                        )
                        .accessibility_label(label)
                        .on_change(cx.listener(move |this, checked, _, cx| {
                            cx.stop_propagation();
                            this.state.set_matrix_cell_selected(cell_index, *checked);
                            cx.notify();
                        })),
                    )
                    .cell(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap(space.control_gap)
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(typography(
                                        div().truncate().child(model_label),
                                        TypographyRole::Body,
                                        ControlSize::Small,
                                        cx,
                                    ))
                                    .when(!suffix.is_empty(), |col| {
                                        col.child(typography(
                                            div().truncate().child(suffix),
                                            TypographyRole::Caption,
                                            ControlSize::Small,
                                            cx,
                                        ))
                                    }),
                            )
                            .when(!badges.is_empty(), |el| {
                                el.child(typography(
                                    div().truncate().child(badges.join(" · ")),
                                    TypographyRole::Caption,
                                    ControlSize::Small,
                                    cx,
                                ))
                            }),
                    )
                    .cell(typography(
                        div().child(format::cost(
                            (cell.estimated_cost_cents as f64) / 100.0,
                            "$",
                            false,
                        )),
                        TypographyRole::Code,
                        ControlSize::Small,
                        cx,
                    )),
            );
        }

        let footer = h_flex()
            .id("matrix-footer")
            .test_support()
            .w_full()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap(space.control_gap)
            .border_t(theme.style.border.width)
            .border_color(theme.colors.border.subtle)
            .pt(space.control_gap)
            .child(
                v_flex()
                    .min_w_0()
                    .gap(space.control_gap)
                    .child(typography(
                        div().child(t!(
                            "studio.matrix.selection",
                            selected = selected_count,
                            total = total_cells
                        )),
                        TypographyRole::Caption,
                        ControlSize::Small,
                        cx,
                    ))
                    .child(typography(
                        div().child(t!(
                            "studio.matrix.selection_total",
                            amount = selected_total_label
                        )),
                        TypographyRole::Code,
                        ControlSize::Small,
                        cx,
                    )),
            )
            .child({
                let enabled = selected_count > 0 && !blocked;
                let reason = if selected_count == 0 {
                    t!("studio.matrix.select_one").to_string()
                } else if blocked {
                    t!("studio.matrix.budget_blocked").to_string()
                } else {
                    t!("studio.matrix.dispatch").to_string()
                };
                action_button("matrix-dispatch-run", enabled, cx)
                    .label(t!("studio.matrix.dispatch").to_string())
                    .primary()
                    .with_size(ControlSize::Small)
                    .tooltip(reason)
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(CreativeStudioEvent::DispatchMatrixShoot);
                    }))
            });

        v_flex()
            .w_full()
            .size_full()
            .min_h_0()
            .gap(space.section_gap)
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(ScrollRegion::new("studio-matrix-cells").child(table)),
            )
            .child(footer)
            .into_any_element()
    }

    fn render_contact_sheet(&self, frames: &StudioFrames, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let space = theme.style.space.clone();
        let Some(sheet) = self.state.contact_sheet.as_ref() else {
            return EmptyState::new(
                "studio-contact-sheet-empty",
                concept(Concept::Image),
                t!("studio.contact_sheet.no_entity").to_string(),
            )
            .variant(EmptyStateVariant::Inline)
            .into_any_element();
        };

        let mut rows = v_flex().w_full().gap(space.control_gap);
        for entry in &sheet.entries {
            let node_id = entry.node_id.clone();
            let path = entry.adopted_media_path.as_deref();
            let thumbnail = frames.frame(
                format!("contact-media-{node_id}").into(),
                studio_media_source(path),
                media_asset_type(path.unwrap_or_default()),
                MediaFit::Contain,
                ROUGH_CUT_THUMBNAIL_WIDTH,
                cx,
            );
            rows = rows.child(
                Surface::new()
                    .variant(SurfaceVariant::Card)
                    .padding(space.control_gap)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap(space.control_gap)
                            .child(
                                div()
                                    .w(ROUGH_CUT_THUMBNAIL_WIDTH)
                                    .flex_shrink_0()
                                    .child(thumbnail),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(space.control_gap)
                                    .child(typography(
                                        div().truncate().child(entry.display_name.clone()),
                                        TypographyRole::Body,
                                        ControlSize::Medium,
                                        cx,
                                    ))
                                    .child(typography(
                                        div()
                                            .truncate()
                                            .child(path.unwrap_or(&entry.file).to_owned()),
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
                                        action_button_sized(
                                            SharedString::from(format!("contact-focus-{node_id}")),
                                            true,
                                            ControlSize::Small,
                                            cx,
                                        )
                                        .label(t!("studio.contact_sheet.locate").to_string())
                                        .ghost()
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

        v_flex()
            .w_full()
            .gap(space.section_gap)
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
                        v_flex()
                            .min_w_0()
                            .items_end()
                            .gap(space.field_detail_gap)
                            .child(
                                action_button_sized(
                                    "contact-bind-voice",
                                    false,
                                    ControlSize::Small,
                                    cx,
                                )
                                .label(t!("studio.contact_sheet.bind_voice").to_string())
                                .tooltip(t!("studio.voice.unavailable_tooltip").to_string()),
                            )
                            .child(typography(
                                div().child(t!("studio.voice.unavailable_caption").to_string()),
                                TypographyRole::Caption,
                                ControlSize::Small,
                                cx,
                            )),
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
                t!("studio.audio_first.empty").to_string(),
            )
            .variant(EmptyStateVariant::Inline)
            .into_any_element();
        };

        let speakers: Vec<String> = plan
            .dialogue_lines
            .iter()
            .map(|line| line.speaker_id.clone())
            .filter(|speaker| !speaker.is_empty())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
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
            .when(!speakers.is_empty(), |el| {
                el.child(
                    v_flex()
                        .w_full()
                        .gap(space.control_gap)
                        .child(typography(
                            div().child(t!("studio.audio_first.voice_binding").to_string()),
                            TypographyRole::Eyebrow,
                            ControlSize::Small,
                            cx,
                        ))
                        .child(
                            v_flex()
                                .w_full()
                                .gap(space.control_gap)
                                .children(speakers.iter().map(|speaker| {
                                    let display_name = self
                                        .app_state
                                        .read(cx)
                                        .semantic_snapshot()
                                        .and_then(|snapshot| snapshot.resolve_row(speaker.as_str()))
                                        .map(|row| row.display_name().to_owned())
                                        .filter(|name| !name.trim().is_empty())
                                        .unwrap_or_else(|| humanize_identifier(speaker));
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .justify_between()
                                        .flex_wrap()
                                        .gap(space.control_gap)
                                        .child(typography(
                                            div().child(display_name),
                                            TypographyRole::Body,
                                            ControlSize::Medium,
                                            cx,
                                        ))
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .flex_wrap()
                                                .gap(space.control_gap)
                                                .child(typography(
                                                    div().child(
                                                        t!("studio.voice.unavailable_caption")
                                                            .to_string(),
                                                    ),
                                                    TypographyRole::Caption,
                                                    ControlSize::Small,
                                                    cx,
                                                ))
                                                .child(
                                                    action_button_sized(
                                                        SharedString::from(format!(
                                                            "audio-first-bind-voice-{speaker}"
                                                        )),
                                                        false,
                                                        ControlSize::Small,
                                                        cx,
                                                    )
                                                    .label(
                                                        t!("studio.contact_sheet.bind_voice")
                                                            .to_string(),
                                                    )
                                                    .tooltip(
                                                        t!("studio.voice.unavailable_tooltip")
                                                            .to_string(),
                                                    ),
                                                ),
                                        )
                                })),
                        ),
                )
            })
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
                let srt = plan.srt_preview.clone();
                el.child(
                    Surface::new()
                        .variant(SurfaceVariant::Inset)
                        .padding(space.control_gap)
                        .child(
                            v_flex()
                                .w_full()
                                .min_w_0()
                                .gap(space.control_gap)
                                .child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .justify_between()
                                        .gap(space.control_gap)
                                        .child(typography(
                                            div().child(
                                                t!("studio.audio_first.srt_preview").to_string(),
                                            ),
                                            TypographyRole::Eyebrow,
                                            ControlSize::Small,
                                            cx,
                                        ))
                                        .child(
                                            IconButton::new(
                                                "audio-first-copy-srt",
                                                concept(Concept::Copy),
                                                t!("studio.audio_first.copy_srt").to_string(),
                                            )
                                            .with_size(ControlSize::Small)
                                            .confirming(concept(Concept::Copied))
                                            .on_click(move |_, _, cx| {
                                                cx.write_to_clipboard(
                                                    ClipboardItem::new_string(srt.clone()),
                                                );
                                            }),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("audio-first-srt-scroll")
                                        .w_full()
                                        .min_w_0()
                                        .max_h(
                                            cx.global::<AppTheme>()
                                                .style
                                                .layout
                                                .developer_prompt_height,
                                        )
                                        .overflow_y_scroll()
                                        .child(typography(
                                            div().child(plan.srt_preview.clone()),
                                            TypographyRole::Code,
                                            ControlSize::Small,
                                            cx,
                                        )),
                                ),
                        ),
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
            let display_name = explanation.display_name.trim();
            let title = if display_name.is_empty() {
                target.clone()
            } else {
                display_name.to_owned()
            };
            let causes = v_flex()
                .w_full()
                .min_w_0()
                .gap(space.field_detail_gap)
                .children(explanation.causes.iter().map(|cause| {
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_start()
                        .gap(space.control_gap)
                        .child(StatusDot::new(StatusTone::Warning))
                        .child(
                            typography(
                                div().min_w_0().child(staleness_cause_label(cause)),
                                TypographyRole::Caption,
                                ControlSize::Small,
                                cx,
                            )
                            .text_color(cx.global::<AppTheme>().colors.text.secondary),
                        )
                        .into_any_element()
                }));
            list = list.child(
                Surface::new()
                    .variant(SurfaceVariant::Card)
                    .padding(space.control_gap)
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap(space.control_gap)
                            .child(
                                h_flex()
                                    .w_full()
                                    .min_w_0()
                                    .items_center()
                                    .justify_between()
                                    .gap(space.control_gap)
                                    .child(
                                        v_flex()
                                            .min_w_0()
                                            .flex_1()
                                            .gap(space.field_detail_gap)
                                            .child(
                                                h_flex()
                                                    .min_w_0()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap(space.control_gap)
                                                    .child(typography(
                                                        div().truncate().child(title.clone()),
                                                        TypographyRole::Body,
                                                        ControlSize::Medium,
                                                        cx,
                                                    ))
                                                    .when(explanation.locked, |row| {
                                                        row.child(StatusBadge::new(
                                                            StatusTone::Neutral,
                                                            t!("studio.staleness.locked_protected")
                                                                .to_string(),
                                                        ))
                                                    }),
                                            )
                                            .when(title != target, |col| {
                                                col.child(typography(
                                                    div().truncate().child(target.clone()),
                                                    TypographyRole::Code,
                                                    ControlSize::Small,
                                                    cx,
                                                ))
                                            }),
                                    )
                                    .child(
                                        action_button_sized(
                                            SharedString::from(format!("stale-focus-{target}")),
                                            true,
                                            ControlSize::Small,
                                            cx,
                                        )
                                        .label(t!("studio.contact_sheet.locate").to_string())
                                        .ghost()
                                        .on_click(cx.listener(
                                            move |_, _, _, cx| {
                                                cx.emit(CreativeStudioEvent::SelectCanvasNode(
                                                    target.clone(),
                                                ));
                                            },
                                        )),
                                    ),
                            )
                            .child(causes),
                    ),
            );
        }

        v_flex()
            .w_full()
            .gap(space.section_gap)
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
            let is_active = self.state.active_recipe.as_deref() == Some(recipe.id.as_str());
            let has_params = !recipe.params.is_empty();
            let can_instantiate = is_active || !has_params;
            let configure_id = recipe_id.clone();
            let apply_id = recipe_id.clone();
            let general_issues: Vec<String> = self
                .state
                .recipe_issues
                .iter()
                .filter(|issue| issue.param.is_none())
                .map(|issue| self.recipe_issue_message(issue))
                .collect();
            let mut card = Surface::new()
                .variant(if is_active {
                    SurfaceVariant::Raised
                } else {
                    SurfaceVariant::Card
                })
                .padding(space.control_gap)
                .child(
                    v_flex().w_full().gap(space.control_gap).child(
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
                                h_flex()
                                    .items_center()
                                    .gap(space.control_gap)
                                    .when(is_active, |row| {
                                        row.child(StatusBadge::new(
                                            StatusTone::Running,
                                            t!("studio.recipes.configured").to_string(),
                                        ))
                                    })
                                    .when(has_params, |row| {
                                        row.child(
                                            action_button_sized(
                                                SharedString::from(format!(
                                                    "recipe-configure-{configure_id}"
                                                )),
                                                true,
                                                ControlSize::Small,
                                                cx,
                                            )
                                            .label(t!("studio.recipes.configure").to_string())
                                            .on_click(cx.listener(
                                                move |this, _, window, cx| {
                                                    this.configure_recipe(&configure_id, window, cx);
                                                },
                                            )),
                                        )
                                    })
                                    .child(
                                        action_button_sized(
                                            SharedString::from(format!("recipe-apply-{apply_id}")),
                                            can_instantiate,
                                            ControlSize::Small,
                                            cx,
                                        )
                                        .label(t!("studio.recipes.instantiate").to_string())
                                        .when(!can_instantiate, |button| {
                                            button.tooltip(
                                                t!("studio.recipes.configure_hint").to_string(),
                                            )
                                        })
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                let params = this.state.recipe_params();
                                                this.state.recipe_issues.clear();
                                                cx.emit(CreativeStudioEvent::InstantiateRecipe {
                                                    recipe_id: apply_id.clone(),
                                                    params,
                                                });
                                                cx.notify();
                                            }),
                                        ),
                                    ),
                            ),
                    ),
                )
                .when(is_active && has_params, |card| {
                    card.child(self.render_recipe_params(recipe, cx))
                });
            if is_active {
                for (index, message) in general_issues.into_iter().enumerate() {
                    card = card.child(
                        InlineAlert::new(
                            SharedString::from(format!("recipe-issue-{recipe_id}-{index}")),
                            message,
                        )
                        .tone(StatusTone::Danger),
                    );
                }
            }
            list = list.child(card);
        }

        v_flex()
            .w_full()
            .gap(space.section_gap)
            .child(list)
            .into_any_element()
    }

    fn render_recipe_params(&self, recipe: &SubgraphRecipe, cx: &mut Context<Self>) -> AnyElement {
        let space = cx.global::<AppTheme>().style.space.clone();
        let entity_choices: Vec<(String, String)> = self
            .app_state
            .read(cx)
            .semantic_snapshot()
            .map(|snapshot| {
                let mut choices = snapshot
                    .symbols()
                    .filter(|row| {
                        row.root().as_str() == row.address()
                            && row.category() == SymbolCategory::Entity
                    })
                    .map(|row| {
                        let name = row.display_name().trim();
                        (
                            row.root().as_str().to_owned(),
                            if name.is_empty() {
                                row.root().as_str().to_owned()
                            } else {
                                name.to_owned()
                            },
                        )
                    })
                    .collect::<Vec<_>>();
                choices.sort_by(|left, right| left.1.cmp(&right.1).then_with(|| left.0.cmp(&right.0)));
                choices
            })
            .unwrap_or_default();
        let mut form = v_flex().w_full().gap(space.control_gap).child(typography(
            div().child(t!("studio.recipes.params_title").to_string()),
            TypographyRole::Eyebrow,
            ControlSize::Small,
            cx,
        ));
        for param in &recipe.params {
            let current_value = self
                .state
                .recipe_param_values
                .get(&param.key)
                .cloned()
                .unwrap_or_default();
            let has_issue = self
                .state
                .recipe_issues
                .iter()
                .any(|issue| issue.param.as_deref() == Some(param.key.as_str()));
            let mut field = v_flex().w_full().gap(space.control_gap).child(
                h_flex()
                    .items_center()
                    .gap(space.control_gap)
                    .child(typography(
                        div().child(param.label.clone()),
                        TypographyRole::Caption,
                        ControlSize::Small,
                        cx,
                    ))
                    .when(param.required, |row| {
                        row.child(StatusBadge::new(
                            StatusTone::Neutral,
                            t!("studio.recipes.required").to_string(),
                        ))
                    }),
            );
            match param.kind {
                RecipeParamKind::Choice => {
                    let choices = param.choices.clone();
                    let key = param.key.clone();
                    let current = current_value.clone();
                    let selected = (!current.is_empty()).then(|| current.clone());
                    let panel = cx.entity().downgrade();
                    let placeholder = SharedString::from(t!("studio.recipes.select_value").to_string());
                    let trigger = SelectTrigger::new(SharedString::from(format!(
                        "recipe-param-select-{}",
                        param.key
                    )))
                    .invalid(has_issue)
                    .when(current.is_empty(), |trigger| trigger.placeholder(placeholder))
                    .when(!current.is_empty(), |trigger| trigger.label(current.clone()))
                    .dropdown_menu(move |mut menu, _, cx| {
                        for choice in &choices {
                            let panel = panel.clone();
                            let key = key.clone();
                            let value = choice.clone();
                            menu = menu.item(
                                check_menu_item(
                                    choice.to_owned(),
                                    selected.as_deref() == Some(choice.as_str()),
                                    None,
                                    cx,
                                )
                                .on_click(move |_, window, cx| {
                                    if let Some(panel) = panel.upgrade() {
                                        panel.update(cx, |this, cx| {
                                            this.set_recipe_param(&key, &value, window, cx);
                                            this.state.recipe_issues.clear();
                                            cx.notify();
                                        });
                                    }
                                }),
                            );
                        }
                        menu
                    });
                    field = field.child(
                        div()
                            .id(ElementId::Name(
                                format!("recipe-param-{}", param.key).into(),
                            ))
                            .w_full()
                            .child(trigger),
                    );
                }
                RecipeParamKind::EntityRef => {
                    let choices = entity_choices.clone();
                    let key = param.key.clone();
                    let current = current_value.clone();
                    let selected = (!current.is_empty()).then(|| current.clone());
                    let display = choices
                        .iter()
                        .find(|(id, _)| id == &current)
                        .map(|(_, name)| name.clone())
                        .or_else(|| (!current.is_empty()).then(|| humanize_identifier(&current)))
                        .unwrap_or_default();
                    let panel = cx.entity().downgrade();
                    let placeholder =
                        SharedString::from(t!("studio.recipes.select_entity").to_string());
                    let trigger = SelectTrigger::new(SharedString::from(format!(
                        "recipe-param-select-{}",
                        param.key
                    )))
                    .invalid(has_issue)
                    .when(display.is_empty(), |trigger| trigger.placeholder(placeholder))
                    .when(!display.is_empty(), |trigger| trigger.label(display.clone()))
                    .dropdown_menu(move |mut menu, _, cx| {
                        for (entity_id, name) in &choices {
                            let panel = panel.clone();
                            let key = key.clone();
                            let value = entity_id.clone();
                            menu = menu.item(
                                check_menu_item(
                                    name.to_owned(),
                                    selected.as_deref() == Some(entity_id.as_str()),
                                    None,
                                    cx,
                                )
                                .on_click(move |_, window, cx| {
                                    if let Some(panel) = panel.upgrade() {
                                        panel.update(cx, |this, cx| {
                                            this.set_recipe_param(&key, &value, window, cx);
                                            this.state.recipe_issues.clear();
                                            cx.notify();
                                        });
                                    }
                                }),
                            );
                        }
                        menu
                    });
                    field = field.child(
                        div()
                            .id(ElementId::Name(
                                format!("recipe-param-{}", param.key).into(),
                            ))
                            .w_full()
                            .child(trigger),
                    );
                }
                _ => {
                    if let Some(input) = self.recipe_inputs.get(&param.key) {
                        field = field.child(
                            div()
                                .id(ElementId::Name(
                                    format!("recipe-param-{}", param.key).into(),
                                ))
                                .w_full()
                                .child(InputField::new(input).invalid(has_issue)),
                        );
                    }
                }
            }
            if param.kind != RecipeParamKind::Choice && !param.choices.is_empty() {
                field = field.child(typography(
                    div().child(param.choices.join(" · ")),
                    TypographyRole::Caption,
                    ControlSize::Small,
                    cx,
                ));
            }
            if let Some(issue) = self
                .state
                .recipe_issues
                .iter()
                .find(|issue| issue.param.as_deref() == Some(param.key.as_str()))
            {
                field = field.child(
                    InlineAlert::new(
                        SharedString::from(format!("recipe-param-error-{}", param.key)),
                        self.recipe_issue_message(issue),
                    )
                    .tone(StatusTone::Danger),
                );
            }
            form = form.child(field);
        }
        form.into_any_element()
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
            let mut chips = h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .gap(space.control_gap);
            for node in &anchor.linked_nodes {
                let node_id = node.id().as_str().to_owned();
                let target = node.qualified_address();
                let highlighted = self.state.highlighted_canvas_nodes.contains(&node_id);
                let (display_name, is_generation_node) = self
                    .app_state
                    .read(cx)
                    .semantic_snapshot()
                    .and_then(|snapshot| {
                        snapshot
                            .core()
                            .row_in_scope(node.scope(), node.id().as_str())
                            .or_else(|| snapshot.resolve_row(node.id().as_str()))
                    })
                    .map(|row| {
                        let name = row.display_name().trim();
                        (
                            if name.is_empty() {
                                humanize_identifier(node_id.as_str())
                            } else {
                                name.to_owned()
                            },
                            row.category() == SymbolCategory::GenerationNode,
                        )
                    })
                    .unwrap_or_else(|| (humanize_identifier(node_id.as_str()), false));
                let label = if is_generation_node {
                    t!(
                        "studio.script_sync.focus_shot",
                        name = display_name
                    )
                } else {
                    t!(
                        "studio.script_sync.focus_entity",
                        name = display_name
                    )
                }
                .to_string();
                let tooltip = t!(
                    "studio.script_sync.locate_tooltip",
                    name = display_name,
                    id = target
                )
                .to_string();
                chips = chips.child(
                    ToggleChip::new(
                        SharedString::from(format!("sync-anchor-{idx}-{target}")),
                        label,
                    )
                    .icon(concept(Concept::Focus))
                    .selected(highlighted)
                    .tooltip(tooltip)
                    .on_change(cx.processor(move |_, _: bool, _, cx| {
                        cx.emit(CreativeStudioEvent::SelectCanvasNode(node_id.clone()));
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

fn studio_media_source(path: Option<&str>) -> MediaSource {
    path.and_then(|path| {
        let path = WorkspacePath::parse(path).ok()?;
        (!path.as_str().is_empty()).then_some(MediaSource::ProjectFile(path))
    })
    .unwrap_or(MediaSource::Placeholder(MediaState::PosterUnavailable))
}

fn staleness_cause_label(cause: &StalenessCause) -> String {
    match cause {
        StalenessCause::UpstreamSymbolChanged {
            symbol,
            display_name,
            ..
        } => {
            let name = display_name.trim();
            if name.is_empty() || name == symbol {
                t!("studio.staleness.cause.upstream_symbol_named", name = symbol).to_string()
            } else {
                t!(
                    "studio.staleness.cause.upstream_symbol_detail",
                    name = name,
                    symbol = symbol
                )
                .to_string()
            }
        }
        StalenessCause::UpstreamMediaChanged { media_path, .. } => t!(
            "studio.staleness.cause.upstream_media",
            path = media_path
        )
        .to_string(),
        StalenessCause::PromptChanged { .. } => {
            t!("studio.staleness.cause.prompt_changed").to_string()
        }
        StalenessCause::ParametersChanged { .. } => {
            t!("studio.staleness.cause.params_changed").to_string()
        }
        StalenessCause::MissingOutput => {
            t!("studio.staleness.cause.missing_output").to_string()
        }
        StalenessCause::UnverifiedOutput => {
            t!("studio.staleness.cause.unverified_output").to_string()
        }
        StalenessCause::PendingMediaFacts => {
            t!("studio.staleness.cause.pending_media_facts").to_string()
        }
        StalenessCause::InvalidNode => t!("studio.staleness.cause.invalid_node").to_string(),
        _ => t!("studio.staleness.cause.other").to_string(),
    }
}

fn shot_heading(shot: &RoughCutShot) -> String {
    format!(
        "{} · {}",
        t!("studio.rough_cut.shot_number", index = shot.order + 1),
        shot.title
    )
}

fn shot_meta(shot: &RoughCutShot) -> String {
    let duration = format::media_duration(duration_from_milliseconds(shot.duration_ms));
    if shot.title == shot.node_id {
        duration
    } else {
        format!("{} · {duration}", shot.node_id)
    }
}

fn frame_index_at(milliseconds: u64, fps: u32) -> u64 {
    milliseconds.saturating_mul(u64::from(fps.max(1))) / 1000
}

fn cut_side(
    timeline: &RoughCutTimeline,
    node_id: &str,
    reference: &str,
    fallback_frame_ms: u64,
    tail: bool,
) -> CutSide {
    if let Some(shot) = timeline.shots.iter().find(|shot| shot.node_id == node_id) {
        let frame_ms = if tail {
            shot.out_point_ms.saturating_sub(1)
        } else {
            shot.in_point_ms
        };
        let media = shot.visual_path.as_deref().and_then(|path| {
            let path = WorkspacePath::parse(path).ok()?;
            let asset_type = media_asset_type(path.as_str());
            (!path.as_str().is_empty()).then_some((path, asset_type))
        });
        return CutSide {
            title: shot.title.clone(),
            node_id: shot.node_id.clone(),
            frame_index: frame_index_at(frame_ms, timeline.fps),
            media,
        };
    }
    CutSide {
        title: t!("studio.rough_cut.unknown_side").to_string(),
        node_id: reference_source_address(reference)
            .unwrap_or(node_id)
            .to_owned(),
        frame_index: frame_index_at(fallback_frame_ms, timeline.fps),
        media: None,
    }
}

fn cut_side_row(
    timeline: &RoughCutTimeline,
    cut: &CutPointPair,
    frames: &StudioFrames,
    cx: &mut Context<CreativeStudioPanel>,
) -> AnyElement {
    let theme = cx.global::<AppTheme>().clone();
    let space = theme.style.space.clone();
    let tail = cut_side(
        timeline,
        &cut.left_node_id,
        &cut.left_tail_ref,
        cut.cut_time_ms.saturating_sub(1),
        true,
    );
    let head = cut_side(
        timeline,
        &cut.right_node_id,
        &cut.right_head_ref,
        cut.cut_time_ms,
        false,
    );
    h_flex()
        .w_full()
        .items_center()
        .gap(space.control_gap)
        .child(cut_side_block(
            "rough-cut-tail",
            t!("studio.rough_cut.cut.tail").to_string(),
            &tail,
            frames,
            cx,
        ))
        .child(
            Icon::new(concept(Concept::Expand))
                .small()
                .flex_shrink_0()
                .text_color(theme.colors.text.muted),
        )
        .child(cut_side_block(
            "rough-cut-head",
            t!("studio.rough_cut.cut.head").to_string(),
            &head,
            frames,
            cx,
        ))
        .into_any_element()
}

fn cut_side_block(
    id_prefix: &str,
    label: String,
    side: &CutSide,
    frames: &StudioFrames,
    cx: &mut Context<CreativeStudioPanel>,
) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let space = theme.style.space.clone();
    let (media_source, asset_type) = match side.media.as_ref() {
        Some((path, asset_type)) => (MediaSource::ProjectFile(path.clone()), *asset_type),
        None => (
            MediaSource::Placeholder(MediaState::PosterUnavailable),
            AssetType::Other,
        ),
    };
    h_flex()
        .flex_1()
        .min_w_0()
        .items_start()
        .gap(space.control_gap)
        .child(
            div()
                .w(ROUGH_CUT_CUT_FRAME_WIDTH)
                .flex_shrink_0()
                .child(frames.frame(
                    SharedString::from(format!("{id_prefix}-{}", side.node_id)),
                    media_source,
                    asset_type,
                    MediaFit::Contain,
                    ROUGH_CUT_CUT_FRAME_WIDTH,
                    cx,
                )),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(space.field_detail_gap)
                .child(typography(
                    div().child(label),
                    TypographyRole::Eyebrow,
                    ControlSize::Small,
                    cx,
                ))
                .child(typography(
                    div().truncate().child(side.title.clone()),
                    TypographyRole::Body,
                    ControlSize::Small,
                    cx,
                ))
                .child(typography(
                    div().child(t!("studio.rough_cut.cut.frame", index = side.frame_index)),
                    TypographyRole::Code,
                    ControlSize::Small,
                    cx,
                ))
                .when(side.title != side.node_id, |el| {
                    el.child(typography(
                        div().truncate().child(side.node_id.clone()),
                        TypographyRole::Caption,
                        ControlSize::Small,
                        cx,
                    ))
                }),
        )
        .into_any_element()
}

fn cut_time_label(cut: &CutPointPair) -> Option<String> {
    Some(
        t!(
            "studio.rough_cut.cut.at",
            time = format::media_duration(duration_from_milliseconds(cut.cut_time_ms))
        )
        .to_string(),
    )
}

fn cut_warning_key(code: &str) -> &'static str {
    match code {
        "cut_has_placeholder_shot" => "studio.rough_cut.warning.placeholder",
        "mixed_video_and_animatic_cut" => "studio.rough_cut.warning.mixed",
        _ => "studio.rough_cut.warning.other",
    }
}

fn take_adopt_action(
    decision: TakeDecision,
    active: bool,
    has_annotations: bool,
) -> TakeAdoptAction {
    match decision {
        TakeDecision::Adopted | TakeDecision::Rejected => TakeAdoptAction::Hidden,
        TakeDecision::Pending | TakeDecision::Shortlisted => {
            if active && !has_annotations {
                TakeAdoptAction::Primary
            } else {
                TakeAdoptAction::Secondary
            }
        }
    }
}

fn take_card_variant(decision: TakeDecision, active: bool) -> SurfaceVariant {
    if active {
        SurfaceVariant::Raised
    } else {
        match decision {
            TakeDecision::Rejected => SurfaceVariant::Inset,
            TakeDecision::Pending | TakeDecision::Shortlisted | TakeDecision::Adopted => {
                SurfaceVariant::Card
            }
        }
    }
}

fn media_file_name(path: &str) -> &str {
    path.rsplit_once('/')
        .map(|(_, name)| name)
        .filter(|name| !name.is_empty())
        .unwrap_or(path)
}

fn take_caption(take: &LightboxTake, can_open_media: bool) -> String {
    if take.media_path.is_empty() || !can_open_media {
        t!("studio.lightbox.no_preview").to_string()
    } else {
        media_file_name(&take.media_path).to_owned()
    }
}

fn lightbox_timecode(milliseconds: u64, fps: u32) -> String {
    let fps = u64::from(fps.max(1));
    let total_frames = milliseconds.saturating_mul(fps).saturating_add(500) / 1000;
    let seconds = total_frames / fps;
    let frames = total_frames % fps;
    format!("{:02}:{:02}:{:02}", seconds / 60, seconds % 60, frames)
}

fn render_region_grid(selected: (u8, u8), cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let mut rows = v_flex()
        .id("lightbox-region-grid")
        .test_support()
        .absolute()
        .inset_0()
        .size_full()
        .overflow_hidden();
    for row_idx in 0u8..3 {
        let mut cells = h_flex().flex_1().min_h_0().w_full();
        for col_idx in 0u8..3 {
            let selected_cell = selected == (col_idx, row_idx);
            cells = cells.child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .border(theme.style.border.width)
                    .border_color(theme.colors.border.default.alpha(0.65))
                    .when(selected_cell, |cell| {
                        cell.bg(theme.colors.accent.default.alpha(0.32))
                            .border_color(theme.colors.accent.default)
                    })
                    .child(
                        typography(
                            div(),
                            TypographyRole::Caption,
                            ControlSize::Small,
                            cx,
                        )
                        .text_color(theme.colors.text.primary)
                        .child(format!("{}", row_idx * 3 + col_idx + 1)),
                    ),
            );
        }
        rows = rows.child(cells);
    }
    rows.into_any_element()
}

fn shortcut_hint(key: impl Into<SharedString>, label: String, cx: &App) -> AnyElement {
    let space = cx.global::<AppTheme>().style.space.clone();
    h_flex()
        .items_center()
        .gap(space.control_gap)
        .child(Kbd::label(key))
        .child(typography(
            div().child(label),
            TypographyRole::Caption,
            ControlSize::Small,
            cx,
        ))
        .into_any_element()
}

fn annotation_category_label(category: AnnotationCategory) -> String {
    match category {
        AnnotationCategory::Anatomy => t!("studio.lightbox.annotation.anatomy").to_string(),
        AnnotationCategory::Wardrobe => t!("studio.lightbox.annotation.wardrobe").to_string(),
        AnnotationCategory::FaceDrift => t!("studio.lightbox.annotation.face_drift").to_string(),
        AnnotationCategory::Lighting => t!("studio.lightbox.annotation.lighting").to_string(),
        AnnotationCategory::Composition => t!("studio.lightbox.annotation.composition").to_string(),
        AnnotationCategory::Motion => t!("studio.lightbox.annotation.motion").to_string(),
        AnnotationCategory::Artifact => t!("studio.lightbox.annotation.artifact").to_string(),
        AnnotationCategory::Other => t!("studio.lightbox.annotation.other").to_string(),
        _ => t!("studio.lightbox.annotation.other").to_string(),
    }
}

fn humanize_identifier(value: &str) -> String {
    value
        .split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut characters = part.chars();
            match characters.next() {
                Some(first) => first.to_uppercase().collect::<String>() + characters.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn matrix_cell_model_label(cell: &MatrixCell) -> String {
    match (cell.provider.as_deref(), cell.model.as_deref()) {
        (Some(provider), Some(model)) => t!(
            "studio.matrix.model_label",
            provider = humanize_identifier(provider),
            model = humanize_identifier(model)
        )
        .to_string(),
        (Some(provider), None) => humanize_identifier(provider),
        (None, Some(model)) => humanize_identifier(model),
        (None, None) => t!("studio.matrix.default_model").to_string(),
    }
}

fn matrix_badges(cell: &MatrixCell) -> Vec<String> {
    let mut badges = Vec::new();
    if let Some(seed) = cell.seed {
        badges.push(t!("studio.matrix.badge.seed", seed = seed).to_string());
    }
    let parameter_count = cell
        .parameters
        .keys()
        .filter(|key| key.as_str() != "seed")
        .count();
    let mut shown_parameters = 0;
    for (key, value) in &cell.parameters {
        if key == "seed" {
            continue;
        }
        if badges.len() >= MATRIX_BADGE_LIMIT {
            break;
        }
        badges.push(format!("{key}: {value}"));
        shown_parameters += 1;
    }
    let hidden = parameter_count.saturating_sub(shown_parameters);
    if hidden > 0 {
        badges.push(t!("studio.matrix.badge.more", count = hidden).to_string());
    }
    if badges.is_empty() && !cell.label.trim().is_empty() {
        badges.push(cell.label.clone());
    }
    badges
}

fn matrix_cost(cents: u64) -> String {
    format::cost(cents as f64 / 100.0, "$", false)
}

fn matrix_budget_alert(status: &BudgetStatus) -> Option<InlineAlert> {
    match status {
        BudgetStatus::WithinBudget => None,
        BudgetStatus::ApproachingCap {
            projected_total_cents,
            cap_cents,
        } => {
            let key = if projected_total_cents >= cap_cents {
                "studio.matrix.budget.at_cap"
            } else {
                "studio.matrix.budget.approaching"
            };
            Some(
                InlineAlert::new(
                    "studio-matrix-budget",
                    t!(key, cap = matrix_cost(*cap_cents)).to_string(),
                )
                .tone(StatusTone::Warning),
            )
        }
        BudgetStatus::ExceedsPerRunCap { cap_cents, .. } => Some(
            InlineAlert::new(
                "studio-matrix-budget",
                t!(
                    "studio.matrix.budget.exceeded_run",
                    cap = matrix_cost(*cap_cents)
                )
                .to_string(),
            )
            .tone(StatusTone::Danger),
        ),
        BudgetStatus::ExceedsProjectCap {
            projected_total_cents,
            cap_cents,
        } => Some(
            InlineAlert::new(
                "studio-matrix-budget",
                t!(
                    "studio.matrix.budget.exceeded_project",
                    projected = matrix_cost(*projected_total_cents),
                    cap = matrix_cost(*cap_cents)
                )
                .to_string(),
            )
            .tone(StatusTone::Danger),
        ),
        _ => None,
    }
}

fn budget_blocks_dispatch(status: &BudgetStatus) -> bool {
    match status {
        BudgetStatus::WithinBudget | BudgetStatus::ApproachingCap { .. } => false,
        BudgetStatus::ExceedsPerRunCap { .. } | BudgetStatus::ExceedsProjectCap { .. } => true,
        _ => false,
    }
}

fn lightbox_media_source(take: &LightboxTake) -> (MediaSource, AssetType, bool) {
    let Ok(path) = WorkspacePath::parse(&take.media_path) else {
        return (
            MediaSource::Placeholder(MediaState::Missing),
            AssetType::Other,
            false,
        );
    };
    if path.as_str().is_empty() {
        return (
            MediaSource::Placeholder(MediaState::Missing),
            AssetType::Other,
            false,
        );
    }
    let asset_type = media_asset_type(path.as_str());
    let can_open = matches!(
        asset_type,
        AssetType::Image | AssetType::Video | AssetType::Audio
    );
    (MediaSource::ProjectFile(path), asset_type, can_open)
}

fn continuity_issue_key(kind: ContinuityIssueKind) -> &'static str {
    match kind {
        ContinuityIssueKind::UpperRegionColorDrift => {
            "studio.lightbox.continuity.issue.upper_region_color_drift"
        }
        ContinuityIssueKind::LowerRegionColorMismatch => {
            "studio.lightbox.continuity.issue.lower_region_color_mismatch"
        }
        ContinuityIssueKind::LightingJump => "studio.lightbox.continuity.issue.lighting_jump",
        ContinuityIssueKind::AspectRatioMismatch => {
            "studio.lightbox.continuity.issue.aspect_ratio_mismatch"
        }
        ContinuityIssueKind::BlackFrameDetected => "studio.lightbox.continuity.issue.black_frame",
        ContinuityIssueKind::AudioClipping => "studio.lightbox.continuity.issue.audio_clipping",
        _ => "studio.lightbox.continuity.issue.other",
    }
}

fn continuity_check_key(check: ContinuityCheck) -> &'static str {
    match check {
        ContinuityCheck::VisualReference => "studio.lightbox.continuity.unchecked.visual_reference",
        ContinuityCheck::AspectRatio => "studio.lightbox.continuity.unchecked.aspect_ratio",
        ContinuityCheck::BlackFrames => "studio.lightbox.continuity.unchecked.black_frames",
        ContinuityCheck::AudioLevel => "studio.lightbox.continuity.unchecked.audio_level",
        _ => "studio.lightbox.continuity.unchecked.other",
    }
}

fn continuity_issue_percent(issue: &ContinuityIssue) -> String {
    let normalized = match issue.kind {
        ContinuityIssueKind::UpperRegionColorDrift
        | ContinuityIssueKind::LowerRegionColorMismatch => 1.0 - issue.score,
        _ => issue.score,
    };
    format::percentage((normalized.clamp(0.0, 1.0) * 100.0).round() as u32)
}

fn render_continuity_report(
    report: &ContinuityReport,
    cx: &mut Context<CreativeStudioPanel>,
) -> AnyElement {
    let space = cx.global::<AppTheme>().style.space.clone();
    let (tone, label) = if !report.issues.is_empty() {
        let tone = if report.issues.iter().any(|issue| issue.severity == "error") {
            StatusTone::Danger
        } else {
            StatusTone::Warning
        };
        (
            tone,
            t!(
                "studio.lightbox.continuity.issues",
                count = report.issues.len()
            )
            .to_string(),
        )
    } else if !report.unchecked.is_empty() {
        (
            StatusTone::Neutral,
            t!("studio.lightbox.continuity.incomplete").to_string(),
        )
    } else {
        (
            StatusTone::Success,
            t!("studio.lightbox.continuity.passed").to_string(),
        )
    };
    if report.issues.is_empty() && report.unchecked.is_empty() {
        return h_flex()
            .w_full()
            .items_center()
            .gap(space.control_gap)
            .child(StatusBadge::new(tone, label))
            .into_any_element();
    }
    let mut body = v_flex()
        .w_full()
        .gap(space.control_gap)
        .child(StatusBadge::new(tone, label));
    for issue in &report.issues {
        let key = continuity_issue_key(issue.kind);
        let percent = continuity_issue_percent(issue);
        body = body.child(typography(
            div().child(t!(key, percent = percent)),
            TypographyRole::Caption,
            ControlSize::Small,
            cx,
        ));
        if let Some(entity) = issue.reference_entity.as_deref() {
            body = body.child(typography(
                div().child(t!("studio.lightbox.continuity.reference", entity = entity)),
                TypographyRole::Caption,
                ControlSize::Small,
                cx,
            ));
        }
    }
    for check in &report.unchecked {
        let key = continuity_check_key(*check);
        body = body.child(typography(
            div().child(t!(key)),
            TypographyRole::Caption,
            ControlSize::Small,
            cx,
        ));
    }
    Surface::new()
        .variant(SurfaceVariant::Inset)
        .padding(space.control_gap)
        .child(body)
        .into_any_element()
}

fn duration_from_milliseconds(milliseconds: u64) -> std::time::Duration {
    std::time::Duration::new(
        milliseconds / 1000,
        ((milliseconds % 1000) * 1_000_000) as u32,
    )
}

impl EventEmitter<CreativeStudioEvent> for CreativeStudioPanel {}

impl CreativeStudioPanel {
    fn handle_studio_key(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        if self.state.inline_prompt.open
            || self.state.active_drawer != CreativeStudioDrawer::LightboxTriage
            || self.state.lightbox.is_none()
            || self
                .pin_to_fix_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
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
        if matches!(key, "enter" | "Enter") {
            if let Some((node_id, take_id)) = self.state.lightbox.as_ref().and_then(|session| {
                let take = session.active_take()?;
                if take.decision == TakeDecision::Adopted {
                    return None;
                }
                Some((session.node_id.clone(), take.take_id.clone()))
            }) {
                cx.emit(CreativeStudioEvent::AdoptTake { node_id, take_id });
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }
        if matches!(key, "space" | " ") {
            if let Some((label, path)) = self
                .state
                .lightbox
                .as_ref()
                .and_then(|session| session.active_take())
                .and_then(|take| {
                    (!take.media_path.is_empty())
                        .then(|| (take.label.clone(), take.media_path.clone()))
                })
            {
                cx.emit(CreativeStudioEvent::OpenTakeMedia { label, path });
            }
            cx.stop_propagation();
            return;
        }
        self.state.handle_lightbox_key(key, fps);
        cx.stop_propagation();
        cx.notify();
    }
}

impl Render for CreativeStudioPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frames = StudioFrames {
            cache: self.cache.clone(),
            posters: self.posters.clone(),
            project: self
                .app_state
                .read(cx)
                .project()
                .map(|p| p.directory().to_string_lossy().into_owned()),
            revision: self
                .app_state
                .read(cx)
                .semantic_snapshot_version()
                .unwrap_or_default(),
            interest: Rc::default(),
            scale: window.scale_factor(),
        };
        let (title, body) = match self.state.active_drawer {
            CreativeStudioDrawer::Closed => return div().into_any_element(),
            CreativeStudioDrawer::RoughCutStrip => (
                t!("studio.rough_cut.title").to_string(),
                self.render_rough_cut(&frames, cx),
            ),
            CreativeStudioDrawer::LightboxTriage => (
                t!("studio.lightbox.title").to_string(),
                self.render_lightbox(&frames, window, cx),
            ),
            CreativeStudioDrawer::MatrixShoot => (
                t!("studio.matrix.title").to_string(),
                self.render_matrix_shoot(window, cx),
            ),
            CreativeStudioDrawer::EntityContactSheet => (
                t!("studio.contact_sheet.title").to_string(),
                self.render_contact_sheet(&frames, cx),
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

        let body = match self.state.active_drawer {
            CreativeStudioDrawer::RoughCutStrip
            | CreativeStudioDrawer::LightboxTriage
            | CreativeStudioDrawer::MatrixShoot => body,
            CreativeStudioDrawer::Closed
            | CreativeStudioDrawer::EntityContactSheet
            | CreativeStudioDrawer::AudioFirstPlanner
            | CreativeStudioDrawer::StalenessInspector
            | CreativeStudioDrawer::RecipeLibrary
            | CreativeStudioDrawer::ScriptCanvasSync => ScrollRegion::new("creative-studio-scroll")
                .child(body)
                .into_any_element(),
        };

        v_flex()
            .size_full()
            .min_h_0()
            .track_focus(&self.focus_handle)
            .on_key_down(
                cx.listener(|this, event, window, cx| this.handle_studio_key(event, window, cx)),
            )
            .child(frames.commit())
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
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use app::{AssetType, WorkspacePath};
    use project_model::{
        BudgetStatus, ContinuityCheck, LightboxTake, MatrixCell, RoughCutShot, RoughCutTimeline,
        ShotSourceKind, TakeDecision,
    };

    use super::{
        CutSide, TakeAdoptAction, budget_blocks_dispatch, continuity_check_key, cut_side,
        drawer_nav_groups, lightbox_media_source, lightbox_timecode, matrix_badges,
        media_file_name, shot_meta, studio_media_source, take_adopt_action, take_card_variant,
    };
    use crate::design::SurfaceVariant;
    use crate::design::media::frame::{MediaSource, MediaState};
    use crate::workspace::creative_studio::CreativeStudioDrawer;

    #[test]
    fn staleness_causes_render_distinct_localized_reasons() {
        use super::staleness_cause_label;
        use project_model::StalenessCause;
        let causes = [
            StalenessCause::UpstreamSymbolChanged {
                symbol: "shot".into(),
                display_name: "雨夜推门".into(),
                previous_revision: None,
                current_revision: "rev-2".into(),
            },
            StalenessCause::UpstreamMediaChanged {
                media_path: "media/imports/a.png".into(),
                previous_digest: None,
                current_digest: "digest".into(),
            },
            StalenessCause::PromptChanged {
                previous_digest: "old".into(),
                current_digest: "new".into(),
            },
            StalenessCause::ParametersChanged {
                previous_digest: "old".into(),
                current_digest: "new".into(),
            },
            StalenessCause::MissingOutput,
            StalenessCause::UnverifiedOutput,
            StalenessCause::PendingMediaFacts,
            StalenessCause::InvalidNode,
        ];
        let labels: Vec<String> = causes.iter().map(staleness_cause_label).collect();
        assert!(labels.iter().all(|label| !label.trim().is_empty()));
        assert!(labels
            .iter()
            .any(|label| label.contains("雨夜推门") && label.contains("shot")));
        assert!(labels.iter().any(|label| label.contains("media/imports/a.png")));
        assert_eq!(
            labels.iter().collect::<std::collections::BTreeSet<_>>().len(),
            labels.len()
        );
    }

    #[test]
    fn studio_thumbnails_only_load_valid_project_paths() {
        for path in [None, Some(""), Some("../private.png")] {
            assert!(matches!(
                studio_media_source(path),
                MediaSource::Placeholder(MediaState::PosterUnavailable)
            ));
        }
        assert!(matches!(
            studio_media_source(Some("media/take.png")),
            MediaSource::ProjectFile(path) if path.as_str() == "media/take.png"
        ));
    }

    fn take(media_path: &str) -> LightboxTake {
        LightboxTake {
            take_id: "take-1".into(),
            label: "Take 1".into(),
            media_path: media_path.into(),
            duration_ms: None,
            decision: TakeDecision::Pending,
            annotations: Vec::new(),
        }
    }

    #[test]
    fn take_media_sources_use_project_files_and_openable_types() {
        let (source, asset_type, can_open) = lightbox_media_source(&take("results/take.mp4"));
        assert_eq!(
            source,
            MediaSource::ProjectFile(WorkspacePath::parse("results/take.mp4").expect("path"))
        );
        assert_eq!(asset_type, AssetType::Video);
        assert!(can_open);

        let (source, asset_type, can_open) = lightbox_media_source(&take(""));
        assert_eq!(source, MediaSource::Placeholder(MediaState::Missing));
        assert_eq!(asset_type, AssetType::Other);
        assert!(!can_open);
    }

    #[test]
    fn continuity_checks_map_to_distinct_copy() {
        let keys = [
            continuity_check_key(ContinuityCheck::VisualReference),
            continuity_check_key(ContinuityCheck::AspectRatio),
            continuity_check_key(ContinuityCheck::BlackFrames),
            continuity_check_key(ContinuityCheck::AudioLevel),
        ];
        for (index, key) in keys.iter().enumerate() {
            assert!(!key.is_empty());
            assert!(!keys.iter().skip(index + 1).any(|other| other == key));
        }
    }

    fn timeline() -> RoughCutTimeline {
        RoughCutTimeline {
            title: "Rough cut".into(),
            fps: 24,
            width: 1920,
            height: 1080,
            shots: vec![
                RoughCutShot {
                    order: 0,
                    node_id: "shot_a".into(),
                    title: "Door".into(),
                    source_kind: ShotSourceKind::AdoptedVideo,
                    visual_path: Some("media/shot-a.mp4".into()),
                    scratch_audio_path: None,
                    duration_ms: 4000,
                    in_point_ms: 0,
                    out_point_ms: 4000,
                    start_on_timeline_ms: 0,
                    subtitle_text: None,
                },
                RoughCutShot {
                    order: 1,
                    node_id: "shot_b".into(),
                    title: "shot_b".into(),
                    source_kind: ShotSourceKind::AnimaticKeyframe,
                    visual_path: Some("media/shot-b.png".into()),
                    scratch_audio_path: None,
                    duration_ms: 4000,
                    in_point_ms: 1000,
                    out_point_ms: 5000,
                    start_on_timeline_ms: 4000,
                    subtitle_text: None,
                },
            ],
            cut_points: Vec::new(),
            total_duration_ms: 8000,
        }
    }

    #[test]
    fn shot_meta_suppresses_a_duplicate_node_id() {
        let timeline = timeline();
        let mut shot = timeline.shots[0].clone();
        shot.title = shot.node_id.clone();
        assert!(!shot_meta(&shot).contains("shot_a · shot_a"));

        shot.title = "Door".into();
        assert!(shot_meta(&shot).starts_with("shot_a · "));
    }

    #[test]
    fn cut_sides_resolve_shot_titles_and_in_out_frame_labels() {
        let timeline = timeline();
        let tail: CutSide = cut_side(&timeline, "shot_a", "@{shot_a#last}", 3999, true);
        assert_eq!(tail.title, "Door");
        assert_eq!(tail.frame_index, 95);
        assert!(tail.media.is_some());

        let head = cut_side(&timeline, "shot_b", "@{shot_b#first}", 4000, false);
        assert_eq!(head.frame_index, 24);
        assert!(head.media.is_some());
    }

    #[test]
    fn cut_side_fallback_never_exposes_reference_braces() {
        let timeline = timeline();
        let missing = cut_side(&timeline, "missing", "@{missing#last}", 4000, false);
        assert_eq!(missing.node_id, "missing#last");
        assert_eq!(missing.frame_index, 96);
        assert!(missing.media.is_none());
        assert!(!missing.title.contains("@{"));
    }

    #[test]
    fn drawer_nav_groups_keep_eight_unique_drawers() {
        let groups = drawer_nav_groups();
        assert_eq!(groups.len(), 2);
        let drawers = groups
            .iter()
            .flat_map(|group| group.iter().map(|entry| entry.drawer))
            .collect::<Vec<_>>();
        assert_eq!(drawers.len(), 8);
        assert_eq!(drawers.first().copied(), Some(CreativeStudioDrawer::RoughCutStrip));
        assert_eq!(drawers.last().copied(), Some(CreativeStudioDrawer::ScriptCanvasSync));
        let unique = drawers
            .iter()
            .filter(|drawer| drawers.iter().filter(|other| other == drawer).count() == 1)
            .count();
        assert_eq!(unique, 8);
    }

    #[test]
    fn rough_cut_export_menu_keeps_three_formats_and_ids() {
        assert_eq!(super::ROUGH_CUT_EXPORTS.len(), 3);
        assert_eq!(super::ROUGH_CUT_EXPORTS[0].1, "export-otio");
        assert_eq!(super::ROUGH_CUT_EXPORTS[1].1, "export-fcpxml");
        assert_eq!(super::ROUGH_CUT_EXPORTS[2].1, "export-capcut");
    }

    #[test]
    fn lightbox_timecode_shows_frame_steps() {
        assert_eq!(lightbox_timecode(0, 24), "00:00:00");
        assert_eq!(lightbox_timecode(42, 24), "00:00:01");
        assert_eq!(lightbox_timecode(1000, 24), "00:01:00");
        assert_eq!(lightbox_timecode(4000, 24), "00:04:00");
    }

    #[test]
    fn media_file_name_hides_directories() {
        assert_eq!(media_file_name("media/imports/take-1.png"), "take-1.png");
        assert_eq!(media_file_name("take-1.png"), "take-1.png");
        assert_eq!(media_file_name(""), "");
    }

    #[test]
    fn take_actions_hide_adopted_and_rejected_takes() {
        assert_eq!(
            take_adopt_action(TakeDecision::Adopted, true, false),
            TakeAdoptAction::Hidden
        );
        assert_eq!(
            take_adopt_action(TakeDecision::Rejected, false, false),
            TakeAdoptAction::Hidden
        );
        assert_eq!(
            take_adopt_action(TakeDecision::Pending, true, false),
            TakeAdoptAction::Primary
        );
        assert_eq!(
            take_adopt_action(TakeDecision::Pending, true, true),
            TakeAdoptAction::Secondary
        );
        assert_eq!(
            take_adopt_action(TakeDecision::Shortlisted, false, true),
            TakeAdoptAction::Secondary
        );
        assert_eq!(
            take_card_variant(TakeDecision::Rejected, false),
            SurfaceVariant::Inset
        );
        assert_eq!(
            take_card_variant(TakeDecision::Pending, true),
            SurfaceVariant::Raised
        );
    }

    #[test]
    fn matrix_badges_skip_the_duplicated_seed_parameter() {
        let cell = MatrixCell {
            index: 0,
            label: "studio/image-preview · seed:42".into(),
            provider: Some("studio".into()),
            model: Some("image-preview".into()),
            prompt: "rain".into(),
            seed: Some(42),
            parameters: BTreeMap::from([
                ("seed".to_owned(), "42".to_owned()),
                ("lighting".to_owned(), "dusk".to_owned()),
            ]),
            estimated_cost_cents: 100,
        };
        let badges = matrix_badges(&cell);
        assert_eq!(badges.len(), 2);
        assert_eq!(badges[1], "lighting: dusk");
    }

    #[test]
    fn dispatch_is_blocked_only_by_budget_caps() {
        assert!(!budget_blocks_dispatch(&BudgetStatus::WithinBudget));
        assert!(!budget_blocks_dispatch(&BudgetStatus::ApproachingCap {
            projected_total_cents: 900,
            cap_cents: 1000,
        }));
        assert!(budget_blocks_dispatch(&BudgetStatus::ExceedsPerRunCap {
            run_cost_cents: 1200,
            cap_cents: 1000,
        }));
        assert!(budget_blocks_dispatch(&BudgetStatus::ExceedsProjectCap {
            projected_total_cents: 1200,
            cap_cents: 1000,
        }));
    }
}
