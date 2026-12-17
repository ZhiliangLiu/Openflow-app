use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::base::{Side, h_flex, v_flex};
use gpui_kit::component::Size as ControlSize;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu};
use gpui_kit::component::resizable::ResizableState;
use gpui_kit::component::{Disableable, Icon, Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use project_model::{
    AdoptedDigestRecord, BudgetPolicy, ContinuityReport, DocumentShotAnchor, LightboxTake,
    MatrixAxis, MatrixModelOption, MatrixShootSpec, NodeKey, ProjectBudgetLedger,
    RecipeEdgeTemplate, RecipeNodeTemplate, RecipeParamKind, RecipeParamSpec,
    ScriptCanvasLinkIndex, ShotMediaOverlay, SubgraphRecipe, SymbolId, SymbolScope, TakeDecision,
};
use rust_i18n::t;
use theme::{AppTheme, SharedAppTheme, TypographyRole};

use crate::agent::panel::{AgentPanel, LocateMention, LocateReference, OpenSkill};
use crate::assets::{EmptyArtScene, empty_art_path};
use crate::canvas::nodes::semantic::{
    ProjectionPurpose, SemanticCanvasEvent, SemanticCanvasPanel, SemanticInspectorTarget,
};
use crate::canvas::run_bar::RunBarPhase;
use crate::design::icons::{Concept, concept};
use crate::design::media::audio::MiniPlayer;
use crate::design::media::frame::{MediaItem, MediaSource};
use crate::design::media::viewer::ViewerOpenResult;
use crate::design::split::{PanelFit, fit_panels};
use crate::design::toast::Toast;
use crate::design::{
    AppMenu, AppMenuItem, AppSplit, ArtTone, EmptyState, EmptyStateVariant, GenerativeArt,
    IconButton, OverlayHeader, OverlayPanel, SegmentedControl, SegmentedItem, SelectTrigger,
    SelectTriggerVariant, SplitPanel, StatusDot, StatusTone, TabItem, Tabs, TabsVariant,
    TaskCenterPopover, TextStateSwap, action_button, scaled, typography,
};
use crate::document::panel::{
    DocumentDirtyChanged, DocumentPanel, DocumentReferenceJump, DocumentViewMode,
};
use crate::home::asset_viewer::open_image_viewer;
use crate::home::new_project::{
    OpenProjectCallback, open_project_with_prompts, show_new_project_dialog,
};
use crate::i18n::localize_count;
use crate::layout::WindowClass;
use crate::shell::root::{Navigate, Route};
use crate::snapshot::{SnapshotFixture, SnapshotOverlay};
use crate::state::{AppState, AppStateEvent, ErrorCenter, UiPreferences, WorkspaceLayoutState};
use crate::workspace::creative_studio::CreativeStudioDrawer;
use crate::workspace::creative_studio_view::{CreativeStudioEvent, CreativeStudioPanel};
use crate::workspace::file_tree::{
    DeleteEntry, FileTreeEvent, LeftSidebarPanel, RenameEntry, is_canvas_path,
};
use crate::workspace::project_history::ProjectHistoryPanel;
use crate::workspace::project_trash::ProjectTrashPanel;
use crate::workspace::search::{CloseSearch, OpenSearchDocument, ProjectSearchPanel};
use crate::workspace::semantic_inspector::{SemanticInspector, SemanticInspectorEvent};
use crate::workspace::semantic_library::{
    BeginEntityCreation, SemanticLibrary, SemanticLibraryEvent,
};
use crate::workspace::tabs::{
    CenterMode, TabStripModel, WorkspaceTabTarget, rekey_path, tab_file_name, tab_labels,
};
use crate::workspace::template_preview::{TemplatePreviewEvent, TemplatePreviewPanel};

actions!(
    openflow_workspace,
    [
        ToggleLeftPanel,
        ToggleRightPanel,
        OpenLibrary,
        OpenInspector,
        ShowVersionHistory,
        ShowTrash,
        CloseWorkspaceTab,
        ReopenWorkspaceTab,
        ToggleCreativeStudio,
        OpenCanvasInlinePrompt,
        InspectorBack,
        InspectorForward
    ]
);

pub fn workspace_key_bindings() -> Vec<(&'static str, Option<&'static str>, Box<dyn Action>)> {
    vec![
        (
            "secondary-b",
            Some("Workspace && !RichTextEditor"),
            Box::new(ToggleLeftPanel),
        ),
        ("secondary-j", None, Box::new(ToggleRightPanel)),
        ("secondary-shift-h", None, Box::new(ShowVersionHistory)),
        ("secondary-shift-r", None, Box::new(ShowTrash)),
        ("secondary-w", None, Box::new(CloseWorkspaceTab)),
        ("shift-secondary-t", None, Box::new(ReopenWorkspaceTab)),
        ("secondary-shift-s", None, Box::new(ToggleCreativeStudio)),
        (
            "secondary-k",
            Some("Workspace && !RichTextEditor"),
            Box::new(OpenCanvasInlinePrompt),
        ),
        (
            "secondary-[",
            Some("Workspace && !RichTextEditor && !Input"),
            Box::new(InspectorBack),
        ),
        (
            "secondary-]",
            Some("Workspace && !RichTextEditor && !Input"),
            Box::new(InspectorForward),
        ),
        ("f2", None, Box::new(RenameEntry)),
        ("secondary-backspace", None, Box::new(DeleteEntry)),
    ]
}

const LEFT_WIDTH_DEFAULT: f32 = 232.0;
const LEFT_WIDTH_MIN: f32 = 180.0;
const LEFT_WIDTH_MAX: f32 = 420.0;
const LIBRARY_WIDTH_DEFAULT: f32 = 280.0;
const LIBRARY_WIDTH_MIN: f32 = 220.0;
const LIBRARY_WIDTH_MAX: f32 = 420.0;
const RIGHT_WIDTH_DEFAULT: f32 = 400.0;
const RIGHT_WIDTH_MIN: f32 = 320.0;
const RIGHT_WIDTH_MAX: f32 = 640.0;
const CENTER_WIDTH_MIN: f32 = 420.0;
const COMPACT_INSPECTOR_WIDTH: f32 = 320.0;
const HISTORY_PANEL_WIDTH: f32 = 440.0;
const TRASH_PANEL_WIDTH: f32 = 420.0;
const STATUS_SEPARATOR: &str = " · ";

const WORKSPACE_MODE_CONTROLS: [(CenterMode, &str); 3] = [
    (CenterMode::Canvas, "workspace.mode.canvas"),
    (CenterMode::Document, "workspace.mode.document"),
    (CenterMode::Split, "workspace.mode.split"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspacePanel {
    Left,
    Library,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorkspaceRightTab {
    Inspector,
    #[default]
    Assistant,
}

impl WorkspaceRightTab {
    pub fn key(self) -> &'static str {
        match self {
            WorkspaceRightTab::Inspector => "inspector",
            WorkspaceRightTab::Assistant => "assistant",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "inspector" => Some(WorkspaceRightTab::Inspector),
            "assistant" => Some(WorkspaceRightTab::Assistant),
            _ => None,
        }
    }

    fn label(self) -> SharedString {
        match self {
            WorkspaceRightTab::Inspector => t!("workspace.panel.inspector"),
            WorkspaceRightTab::Assistant => t!("workspace.panel.assistant"),
        }
        .into_owned()
        .into()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct WorkspaceLocalLayout {
    pub left_width: f32,
    pub library_width: f32,
    pub right_width: f32,
    pub left_tab: String,
    pub right_tab: WorkspaceRightTab,
    pub left_collapsed: bool,
    pub right_collapsed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceRegion {
    LeftPanel,
    Main,
    RightPanel,
    StatusBar,
}

impl WorkspaceRegion {
    fn adjacent(self, forward: bool, show_left: bool, show_right: bool) -> Self {
        let order = match (show_left, show_right) {
            (true, true) => &[
                WorkspaceRegion::LeftPanel,
                WorkspaceRegion::Main,
                WorkspaceRegion::RightPanel,
                WorkspaceRegion::StatusBar,
            ][..],
            (true, false) => &[
                WorkspaceRegion::LeftPanel,
                WorkspaceRegion::Main,
                WorkspaceRegion::StatusBar,
            ][..],
            (false, true) => &[
                WorkspaceRegion::Main,
                WorkspaceRegion::RightPanel,
                WorkspaceRegion::StatusBar,
            ][..],
            (false, false) => &[WorkspaceRegion::Main, WorkspaceRegion::StatusBar][..],
        };
        let position = order.iter().position(|region| *region == self).unwrap_or(0);
        let step = if forward { 1 } else { order.len() - 1 };
        order[(position + step) % order.len()]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WorkspaceSaveState {
    Saved,
    Unsaved,
    Saving,
}

struct SaveBadge {
    state: WorkspaceSaveState,
    label: SharedString,
    highlight: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WorkspaceMoreAction {
    VersionHistory,
    Trash,
    CreativeStudio,
}

const WORKSPACE_MORE_ACTIONS: [WorkspaceMoreAction; 3] = [
    WorkspaceMoreAction::VersionHistory,
    WorkspaceMoreAction::Trash,
    WorkspaceMoreAction::CreativeStudio,
];

impl WorkspaceMoreAction {
    fn label_key(self) -> &'static str {
        match self {
            WorkspaceMoreAction::VersionHistory => "project_history.title",
            WorkspaceMoreAction::Trash => "project_trash.title",
            WorkspaceMoreAction::CreativeStudio => "studio.title",
        }
    }

    fn icon(self) -> IconName {
        match self {
            WorkspaceMoreAction::VersionHistory => concept(Concept::History),
            WorkspaceMoreAction::Trash => concept(Concept::Delete),
            WorkspaceMoreAction::CreativeStudio => concept(Concept::Video),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WorkspaceChromeSurface {
    Search,
    MoreMenu,
}

type PendingLocalStateUpdate = Box<dyn FnOnce(&mut app::ProjectLocalState) + Send>;

const DOCUMENT_CACHE_MAX_ENTRIES: usize = 10;
const PROJECT_SWITCHER_LIMIT: usize = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
struct StatusNodesEdgesCache {
    canvas_entity_id: EntityId,
    metrics_version: (u64, Option<u64>),
    locale: String,
    text: String,
}

pub struct WorkspaceShell {
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    tabs: TabStripModel,
    mode: CenterMode,
    layout: WorkspaceLayoutState,
    columns_state: Entity<ResizableState>,
    canvas_overlay: bool,
    split_state: Entity<ResizableState>,
    viewport_width: Pixels,
    semantic_canvas: Option<Entity<SemanticCanvasPanel>>,
    canvas_subscription: Option<Subscription>,
    canvas_observation: Option<Subscription>,
    canvas_media_observation: Option<Subscription>,
    canvas_path: Option<app::WorkspacePath>,
    loading_canvas: Option<app::WorkspacePath>,
    canvas_load_generation: u64,
    restoring_canvas: bool,
    canvas_restore_attempted: bool,
    pending_canvas_focus: Option<(app::WorkspacePath, app::NodeId)>,
    active_document_path: Option<app::WorkspacePath>,
    document_cache: HashMap<app::WorkspacePath, Entity<DocumentPanel>>,
    document_lru: VecDeque<app::WorkspacePath>,
    document_subscriptions: HashMap<app::WorkspacePath, [Subscription; 2]>,
    agent: Entity<AgentPanel>,
    left: Entity<LeftSidebarPanel>,
    library: Entity<SemanticLibrary>,
    inspector: Entity<SemanticInspector>,
    search: Entity<ProjectSearchPanel>,
    task_center: Entity<TaskCenterPopover>,
    mini_player: Entity<MiniPlayer>,
    history: Entity<ProjectHistoryPanel>,
    trash: Entity<ProjectTrashPanel>,
    creative_studio: Entity<CreativeStudioPanel>,
    template_preview: Entity<TemplatePreviewPanel>,
    history_open: bool,
    trash_open: bool,
    template_preview_open: bool,
    compact_left_visible: bool,
    compact_left_overlay: bool,
    compact_right_open: bool,
    library_overlay: bool,
    left_auto_collapsed: bool,
    creative_drawer_collapsed_left: bool,
    library_width: f32,
    right_tab: WorkspaceRightTab,
    local_state: Option<app::ProjectLocalState>,
    active_project_key: Option<String>,
    region: WorkspaceRegion,
    left_focus: FocusHandle,
    main_focus: FocusHandle,
    right_focus: FocusHandle,
    status_focus: FocusHandle,
    show_search: bool,
    more_menu_open: bool,
    project_switcher_open: bool,
    error: Option<app::AppError>,
    save_badge_settle: Option<Task<()>>,
    project_switch_task: Option<Task<()>>,
    local_state_generation: u64,
    local_state_saving: bool,
    pending_local_state: Vec<PendingLocalStateUpdate>,
    creative_studio_generation: u64,
    lightbox_load_generation: u64,
    rough_cut_preview_in_flight: bool,
    matrix_shoot_in_flight: bool,
    rerun_stale_in_flight: bool,
    scratch_audio_in_flight: bool,
    continuity_checks_in_flight: BTreeSet<String>,
    recipe_instantiate_in_flight: bool,
    recipe_instance_counter: u64,
    mini_player_visible: bool,
    script_canvas_index: app::IncrementalScriptCanvasIndex,
    script_index_snapshot_version: Option<u64>,
    script_index_drawer_synced: bool,
    status_nodes_edges_cache: Option<StatusNodesEdgesCache>,
    _new_project_dialog: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl WorkspaceShell {
    pub fn new(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let counters = crate::perf::counters();
        let agent = cx.new(|cx| {
            AgentPanel::new(
                app_state.clone(),
                prefs.clone(),
                counters.clone(),
                window,
                cx,
            )
        });
        let library = cx.new(|cx| SemanticLibrary::new(app_state.clone(), window, cx));
        let left =
            cx.new(|cx| LeftSidebarPanel::new(app_state.clone(), library.clone(), window, cx));
        let inspector = cx.new(|cx| SemanticInspector::new(app_state.clone(), window, cx));
        inspector.update(cx, |inspector, _| inspector.set_preferences(prefs.clone()));
        let search = cx.new(|cx| ProjectSearchPanel::new(app_state.clone(), window, cx));
        let task_center = cx.new(|cx| TaskCenterPopover::new(app_state.clone(), cx));
        let mini_player = cx.new(MiniPlayer::new);
        let mini_player_visible = mini_player.read(cx).visible(cx);
        let history = cx.new(|cx| ProjectHistoryPanel::new(app_state.clone(), window, cx));
        let trash = cx.new(|cx| ProjectTrashPanel::new(app_state.clone(), window, cx));
        let creative_studio = cx.new(|cx| CreativeStudioPanel::new(app_state.clone(), window, cx));
        let template_preview = cx.new(|cx| TemplatePreviewPanel::new(app_state.clone(), cx));
        let search_for_subscription = search.clone();
        let mut shell = Self {
            app_state: app_state.clone(),
            prefs,
            tabs: TabStripModel::new(),
            mode: CenterMode::Canvas,
            layout: WorkspaceLayoutState::default(),
            columns_state: cx.new(|_| ResizableState::default()),
            canvas_overlay: false,
            split_state: cx.new(|_| ResizableState::default()),
            viewport_width: window.viewport_size().width,
            semantic_canvas: None,
            canvas_subscription: None,
            canvas_observation: None,
            canvas_media_observation: None,
            canvas_path: None,
            loading_canvas: None,
            canvas_load_generation: 0,
            restoring_canvas: false,
            canvas_restore_attempted: false,
            pending_canvas_focus: None,
            active_document_path: None,
            document_cache: HashMap::new(),
            document_lru: VecDeque::new(),
            document_subscriptions: HashMap::new(),
            agent,
            left,
            library,
            inspector,
            search,
            task_center,
            mini_player,
            history,
            trash,
            creative_studio,
            template_preview,
            history_open: false,
            trash_open: false,
            template_preview_open: false,
            compact_left_visible: true,
            compact_left_overlay: false,
            compact_right_open: false,
            library_overlay: false,
            left_auto_collapsed: false,
            creative_drawer_collapsed_left: false,
            library_width: LIBRARY_WIDTH_DEFAULT,
            right_tab: WorkspaceRightTab::Assistant,
            local_state: None,
            active_project_key: None,
            region: WorkspaceRegion::Main,
            left_focus: cx.focus_handle(),
            main_focus: cx.focus_handle(),
            right_focus: cx.focus_handle(),
            status_focus: cx.focus_handle(),
            show_search: false,
            more_menu_open: false,
            project_switcher_open: false,
            error: None,
            save_badge_settle: None,
            project_switch_task: None,
            local_state_generation: 0,
            local_state_saving: false,
            pending_local_state: Vec::new(),
            creative_studio_generation: 0,
            lightbox_load_generation: 0,
            rough_cut_preview_in_flight: false,
            matrix_shoot_in_flight: false,
            rerun_stale_in_flight: false,
            scratch_audio_in_flight: false,
            continuity_checks_in_flight: BTreeSet::new(),
            recipe_instantiate_in_flight: false,
            recipe_instance_counter: 0,
            mini_player_visible,
            script_canvas_index: app::IncrementalScriptCanvasIndex::new(),
            script_index_snapshot_version: None,
            script_index_drawer_synced: false,
            status_nodes_edges_cache: None,
            _new_project_dialog: None,
            _subscriptions: Vec::new(),
        };
        let state_subscription = cx.subscribe(&app_state, |this, _, event: &AppStateEvent, cx| {
            if matches!(
                event,
                AppStateEvent::ProjectChanged | AppStateEvent::SnapshotReplaced
            ) {
                this.refresh_project(cx);
            }
            if matches!(
                event,
                AppStateEvent::SnapshotReplaced | AppStateEvent::DocumentChanged
            ) {
                this.arm_save_badge_settle(cx);
            }
        });
        shell._subscriptions.push(state_subscription);
        let mut pending = shell.agent.read(cx).has_pending_approval();
        shell
            ._subscriptions
            .push(cx.observe(&shell.agent, move |_, agent, cx| {
                let next = agent.read(cx).has_pending_approval();
                if pending != next {
                    pending = next;
                    cx.notify();
                }
            }));
        let tree_subscription = cx.subscribe_in(
            &shell.left,
            window,
            |this, _, event: &FileTreeEvent, window, cx| match event {
                FileTreeEvent::OpenFile(path) => this.open_project_file(path.clone(), window, cx),
                FileTreeEvent::InsertSkill(skill) => {
                    this.ensure_assistant_visible(cx);
                    this.agent.update(cx, |agent, cx| {
                        agent.insert_skill_command(skill, window, cx);
                    });
                    cx.notify();
                }
                FileTreeEvent::PreviewTemplate(id) => {
                    this.open_template_preview(id.clone(), cx);
                }
                FileTreeEvent::InsertTemplate(id) => {
                    this.attach_template_to_chat(id, window, cx);
                }
                FileTreeEvent::EditTemplateExternal(id) => {
                    this.edit_template_external(id.clone(), window, cx);
                }
                FileTreeEvent::TabChanged(key) => {
                    this.left_tab_changed(key, cx);
                }
                FileTreeEvent::OpenAssetLibrary => {
                    cx.emit(Navigate(Route::Assets));
                }
                FileTreeEvent::PathsRekeyed { from, to } => {
                    this.rekey_paths(from.clone(), to.clone(), window, cx);
                }
            },
        );
        shell._subscriptions.push(tree_subscription);
        let template_preview_sub = cx.subscribe_in(
            &shell.template_preview,
            window,
            |this, _, event: &TemplatePreviewEvent, window, cx| match event {
                TemplatePreviewEvent::Insert(id) => {
                    this.attach_template_to_chat(id, window, cx);
                }
                TemplatePreviewEvent::OpenDocument(path) => {
                    this.open_target(WorkspaceTabTarget::Document(path.clone()), window, cx);
                }
                TemplatePreviewEvent::TemplatesChanged => {
                    this.refresh_templates(cx);
                }
            },
        );
        shell._subscriptions.push(template_preview_sub);
        let library_subscription = cx.subscribe_in(
            &shell.library,
            window,
            |this, _, event: &SemanticLibraryEvent, window, cx| match event {
                SemanticLibraryEvent::Open { address } => {
                    this.open_inspector(address.clone(), window, cx);
                }
                SemanticLibraryEvent::Created { address } => {
                    let is_generation_node = this
                        .app_state
                        .read(cx)
                        .handle()
                        .semantic_snapshot()
                        .ok()
                        .is_some_and(|snapshot| {
                            snapshot.resolve_row(address).is_some_and(|row| {
                                row.category() == app::SymbolCategory::GenerationNode
                            })
                        });
                    this.open_inspector(address.clone(), window, cx);
                    this.inspector.update(cx, |inspector, cx| {
                        if is_generation_node {
                            inspector.request_prompt_focus(address.clone(), window, cx);
                        } else {
                            inspector.focus_name(window, cx);
                        }
                    });
                }
                SemanticLibraryEvent::Deleted { address } => {
                    this.inspector.update(cx, |inspector, cx| {
                        if inspector.selected_address() == Some(address.as_str()) {
                            inspector.clear(window, cx);
                        }
                    });
                }
                SemanticLibraryEvent::DragStarted { .. } => this.begin_library_drag(cx),
            },
        );
        shell._subscriptions.push(library_subscription);
        let inspector_subscription = cx.subscribe_in(
            &shell.inspector,
            window,
            |this, _, event: &SemanticInspectorEvent, window, cx| match event {
                SemanticInspectorEvent::SendToAssistant { reference } => {
                    let reference = reference.clone();
                    this.agent.update(cx, |agent, cx| {
                        agent.insert_reference_text(&reference, window, cx);
                    });
                    this.right_tab = WorkspaceRightTab::Assistant;
                    this.layout.right_collapsed = false;
                    this.library_overlay = false;
                    this.compact_left_overlay = false;
                    this.compact_right_open = false;
                    this.reset_columns(cx);
                    cx.notify();
                }
                SemanticInspectorEvent::JumpToReference { source, scope } => {
                    if let Err(diagnostic) =
                        this.jump_to_reference_in_scope(source, scope, window, cx)
                    {
                        logging::debug!(
                            code = %diagnostic.code().as_str(),
                            "reference jump skipped by the project index"
                        );
                    }
                }
                SemanticInspectorEvent::GenerationNodeCreated {
                    address,
                    source_entity,
                    source_variant,
                } => {
                    this.inspector.update(cx, |inspector, cx| {
                        inspector.generation_node_create_succeeded(
                            address.clone(),
                            source_entity.clone(),
                            source_variant.clone(),
                            cx,
                        );
                    });
                    this.open_inspector(address.clone(), window, cx);
                    this.inspector.update(cx, |inspector, cx| {
                        inspector.request_prompt_focus(address.clone(), window, cx);
                    });
                }
                SemanticInspectorEvent::ContinueScratchOnCanvas { node } => {
                    let Some(canvas) = this.semantic_canvas.clone() else {
                        return;
                    };
                    let Some(path) = this.canvas_path.clone() else {
                        return;
                    };
                    let Some(at) = canvas.read(cx).viewport_center() else {
                        return;
                    };
                    let handle = this.app_state.read(cx).handle().clone();
                    let node = node.clone();
                    cx.spawn_in(window, async move |this, cx| {
                        let result = async {
                            let epoch = handle.project_epoch()?;
                            let request = app::SemanticScratchMove::new(
                                epoch,
                                node,
                                path.clone(),
                                at,
                            );
                            handle
                                .move_semantic_scratch_node_to_canvas(
                                    request,
                                    Default::default(),
                                )
                                .await
                        }
                        .await;
                        let reloaded = if result.is_ok() {
                            handle.open_semantic_canvas(&path).await.ok()
                        } else {
                            None
                        };
                        let update = this.update_in(cx, |workspace, window, cx| match result {
                            Ok(receipt) => {
                                if let Some(view) = reloaded
                                    && workspace.canvas_path.as_ref() == Some(&path)
                                    && workspace.loading_canvas.is_none()
                                {
                                    workspace.install_canvas_view(path.clone(), view, false, cx);
                                }
                                workspace.inspector.update(cx, |inspector, _cx| {
                                    inspector.scratch_generation_moved();
                                });
                                if let Some(canvas) = workspace.semantic_canvas.clone()
                                    && let Some(node_id) = receipt
                                        .canvas()
                                        .and_then(|canvas| canvas.node_ids().first().cloned())
                                {
                                    canvas.update(cx, |panel, cx| {
                                        panel.focus_node(&node_id, window, cx);
                                    });
                                }
                                let address = receipt.id().as_str().to_owned();
                                workspace.open_inspector(address, window, cx);
                            }
                            Err(error) => {
                                workspace.inspector.update(cx, |inspector, cx| {
                                    inspector.scratch_generation_failed(&error, cx);
                                });
                            }
                        });
                        if let Err(error) = update {
                            logging::warn!(
                                reason = ?error,
                                "inspector scratch continue update failed"
                            );
                        }
                    })
                    .detach();
                }
                SemanticInspectorEvent::PreviewMedia { node } => {
                    let Ok(node) = app::NodeId::parse(node) else {
                        return;
                    };
                    if let Some(canvas) = &this.semantic_canvas {
                        canvas.update(cx, |panel, cx| {
                            panel.preview_card(&node, window, cx);
                        });
                    }
                }
                SemanticInspectorEvent::LocateOnCanvas { address, node } => {
                    let Some(canvas) = this.semantic_canvas.clone() else {
                        Toast::info(t!("workspace.inspector.no_canvas").into_owned())
                            .push(window, cx);
                        return;
                    };
                    let can_locate = match (address, node) {
                        (Some(address), _) => canvas.read(cx).can_locate_address(address),
                        (None, Some(node)) => app::NodeId::parse(node)
                            .ok()
                            .is_some_and(|node| canvas.read(cx).can_locate_node(&node)),
                        (None, None) => false,
                    };
                    if !can_locate {
                        Toast::info(t!("workspace.inspector.not_on_canvas").into_owned())
                            .push(window, cx);
                        return;
                    }
                    if this.mode == CenterMode::Document {
                        this.set_mode(CenterMode::Canvas, cx);
                    }
                    let located = match (address, node) {
                        (Some(address), _) => {
                            canvas.update(cx, |panel, cx| panel.reveal_address(address, window, cx))
                        }
                        (None, Some(node)) => app::NodeId::parse(node).is_ok_and(|node| {
                            canvas.update(cx, |panel, cx| {
                                panel.focus_node(&node, window, cx);
                            });
                            true
                        }),
                        (None, None) => false,
                    };
                    if !located {
                        Toast::info(t!("workspace.inspector.not_on_canvas").into_owned())
                            .push(window, cx);
                    }
                }
                SemanticInspectorEvent::OpenInAssistant { session, .. } => {
                    let session = session.clone();
                    this.right_tab = WorkspaceRightTab::Assistant;
                    this.layout.right_collapsed = false;
                    this.library_overlay = false;
                    this.compact_left_overlay = false;
                    if this.is_compact() {
                        this.compact_right_open = true;
                    }
                    this.app_state.update(cx, |state, cx| {
                        state.open_agent_session(session.clone(), cx);
                    });
                    this.agent.update(cx, |agent, cx| {
                        agent.focus_composer(window, cx);
                    });
                    this.sync_creative_drawer_left_collapse(cx);
                    this.reset_columns(cx);
                    cx.notify();
                }
                SemanticInspectorEvent::RunGeneration { node } => {
                    let Ok(symbol) = app::SymbolId::parse(node) else {
                        return;
                    };
                    let Some(canvas) = this.semantic_canvas.clone() else {
                        Toast::info(t!("workspace.inspector.no_canvas").into_owned())
                            .push(window, cx);
                        return;
                    };
                    if this.run_active(cx) {
                        Toast::info(t!("workspace.inspector.run_in_progress").into_owned())
                            .push(window, cx);
                        return;
                    }
                    if this.mode == CenterMode::Document {
                        this.set_mode(CenterMode::Canvas, cx);
                    }
                    let key = this.app_state.read(cx).node_key(&symbol);
                    let run_bar = canvas.read(cx).run_bar().clone();
                    run_bar.update(cx, |bar, cx| {
                        bar.set_targets(vec![key], cx);
                        bar.plan(cx);
                    });
                }
            },
        );
        shell._subscriptions.push(inspector_subscription);
        let search_subscription = cx.subscribe_in(
            &search_for_subscription,
            window,
            |this, _, event: &OpenSearchDocument, window, cx| {
                this.open_target(WorkspaceTabTarget::Document(event.0.clone()), window, cx);
                this.show_search = false;
                this.sync_creative_drawer_left_collapse(cx);
                cx.notify();
            },
        );
        shell._subscriptions.push(search_subscription);
        let search_close_subscription = cx.subscribe_in(
            &search_for_subscription,
            window,
            |this, _, _: &CloseSearch, _, cx| {
                this.show_search = false;
                this.sync_creative_drawer_left_collapse(cx);
                cx.notify();
            },
        );
        shell._subscriptions.push(search_close_subscription);
        let agent_subscription = cx.subscribe_in(
            &shell.agent,
            window,
            |this, _, event: &LocateMention, window, cx| {
                this.locate_mention(event.mention().clone(), window, cx);
            },
        );
        shell._subscriptions.push(agent_subscription);
        let reference_subscription = cx.subscribe_in(
            &shell.agent,
            window,
            |this, _, event: &LocateReference, window, cx| {
                if let Err(diagnostic) = this.jump_to_reference(event.source(), window, cx) {
                    logging::debug!(
                        code = %diagnostic.code().as_str(),
                        "reference jump skipped by the project index"
                    );
                }
            },
        );
        shell._subscriptions.push(reference_subscription);
        let skill_subscription = cx.subscribe_in(
            &shell.agent,
            window,
            |this, _, event: &OpenSkill, window, cx| match app::WorkspacePath::parse(event.path()) {
                Ok(path) => this.open_target(WorkspaceTabTarget::Document(path), window, cx),
                Err(error) => logging::debug!(
                    reason = ?error,
                    "agent skill document path rejected"
                ),
            },
        );
        shell._subscriptions.push(skill_subscription);
        let studio_subscription = cx.subscribe_in(
            &shell.creative_studio,
            window,
            |this, _, event: &CreativeStudioEvent, window, cx| {
                this.handle_creative_studio_event(event, window, cx);
            },
        );
        shell._subscriptions.push(studio_subscription);
        shell._subscriptions.push(cx.observe_in(
            &shell.creative_studio,
            window,
            |this, studio, window, cx| {
                studio.update(cx, |panel, cx| panel.sync_panel_state(window, cx));
                this.sync_creative_drawer_left_collapse(cx);
                cx.notify();
            },
        ));
        shell
            ._subscriptions
            .push(cx.observe_window_bounds(window, |this, window, cx| {
                let width = window.viewport_size().width;
                if width != this.viewport_width {
                    let was_compact = this.is_compact();
                    this.viewport_width = width;
                    if was_compact != this.is_compact() {
                        this.reset_compact_panels();
                    }
                    if this.inspector_active(cx) {
                        this.left_auto_collapsed = this.needs_left_collapse(cx);
                    } else if !this.layout.left_collapsed {
                        this.left_auto_collapsed = false;
                    }
                    this.sync_creative_drawer_left_collapse(cx);
                    this.reset_columns(cx);
                }
            }));
        shell
            ._subscriptions
            .push(cx.observe(&shell.mini_player, |this, mini_player, cx| {
                let visible = mini_player.read(cx).visible(cx);
                if visible != this.mini_player_visible {
                    this.mini_player_visible = visible;
                    cx.notify();
                }
            }));
        shell.refresh_project(cx);
        shell
    }

    fn refresh_project(&mut self, cx: &mut Context<Self>) {
        let project_key = self.project_key(cx);
        if project_key != self.active_project_key {
            self.active_project_key = project_key.clone();
            self.inspector.update(cx, |inspector, _| {
                inspector.clear_project_memory();
            });
            self.semantic_canvas = None;
            self.sync_inspector_run_bar(cx);
            self.sync_inspector_canvas(cx);
            self.canvas_subscription = None;
            self.canvas_observation = None;
            self.canvas_media_observation = None;
            self.canvas_path = None;
            self.loading_canvas = None;
            self.canvas_load_generation = self.canvas_load_generation.wrapping_add(1);
            self.restoring_canvas = false;
            self.canvas_restore_attempted = false;
            self.pending_canvas_focus = None;
            self.clear_document_cache();
            self.reset_script_canvas_index();
            self.status_nodes_edges_cache = None;
            self.tabs = TabStripModel::new();
            self.mode = CenterMode::Canvas;
            self.library_overlay = false;
            self.left_auto_collapsed = false;
            self.creative_drawer_collapsed_left = false;
            self.template_preview_open = false;
            self.template_preview
                .update(cx, |panel, cx| panel.clear(cx));
            self.left
                .update(cx, |left, cx| left.set_previewed_template(None, cx));
            self.creative_studio
                .update(cx, |panel, cx| panel.reset_project_state(cx));
            self.show_search = false;
            self.local_state = None;
            self.local_state_generation = self.local_state_generation.wrapping_add(1);
            self.local_state_saving = false;
            self.pending_local_state.clear();
            self.creative_studio_generation = self.creative_studio_generation.wrapping_add(1);
            self.lightbox_load_generation = self.lightbox_load_generation.wrapping_add(1);
            self.rough_cut_preview_in_flight = false;
            self.matrix_shoot_in_flight = false;
            self.rerun_stale_in_flight = false;
            self.scratch_audio_in_flight = false;
            self.continuity_checks_in_flight.clear();
            self.recipe_instantiate_in_flight = false;
            self.recipe_instance_counter = 0;
            self.app_state
                .update(cx, |state, _| state.set_active_canvas(None));
        }
        if self.local_state.is_none() {
            self.local_state = self.app_state.read(cx).local_project_state();
        }
        if let Some(local) = self.local_state.clone() {
            let handle = self.app_state.read(cx).handle().clone();
            let recipes = match handle.load_subgraph_recipes() {
                Ok(recipes) => recipes,
                Err(error) => {
                    logging::warn!(
                        error.code = error.code().as_str(),
                        "creative recipes could not be loaded"
                    );
                    Vec::new()
                }
            };
            let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
            let digests = local.adopted_digests();
            self.sync_incremental_script_index(cx);
            let sync_drawer = self.creative_studio.read(cx).state().active_drawer
                == CreativeStudioDrawer::ScriptCanvasSync;
            let drawer_index = if sync_drawer && !self.script_index_drawer_synced {
                self.script_index_drawer_synced = true;
                Some(self.script_canvas_index.to_link_index())
            } else {
                None
            };
            self.creative_studio.update(cx, |panel, cx| {
                panel.set_project_studio_state(local.budget_ledger(), recipes, cx);
                if let Some(snapshot) = snapshot.as_ref() {
                    panel
                        .state_mut()
                        .refresh_staleness_from_snapshot(snapshot.core(), &digests);
                }
                if let Some(index) = drawer_index {
                    panel.state_mut().script_canvas_index = index;
                }
            });
        }
        let active_drawer = self.creative_studio.read(cx).state().active_drawer;
        if active_drawer != CreativeStudioDrawer::Closed {
            self.refresh_creative_drawer(active_drawer, cx);
        }
        self.load_layout(cx);
        if project_key.is_none() {
            self.semantic_canvas = None;
            self.sync_inspector_run_bar(cx);
            self.sync_inspector_canvas(cx);
            self.canvas_subscription = None;
            self.canvas_observation = None;
            self.canvas_media_observation = None;
            self.canvas_path = None;
            self.loading_canvas = None;
            self.restoring_canvas = false;
            self.canvas_restore_attempted = false;
            self.pending_canvas_focus = None;
            self.clear_document_cache();
            self.reset_script_canvas_index();
            self.status_nodes_edges_cache = None;
            self.tabs = TabStripModel::new();
            self.template_preview_open = false;
            self.template_preview
                .update(cx, |panel, cx| panel.clear(cx));
            self.left
                .update(cx, |left, cx| left.set_previewed_template(None, cx));
            self.show_search = false;
            self.local_state_generation = self.local_state_generation.wrapping_add(1);
            self.local_state_saving = false;
            self.pending_local_state.clear();
            self.app_state
                .update(cx, |state, _| state.set_active_canvas(None));
            self.sync_file_tree_tab(cx);
            self.sync_creative_drawer_left_collapse(cx);
            return;
        }
        if let Some(path) = self.canvas_path.clone() {
            self.app_state
                .update(cx, |state, _| state.set_active_canvas(Some(path)));
        }
        if self.semantic_canvas.is_none()
            && self.loading_canvas.is_none()
            && !self.restoring_canvas
            && !self.canvas_restore_attempted
        {
            self.restoring_canvas = true;
            self.canvas_restore_attempted = true;
            self.restore_canvas(cx);
        }
        cx.notify();
    }

    fn create_canvas(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let project_key = self.project_key(cx);
        let name = t!("canvas.default_name").into_owned();
        cx.spawn(async move |this, cx| {
            let result = create_canvas_document(&handle, &name).await;
            let Some(this) = this.upgrade() else {
                return;
            };
            this.update(cx, |workspace, cx| {
                if workspace.project_key(cx) != project_key {
                    return;
                }
                match result {
                    Ok(view) => workspace.install_loaded_canvas(view.path().clone(), view, cx),
                    Err(error) => ErrorCenter::report("canvas.semantic.create", error, cx),
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn restore_canvas(&mut self, cx: &mut Context<Self>) {
        let last = self
            .local_state
            .as_ref()
            .and_then(|state| state.last_canvas())
            .map(str::to_owned);
        let handle = self.app_state.read(cx).handle().clone();
        let project_key = self.project_key(cx);
        cx.spawn(async move |this, cx| {
            let mut last_path = None;
            let mut loaded = None;
            let mut load_error = None;
            if let Some(last) = last
                && let Ok(path) = app::WorkspacePath::parse(&last)
            {
                last_path = Some(path.clone());
                match handle.open_semantic_canvas(&path).await {
                    Ok(view) => loaded = Some((path, view)),
                    Err(error) => load_error = Some(error),
                }
            }
            if loaded.is_none() {
                let mut queue = match app::WorkspacePath::parse("canvases") {
                    Ok(path) => vec![path],
                    Err(_) => Vec::new(),
                };
                let mut candidates = Vec::new();
                while let Some(directory) = queue.pop() {
                    let Ok(entries) = handle.list_project_entries(&directory).await else {
                        continue;
                    };
                    for entry in entries {
                        if entry.is_directory() {
                            queue.push(entry.path().clone());
                            continue;
                        }
                        if is_canvas_path(entry.path().as_str()) {
                            candidates.push(entry.path().clone());
                        }
                    }
                }
                candidates.sort_by(|left, right| {
                    let left_main = left.as_str() == "canvases/main/canvas.json";
                    let right_main = right.as_str() == "canvases/main/canvas.json";
                    right_main
                        .cmp(&left_main)
                        .then_with(|| left.as_str().cmp(right.as_str()))
                });
                for candidate in candidates {
                    if last_path.as_ref() == Some(&candidate) {
                        continue;
                    }
                    match handle.open_semantic_canvas(&candidate).await {
                        Ok(view) => {
                            loaded = Some((candidate, view));
                            break;
                        }
                        Err(error) => {
                            if load_error.as_ref().is_none_or(canvas_file_missing) {
                                load_error = Some(error);
                            }
                        }
                    }
                }
            }
            let Some(this) = this.upgrade() else {
                return;
            };
            this.update(cx, |workspace, cx| {
                if workspace.project_key(cx) != project_key {
                    return;
                }
                workspace.restoring_canvas = false;
                if workspace.semantic_canvas.is_some() || workspace.loading_canvas.is_some() {
                    return;
                }
                match loaded {
                    Some((path, view)) => {
                        if let Some(error) = load_error.filter(|error| !canvas_file_missing(error))
                        {
                            ErrorCenter::report("canvas.semantic.load", error, cx);
                        }
                        workspace.install_loaded_canvas(path, view, cx);
                    }
                    None => {
                        if let Some(error) = load_error.filter(|error| !canvas_file_missing(error))
                        {
                            ErrorCenter::report("canvas.semantic.load", error, cx);
                        }
                    }
                }
            });
        })
        .detach();
    }

    fn install_loaded_canvas(
        &mut self,
        path: app::WorkspacePath,
        view: app::SemanticCanvasView,
        cx: &mut Context<Self>,
    ) {
        self.tabs
            .open_pinned(WorkspaceTabTarget::Canvas(path.clone()));
        self.sync_file_tree_tab(cx);
        self.mode = CenterMode::Canvas;
        self.install_canvas_view(path, view, false, cx);
    }

    fn install_canvas_view(
        &mut self,
        path: app::WorkspacePath,
        view: app::SemanticCanvasView,
        persist_last_canvas: bool,
        cx: &mut Context<Self>,
    ) {
        let app_state = self.app_state.clone();
        let prefs = self.prefs.clone();
        let panel = cx.new(|cx| SemanticCanvasPanel::from_view(app_state, view, cx));
        panel.update(cx, |panel, cx| panel.attach_preferences(prefs, cx));
        let subscription = subscribe_canvas_events(&panel, cx);
        let observation = cx.observe(&panel, |this, _, cx| {
            this.refresh_status_nodes_edges_cache(cx);
            this.sync_inspector_canvas(cx);
        });
        let canvas_observation =
            cx.observe(&panel, |this, _, cx| this.sync_inspector_canvas_media(cx));
        self.semantic_canvas = Some(panel);
        self.sync_creative_drawer_left_collapse(cx);
        self.refresh_status_nodes_edges_cache(cx);
        self.canvas_observation = Some(observation);
        self.sync_inspector_run_bar(cx);
        self.sync_inspector_canvas(cx);
        self.canvas_media_observation = Some(canvas_observation);
        self.canvas_subscription = Some(subscription);
        self.canvas_path = Some(path.clone());
        self.app_state
            .update(cx, |state, _| state.set_active_canvas(Some(path.clone())));
        if persist_last_canvas {
            self.set_last_canvas(Some(path.as_str()), cx);
        } else {
            self.remember_last_canvas(Some(path.as_str()), cx);
        }
        if let Some((pending_path, node)) = self.pending_canvas_focus.take() {
            if pending_path == path {
                if let Some(canvas) = &self.semantic_canvas {
                    canvas.update(cx, |panel, cx| panel.focus_node_on_layout(&node, cx));
                }
            } else {
                self.pending_canvas_focus = Some((pending_path, node));
            }
        }
        cx.notify();
    }

    fn sync_file_tree_tab(&self, cx: &mut Context<Self>) {
        let path = self
            .tabs
            .active_target()
            .map(|target| target.path().as_str().to_owned());
        self.left
            .update(cx, |sidebar, cx| sidebar.set_active_tab(path, cx));
    }

    fn load_layout(&mut self, cx: &mut Context<Self>) {
        let layout = self
            .project_key(cx)
            .and_then(|key| self.prefs.read(cx).layout_for(&key).cloned())
            .unwrap_or_default();
        let widths_changed = self.layout.left_width != layout.left_width
            || self.layout.right_width != layout.right_width
            || self.layout.left_collapsed != layout.left_collapsed
            || self.layout.right_collapsed != layout.right_collapsed;
        self.layout = layout;
        self.apply_local_state(cx);
        if widths_changed {
            self.reset_columns(cx);
        }
        self.sync_creative_drawer_left_collapse(cx);
    }

    fn apply_local_state(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.local_state.clone() else {
            self.apply_compact_widths(cx);
            return;
        };
        if let Some(width) = state.panel_width("left") {
            self.layout.left_width = width as f32;
        }
        if let Some(width) = state.panel_width("library") {
            self.library_width = width as f32;
        }
        if let Some(width) = state.panel_width("right") {
            self.layout.right_width = width as f32;
        }
        if let Some(tab) = state.panel_tab("right")
            && let Some(tab) = WorkspaceRightTab::from_key(tab)
        {
            self.right_tab = tab;
        }
        if let Some(tab) = state.panel_tab("left") {
            self.left.update(cx, |left, cx| left.set_tab_key(tab, cx));
        }
        self.apply_compact_widths(cx);
        self.sync_canvas_insets(cx);
    }

    fn apply_compact_widths(&mut self, cx: &App) {
        let inspector_selected = self.inspector.read(cx).has_selection();
        if self.is_compact() && self.right_tab == WorkspaceRightTab::Inspector && inspector_selected
        {
            self.left_auto_collapsed = true;
        } else if !self.layout.left_collapsed {
            self.left_auto_collapsed = false;
        }
    }

    fn reset_columns(&mut self, cx: &mut Context<Self>) {
        self.columns_state.update(cx, |state, _| state.clear());
        self.sync_canvas_insets(cx);
        cx.notify();
    }

    fn apply_live_overlay_resize(&mut self, sizes: &[Pixels], cx: &mut Context<Self>) {
        if self.is_compact() {
            return;
        }
        let (left_width, right_width) = column_widths(sizes);
        if let Some(width) = left_width {
            if self.left_tab_key(cx) == "library" {
                self.library_width = width.clamp(LIBRARY_WIDTH_MIN, LIBRARY_WIDTH_MAX);
            } else {
                self.layout.left_width = width.clamp(LEFT_WIDTH_MIN, LEFT_WIDTH_MAX);
            }
        }
        if let Some(width) = right_width {
            self.layout.right_width = width.clamp(RIGHT_WIDTH_MIN, RIGHT_WIDTH_MAX);
        }
        self.sync_canvas_insets(cx);
    }

    fn project_key(&self, cx: &App) -> Option<String> {
        self.app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_string_lossy().into_owned())
    }

    fn persist_layout(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.project_key(cx) else {
            return;
        };
        let layout = self.layout.clone();
        self.prefs.update(cx, |prefs, cx| {
            prefs.store_layout(key, layout, cx);
        });
    }

    fn left_tab_key(&self, cx: &App) -> &'static str {
        self.left.read(cx).tab_key()
    }

    fn left_width(&self, cx: &App) -> f32 {
        if self.left_tab_key(cx) == "library" {
            return self.library_width();
        }
        if self.layout.left_width > 0.0 {
            self.layout.left_width.clamp(LEFT_WIDTH_MIN, LEFT_WIDTH_MAX)
        } else {
            LEFT_WIDTH_DEFAULT
        }
    }

    fn library_width(&self) -> f32 {
        if self.library_width > 0.0 {
            self.library_width
                .clamp(LIBRARY_WIDTH_MIN, LIBRARY_WIDTH_MAX)
        } else {
            LIBRARY_WIDTH_DEFAULT
        }
    }

    fn right_width(&self) -> f32 {
        let configured = if self.layout.right_width > 0.0 {
            self.layout
                .right_width
                .clamp(RIGHT_WIDTH_MIN, RIGHT_WIDTH_MAX)
        } else {
            RIGHT_WIDTH_DEFAULT
        };
        if self.is_compact() && self.right_tab == WorkspaceRightTab::Inspector {
            configured.min(COMPACT_INSPECTOR_WIDTH)
        } else {
            configured
        }
    }

    fn inspector_active(&self, cx: &App) -> bool {
        self.right_tab == WorkspaceRightTab::Inspector
            && !self.layout.right_collapsed
            && self.inspector.read(cx).has_selection()
    }

    pub fn local_layout(&self, cx: &App) -> WorkspaceLocalLayout {
        WorkspaceLocalLayout {
            left_width: if self.layout.left_width > 0.0 {
                self.layout.left_width
            } else {
                LEFT_WIDTH_DEFAULT
            },
            library_width: self.library_width(),
            right_width: self.right_width(),
            left_tab: self.left_tab_key(cx).to_owned(),
            right_tab: self.right_tab,
            left_collapsed: self.layout.left_collapsed,
            right_collapsed: self.layout.right_collapsed,
        }
    }

    pub fn panel_width(&self, panel: WorkspacePanel, cx: &App) -> f32 {
        match panel {
            WorkspacePanel::Left => self.left_width(cx),
            WorkspacePanel::Library => self.library_width(),
            WorkspacePanel::Right => self.right_width(),
        }
    }

    pub fn set_panel_width(&mut self, panel: WorkspacePanel, width: f32, cx: &mut Context<Self>) {
        match panel {
            WorkspacePanel::Left => {
                self.layout.left_width = width.clamp(LEFT_WIDTH_MIN, LEFT_WIDTH_MAX);
            }
            WorkspacePanel::Library => {
                self.library_width = width.clamp(LIBRARY_WIDTH_MIN, LIBRARY_WIDTH_MAX);
            }
            WorkspacePanel::Right => {
                self.layout.right_width = width.clamp(RIGHT_WIDTH_MIN, RIGHT_WIDTH_MAX);
            }
        }
        self.persist_local_state(cx);
        self.sync_creative_drawer_left_collapse(cx);
        self.reset_columns(cx);
    }

    pub fn left_panel_auto_collapsed(&self) -> bool {
        self.left_auto_collapsed
    }

    pub fn right_tab(&self) -> WorkspaceRightTab {
        self.right_tab
    }

    pub fn library_overlay_visible(&self) -> bool {
        self.library_overlay
    }

    pub fn inspector_selection(&self, cx: &App) -> Option<String> {
        self.inspector
            .read(cx)
            .selected_address()
            .map(str::to_owned)
    }

    pub fn inspector_variant(&self, cx: &App) -> Option<String> {
        self.inspector
            .read(cx)
            .selected_variant()
            .map(str::to_owned)
    }

    pub fn edit_selected_name(
        &mut self,
        name: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inspector.update(cx, |inspector, cx| {
            inspector.edit_name(name, window, cx);
        });
    }

    pub fn add_selected_alias(
        &mut self,
        alias: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inspector.update(cx, |inspector, cx| {
            inspector.add_alias_value(alias, window, cx);
        });
    }

    pub fn begin_library_drag(&mut self, cx: &mut Context<Self>) {
        if self.library_overlay {
            self.library_overlay = false;
            self.reset_columns(cx);
            cx.notify();
        }
    }

    pub fn local_project_state(&self, cx: &App) -> Option<app::ProjectLocalState> {
        let project_id = self.app_state.read(cx).project()?.project_id()?.to_owned();
        let mut state = self
            .local_state
            .clone()
            .unwrap_or_else(|| app::ProjectLocalState::new(project_id));
        let left_width = if self.layout.left_width > 0.0 {
            self.layout.left_width
        } else {
            LEFT_WIDTH_DEFAULT
        };
        let right_width = if self.layout.right_width > 0.0 {
            self.layout.right_width
        } else {
            RIGHT_WIDTH_DEFAULT
        };
        state.set_panel_width("left", left_width as u32);
        state.set_panel_width("library", self.library_width() as u32);
        state.set_panel_width("right", right_width as u32);
        state.set_panel_tab("left", self.left_tab_key(cx));
        state.set_panel_tab("right", self.right_tab.key());
        Some(state)
    }

    fn persist_local_state(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.local_project_state(cx) else {
            return;
        };
        self.local_state = Some(state.clone());
        self.save_local_state(
            move |local| {
                for panel in ["left", "library", "right"] {
                    if let Some(width) = state.panel_width(panel) {
                        local.set_panel_width(panel, width);
                    }
                    if let Some(tab) = state.panel_tab(panel) {
                        local.set_panel_tab(panel, tab);
                    }
                }
            },
            cx,
        );
    }

    pub fn apply_local_project_state(
        &mut self,
        state: app::ProjectLocalState,
        cx: &mut Context<Self>,
    ) {
        self.local_state = Some(state);
        self.apply_local_state(cx);
        self.sync_creative_drawer_left_collapse(cx);
        self.reset_columns(cx);
        cx.notify();
    }

    pub fn activate(&mut self, cx: &mut Context<Self>) {
        self.refresh_project(cx);
    }

    pub fn tabs(&self) -> &TabStripModel {
        &self.tabs
    }

    pub fn has_semantic_canvas(&self) -> bool {
        self.semantic_canvas.is_some()
    }

    pub fn semantic_canvas_panel(&self) -> Option<&Entity<SemanticCanvasPanel>> {
        self.semantic_canvas.as_ref()
    }

    pub fn document_panel(&self) -> Option<&Entity<DocumentPanel>> {
        self.active_document()
    }

    fn active_document(&self) -> Option<&Entity<DocumentPanel>> {
        self.active_document_path
            .as_ref()
            .and_then(|path| self.document_cache.get(path))
    }

    fn clear_document_cache(&mut self) {
        self.active_document_path = None;
        self.document_cache.clear();
        self.document_lru.clear();
        self.document_subscriptions.clear();
    }

    fn reset_script_canvas_index(&mut self) {
        self.script_canvas_index = app::IncrementalScriptCanvasIndex::new();
        self.script_index_snapshot_version = None;
        self.script_index_drawer_synced = false;
    }

    fn compute_status_nodes_edges(&self, cx: &App) -> Option<StatusNodesEdgesCache> {
        let canvas = self.semantic_canvas.as_ref()?;
        let canvas_entity_id = canvas.entity_id();
        let metrics_version = canvas.read(cx).status_metrics_version(cx);
        let locale = rust_i18n::locale().to_string();
        let projection = canvas.read(cx).projection();
        let text = t!(
            "workspace.status.nodes_edges",
            nodes = localize_count("workspace.status.nodes", projection.cards().len()),
            edges = localize_count("workspace.status.edges", projection.lines().len())
        )
        .into_owned();
        Some(StatusNodesEdgesCache {
            canvas_entity_id,
            metrics_version,
            locale,
            text,
        })
    }

    fn refresh_status_nodes_edges_cache(&mut self, cx: &App) {
        let Some(canvas) = self.semantic_canvas.as_ref() else {
            self.status_nodes_edges_cache = None;
            return;
        };
        let canvas_entity_id = canvas.entity_id();
        let metrics_version = canvas.read(cx).status_metrics_version(cx);
        let locale = rust_i18n::locale().to_string();
        let cache_hit = self
            .status_nodes_edges_cache
            .as_ref()
            .is_some_and(|cached| {
                cached.canvas_entity_id == canvas_entity_id
                    && cached.metrics_version == metrics_version
                    && cached.locale == locale
            });
        if !cache_hit {
            self.status_nodes_edges_cache = self.compute_status_nodes_edges(cx);
        }
    }

    fn touch_document_lru(&mut self, path: &app::WorkspacePath) {
        self.document_lru.retain(|entry| entry != path);
        self.document_lru.push_back(path.clone());
    }

    fn evict_document_cache_if_needed(&mut self, cx: &App) {
        while self.document_cache.len() > DOCUMENT_CACHE_MAX_ENTRIES {
            let candidate_index = self.document_lru.iter().position(|candidate| {
                if self.active_document_path.as_ref() == Some(candidate) {
                    return false;
                }
                let Some(document) = self.document_cache.get(candidate) else {
                    return true;
                };
                let panel = document.read(cx);
                !panel.is_dirty() && !panel.is_saving() && !panel.is_composing(cx)
            });
            let Some(index) = candidate_index else {
                break;
            };
            if let Some(evicted_path) = self.document_lru.remove(index) {
                self.document_cache.remove(&evicted_path);
                self.document_subscriptions.remove(&evicted_path);
            }
        }
    }

    pub fn library(&self) -> &Entity<SemanticLibrary> {
        &self.library
    }

    pub fn toggle_left_panel(&mut self, cx: &mut Context<Self>) {
        if self.is_compact() && self.has_semantic_project(cx) {
            self.library_overlay = !self.library_overlay;
            if self.library_overlay {
                self.compact_left_overlay = false;
                self.compact_right_open = false;
                self.history_open = false;
                self.trash_open = false;
                self.deactivate_history(cx);
                self.deactivate_trash(cx);
            }
            self.reset_columns(cx);
            cx.notify();
            return;
        }
        if self.is_compact() {
            self.library_overlay = false;
            if self.compact_left_overlay {
                self.compact_left_overlay = false;
            } else if self.compact_right_open {
                self.compact_left_visible = true;
                self.compact_left_overlay = true;
            } else {
                self.compact_left_visible = !self.compact_left_visible;
            }
            self.reset_columns(cx);
            return;
        }
        if self.creative_studio.read(cx).is_drawer_open()
            && self.studio_drawer_left_collapse_needed(cx)
        {
            self.creative_studio.update(cx, |panel, cx| {
                panel.open_drawer(CreativeStudioDrawer::Closed, cx);
            });
            self.creative_drawer_collapsed_left = false;
            self.left_auto_collapsed = false;
            self.layout.left_collapsed = false;
            self.persist_layout(cx);
            self.reset_columns(cx);
            cx.notify();
            return;
        }
        let left_open = !self.layout.left_collapsed && !self.left_auto_collapsed;
        self.layout.left_collapsed = left_open;
        self.left_auto_collapsed = false;
        self.persist_layout(cx);
        self.reset_columns(cx);
    }

    pub fn toggle_right_panel(&mut self, cx: &mut Context<Self>) {
        if self.right_tab == WorkspaceRightTab::Inspector {
            if self.is_compact() && self.compact_right_open {
                self.compact_right_open = false;
                self.layout.right_collapsed = true;
                self.left_auto_collapsed = false;
            } else {
                self.layout.right_collapsed = !self.layout.right_collapsed;
                if self.layout.right_collapsed {
                    self.left_auto_collapsed = false;
                } else if self.is_compact() {
                    self.left_auto_collapsed = true;
                }
            }
            self.persist_layout(cx);
            self.persist_local_state(cx);
            self.sync_creative_drawer_left_collapse(cx);
            self.reset_columns(cx);
            return;
        }
        if self.is_compact() {
            self.library_overlay = false;
            self.compact_right_open = !self.compact_right_open;
            if !self.compact_right_open {
                self.compact_left_overlay = false;
            }
            self.sync_creative_drawer_left_collapse(cx);
            self.reset_columns(cx);
            return;
        }
        self.layout.right_collapsed = !self.layout.right_collapsed;
        self.persist_layout(cx);
        self.sync_creative_drawer_left_collapse(cx);
        self.reset_columns(cx);
    }

    fn has_semantic_project(&self, cx: &App) -> bool {
        self.app_state.read(cx).semantic_snapshot().is_some()
    }

    pub fn open_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.left.update(cx, |left, cx| left.show_library(cx));
        self.history_open = false;
        self.trash_open = false;
        self.deactivate_history(cx);
        self.deactivate_trash(cx);
        if self.is_compact() {
            self.library_overlay = true;
            self.compact_left_overlay = false;
            self.compact_right_open = false;
        } else {
            self.layout.left_collapsed = false;
            self.left_auto_collapsed = false;
            self.persist_layout(cx);
        }
        self.persist_local_state(cx);
        self.sync_creative_drawer_left_collapse(cx);
        self.reset_columns(cx);
        cx.notify();
        self.focus_library(window, cx);
    }

    fn focus_library(&self, window: &mut Window, cx: &mut Context<Self>) {
        let library = self.library.clone();
        window.defer(cx, move |window, cx| {
            library.update(cx, |library, cx| library.focus(window, cx));
        });
    }

    pub fn snapshot_seed_scratch_generation(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inspector.update(cx, |inspector, cx| {
            inspector.snapshot_seed_scratch_generation(window, cx);
        });
    }

    pub fn open_inspector(
        &mut self,
        address: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_inspector_target(SemanticInspectorTarget::Address(address.into()), window, cx);
    }

    pub fn open_inspector_target(
        &mut self,
        target: SemanticInspectorTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.right_tab = WorkspaceRightTab::Inspector;
        self.layout.right_collapsed = false;
        self.library_overlay = false;
        self.compact_left_overlay = false;
        self.compact_right_open = false;
        self.history_open = false;
        self.trash_open = false;
        self.deactivate_history(cx);
        self.deactivate_trash(cx);
        self.inspector.update(cx, |inspector, cx| {
            inspector.open_target(target, window, cx)
        });
        if self.is_compact() || self.needs_left_collapse(cx) {
            self.left_auto_collapsed = true;
        }
        self.persist_local_state(cx);
        self.sync_creative_drawer_left_collapse(cx);
        self.reset_columns(cx);
        cx.notify();
    }

    pub fn snapshot_apply_fixture(
        &mut self,
        fixture: SnapshotFixture,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<bool, String> {
        let result = self.snapshot_apply_fixture_inner(fixture, window, cx);
        self.sync_creative_drawer_left_collapse(cx);
        result
    }

    fn snapshot_apply_fixture_inner(
        &mut self,
        fixture: SnapshotFixture,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<bool, String> {
        self.show_search = false;
        self.creative_studio.update(cx, |panel, cx| {
            panel.state_mut().active_drawer = CreativeStudioDrawer::Closed;
            cx.notify();
        });
        let assistant = matches!(
            fixture,
            SnapshotFixture::AssistantPanel
                | SnapshotFixture::AssistantHistory
                | SnapshotFixture::AssistantThinkingTools
                | SnapshotFixture::AssistantApprovalQuestion
        );
        let compact_right_open = assistant && self.is_compact();
        if self.compact_right_open != compact_right_open {
            self.compact_right_open = compact_right_open;
            self.reset_columns(cx);
        }
        if !assistant {
            self.layout.right_collapsed = true;
        }
        if !matches!(
            fixture,
            SnapshotFixture::WorkspaceSplitView
                | SnapshotFixture::DocumentSourceMode
                | SnapshotFixture::DocumentPreviewMode
        ) {
            self.mode = CenterMode::Canvas;
        }
        if !matches!(
            fixture,
            SnapshotFixture::WorkspaceLeftAssets
                | SnapshotFixture::SkillsTab
                | SnapshotFixture::TemplatesPreview
        ) {
            self.left
                .update(cx, |left, cx| left.set_tab_key("files", cx));
        }
        match fixture {
            SnapshotFixture::AssistantPanel => {
                self.right_tab = WorkspaceRightTab::Assistant;
                self.layout.right_collapsed = false;
                self.agent
                    .update(cx, |agent, cx| agent.snapshot_seed_conversation(window, cx));
                cx.notify();
                Ok(true)
            }
            SnapshotFixture::AssistantHistory => {
                self.right_tab = WorkspaceRightTab::Assistant;
                self.layout.right_collapsed = false;
                self.agent
                    .update(cx, |agent, cx| agent.snapshot_show_history(cx));
                cx.notify();
                Ok(true)
            }
            SnapshotFixture::AssistantThinkingTools => {
                self.right_tab = WorkspaceRightTab::Assistant;
                self.layout.right_collapsed = false;
                self.agent.update(cx, |agent, cx| {
                    agent.snapshot_seed_thinking_and_tools(window, cx)
                });
                cx.notify();
                Ok(true)
            }
            SnapshotFixture::AssistantApprovalQuestion => {
                self.right_tab = WorkspaceRightTab::Assistant;
                self.layout.right_collapsed = false;
                self.agent.update(cx, |agent, cx| {
                    agent.snapshot_seed_approval_and_question(window, cx)
                });
                cx.notify();
                Ok(true)
            }
            SnapshotFixture::WorkspaceSplitView => {
                let canvas_path = app::WorkspacePath::parse("canvases/main/canvas.json")
                    .map_err(|error| format!("invalid snapshot canvas path: {error:?}"))?;
                let doc_path = app::WorkspacePath::parse("docs/script.md")
                    .map_err(|error| format!("invalid snapshot document path: {error:?}"))?;
                self.open_target(WorkspaceTabTarget::Canvas(canvas_path), window, cx);
                self.open_document(doc_path, window, cx);
                self.set_mode(CenterMode::Split, cx);
                cx.notify();
                Ok(true)
            }
            SnapshotFixture::WorkspaceSearch => {
                self.show_search = true;
                self.search.update(cx, |search, cx| {
                    search.snapshot_seed_search("linxiao", "linxiao_v2", window, cx)
                });
                cx.notify();
                Ok(true)
            }
            SnapshotFixture::WorkspaceLeftAssets => {
                self.layout.left_collapsed = false;
                self.left
                    .update(cx, |left, cx| left.set_tab_key("assets", cx));
                cx.notify();
                Ok(true)
            }
            SnapshotFixture::DocumentSourceMode => {
                let doc_path = app::WorkspacePath::parse("docs/script.md")
                    .map_err(|error| format!("invalid snapshot document path: {error:?}"))?;
                self.open_target(WorkspaceTabTarget::Document(doc_path), window, cx);
                let Some(document) = self.active_document().cloned() else {
                    return Ok(false);
                };
                document.update(cx, |doc, cx| {
                    doc.set_mode(DocumentViewMode::Source, window, cx)
                });
                cx.notify();
                Ok(true)
            }
            SnapshotFixture::DocumentPreviewMode => {
                let doc_path = app::WorkspacePath::parse("docs/script.md")
                    .map_err(|error| format!("invalid snapshot document path: {error:?}"))?;
                self.open_target(WorkspaceTabTarget::Document(doc_path), window, cx);
                let Some(document) = self.active_document().cloned() else {
                    return Ok(false);
                };
                document.update(cx, |doc, cx| {
                    doc.set_mode(DocumentViewMode::Preview, window, cx)
                });
                cx.notify();
                Ok(true)
            }
            SnapshotFixture::SkillsTab => {
                self.layout.left_collapsed = false;
                self.left
                    .update(cx, |left, cx| left.set_tab_key("skills", cx));
                cx.notify();
                Ok(true)
            }
            SnapshotFixture::TemplatesPreview => {
                let id = self
                    .left
                    .update(cx, |left, cx| left.snapshot_first_template(cx));
                let Some(id) = id else {
                    return Ok(false);
                };
                self.open_template_preview(id, cx);
                Ok(true)
            }
            SnapshotFixture::CreativeStudioRoughCut => {
                let snapshot = self.snapshot_semantic_source(cx)?;
                let ordered = vec![
                    parse_snapshot_symbol("shot")?,
                    parse_snapshot_symbol("shot01")?,
                    parse_snapshot_symbol("shot02")?,
                ];
                let mut overlays = BTreeMap::new();
                overlays.insert(
                    "shot".to_owned(),
                    ShotMediaOverlay {
                        visual_path: Some("media/imports/shot-01.mp4".to_owned()),
                        is_video: true,
                        scratch_audio_path: Some("media/imports/shot-01.wav".to_owned()),
                        duration_ms: Some(4_200),
                        in_point_ms: Some(0),
                        out_point_ms: Some(4_200),
                        subtitle_text: Some("林霄：雨还没停。".to_owned()),
                    },
                );
                overlays.insert(
                    "shot01".to_owned(),
                    ShotMediaOverlay {
                        visual_path: Some("media/imports/take-2.png".to_owned()),
                        is_video: false,
                        scratch_audio_path: None,
                        duration_ms: Some(3_600),
                        in_point_ms: None,
                        out_point_ms: None,
                        subtitle_text: Some("客栈门轴轻响。".to_owned()),
                    },
                );
                self.creative_studio.update(cx, |panel, cx| {
                    panel.state_mut().refresh_rough_cut(
                        "雨夜推门 · 第一幕",
                        snapshot.core(),
                        &ordered,
                        &overlays,
                        4_000,
                    );
                    cx.notify();
                });
                cx.notify();
                Ok(true)
            }
            SnapshotFixture::CreativeStudioLightbox => {
                let takes = vec![
                    LightboxTake {
                        take_id: "take_1".to_owned(),
                        label: "Take 1 · 门半开".to_owned(),
                        media_path: "media/imports/take-1.png".to_owned(),
                        duration_ms: Some(4_200),
                        decision: TakeDecision::Adopted,
                        annotations: Vec::new(),
                    },
                    LightboxTake {
                        take_id: "take_2".to_owned(),
                        label: "Take 2 · 灯笼侧光".to_owned(),
                        media_path: "media/imports/take-2.png".to_owned(),
                        duration_ms: Some(3_800),
                        decision: TakeDecision::Shortlisted,
                        annotations: Vec::new(),
                    },
                    LightboxTake {
                        take_id: "take_3".to_owned(),
                        label: "Take 3 · 雨幕过曝".to_owned(),
                        media_path: "media/imports/take-3.png".to_owned(),
                        duration_ms: Some(4_400),
                        decision: TakeDecision::Rejected,
                        annotations: Vec::new(),
                    },
                    LightboxTake {
                        take_id: "take_4".to_owned(),
                        label: "Take 4 · 袖口特写".to_owned(),
                        media_path: "media/imports/take-4.png".to_owned(),
                        duration_ms: Some(3_200),
                        decision: TakeDecision::Pending,
                        annotations: Vec::new(),
                    },
                ];
                self.creative_studio.update(cx, |panel, cx| {
                    panel.state_mut().open_lightbox("shot", takes);
                    panel.state_mut().pin_to_fix_zone = (1, 1);
                    panel.state_mut().continuity_by_take.insert(
                        "take_1".to_owned(),
                        ContinuityReport {
                            node_id: "shot".to_owned(),
                            take_id: "take_1".to_owned(),
                            passed: true,
                            unchecked: Vec::new(),
                            issues: Vec::new(),
                        },
                    );
                    cx.notify();
                });
                cx.notify();
                Ok(true)
            }
            SnapshotFixture::CreativeStudioMatrixShoot => {
                let ledger = ProjectBudgetLedger {
                    policy: BudgetPolicy {
                        per_run_soft_cap_cents: Some(5_000),
                        project_soft_cap_cents: Some(1_200),
                        warn_threshold_percent: 80,
                    },
                    ..ProjectBudgetLedger::default()
                };
                let spec = MatrixShootSpec {
                    target_node: "shot".to_owned(),
                    base_prompt: "@{linxiao} 站在客栈门口，雨夜，青色布衣".to_owned(),
                    default_cost_cents: 300,
                    axes: vec![
                        MatrixAxis::Model {
                            label: "Model".to_owned(),
                            candidates: vec![
                                MatrixModelOption {
                                    provider: "studio".to_owned(),
                                    model: "image-preview".to_owned(),
                                    estimated_cost_cents: 300,
                                },
                                MatrixModelOption {
                                    provider: "snapshot-media".to_owned(),
                                    model: "snapshot-image".to_owned(),
                                    estimated_cost_cents: 300,
                                },
                            ],
                        },
                        MatrixAxis::PromptSuffix {
                            label: "Lighting".to_owned(),
                            variants: vec!["灯笼侧光".to_owned(), "冷色雨幕".to_owned()],
                        },
                    ],
                };
                self.creative_studio.update(cx, |panel, cx| {
                    panel.state_mut().budget_ledger = ledger;
                    if let Err(code) = panel.state_mut().prepare_matrix_shoot(&spec) {
                        logging::warn!(%code, "snapshot matrix shoot rejected");
                    }
                    cx.notify();
                });
                cx.notify();
                Ok(true)
            }
            SnapshotFixture::CreativeStudioAudioFirst => {
                let script = "# 客栈初遇\n- @{linxiao}: 雨还没停，先别开门。\n- @{inn}: 门轴轻响，灯影晃动。\n# 转身\n- @{linxiao}: 你听，外面有人。\n";
                let measured = BTreeMap::from([(0usize, 2_100u64), (2usize, 1_800u64)]);
                self.creative_studio.update(cx, |panel, cx| {
                    panel
                        .state_mut()
                        .run_audio_first_planner(script, &measured, 400, 1_200, 8_000);
                    panel.state_mut().scratch_audio_tracks = vec![
                        app::ScratchAudioTrack {
                            line_index: 0,
                            speaker_id: "linxiao".to_owned(),
                            relative_path: "media/scratch/line-1.wav".to_owned(),
                            duration_ms: 2_100,
                            is_placeholder: false,
                        },
                        app::ScratchAudioTrack {
                            line_index: 2,
                            speaker_id: "linxiao".to_owned(),
                            relative_path: "media/scratch/line-3.wav".to_owned(),
                            duration_ms: 1_800,
                            is_placeholder: false,
                        },
                    ];
                    cx.notify();
                });
                cx.notify();
                Ok(true)
            }
            SnapshotFixture::CreativeStudioContactSheet => {
                let snapshot = self.snapshot_semantic_source(cx)?;
                let entity_id = parse_snapshot_symbol("linxiao")?;
                let adopted = BTreeMap::from([
                    ("shot".to_owned(), "media/imports/take-1.png".to_owned()),
                    ("shot01".to_owned(), "media/imports/take-2.png".to_owned()),
                ]);
                self.creative_studio.update(cx, |panel, cx| {
                    panel
                        .state_mut()
                        .open_contact_sheet(snapshot.core(), &entity_id, &adopted);
                    cx.notify();
                });
                cx.notify();
                Ok(true)
            }
            SnapshotFixture::CreativeStudioStaleness => {
                let snapshot = self.snapshot_semantic_source(cx)?;
                let adopted_digests = BTreeMap::from([(
                    app::NodeKey::global(app::SymbolId::parse("shot").expect("shot")),
                    AdoptedDigestRecord {
                        prompt_digest: Some("snapshot-previous-prompt-digest".to_owned()),
                        params_digest: Some("snapshot-previous-params-digest".to_owned()),
                        upstream_revisions: BTreeMap::from([(
                            "linxiao".to_owned(),
                            "snapshot-rev-001".to_owned(),
                        )]),
                        media_digests: BTreeMap::new(),
                        consumed_references: Vec::new(),
                    },
                )]);
                self.creative_studio.update(cx, |panel, cx| {
                    panel
                        .state_mut()
                        .refresh_staleness_from_snapshot(snapshot.core(), &adopted_digests);
                    panel.state_mut().active_drawer = CreativeStudioDrawer::StalenessInspector;
                    cx.notify();
                });
                cx.notify();
                Ok(true)
            }
            SnapshotFixture::CreativeStudioRecipes => {
                let zh = rust_i18n::locale().starts_with("zh");
                let dialogue_recipe = SubgraphRecipe {
                    id: "dialogue_shot_pair".to_owned(),
                    name: if zh {
                        "双人对话正反打".to_owned()
                    } else {
                        "Shot / Reverse-Shot Dialogue".to_owned()
                    },
                    description: if zh {
                        "快速创建过肩镜头与反打特写节点组，自动继承角色和场景引用。".to_owned()
                    } else {
                        "Create paired over-the-shoulder and close-up nodes with shared character and location refs.".to_owned()
                    },
                    params: vec![
                        RecipeParamSpec {
                            key: "lead".to_owned(),
                            label: if zh {
                                "主角实体".to_owned()
                            } else {
                                "Lead Entity".to_owned()
                            },
                            kind: RecipeParamKind::EntityRef,
                            required: true,
                            default_value: Some("linxiao".to_owned()),
                            choices: Vec::new(),
                        },
                        RecipeParamSpec {
                            key: "lighting".to_owned(),
                            label: if zh {
                                "布光风格".to_owned()
                            } else {
                                "Lighting".to_owned()
                            },
                            kind: RecipeParamKind::Choice,
                            required: true,
                            default_value: Some(if zh {
                                "灯笼侧光".to_owned()
                            } else {
                                "Lantern Sidelight".to_owned()
                            }),
                            choices: if zh {
                                vec![
                                    "灯笼侧光".to_owned(),
                                    "冷色雨幕".to_owned(),
                                    "室内暖光".to_owned(),
                                ]
                            } else {
                                vec![
                                    "Lantern Sidelight".to_owned(),
                                    "Cool Rain".to_owned(),
                                    "Warm Interior".to_owned(),
                                ]
                            },
                        },
                    ],
                    nodes: vec![
                        RecipeNodeTemplate {
                            slot_id: "shot_a".to_owned(),
                            display_name: if zh {
                                "A 机过肩中景".to_owned()
                            } else {
                                "Camera A · OTS Medium".to_owned()
                            },
                            kind: "image-gen".to_owned(),
                            provider: Some("studio".to_owned()),
                            model: Some("image-preview".to_owned()),
                            prompt_template:
                                "@{{{lead}}} in {{lighting}}, medium over-the-shoulder shot"
                                    .to_owned(),
                            params: BTreeMap::new(),
                            offset_x: 0.0,
                            offset_y: 0.0,
                        },
                        RecipeNodeTemplate {
                            slot_id: "shot_b".to_owned(),
                            display_name: if zh {
                                "B 机反打特写".to_owned()
                            } else {
                                "Camera B · Reverse Close-up".to_owned()
                            },
                            kind: "image-gen".to_owned(),
                            provider: Some("studio".to_owned()),
                            model: Some("image-preview".to_owned()),
                            prompt_template: "@{{{lead}}} close-up reaction, {{lighting}}"
                                .to_owned(),
                            params: BTreeMap::new(),
                            offset_x: 320.0,
                            offset_y: 0.0,
                        },
                    ],
                    edges: vec![RecipeEdgeTemplate {
                        from_slot: "shot_a".to_owned(),
                        from_selector: None,
                        to_slot: "shot_b".to_owned(),
                        role: "style-reference".to_owned(),
                    }],
                };
                let establish_recipe = SubgraphRecipe {
                    id: "rainy_establishing".to_owned(),
                    name: if zh {
                        "雨夜建置三连镜".to_owned()
                    } else {
                        "Rainy Establishing Trio".to_owned()
                    },
                    description: if zh {
                        "生成全景环境、人物入画与细节特写三个串联镜头。".to_owned()
                    } else {
                        "Generate wide establishing, character entrance, and detail insert shots in sequence.".to_owned()
                    },
                    params: Vec::new(),
                    nodes: vec![RecipeNodeTemplate {
                        slot_id: "wide".to_owned(),
                        display_name: if zh {
                            "环境大全景".to_owned()
                        } else {
                            "Wide Establishing".to_owned()
                        },
                        kind: "image-gen".to_owned(),
                        provider: Some("studio".to_owned()),
                        model: Some("image-preview".to_owned()),
                        prompt_template: "@{inn} rainy exterior wide shot".to_owned(),
                        params: BTreeMap::new(),
                        offset_x: 0.0,
                        offset_y: 0.0,
                    }],
                    edges: Vec::new(),
                };
                self.creative_studio.update(cx, |panel, cx| {
                    panel.state_mut().subgraph_recipes =
                        vec![dialogue_recipe.clone(), establish_recipe];
                    panel.configure_recipe(&dialogue_recipe.id, window, cx);
                    panel.state_mut().active_drawer = CreativeStudioDrawer::RecipeLibrary;
                    cx.notify();
                });
                cx.notify();
                Ok(true)
            }
            SnapshotFixture::CreativeStudioScriptSync => {
                let zh = rust_i18n::locale().starts_with("zh");
                let (first_heading, second_heading) = if zh {
                    ("第一幕 · 雨夜推门", "第二幕 · 门轴轻响")
                } else {
                    ("Act 1 · Rainy Doorway", "Act 2 · Door Creaks Open")
                };
                let first_heading = format!("# {first_heading}");
                let second_heading = format!("# {second_heading}");
                let script = format!(
                    "{first_heading}\ncontent\n\n{second_heading}\ncontent\n"
                );
                let second_start = script.find(&second_heading).expect("second heading");
                let node_key = |id: &str| {
                    NodeKey::global(SymbolId::parse(id).expect("fixture node id"))
                };
                let index = ScriptCanvasLinkIndex::from_anchors(vec![
                    DocumentShotAnchor {
                        doc_path: "docs/script.md".to_owned(),
                        heading: first_heading.trim_start_matches("# ").to_owned(),
                        byte_range: 0..second_start,
                        linked_nodes: vec![node_key("shot")],
                    },
                    DocumentShotAnchor {
                        doc_path: "docs/script.md".to_owned(),
                        heading: second_heading.trim_start_matches("# ").to_owned(),
                        byte_range: second_start..script.len(),
                        linked_nodes: vec![node_key("shot01")],
                    },
                ]);
                self.creative_studio.update(cx, |panel, cx| {
                    panel.state_mut().script_canvas_index = index;
                    panel
                        .state_mut()
                        .sync_from_script_cursor("docs/script.md", 16);
                    panel.state_mut().active_drawer = CreativeStudioDrawer::ScriptCanvasSync;
                    cx.notify();
                });
                cx.notify();
                Ok(true)
            }
        }
    }

    pub fn snapshot_fixture_ready(&self, fixture: SnapshotFixture, cx: &App) -> bool {
        match fixture {
            SnapshotFixture::AssistantPanel
            | SnapshotFixture::AssistantThinkingTools
            | SnapshotFixture::AssistantApprovalQuestion => {
                self.agent.read(cx).snapshot_conversation_ready(cx)
            }
            SnapshotFixture::AssistantHistory => self.agent.read(cx).snapshot_history_ready(),
            SnapshotFixture::TemplatesPreview => self.template_preview.read(cx).snapshot_ready(),
            SnapshotFixture::WorkspaceSplitView => {
                self.mode == CenterMode::Split
                    && self
                        .active_document()
                        .is_some_and(|document| document.read(cx).is_loaded())
            }
            SnapshotFixture::WorkspaceSearch => {
                self.show_search && self.search.read(cx).snapshot_search_ready()
            }
            SnapshotFixture::WorkspaceLeftAssets | SnapshotFixture::SkillsTab => true,
            SnapshotFixture::DocumentSourceMode | SnapshotFixture::DocumentPreviewMode => self
                .active_document()
                .is_some_and(|document| document.read(cx).is_loaded()),
            SnapshotFixture::CreativeStudioRoughCut
            | SnapshotFixture::CreativeStudioLightbox
            | SnapshotFixture::CreativeStudioMatrixShoot
            | SnapshotFixture::CreativeStudioAudioFirst
            | SnapshotFixture::CreativeStudioContactSheet
            | SnapshotFixture::CreativeStudioStaleness
            | SnapshotFixture::CreativeStudioRecipes
            | SnapshotFixture::CreativeStudioScriptSync => {
                self.creative_studio.read(cx).is_drawer_open()
            }
        }
    }

    fn snapshot_semantic_source(&self, cx: &App) -> Result<Arc<app::SemanticSnapshot>, String> {
        self.app_state
            .read(cx)
            .semantic_snapshot()
            .cloned()
            .ok_or_else(|| "semantic snapshot is unavailable".to_owned())
    }

    pub fn jump_to_reference(
        &mut self,
        source: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), app::Diagnostic> {
        let scope = self
            .canvas_path
            .as_ref()
            .and_then(|path| crate::state::app_state::canvas_scope_for_path(path))
            .unwrap_or(app::SymbolScope::Global);
        self.jump_to_reference_in_scope(source, &scope, window, cx)
    }

    pub fn jump_to_reference_in_scope(
        &mut self,
        source: &str,
        scope: &app::SymbolScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), app::Diagnostic> {
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return Ok(());
        };
        let resolved = snapshot.resolve_reference_in_scope(scope, source)?;
        match resolved.category() {
            app::SymbolCategory::Entity | app::SymbolCategory::Variant => {
                self.open_inspector(resolved.address(), window, cx);
                let library_address = resolved
                    .source_symbol()
                    .map(app::SymbolId::as_str)
                    .unwrap_or_else(|| resolved.address());
                self.left.update(cx, |left, cx| left.show_library(cx));
                self.library.update(cx, |library, cx| {
                    library.reveal(library_address, window, cx)
                });
            }
            app::SymbolCategory::Document | app::SymbolCategory::Section => {
                self.reveal_definition(&resolved, window, cx);
            }
            app::SymbolCategory::GenerationNode | app::SymbolCategory::TimeMarker => {
                let canvas_matches = match resolved.scope() {
                    app::SymbolScope::Canvas(canvas) => self
                        .canvas_path
                        .as_ref()
                        .and_then(|path| crate::state::app_state::canvas_scope_for_path(path))
                        .as_ref()
                        == Some(&app::SymbolScope::Canvas(canvas.clone())),
                    app::SymbolScope::Scratch(_) | app::SymbolScope::Global => true,
                    _ => true,
                };
                let revealed = if canvas_matches
                    && matches!(self.mode, CenterMode::Canvas | CenterMode::Split)
                    && let Some(symbol) = resolved.source_symbol()
                    && let Some(canvas) = self.semantic_canvas.clone()
                {
                    canvas.update(cx, |panel, cx| panel.reveal_symbol(symbol, window, cx))
                } else {
                    false
                };
                if !revealed {
                    if !canvas_matches
                        && let app::SymbolScope::Canvas(canvas) = resolved.scope()
                        && let Ok(canvas_path) = app::WorkspacePath::parse(&format!(
                            "canvases/{}/canvas.json",
                            canvas.as_str()
                        ))
                    {
                        self.open_target(WorkspaceTabTarget::Canvas(canvas_path), window, cx);
                    } else {
                        self.reveal_definition(&resolved, window, cx);
                    }
                }
            }
            app::SymbolCategory::Media => {
                let library_address = resolved
                    .source_symbol()
                    .map(app::SymbolId::as_str)
                    .unwrap_or_else(|| resolved.address());
                self.left.update(cx, |left, cx| left.show_library(cx));
                self.library.update(cx, |library, cx| {
                    library.reveal(library_address, window, cx)
                });
            }
            app::SymbolCategory::Project => {}
            _ => self.reveal_definition(&resolved, window, cx),
        }
        Ok(())
    }

    fn reveal_definition(
        &mut self,
        resolved: &app::ResolvedTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let definition = resolved.definition();
        let range: Range<usize> = definition.range().clone();
        let Ok(path) = app::WorkspacePath::parse(definition.path()) else {
            logging::debug!("reference definition path rejected");
            return;
        };
        self.open_target(WorkspaceTabTarget::Document(path), window, cx);
        if let Some(document) = self.active_document().cloned() {
            document.update(cx, |panel, cx| {
                panel.reveal_source_range(range, window, cx);
            });
        }
    }

    pub fn close_inspector(&mut self, cx: &mut Context<Self>) {
        if self.right_tab != WorkspaceRightTab::Inspector {
            return;
        }
        if self.is_compact() {
            self.layout.right_collapsed = true;
        } else {
            self.right_tab = WorkspaceRightTab::Assistant;
            self.layout.right_collapsed = false;
        }
        self.library_overlay = false;
        self.compact_left_overlay = false;
        self.compact_right_open = false;
        self.left_auto_collapsed = false;
        self.persist_local_state(cx);
        self.sync_creative_drawer_left_collapse(cx);
        self.reset_columns(cx);
        cx.notify();
    }

    pub fn show_inspector(&mut self, cx: &mut Context<Self>) {
        self.right_tab = WorkspaceRightTab::Inspector;
        self.layout.right_collapsed = false;
        self.history_open = false;
        self.trash_open = false;
        self.deactivate_history(cx);
        self.deactivate_trash(cx);
        self.library_overlay = false;
        self.compact_left_overlay = false;
        self.compact_right_open = false;
        if self.is_compact() {
            self.left_auto_collapsed = true;
        }
        self.persist_local_state(cx);
        self.sync_creative_drawer_left_collapse(cx);
        self.reset_columns(cx);
        cx.notify();
    }

    pub fn open_version_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.trash_open = false;
        self.library_overlay = false;
        self.compact_left_overlay = false;
        self.compact_right_open = false;
        self.history_open = true;
        self.history.update(cx, |history, cx| {
            history.set_active(true, cx);
            history.focus(window, cx);
        });
        self.trash
            .update(cx, |trash, cx| trash.set_active(false, cx));
        cx.notify();
    }

    pub fn open_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.history_open = false;
        self.library_overlay = false;
        self.compact_left_overlay = false;
        self.compact_right_open = false;
        self.trash_open = true;
        self.trash.update(cx, |trash, cx| {
            trash.set_active(true, cx);
            trash.focus(window, cx);
        });
        self.history
            .update(cx, |history, cx| history.set_active(false, cx));
        cx.notify();
    }

    pub fn version_history_open(&self) -> bool {
        self.history_open
    }

    pub fn trash_open(&self) -> bool {
        self.trash_open
    }

    pub fn project_history_panel(&self) -> &Entity<ProjectHistoryPanel> {
        &self.history
    }

    pub fn project_trash_panel(&self) -> &Entity<ProjectTrashPanel> {
        &self.trash
    }

    fn deactivate_history(&self, cx: &mut Context<Self>) {
        self.history
            .update(cx, |history, cx| history.set_active(false, cx));
    }

    fn deactivate_trash(&self, cx: &mut Context<Self>) {
        self.trash
            .update(cx, |trash, cx| trash.set_active(false, cx));
    }

    fn panel_geometry(&self, cx: &App) -> WorkspacePanelGeometry {
        let theme = cx.global::<AppTheme>();
        let available = self.viewport_width - theme.style.space.panel_inset * 2.;
        let compact = self.is_compact();
        let drawer_open = self.creative_studio.read(cx).is_drawer_open();
        let canvas_overlay = canvas_overlay_active(self.mode, compact, self.show_search);
        let studio_forces_collapse = drawer_open && self.studio_drawer_left_collapse_needed(cx);
        let show_left = if compact {
            !self.compact_right_open
                && !self.library_overlay
                && !self.left_auto_collapsed
                && self.compact_left_visible
                && !self.compact_left_overlay
                && !studio_forces_collapse
        } else {
            workspace_left_open(self.layout.left_collapsed, self.left_auto_collapsed)
                && !studio_forces_collapse
        };
        let show_right = if compact {
            self.compact_right_open
                || (self.right_tab == WorkspaceRightTab::Inspector && !self.layout.right_collapsed)
        } else {
            !self.layout.right_collapsed
        };
        let right_width = if compact && self.right_tab != WorkspaceRightTab::Inspector {
            RIGHT_WIDTH_MIN
        } else {
            self.right_width()
        };
        let left = if show_left { self.left_width(cx) } else { 0. };
        let right = if show_right { right_width } else { 0. };
        let (drawer_left, drawer_right, drawer_right_panel) = if canvas_overlay {
            let inspector = self.inspector_active(cx);
            let (left_min, left_max) = if self.left_tab_key(cx) == "library" {
                (LIBRARY_WIDTH_MIN, LIBRARY_WIDTH_MAX)
            } else {
                (LEFT_WIDTH_MIN, LEFT_WIDTH_MAX)
            };
            let panels = [
                PanelFit {
                    width: self.left_width(cx),
                    min: left_min,
                    max: left_max,
                    priority: if inspector { 0 } else { 1 },
                    collapsed: !show_left,
                },
                PanelFit {
                    width: right_width,
                    min: RIGHT_WIDTH_MIN,
                    max: RIGHT_WIDTH_MAX,
                    priority: if inspector { 1 } else { 0 },
                    collapsed: !show_right,
                },
            ];
            let widths = fit_panels(f32::from(available), CENTER_WIDTH_MIN, &panels);
            let fitted_left = widths.first().copied().flatten().unwrap_or(0.);
            let fitted_right = widths.get(1).copied().flatten();
            (fitted_left, fitted_right.unwrap_or(0.), fitted_right.map(px))
        } else {
            (left, right, show_right.then_some(px(right_width)))
        };
        let drawer_width = creative_studio_drawer_width(
            theme.style.layout.creative_studio_width,
            available,
            px(drawer_left),
            px(drawer_right),
        );
        let drawer_inset = creative_drawer_inset(drawer_open, drawer_width, drawer_right_panel);
        let canvas_left_inset = if canvas_overlay {
            px(drawer_left)
        } else {
            px(0.)
        };
        let canvas_right_inset = if canvas_overlay {
            px(drawer_right) + drawer_inset
        } else {
            px(0.)
        };
        WorkspacePanelGeometry {
            available,
            drawer_open,
            show_left,
            show_right,
            right_width,
            left,
            right,
            drawer_width,
            drawer_inset,
            canvas_overlay,
            canvas_left_inset,
            canvas_right_inset,
        }
    }

    fn sync_canvas_insets(&mut self, cx: &mut Context<Self>) {
        let overlay = canvas_overlay_active(self.mode, self.is_compact(), self.show_search);
        if self.canvas_overlay != overlay {
            self.canvas_overlay = overlay;
            self.columns_state.update(cx, |state, _| state.clear());
            cx.notify();
        }
        let Some(canvas) = self.semantic_canvas.clone() else {
            return;
        };
        let geometry = self.panel_geometry(cx);
        canvas.update(cx, |canvas, cx| {
            canvas.set_canvas_insets(
                geometry.canvas_left_inset,
                geometry.canvas_right_inset,
                cx,
            );
        });
    }

    fn needs_left_collapse(&self, cx: &App) -> bool {
        if self.layout.left_collapsed {
            return false;
        }
        let available = self.viewport_width - cx.global::<AppTheme>().style.space.panel_inset * 2.;
        px(self.left_width(cx)) + px(self.right_width()) + px(CENTER_WIDTH_MIN) > available
    }

    fn left_tab_changed(&mut self, _key: &str, cx: &mut Context<Self>) {
        self.persist_local_state(cx);
        self.sync_creative_drawer_left_collapse(cx);
        self.reset_columns(cx);
        cx.notify();
    }

    pub fn canvas_viewport(&self, canvas: &str, cx: &App) -> Option<app::Viewport> {
        self.app_state
            .read(cx)
            .local_project_state()?
            .viewport(canvas)
    }

    pub fn last_canvas(&self) -> Option<&str> {
        self.local_state.as_ref()?.last_canvas()
    }

    pub fn set_canvas_viewport(
        &mut self,
        canvas: &str,
        viewport: app::Viewport,
        cx: &mut Context<Self>,
    ) {
        let Some(mut state) = self.local_project_state(cx) else {
            return;
        };
        state.set_viewport(canvas, viewport);
        self.local_state = Some(state);
        let canvas = canvas.to_owned();
        self.save_local_state(move |local| local.set_viewport(&canvas, viewport), cx);
    }

    pub fn set_last_canvas(&mut self, canvas: Option<&str>, cx: &mut Context<Self>) {
        let Some(mut state) = self.local_project_state(cx) else {
            return;
        };
        state.set_last_canvas(canvas);
        self.local_state = Some(state);
        let canvas = canvas.map(str::to_owned);
        self.save_local_state(move |local| local.set_last_canvas(canvas.as_deref()), cx);
    }

    fn remember_last_canvas(&mut self, canvas: Option<&str>, cx: &mut Context<Self>) {
        let Some(mut state) = self.local_project_state(cx) else {
            return;
        };
        state.set_last_canvas(canvas);
        self.local_state = Some(state);
    }

    fn save_local_state(
        &mut self,
        update: impl FnOnce(&mut app::ProjectLocalState) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.pending_local_state.push(Box::new(update));
        self.start_local_state_save(cx);
    }

    fn start_local_state_save(&mut self, cx: &mut Context<Self>) {
        if self.local_state_saving || self.pending_local_state.is_empty() {
            return;
        }
        let Some(epoch) = self.app_state.read(cx).handle().project_epoch().ok() else {
            return;
        };
        let pending = std::mem::take(&mut self.pending_local_state);
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.local_state_generation;
        self.local_state_saving = true;
        cx.spawn(async move |this, cx| {
            if let Err(error) = handle
                .update_local_project_state_at(epoch, move |state| {
                    for update in pending {
                        update(state);
                    }
                    Ok(())
                })
                .await
                && error.code().as_str() != "project_model.stale_plan"
            {
                logging::warn!(
                    error.code = %error.code(),
                    "local project state save failed"
                );
            }
            if let Err(error) = this.update(cx, |workspace, cx| {
                if workspace.local_state_generation != generation {
                    return;
                }
                workspace.local_state_saving = false;
                workspace.start_local_state_save(cx);
            }) {
                logging::warn!(reason = ?error, "local project state save completion failed");
            }
        })
        .detach();
    }

    fn is_compact(&self) -> bool {
        WindowClass::from_width(self.viewport_width) == WindowClass::Compact
    }

    fn reset_compact_panels(&mut self) {
        self.compact_left_visible = true;
        self.compact_left_overlay = false;
        self.compact_right_open = false;
    }

    pub fn cycle_region(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let compact = self.is_compact();
        let show_left = !compact && !self.layout.left_collapsed;
        let show_right = !compact && !self.layout.right_collapsed;
        let region = self.region.adjacent(forward, show_left, show_right);
        self.focus_region(region, window, cx);
    }

    fn focus_region(
        &mut self,
        region: WorkspaceRegion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.region = region;
        match region {
            WorkspaceRegion::LeftPanel => self.left_focus.focus(window, cx),
            WorkspaceRegion::Main => self.main_focus.focus(window, cx),
            WorkspaceRegion::RightPanel => self.right_focus.focus(window, cx),
            WorkspaceRegion::StatusBar => self.status_focus.focus(window, cx),
        }
        cx.notify();
    }

    fn dismiss_side_panel(&mut self, side: Side, cx: &mut Context<Self>) {
        let open = match side {
            Side::Left => self.compact_left_overlay,
            Side::Right => self.compact_right_open,
        };
        if !open {
            return;
        }
        match side {
            Side::Left => self.compact_left_overlay = false,
            Side::Right => self.compact_right_open = false,
        }
        self.reset_columns(cx);
    }

    pub(crate) fn open_project_file(
        &mut self,
        path: app::WorkspacePath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_search = false;
        self.sync_creative_drawer_left_collapse(cx);
        if is_canvas_path(path.as_str()) {
            self.open_target(WorkspaceTabTarget::Canvas(path), window, cx);
            return;
        }
        let kind = crate::workspace::creative_studio::media_asset_type(path.as_str());
        match kind {
            app::AssetType::Image | app::AssetType::Video | app::AssetType::Audio => {
                let item = MediaItem::new(
                    ElementId::Name(format!("project-file-{}", path.as_str()).into()),
                    leaf_name(path.as_str()).unwrap_or(path.as_str()).to_owned(),
                    kind,
                    MediaSource::ProjectFile(path),
                );
                let handle = self.app_state.read(cx).handle().clone();
                let result = open_image_viewer(handle, vec![item], 0, None, window, cx);
                if result != ViewerOpenResult::Opened {
                    Toast::error(t!("tasks.error.viewer_unavailable").into_owned())
                        .push(window, cx);
                }
            }
            _ if app::is_binary_extension(&path) => self.left.update(cx, |sidebar, cx| {
                sidebar.reveal_entry(path.as_str(), cx);
            }),
            _ => self.open_target(WorkspaceTabTarget::Document(path), window, cx),
        }
    }

    pub fn open_target(
        &mut self,
        target: WorkspaceTabTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_search = false;
        self.tabs.open_pinned(target.clone());
        self.sync_file_tree_tab(cx);
        match &target {
            WorkspaceTabTarget::Canvas(path) => {
                self.mode = CenterMode::Canvas;
                self.open_canvas(path.clone(), cx);
            }
            WorkspaceTabTarget::Document(path) => {
                self.mode = CenterMode::Document;
                self.open_document(path.clone(), window, cx);
            }
        }
        self.sync_creative_drawer_left_collapse(cx);
        cx.notify();
        self.arm_save_badge_settle(cx);
    }

    fn rekey_paths(
        &mut self,
        from: String,
        to: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tabs.rekey_paths(&from, &to);
        if self
            .canvas_path
            .as_ref()
            .is_some_and(|path| path_matches(path.as_str(), &from))
        {
            self.semantic_canvas = None;
            self.sync_inspector_run_bar(cx);
            self.sync_inspector_canvas(cx);
            self.canvas_subscription = None;
            self.canvas_observation = None;
            self.canvas_media_observation = None;
            self.canvas_path = None;
            self.canvas_load_generation = self.canvas_load_generation.wrapping_add(1);
        }
        if self
            .loading_canvas
            .as_ref()
            .is_some_and(|path| path_matches(path.as_str(), &from))
        {
            self.loading_canvas = None;
            self.canvas_load_generation = self.canvas_load_generation.wrapping_add(1);
        }
        if let Some((path, node)) = self.pending_canvas_focus.take() {
            self.pending_canvas_focus = Some((rekey_path(&path, &from, &to), node));
        }
        let affected_documents: Vec<app::WorkspacePath> = self
            .document_cache
            .keys()
            .filter(|cached_path| path_matches(cached_path.as_str(), &from))
            .cloned()
            .collect();
        for cached_path in affected_documents {
            self.document_cache.remove(&cached_path);
            self.document_subscriptions.remove(&cached_path);
            self.document_lru.retain(|entry| entry != &cached_path);
            if self.active_document_path.as_ref() == Some(&cached_path) {
                self.active_document_path = None;
            }
        }
        self.sync_file_tree_tab(cx);
        self.show_active_target(window, cx);
        self.arm_save_badge_settle(cx);
    }

    pub fn snapshot_open_reference_picker(
        &mut self,
        source: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.active_document().cloned() else {
            return;
        };
        document.update(cx, |document, cx| {
            document.snapshot_open_reference_picker(source, window, cx);
        });
    }

    pub(crate) fn snapshot_open_file_dialog(
        &mut self,
        overlay: SnapshotOverlay,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        match overlay {
            SnapshotOverlay::WorkspaceFileRename => {
                self.left
                    .update(cx, |left, cx| left.start_rename(path, window, cx));
                Ok(())
            }
            SnapshotOverlay::WorkspaceFileDeleteConfirm => {
                self.left
                    .update(cx, |left, cx| left.confirm_delete(path, false, window, cx));
                Ok(())
            }
            SnapshotOverlay::NewProject
            | SnapshotOverlay::CommandPalette
            | SnapshotOverlay::QuickOpen
            | SnapshotOverlay::CanvasContextMenu
            | SnapshotOverlay::CanvasNodeContextMenu
            | SnapshotOverlay::CanvasAddNodeMenu
            | SnapshotOverlay::HoverPrimaryButton
            | SnapshotOverlay::SettingsAddConnector
            | SnapshotOverlay::SettingsTextProviderEditor
            | SnapshotOverlay::SettingsTextModelEditor
            | SnapshotOverlay::SettingsMediaConfigure
            | SnapshotOverlay::SettingsMediaCostReminder
            | SnapshotOverlay::SettingsLogsExport
            | SnapshotOverlay::WorkspaceFileTreeContextMenu
            | SnapshotOverlay::WorkspaceTabContextMenu
            | SnapshotOverlay::ProjectsRename
            | SnapshotOverlay::ProjectsDelete
            | SnapshotOverlay::LegacyMigration
            | SnapshotOverlay::LegacyMigrationResult
            | SnapshotOverlay::MediaViewer
            | SnapshotOverlay::MediaViewerCompare
            | SnapshotOverlay::TaskCenter
            | SnapshotOverlay::WorkspaceVersionHistory
            | SnapshotOverlay::WorkspaceTrash
            | SnapshotOverlay::PluginPermission
            | SnapshotOverlay::PluginUninstall
            | SnapshotOverlay::PluginDeleteData
            | SnapshotOverlay::PluginActionPermission
            | SnapshotOverlay::CanvasPluginNodeMenu => Err(format!(
                "{} is not a workspace file overlay",
                overlay.slug()
            )),
        }
    }

    fn open_template_preview(&mut self, id: String, cx: &mut Context<Self>) {
        self.template_preview_open = true;
        self.left.update(cx, |left, cx| {
            left.set_previewed_template(Some(id.clone()), cx);
        });
        self.template_preview
            .update(cx, |panel, cx| panel.open(id, cx));
        cx.notify();
    }

    fn refresh_templates(&mut self, cx: &mut Context<Self>) {
        self.left.update(cx, |left, cx| left.load_templates(cx));
        self.agent
            .update(cx, |agent, cx| agent.refresh_templates(cx));
    }

    fn ensure_assistant_visible(&mut self, cx: &mut Context<Self>) {
        let needs_tab = self.right_tab != WorkspaceRightTab::Assistant;
        let needs_compact =
            self.is_compact() && (!self.compact_right_open || self.compact_left_overlay);
        if !needs_tab && !needs_compact {
            return;
        }
        self.right_tab = WorkspaceRightTab::Assistant;
        if self.is_compact() {
            self.compact_right_open = true;
            self.compact_left_overlay = false;
        }
        self.persist_local_state(cx);
        self.reset_columns(cx);
    }

    fn attach_template_to_chat(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_assistant_visible(cx);
        self.agent.update(cx, |agent, cx| {
            agent.attach_template(id, window, cx);
        });
        cx.notify();
    }

    fn edit_template_external(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle.open_template_in_editor(&id).await;
            if let Err(error) = cx.update(|window, cx| match result {
                Ok(entry) => {
                    Toast::success(
                        t!(
                            "file_tree.template.toast.opened_editor",
                            location = entry.location()
                        )
                        .into_owned(),
                    )
                    .push(window, cx);
                    if let Some(workspace) = this.upgrade() {
                        workspace.update(cx, |workspace, cx| {
                            workspace.refresh_templates(cx);
                            if workspace.template_preview_open {
                                workspace
                                    .template_preview
                                    .update(cx, |panel, cx| panel.reload(cx));
                            }
                        });
                    }
                }
                Err(error) => {
                    ErrorCenter::report("templates.edit", error, cx);
                }
            }) {
                logging::warn!(reason = ?error, "template external edit result dropped");
            }
        })
        .detach();
    }

    fn locate_mention(
        &mut self,
        mention: app::AgentMention,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let app::MentionSource::Template { id, .. } = &mention.source {
            self.open_template_preview(id.clone(), cx);
            return;
        }
        match mention_target(&mention.source) {
            Some(MentionTarget::Canvas(path, node)) => {
                self.locate_canvas_node(path, node, window, cx)
            }
            Some(MentionTarget::Asset(path)) => self.locate_asset(path, window, cx),
            None => {}
        }
    }

    fn locate_canvas_node(
        &mut self,
        path: app::WorkspacePath,
        node: app::NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.canvas_path.as_ref() == Some(&path) && self.mode == CenterMode::Canvas;
        if current {
            if let Some(canvas) = &self.semantic_canvas {
                canvas.update(cx, |panel, cx| panel.focus_node(&node, window, cx));
            }
            return;
        }
        self.pending_canvas_focus = Some((path.clone(), node));
        self.open_target(WorkspaceTabTarget::Canvas(path), window, cx);
    }

    fn locate_asset(&mut self, path: app::AssetPath, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let workspace_path = match app::WorkspacePath::parse(path.as_str()) {
            Ok(path) => path,
            Err(error) => {
                ErrorCenter::report("assets.locate", error.into(), cx);
                return;
            }
        };
        cx.spawn_in(window, async move |_this, cx| {
            let source = match handle.project_file_source(&workspace_path).await {
                Ok(source) => source,
                Err(error) => {
                    if let Err(report) = cx.update(|_, cx| {
                        ErrorCenter::report("assets.locate", error, cx);
                    }) {
                        logging::warn!(reason = ?report, "asset locate error window unavailable");
                    }
                    return;
                }
            };
            if source.mime_type().starts_with("image/") {
                let label = path
                    .as_str()
                    .rsplit('/')
                    .next()
                    .unwrap_or(path.as_str())
                    .to_owned();
                let item = MediaItem::new(
                    ElementId::Name(format!("agent-asset-{}", path.as_str()).into()),
                    label,
                    app::AssetType::Image,
                    MediaSource::ProjectFile(workspace_path.clone()),
                );
                let result = cx.update(|window, cx| {
                    open_image_viewer(handle.clone(), vec![item], 0, None, window, cx)
                });
                match result {
                    Ok(ViewerOpenResult::Opened) => {}
                    Ok(ViewerOpenResult::Empty | ViewerOpenResult::OverlayActive) => {}
                    Ok(ViewerOpenResult::HostUnavailable) => {
                        logging::warn!("asset mention viewer host unavailable");
                    }
                    Err(error) => {
                        logging::warn!(reason = ?error, "asset mention viewer update failed");
                    }
                }
                return;
            }
            if let Err(error) = handle
                .reveal_storage_path(source.absolute_path().to_path_buf())
                .await
                && let Err(report) = cx.update(|_, cx| {
                    ErrorCenter::report("assets.locate", error, cx);
                })
            {
                logging::warn!(reason = ?report, "asset locate error window unavailable");
            }
        })
        .detach();
    }

    fn open_canvas(&mut self, path: app::WorkspacePath, cx: &mut Context<Self>) {
        if self.canvas_path.as_ref() == Some(&path)
            && let Some(canvas) = &self.semantic_canvas
        {
            if let Some((pending_path, node)) = self.pending_canvas_focus.take() {
                if pending_path == path {
                    canvas.update(cx, |panel, cx| panel.focus_node_on_layout(&node, cx));
                } else {
                    self.pending_canvas_focus = Some((pending_path, node));
                }
            }
            return;
        }
        if self.loading_canvas.as_ref() == Some(&path) {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let project_key = self.project_key(cx);
        let generation = self.canvas_load_generation.wrapping_add(1);
        self.canvas_load_generation = generation;
        self.loading_canvas = Some(path.clone());
        cx.spawn(async move |this, cx| {
            let result = handle.open_semantic_canvas(&path).await;
            let Some(this) = this.upgrade() else {
                return;
            };
            this.update(cx, |workspace, cx| {
                if workspace.project_key(cx) != project_key
                    || workspace.canvas_load_generation != generation
                {
                    return;
                }
                workspace.loading_canvas = None;
                match result {
                    Ok(view) => workspace.install_canvas_view(path.clone(), view, true, cx),
                    Err(error) => {
                        workspace
                            .tabs
                            .close(&WorkspaceTabTarget::Canvas(path.clone()));
                        workspace.sync_file_tree_tab(cx);
                        ErrorCenter::report("canvas.semantic.load", error, cx);
                    }
                }
            });
        })
        .detach();
    }

    fn open_document(
        &mut self,
        path: app::WorkspacePath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_document_path.as_ref() == Some(&path)
            && self.document_cache.contains_key(&path)
        {
            return;
        }
        if self.document_cache.contains_key(&path) {
            self.active_document_path = Some(path.clone());
            self.touch_document_lru(&path);
            self.sync_creative_script_cursor(cx);
            cx.notify();
            return;
        }
        let app_state = self.app_state.clone();
        let prefs = self.prefs.clone();
        let document = cx.new(|cx| DocumentPanel::open(path.clone(), app_state, prefs, window, cx));
        let dirty_subscription =
            cx.subscribe(&document, |this, _, _: &DocumentDirtyChanged, cx| {
                this.arm_save_badge_settle(cx);
                cx.notify();
            });
        let reference_subscription = cx.subscribe_in(
            &document,
            window,
            |this, _, event: &DocumentReferenceJump, window, cx| {
                if let Err(diagnostic) = this.jump_to_reference(event.source(), window, cx) {
                    logging::debug!(
                        code = %diagnostic.code().as_str(),
                        "reference jump skipped by the project index"
                    );
                }
            },
        );
        self.document_cache.insert(path.clone(), document);
        self.document_subscriptions
            .insert(path.clone(), [dirty_subscription, reference_subscription]);
        self.active_document_path = Some(path.clone());
        self.touch_document_lru(&path);
        self.evict_document_cache_if_needed(cx);
        self.sync_creative_script_cursor(cx);
        cx.notify();
    }

    pub fn set_mode(&mut self, mode: CenterMode, cx: &mut Context<Self>) {
        self.show_search = false;
        match mode {
            CenterMode::Canvas => {
                if let Some(path) = self.canvas_path.clone() {
                    self.tabs.open_pinned(WorkspaceTabTarget::Canvas(path));
                    self.sync_file_tree_tab(cx);
                }
            }
            CenterMode::Document | CenterMode::Split => {
                if let Some(path) = self.active_document_path.clone()
                    && self.document_cache.contains_key(&path)
                {
                    self.tabs.open_pinned(WorkspaceTabTarget::Document(path));
                    self.sync_file_tree_tab(cx);
                }
            }
        }
        self.mode = mode;
        self.sync_creative_drawer_left_collapse(cx);
        cx.notify();
    }

    fn show_active_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_file_tree_tab(cx);
        let Some(target) = self.tabs.active_target().cloned() else {
            self.mode = CenterMode::Canvas;
            self.sync_creative_drawer_left_collapse(cx);
            cx.notify();
            return;
        };
        match &target {
            WorkspaceTabTarget::Canvas(path) => {
                self.mode = CenterMode::Canvas;
                self.open_canvas(path.clone(), cx);
            }
            WorkspaceTabTarget::Document(path) => {
                self.mode = CenterMode::Document;
                self.open_document(path.clone(), window, cx);
            }
        }
        self.sync_creative_drawer_left_collapse(cx);
        cx.notify();
        self.arm_save_badge_settle(cx);
    }

    fn close_tab(
        &mut self,
        target: WorkspaceTabTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tabs.close(&target);
        self.cancel_unstaged_canvas_load();
        self.show_active_target(window, cx);
    }

    fn close_others(
        &mut self,
        keep: WorkspaceTabTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tabs.close_others(&keep);
        self.cancel_unstaged_canvas_load();
        self.show_active_target(window, cx);
    }

    fn close_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs.close_all();
        self.cancel_unstaged_canvas_load();
        self.show_active_target(window, cx);
    }

    fn cancel_unstaged_canvas_load(&mut self) {
        let Some(path) = self.loading_canvas.as_ref() else {
            return;
        };
        let target = WorkspaceTabTarget::Canvas(path.clone());
        if !self.tabs.tabs().iter().any(|tab| tab.target == target) {
            self.loading_canvas = None;
            self.canvas_load_generation = self.canvas_load_generation.wrapping_add(1);
        }
    }

    fn reopen_closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.reopen_closed().is_some() {
            self.show_active_target(window, cx);
        }
        cx.notify();
    }

    fn toggle_search(&mut self, cx: &mut Context<Self>) {
        self.show_search = !self.show_search;
        self.sync_creative_drawer_left_collapse(cx);
        cx.notify();
    }

    fn sync_inspector_run_bar(&mut self, cx: &mut Context<Self>) {
        let run_bar = self
            .semantic_canvas
            .as_ref()
            .map(|canvas| canvas.read(cx).run_bar().clone());
        self.inspector
            .update(cx, |inspector, cx| inspector.set_run_bar(run_bar, cx));
        self.sync_inspector_canvas_media(cx);
    }

    fn sync_inspector_canvas_media(&mut self, cx: &mut Context<Self>) {
        let media = self
            .semantic_canvas
            .as_ref()
            .map(|canvas| canvas.read(cx).canvas_media_nodes())
            .unwrap_or_default();
        self.inspector
            .update(cx, |inspector, cx| inspector.set_canvas_media(media, cx));
    }

    fn sync_inspector_canvas(&mut self, cx: &mut Context<Self>) {
        let canvas = self
            .semantic_canvas
            .as_ref()
            .and_then(|canvas| canvas.read(cx).shared_document());
        self.inspector
            .update(cx, |inspector, cx| inspector.set_current_canvas(canvas, cx));
    }

    fn run_canvas(&mut self, cx: &mut Context<Self>) {
        let Some(run_bar) = self
            .semantic_canvas
            .as_ref()
            .map(|canvas| canvas.read(cx).run_bar().clone())
        else {
            return;
        };
        run_bar.update(cx, |bar, cx| bar.plan(cx));
        cx.notify();
    }

    fn stop_run(&mut self, cx: &mut Context<Self>) {
        let Some(run_bar) = self
            .semantic_canvas
            .as_ref()
            .map(|canvas| canvas.read(cx).run_bar().clone())
        else {
            return;
        };
        run_bar.update(cx, |bar, cx| bar.cancel(cx));
        cx.notify();
    }

    fn run_active(&self, cx: &App) -> bool {
        self.semantic_canvas.as_ref().is_some_and(|canvas| {
            matches!(
                canvas.read(cx).run_bar().read(cx).phase(),
                RunBarPhase::Planning
                    | RunBarPhase::Running
                    | RunBarPhase::Gate
                    | RunBarPhase::Requote
            )
        })
    }

    fn target_modified(&self, target: &WorkspaceTabTarget, cx: &App) -> bool {
        match target {
            WorkspaceTabTarget::Canvas(_) => false,
            WorkspaceTabTarget::Document(path) => self
                .document_cache
                .get(path)
                .is_some_and(|document| document.read(cx).is_dirty()),
        }
    }

    fn save_badge(&self, cx: &App) -> Option<SaveBadge> {
        if matches!(
            self.tabs.active_target(),
            Some(WorkspaceTabTarget::Document(_))
        ) {
            let document = self.active_document()?.read(cx);
            if !document.is_loaded() {
                return None;
            }
            let highlight = !document.is_dirty()
                && saved_status_active(self.document_saved_at(cx), cx.background_executor().now());
            let (state, label) = if document.is_dirty() {
                (WorkspaceSaveState::Unsaved, t!("workspace.status.unsaved"))
            } else {
                (WorkspaceSaveState::Saved, t!("workspace.status.saved"))
            };
            let label = label.into_owned();
            return Some(SaveBadge {
                state,
                label: SharedString::from(label.clone()),
                highlight,
            });
        }
        let panel = self.semantic_canvas.as_ref()?;
        let state = if panel.read(cx).is_loading() {
            WorkspaceSaveState::Saving
        } else {
            WorkspaceSaveState::Saved
        };
        let label = match state {
            WorkspaceSaveState::Saving => t!("workspace.status.saving"),
            WorkspaceSaveState::Saved | WorkspaceSaveState::Unsaved => {
                t!("workspace.status.saved")
            }
        }
        .into_owned();
        Some(SaveBadge {
            state,
            label: SharedString::from(label.clone()),
            highlight: false,
        })
    }

    fn document_saved_at(&self, cx: &App) -> Option<Instant> {
        let document = self.active_document()?.read(cx);
        let id = document.document_id()?;
        self.app_state
            .read(cx)
            .document_save_state(&id)
            .and_then(|state| state.saved_at())
    }

    fn active_saved_at(&self, cx: &App) -> Option<Instant> {
        match self.tabs.active_target()? {
            WorkspaceTabTarget::Canvas(_) => None,
            WorkspaceTabTarget::Document(_) => self.document_saved_at(cx),
        }
    }

    fn arm_save_badge_settle(&mut self, cx: &mut Context<Self>) {
        let modified = self
            .tabs
            .active_target()
            .is_some_and(|target| self.target_modified(target, cx));
        let now = cx.background_executor().now();
        let Some(delay) = save_badge_settle_delay(modified, self.active_saved_at(cx), now) else {
            self.save_badge_settle = None;
            return;
        };
        self.save_badge_settle = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |_, cx| cx.notify());
            }
        }));
        cx.notify();
    }

    fn render_save_badge(&self, badge: &SaveBadge, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let tone = save_status_tone(badge.state, badge.highlight);
        let dot_color = tone.color(theme);
        let gap = theme.style.space.control_gap;
        let reserve = [
            SharedString::from(t!("workspace.status.saving").into_owned()),
            SharedString::from(t!("workspace.status.saved").into_owned()),
            SharedString::from(t!("workspace.status.unsaved").into_owned()),
        ];
        let caption_height = scaled(
            theme
                .style
                .typography(TypographyRole::Caption, theme.style.default_size)
                .line_height,
            cx,
        );
        let sizer = h_flex()
            .invisible()
            .items_center()
            .gap(gap)
            .child(StatusDot::new(tone))
            .child(
                v_flex()
                    .h(caption_height)
                    .justify_center()
                    .children(reserve.iter().map(|label| {
                        div().h_0().overflow_hidden().child(
                            typography(
                                div().whitespace_nowrap(),
                                TypographyRole::Caption,
                                theme.style.default_size,
                                cx,
                            )
                            .child(label.clone()),
                        )
                    })),
            );
        let visible = h_flex()
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .gap(gap)
            .child(StatusDot::new(tone))
            .child(
                TextStateSwap::new("workspace-save-state", badge.label.clone())
                    .text_color(dot_color),
            );
        div()
            .relative()
            .flex_shrink_0()
            .child(sizer)
            .child(visible)
            .into_any_element()
    }

    fn share(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let name = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.name().to_owned())
            .unwrap_or_else(|| "Openflow".to_owned());
        cx.spawn(async move |this, cx| {
            let target = match handle
                .select_save_file(app::project_export_file_name(&name))
                .await
            {
                Ok(Some(target)) => target,
                Ok(None) => return,
                Err(error) => {
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |view, cx| {
                            view.error = Some(error);
                            cx.notify();
                        });
                    }
                    return;
                }
            };
            let export_result = match handle.export_project(target) {
                Ok(task) => task.result().await,
                Err(error) => Err(error),
            };
            if let Err(error) = export_result {
                cx.update(|cx| ErrorCenter::report("workspace.export", error, cx));
            }
        })
        .detach();
    }

    fn chrome_surface_selected(&self, surface: WorkspaceChromeSurface) -> bool {
        workspace_surface_selected(surface, self.show_search, self.more_menu_open)
    }

    fn switch_project(&mut self, directory: PathBuf, cx: &mut Context<Self>) {
        if self
            .app_state
            .read(cx)
            .project()
            .is_some_and(|project| project.directory() == directory.as_path())
        {
            return;
        }
        let app_state = self.app_state.clone();
        self.project_switch_task = Some(cx.spawn(async move |this, cx| {
            let navigate = this.clone();
            let on_opened: OpenProjectCallback = Rc::new(move |_: &mut Window, cx: &mut App| {
                if let Some(this) = navigate.upgrade() {
                    this.update(cx, |_, cx| cx.emit(Navigate(Route::Workspace)));
                }
            });
            open_project_with_prompts(app_state, directory, on_opened, cx).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |workspace, _| {
                    workspace.project_switch_task = None;
                });
            }
        }));
    }

    fn open_new_project_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = show_new_project_dialog(None, self.app_state.clone(), window, cx);
        self._new_project_dialog = Some(cx.subscribe(&dialog, |_, _, event: &Navigate, cx| {
            cx.emit(event.clone());
        }));
    }

    fn tab_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let targets = self
            .tabs
            .tabs()
            .iter()
            .map(|tab| tab.target.clone())
            .collect::<Vec<_>>();
        let root_label = t!("workspace.tab.root_dir").into_owned();
        let labels = tab_labels(&targets, &root_label);
        let workspace = cx.entity().downgrade();
        let closed_count = self.tabs.closed_count();
        let theme = cx.global::<AppTheme>().clone();

        let select_targets = targets.clone();
        let tab_items = targets
            .iter()
            .zip(labels.iter().cloned())
            .map(|(target, label)| {
                let icon = match target {
                    WorkspaceTabTarget::Canvas(_) => concept(Concept::Canvas),
                    WorkspaceTabTarget::Document(_) => concept(Concept::Document),
                };
                let modified = self.target_modified(target, cx);
                let close_target = target.clone();
                let middle_target = target.clone();
                let target_kind = match target {
                    WorkspaceTabTarget::Canvas(_) => "canvas",
                    WorkspaceTabTarget::Document(_) => "document",
                };
                let close = IconButton::new(
                    format!(
                        "workspace-tab-close-{target_kind}-{}",
                        target.path().as_str()
                    ),
                    concept(Concept::Close),
                    t!("workspace.tab.close"),
                )
                .with_size(ControlSize::Small)
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.close_tab(close_target.clone(), window, cx);
                }));
                TabItem::new(SharedString::from(label))
                    .icon(Icon::new(icon))
                    .suffix(
                        h_flex()
                            .items_center()
                            .gap(theme.style.space.control_gap)
                            .when(modified, |row| {
                                row.child(StatusDot::new(StatusTone::Warning))
                            })
                            .child(close),
                    )
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        if event.is_middle_click() {
                            cx.stop_propagation();
                            this.close_tab(middle_target.clone(), window, cx);
                        }
                    }))
            })
            .collect::<Vec<_>>();

        let context_targets = targets;
        let active_index = self.tabs.active_index();
        let context_workspace = workspace;
        let layout = theme.style.layout;
        let tabs = tab_items.into_iter().fold(
            Tabs::new("workspace-tabs")
                .variant(TabsVariant::Solid)
                .menu(true)
                .menu_label(t!("workspace.tabs.more"))
                .max_width(px(232.))
                .selected_index(self.tabs.active_index())
                .min_h(layout.workspace_tab_strip_height)
                .px(layout.workspace_tab_strip_padding_x)
                .gap(layout.workspace_tab_strip_gap)
                .flex_shrink_0()
                .bg(theme.colors.surface.panel)
                .on_select(cx.processor(move |this, index: usize, window, cx| {
                    if let Some(target) = select_targets.get(index) {
                        this.open_target(target.clone(), window, cx);
                    }
                }))
                .suffix(h_flex().items_center().child(self.mode_control(cx))),
            |tabs, item| tabs.item(item),
        );
        tabs.context_menu(move |index, menu, _window, _cx| {
            let Some(target) = context_targets.get(index).cloned() else {
                return menu;
            };
            let Some(label) = labels.get(index) else {
                return menu;
            };
            let close_item = AppMenuItem::new(t!("workspace.tab.close_target", name = label));
            let close_item = if active_index == Some(index) {
                close_item.action(Box::new(CloseWorkspaceTab))
            } else {
                close_item
            };
            let close = context_workspace.clone();
            let close_target = target.clone();
            let close_others = context_workspace.clone();
            let close_others_target = target.clone();
            let close_all = context_workspace.clone();
            let reopen = context_workspace.clone();
            AppMenu::new()
                .item(close_item.on_select(move |_, _, cx| {
                    run_workspace_action(&close, cx, |this, window, cx| {
                        this.close_tab(close_target.clone(), window, cx)
                    });
                }))
                .item(
                    AppMenuItem::new(t!("workspace.tab.close_others"))
                        .disabled(context_targets.len() <= 1)
                        .on_select(move |_, _, cx| {
                            run_workspace_action(&close_others, cx, |this, window, cx| {
                                this.close_others(close_others_target.clone(), window, cx)
                            });
                        }),
                )
                .item(
                    AppMenuItem::new(t!("workspace.tab.close_all")).on_select(move |_, _, cx| {
                        run_workspace_action(&close_all, cx, |this, window, cx| {
                            this.close_all(window, cx)
                        });
                    }),
                )
                .separator()
                .item(
                    AppMenuItem::new(t!("workspace.tab.reopen"))
                        .action(Box::new(ReopenWorkspaceTab))
                        .disabled(closed_count == 0)
                        .on_select(move |_, _, cx| {
                            run_workspace_action(&reopen, cx, |this, window, cx| {
                                this.reopen_closed(window, cx)
                            });
                        }),
                )
                .build(menu)
        })
        .into_any_element()
    }

    fn mode_control(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let control =
            SegmentedControl::new("workspace-mode", self.mode).with_size(ControlSize::Small);
        let control = WORKSPACE_MODE_CONTROLS
            .into_iter()
            .fold(control, |control, (mode, label)| {
                let id = match mode {
                    CenterMode::Canvas => "workspace-mode-canvas",
                    CenterMode::Document => "workspace-mode-document",
                    CenterMode::Split => "workspace-mode-split",
                };
                control.item(SegmentedItem::text(mode, t!(label)).id(id))
            })
            .on_change(cx.listener(|this, mode: &CenterMode, _, cx| this.set_mode(*mode, cx)));
        div().flex_shrink_0().child(control)
    }

    fn center(&self, width: Pixels, cx: &mut Context<Self>) -> AnyElement {
        if self.show_search {
            return self.search.clone().cached(full_size()).into_any_element();
        }
        match self.mode {
            CenterMode::Canvas => self
                .semantic_canvas
                .as_ref()
                .map(|canvas| canvas.clone().cached(full_size()).into_any_element())
                .unwrap_or_else(|| {
                    EmptyState::new(
                        "canvas-no-canvas",
                        Icon::new(concept(Concept::Canvas)),
                        t!("canvas.empty.no_canvas"),
                    )
                    .variant(EmptyStateVariant::Page)
                    .action(
                        action_button("canvas-create", true, cx)
                            .label(t!("canvas.action.create"))
                            .icon(Icon::new(concept(Concept::Add)))
                            .on_click(cx.listener(|this, _, _, cx| this.create_canvas(cx))),
                    )
                    .artwork(empty_art_path(
                        EmptyArtScene::Canvas,
                        cx.global::<AppTheme>().mode,
                    ))
                    .art(Some(GenerativeArt::new(303).tone(ArtTone::Soft)))
                    .into_any_element()
                }),
            CenterMode::Document => self
                .active_document()
                .map(|document| document.clone().cached(full_size()).into_any_element())
                .unwrap_or_else(|| {
                    v_flex()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .child(Label::new(t!("doc.empty.no_document")))
                        .into_any_element()
                }),
            CenterMode::Split => {
                let theme = cx.global::<AppTheme>().clone();
                let half = width / 2.;
                let minimum = half.min(px(LEFT_WIDTH_MIN));
                let canvas_title = self
                    .canvas_path
                    .as_ref()
                    .and_then(|path| leaf_name(path.as_str()))
                    .map(str::to_owned)
                    .unwrap_or_else(|| t!("workspace.mode.canvas").into_owned());
                let document_title = self
                    .active_document_path
                    .as_ref()
                    .and_then(|path| leaf_name(path.as_str()))
                    .map(str::to_owned)
                    .unwrap_or_else(|| t!("workspace.mode.document").into_owned());
                let canvas_content = self
                    .semantic_canvas
                    .as_ref()
                    .map(|canvas| canvas.clone().cached(full_size()).into_any_element())
                    .unwrap_or_else(|| {
                        split_empty_pane(
                            Icon::new(concept(Concept::Canvas)),
                            t!("canvas.empty.no_canvas").into_owned(),
                            &theme,
                            cx,
                        )
                    });
                let document_content = self
                    .active_document()
                    .map(|document| document.clone().cached(full_size()).into_any_element())
                    .unwrap_or_else(|| {
                        split_empty_pane(
                            Icon::new(concept(Concept::Document)),
                            t!("doc.empty.no_document").into_owned(),
                            &theme,
                            cx,
                        )
                    });
                AppSplit::horizontal("workspace-split-view", &self.split_state)
                    .available(width)
                    .panel(
                        SplitPanel::new("workspace-split-canvas")
                            .default(half)
                            .range(minimum..Pixels::MAX)
                            .child(split_pane(
                                "workspace-split-canvas-header",
                                concept(Concept::Canvas),
                                canvas_title,
                                canvas_content,
                                &theme,
                                cx,
                            )),
                    )
                    .main(
                        minimum,
                        split_pane(
                            "workspace-split-document-header",
                            concept(Concept::Document),
                            document_title,
                            document_content,
                            &theme,
                            cx,
                        ),
                    )
                    .into_any_element()
            }
        }
    }

    fn columns(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let group_id = self
            .project_key(cx)
            .map(|key| format!("workspace-columns-{key}"))
            .unwrap_or_else(|| "workspace-columns".to_owned());
        let workspace = cx.entity().downgrade();
        let live_workspace = workspace.clone();
        let theme = SharedAppTheme::get(cx);
        let geometry = self.panel_geometry(cx);
        let available = geometry.available;
        let canvas_surface = theme.colors.surface.canvas;
        let inspector = self.inspector_active(cx);
        let drawer_open = geometry.drawer_open;
        let show_left = geometry.show_left;
        let show_right = geometry.show_right;
        let right_width = geometry.right_width;
        let left = geometry.left;
        let right = geometry.right;
        let drawer_width = geometry.drawer_width;
        let drawer_inset = geometry.drawer_inset;
        let canvas_overlay = geometry.canvas_overlay;
        let canvas_left_inset = geometry.canvas_left_inset;
        let canvas_right_inset = geometry.canvas_right_inset;
        let center_width =
            workspace_center_width(canvas_overlay, available, left, right, drawer_inset);
        let left_range_min = if self.left_tab_key(cx) == "library" {
            LIBRARY_WIDTH_MIN
        } else {
            LEFT_WIDTH_MIN
        };
        let left_range_max = if self.left_tab_key(cx) == "library" {
            LIBRARY_WIDTH_MAX
        } else {
            LEFT_WIDTH_MAX
        };
        let main = v_flex()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .when(!canvas_overlay, |main| main.pr(drawer_inset))
            .bg(canvas_surface)
            .id("workspace-center")
            .track_focus(&self.main_focus)
            .child(self.center(center_width.max(Pixels::ZERO), cx))
            .test_support();
        let left_priority = if inspector { 0 } else { 1 };
        let right_priority = if inspector { 1 } else { 0 };
        let split = AppSplit::horizontal(group_id, &self.columns_state)
            .available(available)
            .overlay(canvas_overlay)
            .main(px(CENTER_WIDTH_MIN), main)
            .panel(
                SplitPanel::new("workspace-left")
                    .side(Side::Left)
                    .default(px(self.left_width(cx)))
                    .range(px(left_range_min)..px(left_range_max))
                    .collapsed(!show_left)
                    .priority(left_priority)
                    .child(
                        v_flex()
                            .size_full()
                            .overflow_hidden()
                            .track_focus(&self.left_focus)
                            .child(self.left.clone().cached(full_size())),
                    ),
            )
            .panel(
                SplitPanel::new("workspace-right")
                    .side(Side::Right)
                    .default(px(right_width))
                    .range(px(RIGHT_WIDTH_MIN)..px(RIGHT_WIDTH_MAX))
                    .collapsed(!show_right)
                    .priority(right_priority)
                    .child(
                        v_flex()
                            .size_full()
                            .overflow_hidden()
                            .child(self.right_panel(cx)),
                    ),
            )
            .on_persist(move |sizes, cx| {
                let Some(workspace) = workspace.upgrade() else {
                    return;
                };
                workspace.update(cx, |workspace, cx| {
                    if workspace.is_compact() {
                        return;
                    }
                    let (left_width, right_width) = column_widths(sizes);
                    if show_left && let Some(width) = left_width {
                        if workspace.left_tab_key(cx) == "library" {
                            workspace.library_width =
                                width.clamp(LIBRARY_WIDTH_MIN, LIBRARY_WIDTH_MAX);
                        } else {
                            workspace.layout.left_width =
                                width.clamp(LEFT_WIDTH_MIN, LEFT_WIDTH_MAX);
                        }
                    }
                    if show_right && let Some(width) = right_width {
                        workspace.layout.right_width =
                            width.clamp(RIGHT_WIDTH_MIN, RIGHT_WIDTH_MAX);
                    }
                    workspace.persist_local_state(cx);
                    workspace.persist_layout(cx);
                    workspace.sync_creative_drawer_left_collapse(cx);
                });
            })
            .on_overlay_resize(move |sizes, cx| {
                let Some(workspace) = live_workspace.upgrade() else {
                    return;
                };
                let sizes = sizes.to_vec();
                workspace.update(cx, |workspace, cx| {
                    workspace.apply_live_overlay_resize(&sizes, cx);
                    cx.notify();
                });
            });
        let mut container = div().relative().size_full().child(split);
        if self.is_compact() && self.compact_left_overlay && self.compact_left_visible {
            container = container.child(self.compact_panel(Side::Left, cx));
        }
        if self.library_overlay {
            container = container.child(self.library_overlay_panel(cx));
        }
        if self.history_open {
            container = container.child(self.history_overlay(cx));
        }
        if self.trash_open {
            container = container.child(self.trash_overlay(cx));
        }
        if drawer_open {
            container = container.child(self.creative_studio_overlay(drawer_width, cx));
        }
        if let Some(inline_bar) = CreativeStudioPanel::render_inline_prompt_bar_for_entity(
            &self.creative_studio,
            window,
            cx,
        ) {
            container = container.child(
                div()
                    .absolute()
                    .bottom(px(48.0))
                    .left(canvas_left_inset)
                    .right(canvas_right_inset)
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .w(px(560.0))
                            .when(canvas_overlay, |bar| bar.max_w_full())
                            .child(inline_bar),
                    ),
            );
        }
        if self.template_preview_open {
            container = container.child(self.template_preview_overlay(cx));
        }
        container.into_any_element()
    }

    fn right_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let tabs = [WorkspaceRightTab::Inspector, WorkspaceRightTab::Assistant];
        let index = tabs
            .iter()
            .position(|tab| *tab == self.right_tab)
            .unwrap_or_default();
        let content = match self.right_tab {
            WorkspaceRightTab::Inspector => self
                .inspector
                .clone()
                .cached(full_size())
                .into_any_element(),
            WorkspaceRightTab::Assistant => {
                self.agent.clone().cached(full_size()).into_any_element()
            }
        };
        let theme = cx.global::<AppTheme>();
        v_flex()
            .id("workspace-right")
            .bg(theme.colors.surface.panel)
            .size_full()
            .min_h_0()
            .track_focus(&self.right_focus)
            .test_support()
            .child(
                Tabs::new("workspace-right-tabs")
                    .variant(TabsVariant::Solid)
                    .selected_index(Some(index))
                    .item(TabItem::new(tabs[0].label()))
                    .item(TabItem::new(tabs[1].label()))
                    .on_select(cx.processor(move |this, index: usize, _, cx| {
                        if let Some(tab) = tabs.get(index)
                            && this.right_tab != *tab
                        {
                            this.right_tab = *tab;
                            if *tab == WorkspaceRightTab::Assistant {
                                this.left_auto_collapsed = false;
                                if this.is_compact() {
                                    this.compact_right_open = true;
                                    this.compact_left_overlay = false;
                                }
                            } else {
                                this.compact_left_overlay = false;
                                if this.is_compact() {
                                    this.left_auto_collapsed = true;
                                }
                                this.inspector.update(cx, |inspector, cx| {
                                    inspector.refresh_prompt_help_session(cx);
                                });
                            }
                            this.persist_local_state(cx);
                            this.sync_creative_drawer_left_collapse(cx);
                            this.reset_columns(cx);
                            cx.notify();
                        }
                    })),
            )
            .child(v_flex().flex_1().min_h_0().child(content))
            .into_any_element()
    }

    fn library_overlay_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let workspace = cx.entity().downgrade();
        OverlayPanel::new("semantic-library-overlay", Side::Left)
            .header(OverlayHeader::Close)
            .width(px(self.library_width()))
            .on_dismiss(move |_, cx| {
                let Some(workspace) = workspace.upgrade() else {
                    return;
                };
                workspace.update(cx, |workspace, cx| {
                    workspace.library_overlay = false;
                    workspace.reset_columns(cx);
                    cx.notify();
                });
            })
            .child(self.library.clone().cached(full_size()))
            .into_any_element()
    }

    fn handle_creative_studio_event(
        &mut self,
        event: &CreativeStudioEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            CreativeStudioEvent::CloseDrawer => {
                self.sync_creative_drawer_left_collapse(cx);
                cx.notify();
            }
            CreativeStudioEvent::InlinePromptClosed => cx.notify(),
            CreativeStudioEvent::DrawerOpened(drawer) => {
                let drawer = *drawer;
                if drawer == CreativeStudioDrawer::Closed {
                    return;
                }
                let workspace = cx.entity().downgrade();
                cx.defer(move |cx| {
                    if let Some(workspace) = workspace.upgrade() {
                        workspace.update(cx, |workspace, cx| {
                            workspace.sync_creative_drawer_left_collapse(cx);
                            workspace.refresh_creative_drawer(drawer, cx);
                        });
                    }
                });
            }
            CreativeStudioEvent::OpenTakeMedia { label, path } => {
                let Ok(path) = app::WorkspacePath::parse(path) else {
                    return;
                };
                let asset_type = crate::workspace::creative_studio::media_asset_type(path.as_str());
                let item = MediaItem::new(
                    ElementId::Name(format!("creative-studio-take-{label}").into()),
                    label.clone(),
                    asset_type,
                    MediaSource::ProjectFile(path),
                );
                let handle = self.app_state.read(cx).handle().clone();
                match open_image_viewer(handle, vec![item], 0, None, window, cx) {
                    ViewerOpenResult::Opened => {}
                    ViewerOpenResult::Empty | ViewerOpenResult::OverlayActive => {
                        logging::warn!(
                            "creative studio take viewer not opened because viewer is empty or busy"
                        );
                    }
                    ViewerOpenResult::HostUnavailable => {
                        logging::warn!("creative studio take viewer host unavailable");
                    }
                }
            }
            CreativeStudioEvent::ExportRoughCut(format) => {
                let Some(timeline) = self
                    .creative_studio
                    .read(cx)
                    .state()
                    .rough_cut
                    .as_ref()
                    .cloned()
                else {
                    return;
                };
                let format = *format;
                let generation = self.creative_studio_generation;
                let expected_project = self.active_project_key.clone();
                let handle = self.app_state.read(cx).handle().clone();
                let file_name = format!("rough-cut.{}", format.file_extension());
                cx.spawn(async move |this, cx| {
                    let target = match handle.select_save_file(file_name).await {
                        Ok(Some(target)) => target,
                        Ok(None) => return,
                        Err(error) => {
                            if let Some(this) = this.upgrade() {
                                this.update(cx, |workspace, cx| {
                                    if workspace.creative_studio_generation != generation
                                        || workspace.active_project_key != expected_project
                                    {
                                        return;
                                    }
                                    ErrorCenter::report("creative_studio.export", error, cx);
                                });
                            }
                            return;
                        }
                    };
                    let still_current = match this.update(cx, |workspace, _| {
                        workspace.creative_studio_generation == generation
                            && workspace.active_project_key == expected_project
                    }) {
                        Ok(still_current) => still_current,
                        Err(error) => {
                            logging::warn!(
                                reason = ?error,
                                "workspace released before rough cut export"
                            );
                            false
                        }
                    };
                    if !still_current {
                        return;
                    }
                    if let Err(error) = handle
                        .export_rough_cut_to_path(&timeline, format, target.path())
                        .await
                        && let Some(this) = this.upgrade()
                    {
                        this.update(cx, |workspace, cx| {
                            if workspace.creative_studio_generation != generation
                                || workspace.active_project_key != expected_project
                            {
                                return;
                            }
                            ErrorCenter::report("creative_studio.export", error, cx);
                        });
                    }
                })
                .detach();
            }
            CreativeStudioEvent::SelectCanvasNode(node_id) => {
                let Ok(node) = app::NodeId::parse(node_id) else {
                    return;
                };
                self.mode = CenterMode::Canvas;
                self.sync_creative_drawer_left_collapse(cx);
                if let Some(canvas) = &self.semantic_canvas {
                    canvas.update(cx, |panel, cx| panel.focus_node(&node, window, cx));
                }
                cx.notify();
            }
            CreativeStudioEvent::SubmitInlinePrompt { compiled_prompt } => {
                let prompt = compiled_prompt.clone();
                self.agent
                    .update(cx, |agent, cx| agent.submit_external_prompt(prompt, cx));
                self.right_tab = WorkspaceRightTab::Assistant;
                self.layout.right_collapsed = false;
                if self.is_compact() {
                    self.compact_right_open = true;
                }
                self.reset_columns(cx);
                cx.notify();
            }
            CreativeStudioEvent::AdoptTake { node_id, take_id } => {
                if self
                    .creative_studio
                    .read(cx)
                    .state()
                    .adoption_in_flight
                    .is_some()
                {
                    return;
                }
                self.creative_studio.update(cx, |panel, cx| {
                    panel.state_mut().begin_take_adoption(take_id);
                    cx.notify();
                });
                let generation = self.creative_studio_generation;
                let expected_project = self.active_project_key.clone();
                let handle = self.app_state.read(cx).handle().clone();
                let adopt_node_id = app::SymbolId::parse(&node_id)
                    .ok()
                    .map(|symbol| self.app_state.read(cx).node_key(&symbol))
                    .map(|key| key.qualified_address())
                    .unwrap_or_else(|| node_id.clone());
                let node_id = node_id.clone();
                let take_id = take_id.clone();
                cx.spawn(async move |this, cx| {
                    let result = handle
                        .adopt_semantic_take_by_id(&adopt_node_id, &take_id)
                        .await;
                    if let Err(update_error) = this.update(cx, |workspace, cx| {
                        if workspace.creative_studio_generation != generation
                            || workspace.active_project_key != expected_project
                        {
                            return;
                        }
                        workspace.creative_studio.update(cx, |panel, cx| {
                            let same_node = panel
                                .state()
                                .lightbox
                                .as_ref()
                                .is_some_and(|session| session.node_id == node_id);
                            if same_node {
                                match &result {
                                    Ok(_) => panel.state_mut().mark_take_adopted(&take_id),
                                    Err(error) => panel.state_mut().mark_take_adoption_failed(
                                        &take_id,
                                        crate::i18n::localize_error(error).message,
                                    ),
                                }
                                cx.notify();
                            }
                        });
                        if let Err(error) = result {
                            ErrorCenter::report("creative_studio.adopt", error, cx);
                        }
                        cx.notify();
                    }) {
                        logging::warn!(
                            reason = ?update_error,
                            "workspace released before take adoption update"
                        );
                    }
                })
                .detach();
            }
            CreativeStudioEvent::RenderRoughCutPreview => {
                if self.rough_cut_preview_in_flight {
                    return;
                }
                let Some(timeline) = self
                    .creative_studio
                    .read(cx)
                    .state()
                    .rough_cut
                    .as_ref()
                    .cloned()
                else {
                    return;
                };
                self.rough_cut_preview_in_flight = true;
                let generation = self.creative_studio_generation;
                let expected_project = self.active_project_key.clone();
                let handle = self.app_state.read(cx).handle().clone();
                cx.spawn_in(window, async move |this, cx| {
                    let cancel = app::CancellationToken::new();
                    match handle.render_rough_cut_preview(&timeline, &cancel).await {
                        Ok(output_path) => {
                            let display_path = output_path.display().to_string();
                            let accepted = match this.update(cx, |workspace, cx| {
                                if workspace.creative_studio_generation != generation
                                    || workspace.active_project_key != expected_project
                                {
                                    return false;
                                }
                                workspace.rough_cut_preview_in_flight = false;
                                workspace.creative_studio.update(cx, |panel, cx| {
                                    panel.state_mut().last_preview_path =
                                        Some(display_path.clone());
                                    cx.notify();
                                });
                                true
                            }) {
                                Ok(accepted) => accepted,
                                Err(error) => {
                                    logging::warn!(
                                        reason = ?error,
                                        "workspace released before preview update"
                                    );
                                    false
                                }
                            };
                            if !accepted {
                                return;
                            }
                            let item = MediaItem::new(
                                ElementId::Name("creative-studio-rough-cut-preview".into()),
                                timeline.title.clone(),
                                app::AssetType::Video,
                                MediaSource::LocalFile(output_path),
                            );
                            match cx.update(|window, cx| {
                                open_image_viewer(handle.clone(), vec![item], 0, None, window, cx)
                            }) {
                                Ok(ViewerOpenResult::Opened) => {}
                                Ok(ViewerOpenResult::Empty | ViewerOpenResult::OverlayActive) => {
                                    logging::warn!(
                                        "rough cut preview viewer not opened because viewer is empty or busy"
                                    );
                                }
                                Ok(ViewerOpenResult::HostUnavailable) => {
                                    logging::warn!("rough cut preview viewer host unavailable");
                                }
                                Err(error) => {
                                    logging::warn!(
                                        reason = ?error,
                                        "rough cut preview viewer update failed"
                                    );
                                }
                            }
                        }
                        Err(error) => {
                            if let Err(update_err) = this.update(cx, |workspace, cx| {
                                if workspace.creative_studio_generation != generation
                                    || workspace.active_project_key != expected_project
                                {
                                    return;
                                }
                                workspace.rough_cut_preview_in_flight = false;
                                ErrorCenter::report("creative_studio.render_preview", error, cx);
                            }) {
                                logging::warn!(
                                    reason = ?update_err,
                                    "workspace released before preview error report"
                                );
                            }
                        }
                    }
                })
                .detach();
            }
            CreativeStudioEvent::DispatchMatrixShoot => {
                if self.matrix_shoot_in_flight {
                    return;
                }
                let Some(spec) = self
                    .creative_studio
                    .read(cx)
                    .state()
                    .active_matrix_spec
                    .clone()
                else {
                    return;
                };
                self.matrix_shoot_in_flight = true;
                let selection = self
                    .creative_studio
                    .read(cx)
                    .state()
                    .selected_matrix_indices();
                let generation = self.creative_studio_generation;
                let expected_project = self.active_project_key.clone();
                let handle = self.app_state.read(cx).handle().clone();
                cx.spawn(async move |this, cx| {
                    match handle
                        .dispatch_matrix_shoot_selected(&spec, &selection, true)
                        .await
                    {
                        Ok(result) => {
                            let ledger = handle.load_budget_ledger().ok();
                            let generation_error = result.generation_error.clone();
                            if let Err(error) = this.update(cx, |workspace, cx| {
                                if workspace.creative_studio_generation != generation
                                    || workspace.active_project_key != expected_project
                                {
                                    return;
                                }
                                workspace.matrix_shoot_in_flight = false;
                                workspace.creative_studio.update(cx, |panel, cx| {
                                    if let Some(ledger) = ledger {
                                        panel.state_mut().budget_ledger = ledger;
                                    }
                                    panel.state_mut().status_message =
                                        if result.created_nodes.is_empty() {
                                            None
                                        } else {
                                            Some(result.created_nodes.join(", "))
                                        };
                                    cx.notify();
                                });
                                if let Some(error) = generation_error {
                                    ErrorCenter::report(
                                        "creative_studio.matrix_generation",
                                        error,
                                        cx,
                                    );
                                }
                            }) {
                                logging::warn!(
                                    reason = ?error,
                                    "workspace released before matrix dispatch update"
                                );
                            }
                        }
                        Err(error) => {
                            if let Err(update_err) = this.update(cx, |workspace, cx| {
                                if workspace.creative_studio_generation != generation
                                    || workspace.active_project_key != expected_project
                                {
                                    return;
                                }
                                workspace.matrix_shoot_in_flight = false;
                                ErrorCenter::report("creative_studio.matrix_dispatch", error, cx);
                            }) {
                                logging::warn!(
                                    reason = ?update_err,
                                    "workspace released before matrix error report"
                                );
                            }
                        }
                    }
                })
                .detach();
            }
            CreativeStudioEvent::RerunStaleUnlockedNodes => {
                if self.rerun_stale_in_flight {
                    return;
                }
                let stale_ids = self.creative_studio.read(cx).state().stale_node_ids();
                let targets: Vec<app::NodeKey> = stale_ids
                    .iter()
                    .filter_map(|id| project_model::SymbolId::parse(id).ok())
                    .map(|symbol| self.app_state.read(cx).node_key(&symbol))
                    .collect();
                if targets.is_empty() {
                    return;
                }
                self.rerun_stale_in_flight = true;
                let generation = self.creative_studio_generation;
                let expected_project = self.active_project_key.clone();
                let handle = self.app_state.read(cx).handle().clone();
                cx.spawn(async move |this, cx| {
                    match handle.rerun_stale_unlocked_nodes(targets, true).await {
                        Ok(dispatch) => {
                            let ledger = handle.load_budget_ledger().ok();
                            if let Err(error) = this.update(cx, |workspace, cx| {
                                if workspace.creative_studio_generation != generation
                                    || workspace.active_project_key != expected_project
                                {
                                    return;
                                }
                                workspace.rerun_stale_in_flight = false;
                                workspace.creative_studio.update(cx, |panel, cx| {
                                    if let Some(ledger) = ledger {
                                        panel.state_mut().budget_ledger = ledger;
                                    }
                                    panel.state_mut().status_message =
                                        if dispatch.launched_nodes.is_empty() {
                                            None
                                        } else {
                                            Some(dispatch.launched_nodes.join(", "))
                                        };
                                    cx.notify();
                                });
                            }) {
                                logging::warn!(
                                    reason = ?error,
                                    "workspace released before cascade rerun update"
                                );
                            }
                        }
                        Err(error) => {
                            if let Err(update_err) = this.update(cx, |workspace, cx| {
                                if workspace.creative_studio_generation != generation
                                    || workspace.active_project_key != expected_project
                                {
                                    return;
                                }
                                workspace.rerun_stale_in_flight = false;
                                ErrorCenter::report("creative_studio.rerun_stale", error, cx);
                            }) {
                                logging::warn!(
                                    reason = ?update_err,
                                    "workspace released before cascade error report"
                                );
                            }
                        }
                    }
                })
                .detach();
            }
            CreativeStudioEvent::InstantiateRecipe { recipe_id, params } => {
                self.instantiate_recipe_with_params(recipe_id, params.clone(), cx);
            }
            CreativeStudioEvent::RunContinuityCheck {
                node_id,
                take_id,
                media_path,
                reference_media_path,
                expected_aspect_ratio,
                reference_entity,
            } => {
                if !self.continuity_checks_in_flight.insert(take_id.clone()) {
                    return;
                }
                let generation = self.creative_studio_generation;
                let expected_project = self.active_project_key.clone();
                let handle = self.app_state.read(cx).handle().clone();
                let node_id = node_id.clone();
                let take_id = take_id.clone();
                let media_path = std::path::PathBuf::from(media_path);
                let reference_media_path =
                    reference_media_path.as_ref().map(std::path::PathBuf::from);
                let expected_aspect_ratio = *expected_aspect_ratio;
                let reference_entity = reference_entity.clone();
                cx.spawn(async move |this, cx| {
                    match handle
                        .probe_and_check_continuity_with_reference(
                            node_id,
                            take_id.clone(),
                            &media_path,
                            reference_media_path.as_deref(),
                            expected_aspect_ratio,
                            reference_entity,
                            project_model::ContinuityThresholds::default(),
                        )
                        .await
                    {
                        Ok(report) => {
                            if let Err(error) = this.update(cx, |workspace, cx| {
                                if workspace.creative_studio_generation != generation
                                    || workspace.active_project_key != expected_project
                                {
                                    return;
                                }
                                workspace.continuity_checks_in_flight.remove(&take_id);
                                workspace.creative_studio.update(cx, |panel, cx| {
                                    panel.state_mut().continuity_by_take.insert(take_id, report);
                                    cx.notify();
                                });
                            }) {
                                logging::warn!(
                                    reason = ?error,
                                    "workspace released before continuity update"
                                );
                            }
                        }
                        Err(error) => {
                            if let Err(update_err) = this.update(cx, |workspace, cx| {
                                if workspace.creative_studio_generation != generation
                                    || workspace.active_project_key != expected_project
                                {
                                    return;
                                }
                                workspace.continuity_checks_in_flight.remove(&take_id);
                                let message = crate::i18n::localize_error(&error).message;
                                workspace.creative_studio.update(cx, |panel, cx| {
                                    panel.state_mut().status_message = Some(message);
                                    cx.notify();
                                });
                                ErrorCenter::report("creative_studio.continuity", error, cx);
                            }) {
                                logging::warn!(
                                    reason = ?update_err,
                                    "workspace released before continuity error report"
                                );
                            }
                        }
                    }
                })
                .detach();
            }
            CreativeStudioEvent::SynthesizeScratchAudio => {
                if self.scratch_audio_in_flight {
                    return;
                }
                let Some(lines) = self
                    .creative_studio
                    .read(cx)
                    .state()
                    .audio_first
                    .as_ref()
                    .map(|plan| plan.dialogue_lines.clone())
                else {
                    return;
                };
                self.scratch_audio_in_flight = true;
                let generation = self.creative_studio_generation;
                let expected_project = self.active_project_key.clone();
                let handle = self.app_state.read(cx).handle().clone();
                let placeholder_lines = lines.clone();
                cx.spawn(async move |this, cx| {
                    match handle
                        .write_scratch_audio_placeholders(
                            &lines,
                            &std::collections::BTreeMap::new(),
                        )
                        .await
                    {
                        Ok(tracks) => {
                            if let Err(error) = this.update(cx, |workspace, cx| {
                                if workspace.creative_studio_generation != generation
                                    || workspace.active_project_key != expected_project
                                {
                                    return;
                                }
                                workspace.scratch_audio_in_flight = false;
                                workspace.creative_studio.update(cx, |panel, cx| {
                                    if let Some(timeline) = panel.state().rough_cut.clone() {
                                        panel.state_mut().rough_cut = Some(
                                            app::CreativeWorkflowService::apply_scratch_audio_placeholders(
                                                &timeline,
                                                &placeholder_lines,
                                                &tracks,
                                            ),
                                        );
                                    }
                                    panel.state_mut().scratch_audio_tracks = tracks;
                                    cx.notify();
                                });
                            }) {
                                logging::warn!(
                                    reason = ?error,
                                    "workspace released before scratch audio update"
                                );
                            }
                        }
                        Err(error) => {
                            if let Err(update_err) = this.update(cx, |workspace, cx| {
                                if workspace.creative_studio_generation != generation
                                    || workspace.active_project_key != expected_project
                                {
                                    return;
                                }
                                workspace.scratch_audio_in_flight = false;
                                ErrorCenter::report("creative_studio.scratch_audio", error, cx);
                            }) {
                                logging::warn!(
                                    reason = ?update_err,
                                    "workspace released before scratch audio error report"
                                );
                            }
                        }
                    }
                })
                .detach();
            }
            CreativeStudioEvent::ExportDialogueSrt => {
                let Some(lines) = self
                    .creative_studio
                    .read(cx)
                    .state()
                    .audio_first
                    .as_ref()
                    .map(|plan| plan.dialogue_lines.clone())
                else {
                    return;
                };
                let generation = self.creative_studio_generation;
                let expected_project = self.active_project_key.clone();
                let handle = self.app_state.read(cx).handle().clone();
                cx.spawn(async move |this, cx| {
                    let target = match handle.select_save_file("dialogue.srt".to_owned()).await {
                        Ok(Some(target)) => target,
                        Ok(None) => return,
                        Err(error) => {
                            if let Err(update_err) = this.update(cx, |workspace, cx| {
                                if workspace.creative_studio_generation != generation
                                    || workspace.active_project_key != expected_project
                                {
                                    return;
                                }
                                ErrorCenter::report("creative_studio.export_srt", error, cx);
                            }) {
                                logging::warn!(
                                    reason = ?update_err,
                                    "workspace released before srt dialog error report"
                                );
                            }
                            return;
                        }
                    };
                    let still_current = match this.update(cx, |workspace, _| {
                        workspace.creative_studio_generation == generation
                            && workspace.active_project_key == expected_project
                    }) {
                        Ok(still_current) => still_current,
                        Err(error) => {
                            logging::warn!(
                                reason = ?error,
                                "workspace released before srt export"
                            );
                            false
                        }
                    };
                    if !still_current {
                        return;
                    }
                    if let Err(error) = handle
                        .export_dialogue_srt_to_path(&lines, target.path())
                        .await
                        && let Err(update_err) = this.update(cx, |workspace, cx| {
                            if workspace.creative_studio_generation != generation
                                || workspace.active_project_key != expected_project
                            {
                                return;
                            }
                            ErrorCenter::report("creative_studio.export_srt", error, cx);
                        })
                    {
                        logging::warn!(
                            reason = ?update_err,
                            "workspace released before srt export error report"
                        );
                    }
                })
                .detach();
            }
        }
    }

    pub fn creative_studio_state<'a>(
        &self,
        cx: &'a App,
    ) -> &'a crate::workspace::creative_studio::CreativeStudioState {
        self.creative_studio.read(cx).state()
    }

    pub fn creative_studio_panel(&self) -> &Entity<CreativeStudioPanel> {
        &self.creative_studio
    }

    pub fn open_creative_drawer(
        &mut self,
        drawer: CreativeStudioDrawer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.creative_studio
            .update(cx, |panel, cx| panel.open_drawer(drawer, cx));
        self.sync_creative_drawer_left_collapse(cx);
        self.refresh_creative_drawer(drawer, cx);
        self.creative_studio
            .update(cx, |panel, cx| panel.focus(window, cx));
        cx.notify();
    }

    fn studio_drawer_left_collapse_needed(&self, cx: &App) -> bool {
        if canvas_overlay_active(self.mode, self.is_compact(), self.show_search) {
            return false;
        }
        let theme = cx.global::<AppTheme>();
        let available = self.viewport_width - theme.style.space.panel_inset * 2.;
        let left = self.left_width(cx);
        let drawer = theme.style.layout.creative_studio_width;
        creative_drawer_left_collapse_needed(available, px(left), drawer)
    }

    fn sync_creative_drawer_left_collapse(&mut self, cx: &mut Context<Self>) {
        let drawer_open = self.creative_studio.read(cx).is_drawer_open();
        let needed = drawer_open && self.studio_drawer_left_collapse_needed(cx);
        if needed && !self.left_auto_collapsed {
            self.left_auto_collapsed = true;
            self.creative_drawer_collapsed_left = true;
            self.reset_columns(cx);
        } else if !needed && self.creative_drawer_collapsed_left {
            self.creative_drawer_collapsed_left = false;
            if !self.inspector_active(cx) {
                self.left_auto_collapsed = false;
            }
            self.reset_columns(cx);
        }
        self.sync_canvas_insets(cx);
    }

    fn selected_symbol_ids(&self, cx: &App) -> Vec<app::SymbolId> {
        let Some(canvas) = &self.semantic_canvas else {
            return Vec::new();
        };
        let panel = canvas.read(cx);
        let mut selected = Vec::new();
        for node in panel.selected_node_ids() {
            let Some(card) = panel.projection().card(&node) else {
                continue;
            };
            let Some(address) = card.address() else {
                continue;
            };
            let Ok(symbol) = app::SymbolId::parse(address) else {
                continue;
            };
            if !selected.contains(&symbol) {
                selected.push(symbol);
            }
        }
        selected
    }

    fn canvas_ordered_shot_symbols(
        &self,
        cx: &App,
        snapshot: &app::SemanticSnapshot,
    ) -> Vec<app::SymbolId> {
        let is_visual = |symbol: &app::SymbolId| {
            snapshot.resolve_row(symbol.as_str()).is_some_and(|row| {
                matches!(
                    row.generation_kind(),
                    Some(project_model::GenerationKind::Image)
                        | Some(project_model::GenerationKind::Video)
                )
            })
        };
        let mut ordered = Vec::new();
        if let Some(canvas) = &self.semantic_canvas {
            let panel = canvas.read(cx);
            let projection = panel.projection();
            let mut positioned = Vec::new();
            for card in projection.cards() {
                let Some(address) = card.address() else {
                    continue;
                };
                let Ok(symbol) = app::SymbolId::parse(address) else {
                    continue;
                };
                if is_visual(&symbol) {
                    positioned.push((card.position().x(), card.position().y(), symbol));
                }
            }
            positioned.sort_by(|left, right| {
                left.0
                    .total_cmp(&right.0)
                    .then_with(|| left.1.total_cmp(&right.1))
            });
            let mut symbols = Vec::new();
            for (_, _, symbol) in positioned {
                if !symbols.contains(&symbol) {
                    symbols.push(symbol);
                }
            }
            let card_symbol = |node: &app::NodeId| {
                projection
                    .card(node)
                    .and_then(|card| card.address())
                    .and_then(|address| app::SymbolId::parse(address).ok())
            };
            let sequence_edges = projection
                .lines()
                .iter()
                .filter(|line| line.purpose() == ProjectionPurpose::Sequence)
                .filter_map(|line| {
                    let source = card_symbol(line.source())?;
                    let target = card_symbol(line.target())?;
                    (source != target).then_some((source, target))
                })
                .collect::<Vec<_>>();
            if sequence_edges.is_empty() {
                ordered = symbols;
            } else {
                let mut remaining = symbols;
                while !remaining.is_empty() {
                    let next = remaining.iter().enumerate().find_map(|(index, symbol)| {
                        let blocked = sequence_edges
                            .iter()
                            .any(|(source, target)| target == symbol && remaining.contains(source));
                        (!blocked).then_some(index)
                    });
                    let Some(index) = next else {
                        ordered.extend(remaining.drain(..));
                        break;
                    };
                    ordered.push(remaining.remove(index));
                }
            }
        }
        if ordered.is_empty() {
            for row in snapshot.core().generation_nodes() {
                if matches!(
                    row.generation_kind(),
                    Some(project_model::GenerationKind::Image)
                        | Some(project_model::GenerationKind::Video)
                ) {
                    ordered.push(row.root().clone());
                }
            }
        }
        ordered
    }

    fn visual_generation_symbol(
        &self,
        selected: &[app::SymbolId],
        snapshot: &app::SemanticSnapshot,
        cx: &App,
    ) -> Option<app::SymbolId> {
        selected
            .iter()
            .find(|symbol| {
                snapshot.resolve_row(symbol.as_str()).is_some_and(|row| {
                    matches!(
                        row.generation_kind(),
                        Some(project_model::GenerationKind::Image)
                            | Some(project_model::GenerationKind::Video)
                    )
                })
            })
            .cloned()
            .or_else(|| {
                self.canvas_ordered_shot_symbols(cx, snapshot)
                    .into_iter()
                    .next()
            })
            .or_else(|| {
                snapshot.core().generation_nodes().find_map(|row| {
                    matches!(
                        row.generation_kind(),
                        Some(project_model::GenerationKind::Image)
                            | Some(project_model::GenerationKind::Video)
                    )
                    .then(|| row.root().clone())
                })
            })
    }

    fn refresh_creative_drawer(&mut self, drawer: CreativeStudioDrawer, cx: &mut Context<Self>) {
        if drawer == CreativeStudioDrawer::Closed {
            return;
        }
        if self.creative_studio.read(cx).state().active_drawer != drawer {
            return;
        }
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let selected = self.selected_symbol_ids(cx);
        match drawer {
            CreativeStudioDrawer::Closed => {}
            CreativeStudioDrawer::RoughCutStrip => {
                let ordered = self.canvas_ordered_shot_symbols(cx, &snapshot);
                let title = self
                    .app_state
                    .read(cx)
                    .project()
                    .map(|project| project.name().to_owned())
                    .unwrap_or_else(|| t!("studio.rough_cut.title").to_string());
                self.creative_studio.update(cx, |panel, cx| {
                    panel.state_mut().refresh_rough_cut_from_snapshot(
                        title,
                        snapshot.core(),
                        &ordered,
                    );
                    cx.notify();
                });
            }
            CreativeStudioDrawer::LightboxTriage => {
                let node = selected
                    .iter()
                    .find(|symbol| {
                        snapshot.resolve_row(symbol.as_str()).is_some_and(|row| {
                            row.category() == project_model::SymbolCategory::GenerationNode
                        })
                    })
                    .cloned()
                    .or_else(|| self.visual_generation_symbol(&selected, &snapshot, cx))
                    .or_else(|| {
                        snapshot
                            .core()
                            .generation_nodes()
                            .next()
                            .map(|row| row.root().clone())
                    });
                let Some(node) = node else {
                    self.creative_studio.update(cx, |panel, cx| {
                        panel.state_mut().lightbox = None;
                        panel.state_mut().lightbox_loading = false;
                        cx.notify();
                    });
                    return;
                };
                let context = crate::workspace::creative_studio::continuity_context_for_node(
                    snapshot.core(),
                    &node,
                );
                let generation = self.creative_studio_generation;
                self.lightbox_load_generation = self.lightbox_load_generation.wrapping_add(1);
                let lightbox_generation = self.lightbox_load_generation;
                let expected_project = self.active_project_key.clone();
                let handle = self.app_state.read(cx).handle().clone();
                let node_key = self.app_state.read(cx).node_key(&node);
                self.creative_studio.update(cx, |panel, cx| {
                    panel.state_mut().lightbox_loading = true;
                    cx.notify();
                });
                cx.spawn(async move |this, cx| {
                    let mut error_message = None;
                    let candidates = match handle.semantic_candidate_takes(node_key) {
                        Ok(task) => match task.result().await {
                            Ok(candidates) => candidates,
                            Err(error) => {
                                logging::warn!(
                                    error.code = %error.code().as_str(),
                                    "creative studio candidates unavailable"
                                );
                                error_message = Some(crate::i18n::localize_error(&error).message);
                                Vec::new()
                            }
                        },
                        Err(error) => {
                            logging::warn!(
                                error.code = %error.code().as_str(),
                                "creative studio candidate task rejected"
                            );
                            error_message = Some(crate::i18n::localize_error(&error).message);
                            Vec::new()
                        }
                    };
                    let takes = candidates
                        .iter()
                        .map(crate::workspace::creative_studio::lightbox_take_from_candidate)
                        .collect::<Vec<_>>();
                    if let Err(update_error) = this.update(cx, |workspace, cx| {
                        if workspace.creative_studio_generation != generation
                            || workspace.lightbox_load_generation != lightbox_generation
                            || workspace.active_project_key != expected_project
                            || workspace.creative_studio.read(cx).state().active_drawer
                                != CreativeStudioDrawer::LightboxTriage
                        {
                            return;
                        }
                        workspace.creative_studio.update(cx, |panel, cx| {
                            panel.state_mut().open_lightbox(node.as_str(), takes);
                            panel.state_mut().set_continuity_context(context);
                            if let Some(message) = error_message {
                                panel.state_mut().status_message = Some(message);
                            }
                            cx.notify();
                        });
                    }) {
                        logging::warn!(
                            reason = ?update_error,
                            "workspace released before candidate takes update"
                        );
                    }
                })
                .detach();
            }
            CreativeStudioDrawer::MatrixShoot => {
                let Some(node) = self.visual_generation_symbol(&selected, &snapshot, cx) else {
                    self.creative_studio.update(cx, |panel, cx| {
                        panel.state_mut().active_matrix_spec = None;
                        panel.state_mut().matrix_plan = None;
                        cx.notify();
                    });
                    return;
                };
                let Some(spec) =
                    crate::workspace::creative_studio::default_matrix_spec(snapshot.core(), &node)
                else {
                    self.creative_studio.update(cx, |panel, cx| {
                        panel.state_mut().active_matrix_spec = None;
                        panel.state_mut().matrix_plan = None;
                        cx.notify();
                    });
                    return;
                };
                self.creative_studio.update(cx, |panel, cx| {
                    let prepared = panel.state_mut().prepare_matrix_shoot(&spec).map(|_| ());
                    if let Err(code) = prepared {
                        panel.state_mut().status_message =
                            Some(crate::i18n::localize_code(&code, &serde_json::Map::new()));
                    }
                    cx.notify();
                });
            }
            CreativeStudioDrawer::EntityContactSheet => {
                let entity = selected
                    .iter()
                    .find(|symbol| {
                        snapshot.resolve_row(symbol.as_str()).is_some_and(|row| {
                            row.category() == project_model::SymbolCategory::Entity
                        })
                    })
                    .cloned()
                    .or_else(|| {
                        selected.iter().find_map(|node| {
                            snapshot
                                .core()
                                .dependencies(node)
                                .into_iter()
                                .find(|dependency| {
                                    snapshot.resolve_row(dependency.as_str()).is_some_and(|row| {
                                        row.category() == project_model::SymbolCategory::Entity
                                    })
                                })
                                .cloned()
                        })
                    })
                    .or_else(|| {
                        snapshot
                            .core()
                            .symbols()
                            .find(|row| row.category() == project_model::SymbolCategory::Entity)
                            .map(|row| row.root().clone())
                    });
                let Some(entity) = entity else {
                    self.creative_studio.update(cx, |panel, cx| {
                        panel.state_mut().contact_sheet = None;
                        cx.notify();
                    });
                    return;
                };
                let mut adopted_media = BTreeMap::new();
                for row in snapshot.core().generation_nodes() {
                    let key = app::NodeKey::new(row.scope().clone(), row.root().clone());
                    if let Some((path, _)) = snapshot.core().output_media_in(&key) {
                        adopted_media.insert(row.root().as_str().to_owned(), path.to_owned());
                    }
                }
                self.creative_studio.update(cx, |panel, cx| {
                    panel
                        .state_mut()
                        .open_contact_sheet(snapshot.core(), &entity, &adopted_media);
                    cx.notify();
                });
            }
            CreativeStudioDrawer::AudioFirstPlanner => {
                let script_path = self
                    .active_document()
                    .map(|document| document.read(cx).path().as_str().to_owned())
                    .or_else(|| {
                        snapshot
                            .core()
                            .symbols()
                            .find(|row| row.category() == project_model::SymbolCategory::Document)
                            .map(|row| row.file().to_owned())
                    });
                let script_text = script_path
                    .as_deref()
                    .and_then(|path| snapshot.core().text(path))
                    .unwrap_or_default()
                    .to_owned();
                self.creative_studio.update(cx, |panel, cx| {
                    panel.state_mut().run_audio_first_planner(
                        &script_text,
                        &BTreeMap::new(),
                        crate::workspace::creative_studio::AUDIO_FIRST_PADDING_MS,
                        crate::workspace::creative_studio::AUDIO_FIRST_MIN_SHOT_MS,
                        crate::workspace::creative_studio::AUDIO_FIRST_MAX_SHOT_MS,
                    );
                    if let Some(path) = script_path.as_deref() {
                        panel.state_mut().sync_from_script_cursor(path, 0);
                    }
                    cx.notify();
                });
            }
            CreativeStudioDrawer::StalenessInspector => {
                let digests = self
                    .local_state
                    .as_ref()
                    .map(|state| state.adopted_digests())
                    .unwrap_or_default();
                self.creative_studio.update(cx, |panel, cx| {
                    panel
                        .state_mut()
                        .refresh_staleness_from_snapshot(snapshot.core(), &digests);
                    cx.notify();
                });
            }
            CreativeStudioDrawer::RecipeLibrary => {}
            CreativeStudioDrawer::ScriptCanvasSync => {
                self.sync_creative_script_cursor(cx);
            }
        }
    }

    fn sync_incremental_script_index(&mut self, cx: &App) -> bool {
        let state = self.app_state.read(cx);
        let version = state.semantic_snapshot_version();
        if version.is_some() && version == self.script_index_snapshot_version {
            return false;
        }
        let Some(snapshot) = state.semantic_snapshot() else {
            if self.script_index_snapshot_version.is_some() {
                self.reset_script_canvas_index();
                return true;
            }
            return false;
        };
        let changed = self.script_canvas_index.update_snapshot(snapshot.core());
        self.script_index_snapshot_version = version;
        if changed {
            self.script_index_drawer_synced = false;
        }
        changed
    }

    fn sync_creative_script_cursor(&mut self, cx: &mut Context<Self>) {
        let (document_path, offset) = match self.active_document() {
            Some(document) => {
                let panel = document.read(cx);
                (
                    Some(panel.path().as_str().to_owned()),
                    panel.caret_source(cx).map_or(0, |caret| caret.offset()),
                )
            }
            None => (None, 0),
        };
        self.sync_incremental_script_index(cx);
        let drawer_open = self.creative_studio.read(cx).state().active_drawer
            == CreativeStudioDrawer::ScriptCanvasSync;
        let drawer_index = if drawer_open && !self.script_index_drawer_synced {
            self.script_index_drawer_synced = true;
            Some(self.script_canvas_index.to_link_index())
        } else {
            None
        };
        let from_document = document_path.is_some();
        let path = document_path.or_else(|| {
            self.script_canvas_index
                .first_document_path()
                .map(str::to_owned)
        });
        let Some(path) = path else {
            if let Some(index) = drawer_index {
                self.creative_studio.update(cx, |panel, cx| {
                    panel.state_mut().script_canvas_index = index;
                    cx.notify();
                });
            }
            return;
        };
        let offset = if !from_document {
            self.script_canvas_index
                .first_anchor_for_document(&path)
                .map_or(offset, |anchor| anchor.byte_range.start)
        } else {
            offset
        };
        let canvas_filter = self.semantic_canvas.as_ref().and_then(|canvas| {
            let panel = canvas.read(cx);
            let document = panel.shared_document()?;
            let canvas_id = SymbolId::parse(document.id()).ok()?;
            let mounted = panel
                .projection()
                .cards()
                .iter()
                .filter_map(|card| card.address())
                .filter_map(|address| project_model::Target::parse(address).ok())
                .filter_map(|target| target.root().cloned())
                .collect::<BTreeSet<_>>();
            Some((SymbolScope::Canvas(canvas_id), mounted))
        });
        let highlighted: Vec<String> = self
            .script_canvas_index
            .nodes_for_cursor(&path, offset)
            .into_iter()
            .filter(|node| {
                canvas_filter
                    .as_ref()
                    .is_some_and(|(scope, mounted)| {
                        if node.scope().is_global() {
                            mounted.contains(node.id())
                        } else {
                            node.scope() == scope
                        }
                    })
            })
            .map(|node| node.id().as_str().to_owned())
            .collect();
        self.creative_studio.update(cx, |panel, cx| {
            let mut changed = false;
            if let Some(index) = drawer_index {
                panel.state_mut().script_canvas_index = index;
                changed = true;
            }
            if panel.state().highlighted_canvas_nodes != highlighted {
                panel.state_mut().highlighted_canvas_nodes = highlighted;
                changed = true;
            }
            if changed {
                cx.notify();
            }
        });
    }

    fn recipe_origin(&self, cx: &App) -> (f32, f32) {
        let Some(canvas) = &self.semantic_canvas else {
            return (0.0, 0.0);
        };
        let cards = canvas.read(cx).projection().cards();
        let Some(max_x) = cards
            .iter()
            .map(|card| card.position().x() as f32)
            .reduce(|left, right| left.max(right))
        else {
            return (0.0, 0.0);
        };
        (max_x + 320.0, 0.0)
    }

    pub fn instantiate_recipe_with_params(
        &mut self,
        recipe_id: &str,
        params: BTreeMap<String, String>,
        cx: &mut Context<Self>,
    ) {
        if self.recipe_instantiate_in_flight {
            return;
        }
        let params = params
            .into_iter()
            .filter(|(_, value)| !value.trim().is_empty())
            .collect::<BTreeMap<_, _>>();
        let Some(recipe) = self
            .creative_studio
            .read(cx)
            .state()
            .subgraph_recipes
            .iter()
            .find(|recipe| recipe.id == recipe_id)
            .cloned()
        else {
            return;
        };
        let existing_nodes: BTreeSet<String> = self
            .app_state
            .read(cx)
            .semantic_snapshot()
            .map(|snapshot| {
                snapshot
                    .core()
                    .symbols()
                    .map(|row| row.root().as_str().to_owned())
                    .collect()
            })
            .unwrap_or_default();
        let mut candidate_index = self.recipe_instance_counter.saturating_add(1);
        let prefix = loop {
            let candidate = format!("r_{}_{}", recipe.id, candidate_index);
            let collides = existing_nodes.contains(&candidate)
                || recipe
                    .nodes
                    .iter()
                    .any(|node| existing_nodes.contains(&format!("{candidate}_{}", node.slot_id)));
            if !collides {
                break candidate;
            }
            candidate_index = candidate_index.saturating_add(1);
        };
        let (origin_x, origin_y) = self.recipe_origin(cx);
        let instantiated = match app::CreativeWorkflowService::instantiate_recipe(
            &recipe, &prefix, &params, origin_x, origin_y,
        ) {
            Ok(instantiated) => instantiated,
            Err(diagnostics) => {
                self.creative_studio.update(cx, |panel, cx| {
                    panel.state_mut().apply_recipe_issues(&diagnostics);
                    cx.notify();
                });
                return;
            }
        };
        self.recipe_instance_counter = candidate_index;
        self.recipe_instantiate_in_flight = true;
        self.creative_studio.update(cx, |panel, cx| {
            panel.state_mut().recipe_issues.clear();
            panel.state_mut().status_message = None;
            cx.notify();
        });
        let generation = self.creative_studio_generation;
        let expected_project = self.active_project_key.clone();
        let handle = self.app_state.read(cx).handle().clone();
        let canvas_open = self.canvas_path.is_some();
        let canvas_path = self.canvas_path.clone().or_else(|| {
            self.local_state
                .as_ref()
                .and_then(|state| state.last_canvas())
                .and_then(|raw| app::WorkspacePath::parse(raw).ok())
        });
        let drafts = instantiated
            .nodes
            .iter()
            .map(|node| (node.node_id.clone(), node.canvas_x, node.canvas_y))
            .collect::<Vec<_>>();
        let node_count = instantiated.nodes.len();
        let canvas_available = canvas_path.is_some();
        cx.spawn(async move |this, cx| {
            let result = handle.commit_instantiated_recipe(&instantiated).await;
            let mut mount_result = Ok(());
            if result.is_ok()
                && let Some(path) = canvas_path.as_ref()
            {
                mount_result = mount_recipe_nodes(&handle, path, &drafts).await;
            }
            let reloaded = match (&result, &mount_result, canvas_path.as_ref(), canvas_open) {
                (Ok(_), Ok(()), Some(path), true) => {
                    match handle.open_semantic_canvas(path).await {
                        Ok(view) => Some((path.clone(), view)),
                        Err(error) => {
                            logging::warn!(
                                error.code = %error.code().as_str(),
                                "instantiated recipe canvas reload skipped"
                            );
                            None
                        }
                    }
                }
                _ => None,
            };
            if let Err(update_error) = this.update(cx, |workspace, cx| {
                if workspace.creative_studio_generation != generation
                    || workspace.active_project_key != expected_project
                {
                    return;
                }
                workspace.recipe_instantiate_in_flight = false;
                match result {
                    Ok(_) => {
                        if let Err(error) = mount_result {
                            let message = crate::i18n::localize_error(&error).message;
                            workspace.creative_studio.update(cx, |panel, cx| {
                                panel.state_mut().status_message = Some(message);
                                cx.notify();
                            });
                            ErrorCenter::report("creative_studio.instantiate_recipe", error, cx);
                        } else {
                            let message = if canvas_available {
                                t!("studio.recipes.instantiated", count = node_count).to_string()
                            } else {
                                t!("studio.recipes.instantiated_unplaced", count = node_count)
                                    .to_string()
                            };
                            workspace.creative_studio.update(cx, |panel, cx| {
                                panel.state_mut().status_message = Some(message);
                                cx.notify();
                            });
                        }
                    }
                    Err(error) => {
                        let message = crate::i18n::localize_error(&error).message;
                        workspace.creative_studio.update(cx, |panel, cx| {
                            panel.state_mut().status_message = Some(message);
                            cx.notify();
                        });
                        ErrorCenter::report("creative_studio.instantiate_recipe", error, cx);
                    }
                }
                if let Some((path, view)) = reloaded
                    && workspace.canvas_path.as_ref() == Some(&path)
                    && workspace.loading_canvas.is_none()
                {
                    workspace.install_canvas_view(path, view, false, cx);
                }
                cx.notify();
            }) {
                logging::warn!(
                    reason = ?update_error,
                    "workspace released before recipe instantiation update"
                );
            }
        })
        .detach();
    }

    fn selected_canvas_node_ids(&self, cx: &App) -> Vec<String> {
        self.semantic_canvas
            .as_ref()
            .map(|canvas| {
                canvas
                    .read(cx)
                    .selected_node_ids()
                    .iter()
                    .map(|node| node.as_str().to_owned())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn creative_studio_overlay(&self, width: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let studio = self.creative_studio.clone();
        let workspace = cx.entity().downgrade();
        OverlayPanel::new("creative-studio-overlay", Side::Right)
            .header(OverlayHeader::None)
            .elevated(true)
            .width(width)
            .restore_focus(self.main_focus.clone())
            .on_dismiss(move |_, cx| {
                studio.update(cx, |panel, cx| {
                    panel.open_drawer(CreativeStudioDrawer::Closed, cx);
                });
                if let Some(workspace) = workspace.upgrade() {
                    workspace.update(cx, |_workspace, cx| cx.notify());
                }
            })
            .child(self.creative_studio.clone())
            .into_any_element()
    }

    fn history_overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        let workspace = cx.entity().downgrade();
        let title = t!("project_history.title").into_owned();
        let focus = self.history.read(cx).focus_handle();
        OverlayPanel::new("project-history-overlay", Side::Right)
            .header(OverlayHeader::Title(title.into()))
            .elevated(true)
            .width(px(HISTORY_PANEL_WIDTH))
            .focus_handle(focus)
            .restore_focus(self.main_focus.clone())
            .on_dismiss(move |_, cx| {
                let Some(workspace) = workspace.upgrade() else {
                    return;
                };
                workspace.update(cx, |workspace, cx| {
                    workspace.history_open = false;
                    workspace.deactivate_history(cx);
                    cx.notify();
                });
            })
            .child(self.history.clone().cached(full_size()))
            .into_any_element()
    }

    fn trash_overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        let workspace = cx.entity().downgrade();
        let title = t!("project_trash.title").into_owned();
        let focus = self.trash.read(cx).focus_handle();
        OverlayPanel::new("project-trash-overlay", Side::Right)
            .header(OverlayHeader::Title(title.into()))
            .elevated(true)
            .width(px(TRASH_PANEL_WIDTH))
            .focus_handle(focus)
            .restore_focus(self.main_focus.clone())
            .on_dismiss(move |_, cx| {
                let Some(workspace) = workspace.upgrade() else {
                    return;
                };
                workspace.update(cx, |workspace, cx| {
                    workspace.trash_open = false;
                    workspace.deactivate_trash(cx);
                    cx.notify();
                });
            })
            .child(self.trash.clone().cached(full_size()))
            .into_any_element()
    }

    fn template_preview_overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        let workspace = cx.entity().downgrade();
        let title = t!("file_tree.template.preview_title").into_owned();
        let width = cx.global::<AppTheme>().style.layout.template_preview_width;
        let focus = self.template_preview.read(cx).focus_handle();
        OverlayPanel::new("template-preview-overlay", Side::Right)
            .header(OverlayHeader::Title(title.into()))
            .elevated(true)
            .width(width)
            .focus_handle(focus)
            .restore_focus(self.main_focus.clone())
            .on_dismiss(move |_, cx| {
                let Some(workspace) = workspace.upgrade() else {
                    return;
                };
                workspace.update(cx, |workspace, cx| {
                    workspace.template_preview_open = false;
                    workspace.left.update(cx, |left, cx| {
                        left.set_previewed_template(None, cx);
                    });
                    cx.notify();
                });
            })
            .child(self.template_preview.clone().cached(full_size()))
            .into_any_element()
    }

    fn compact_panel(&self, side: Side, cx: &mut Context<Self>) -> AnyElement {
        let (id, width, child) = match side {
            Side::Left => (
                "workspace-left-overlay",
                self.left_width(cx),
                self.left.clone().cached(full_size()).into_any_element(),
            ),
            Side::Right => (
                "workspace-right-overlay",
                self.right_width(),
                self.right_panel(cx),
            ),
        };
        let workspace = cx.entity().downgrade();
        OverlayPanel::new(id, side)
            .width(px(width))
            .overflow_hidden()
            .on_dismiss(move |_, cx| {
                let Some(workspace) = workspace.upgrade() else {
                    return;
                };
                workspace.update(cx, |workspace, cx| workspace.dismiss_side_panel(side, cx));
            })
            .child(child)
            .into_any_element()
    }
}

async fn mount_recipe_nodes(
    handle: &app::AppHandle,
    path: &app::WorkspacePath,
    drafts: &[(String, f32, f32)],
) -> Result<(), app::AppError> {
    let view = handle.open_semantic_canvas(path).await?;
    let mut patches = Vec::with_capacity(drafts.len());
    for (node_id, x, y) in drafts.iter() {
        let id = app::NodeId::parse(node_id).map_err(app::AppError::from)?;
        let position = app::Point::new(f64::from(*x), f64::from(*y))?;
        patches.push(app::ViewPatch::SetLayout {
            layout: app::NodeLayout::new(id, position),
        });
    }
    let edit = app::SemanticCanvasEdit::new(path.clone())
        .expected_revision(view.revision().clone())
        .with_patches(patches);
    handle
        .apply_semantic_canvas_edit(edit, Default::default())
        .await?;
    Ok(())
}

fn parse_snapshot_symbol(value: &str) -> Result<SymbolId, String> {
    SymbolId::parse(value).map_err(|error| format!("invalid snapshot symbol {value}: {error:?}"))
}

fn subscribe_canvas_events(
    panel: &Entity<SemanticCanvasPanel>,
    cx: &mut Context<WorkspaceShell>,
) -> Subscription {
    cx.subscribe(panel, |_this, _, event: &SemanticCanvasEvent, cx| {
        let (target, focus_prompt, focus_inputs, source) = match event {
            SemanticCanvasEvent::OpenInspector(target) => (target.clone(), false, false, None),
            SemanticCanvasEvent::OpenInspectorAndFocusPrompt(target) => {
                (target.clone(), true, false, None)
            }
            SemanticCanvasEvent::OpenInspectorAndFocusPromptForSource {
                target,
                source_entity,
                source_variant,
            } => (
                target.clone(),
                true,
                false,
                Some((source_entity.clone(), source_variant.clone())),
            ),
            SemanticCanvasEvent::OpenInspectorAndFocusInputs(target) => {
                (target.clone(), false, true, None)
            }
        };
        let workspace = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let Some(window) =
                cx.update(|cx| cx.active_window().or_else(|| cx.windows().first().copied()))
            else {
                return;
            };
            let Some(workspace) = workspace.upgrade() else {
                return;
            };
            if let Err(error) = window.update(cx, |_, window, cx| {
                workspace.update(cx, |workspace, cx| {
                    if let Some((source_entity, source_variant)) = source.as_ref()
                        && let SemanticInspectorTarget::Address(address) = &target
                    {
                        workspace.inspector.update(cx, |inspector, _cx| {
                            inspector.remember_generation_source(
                                address.clone(),
                                Some(source_entity.clone()),
                                source_variant.clone(),
                            );
                        });
                    }
                    workspace.open_inspector_target(target.clone(), window, cx);
                    if focus_prompt && let SemanticInspectorTarget::Address(address) = &target {
                        workspace.inspector.update(cx, |inspector, cx| {
                            inspector.request_prompt_focus(address.clone(), window, cx);
                        });
                    }
                    if focus_inputs && let SemanticInspectorTarget::Address(address) = &target {
                        workspace.inspector.update(cx, |inspector, cx| {
                            inspector.request_inputs_focus(address.clone(), window, cx);
                        });
                    }
                });
            }) {
                logging::warn!(reason = ?error, "canvas inspector open failed");
            }
        })
        .detach();
    })
}

fn workspace_more_menu_item(
    action: WorkspaceMoreAction,
    workspace: &WeakEntity<WorkspaceShell>,
) -> AppMenuItem {
    let item = AppMenuItem::new(t!(action.label_key())).icon(action.icon());
    let workspace = workspace.clone();
    match action {
        WorkspaceMoreAction::VersionHistory => item.on_select(move |_, _, cx| {
            run_workspace_action(&workspace, cx, |workspace, window, cx| {
                workspace.open_version_history(window, cx);
            });
        }),
        WorkspaceMoreAction::Trash => item.on_select(move |_, _, cx| {
            run_workspace_action(&workspace, cx, |workspace, window, cx| {
                workspace.open_trash(window, cx);
            });
        }),
        WorkspaceMoreAction::CreativeStudio => item.on_select(move |_, _, cx| {
            run_workspace_action(&workspace, cx, |workspace, window, cx| {
                workspace.open_creative_drawer(CreativeStudioDrawer::RoughCutStrip, window, cx);
            });
        }),
    }
}

fn run_workspace_action(
    workspace: &WeakEntity<WorkspaceShell>,
    cx: &mut App,
    action: impl FnOnce(&mut WorkspaceShell, &mut Window, &mut Context<WorkspaceShell>),
) {
    if let Err(error) =
        workspace.update_in(cx, |workspace, window, cx| action(workspace, window, cx))
    {
        logging::warn!(reason = ?error, "workspace action failed");
    }
}

fn rich_text_editor_focused(contexts: &[KeyContext]) -> bool {
    contexts.iter().any(|context| {
        context
            .primary()
            .is_some_and(|entry| entry.key.as_ref() == "RichTextEditor")
    })
}

enum MentionTarget {
    Canvas(app::WorkspacePath, app::NodeId),
    Asset(app::AssetPath),
}

fn mention_target(source: &app::MentionSource) -> Option<MentionTarget> {
    match source {
        app::MentionSource::Canvas {
            canvas_id, node_id, ..
        } => {
            let path = app::WorkspacePath::parse(canvas_id).ok()?;
            let node = app::NodeId::parse(node_id).ok()?;
            Some(MentionTarget::Canvas(path, node))
        }
        app::MentionSource::Asset { path } => {
            let path = app::AssetPath::parse(path).ok()?;
            Some(MentionTarget::Asset(path))
        }
        app::MentionSource::Template { .. } => None,
    }
}

fn workspace_surface_selected(
    surface: WorkspaceChromeSurface,
    show_search: bool,
    more_menu_open: bool,
) -> bool {
    match surface {
        WorkspaceChromeSurface::Search => show_search,
        WorkspaceChromeSurface::MoreMenu => more_menu_open,
    }
}

fn workspace_left_open(collapsed: bool, auto_collapsed: bool) -> bool {
    !collapsed && !auto_collapsed
}

fn column_widths(sizes: &[Pixels]) -> (Option<f32>, Option<f32>) {
    let width = |index: usize| {
        sizes
            .get(index)
            .map(|size| size.as_f32())
            .filter(|width| *width > 0.0)
    };
    (width(0), width(2))
}

fn workspace_panel_toggle(side: Side, open: bool) -> (IconName, &'static str) {
    match (side, open) {
        (Side::Left, true) => (
            IconName::PanelLeftClose,
            "workspace.titlebar.collapse_left_panel",
        ),
        (Side::Left, false) => (
            IconName::PanelLeftOpen,
            "workspace.titlebar.expand_left_panel",
        ),
        (Side::Right, true) => (
            IconName::PanelRightClose,
            "workspace.titlebar.collapse_right_panel",
        ),
        (Side::Right, false) => (
            IconName::PanelRightOpen,
            "workspace.titlebar.expand_right_panel",
        ),
    }
}

fn creative_studio_drawer_width(
    preferred_width: Pixels,
    available: Pixels,
    visible_left_panel_width: Pixels,
    visible_right_panel_width: Pixels,
) -> Pixels {
    let main_width = (available - visible_left_panel_width - visible_right_panel_width)
        .max(px(CENTER_WIDTH_MIN));
    let max_width = visible_right_panel_width + main_width - px(CENTER_WIDTH_MIN);
    preferred_width.min(max_width).max(px(0.))
}

fn creative_drawer_left_collapse_needed(
    available: Pixels,
    left_panel_width: Pixels,
    drawer_width: Pixels,
) -> bool {
    available - left_panel_width - drawer_width < px(CENTER_WIDTH_MIN)
}

fn creative_drawer_inset(
    drawer_open: bool,
    drawer_width: Pixels,
    visible_right_panel_width: Option<Pixels>,
) -> Pixels {
    if !drawer_open {
        return px(0.);
    }
    let visible = visible_right_panel_width.map_or(0., |width| width.as_f32());
    px((drawer_width.as_f32() - visible).max(0.))
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct WorkspacePanelGeometry {
    available: Pixels,
    drawer_open: bool,
    show_left: bool,
    show_right: bool,
    right_width: f32,
    left: f32,
    right: f32,
    drawer_width: Pixels,
    drawer_inset: Pixels,
    canvas_overlay: bool,
    canvas_left_inset: Pixels,
    canvas_right_inset: Pixels,
}

fn canvas_overlay_active(mode: CenterMode, compact: bool, show_search: bool) -> bool {
    !compact && !show_search && mode == CenterMode::Canvas
}

fn workspace_center_width(
    canvas_overlay: bool,
    available: Pixels,
    left: f32,
    right: f32,
    drawer_inset: Pixels,
) -> Pixels {
    if canvas_overlay {
        available
    } else {
        (available - px(left + right)).max(px(CENTER_WIDTH_MIN)) - drawer_inset
    }
}

fn save_status_tone(state: WorkspaceSaveState, highlight: bool) -> StatusTone {
    match state {
        WorkspaceSaveState::Saved if highlight => StatusTone::Success,
        WorkspaceSaveState::Saved => StatusTone::Neutral,
        WorkspaceSaveState::Unsaved => StatusTone::Warning,
        WorkspaceSaveState::Saving => StatusTone::Info,
    }
}

fn save_badge_settle_delay(
    modified: bool,
    saved_at: Option<Instant>,
    now: Instant,
) -> Option<Duration> {
    if modified {
        return None;
    }
    let elapsed = now.saturating_duration_since(saved_at?);
    crate::motion::SAVED_INDICATOR_HOLD
        .checked_sub(elapsed)
        .filter(|remaining| !remaining.is_zero())
}

fn saved_status_active(saved_at: Option<Instant>, now: Instant) -> bool {
    saved_at.is_some_and(|saved_at| {
        now.saturating_duration_since(saved_at) < crate::motion::SAVED_INDICATOR_HOLD
    })
}

fn path_matches(path: &str, from: &str) -> bool {
    path == from
        || path
            .strip_prefix(from)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn canvas_file_missing(error: &app::AppError) -> bool {
    matches!(
        error.code().as_str(),
        "workspace.not_found" | "app.not_found"
    )
}

async fn create_canvas_document(
    handle: &app::AppHandle,
    name: &str,
) -> Result<app::SemanticCanvasView, app::AppError> {
    let directory = app::WorkspacePath::parse("canvases")?;
    let entries = handle.list_project_entries(&directory).await?;
    let existing = entries
        .iter()
        .filter_map(|entry| leaf_name(entry.path().as_str()).map(str::to_owned))
        .collect::<Vec<_>>();
    let (path, id) = canvas_creation_target(&existing).ok_or_else(|| {
        app::AppError::builder(app::ErrorCode::from_static("app.conflict")).build()
    })?;
    let creation = app::SemanticCanvasCreation::new(path, id, name);
    handle
        .create_semantic_canvas(creation, Default::default())
        .await
}

fn leaf_name(path: &str) -> Option<&str> {
    path.rsplit('/').next()
}

fn canvas_creation_target(existing: &[String]) -> Option<(app::WorkspacePath, String)> {
    for index in 1..=99 {
        let id = if index == 1 {
            "canvas".to_owned()
        } else {
            format!("canvas-{index}")
        };
        if existing.iter().any(|name| name == &id) {
            continue;
        }
        if let Ok(path) = app::WorkspacePath::parse(&format!("canvases/{id}/canvas.json")) {
            return Some((path, id));
        }
    }
    None
}

fn document_type_key(path: &str) -> &'static str {
    match path.rsplit('.').next() {
        Some("md") | Some("markdown") => "workspace.status.type_markdown",
        _ => "workspace.status.type_text",
    }
}

impl gpui_kit::EventEmitter<Navigate> for WorkspaceShell {}

impl Render for WorkspaceShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let project_name = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.name().to_owned())
            .unwrap_or_else(|| t!("workspace.tab.root_dir").into_owned());
        let file_label = self
            .tabs
            .active_target()
            .map(|target| tab_file_name(target).to_owned())
            .unwrap_or_default();
        let show_file_crumb =
            !file_label.is_empty() && (self.mode == CenterMode::Split || self.tabs.len() > 1);
        let save_badge = self.save_badge(cx);
        let degraded_count = self
            .app_state
            .read(cx)
            .snapshot()
            .unavailable_capabilities()
            .len();
        let degraded_tooltip = self
            .app_state
            .read(cx)
            .snapshot()
            .unavailable_capabilities()
            .first()
            .map(|error| crate::i18n::localize_error(error).message)
            .unwrap_or_else(|| {
                localize_count("workspace.status.capabilities_degraded", degraded_count)
            });
        let degraded_label =
            localize_count("workspace.status.capabilities_degraded", degraded_count);
        let nodes_edges = match self.semantic_canvas.as_ref() {
            Some(canvas) => {
                let canvas_entity_id = canvas.entity_id();
                let metrics_version = canvas.read(cx).status_metrics_version(cx);
                let locale = rust_i18n::locale().to_string();
                if let Some(cached) = self.status_nodes_edges_cache.as_ref().filter(|cached| {
                    cached.canvas_entity_id == canvas_entity_id
                        && cached.metrics_version == metrics_version
                        && cached.locale == locale
                }) {
                    cached.text.clone()
                } else {
                    self.compute_status_nodes_edges(cx)
                        .map(|computed| computed.text)
                        .unwrap_or_default()
                }
            }
            None => String::new(),
        };
        let show_canvas = self.semantic_canvas.is_some()
            && self.mode != CenterMode::Document
            && !self.show_search;
        let show_document = self.active_document().is_some()
            && self.mode != CenterMode::Canvas
            && !self.show_search;
        let document_type = if show_document {
            self.active_document().and_then(|document| {
                let path = document.read(cx).path().as_str();
                if path.is_empty() {
                    None
                } else {
                    Some(t!(document_type_key(path)).into_owned())
                }
            })
        } else {
            None
        };
        let has_node_metrics = show_canvas && !nodes_edges.is_empty();
        let has_document_type = document_type.is_some();
        let theme = SharedAppTheme::get(cx);
        let run_active = self.run_active(cx);
        let assistant_visible = self.right_tab == WorkspaceRightTab::Assistant
            && if self.is_compact() {
                self.compact_right_open
            } else {
                !self.layout.right_collapsed
            };
        let drawer_primary = self.show_search
            || (assistant_visible && self.agent.read(cx).has_pending_approval())
            || self.history_open
            || self.trash_open
            || self.template_preview_open
            || self.creative_studio.read(cx).is_drawer_open()
            || self.creative_studio.read(cx).is_inline_prompt_open();
        let run_button = if run_active {
            action_button("workspace-run", true, cx)
                .danger()
                .outline()
                .icon(concept(Concept::Stop))
                .label(t!("workspace.titlebar.stop"))
                .on_click(cx.listener(|this, _, _, cx| this.stop_run(cx)))
        } else {
            action_button(
                "workspace-run",
                self.mode == CenterMode::Canvas
                    && self.semantic_canvas.is_some()
                    && !self.show_search,
                cx,
            )
            .when(!drawer_primary, |button| button.primary())
            .when(self.show_search, |button| {
                button.tooltip(t!("workspace.titlebar.run_search_open").to_string())
            })
            .when(
                !self.show_search
                    && (self.mode != CenterMode::Canvas || self.semantic_canvas.is_none()),
                |button| button.tooltip(t!("workspace.titlebar.run_requires_canvas").to_string()),
            )
            .icon(concept(Concept::Run))
            .label(t!("workspace.titlebar.run"))
            .on_click(cx.listener(|this, _, _, cx| this.run_canvas(cx)))
        };
        let project_switcher_projects = self
            .app_state
            .read(cx)
            .projects()
            .iter()
            .take(PROJECT_SWITCHER_LIMIT)
            .map(|project| (project.directory().to_path_buf(), project.name().to_owned()))
            .collect::<Vec<_>>();
        let active_project_directory = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        let project_switcher_tooltip = t!(
            "workspace.titlebar.switch_project",
            name = project_name.as_str()
        )
        .into_owned();
        let project_switcher_view = cx.weak_entity();
        let project_switcher_open_view = project_switcher_view.clone();
        let project_switcher_all_view = project_switcher_view.clone();
        let project_switcher = SelectTrigger::new("workspace-project-switcher")
            .variant(SelectTriggerVariant::Ghost)
            .label(SharedString::from(project_name))
            .tooltip(project_switcher_tooltip.clone())
            .accessibility_label(project_switcher_tooltip)
            .selected(self.project_switcher_open)
            .min_w_0()
            .max_w(theme.style.layout.reading_width * 0.35)
            .dropdown_menu(move |menu, _, _| {
                let mut app = AppMenu::new();
                for (directory, name) in &project_switcher_projects {
                    let view = project_switcher_view.clone();
                    let target = directory.clone();
                    let current = active_project_directory.as_deref() == Some(directory.as_path());
                    app = app.item(
                        AppMenuItem::new(name.clone())
                            .concept(Concept::Folder)
                            .checked(current)
                            .on_select(move |_, _, cx| {
                                if let Err(error) = view.update(cx, |workspace, cx| {
                                    workspace.switch_project(target.clone(), cx);
                                }) {
                                    logging::debug!(
                                        reason = ?error,
                                        "workspace project switch dropped"
                                    );
                                }
                            }),
                    );
                }
                let new_project_view = project_switcher_view.clone();
                let all_projects_view = project_switcher_all_view.clone();
                app.separator()
                    .item(
                        AppMenuItem::new(t!("workspace.titlebar.new_project"))
                            .concept(Concept::Add)
                            .on_select(move |_, window, cx| {
                                if let Err(error) = new_project_view.update(cx, |workspace, cx| {
                                    workspace.open_new_project_dialog(window, cx);
                                }) {
                                    logging::debug!(
                                        reason = ?error,
                                        "workspace new project dialog dropped"
                                    );
                                }
                            }),
                    )
                    .item(
                        AppMenuItem::new(t!("workspace.titlebar.all_projects"))
                            .concept(Concept::Projects)
                            .on_select(move |_, _, cx| {
                                if let Err(error) = all_projects_view
                                    .update(cx, |_, cx| cx.emit(Navigate(Route::Projects)))
                                {
                                    logging::debug!(
                                        reason = ?error,
                                        "workspace all projects navigation dropped"
                                    );
                                }
                            }),
                    )
                    .build(menu)
            })
            .on_open_change(move |open, _, cx| {
                let Some(workspace) = project_switcher_open_view.upgrade() else {
                    return;
                };
                workspace.update(cx, |workspace, cx| {
                    workspace.project_switcher_open = *open;
                    cx.notify();
                });
            });
        let file_crumb = show_file_crumb.then(|| {
            h_flex()
                .min_w_0()
                .items_center()
                .gap(theme.style.space.control_gap)
                .child(
                    typography(
                        div().flex_shrink_0(),
                        TypographyRole::Control,
                        theme.style.default_size,
                        cx,
                    )
                    .text_color(theme.colors.text.muted)
                    .child("/"),
                )
                .child(
                    typography(
                        div().min_w_0().truncate(),
                        TypographyRole::Control,
                        theme.style.default_size,
                        cx,
                    )
                    .text_color(theme.colors.text.secondary)
                    .child(file_label),
                )
        });
        let more_menu_view = cx.weak_entity();
        let more_menu_open_view = more_menu_view.clone();
        let more_menu = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
            WORKSPACE_MORE_ACTIONS
                .into_iter()
                .fold(AppMenu::new(), |menu, action| {
                    menu.item(workspace_more_menu_item(action, &more_menu_view))
                })
                .build(menu)
        };
        let left_open = if self.is_compact() {
            self.library_overlay
                || self.compact_left_overlay
                || (!self.compact_right_open
                    && self.compact_left_visible
                    && !self.left_auto_collapsed)
        } else {
            workspace_left_open(self.layout.left_collapsed, self.left_auto_collapsed)
        };
        let right_open = if self.is_compact() {
            self.compact_right_open
                || (self.right_tab == WorkspaceRightTab::Inspector && !self.layout.right_collapsed)
        } else {
            !self.layout.right_collapsed
        };
        let (left_icon, left_label) = workspace_panel_toggle(Side::Left, left_open);
        let (right_icon, right_label) = workspace_panel_toggle(Side::Right, right_open);
        let title_bar = h_flex()
            .h(theme.style.layout.workspace_top_bar_height)
            .flex_shrink_0()
            .items_center()
            .gap(theme.style.layout.workspace_top_bar_gap)
            .px(theme.style.layout.workspace_top_bar_padding_x)
            .bg(theme.colors.surface.panel)
            .border_b(theme.style.border.width)
            .border_color(theme.colors.border.subtle)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(
                        IconButton::new(
                            "workspace-home",
                            concept(Concept::Home),
                            t!("workspace.titlebar.home"),
                        )
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(Navigate(Route::Home)))),
                    )
                    .child(
                        IconButton::new(
                            "workspace-toggle-left-panel",
                            Icon::new(left_icon),
                            t!(left_label).into_owned(),
                        )
                        .shortcut(&ToggleLeftPanel)
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_left_panel(cx))),
                    )
                    .child(project_switcher)
                    .when_some(file_crumb, |row, crumb| row.child(crumb)),
            )
            .when_some(save_badge.as_ref(), |row, badge| {
                row.child(self.render_save_badge(badge, cx))
            })
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .flex_shrink_0()
                    .justify_end()
                    .gap(theme.style.space.control_gap)
                    .items_center()
                    .child(
                        IconButton::new(
                            "workspace-search",
                            concept(Concept::Search),
                            t!("doc.search.title"),
                        )
                        .selected(self.chrome_surface_selected(WorkspaceChromeSurface::Search))
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_search(cx))),
                    )
                    .child(
                        IconButton::new(
                            "workspace-more",
                            concept(Concept::More),
                            t!("workspace.titlebar.more"),
                        )
                        .selected(self.chrome_surface_selected(WorkspaceChromeSurface::MoreMenu))
                        .dropdown_menu(more_menu)
                        .on_open_change(move |open, _, cx| {
                            let Some(workspace) = more_menu_open_view.upgrade() else {
                                return;
                            };
                            workspace.update(cx, |workspace, cx| {
                                workspace.more_menu_open = *open;
                                cx.notify();
                            });
                        }),
                    )
                    .child(
                        action_button("workspace-share", true, cx)
                            .ghost()
                            .icon(concept(Concept::Share))
                            .label(t!("workspace.titlebar.share"))
                            .on_click(cx.listener(|this, _, _, cx| this.share(cx))),
                    )
                    .child(run_button)
                    .child(
                        IconButton::new(
                            "workspace-toggle-right-panel",
                            Icon::new(right_icon),
                            t!(right_label).into_owned(),
                        )
                        .shortcut(&ToggleRightPanel)
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_right_panel(cx))),
                    ),
            );
        let tab_bar = self.tab_bar(cx);
        let columns = self.columns(window, cx);
        let muted = theme.colors.text.muted;
        let status_bar = h_flex()
            .h(theme.style.layout.workspace_status_bar_height)
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .gap(theme.style.layout.workspace_status_bar_gap)
            .px(theme.style.layout.workspace_status_bar_padding_x)
            .bg(theme.colors.surface.panel)
            .border_t(theme.style.border.width)
            .border_color(theme.colors.border.subtle)
            .text_color(muted)
            .track_focus(&self.status_focus)
            .child(
                h_flex()
                    .gap(theme.style.space.control_gap)
                    .items_center()
                    .min_w_0()
                    .when(self.mini_player.read(cx).visible(cx), |row| {
                        row.child(div().min_w_0().w(px(260.)).child(self.mini_player.clone()))
                    })
                    .child(self.task_center.clone()),
            )
            .child(
                h_flex()
                    .gap(theme.style.space.control_gap)
                    .items_center()
                    .when(has_node_metrics, |row| {
                        row.child(
                            typography(
                                Label::new(nodes_edges.clone()),
                                TypographyRole::Metadata,
                                theme.style.default_size,
                                cx,
                            )
                            .text_color(muted),
                        )
                    })
                    .when_some(document_type, |row, kind| {
                        row.when(has_node_metrics, |row| {
                            row.child(
                                typography(
                                    Label::new(STATUS_SEPARATOR),
                                    TypographyRole::Caption,
                                    theme.style.default_size,
                                    cx,
                                )
                                .text_color(muted),
                            )
                        })
                        .child(
                            typography(
                                Label::new(kind),
                                TypographyRole::Caption,
                                theme.style.default_size,
                                cx,
                            )
                            .text_color(muted),
                        )
                    })
                    .when(degraded_count > 0, |row| {
                        row.when(has_node_metrics || has_document_type, |row| {
                            row.child(
                                typography(
                                    Label::new(STATUS_SEPARATOR),
                                    TypographyRole::Caption,
                                    theme.style.default_size,
                                    cx,
                                )
                                .text_color(muted),
                            )
                        })
                        .child(
                            IconButton::new(
                                "workspace-capabilities",
                                Icon::new(IconName::TriangleAlert)
                                    .text_color(theme.colors.status.warning),
                                degraded_label,
                            )
                            .disabled(true)
                            .with_size(ControlSize::Small)
                            .tooltip(degraded_tooltip),
                        )
                    }),
            );
        v_flex()
            .size_full()
            .min_h_0()
            .key_context("Workspace")
            .bg(theme.colors.surface.canvas)
            .on_action(cx.listener(|this, _: &ToggleLeftPanel, window, cx| {
                if rich_text_editor_focused(&window.context_stack()) {
                    return;
                }
                this.toggle_left_panel(cx);
                if this.library_overlay {
                    this.focus_library(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleRightPanel, _, cx| {
                this.toggle_right_panel(cx);
            }))
            .on_action(cx.listener(|this, _: &CloseWorkspaceTab, window, cx| {
                if let Some(target) = this.tabs.active_target().cloned() {
                    this.close_tab(target, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ReopenWorkspaceTab, window, cx| {
                this.reopen_closed(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenLibrary, window, cx| {
                this.open_library(window, cx);
            }))
            .on_action(cx.listener(|this, _: &BeginEntityCreation, window, cx| {
                this.open_library(window, cx);
                this.library
                    .update(cx, |library, cx| library.begin_create(window, cx));
            }))
            .on_action(cx.listener(|this, _: &OpenInspector, _, cx| {
                this.show_inspector(cx);
            }))
            .on_action(cx.listener(|this, _: &ShowVersionHistory, window, cx| {
                this.open_version_history(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleCreativeStudio, window, cx| {
                if this.creative_studio.read(cx).is_drawer_open() {
                    this.creative_studio.update(cx, |panel, cx| {
                        panel.open_drawer(CreativeStudioDrawer::Closed, cx);
                    });
                    cx.notify();
                } else {
                    this.open_creative_drawer(CreativeStudioDrawer::RoughCutStrip, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenCanvasInlinePrompt, window, cx| {
                let selected = this.selected_canvas_node_ids(cx);
                let Ok(snapshot) = this.app_state.read(cx).handle().semantic_snapshot() else {
                    return;
                };
                this.creative_studio.update(cx, |panel, cx| {
                    panel.open_inline_prompt_for_selection(
                        selected,
                        snapshot.core().clone().into(),
                        window,
                        cx,
                    );
                });
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &InspectorBack, window, cx| {
                if rich_text_editor_focused(&window.context_stack()) {
                    return;
                }
                this.inspector
                    .update(cx, |inspector, cx| inspector.go_back(window, cx));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &InspectorForward, window, cx| {
                if rich_text_editor_focused(&window.context_stack()) {
                    return;
                }
                this.inspector
                    .update(cx, |inspector, cx| inspector.go_forward(window, cx));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ShowTrash, window, cx| {
                this.open_trash(window, cx);
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key != "escape" {
                    return;
                }
                if cx.stop_active_drag(window) {
                    cx.stop_propagation();
                    return;
                }
                if this.history_open {
                    this.history_open = false;
                    this.deactivate_history(cx);
                    cx.stop_propagation();
                    return;
                }
                if this.trash_open {
                    this.trash_open = false;
                    this.deactivate_trash(cx);
                    cx.stop_propagation();
                    return;
                }
                if this.library_overlay {
                    this.library_overlay = false;
                    this.reset_columns(cx);
                    cx.stop_propagation();
                    return;
                }
                if this.show_search {
                    this.show_search = false;
                    this.sync_creative_drawer_left_collapse(cx);
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                if !this.is_compact() {
                    return;
                }
                let side = if this.compact_left_overlay {
                    Some(Side::Left)
                } else if this.compact_right_open {
                    Some(Side::Right)
                } else {
                    None
                };
                if let Some(side) = side {
                    this.dismiss_side_panel(side, cx);
                    cx.stop_propagation();
                }
            }))
            .child(title_bar)
            .child(tab_bar)
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .p(theme.style.space.panel_inset)
                    .child(columns),
            )
            .child(status_bar)
            .when_some(self.error.as_ref(), |view, error| {
                view.child(
                    typography(
                        Label::new(crate::i18n::localize_error(error).message),
                        TypographyRole::Caption,
                        theme.style.default_size,
                        cx,
                    )
                    .text_color(theme.colors.status.danger),
                )
            })
    }
}

fn split_pane(
    header_id: &'static str,
    icon: IconName,
    title: String,
    content: AnyElement,
    theme: &AppTheme,
    cx: &App,
) -> AnyElement {
    let size = theme.style.default_size;
    let icon_size = theme.style.size_metrics(size).icon;
    v_flex()
        .size_full()
        .min_h_0()
        .overflow_hidden()
        .child(
            h_flex()
                .id(header_id)
                .test_support()
                .h(theme.style.space.control_height)
                .flex_shrink_0()
                .items_center()
                .gap(theme.style.space.control_gap)
                .px(theme.style.space.control_padding_x)
                .bg(theme.colors.surface.panel)
                .border_b(theme.style.border.width)
                .border_color(theme.colors.border.subtle)
                .child(
                    Icon::new(icon)
                        .with_size(ControlSize::Size(scaled(icon_size, cx)))
                        .flex_shrink_0()
                        .text_color(theme.colors.text.muted),
                )
                .child(
                    typography(
                        div().flex_1().min_w_0().truncate(),
                        TypographyRole::Navigation,
                        size,
                        cx,
                    )
                    .text_color(theme.colors.text.primary)
                    .child(title),
                ),
        )
        .child(div().flex_1().min_h_0().overflow_hidden().child(content))
        .into_any_element()
}

fn split_empty_pane(icon: Icon, message: String, theme: &AppTheme, cx: &App) -> AnyElement {
    let size = theme.style.default_size;
    let icon_size = theme.style.size_metrics(size).icon;
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap(theme.style.space.control_gap)
        .child(
            icon.with_size(ControlSize::Size(scaled(icon_size, cx)))
                .text_color(theme.colors.text.muted),
        )
        .child(
            typography(div().text_center(), TypographyRole::Caption, size, cx)
                .text_color(theme.colors.text.muted)
                .child(message),
        )
        .into_any_element()
}

fn full_size() -> StyleRefinement {
    StyleRefinement::default().size_full()
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use app::test_support::TestAppHarness;
    use gpui_kit::base::Side;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, Focusable as _, InteractiveElement as _, IntoElement, KeyBinding,
        ParentElement as _, Render, Role, Styled as _, TestAppContext, Window, div, px, size,
    };
    use rust_i18n::t;
    use theme::{ThemePreference, ThemeRegistry};

    use super::{
        ToggleLeftPanel, WORKSPACE_MODE_CONTROLS, WORKSPACE_MORE_ACTIONS, WorkspaceChromeSurface,
        WorkspaceMoreAction, WorkspaceRegion, WorkspaceRightTab, WorkspaceShell, column_widths,
        canvas_overlay_active, creative_drawer_inset, creative_drawer_left_collapse_needed,
        creative_studio_drawer_width, workspace_center_width, workspace_left_open,
        workspace_panel_toggle, workspace_surface_selected,
    };
    use crate::design::StatusTone;
    use crate::design::icons::{Concept, concept};
    use crate::shell::root::{Navigate, Route};
    use crate::state::{AppState, UiPreferences};
    use crate::workspace::tabs::{CenterMode, WorkspaceTabTarget};
    use gpui_kit::assets::IconName;
    use rich_text::RichTextEditor;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    fn pump(runtime: &tokio::runtime::Runtime) {
        runtime.block_on(async {
            tokio::time::sleep(Duration::from_millis(1)).await;
        });
    }

    fn wait_until(
        runtime: &tokio::runtime::Runtime,
        window: &mut gpui_kit::VisualTestContext,
        label: &str,
        mut ready: impl FnMut(&mut gpui_kit::VisualTestContext) -> bool,
    ) {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            window.run_until_parked();
            if ready(window) {
                return;
            }
            assert!(Instant::now() < deadline, "{label} never became true");
            pump(runtime);
        }
    }

    fn click_menu_item(window: &mut gpui_kit::VisualTestContext, label: &str) {
        let bounds = window.update(|window, cx| {
            window.render_frame(cx);
            let menu = window.within("popup-menu");
            menu.find_by_label(label).bounds()
        });
        window.simulate_click(bounds.center(), gpui_kit::Modifiers::default());
        window.run_until_parked();
    }

    struct ShortcutProbe {
        editor: gpui_kit::Entity<RichTextEditor>,
        host_focus: gpui_kit::FocusHandle,
        toggles: Rc<Cell<u32>>,
    }

    impl Render for ShortcutProbe {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let toggles = self.toggles.clone();
            div()
                .size_full()
                .key_context("Workspace")
                .track_focus(&self.host_focus)
                .on_action(move |_: &ToggleLeftPanel, window, _| {
                    if super::rich_text_editor_focused(&window.context_stack()) {
                        return;
                    }
                    toggles.set(toggles.get() + 1);
                })
                .child(self.editor.clone())
        }
    }

    #[test]
    fn canvas_creation_target_picks_the_first_free_canvas_name() {
        let (path, id) = super::canvas_creation_target(&[]).expect("first canvas");
        assert_eq!(path.as_str(), "canvases/canvas/canvas.json");
        assert_eq!(id, "canvas");
        let (path, id) =
            super::canvas_creation_target(&["canvas".to_owned(), "canvas-2".to_owned()])
                .expect("next canvas");
        assert_eq!(path.as_str(), "canvases/canvas-3/canvas.json");
        assert_eq!(id, "canvas-3");
    }

    #[test]
    fn mention_sources_resolve_to_their_navigation_targets() {
        let canvas = super::mention_target(&app::MentionSource::Canvas {
            canvas_id: "scenes/Main.json".to_owned(),
            canvas_name: "Main".to_owned(),
            node_id: "node-1".to_owned(),
            node_name: "Text".to_owned(),
            output_id: None,
            output_name: None,
        });
        match canvas {
            Some(super::MentionTarget::Canvas(path, node)) => {
                assert_eq!(path.as_str(), "scenes/Main.json");
                assert_eq!(node.as_str(), "node-1");
            }
            Some(super::MentionTarget::Asset(_)) | None => {
                panic!("canvas mention must target a node")
            }
        }
        let asset = super::mention_target(&app::MentionSource::Asset {
            path: "images/cover.png".to_owned(),
        });
        match asset {
            Some(super::MentionTarget::Asset(path)) => {
                assert_eq!(path.as_str(), "images/cover.png");
            }
            Some(super::MentionTarget::Canvas(_, _)) | None => {
                panic!("asset mention must target a path")
            }
        }
        assert!(
            super::mention_target(&app::MentionSource::Asset {
                path: String::new(),
            })
            .is_some()
        );
    }

    #[test]
    fn saved_status_flashes_only_within_the_hold_window() {
        let saved_at = Instant::now();
        assert!(super::saved_status_active(Some(saved_at), saved_at));
        assert!(super::saved_status_active(
            Some(saved_at),
            saved_at + Duration::from_millis(1999)
        ));
        assert!(!super::saved_status_active(
            Some(saved_at),
            saved_at + Duration::from_secs(2)
        ));
        assert!(!super::saved_status_active(
            Some(saved_at),
            saved_at + Duration::from_secs(10)
        ));
        assert!(!super::saved_status_active(None, saved_at));
    }

    #[test]
    fn save_badge_settle_ignores_edits_and_expired_saves() {
        let saved_at = Instant::now();
        assert_eq!(
            super::save_badge_settle_delay(false, Some(saved_at), saved_at),
            Some(crate::motion::SAVED_INDICATOR_HOLD)
        );
        assert_eq!(
            super::save_badge_settle_delay(true, Some(saved_at), saved_at),
            None
        );
        assert_eq!(super::save_badge_settle_delay(false, None, saved_at), None);
        assert_eq!(
            super::save_badge_settle_delay(
                false,
                Some(saved_at),
                saved_at + crate::motion::SAVED_INDICATOR_HOLD
            ),
            None
        );
    }

    #[test]
    fn saved_status_highlights_only_a_saved_badge() {
        assert_eq!(
            super::save_status_tone(super::WorkspaceSaveState::Saved, true),
            StatusTone::Success
        );
        assert_eq!(
            super::save_status_tone(super::WorkspaceSaveState::Saved, false),
            StatusTone::Neutral
        );
        assert_eq!(
            super::save_status_tone(super::WorkspaceSaveState::Unsaved, true),
            StatusTone::Warning
        );
        assert_eq!(
            super::save_status_tone(super::WorkspaceSaveState::Saving, true),
            StatusTone::Info
        );
    }

    #[test]
    fn more_menu_offers_version_history_trash_and_studio() {
        assert_eq!(
            WORKSPACE_MORE_ACTIONS,
            [
                WorkspaceMoreAction::VersionHistory,
                WorkspaceMoreAction::Trash,
                WorkspaceMoreAction::CreativeStudio,
            ]
        );
        assert_eq!(
            WORKSPACE_MORE_ACTIONS.map(WorkspaceMoreAction::label_key),
            [
                "project_history.title",
                "project_trash.title",
                "studio.title",
            ]
        );
        assert_eq!(
            WORKSPACE_MORE_ACTIONS.map(WorkspaceMoreAction::icon),
            [
                IconName::Clock,
                concept(Concept::Delete),
                concept(Concept::Video),
            ]
        );
    }

    #[test]
    fn chrome_triggers_select_only_their_own_open_surface() {
        assert!(!workspace_surface_selected(
            WorkspaceChromeSurface::Search,
            false,
            false
        ));
        assert!(workspace_surface_selected(
            WorkspaceChromeSurface::Search,
            true,
            false
        ));
        assert!(!workspace_surface_selected(
            WorkspaceChromeSurface::Search,
            false,
            true
        ));
        assert!(!workspace_surface_selected(
            WorkspaceChromeSurface::MoreMenu,
            false,
            false
        ));
        assert!(workspace_surface_selected(
            WorkspaceChromeSurface::MoreMenu,
            false,
            true
        ));
        assert!(!workspace_surface_selected(
            WorkspaceChromeSurface::MoreMenu,
            true,
            false
        ));
        let source = include_str!("workspace.rs");
        let search_trigger = concat!(
            ".selected(self.chrome_surface_selected(",
            "WorkspaceChromeSurface::Search))"
        );
        let more_trigger = concat!(
            ".selected(self.chrome_surface_selected(",
            "WorkspaceChromeSurface::MoreMenu))"
        );
        assert_eq!(source.matches(search_trigger).count(), 1);
        assert_eq!(source.matches(more_trigger).count(), 1);
    }

    #[test]
    fn sidebar_toggle_buttons_follow_the_stored_panel_state() {
        assert!(workspace_left_open(false, false));
        assert!(!workspace_left_open(true, false));
        assert!(!workspace_left_open(false, true));
        assert!(!workspace_left_open(true, true));
        assert_eq!(
            workspace_panel_toggle(Side::Left, true),
            (
                IconName::PanelLeftClose,
                "workspace.titlebar.collapse_left_panel"
            )
        );
        assert_eq!(
            workspace_panel_toggle(Side::Left, false),
            (
                IconName::PanelLeftOpen,
                "workspace.titlebar.expand_left_panel"
            )
        );
        assert_eq!(
            workspace_panel_toggle(Side::Right, true),
            (
                IconName::PanelRightClose,
                "workspace.titlebar.collapse_right_panel"
            )
        );
        assert_eq!(
            workspace_panel_toggle(Side::Right, false),
            (
                IconName::PanelRightOpen,
                "workspace.titlebar.expand_right_panel"
            )
        );
    }

    #[test]
    fn column_widths_read_the_left_and_right_slots_past_hidden_panels() {
        assert_eq!(
            column_widths(&[px(330.), px(540.), px(530.)]),
            (Some(330.), Some(530.))
        );
        assert_eq!(
            column_widths(&[px(0.), px(630.), px(530.)]),
            (None, Some(530.))
        );
        assert_eq!(
            column_widths(&[px(330.), px(630.), px(0.)]),
            (Some(330.), None)
        );
        assert_eq!(column_widths(&[]), (None, None));
    }

    #[test]
    fn mode_control_keeps_canvas_document_and_split_order() {
        assert_eq!(
            WORKSPACE_MODE_CONTROLS.map(|(mode, _)| mode),
            [CenterMode::Canvas, CenterMode::Document, CenterMode::Split]
        );
        assert_eq!(
            WORKSPACE_MODE_CONTROLS.map(|(_, label)| label),
            [
                "workspace.mode.canvas",
                "workspace.mode.document",
                "workspace.mode.split",
            ]
        );
        let source = include_str!("workspace.rs");
        let selection = concat!("SegmentedControl::new(\"workspace-mode\", ", "self.mode)");
        assert_eq!(source.matches(selection).count(), 1);
    }

    #[test]
    fn save_badge_centers_visible_status_within_reserved_slot() {
        let source = include_str!("workspace.rs");
        assert!(source.contains(".justify_center()"));
        assert!(source.contains(".inset_0()"));
        let start = source
            .find("fn render_save_badge")
            .expect("save badge renderer");
        let end = source[start..]
            .find("fn share")
            .map(|offset| start + offset)
            .expect("save badge renderer end");
        let badge = &source[start..end];
        assert!(badge.contains(".invisible()"));
        assert!(badge.contains("TextStateSwap::new(\"workspace-save-state\""));
        assert!(!badge.contains("workspace-save-state-reserve"));
        assert!(badge.contains(".justify_center()"));
    }

    #[test]
    fn workspace_search_closes_from_panel_or_escape_and_mode_switches() {
        let source = include_str!("workspace.rs");
        assert!(source.contains("CloseSearch"));
        assert!(source.contains("if this.show_search {"));
        assert!(source.contains("workspace.titlebar.run_search_open"));
        assert!(source.contains("&& !self.show_search;"));
    }

    #[test]
    fn split_panes_have_named_headers() {
        let source = include_str!("workspace.rs");
        assert!(source.contains("workspace-split-canvas-header"));
        assert!(source.contains("workspace-split-document-header"));
        assert!(source.contains("split_pane("));
        assert!(source.contains("split_empty_pane("));
    }

    #[test]
    fn workspace_tabs_use_shared_tabs_with_labeled_menu_and_item_suffixes() {
        let source = include_str!("workspace.rs");
        let workspace_tabs = concat!("Tabs::new(\"workspace-", "tabs\")");
        assert_eq!(source.matches(workspace_tabs).count(), 1);
        let right_tabs = concat!("Tabs::new(\"workspace-right-", "tabs\")");
        assert_eq!(source.matches(right_tabs).count(), 1);
        assert!(source.contains(".menu(true)"));
        let menu_label = concat!(".menu_label(t!(\"workspace.tabs.", "more\"))");
        assert!(source.contains(menu_label));
        let tab_item = concat!("TabItem::new(SharedString::from(", "label))");
        assert!(source.contains(tab_item));
        let icon = concat!(".icon(Icon::new(", "icon))");
        assert!(source.contains(icon));
        assert!(source.contains(".suffix("));
        assert!(source.contains(".with_size(ControlSize::Small)"));
        assert!(source.contains(".min_h(layout.workspace_tab_strip_height)"));
        assert!(source.contains(".px(layout.workspace_tab_strip_padding_x)"));
        assert!(source.contains(".gap(layout.workspace_tab_strip_gap)"));
        let helper = concat!("workspace_tab_", "title(");
        assert!(!source.contains(helper));
        let legacy = concat!("tab_", "style(");
        assert!(!source.contains(legacy));
    }

    #[test]
    fn creative_drawer_width_preserves_the_center_minimum() {
        assert_eq!(
            creative_studio_drawer_width(px(460.), px(960.), px(232.), px(0.)),
            px(308.)
        );
        assert_eq!(
            creative_studio_drawer_width(px(460.), px(960.), px(0.), px(0.)),
            px(460.)
        );
        assert_eq!(
            creative_studio_drawer_width(px(460.), px(960.), px(0.), px(320.)),
            px(460.)
        );
        assert_eq!(
            creative_studio_drawer_width(px(460.), px(1280.), px(232.), px(0.)),
            px(460.)
        );
    }

    #[test]
    fn creative_drawer_collapse_tracks_panel_widths_and_restores_when_wide() {
        assert!(creative_drawer_left_collapse_needed(
            px(944.),
            px(232.),
            px(460.)
        ));
        assert!(creative_drawer_left_collapse_needed(
            px(1084.),
            px(232.),
            px(460.)
        ));
        assert!(creative_drawer_left_collapse_needed(
            px(1264.),
            px(420.),
            px(460.)
        ));
        assert!(!creative_drawer_left_collapse_needed(
            px(1264.),
            px(232.),
            px(460.)
        ));
        assert!(!creative_drawer_left_collapse_needed(
            px(944.),
            px(0.),
            px(460.)
        ));
        assert!(!creative_drawer_left_collapse_needed(
            px(1264.),
            px(0.),
            px(460.)
        ));
    }

    #[test]
    fn canvas_overlay_keeps_center_width_when_side_panels_toggle() {
        let available = px(1400.);
        let drawer_inset = px(120.);
        let canvas_overlay = canvas_overlay_active(CenterMode::Canvas, false, false);
        assert!(canvas_overlay);
        assert!(!canvas_overlay_active(CenterMode::Document, false, false));
        assert!(!canvas_overlay_active(CenterMode::Canvas, true, false));
        assert!(!canvas_overlay_active(CenterMode::Canvas, false, true));
        for (show_left, show_right) in [(false, false), (true, false), (false, true), (true, true)] {
            let left = if show_left { 232. } else { 0. };
            let right = if show_right { 400. } else { 0. };
            assert_eq!(
                workspace_center_width(canvas_overlay, available, left, right, drawer_inset),
                available
            );
        }
        assert_eq!(
            workspace_center_width(false, available, 232., 400., drawer_inset),
            px(648.)
        );
    }

    #[test]
    fn creative_drawer_inset_accounts_for_the_visible_right_panel() {
        assert_eq!(
            creative_drawer_inset(true, px(460.), Some(px(400.))),
            px(60.)
        );
        assert_eq!(
            creative_drawer_inset(true, px(460.), Some(px(460.))),
            px(0.)
        );
        assert_eq!(
            creative_drawer_inset(true, px(460.), Some(px(520.))),
            px(0.)
        );
        assert_eq!(creative_drawer_inset(true, px(460.), None), px(460.));
        assert_eq!(
            creative_drawer_inset(false, px(460.), Some(px(400.))),
            px(0.)
        );
    }

    #[test]
    fn workspace_overlays_use_shared_headers_without_child_padding() {
        let source = include_str!("workspace.rs");
        let close_header = concat!(".header(OverlayHeader::", "Close)");
        let title_header = concat!(".header(OverlayHeader::", "Title(");
        let no_header = concat!(".header(OverlayHeader::", "None)");
        let tag_badge = concat!("Tag", "::new()");
        let child_padding = concat!(".p(", "padding)");
        let padded_off = concat!(".padded(", "false)");
        assert_eq!(source.matches(close_header).count(), 1);
        assert_eq!(source.matches(title_header).count(), 3);
        assert_eq!(source.matches(no_header).count(), 1);
        assert_eq!(source.matches(tag_badge).count(), 0);
        assert_eq!(source.matches(child_padding).count(), 0);
        assert_eq!(source.matches(padded_off).count(), 0);
    }

    #[test]
    fn inspector_locate_copy_is_present_and_history_copy_is_gone() {
        let locales = include_str!("../../locales/workspace.yml");
        assert!(locales.contains("workspace.inspector.locate:"));
        assert!(!locales.contains("workspace.titlebar.history:"));
        assert!(!locales.contains("..."));
    }

    #[test]
    fn region_cycling_visits_every_visible_workspace_region() {
        let forward = [
            WorkspaceRegion::LeftPanel,
            WorkspaceRegion::Main,
            WorkspaceRegion::RightPanel,
            WorkspaceRegion::StatusBar,
            WorkspaceRegion::LeftPanel,
        ];
        for pair in forward.windows(2) {
            assert_eq!(pair[0].adjacent(true, true, true), pair[1]);
        }
        let backward = [
            WorkspaceRegion::StatusBar,
            WorkspaceRegion::RightPanel,
            WorkspaceRegion::Main,
            WorkspaceRegion::LeftPanel,
            WorkspaceRegion::StatusBar,
        ];
        for pair in backward.windows(2) {
            assert_eq!(pair[0].adjacent(false, true, true), pair[1]);
        }
        assert_eq!(
            WorkspaceRegion::Main.adjacent(true, false, false),
            WorkspaceRegion::StatusBar
        );
        assert_eq!(
            WorkspaceRegion::StatusBar.adjacent(true, false, true),
            WorkspaceRegion::Main
        );
        assert_eq!(
            WorkspaceRegion::StatusBar.adjacent(true, true, false),
            WorkspaceRegion::LeftPanel
        );
    }

    #[gpui_kit::test]
    fn open_workspace_refits_columns_when_the_window_shrinks_and_grows(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let handle = harness.handle();
        let (shell, window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let prefs = cx.new(|cx| UiPreferences::new(handle, None, cx));
            let mut shell = WorkspaceShell::new(app_state, prefs, window, cx);
            shell.mode = CenterMode::Document;
            shell.layout.left_width = 330.;
            shell.layout.right_width = 530.;
            shell
        });

        for (width, expected, center_width) in [
            (1400., vec![330., 540., 530.], 540.),
            (960., vec![330., 630., 0.], 630.),
            (1400., vec![330., 540., 530.], 540.),
        ] {
            window.update(|window, cx| {
                window.resize(size(px(width), px(800.)));
                window.bounds_changed(cx);
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
                let center = window.find("workspace-center");
                assert_eq!(center.bounds().size.width, px(center_width));
                let shell = shell.read(cx);
                let columns = shell.columns_state.read(cx);
                let sizes = expected.iter().copied().map(px).collect::<Vec<_>>();
                assert_eq!(columns.sizes(), sizes.as_slice());
                assert_eq!(shell.layout.left_width, 330.);
                assert_eq!(shell.layout.right_width, 530.);
            });
        }
        window.update(|window, cx| {
            let split = shell.update(cx, |shell, cx| {
                shell.mode = CenterMode::Split;
                cx.notify();
                shell.split_state.clone()
            });
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
            assert_eq!(split.read(cx).sizes().as_slice(), &[px(270.), px(270.)]);
            split.update(cx, |state, cx| state.resize_panel(0, px(300.), window, cx));
            window.draw(cx).clear(cx);
            assert_eq!(split.read(cx).sizes().as_slice(), &[px(300.), px(240.)]);
            assert_eq!(
                window.find("workspace-center").bounds().size.width,
                px(540.)
            );
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn opening_multiple_project_files_opens_tabs_and_reuses_existing(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let handle = harness.handle();
        let (shell, window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let prefs = cx.new(|cx| UiPreferences::new(handle, None, cx));
            WorkspaceShell::new(app_state, prefs, window, cx)
        });
        let canvas_a = app::WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
        let canvas_b = app::WorkspacePath::parse("canvases/story/canvas.json").expect("canvas path");
        let document_c = app::WorkspacePath::parse("docs/script.md").expect("document path");
        window.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.open_project_file(canvas_a.clone(), window, cx);
                shell.open_project_file(canvas_b.clone(), window, cx);
                shell.open_project_file(document_c.clone(), window, cx);
                let targets = shell
                    .tabs()
                    .tabs()
                    .iter()
                    .map(|tab| tab.target.clone())
                    .collect::<Vec<_>>();
                assert_eq!(
                    targets,
                    vec![
                        WorkspaceTabTarget::Canvas(canvas_a.clone()),
                        WorkspaceTabTarget::Canvas(canvas_b.clone()),
                        WorkspaceTabTarget::Document(document_c.clone()),
                    ]
                );
                assert!(shell.tabs().tabs().iter().all(|tab| tab.pinned));
                assert_eq!(
                    shell.tabs().active_target(),
                    Some(&WorkspaceTabTarget::Document(document_c))
                );
                assert_eq!(shell.mode, CenterMode::Document);

                shell.open_project_file(canvas_a.clone(), window, cx);
                assert_eq!(shell.tabs().len(), 3);
                assert_eq!(
                    shell.tabs().active_target(),
                    Some(&WorkspaceTabTarget::Canvas(canvas_a))
                );
                assert_eq!(shell.mode, CenterMode::Canvas);
            });
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn set_mode_clears_search_and_opens_target_tab(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let handle = harness.handle();
        let (shell, window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let prefs = cx.new(|cx| UiPreferences::new(handle, None, cx));
            WorkspaceShell::new(app_state, prefs, window, cx)
        });
        window.update(|_, cx| {
            shell.update(cx, |shell, cx| {
                shell.show_search = true;
                let canvas = app::WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
                shell.canvas_path = Some(canvas);
                shell.set_mode(CenterMode::Canvas, cx);
                assert!(!shell.show_search);
                assert_eq!(
                    shell
                        .tabs()
                        .active_target()
                        .map(|target| target.path().as_str()),
                    Some("canvases/main/canvas.json")
                );
            });
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn compact_side_panel_opens_only_when_the_user_toggles_it(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let handle = harness.handle();
        let (shell, window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let prefs = cx.new(|cx| UiPreferences::new(handle, None, cx));
            WorkspaceShell::new(app_state, prefs, window, cx)
        });

        window.update(|window, cx| {
            window.resize(size(px(960.), px(800.)));
            window.bounds_changed(cx);
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
            assert!(window.try_find("workspace-left-overlay").is_none());
            assert_eq!(
                window.find("workspace-center").bounds().size.width,
                px(728.)
            );
            shell.update(cx, |shell, cx| shell.toggle_left_panel(cx));
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
            assert_eq!(
                window.find("workspace-center").bounds().size.width,
                px(960.)
            );
            shell.update(cx, |shell, cx| shell.toggle_left_panel(cx));
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
            assert_eq!(
                window.find("workspace-center").bounds().size.width,
                px(728.)
            );
            shell.update(cx, |shell, cx| shell.toggle_right_panel(cx));
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
            assert_eq!(
                window.find("workspace-center").bounds().size.width,
                px(640.)
            );
            shell.update(cx, |shell, cx| shell.toggle_right_panel(cx));
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
            shell.update(cx, |shell, cx| shell.toggle_left_panel(cx));
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
            assert_eq!(
                window.find("workspace-center").bounds().size.width,
                px(960.)
            );
            shell.update(cx, |shell, cx| shell.toggle_right_panel(cx));
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
            shell.update(cx, |shell, cx| shell.toggle_left_panel(cx));
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
            assert!(window.try_find("workspace-left-overlay").is_some());
            shell.update(cx, |shell, cx| {
                shell.toggle_left_panel(cx);
                shell.right_tab = WorkspaceRightTab::Inspector;
                shell.layout.right_collapsed = false;
                shell.compact_right_open = true;
                shell.reset_columns(cx);
            });
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
            assert_eq!(
                window.find("workspace-center").bounds().size.width,
                px(640.)
            );
            shell.update(cx, |shell, cx| shell.toggle_right_panel(cx));
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
            assert_eq!(
                window.find("workspace-center").bounds().size.width,
                px(728.)
            );
            assert_eq!(
                shell.read(cx).columns_state.read(cx).sizes().as_slice(),
                &[px(232.), px(728.), px(0.)]
            );
        });

        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn editor_bold_shortcut_does_not_toggle_the_left_panel(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
            let (keystrokes, context, action) = super::workspace_key_bindings()
                .into_iter()
                .find(|(keystrokes, _, _)| *keystrokes == "secondary-b")
                .expect("left panel binding");
            let context = context.map(|source| {
                Rc::new(
                    gpui_kit::KeyBindingContextPredicate::parse(source).expect("panel key context"),
                )
            });
            let binding = KeyBinding::load(keystrokes, action, context, false, None, cx)
                .expect("panel binding");
            cx.bind_keys([binding]);
        });
        let toggles = Rc::new(Cell::new(0_u32));
        let (probe, window) = cx.add_window_view(|window, cx| {
            let editor = RichTextEditor::open("Hello\n", window, cx).expect("editor opens");
            ShortcutProbe {
                editor,
                host_focus: cx.focus_handle(),
                toggles: toggles.clone(),
            }
        });
        window.update(|window, cx| {
            window.resize(size(px(600.), px(400.)));
            window.bounds_changed(cx);
        });
        window.update(|window, cx| {
            let _ = window.draw(cx);
        });
        let editor_bounds = window.update(|window, _| window.find("rich-text-editor").bounds());
        let editor_focus = window.update(|_, cx| probe.read(cx).editor.read(cx).focus_handle(cx));
        window.simulate_click(editor_bounds.center(), gpui_kit::Modifiers::default());
        window.run_until_parked();
        assert!(window.update(|window, cx| window.focused(cx) == Some(editor_focus.clone())));
        let secondary = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        let bold = format!("{secondary}-b");
        window.simulate_keystrokes(&format!("{secondary}-a"));
        window.run_until_parked();
        window.simulate_keystrokes(&bold);
        window.run_until_parked();
        assert_eq!(toggles.get(), 0);
        let source = window.update(|_, cx| {
            probe
                .read(cx)
                .editor
                .read(cx)
                .edited_source()
                .map(str::to_string)
        });
        assert_eq!(source, Some("**Hello**\n".to_string()));
        window.update(|window, cx| {
            let host_focus = probe.read(cx).host_focus.clone();
            window.focus(&host_focus, cx);
        });
        window.update(|window, cx| {
            let _ = window.draw(cx);
        });
        assert!(window.update(|window, cx| {
            window.focused(cx) == Some(probe.read(cx).host_focus.clone())
        }));
        window.simulate_keystrokes(&bold);
        window.run_until_parked();
        assert_eq!(toggles.get(), 1);
    }

    #[test]
    fn rich_text_editor_focus_blocks_left_panel_toggle() {
        let editor = [gpui_kit::KeyContext::parse("RichTextEditor").expect("context")];
        let canvas = [gpui_kit::KeyContext::parse("Canvas").expect("context")];
        assert!(super::rich_text_editor_focused(&editor));
        assert!(!super::rich_text_editor_focused(&canvas));
        assert!(!super::rich_text_editor_focused(&[]));
    }

    #[gpui_kit::test]
    fn opening_the_canvas_inspector_reveals_and_selects_the_node(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let handle = harness.handle();
        let (shell, window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let prefs = cx.new(|cx| UiPreferences::new(handle, None, cx));
            WorkspaceShell::new(app_state, prefs, window, cx)
        });
        window.update(|window, cx| {
            shell.update(cx, |shell, _| shell.layout.right_collapsed = true);
            assert!(shell.read(cx).layout.right_collapsed);
            shell.update(cx, |shell, cx| {
                shell.open_inspector("shot", window, cx);
            });
            assert!(!shell.read(cx).layout.right_collapsed);
            assert_eq!(
                shell.read(cx).inspector_selection(cx).as_deref(),
                Some("shot")
            );
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn workspace_home_button_emits_navigate_home(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
            cx.set_reduce_motion(true);
        });
        let handle = harness.handle();
        let events = Rc::new(RefCell::new(Vec::new()));
        let shell_slot = Rc::new(RefCell::new(None));
        let slot = shell_slot.clone();
        let (_, window) = cx.add_window_view(move |window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let prefs = cx.new(|cx| UiPreferences::new(handle.clone(), None, cx));
            let shell = cx.new(|cx| WorkspaceShell::new(app_state, prefs, window, cx));
            *slot.borrow_mut() = Some(shell.clone());
            gpui_kit::component::Root::new(shell, window, cx)
        });
        let shell = shell_slot
            .borrow_mut()
            .take()
            .expect("workspace shell entity");
        let sink = events.clone();
        let _subscription = window.update(|_, cx| {
            cx.subscribe(&shell, move |_, event: &Navigate, _| {
                sink.borrow_mut().push(event.0);
            })
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("workspace-home").role(), Some(Role::Button));
            window.click("workspace-home", cx);
        });
        window.run_until_parked();
        assert_eq!(events.borrow().as_slice(), &[Route::Home]);
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn workspace_project_switcher_lists_projects_and_switches_without_navigating_current(
        cx: &mut TestAppContext,
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
            cx.set_reduce_motion(true);
        });
        let handle = harness.handle();
        let first_directory = harness
            .data_directory()
            .join("project")
            .with_file_name("workspace-switcher-first");
        std::fs::create_dir_all(&first_directory).expect("first project directory");
        let first_directory =
            std::fs::canonicalize(&first_directory).expect("canonical first project directory");
        let second_directory = harness
            .data_directory()
            .join("project")
            .with_file_name("workspace-switcher-second");
        std::fs::create_dir_all(&second_directory).expect("second project directory");
        let second_directory =
            std::fs::canonicalize(&second_directory).expect("canonical second project directory");
        runtime
            .block_on(handle.create_semantic_project(app::NewSemanticProject::new(
                first_directory.clone(),
                "First Project",
            )))
            .expect("create first project");
        runtime
            .block_on(handle.create_semantic_project(app::NewSemanticProject::new(
                second_directory.clone(),
                "Second Project",
            )))
            .expect("create second project");
        runtime
            .block_on(
                handle.open_semantic_project(app::ProjectLocation::new(first_directory.clone())),
            )
            .expect("open first project");
        let events = Rc::new(RefCell::new(Vec::new()));
        let shell_slot = Rc::new(RefCell::new(None));
        let slot = shell_slot.clone();
        let handle_for_window = handle.clone();
        let (_, window) = cx.add_window_view(move |window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle_for_window.clone(), cx));
            let prefs = cx.new(|cx| UiPreferences::new(handle_for_window.clone(), None, cx));
            let shell = cx.new(|cx| WorkspaceShell::new(app_state, prefs, window, cx));
            *slot.borrow_mut() = Some(shell.clone());
            gpui_kit::component::Root::new(shell, window, cx)
        });
        window.update(|window, _| window.activate_window());
        let shell = shell_slot
            .borrow_mut()
            .take()
            .expect("workspace shell entity");
        let sink = events.clone();
        let _subscription = window.update(|_, cx| {
            cx.subscribe(&shell, move |_, event: &Navigate, _| {
                sink.borrow_mut().push(event.0);
            })
        });
        wait_until(&runtime, window, "workspace projects loaded", |window| {
            window.update(|_, cx| shell.read(cx).app_state.read(cx).projects().len() == 2)
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            let trigger = window.find("workspace-project-switcher");
            assert_eq!(trigger.role(), Some(Role::Button));
            assert!(
                trigger
                    .label()
                    .is_some_and(|label| label.contains("First Project"))
            );
            window.click("workspace-project-switcher", cx);
        });
        window.run_until_parked();
        let new_project_label = t!("workspace.titlebar.new_project").into_owned();
        let all_projects_label = t!("workspace.titlebar.all_projects").into_owned();
        window.update(|window, cx| {
            window.render_frame(cx);
            let menu = window.within("popup-menu");
            assert!(menu.try_find_by_label("First Project").is_some());
            assert!(menu.try_find_by_label("Second Project").is_some());
            assert_eq!(menu.find_by_label("First Project").checked(), Some(true));
            assert_ne!(menu.find_by_label("Second Project").checked(), Some(true));
            assert!(menu.try_find_by_label(&new_project_label).is_some());
            assert!(menu.try_find_by_label(&all_projects_label).is_some());
        });
        click_menu_item(window, "First Project");
        window.update(|_, cx| {
            assert!(events.borrow().is_empty());
            assert_eq!(
                shell
                    .read(cx)
                    .app_state
                    .read(cx)
                    .project()
                    .map(|project| project.directory().to_path_buf())
                    .as_deref(),
                Some(first_directory.as_path())
            );
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("workspace-project-switcher", cx);
        });
        window.run_until_parked();
        click_menu_item(window, &all_projects_label);
        window.update(|_, cx| {
            assert_eq!(events.borrow().as_slice(), &[Route::Projects]);
            assert!(!shell.read(cx).project_switcher_open);
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("workspace-project-switcher", cx);
        });
        window.run_until_parked();
        click_menu_item(window, "Second Project");
        wait_until(&runtime, window, "workspace project switched", |window| {
            window.update(|_, cx| {
                shell
                    .read(cx)
                    .app_state
                    .read(cx)
                    .project()
                    .is_some_and(|project| project.directory() == second_directory.as_path())
                    && shell.read(cx).active_project_key.as_deref()
                        == Some(second_directory.to_string_lossy().as_ref())
                    && events
                        .borrow()
                        .iter()
                        .any(|route| *route == Route::Workspace)
            })
        });
        window.update(|_, cx| {
            assert_eq!(
                events.borrow().as_slice(),
                &[Route::Projects, Route::Workspace]
            );
            assert_eq!(
                shell
                    .read(cx)
                    .app_state
                    .read(cx)
                    .project()
                    .map(|project| project.name().to_owned())
                    .as_deref(),
                Some("Second Project")
            );
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }
}
