use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::base::{Side, h_flex, v_flex};
use gpui_kit::component::Size as ControlSize;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu};
use gpui_kit::component::resizable::ResizableState;
use gpui_kit::component::{Disableable, Icon, Selectable, Sizable, WindowExt as _};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use project_model::{FilmClip, FilmTimeline, MissingVideoShot, order_shot_symbols};
use rust_i18n::t;
use theme::{AppTheme, SharedAppTheme, TypographyRole};

use crate::agent::panel::{AgentPanel, LocateMention, LocateReference, OpenSkill};
use crate::assets::{EmptyArtScene, empty_art_path};
use crate::canvas::CanvasInsets;
use crate::canvas::inline_prompt::{CanvasInlinePromptPanel, InlinePromptEvent};
use crate::canvas::nodes::semantic::{
    ProjectionPurpose, SemanticCanvasEvent, SemanticCanvasPanel, SemanticCard,
    SemanticInspectorTarget, media_preview_path,
};
use crate::canvas::run_bar::RunBarPhase;
use crate::design::icons::{Concept, concept};
use crate::design::media::audio::MiniPlayer;
use crate::design::media::frame::{MediaItem, MediaSource, RevealTarget};
use crate::design::media::viewer::ViewerOpenResult;
use crate::design::split::{PanelFit, fit_panels};
use crate::design::toast::Toast;
use crate::design::{
    AppMenu, AppMenuItem, AppSplit, ArtTone, CountBadge, EmptyState, EmptyStateVariant,
    GenerativeArt, IconButton, OverlayHeader, OverlayPanel, SegmentedControl, SegmentedItem,
    SelectTrigger, SelectTriggerVariant, SplitPanel, StatusDot, StatusTone, TabItem, Tabs,
    TabsVariant, TaskCenterPopover, TextStateSwap, action_button, scaled, selected_control,
    typography,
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
use crate::shell::root::{Navigate, Route, SettingsSection};
use crate::snapshot::{SnapshotFixture, SnapshotOverlay};
use crate::state::{AppState, AppStateEvent, ErrorCenter, UiPreferences, WorkspaceLayoutState};
use crate::workspace::assemble_film::{AssembleFilmState, title_card_placement};
use crate::workspace::assemble_film_view::{
    AssembleFilmEvent, AssembleFilmPanel, subtitle_timing_label,
};
use crate::workspace::file_tree::{
    DeleteEntry, FileTreeEvent, LeftSidebarPanel, RenameEntry, is_canvas_path,
};
use crate::workspace::project_history::ProjectHistoryPanel;
use crate::workspace::project_trash::ProjectTrashPanel;
use crate::workspace::seam_review::{SeamReview, SeamReviewEvent, open_seam_review_dialog};
use crate::workspace::search::{CloseSearch, OpenSearchDocument, ProjectSearchPanel};
use crate::workspace::semantic_inspector::{SemanticInspector, SemanticInspectorEvent};
use crate::workspace::semantic_library::{
    BeginEntityCreation, SemanticLibrary, SemanticLibraryEvent,
};
use crate::workspace::tabs::{
    CenterMode, TabStripModel, WorkspaceTabTarget, rekey_path, tab_labels,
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
        ToggleAssembleFilm,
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
        ("secondary-shift-s", None, Box::new(ToggleAssembleFilm)),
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
const TRASH_PANEL_WIDTH: f32 = 560.0;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WorkspaceRunScope {
    None,
    All,
    Selected,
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
    AssembleFilm,
    Share,
}

const WORKSPACE_MORE_ACTIONS: [WorkspaceMoreAction; 3] = [
    WorkspaceMoreAction::VersionHistory,
    WorkspaceMoreAction::Trash,
    WorkspaceMoreAction::AssembleFilm,
];

const WORKSPACE_COMPACT_MORE_ACTIONS: [WorkspaceMoreAction; 4] = [
    WorkspaceMoreAction::VersionHistory,
    WorkspaceMoreAction::Trash,
    WorkspaceMoreAction::AssembleFilm,
    WorkspaceMoreAction::Share,
];

impl WorkspaceMoreAction {
    fn label_key(self) -> &'static str {
        match self {
            WorkspaceMoreAction::VersionHistory => "project_history.title",
            WorkspaceMoreAction::Trash => "project_trash.title",
            WorkspaceMoreAction::AssembleFilm => "assemble_film.title",
            WorkspaceMoreAction::Share => "workspace.titlebar.share",
        }
    }

    fn icon(self) -> IconName {
        match self {
            WorkspaceMoreAction::VersionHistory => concept(Concept::History),
            WorkspaceMoreAction::Trash => concept(Concept::Delete),
            WorkspaceMoreAction::AssembleFilm => concept(Concept::Video),
            WorkspaceMoreAction::Share => concept(Concept::Share),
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
    window_active: bool,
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
    assemble_film: Entity<AssembleFilmPanel>,
    inline_prompt: Entity<CanvasInlinePromptPanel>,
    template_preview: Entity<TemplatePreviewPanel>,
    history_open: bool,
    trash_open: bool,
    trash_pressed_open: bool,
    template_preview_open: bool,
    compact_left_visible: bool,
    compact_left_overlay: bool,
    compact_right_open: bool,
    library_overlay: bool,
    left_auto_collapsed: bool,
    assemble_film_collapsed_left: bool,
    snapshot_assemble_film_locked: bool,
    library_width: f32,
    right_tab: WorkspaceRightTab,
    local_state: Option<app::ProjectLocalState>,
    active_project_key: Option<String>,
    region: WorkspaceRegion,
    left_focus: FocusHandle,
    main_focus: FocusHandle,
    right_focus: FocusHandle,
    status_focus: FocusHandle,
    search_trigger_focus: FocusHandle,
    show_search: bool,
    search_previous_focus: Option<WeakFocusHandle>,
    more_menu_open: bool,
    project_switcher_open: bool,
    error: Option<app::AppError>,
    save_badge_settle: Option<Task<()>>,
    project_switch_task: Option<Task<()>>,
    local_state_generation: u64,
    local_state_saving: bool,
    pending_local_state: Vec<PendingLocalStateUpdate>,
    assemble_film_generation: u64,
    assemble_film_snapshot_version: Option<u64>,
    mini_player_visible: bool,
    trash_count: usize,
    trash_count_generation: u64,
    status_nodes_edges_cache: Option<StatusNodesEdgesCache>,
    observed_run_chrome: Option<(WorkspaceRunScope, bool)>,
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
        let assemble_film = cx.new(|cx| AssembleFilmPanel::new(app_state.clone(), cx));
        let inline_prompt = cx.new(|cx| CanvasInlinePromptPanel::new(window, cx));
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
            window_active: window.is_window_active() && window.is_visible(),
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
            assemble_film,
            inline_prompt,
            template_preview,
            history_open: false,
            trash_open: false,
            trash_pressed_open: false,
            template_preview_open: false,
            compact_left_visible: true,
            compact_left_overlay: false,
            compact_right_open: false,
            library_overlay: false,
            left_auto_collapsed: false,
            assemble_film_collapsed_left: false,
            snapshot_assemble_film_locked: false,
            library_width: LIBRARY_WIDTH_DEFAULT,
            right_tab: WorkspaceRightTab::Assistant,
            local_state: None,
            active_project_key: None,
            region: WorkspaceRegion::Main,
            left_focus: cx.focus_handle(),
            main_focus: cx.focus_handle(),
            right_focus: cx.focus_handle(),
            status_focus: cx.focus_handle(),
            search_trigger_focus: cx.focus_handle(),
            show_search: false,
            search_previous_focus: None,
            more_menu_open: false,
            project_switcher_open: false,
            error: None,
            save_badge_settle: None,
            project_switch_task: None,
            local_state_generation: 0,
            local_state_saving: false,
            pending_local_state: Vec::new(),
            assemble_film_generation: 0,
            assemble_film_snapshot_version: None,
            mini_player_visible,
            trash_count: 0,
            trash_count_generation: 0,
            status_nodes_edges_cache: None,
            observed_run_chrome: None,
            _new_project_dialog: None,
            _subscriptions: Vec::new(),
        };
        let state_subscription = cx.subscribe_in(
            &app_state,
            window,
            |this, _, event: &AppStateEvent, window, cx| {
                if matches!(event, AppStateEvent::ProjectChanged) {
                    this.refresh_project(cx);
                    this.open_pending_generation_node(window, cx);
                } else if matches!(event, AppStateEvent::SnapshotReplaced) {
                    this.refresh_project(cx);
                }
                if matches!(event, AppStateEvent::OpenGenerationNode) {
                    this.open_pending_generation_node(window, cx);
                }
                if matches!(
                    event,
                    AppStateEvent::SnapshotReplaced | AppStateEvent::DocumentChanged
                ) {
                    this.arm_save_badge_settle(cx);
                }
                if matches!(event, AppStateEvent::TrashChanged) {
                    this.refresh_trash_count(true, cx);
                }
            },
        );
        shell._subscriptions.push(state_subscription);
        shell
            ._subscriptions
            .push(cx.observe(&app_state, |this, app_state, cx| {
                let version = app_state.read(cx).semantic_snapshot_version();
                if version != this.assemble_film_snapshot_version {
                    this.refresh_assemble_film(cx);
                }
            }));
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
                            let request =
                                app::SemanticScratchMove::new(epoch, node, path.clone(), at);
                            handle
                                .move_semantic_scratch_node_to_canvas(request, Default::default())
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
                                workspace.inspector.update(cx, |inspector, cx| {
                                    inspector.scratch_generation_moved(cx);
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
                SemanticInspectorEvent::OpenTrash => {
                    this.open_trash(window, cx);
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
                    this.sync_assemble_film_left_collapse(cx);
                    this.reset_columns(cx);
                    cx.notify();
                }
                SemanticInspectorEvent::OpenFfmpegSettings => {
                    cx.emit(Navigate(Route::Settings(SettingsSection::Plugins)));
                }
                SemanticInspectorEvent::InspectSeams { node } => {
                    this.open_seam_review(node.clone(), window, cx);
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
                this.clear_search_focus_return();
                this.sync_assemble_film_left_collapse(cx);
                cx.notify();
            },
        );
        shell._subscriptions.push(search_subscription);
        let search_close_subscription = cx.subscribe_in(
            &search_for_subscription,
            window,
            |this, _, _: &CloseSearch, window, cx| {
                this.dismiss_search(window, cx);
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
                if let Err(diagnostic) =
                    this.jump_to_reference_in_scope(event.source(), event.scope(), window, cx)
                {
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
        let assemble_film_subscription = cx.subscribe_in(
            &shell.assemble_film,
            window,
            |this, _, event: &AssembleFilmEvent, window, cx| {
                this.handle_assemble_film_event(event, window, cx);
            },
        );
        shell._subscriptions.push(assemble_film_subscription);
        shell._subscriptions.push(cx.observe_in(
            &shell.assemble_film,
            window,
            |this, panel, window, cx| {
                panel.update(cx, |panel, cx| panel.sync_panel_state(window, cx));
                this.sync_assemble_film_left_collapse(cx);
                cx.notify();
            },
        ));
        let inline_prompt_subscription = cx.subscribe_in(
            &shell.inline_prompt,
            window,
            |this, _, event: &InlinePromptEvent, _, cx| {
                this.handle_inline_prompt_event(event, cx);
            },
        );
        shell._subscriptions.push(inline_prompt_subscription);
        shell._subscriptions.push(cx.observe_in(
            &shell.inline_prompt,
            window,
            |_, panel, window, cx| {
                panel.update(cx, |panel, cx| panel.sync_panel_state(window, cx));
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
                    this.sync_assemble_film_left_collapse(cx);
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
        let workspace = cx.weak_entity();
        let workspace_path = workspace.clone();
        shell.trash.update(cx, |trash, cx| {
            trash.set_focus_node_handler(move |node, window, cx| {
                if let Some(workspace) = workspace.upgrade() {
                    workspace.update(cx, |workspace, cx| {
                        workspace.focus_restored_node(node.clone(), window, cx);
                    });
                }
            });
            trash.set_focus_path_handler(move |path, window, cx| {
                if let Some(workspace) = workspace_path.upgrade() {
                    workspace.update(cx, |workspace, cx| {
                        workspace.focus_restored_path(path.clone(), window, cx);
                    });
                }
            });
            cx.notify();
        });
        shell
            ._subscriptions
            .push(cx.observe_window_activation(window, |this, window, cx| {
                this.set_window_active(window.is_window_active() && window.is_visible(), cx);
            }));
        shell
            ._subscriptions
            .push(cx.observe_window_visibility(window, |this, _, window, cx| {
                this.set_window_active(window.is_window_active() && window.is_visible(), cx);
            }));
        shell.refresh_project(cx);
        shell.open_pending_generation_node(window, cx);
        shell
    }

    fn set_window_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.window_active == active {
            return;
        }
        self.window_active = active;
        if let Some(canvas) = self.semantic_canvas.clone() {
            canvas.update(cx, |canvas, cx| canvas.set_window_active(active, cx));
        }
    }

    fn refresh_project(&mut self, cx: &mut Context<Self>) {
        let project_key = self.project_key(cx);
        if project_key != self.active_project_key {
            self.active_project_key = project_key.clone();
            self.trash_count = 0;
            self.refresh_trash_count(false, cx);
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
            self.status_nodes_edges_cache = None;
            self.tabs = TabStripModel::new();
            self.mode = CenterMode::Canvas;
            self.library_overlay = false;
            self.left_auto_collapsed = false;
            self.assemble_film_collapsed_left = false;
            self.template_preview_open = false;
            self.template_preview
                .update(cx, |panel, cx| panel.clear(cx));
            self.left
                .update(cx, |left, cx| left.set_previewed_template(None, cx));
            self.snapshot_assemble_film_locked = false;
            self.assemble_film
                .update(cx, |panel, cx| panel.reset_project_state(cx));
            self.inline_prompt
                .update(cx, |panel, cx| panel.reset_project_state(cx));
            self.show_search = false;
            self.clear_search_focus_return();
            self.local_state = None;
            self.local_state_generation = self.local_state_generation.wrapping_add(1);
            self.local_state_saving = false;
            self.pending_local_state.clear();
            self.assemble_film_generation = self.assemble_film_generation.wrapping_add(1);
            self.app_state
                .update(cx, |state, cx| state.set_active_canvas(None, cx));
        }
        if self.local_state.is_none() {
            self.local_state = self.app_state.read(cx).local_project_state();
        }
        if self.assemble_film.read(cx).is_open() {
            self.refresh_assemble_film(cx);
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
            self.status_nodes_edges_cache = None;
            self.tabs = TabStripModel::new();
            self.template_preview_open = false;
            self.template_preview
                .update(cx, |panel, cx| panel.clear(cx));
            self.left
                .update(cx, |left, cx| left.set_previewed_template(None, cx));
            self.show_search = false;
            self.clear_search_focus_return();
            self.local_state_generation = self.local_state_generation.wrapping_add(1);
            self.local_state_saving = false;
            self.pending_local_state.clear();
            self.app_state
                .update(cx, |state, cx| state.set_active_canvas(None, cx));
            self.sync_file_tree_tab(cx);
            self.sync_assemble_film_left_collapse(cx);
            return;
        }
        if let Some(path) = self.canvas_path.clone() {
            self.app_state
                .update(cx, |state, cx| state.set_active_canvas(Some(path), cx));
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
                    let entries = match handle.list_project_entries(&directory).await {
                        Ok(entries) => entries,
                        Err(error) => {
                            logging::warn!(
                                error.code = %error.code(),
                                "workspace canvas discovery failed to list directory"
                            );
                            if load_error.is_none() {
                                load_error = Some(error);
                            }
                            continue;
                        }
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
        panel.update(cx, |panel, cx| {
            panel.attach_preferences(prefs, cx);
            panel.set_window_active(self.window_active, cx);
        });
        let subscription = subscribe_canvas_events(&panel, cx);
        let observation = cx.observe(&panel, |this, _, cx| {
            this.refresh_status_nodes_edges_cache(cx);
            this.sync_inspector_canvas(cx);
            this.refresh_assemble_film(cx);
            this.sync_run_chrome(cx);
        });
        let canvas_observation =
            cx.observe(&panel, |this, _, cx| this.sync_inspector_canvas_media(cx));
        self.observed_run_chrome = None;
        self.semantic_canvas = Some(panel);
        self.sync_assemble_film_left_collapse(cx);
        self.refresh_assemble_film(cx);
        self.refresh_status_nodes_edges_cache(cx);
        self.canvas_observation = Some(observation);
        self.sync_inspector_run_bar(cx);
        self.sync_inspector_canvas(cx);
        self.canvas_media_observation = Some(canvas_observation);
        self.canvas_subscription = Some(subscription);
        self.canvas_path = Some(path.clone());
        self.app_state.update(cx, |state, cx| {
            state.set_active_canvas(Some(path.clone()), cx)
        });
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
        self.sync_assemble_film_left_collapse(cx);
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
        self.sync_assemble_film_left_collapse(cx);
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
        self.sync_assemble_film_left_collapse(cx);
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
        if self.assemble_film.read(cx).is_open() && self.assemble_film_left_collapse_needed(cx) {
            self.snapshot_assemble_film_locked = false;
            self.assemble_film
                .update(cx, |panel, cx| panel.close_panel(cx));
            self.assemble_film_collapsed_left = false;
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
            self.sync_assemble_film_left_collapse(cx);
            self.reset_columns(cx);
            return;
        }
        if self.is_compact() {
            self.library_overlay = false;
            self.compact_right_open = !self.compact_right_open;
            if !self.compact_right_open {
                self.compact_left_overlay = false;
            }
            self.sync_assemble_film_left_collapse(cx);
            self.reset_columns(cx);
            return;
        }
        self.layout.right_collapsed = !self.layout.right_collapsed;
        self.persist_layout(cx);
        self.sync_assemble_film_left_collapse(cx);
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
        self.sync_assemble_film_left_collapse(cx);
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
        self.sync_assemble_film_left_collapse(cx);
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
        self.sync_assemble_film_left_collapse(cx);
        result
    }

    fn snapshot_apply_fixture_inner(
        &mut self,
        fixture: SnapshotFixture,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<bool, String> {
        self.show_search = false;
        self.clear_search_focus_return();
        if !matches!(fixture, SnapshotFixture::AssembleFilm) {
            self.snapshot_assemble_film_locked = false;
        }
        self.assemble_film
            .update(cx, |panel, cx| panel.close_panel(cx));
        let assistant = matches!(
            fixture,
            SnapshotFixture::AssistantPanel
                | SnapshotFixture::AssistantHistory
                | SnapshotFixture::AssistantReferences
                | SnapshotFixture::AssistantThinkingTools
                | SnapshotFixture::AssistantApprovalQuestion
                | SnapshotFixture::AssistantPatchApproval
                | SnapshotFixture::AssistantStructuredQuestion
                | SnapshotFixture::AssistantPluginCommands
                | SnapshotFixture::AssistantPluginProcessing
                | SnapshotFixture::AssistantPluginTranscript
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
            SnapshotFixture::AssistantReferences => {
                self.layout.right_width = RIGHT_WIDTH_MIN;
                self.layout.right_collapsed = false;
                self.right_tab = WorkspaceRightTab::Assistant;
                let canvas_path = app::WorkspacePath::parse("canvases/ep01/canvas.json")
                    .map_err(|error| format!("invalid snapshot canvas path: {error:?}"))?;
                self.open_target(WorkspaceTabTarget::Canvas(canvas_path), window, cx);
                self.reset_columns(cx);
                self.agent
                    .update(cx, |agent, cx| agent.snapshot_seed_references(window, cx));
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
            SnapshotFixture::AssistantPatchApproval => {
                self.right_tab = WorkspaceRightTab::Assistant;
                self.layout.right_collapsed = false;
                self.agent.update(cx, |agent, cx| {
                    agent.snapshot_seed_patch_approval(window, cx)
                });
                cx.notify();
                Ok(true)
            }
            SnapshotFixture::AssistantStructuredQuestion => {
                self.right_tab = WorkspaceRightTab::Assistant;
                self.layout.right_collapsed = false;
                self.agent.update(cx, |agent, cx| {
                    agent.snapshot_seed_structured_question(window, cx)
                });
                cx.notify();
                Ok(true)
            }
            SnapshotFixture::AssistantPluginCommands => {
                self.right_tab = WorkspaceRightTab::Assistant;
                self.layout.right_collapsed = false;
                self.agent.update(cx, |agent, cx| {
                    agent.snapshot_seed_plugin_commands(window, cx)
                });
                cx.notify();
                Ok(true)
            }
            SnapshotFixture::AssistantPluginProcessing => {
                self.right_tab = WorkspaceRightTab::Assistant;
                self.layout.right_collapsed = false;
                self.agent.update(cx, |agent, cx| {
                    agent.snapshot_seed_plugin_processing(window, cx)
                });
                cx.notify();
                Ok(true)
            }
            SnapshotFixture::AssistantPluginTranscript => {
                self.right_tab = WorkspaceRightTab::Assistant;
                self.layout.right_collapsed = false;
                self.agent.update(cx, |agent, cx| {
                    agent.snapshot_seed_plugin_transcript(window, cx)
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
                self.open_search(window, cx);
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
            SnapshotFixture::AssembleFilm => {
                if self.app_state.read(cx).semantic_snapshot().is_none()
                    || self.semantic_canvas.is_none()
                {
                    return Ok(false);
                }
                self.snapshot_assemble_film_locked = true;
                let timeline = FilmTimeline {
                    fps: 24,
                    width: 1920,
                    height: 1080,
                    clips: vec![
                        FilmClip {
                            order: 0,
                            node_id: "shot_a".to_owned(),
                            title: "雨夜推门".to_owned(),
                            visual_path: "media/outputs/shot-a.mp4".to_owned(),
                            duration_ms: Some(4_200),
                            ..Default::default()
                        },
                        FilmClip {
                            order: 1,
                            node_id: "shot_b".to_owned(),
                            title: "客栈灯影".to_owned(),
                            visual_path: "media/outputs/shot-b.mp4".to_owned(),
                            duration_ms: Some(3_600),
                            ..Default::default()
                        },
                    ],
                    missing_video: vec![MissingVideoShot {
                        node_id: "shot_c".to_owned(),
                        title: "回头特写".to_owned(),
                    }],
                    total_duration_ms: 7_800,
                };
                self.assemble_film.update(cx, |panel, cx| {
                    panel.open_panel(cx);
                    panel.state_mut().timeline = Some(timeline);
                    cx.notify();
                });
                self.sync_assemble_film_left_collapse(cx);
                cx.notify();
                Ok(true)
            }
        }
    }

    pub(crate) fn snapshot_open_plugin_tool_approval(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let compact_right_open = self.is_compact();
        if self.compact_right_open != compact_right_open {
            self.compact_right_open = compact_right_open;
            self.reset_columns(cx);
        }
        self.right_tab = WorkspaceRightTab::Assistant;
        self.layout.right_collapsed = false;
        self.agent.update(cx, |agent, cx| {
            agent.snapshot_seed_plugin_tool_approval(window, cx)
        });
        cx.notify();
        Ok(())
    }

    pub fn snapshot_fixture_ready(&self, fixture: SnapshotFixture, cx: &App) -> bool {
        match fixture {
            SnapshotFixture::AssistantPanel
            | SnapshotFixture::AssistantThinkingTools
            | SnapshotFixture::AssistantApprovalQuestion
            | SnapshotFixture::AssistantPatchApproval
            | SnapshotFixture::AssistantStructuredQuestion
            | SnapshotFixture::AssistantPluginProcessing
            | SnapshotFixture::AssistantPluginTranscript => {
                self.agent.read(cx).snapshot_conversation_ready(cx)
            }
            SnapshotFixture::AssistantPluginCommands => true,
            SnapshotFixture::AssistantReferences => {
                self.canvas_path
                    .as_ref()
                    .is_some_and(|path| path.as_str() == "canvases/ep01/canvas.json")
                    && self.agent.read(cx).snapshot_conversation_ready(cx)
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
            SnapshotFixture::WorkspaceLeftAssets => self.left.read(cx).snapshot_assets_ready(cx),
            SnapshotFixture::SkillsTab => true,
            SnapshotFixture::DocumentSourceMode | SnapshotFixture::DocumentPreviewMode => self
                .active_document()
                .is_some_and(|document| document.read(cx).is_loaded()),
            SnapshotFixture::AssembleFilm => {
                let panel = self.assemble_film.read(cx);
                panel.is_open()
                    && panel
                        .state()
                        .timeline
                        .as_ref()
                        .is_some_and(|timeline| !timeline.clips.is_empty())
            }
        }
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
        let resolved = match snapshot.resolve_reference_in_scope(scope, source) {
            Ok(resolved) => resolved,
            Err(diagnostic) => {
                show_reference_jump_unavailable(window, cx);
                return Err(diagnostic);
            }
        };
        match resolved.category() {
            app::SymbolCategory::Entity | app::SymbolCategory::Variant => {
                let library_address = resolved
                    .source_symbol()
                    .map(app::SymbolId::as_str)
                    .unwrap_or_else(|| resolved.address())
                    .to_owned();
                self.reveal_entity_reference(resolved.address(), &library_address, window, cx);
            }
            app::SymbolCategory::Document | app::SymbolCategory::Section => {
                self.reveal_definition(&resolved, window, cx);
            }
            app::SymbolCategory::GenerationNode | app::SymbolCategory::TimeMarker => {
                let current_canvas_scope = self
                    .canvas_path
                    .as_ref()
                    .and_then(|path| crate::state::app_state::canvas_scope_for_path(path));
                let canvas_matches = match resolved.scope() {
                    app::SymbolScope::Canvas(canvas) => {
                        current_canvas_scope.as_ref()
                            == Some(&app::SymbolScope::Canvas(canvas.clone()))
                    }
                    app::SymbolScope::Scratch(_) | app::SymbolScope::Global => true,
                    _ => true,
                };
                let node = resolved
                    .source_symbol()
                    .and_then(|symbol| app::NodeId::parse(symbol.as_str()).ok());
                if canvas_matches && matches!(self.mode, CenterMode::Canvas | CenterMode::Split) {
                    let revealed = if let Some(symbol) = resolved.source_symbol()
                        && let Some(canvas) = self.semantic_canvas.clone()
                    {
                        canvas.update(cx, |panel, cx| panel.reveal_symbol(symbol, window, cx))
                    } else {
                        false
                    };
                    if !revealed {
                        self.reveal_definition(&resolved, window, cx);
                    }
                } else if let app::SymbolScope::Canvas(canvas) = resolved.scope() {
                    if let Ok(canvas_path) = app::WorkspacePath::parse(&format!(
                        "canvases/{}/canvas.json",
                        canvas.as_str()
                    )) {
                        self.app_state.update(cx, |state, cx| {
                            state.set_active_canvas(Some(canvas_path.clone()), cx);
                        });
                        if let Some(node) = node {
                            self.pending_canvas_focus = Some((canvas_path.clone(), node));
                        }
                        self.open_target(WorkspaceTabTarget::Canvas(canvas_path), window, cx);
                    } else {
                        self.reveal_definition(&resolved, window, cx);
                    }
                } else if let Some(canvas_path) = self.canvas_path.clone() {
                    if let Some(node) = node {
                        self.pending_canvas_focus = Some((canvas_path.clone(), node));
                    }
                    self.open_target(WorkspaceTabTarget::Canvas(canvas_path), window, cx);
                } else {
                    self.reveal_definition(&resolved, window, cx);
                }
                let inspector_address = resolved
                    .source_symbol()
                    .map(|symbol| symbol.as_str().to_owned())
                    .unwrap_or_else(|| resolved.address().to_owned());
                self.open_inspector(inspector_address, window, cx);
            }
            app::SymbolCategory::Media => {
                let canvas_can_locate = self
                    .semantic_canvas
                    .as_ref()
                    .is_some_and(|canvas| canvas.read(cx).can_locate_address(resolved.address()));
                match media_jump_target(&resolved, snapshot.as_ref(), canvas_can_locate) {
                    MediaJump::Canvas => {
                        if self.mode == CenterMode::Document {
                            self.set_mode(CenterMode::Canvas, cx);
                        }
                        let revealed = self.semantic_canvas.clone().is_some_and(|canvas| {
                            canvas.update(cx, |panel, cx| {
                                panel.reveal_address(resolved.address(), window, cx)
                            })
                        });
                        if !revealed {
                            show_reference_jump_unavailable(window, cx);
                        }
                    }
                    MediaJump::Entity(address) => {
                        let library_address = resolved
                            .source_symbol()
                            .map(app::SymbolId::as_str)
                            .unwrap_or(&address)
                            .to_owned();
                        self.reveal_entity_reference(&address, &library_address, window, cx);
                    }
                    MediaJump::File(path) => {
                        self.left
                            .update(cx, |left, cx| left.select_in_tree(&path, window, cx));
                    }
                    MediaJump::Unavailable => show_reference_jump_unavailable(window, cx),
                }
            }
            app::SymbolCategory::Project => {}
            _ => self.reveal_definition(&resolved, window, cx),
        }
        Ok(())
    }

    fn reveal_entity_reference(
        &mut self,
        address: &str,
        library_address: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_inspector(address.to_owned(), window, cx);
        self.left.update(cx, |left, cx| left.show_library(cx));
        self.library.update(cx, |library, cx| {
            library.reveal(library_address, window, cx);
        });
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
        self.sync_assemble_film_left_collapse(cx);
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
        self.sync_assemble_film_left_collapse(cx);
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

    pub fn trash_count(&self) -> usize {
        self.trash_count
    }

    fn toggle_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.trash_open {
            self.trash_open = false;
            self.deactivate_trash(cx);
            cx.notify();
        } else {
            self.open_trash(window, cx);
        }
    }

    fn focus_restored_node(
        &mut self,
        node: app::NodeKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.trash_open = false;
        self.deactivate_trash(cx);
        let app::SymbolScope::Canvas(canvas) = node.scope() else {
            let address = node.qualified_address();
            self.open_inspector(address, window, cx);
            return;
        };
        let Ok(path) =
            app::WorkspacePath::parse(&format!("canvases/{}/canvas.json", canvas.as_str()))
        else {
            return;
        };
        let Ok(node_id) = app::NodeId::parse(node.id().as_str()) else {
            return;
        };
        self.locate_canvas_node(path, node_id, window, cx);
        cx.notify();
    }

    fn focus_restored_path(
        &mut self,
        path: app::WorkspacePath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.trash_open = false;
        self.deactivate_trash(cx);
        self.history_open = false;
        self.deactivate_history(cx);
        self.library_overlay = false;
        self.compact_left_overlay = false;
        self.left_auto_collapsed = false;
        if self.is_compact() {
            self.compact_right_open = false;
            self.compact_left_visible = true;
        } else {
            self.layout.left_collapsed = false;
            self.persist_layout(cx);
        }
        self.left
            .update(cx, |left, cx| left.select_in_tree(&path, window, cx));
        self.reset_columns(cx);
        cx.notify();
    }

    fn refresh_trash_count(&mut self, debounce: bool, cx: &mut Context<Self>) {
        let project = self.project_key(cx);
        self.trash_count_generation = self.trash_count_generation.wrapping_add(1);
        let generation = self.trash_count_generation;
        if project.is_none() {
            if self.trash_count != 0 {
                self.trash_count = 0;
                cx.notify();
            }
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let debounce_delay = debounce.then(|| {
            cx.try_global::<AppTheme>()
                .map(|theme| theme.style.motion.fast)
                .unwrap_or(Duration::ZERO)
        });
        cx.spawn(async move |this, cx| {
            if let Some(delay) = debounce_delay {
                cx.background_executor().timer(delay).await;
            }
            let active = this
                .update(cx, |workspace, cx| {
                    workspace.trash_count_generation == generation
                        && workspace.project_key(cx) == project
                })
                .unwrap_or(false);
            if !active {
                return;
            }
            let receiver =
                crate::state::runtime::run_task(handle.project_trash(app::TrashQuery::new()));
            let result = match receiver.await {
                Ok(result) => result,
                Err(_) => Err(crate::state::runtime::runtime_unavailable()),
            };
            let Some(this) = this.upgrade() else {
                return;
            };
            this.update(cx, |workspace, cx| {
                if workspace.trash_count_generation != generation
                    || workspace.project_key(cx) != project
                {
                    return;
                }
                match result {
                    Ok(page) => {
                        let count = page.entries().len();
                        if workspace.trash_count != count {
                            workspace.trash_count = count;
                            cx.notify();
                        }
                    }
                    Err(error) => {
                        logging::debug!(
                            code = %error.code().as_str(),
                            "trash count unavailable"
                        );
                    }
                }
            });
        })
        .detach();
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

    fn open_seam_review(
        &mut self,
        node: app::NodeKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app_state = self.app_state.clone();
        let review = cx.new(|cx| SeamReview::new(app_state, node, window, cx));
        cx.subscribe_in(
            &review,
            window,
            |workspace, _, event: &SeamReviewEvent, window, cx| {
                window.close_dialog(cx);
                match event {
                    SeamReviewEvent::OpenAssembleFilm => {
                        workspace.open_assemble_film_panel(window, cx);
                    }
                    SeamReviewEvent::LocateNode(node) => workspace.handle_assemble_film_event(
                        &AssembleFilmEvent::LocateNode(node.id().as_str().to_owned()),
                        window,
                        cx,
                    ),
                    SeamReviewEvent::OpenPromptHelp(node) => {
                        let address = node.id().as_str().to_owned();
                        workspace.open_inspector(address.clone(), window, cx);
                        workspace.inspector.update(cx, |inspector, cx| {
                            inspector.open_prompt_help(address, window, cx);
                        });
                    }
                    SeamReviewEvent::RunVlmCheck { prompt } => {
                        workspace.send_prompt_to_assistant(prompt.clone(), cx);
                    }
                }
            },
        )
        .detach();
        open_seam_review_dialog(review, window, cx);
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
        let drawer_open = self.assemble_film.read(cx).is_open();
        let canvas_overlay = canvas_overlay_active(self.mode, compact, self.show_search);
        let assemble_film_forces_collapse =
            drawer_open && self.assemble_film_left_collapse_needed(cx);
        let show_left = if compact {
            !self.compact_right_open
                && !self.library_overlay
                && !self.left_auto_collapsed
                && self.compact_left_visible
                && !self.compact_left_overlay
                && !assemble_film_forces_collapse
        } else {
            workspace_left_open(self.layout.left_collapsed, self.left_auto_collapsed)
                && !assemble_film_forces_collapse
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
            (
                fitted_left,
                fitted_right.unwrap_or(0.),
                fitted_right.map(px),
            )
        } else {
            (left, right, show_right.then_some(px(right_width)))
        };
        let drawer_width = assemble_film_panel_width(
            theme.style.layout.creative_studio_width,
            available,
            px(drawer_left),
            px(drawer_right),
        );
        let drawer_inset =
            assemble_film_drawer_inset(drawer_open, drawer_width, drawer_right_panel);
        let canvas_insets = if canvas_overlay {
            CanvasInsets::new(px(drawer_left), px(drawer_right) + drawer_inset)
        } else {
            CanvasInsets::default()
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
            canvas_insets,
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
            canvas.set_canvas_insets(geometry.canvas_insets, cx);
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
        self.sync_assemble_film_left_collapse(cx);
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
        self.clear_search_focus_return();
        self.sync_assemble_film_left_collapse(cx);
        if is_canvas_path(path.as_str()) {
            self.open_target(WorkspaceTabTarget::Canvas(path), window, cx);
            return;
        }
        let kind = crate::workspace::media_asset_type(path.as_str());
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
        self.clear_search_focus_return();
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
        self.sync_assemble_film_left_collapse(cx);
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
            let Some(panel) = self.document_cache.remove(&cached_path) else {
                continue;
            };
            let subscriptions = self.document_subscriptions.remove(&cached_path);
            let is_dirty = panel.read(cx).is_dirty();
            if is_dirty {
                let next_path = rekey_path(&cached_path, &from, &to);
                panel.update(cx, |panel, cx| {
                    panel.rebind_renamed_path(next_path.clone(), cx);
                });
                self.document_cache.insert(next_path.clone(), panel);
                if let Some(subscriptions) = subscriptions {
                    self.document_subscriptions
                        .insert(next_path.clone(), subscriptions);
                }
                for entry in &mut self.document_lru {
                    if *entry == cached_path {
                        *entry = next_path.clone();
                    }
                }
                if self.active_document_path.as_ref() == Some(&cached_path) {
                    self.active_document_path = Some(next_path);
                }
            } else {
                self.document_lru.retain(|entry| entry != &cached_path);
                if self.active_document_path.as_ref() == Some(&cached_path) {
                    self.active_document_path = None;
                }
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

    pub fn snapshot_clear_file_selection(&self, cx: &mut Context<Self>) {
        self.left
            .update(cx, |left, cx| left.snapshot_clear_selection(cx));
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
            SnapshotOverlay::WorkspaceFilesDeleteConfirm => {
                self.left
                    .update(cx, |left, cx| left.snapshot_confirm_delete_all(window, cx));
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
            | SnapshotOverlay::CanvasPluginNodeMenu
            | SnapshotOverlay::AssistantPluginToolApproval => Err(format!(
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

    pub(crate) fn open_pending_generation_node(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current_directory = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        let pending = self.app_state.update(cx, |state, _| {
            state.take_pending_generation_node_for_project(current_directory.as_deref())
        });
        let Some(pending) = pending else {
            return;
        };
        self.open_generation_node(pending.node().clone(), window, cx);
    }

    fn open_generation_node(
        &mut self,
        node: app::NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let active_scope = self.app_state.read(cx).active_canvas_scope();
        let row = snapshot
            .core()
            .symbols()
            .filter(|row| {
                row.category() == app::SymbolCategory::GenerationNode
                    && row.root().as_str() == node.as_str()
            })
            .min_by_key(|row| u8::from(row.scope() != &active_scope))
            .cloned();
        let Some(row) = row else {
            return;
        };
        let address = row.address().to_owned();
        let canvas_path = match row.scope() {
            app::SymbolScope::Canvas(canvas) => {
                app::WorkspacePath::parse(&format!("canvases/{}/canvas.json", canvas.as_str())).ok()
            }
            app::SymbolScope::Scratch(session) => {
                app::WorkspacePath::parse(&format!(".openflow/scratch/{session}/canvas.json")).ok()
            }
            _ => None,
        };
        if let Some(path) = canvas_path {
            self.locate_canvas_node(path, node, window, cx);
        }
        self.open_inspector(address, window, cx);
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
        cx.notify();
    }

    pub fn set_mode(&mut self, mode: CenterMode, cx: &mut Context<Self>) {
        self.show_search = false;
        self.clear_search_focus_return();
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
        self.sync_assemble_film_left_collapse(cx);
        cx.notify();
    }

    fn show_active_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_file_tree_tab(cx);
        let Some(target) = self.tabs.active_target().cloned() else {
            self.mode = CenterMode::Canvas;
            self.sync_assemble_film_left_collapse(cx);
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
        self.sync_assemble_film_left_collapse(cx);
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

    fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.show_search {
            self.search
                .update(cx, |search, cx| search.focus_query(window, cx));
            return;
        }
        self.search_previous_focus = window
            .focused(cx)
            .filter(|focus| {
                focus.is_rendered(window)
                    || focus == &self.main_focus
                    || focus == &self.status_focus
                    || focus == &self.search_trigger_focus
            })
            .map(|focus| focus.downgrade());
        self.show_search = true;
        self.search
            .update(cx, |search, cx| search.focus_query(window, cx));
        self.sync_assemble_film_left_collapse(cx);
        cx.notify();
    }

    fn clear_search_focus_return(&mut self) {
        self.search_previous_focus = None;
    }

    fn restore_search_focus(
        &self,
        previous: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = previous
            .filter(|focus| focus.is_rendered(window))
            .or_else(|| {
                if self.search_trigger_focus.is_rendered(window) {
                    Some(self.search_trigger_focus.clone())
                } else {
                    self.main_focus
                        .is_rendered(window)
                        .then(|| self.main_focus.clone())
                }
            });
        if let Some(target) = target {
            window.focus(&target, cx);
        }
    }

    fn dismiss_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.show_search {
            self.clear_search_focus_return();
            return;
        }
        let previous = self
            .search_previous_focus
            .take()
            .and_then(|focus| focus.upgrade());
        let focused = window.focused(cx);
        let can_restore = focused.as_ref().is_none_or(|focused| {
            focused == &self.search_trigger_focus
                || previous.as_ref() == Some(focused)
                || self.main_focus.contains_focused(window, cx)
        });
        self.show_search = false;
        self.sync_assemble_film_left_collapse(cx);
        if can_restore {
            self.restore_search_focus(previous, window, cx);
        }
        cx.notify();
    }

    fn toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.show_search {
            self.dismiss_search(window, cx);
        } else {
            self.open_search(window, cx);
        }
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
                RunBarPhase::Planning | RunBarPhase::Running | RunBarPhase::Gate
            )
        })
    }

    fn run_scope(&self, cx: &App) -> WorkspaceRunScope {
        let Some(canvas) = self.semantic_canvas.as_ref() else {
            return WorkspaceRunScope::None;
        };
        let canvas = canvas.read(cx);
        let projection = canvas.projection();
        let has_any_generation = projection.cards().iter().any(generation_target_card);
        let has_selected_generation = has_any_generation
            && canvas
                .selected_node_ids()
                .iter()
                .any(|node| projection.card(node).is_some_and(generation_target_card));
        resolve_run_scope(has_selected_generation, has_any_generation)
    }

    fn sync_run_chrome(&mut self, cx: &mut Context<Self>) {
        let chrome = (self.run_scope(cx), self.run_active(cx));
        if self.observed_run_chrome != Some(chrome) {
            self.observed_run_chrome = Some(chrome);
            cx.notify();
        }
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
        let context_workspace = workspace.clone();
        let layout = theme.style.layout;
        let tabs = tab_items.into_iter().fold(
            Tabs::new("workspace-tabs")
                .variant(TabsVariant::Solid)
                .menu(true)
                .menu_label(t!("workspace.tabs.more"))
                .menu_icon(concept(Concept::Collapse))
                .max_width(px(232.))
                .selected_index(self.tabs.active_index())
                .min_h(layout.workspace_tab_strip_height)
                .h(layout.workspace_top_bar_height)
                .flex_1()
                .min_w_0()
                .px(layout.workspace_tab_strip_padding_x)
                .gap(layout.workspace_tab_strip_gap)
                .bg(theme.colors.surface.panel)
                .on_select(cx.processor(move |this, index: usize, window, cx| {
                    if let Some(target) = select_targets.get(index) {
                        this.open_target(target.clone(), window, cx);
                    }
                }))
                .on_reorder(move |from, to, window, cx| {
                    run_workspace_action(&workspace, window, cx, |this, _, cx| {
                        this.tabs.move_tab(from, to);
                        cx.notify();
                    });
                }),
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
            let move_item = |label: Cow<'static, str>, to: Option<usize>| {
                let workspace = context_workspace.clone();
                let target = target.clone();
                AppMenuItem::new(label)
                    .disabled(to.is_none())
                    .on_select(move |_, window, cx| {
                        run_workspace_action(&workspace, window, cx, |this, _, cx| {
                            let from = this.tabs.tabs().iter().position(|tab| tab.target == target);
                            if let (Some(from), Some(to)) = (from, to) {
                                this.tabs.move_tab(from, to);
                                cx.notify();
                            }
                        });
                    })
            };
            let next = Some(index + 1).filter(|next| *next < context_targets.len());
            AppMenu::new()
                .item(close_item.on_select(move |_, window, cx| {
                    run_workspace_action(&close, window, cx, |this, window, cx| {
                        this.close_tab(close_target.clone(), window, cx)
                    });
                }))
                .item(
                    AppMenuItem::new(t!("workspace.tab.close_others"))
                        .disabled(context_targets.len() <= 1)
                        .on_select(move |_, window, cx| {
                            run_workspace_action(&close_others, window, cx, |this, window, cx| {
                                this.close_others(close_others_target.clone(), window, cx)
                            });
                        }),
                )
                .item(AppMenuItem::new(t!("workspace.tab.close_all")).on_select(
                    move |_, window, cx| {
                        run_workspace_action(&close_all, window, cx, |this, window, cx| {
                            this.close_all(window, cx)
                        });
                    },
                ))
                .separator()
                .item(move_item(
                    t!("workspace.tab.move_left"),
                    index.checked_sub(1),
                ))
                .item(move_item(t!("workspace.tab.move_right"), next))
                .separator()
                .item(
                    AppMenuItem::new(t!("workspace.tab.reopen"))
                        .action(Box::new(ReopenWorkspaceTab))
                        .disabled(closed_count == 0)
                        .on_select(move |_, window, cx| {
                            run_workspace_action(&reopen, window, cx, |this, window, cx| {
                                this.reopen_closed(window, cx)
                            });
                        }),
                )
                .build(menu)
        })
        .into_any_element()
    }

    fn mode_control(&self, cx: &mut Context<Self>) -> AnyElement {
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
        div().flex_shrink_0().child(control).into_any_element()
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
        let canvas_insets = geometry.canvas_insets;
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
                    workspace.sync_assemble_film_left_collapse(cx);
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
            container = container.child(self.assemble_film_overlay(drawer_width, cx));
        }
        if let Some(inline_bar) = CanvasInlinePromptPanel::render_bar_for_entity(
            &self.inline_prompt,
            drawer_open,
            window,
            cx,
        ) {
            container = container.child(
                div()
                    .absolute()
                    .bottom(px(48.0))
                    .left(canvas_insets.left())
                    .right(canvas_insets.right())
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
                            this.sync_assemble_film_left_collapse(cx);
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

    fn handle_assemble_film_event(
        &mut self,
        event: &AssembleFilmEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            AssembleFilmEvent::ClosePanel => {
                self.snapshot_assemble_film_locked = false;
                self.sync_assemble_film_left_collapse(cx);
                cx.notify();
            }
            AssembleFilmEvent::LocateNode(node_id) => {
                let Ok(node) = app::NodeId::parse(node_id) else {
                    return;
                };
                self.mode = CenterMode::Canvas;
                self.sync_assemble_film_left_collapse(cx);
                if let Some(canvas) = &self.semantic_canvas {
                    canvas.update(cx, |panel, cx| panel.focus_node(&node, window, cx));
                }
                cx.notify();
            }
            AssembleFilmEvent::InsertTitleCardAfter(node_id) => {
                self.insert_title_card_after(node_id.clone(), window, cx);
            }
            AssembleFilmEvent::RenderNode(node_id) => {
                self.open_inspector(node_id.clone(), window, cx);
                self.inspector.update(cx, |inspector, cx| {
                    inspector.render_selected_generation(window, cx);
                });
            }
            AssembleFilmEvent::StartRender => {
                let film = self.assemble_film.read(cx).state();
                let document = film.document.clone();
                let Some(timeline) = film.selected_timeline() else {
                    return;
                };
                if timeline.clips.is_empty() {
                    return;
                }
                let Some(cancel) = self
                    .assemble_film
                    .update(cx, |panel, cx| panel.begin_render(cx))
                else {
                    return;
                };
                let generation = self.assemble_film_generation;
                let expected_project = self.active_project_key.clone();
                let handle = self.app_state.read(cx).handle().clone();
                cx.spawn_in(window, async move |this, cx| {
                    match handle
                        .render_assembled_film(&timeline, &document, &cancel)
                        .await
                    {
                        Ok(output_path) => {
                            let accepted = match this.update(cx, |workspace, cx| {
                                if workspace.assemble_film_generation != generation
                                    || workspace.active_project_key != expected_project
                                {
                                    return false;
                                }
                                workspace.assemble_film.update(cx, |panel, cx| {
                                    panel.finish_render(cx);
                                    panel.set_last_output(output_path.as_str().to_owned(), cx);
                                });
                                true
                            }) {
                                Ok(accepted) => accepted,
                                Err(error) => {
                                    logging::warn!(
                                        reason = ?error,
                                        "workspace released before assemble film success update"
                                    );
                                    false
                                }
                            };
                            if !accepted {
                                return;
                            }
                            let viewer_handle = handle.clone();
                            let reveal_handle = handle.clone();
                            let reveal_path = output_path.clone();
                            let label = output_path
                                .as_str()
                                .rsplit('/')
                                .next()
                                .unwrap_or(output_path.as_str())
                                .to_owned();
                            let item = MediaItem::new(
                                ElementId::Name(
                                    format!(
                                        "assemble-film-output-{}",
                                        output_path.as_str()
                                    )
                                    .into(),
                                ),
                                label,
                                app::AssetType::Video,
                                MediaSource::ProjectFile(output_path.clone()),
                            )
                            .reveal_target(RevealTarget::ProjectFile(output_path.clone()));
                            let display_path = output_path.as_str().to_owned();
                            if let Err(error) = cx.update(|window, cx| {
                                match open_image_viewer(
                                    viewer_handle,
                                    vec![item],
                                    0,
                                    None,
                                    window,
                                    cx,
                                ) {
                                    ViewerOpenResult::Opened => {}
                                    ViewerOpenResult::Empty | ViewerOpenResult::OverlayActive => {
                                        logging::warn!(
                                            "assemble film viewer not opened because viewer is empty or busy"
                                        );
                                    }
                                    ViewerOpenResult::HostUnavailable => {
                                        logging::warn!("assemble film viewer host unavailable");
                                    }
                                }
                                let reveal_label = assemble_film_reveal_label();
                                Toast::success(
                                    t!("assemble_film.toast_saved", path = display_path)
                                        .into_owned(),
                                )
                                .action(reveal_label, move |_, cx| {
                                    let handle = reveal_handle.clone();
                                    let path = reveal_path.clone();
                                    cx.spawn(async move |cx| {
                                        if let Err(error) =
                                            handle.reveal_project_entry(&path).await
                                        {
                                            cx.update(|cx| {
                                                ErrorCenter::report(
                                                    "workspace.assemble_film.reveal",
                                                    error,
                                                    cx,
                                                );
                                            });
                                        }
                                    })
                                    .detach();
                                })
                                .push(window, cx);
                            }) {
                                logging::warn!(
                                    reason = ?error,
                                    "assemble film success view update failed"
                                );
                            }
                        }
                        Err(error) => {
                            if let Err(update_error) = this.update(cx, |workspace, cx| {
                                if workspace.assemble_film_generation != generation
                                    || workspace.active_project_key != expected_project
                                {
                                    return;
                                }
                                workspace
                                    .assemble_film
                                    .update(cx, |panel, cx| panel.finish_render(cx));
                                if error.code().as_str() != "app.cancelled" {
                                    ErrorCenter::report("workspace.assemble_film", error, cx);
                                }
                            }) {
                                logging::warn!(
                                    reason = ?update_error,
                                    "workspace released before assemble film error report"
                                );
                            }
                        }
                    }
                })
                .detach();
            }
            AssembleFilmEvent::CancelRender => {
                self.assemble_film
                    .update(cx, |panel, cx| panel.cancel_render(cx));
            }
            AssembleFilmEvent::ExportSubtitles => self.export_film_subtitles(window, cx),
            AssembleFilmEvent::FilmLoaded => self.refresh_assemble_film(cx),
        }
    }

    fn export_film_subtitles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = self.assemble_film.read(cx);
        let loading = panel.is_loading_film();
        let document = panel.state().document.clone();
        let Some(timeline) = panel.state().selected_timeline() else {
            return;
        };
        if loading || timeline.clips.is_empty() {
            return;
        }
        let expected_project = self.active_project_key.clone();
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle.export_assembled_film_srt(&timeline, &document).await;
            if let Err(error) = this.update_in(cx, |workspace, window, cx| {
                if workspace.active_project_key != expected_project {
                    return;
                }
                match result {
                    Ok(Some((path, subtitles))) => {
                        let timing = subtitle_timing_label(&subtitles)
                            .map(|(_, label)| label)
                            .unwrap_or_default();
                        let saved = t!(
                            "assemble_film.subtitles_saved",
                            path = path.as_str(),
                            timing = timing
                        );
                        Toast::success(saved.into_owned())
                            .action(assemble_film_reveal_label(), move |_, cx| {
                                let handle = handle.clone();
                                let path = path.clone();
                                cx.spawn(async move |cx| {
                                    if let Err(error) = handle.reveal_project_entry(&path).await {
                                        cx.update(|cx| {
                                            ErrorCenter::report(
                                                "workspace.assemble_film.reveal",
                                                error,
                                                cx,
                                            );
                                        });
                                    }
                                })
                                .detach();
                            })
                            .push(window, cx);
                    }
                    Ok(None) => {
                        Toast::info(t!("assemble_film.subtitles_empty").into_owned())
                            .push(window, cx);
                    }
                    Err(error) => {
                        ErrorCenter::report("workspace.assemble_film.subtitles", error, cx);
                    }
                }
            }) {
                logging::warn!(
                    reason = ?error,
                    "workspace released before subtitle export finished"
                );
            }
        })
        .detach();
    }

    fn send_prompt_to_assistant(&mut self, prompt: String, cx: &mut Context<Self>) {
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

    fn handle_inline_prompt_event(&mut self, event: &InlinePromptEvent, cx: &mut Context<Self>) {
        match event {
            InlinePromptEvent::Closed => cx.notify(),
            InlinePromptEvent::Submit { compiled_prompt } => {
                self.send_prompt_to_assistant(compiled_prompt.clone(), cx);
            }
        }
    }

    pub fn assemble_film_state<'a>(&self, cx: &'a App) -> &'a AssembleFilmState {
        self.assemble_film.read(cx).state()
    }

    pub fn assemble_film_panel(&self) -> &Entity<AssembleFilmPanel> {
        &self.assemble_film
    }

    pub fn inspector_panel(&self) -> &Entity<SemanticInspector> {
        &self.inspector
    }

    pub fn open_assemble_film_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.assemble_film
            .update(cx, |panel, cx| panel.open_panel(cx));
        self.sync_assemble_film_left_collapse(cx);
        self.refresh_assemble_film(cx);
        self.assemble_film
            .update(cx, |panel, cx| panel.focus(window, cx));
        cx.notify();
    }

    fn assemble_film_left_collapse_needed(&self, cx: &App) -> bool {
        if canvas_overlay_active(self.mode, self.is_compact(), self.show_search) {
            return false;
        }
        let theme = cx.global::<AppTheme>();
        let available = self.viewport_width - theme.style.space.panel_inset * 2.;
        let left = self.left_width(cx);
        let drawer = theme.style.layout.creative_studio_width;
        assemble_film_left_collapse_needed(available, px(left), drawer)
    }

    fn sync_assemble_film_left_collapse(&mut self, cx: &mut Context<Self>) {
        let drawer_open = self.assemble_film.read(cx).is_open();
        let needed = drawer_open && self.assemble_film_left_collapse_needed(cx);
        if needed && !self.left_auto_collapsed {
            self.left_auto_collapsed = true;
            self.assemble_film_collapsed_left = true;
            self.reset_columns(cx);
        } else if !needed && self.assemble_film_collapsed_left {
            self.assemble_film_collapsed_left = false;
            if !self.inspector_active(cx) {
                self.left_auto_collapsed = false;
            }
            self.reset_columns(cx);
        }
        self.sync_canvas_insets(cx);
    }

    fn canvas_ordered_shot_symbols(
        &self,
        cx: &App,
        snapshot: &app::SemanticSnapshot,
    ) -> Vec<app::SymbolId> {
        let is_video_shot = |symbol: &app::SymbolId| {
            snapshot.resolve_row(symbol.as_str()).is_some_and(|row| {
                row.generation_kind() == Some(project_model::GenerationKind::Video)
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
                if is_video_shot(&symbol) {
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
            ordered = order_shot_symbols(symbols, &sequence_edges);
        }
        ordered
    }

    fn insert_title_card_after(
        &mut self,
        clip_node_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(canvas_path) = self.canvas_path.clone() else {
            Toast::error(t!("assemble_film.insert_title_card.failed").into_owned())
                .push(window, cx);
            return;
        };
        let Some(canvas_panel) = self.semantic_canvas.clone() else {
            Toast::error(t!("assemble_film.insert_title_card.failed").into_owned())
                .push(window, cx);
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            Toast::error(t!("assemble_film.insert_title_card.failed").into_owned())
                .push(window, cx);
            return;
        };
        let Ok(clip_id) = app::NodeId::parse(&clip_node_id) else {
            Toast::error(t!("assemble_film.insert_title_card.failed").into_owned())
                .push(window, cx);
            return;
        };
        let projection = canvas_panel.read(cx).projection().clone();
        let Some(clip_card) = projection.card(&clip_id) else {
            Toast::error(t!("assemble_film.insert_title_card.failed").into_owned())
                .push(window, cx);
            return;
        };
        let Some(clip_address) = clip_card.address().map(str::to_owned) else {
            Toast::error(t!("assemble_film.insert_title_card.failed").into_owned())
                .push(window, cx);
            return;
        };
        let position = clip_card.position();
        let clip_size = clip_card.size().map_or((320.0, 240.0), |size| {
            (f64::from(size.width), f64::from(size.height))
        });
        let obstacles = projection
            .cards()
            .iter()
            .map(|card| {
                let position = card.position();
                let (width, height) = card.size().map_or((320.0, 240.0), |size| {
                    (f64::from(size.width), f64::from(size.height))
                });
                (position.x(), position.y(), width, height)
            })
            .collect::<Vec<_>>();
        let Ok(clip_symbol) = app::SymbolId::parse(&clip_address) else {
            Toast::error(t!("assemble_film.insert_title_card.failed").into_owned())
                .push(window, cx);
            return;
        };
        let Some(clip_scope) = crate::state::app_state::canvas_scope_for_path(&canvas_path) else {
            Toast::error(t!("assemble_film.insert_title_card.failed").into_owned())
                .push(window, cx);
            return;
        };
        let mut successors: Vec<(app::NodeKey, String)> = Vec::new();
        for row in snapshot.core().generation_nodes() {
            if row.scope() != &clip_scope || row.root() == &clip_symbol {
                continue;
            }
            let Some(text) = snapshot.text(row.file()) else {
                continue;
            };
            let parsed = project_model::parse_generation_node(text, row.revision());
            let Some(node) = parsed.value() else {
                continue;
            };
            let old_target = node
                .inputs()
                .iter()
                .find(|binding| {
                    binding.role() == "sequence"
                        && app::Target::parse(binding.target())
                            .ok()
                            .is_some_and(|target| target.as_str() == clip_address.as_str())
                })
                .map(|binding| binding.target().to_owned());
            let Some(old_target) = old_target else {
                continue;
            };
            let key = app::NodeKey::new(row.scope().clone(), row.root().clone());
            if successors.iter().any(|(existing, _)| existing == &key) {
                continue;
            }
            successors.push((key, old_target));
        }
        let placement = title_card_placement((position.x(), position.y()), clip_size, &obstacles);
        let Ok(epoch) = self.app_state.read(cx).handle().project_epoch() else {
            Toast::error(t!("assemble_film.insert_title_card.failed").into_owned())
                .push(window, cx);
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let app_state = self.app_state.clone();
        let expected_project = self.active_project_key.clone();
        let name = t!("title_card.node_name").into_owned();
        cx.spawn_in(window, async move |this, cx| {
            let Some(position) = app::Point::new(placement.0, placement.1).ok() else {
                if let Err(error) = cx.update(|window, cx| {
                    Toast::error(t!("assemble_film.insert_title_card.failed").into_owned())
                        .push(window, cx);
                }) {
                    logging::warn!(reason = ?error, "assemble film insert toast dropped");
                }
                return;
            };
            let request =
                app::SemanticGenerationNodeRequest::new(epoch, name, app::GenerationKind::Video)
                    .with_model(app::SemanticGenerationModel::explicit(
                        "openflow-local",
                        "title-card",
                    ))
                    .with_input(app::InputBinding::new("sequence", clip_address.clone()));
            let receipt = match handle
                .create_generation_node(
                    request,
                    app::SemanticNodeTarget::canvas(canvas_path.clone()),
                    Some(app::SemanticCanvasMount::new(canvas_path.clone(), position)),
                    Default::default(),
                )
                .await
            {
                Ok(receipt) => receipt,
                Err(error) => {
                    logging::debug!(
                        error.code = %error.code().as_str(),
                        "assemble film insert title card failed"
                    );
                    if let Err(report) = cx.update(|window, cx| {
                        Toast::error(crate::i18n::localize_error(&error).message).push(window, cx);
                    }) {
                        logging::warn!(reason = ?report, "assemble film insert toast dropped");
                    }
                    return;
                }
            };
            let new_address = receipt.id().as_str().to_owned();
            let relink_error = if successors.is_empty() {
                None
            } else {
                crate::workspace::assemble_film::relink_sequence_successors(
                    &handle,
                    &successors,
                    &new_address,
                )
                .await
                .err()
            };
            let reloaded = handle.open_semantic_canvas(&canvas_path).await.ok();
            if let Err(report) = this.update_in(cx, |workspace, window, cx| {
                if workspace.active_project_key != expected_project {
                    return;
                }
                app_state.update(cx, |state, cx| state.resync(cx));
                if let Some(view) = reloaded
                    && workspace.canvas_path.as_ref() == Some(&canvas_path)
                {
                    workspace.install_canvas_view(canvas_path.clone(), view, false, cx);
                }
                if workspace.mode != CenterMode::Canvas {
                    workspace.set_mode(CenterMode::Canvas, cx);
                }
                workspace.refresh_assemble_film(cx);
                if let Ok(node_id) = app::NodeId::parse(new_address.as_str())
                    && let Some(canvas) = workspace.semantic_canvas.clone()
                {
                    canvas.update(cx, |panel, cx| panel.focus_node(&node_id, window, cx));
                }
                workspace.open_inspector(new_address.clone(), window, cx);
                workspace.inspector.update(cx, |inspector, cx| {
                    inspector.request_prompt_focus(new_address.clone(), window, cx);
                });
                if let Some(error) = relink_error {
                    Toast::error(crate::i18n::localize_error(&error).message).push(window, cx);
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?report, "assemble film insert update failed");
            }
        })
        .detach();
    }

    fn refresh_assemble_film(&mut self, cx: &mut Context<Self>) {
        if self.snapshot_assemble_film_locked || !self.assemble_film.read(cx).is_open() {
            return;
        }
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        self.assemble_film_snapshot_version = Some(snapshot.version());
        let ordered = self.canvas_ordered_shot_symbols(cx, &snapshot);
        let canvas = self
            .semantic_canvas
            .as_ref()
            .and_then(|canvas| {
                crate::state::app_state::canvas_scope_for_path(canvas.read(cx).path())
            })
            .and_then(|scope| match scope {
                app::SymbolScope::Canvas(canvas) => Some(canvas),
                _ => None,
            });
        self.assemble_film.update(cx, |panel, cx| {
            panel.open_canvas_film(canvas, cx);
            panel.refresh_timeline(snapshot.core(), &ordered, cx);
            cx.notify();
        });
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

    fn assemble_film_overlay(&self, width: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let panel = self.assemble_film.clone();
        let workspace = cx.entity().downgrade();
        OverlayPanel::new("assemble-film-overlay", Side::Right)
            .header(OverlayHeader::None)
            .elevated(true)
            .width(width)
            .restore_focus(self.main_focus.clone())
            .on_dismiss(move |_, cx| {
                panel.update(cx, |panel, cx| panel.close_panel(cx));
                if let Some(workspace) = workspace.upgrade() {
                    workspace.update(cx, |workspace, cx| {
                        workspace.snapshot_assemble_film_locked = false;
                        cx.notify();
                    });
                }
            })
            .child(self.assemble_film.clone())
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

#[derive(Clone, Debug, PartialEq, Eq)]
enum MediaJump {
    Canvas,
    Entity(String),
    File(app::WorkspacePath),
    Unavailable,
}

fn media_jump_target(
    resolved: &app::ResolvedTarget,
    snapshot: &app::SemanticSnapshot,
    canvas_can_locate: bool,
) -> MediaJump {
    if canvas_can_locate {
        return MediaJump::Canvas;
    }
    let root = resolved
        .source_symbol()
        .or_else(|| resolved.target().root());
    if let Some(root) = root
        && let Some(row) = snapshot.resolve_row_in_scope(resolved.scope(), root.as_str())
        && matches!(
            row.category(),
            app::SymbolCategory::Entity | app::SymbolCategory::Variant
        )
    {
        return MediaJump::Entity(root.as_str().to_owned());
    }
    if resolved.target().media_path().is_some()
        && let Some((path, _)) = media_preview_path(resolved.address())
    {
        return MediaJump::File(path);
    }
    MediaJump::Unavailable
}

fn show_reference_jump_unavailable(window: &mut Window, cx: &mut App) {
    Toast::info(t!("workspace.reference.jump_unavailable").into_owned()).push(window, cx);
}

fn subscribe_canvas_events(
    panel: &Entity<SemanticCanvasPanel>,
    cx: &mut Context<WorkspaceShell>,
) -> Subscription {
    cx.subscribe(panel, |_this, _, event: &SemanticCanvasEvent, cx| {
        let seam_node = match event {
            SemanticCanvasEvent::InspectSeams(node) => Some(node.clone()),
            _ => None,
        };
        if seam_node.is_some() || matches!(event, SemanticCanvasEvent::OpenTrash) {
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
                    workspace.update(cx, |workspace, cx| match seam_node {
                        Some(node) => workspace.open_seam_review(node, window, cx),
                        None => workspace.open_trash(window, cx),
                    });
                }) {
                    logging::warn!(reason = ?error, "canvas dialog open failed");
                }
            })
            .detach();
            return;
        }
        let (target, focus_prompt, focus_inputs, source) = match event {
            SemanticCanvasEvent::OpenTrash | SemanticCanvasEvent::InspectSeams(_) => return,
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

fn assemble_film_reveal_label() -> String {
    if cfg!(target_os = "macos") {
        t!("assemble_film.action.reveal").to_string()
    } else if cfg!(target_os = "windows") {
        t!("projects.action.reveal_windows").to_string()
    } else {
        t!("projects.action.reveal_generic").to_string()
    }
}

fn workspace_more_menu_item(
    action: WorkspaceMoreAction,
    workspace: &WeakEntity<WorkspaceShell>,
) -> AppMenuItem {
    let item = AppMenuItem::new(t!(action.label_key())).icon(action.icon());
    let workspace = workspace.clone();
    match action {
        WorkspaceMoreAction::VersionHistory => item.on_select(move |_, window, cx| {
            run_workspace_action(&workspace, window, cx, |workspace, window, cx| {
                workspace.open_version_history(window, cx);
            });
        }),
        WorkspaceMoreAction::Trash => item.on_select(move |_, window, cx| {
            run_workspace_action(&workspace, window, cx, |workspace, window, cx| {
                workspace.open_trash(window, cx);
            });
        }),
        WorkspaceMoreAction::AssembleFilm => item.on_select(move |_, window, cx| {
            run_workspace_action(&workspace, window, cx, |workspace, window, cx| {
                workspace.open_assemble_film_panel(window, cx);
            });
        }),
        WorkspaceMoreAction::Share => item.on_select(move |_, window, cx| {
            run_workspace_action(&workspace, window, cx, |workspace, _, cx| {
                workspace.share(cx);
            });
        }),
    }
}

fn workspace_more_actions(compact: bool) -> &'static [WorkspaceMoreAction] {
    if compact {
        &WORKSPACE_COMPACT_MORE_ACTIONS
    } else {
        &WORKSPACE_MORE_ACTIONS
    }
}

fn generation_target_card(card: &SemanticCard) -> bool {
    card.generation().is_some()
        && card
            .address()
            .is_some_and(|address| app::SymbolId::parse(address).is_ok())
}

fn resolve_run_scope(has_selected_generation: bool, has_any_generation: bool) -> WorkspaceRunScope {
    if !has_any_generation {
        WorkspaceRunScope::None
    } else if has_selected_generation {
        WorkspaceRunScope::Selected
    } else {
        WorkspaceRunScope::All
    }
}

fn run_action_keys(scope: WorkspaceRunScope) -> (&'static str, &'static str) {
    match scope {
        WorkspaceRunScope::Selected => (
            "workspace.titlebar.run_selected",
            "workspace.titlebar.run_selected_tooltip",
        ),
        WorkspaceRunScope::All => (
            "workspace.titlebar.run_all",
            "workspace.titlebar.run_all_tooltip",
        ),
        WorkspaceRunScope::None => (
            "workspace.titlebar.run",
            "workspace.titlebar.run_empty_tooltip",
        ),
    }
}

fn run_action_copy(
    scope: WorkspaceRunScope,
    show_search: bool,
    canvas_mode: bool,
    canvas_available: bool,
) -> (&'static str, &'static str) {
    let (label_key, tooltip_key) = run_action_keys(scope);
    let tooltip_key = if show_search {
        "workspace.titlebar.run_search_open"
    } else if !canvas_mode || !canvas_available {
        "workspace.titlebar.run_requires_canvas"
    } else {
        tooltip_key
    };
    (label_key, tooltip_key)
}

fn run_scope_label(label: SharedString, cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let labels = [
        run_action_keys(WorkspaceRunScope::None).0,
        run_action_keys(WorkspaceRunScope::All).0,
        run_action_keys(WorkspaceRunScope::Selected).0,
    ];
    let reserve = labels.map(|key| SharedString::from(t!(key).into_owned()));
    typography(
        div().flex().flex_col().items_center().whitespace_nowrap(),
        TypographyRole::Button,
        size,
        cx,
    )
    .children(
        reserve
            .into_iter()
            .map(|text| div().h_0().invisible().child(text)),
    )
    .child(label)
    .into_any_element()
}

fn run_workspace_action(
    workspace: &WeakEntity<WorkspaceShell>,
    window: &mut Window,
    cx: &mut App,
    action: impl FnOnce(&mut WorkspaceShell, &mut Window, &mut Context<WorkspaceShell>),
) {
    if let Err(error) = workspace.update(cx, |workspace, cx| action(workspace, window, cx)) {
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

fn trash_shortcut_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘⇧R"
    } else {
        "Ctrl+Shift+R"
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

fn assemble_film_panel_width(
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

fn assemble_film_left_collapse_needed(
    available: Pixels,
    left_panel_width: Pixels,
    drawer_width: Pixels,
) -> bool {
    available - left_panel_width - drawer_width < px(CENTER_WIDTH_MIN)
}

fn assemble_film_drawer_inset(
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
    canvas_insets: CanvasInsets,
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
        let compact = self.is_compact();
        let run_active = self.run_active(cx);
        let assistant_visible = self.right_tab == WorkspaceRightTab::Assistant
            && if compact {
                self.compact_right_open
            } else {
                !self.layout.right_collapsed
            };
        let drawer_primary = self.show_search
            || (assistant_visible && self.agent.read(cx).has_pending_approval())
            || self.history_open
            || self.trash_open
            || self.template_preview_open
            || self.assemble_film.read(cx).is_open()
            || self.inline_prompt.read(cx).is_open();
        let run_scope = self.run_scope(cx);
        let (run_label_key, run_tooltip_key) = run_action_copy(
            run_scope,
            self.show_search,
            self.mode == CenterMode::Canvas,
            self.semantic_canvas.is_some(),
        );
        let run_label = SharedString::from(t!(run_label_key).into_owned());
        let run_tooltip = SharedString::from(t!(run_tooltip_key).into_owned());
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
            .icon(concept(Concept::Run))
            .child(run_scope_label(run_label, cx))
            .tooltip(run_tooltip.clone())
            .accessibility_label(run_tooltip)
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
        let project_switcher_trigger = SelectTrigger::new("workspace-project-switcher")
            .variant(SelectTriggerVariant::Ghost)
            .label(SharedString::from(project_name))
            .tooltip(project_switcher_tooltip.clone())
            .accessibility_label(project_switcher_tooltip)
            .selected(self.project_switcher_open)
            .w_full()
            .min_w_0()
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
        let project_switcher = div()
            .min_w_0()
            .max_w(theme.style.layout.reading_width * 0.35)
            .flex_shrink(1.)
            .child(project_switcher_trigger);
        let more_actions = workspace_more_actions(compact);
        let more_menu_view = cx.weak_entity();
        let more_menu_open_view = more_menu_view.clone();
        let more_menu = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
            more_actions
                .iter()
                .copied()
                .fold(AppMenu::new(), |menu, action| {
                    menu.item(workspace_more_menu_item(action, &more_menu_view))
                })
                .build(menu)
        };
        let left_open = if compact {
            self.library_overlay
                || self.compact_left_overlay
                || (!self.compact_right_open
                    && self.compact_left_visible
                    && !self.left_auto_collapsed)
        } else {
            workspace_left_open(self.layout.left_collapsed, self.left_auto_collapsed)
        };
        let right_open = if compact {
            self.compact_right_open
                || (self.right_tab == WorkspaceRightTab::Inspector && !self.layout.right_collapsed)
        } else {
            !self.layout.right_collapsed
        };
        let (left_icon, left_label) = workspace_panel_toggle(Side::Left, left_open);
        let (right_icon, right_label) = workspace_panel_toggle(Side::Right, right_open);
        let share_button = if compact {
            None
        } else {
            Some(
                action_button("workspace-share", true, cx)
                    .ghost()
                    .icon(concept(Concept::Share))
                    .label(t!("workspace.titlebar.share"))
                    .on_click(cx.listener(|this, _, _, cx| this.share(cx))),
            )
        };
        let header_actions = h_flex()
            .flex_shrink_0()
            .items_center()
            .gap(theme.style.space.control_gap)
            .child(
                IconButton::new(
                    "workspace-search",
                    concept(Concept::Search),
                    t!("doc.search.title"),
                )
                .track_focus(&self.search_trigger_focus)
                .selected(self.chrome_surface_selected(WorkspaceChromeSurface::Search))
                .on_click(cx.listener(|this, _, window, cx| this.toggle_search(window, cx))),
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
            .when_some(share_button, |row, share| row.child(share))
            .child(run_button)
            .child(
                IconButton::new(
                    "workspace-toggle-right-panel",
                    Icon::new(right_icon),
                    t!(right_label).into_owned(),
                )
                .shortcut(&ToggleRightPanel)
                .on_click(cx.listener(|this, _, _, cx| this.toggle_right_panel(cx))),
            );
        let tab_menu_min_width = theme.style.layout.workspace_tab_strip_padding_x * 2.
            + scaled(
                theme.style.size_metrics(ControlSize::Small).button_height,
                cx,
            )
            + theme.style.layout.workspace_tab_strip_gap;
        let tab_label_reserve = scaled(
            theme
                .style
                .typography(TypographyRole::Button, theme.style.default_size)
                .size
                * 4.,
            cx,
        );
        let tab_strip_min_width = tab_menu_min_width
            + scaled(
                theme.style.size_metrics(ControlSize::Small).button_height,
                cx,
            )
            + scaled(theme.style.size_metrics(theme.style.default_size).icon, cx)
            + theme.style.space.field_gap * 2.
            + theme.style.space.control_gap * 2.
            + theme.style.space.field_detail_gap
            + tab_label_reserve;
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
                    .flex_shrink(1.)
                    .min_w_0()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(theme.style.space.control_gap)
                            .child(
                                IconButton::new(
                                    "workspace-home",
                                    concept(Concept::Home),
                                    t!("workspace.titlebar.home"),
                                )
                                .on_click(
                                    cx.listener(|_, _, _, cx| cx.emit(Navigate(Route::Home))),
                                ),
                            )
                            .child(
                                IconButton::new(
                                    "workspace-toggle-left-panel",
                                    Icon::new(left_icon),
                                    t!(left_label).into_owned(),
                                )
                                .shortcut(&ToggleLeftPanel)
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_left_panel(cx))),
                            ),
                    )
                    .child(project_switcher),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w(tab_strip_min_width)
                    .h_full()
                    .items_start()
                    .overflow_hidden()
                    .child(self.tab_bar(cx)),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(theme.style.layout.workspace_top_bar_gap)
                    .when_some(save_badge.as_ref(), |row, badge| {
                        row.child(self.render_save_badge(badge, cx))
                    })
                    .child(self.mode_control(cx))
                    .child(header_actions),
            );
        let columns = self.columns(window, cx);
        let muted = theme.colors.text.muted;
        let trash_status_tooltip = SharedString::from(
            t!(
                "workspace.status.trash_tooltip",
                shortcut = trash_shortcut_label()
            )
            .into_owned(),
        );
        let status_button_height = scaled(theme.style.layout.workspace_status_bar_height, cx);
        let trash_status_button = selected_control(
            action_button("workspace-trash", true, cx)
                .ghost()
                .icon(concept(Concept::Delete))
                .accessibility_label(trash_status_tooltip.clone())
                .tooltip(trash_status_tooltip)
                .h(status_button_height)
                .min_w(status_button_height)
                .px_0()
                .when(self.trash_count > 0, |button| {
                    button.child(CountBadge::new(self.trash_count).id("workspace-trash-count"))
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, _| {
                        this.trash_pressed_open = this.trash_open;
                    }),
                )
                .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                    let pressed_open = if matches!(event, ClickEvent::Keyboard(_)) {
                        false
                    } else {
                        std::mem::take(&mut this.trash_pressed_open)
                    };
                    if pressed_open && !this.trash_open {
                        return;
                    }
                    this.toggle_trash(window, cx);
                })),
            self.trash_open,
            cx,
        )
        .into_any_element();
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
                    .child(self.task_center.clone())
                    .child(trash_status_button),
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
            .on_action(cx.listener(|this, _: &ToggleAssembleFilm, window, cx| {
                if this.assemble_film.read(cx).is_open() {
                    this.snapshot_assemble_film_locked = false;
                    this.assemble_film
                        .update(cx, |panel, cx| panel.close_panel(cx));
                    this.sync_assemble_film_left_collapse(cx);
                    cx.notify();
                } else {
                    this.open_assemble_film_panel(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenCanvasInlinePrompt, window, cx| {
                let selected = this.selected_canvas_node_ids(cx);
                let Ok(snapshot) = this.app_state.read(cx).handle().semantic_snapshot() else {
                    return;
                };
                this.inline_prompt.update(cx, |panel, cx| {
                    panel.open_for_selection(selected, snapshot.core().clone().into(), window, cx);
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
                    this.dismiss_search(window, cx);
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
        MediaJump, ToggleLeftPanel, WORKSPACE_MODE_CONTROLS, WORKSPACE_MORE_ACTIONS,
        WorkspaceChromeSurface, WorkspaceMoreAction, WorkspaceRegion, WorkspaceRightTab,
        WorkspaceRunScope, WorkspaceShell, assemble_film_drawer_inset,
        assemble_film_left_collapse_needed, assemble_film_panel_width, canvas_overlay_active,
        column_widths, media_jump_target, resolve_run_scope, run_action_copy, run_action_keys,
        workspace_center_width, workspace_left_open, workspace_more_actions,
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
    fn more_menu_offers_version_history_trash_and_assemble_film() {
        assert_eq!(
            WORKSPACE_MORE_ACTIONS,
            [
                WorkspaceMoreAction::VersionHistory,
                WorkspaceMoreAction::Trash,
                WorkspaceMoreAction::AssembleFilm,
            ]
        );
        assert_eq!(
            WORKSPACE_MORE_ACTIONS.map(WorkspaceMoreAction::label_key),
            [
                "project_history.title",
                "project_trash.title",
                "assemble_film.title",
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
    fn compact_more_menu_overflows_share_only_when_the_header_hides_it() {
        assert_eq!(
            workspace_more_actions(false),
            WORKSPACE_MORE_ACTIONS.as_slice()
        );
        assert_eq!(
            workspace_more_actions(true),
            &[
                WorkspaceMoreAction::VersionHistory,
                WorkspaceMoreAction::Trash,
                WorkspaceMoreAction::AssembleFilm,
                WorkspaceMoreAction::Share,
            ]
        );
    }

    #[test]
    fn run_scope_resolves_selected_over_all_and_ignores_empty_canvases() {
        assert_eq!(resolve_run_scope(false, false), WorkspaceRunScope::None);
        assert_eq!(resolve_run_scope(false, true), WorkspaceRunScope::All);
        assert_eq!(resolve_run_scope(true, true), WorkspaceRunScope::Selected);
    }

    #[test]
    fn run_action_copy_names_the_true_scope_in_every_layout() {
        assert_eq!(
            run_action_keys(WorkspaceRunScope::Selected),
            (
                "workspace.titlebar.run_selected",
                "workspace.titlebar.run_selected_tooltip"
            )
        );
        assert_eq!(
            run_action_keys(WorkspaceRunScope::All),
            (
                "workspace.titlebar.run_all",
                "workspace.titlebar.run_all_tooltip"
            )
        );
        assert_eq!(
            run_action_keys(WorkspaceRunScope::None),
            (
                "workspace.titlebar.run",
                "workspace.titlebar.run_empty_tooltip"
            )
        );
    }

    #[test]
    fn run_action_copy_explains_unavailable_states_before_scope() {
        assert_eq!(
            run_action_copy(WorkspaceRunScope::Selected, true, true, true),
            (
                "workspace.titlebar.run_selected",
                "workspace.titlebar.run_search_open"
            )
        );
        assert_eq!(
            run_action_copy(WorkspaceRunScope::All, false, false, true),
            (
                "workspace.titlebar.run_all",
                "workspace.titlebar.run_requires_canvas"
            )
        );
        assert_eq!(
            run_action_copy(WorkspaceRunScope::None, false, true, false),
            (
                "workspace.titlebar.run",
                "workspace.titlebar.run_requires_canvas"
            )
        );
        assert_eq!(
            run_action_copy(WorkspaceRunScope::Selected, false, true, true),
            (
                "workspace.titlebar.run_selected",
                "workspace.titlebar.run_selected_tooltip"
            )
        );
        assert_eq!(
            run_action_copy(WorkspaceRunScope::All, false, true, true),
            (
                "workspace.titlebar.run_all",
                "workspace.titlebar.run_all_tooltip"
            )
        );
    }

    #[test]
    fn workspace_header_reserves_tab_overflow_and_refreshes_run_chrome() {
        let source = include_str!("workspace.rs");
        assert!(source.contains(".min_w(tab_strip_min_width)"));
        assert!(source.contains(".flex_shrink(1.)"));
        assert!(source.contains("this.sync_run_chrome(cx);"));
        assert!(source.contains("self.observed_run_chrome = None;"));
        assert!(source.contains("let tab_menu_min_width ="));
        assert!(source.contains("let tab_label_reserve ="));
        assert!(source.contains("let tab_strip_min_width ="));
    }

    #[test]
    fn workspace_project_switcher_constrains_its_dropdown_flex_item() {
        let source = include_str!("workspace.rs");
        let trigger_start = source
            .find("let project_switcher_trigger = SelectTrigger::new(")
            .expect("project switcher trigger");
        let dropdown_start = source[trigger_start..]
            .find(".dropdown_menu(")
            .map(|offset| trigger_start + offset)
            .expect("project switcher dropdown");
        let wrapper_start = source[trigger_start..]
            .find("let project_switcher = div()")
            .map(|offset| trigger_start + offset)
            .expect("project switcher wrapper");
        let wrapper_end = source[wrapper_start..]
            .find(".child(project_switcher_trigger);")
            .map(|offset| wrapper_start + offset)
            .expect("project switcher wrapper end");
        let trigger = &source[trigger_start..dropdown_start];
        let wrapper = &source[wrapper_start..wrapper_end];
        assert!(trigger.contains(".w_full()"));
        assert!(trigger.contains(".min_w_0()"));
        assert!(!trigger.contains(".max_w("));
        assert!(!trigger.contains(".flex_shrink("));
        assert!(wrapper.contains(".min_w_0()"));
        assert!(wrapper.contains(".max_w(theme.style.layout.reading_width * 0.35)"));
        assert!(wrapper.contains(".flex_shrink(1.)"));
        assert!(source[wrapper_end..].starts_with(".child(project_switcher_trigger);"));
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
        assert!(source.contains(".menu_icon(concept(Concept::Collapse))"));
        let tab_item = concat!("TabItem::new(SharedString::from(", "label))");
        assert!(source.contains(tab_item));
        let icon = concat!(".icon(Icon::new(", "icon))");
        assert!(source.contains(icon));
        assert!(source.contains(".suffix("));
        assert!(source.contains(".with_size(ControlSize::Small)"));
        assert!(source.contains(".min_h(layout.workspace_tab_strip_height)"));
        assert!(source.contains(".h(layout.workspace_top_bar_height)"));
        assert!(source.contains(".px(layout.workspace_tab_strip_padding_x)"));
        assert!(source.contains(".gap(layout.workspace_tab_strip_gap)"));
        assert_eq!(
            source
                .matches(concat!(".child(self.tab", "_bar(cx))"))
                .count(),
            1
        );
        assert!(!source.contains(concat!(".child(tab", "_bar)")));
        let helper = concat!("workspace_tab_", "title(");
        assert!(!source.contains(helper));
        let legacy = concat!("tab_", "style(");
        assert!(!source.contains(legacy));
    }

    #[test]
    fn workspace_run_button_announces_scope_in_tooltip_and_accessibility_label() {
        let source = include_str!("workspace.rs");
        assert!(source.contains(".accessibility_label(run_tooltip)"));
        assert!(source.contains(".child(run_scope_label(run_label, cx))"));
        assert!(source.contains("\"workspace.titlebar.run_selected\""));
        assert!(source.contains("\"workspace.titlebar.run_all\""));
        assert!(source.contains("\"workspace.titlebar.run_empty_tooltip\""));
    }

    #[test]
    fn assemble_film_panel_width_preserves_the_center_minimum() {
        assert_eq!(
            assemble_film_panel_width(px(460.), px(960.), px(232.), px(0.)),
            px(308.)
        );
        assert_eq!(
            assemble_film_panel_width(px(460.), px(960.), px(0.), px(0.)),
            px(460.)
        );
        assert_eq!(
            assemble_film_panel_width(px(460.), px(960.), px(0.), px(320.)),
            px(460.)
        );
        assert_eq!(
            assemble_film_panel_width(px(460.), px(1280.), px(232.), px(0.)),
            px(460.)
        );
    }

    #[test]
    fn assemble_film_panel_collapse_tracks_panel_widths_and_restores_when_wide() {
        assert!(assemble_film_left_collapse_needed(
            px(944.),
            px(232.),
            px(460.)
        ));
        assert!(assemble_film_left_collapse_needed(
            px(1084.),
            px(232.),
            px(460.)
        ));
        assert!(assemble_film_left_collapse_needed(
            px(1264.),
            px(420.),
            px(460.)
        ));
        assert!(!assemble_film_left_collapse_needed(
            px(1264.),
            px(232.),
            px(460.)
        ));
        assert!(!assemble_film_left_collapse_needed(
            px(944.),
            px(0.),
            px(460.)
        ));
        assert!(!assemble_film_left_collapse_needed(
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
        for (show_left, show_right) in [(false, false), (true, false), (false, true), (true, true)]
        {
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
    fn assemble_film_drawer_inset_accounts_for_the_visible_right_panel() {
        assert_eq!(
            assemble_film_drawer_inset(true, px(460.), Some(px(400.))),
            px(60.)
        );
        assert_eq!(
            assemble_film_drawer_inset(true, px(460.), Some(px(460.))),
            px(0.)
        );
        assert_eq!(
            assemble_film_drawer_inset(true, px(460.), Some(px(520.))),
            px(0.)
        );
        assert_eq!(assemble_film_drawer_inset(true, px(460.), None), px(460.));
        assert_eq!(
            assemble_film_drawer_inset(false, px(460.), Some(px(400.))),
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
        let canvas_b =
            app::WorkspacePath::parse("canvases/story/canvas.json").expect("canvas path");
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
                let canvas =
                    app::WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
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

    #[test]
    fn media_paths_map_to_asset_types() {
        assert_eq!(
            crate::workspace::media_asset_type("media/outputs/shot.mp4"),
            app::AssetType::Video
        );
        assert_eq!(
            crate::workspace::media_asset_type("media/imports/take.PNG"),
            app::AssetType::Image
        );
        assert_eq!(
            crate::workspace::media_asset_type("media/imports/line.wav"),
            app::AssetType::Audio
        );
        assert_eq!(
            crate::workspace::media_asset_type("docs/brief.md"),
            app::AssetType::Document
        );
        assert_eq!(
            crate::workspace::media_asset_type("other/unknown"),
            app::AssetType::Other
        );
    }

    #[test]
    fn media_jump_order_prefers_canvas_then_entity_then_project_file_then_unavailable() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(handle.create_semantic_project(app::NewSemanticProject::new(
                directory.path().to_path_buf(),
                "Media jump",
            )))
            .expect("project created");
        let entity_path = app::WorkspacePath::parse("entities/hero.xml").expect("entity path");
        runtime
            .block_on(handle.write_project_file(
                &entity_path,
                "<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Base\"><desc /><media id=\"portrait\" src=\"media/imports/hero.png\" /></variant></entity>",
                None,
            ))
            .expect("entity written");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        let snapshot = handle.semantic_snapshot().expect("snapshot");
        let entity_media = snapshot
            .resolve_reference("@{hero/default/portrait}")
            .expect("entity media");
        assert_eq!(
            media_jump_target(&entity_media, snapshot.as_ref(), true),
            MediaJump::Canvas
        );
        assert_eq!(
            media_jump_target(&entity_media, snapshot.as_ref(), false),
            MediaJump::Entity("hero".to_owned())
        );
        let project_media = snapshot
            .resolve_reference("@{media:imports/portrait.png}")
            .expect("project media");
        assert_eq!(
            media_jump_target(&project_media, snapshot.as_ref(), false),
            MediaJump::File(
                app::WorkspacePath::parse("media/imports/portrait.png").expect("media path")
            )
        );
        let second_directory = tempfile::tempdir().expect("second project directory");
        runtime
            .block_on(handle.create_semantic_project(app::NewSemanticProject::new(
                second_directory.path().to_path_buf(),
                "Empty",
            )))
            .expect("second project created");
        let empty_snapshot = handle.semantic_snapshot().expect("empty snapshot");
        assert_eq!(
            media_jump_target(&entity_media, empty_snapshot.as_ref(), false),
            MediaJump::Unavailable
        );
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn assemble_film_follows_snapshots_without_a_canvas_notification(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        crate::state::runtime::install(runtime.handle().clone());
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(handle.create_semantic_project(app::NewSemanticProject::new(
                directory.path().to_path_buf(),
                "Film",
            )))
            .expect("project created");
        let write = |path: &str, body: &str| {
            let path = app::WorkspacePath::parse(path).expect("workspace path");
            runtime
                .block_on(handle.write_project_file(&path, body, None))
                .expect("file written");
            runtime
                .block_on(handle.refresh_semantic_snapshot())
                .expect("snapshot refreshed");
        };
        write(
            "canvases/main/nodes/shot_a.xml",
            "<video-gen id=\"shot_a\" name=\"Shot A\"><params provider=\"studio\" model=\"video-preview\" duration=\"4\" /><prompt>first shot</prompt></video-gen>",
        );
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let (shell, window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let prefs = cx.new(|cx| UiPreferences::new(handle.clone(), None, cx));
            WorkspaceShell::new(app_state, prefs, window, cx)
        });
        wait_until(&runtime, window, "workspace canvas", |window| {
            window.update(|_, cx| shell.read(cx).has_semantic_canvas())
        });
        window.update(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_assemble_film_panel(window, cx));
        });
        wait_until(&runtime, window, "missing shot listed", |window| {
            window.update(|_, cx| {
                shell
                    .read(cx)
                    .assemble_film_state(cx)
                    .timeline
                    .as_ref()
                    .is_some_and(|timeline| {
                        timeline
                            .missing_video
                            .iter()
                            .any(|shot| shot.node_id == "shot_a")
                    })
            })
        });
        window.update(|_, cx| {
            shell.update(cx, |shell, _| shell.canvas_observation = None);
        });
        write(
            "canvases/main/results/shot_a.json",
            "{\"version\":2,\"node\":\"shot_a\",\"src\":\"media/outputs/shot_a.mp4\"}",
        );
        wait_until(&runtime, window, "adopted clip listed", |window| {
            window.update(|_, cx| {
                shell
                    .read(cx)
                    .assemble_film_state(cx)
                    .timeline
                    .as_ref()
                    .is_some_and(|timeline| {
                        timeline.clips.iter().any(|clip| clip.node_id == "shot_a")
                    })
            })
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn workspace_search_focuses_query_and_restores_previous_focus_on_escape(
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
        });
        let previous = window.update(|_, cx| shell.read(cx).main_focus.clone());
        window.update(|window, cx| {
            window.focus(&previous, cx);
            shell.update(cx, |shell, cx| shell.toggle_search(window, cx));
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
            assert!(shell.read(cx).show_search);
            assert_ne!(window.focused(cx), Some(previous.clone()));
            assert!(window.context_stack().iter().any(|context| {
                context
                    .primary()
                    .is_some_and(|entry| entry.key.as_ref() == "Input")
            }));
        });
        window.simulate_input("notes");
        window.simulate_keystrokes("escape");
        window.update(|_, cx| {
            assert!(shell.read(cx).show_search);
        });
        window.simulate_keystrokes("escape");
        window.update(|window, cx| {
            assert!(!shell.read(cx).show_search);
            assert_eq!(window.focused(cx), Some(previous));
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn workspace_search_dismissal_falls_back_to_trigger_and_keeps_other_focus(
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
        });
        let stale_focus = window.update(|_, cx| cx.focus_handle());
        let trigger = window.update(|_, cx| shell.read(cx).search_trigger_focus.clone());
        let main_focus = window.update(|_, cx| shell.read(cx).main_focus.clone());
        let status_focus = window.update(|_, cx| shell.read(cx).status_focus.clone());
        window.update(|window, cx| {
            window.focus(&stale_focus, cx);
            shell.update(cx, |shell, cx| shell.toggle_search(window, cx));
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let search = window.update(|_, cx| shell.read(cx).search.clone());
        window.update(|_, cx| {
            search.update(cx, |_, cx| cx.emit(crate::workspace::search::CloseSearch));
        });
        window.update(|window, cx| {
            assert!(!shell.read(cx).show_search);
            assert_eq!(window.focused(cx), Some(trigger.clone()));
        });
        window.update(|window, cx| {
            window.focus(&main_focus, cx);
            shell.update(cx, |shell, cx| {
                shell.open_search(window, cx);
                shell.search_previous_focus = Some(stale_focus.downgrade());
            });
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        window.update(|_, cx| {
            search.update(cx, |_, cx| cx.emit(crate::workspace::search::CloseSearch));
        });
        window.update(|window, cx| {
            assert!(!shell.read(cx).show_search);
            assert_eq!(window.focused(cx), Some(trigger.clone()));
            assert_ne!(window.focused(cx), Some(stale_focus.clone()));
        });
        window.update(|window, cx| {
            window.focus(&main_focus, cx);
            shell.update(cx, |shell, cx| shell.toggle_search(window, cx));
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
            window.focus(&status_focus, cx);
        });
        window.update(|_, cx| {
            search.update(cx, |_, cx| cx.emit(crate::workspace::search::CloseSearch));
        });
        window.update(|window, cx| {
            assert!(!shell.read(cx).show_search);
            assert_eq!(window.focused(cx), Some(status_focus));
        });
        window.update(|window, cx| {
            window.focus(&main_focus, cx);
            shell.update(cx, |shell, cx| shell.toggle_search(window, cx));
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let document = app::WorkspacePath::parse("docs/script.md").expect("document path");
        window.update(|_, cx| {
            search.update(cx, |_, cx| {
                cx.emit(crate::workspace::search::OpenSearchDocument(document))
            });
        });
        window.update(|window, cx| {
            assert!(!shell.read(cx).show_search);
            assert!(shell.read(cx).search_previous_focus.is_none());
            assert_ne!(window.focused(cx), Some(main_focus));
            assert_ne!(window.focused(cx), Some(trigger));
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }
}
