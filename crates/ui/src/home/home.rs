use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use app::{
    ApprovalRequest, SemanticSnapshot, TaskSnapshot, TaskState, TaskType,
};
use chrono::Timelike;
use gpui_kit::Size as GeometrySize;
use gpui_kit::assets::IconName;
use gpui_kit::base::motion::MotionStatus;
use gpui_kit::base::{ElementExt as _, h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::TextareaState;
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, Category, TypographyRole};

use crate::design::icons::{Concept, concept};
use crate::design::media::attachment::AttachmentChip;
use crate::design::media::cache::{DecodeTier, ThumbnailCache, ThumbnailRequest};
use crate::design::media::frame::{MediaFit, MediaItem, MediaSource};
use crate::design::task_center::{
    SOURCE_SEPARATOR, generation_task_action, task_failure_reason, task_generation_title,
    task_identity_title, task_phase_label, task_project_directory, task_progress_percent,
    task_result_unknown_accepted, task_result_unknown_detail, task_source_detail,
    task_source_label, task_state_label, task_type_label_for_name,
};
use crate::design::toast::Toast;
use crate::design::{
    AppMenu, AppMenuItem, CoverArt, DropZone, EmptyState, EmptyStateVariant, Field, FieldRow,
    HorizontalScroller, IconButton, InlineAlert, InputField, PageScaffold, PageWidth, Row,
    ScrollRegion, SectionHeader, SegmentedControl, SegmentedItem, SelectTrigger, StatusBadge,
    StatusDot, StatusTone, Surface, TextareaField, action_button, action_button_sized, scaled,
    typography,
};
use crate::format;
use crate::home::new_project::{
    OpenProjectCallback, ProjectOpenFailure, open_project_request, pick_and_open_project,
    show_identity_conflict_dialog, show_legacy_migration_dialog, show_new_project_dialog,
};
use crate::home::projects::{
    ProjectDetails, load_project_details, project_card_surface, project_metadata,
};
use crate::layout::{HeightClass, WindowClass};
use crate::motion::{self, MotionChannel, MotionDuration, MotionEasing};
use crate::shell::menu_and_window::OpenCommandPalette;
use crate::shell::root::{Navigate, Route, SettingsSection};
use crate::state::runtime::{run_task, runtime_unavailable};
use crate::state::{AppState, AppStateEvent, ErrorCenter, UiPreferences};

const MAX_ATTACHMENTS: usize = 20;
const ATTACHMENT_LIMIT_CODE: &str = "error.home.attachment_limit";
const ACTIVITY_LIMIT: usize = 5;
const MENU_COMMAND_LIMIT: usize = 10;
const RECENT_LIMIT: usize = 4;
const HOME_PROJECT_COVER_ASPECT: f32 = 2.4;
const THUMBNAIL_BUDGET: usize = 16_777_216;

type QuickStartTemplate = (
    &'static str,
    &'static str,
    &'static str,
    IconName,
    Category,
    Option<&'static str>,
);

thread_local! {
    static REVEAL_CONSUMED: Cell<bool> = const { Cell::new(false) };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActivityFilter {
    All,
    NeedsAttention,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActivityEmpty {
    NoActivity,
    NoMatches,
}

impl ActivityEmpty {
    fn from_contents(activity_empty: bool) -> Self {
        if activity_empty {
            Self::NoActivity
        } else {
            Self::NoMatches
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::NoActivity => concept(Concept::Projects),
            Self::NoMatches => concept(Concept::Copied),
        }
    }

    fn title_key(self) -> &'static str {
        match self {
            Self::NoActivity => "home.activity.start_empty",
            Self::NoMatches => "home.activity.attention_empty",
        }
    }

    #[cfg(test)]
    fn offers_start_actions(self) -> bool {
        match self {
            Self::NoActivity => true,
            Self::NoMatches => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RevealState {
    Unseen,
    Priming,
    Revealing,
    Finished,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RevealStart {
    Prime,
    Finish,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StartBlock {
    Busy,
    ProjectSwitching,
    Loading,
    NoModel,
    EmptyDraft,
}

#[derive(Clone)]
enum ActivityAction {
    Retry(app::TaskId),
    Open(Option<PathBuf>),
    GenerationTask {
        id: app::TaskId,
        accepted: bool,
    },
}

#[derive(Clone)]
struct ActivityEntry {
    id: String,
    title: String,
    detail: String,
    tone: StatusTone,
    needs_attention: bool,
    target: Option<PathBuf>,
    target_node: Option<app::NodeId>,
    action: Option<ActivityAction>,
}

struct StartInput {
    draft_empty: bool,
    attachments_empty: bool,
    new_project: bool,
    busy: bool,
    project_switching: bool,
    models_loading: bool,
    has_model: bool,
}

#[derive(Clone, Copy)]
struct QuickStartWidth(Option<Pixels>);

#[derive(Clone, Copy)]
struct RecentWidth(Option<Pixels>);

pub struct HomeView {
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    composer: Entity<TextareaState>,
    region_focus: FocusHandle,
    attachments: Vec<app::Attachment>,
    pending_attachment_paths: Vec<PathBuf>,
    attachment_importing: bool,
    attachment_import_generation: u64,
    project_generation: u64,
    window_handle: AnyWindowHandle,
    thumbnail_cache: Entity<ThumbnailCache>,
    thumbnail_key: Vec<(ElementId, u64)>,
    thumbnail_scale: f32,
    text_models: Vec<app::TextModelChoice>,
    text_models_loaded: bool,
    text_models_failed: bool,
    text_models_generation: u64,
    selected_model: Option<app::ModelSelection>,
    create_new_project: bool,
    project_switching: bool,
    starting: bool,
    activity_filter: ActivityFilter,
    resuming_tasks: HashSet<app::TaskId>,
    dismissing_tasks: HashSet<app::TaskId>,
    still_unknown_tasks: HashSet<app::TaskId>,
    recent_details: HashMap<PathBuf, ProjectDetails>,
    recent_generation: u64,
    reveal: RevealState,
    reveal_started: Option<Instant>,
    new_project_dialog: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl HomeView {
    pub fn new(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 8)
                .placeholder(t!("home.composer.placeholder_1").into_owned())
        });
        let composer_focus = composer.read(cx).focus_handle(cx);
        let handle = app_state.read(cx).handle().clone();
        let thumbnail_cache =
            cx.new(|cx| ThumbnailCache::new(handle.clone(), THUMBNAIL_BUDGET, cx));
        let region_focus = cx.focus_handle();
        let mut subscriptions = vec![cx.subscribe(
            &app_state,
            |this, _, event: &AppStateEvent, cx| match event {
                AppStateEvent::SnapshotReplaced => {
                    this.load_recent_details(cx);
                    this.load_text_models(cx);
                    cx.notify();
                }
                AppStateEvent::ProjectsListChanged => {
                    this.load_recent_details(cx);
                    cx.notify();
                }
                AppStateEvent::ProjectChanged => {
                    this.project_generation = this.project_generation.wrapping_add(1);
                    this.project_switching = false;
                    this.create_new_project = false;
                    this.attachments.clear();
                    this.pending_attachment_paths.clear();
                    this.attachment_importing = false;
                    this.load_recent_details(cx);
                    cx.notify();
                }
                AppStateEvent::SettingsChanged => this.load_text_models(cx),
                AppStateEvent::TasksUpdated => {
                    let live = this
                        .app_state
                        .read(cx)
                        .tasks()
                        .iter()
                        .map(|task| task.id().clone())
                        .collect::<HashSet<_>>();
                    this.resuming_tasks.retain(|id| live.contains(id));
                    this.dismissing_tasks.retain(|id| live.contains(id));
                    this.still_unknown_tasks.retain(|id| live.contains(id));
                    cx.notify();
                }
                AppStateEvent::PendingInteractionsUpdated => cx.notify(),
                AppStateEvent::DocumentChanged
                | AppStateEvent::ExternalChange { .. }
                | AppStateEvent::CapabilitiesChanged
                | AppStateEvent::LocalModelsChanged
                | AppStateEvent::RepositoryChanged
                | AppStateEvent::TrashChanged
                | AppStateEvent::PluginsChanged
                | AppStateEvent::PluginSettingsChanged { .. }
                | AppStateEvent::PluginActivityChanged { .. }
                | AppStateEvent::PluginNodeStatusChanged { .. }
                | AppStateEvent::UpdateChanged
                | AppStateEvent::OpenGenerationNode
                | AppStateEvent::SessionOpenRequested => {}
            },
        )];
        subscriptions.push(cx.subscribe(
            &composer,
            |_, _, event: &gpui_kit::component::input::InputEvent, cx| {
                if matches!(event, gpui_kit::component::input::InputEvent::Change) {
                    cx.notify();
                }
            },
        ));
        subscriptions.push(cx.on_focus(&composer_focus, window, |_, _, cx| cx.notify()));
        subscriptions.push(cx.on_blur(&composer_focus, window, |_, _, cx| cx.notify()));
        subscriptions.push(cx.observe_window_activation(window, |_, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&thumbnail_cache, |_, _, cx| cx.notify()));
        let mut view = Self {
            app_state,
            prefs,
            composer,
            region_focus,
            attachments: Vec::new(),
            pending_attachment_paths: Vec::new(),
            attachment_importing: false,
            attachment_import_generation: 0,
            project_generation: 0,
            window_handle: window.window_handle(),
            thumbnail_cache,
            thumbnail_key: Vec::new(),
            thumbnail_scale: 0.,
            text_models: Vec::new(),
            text_models_loaded: false,
            text_models_failed: false,
            text_models_generation: 0,
            selected_model: None,
            create_new_project: false,
            project_switching: false,
            starting: false,
            activity_filter: ActivityFilter::All,
            resuming_tasks: HashSet::new(),
            dismissing_tasks: HashSet::new(),
            still_unknown_tasks: HashSet::new(),
            recent_details: HashMap::new(),
            recent_generation: 0,
            reveal: RevealState::Unseen,
            reveal_started: None,
            new_project_dialog: None,
            _subscriptions: subscriptions,
        };
        view.load_text_models(cx);
        view.load_recent_details(cx);
        view
    }

    fn current_directory(&self, cx: &App) -> Option<PathBuf> {
        self.app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf())
    }

    fn composer_focused(&self, window: &Window, cx: &App) -> bool {
        self.composer.read(cx).focus_handle(cx).is_focused(window) && window.is_window_active()
    }

    fn load_recent_details(&mut self, cx: &mut Context<Self>) {
        self.recent_generation = self.recent_generation.wrapping_add(1);
        self.recent_details.clear();
        let generation = self.recent_generation;
        let handle = self.app_state.read(cx).handle().clone();
        let directories = self
            .app_state
            .read(cx)
            .projects()
            .iter()
            .take(RECENT_LIMIT)
            .map(|project| project.directory().to_path_buf())
            .collect::<Vec<_>>();
        for directory in directories {
            self.recent_details
                .insert(directory.clone(), ProjectDetails::Loading);
            let handle = handle.clone();
            cx.spawn(async move |this, cx| {
                let details = load_project_details(&handle, &directory).await;
                if let Err(error) = this.update(cx, |view, cx| {
                    if view.recent_generation == generation {
                        view.recent_details.insert(directory, details);
                        cx.notify();
                    }
                }) {
                    logging::debug!(reason = ?error, "recent project overview dropped");
                }
            })
            .detach();
        }
    }

    fn load_text_models(&mut self, cx: &mut Context<Self>) {
        self.text_models_generation = self.text_models_generation.wrapping_add(1);
        let generation = self.text_models_generation;
        self.text_models_loaded = false;
        self.text_models_failed = false;
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let models = handle.text_model_choices().await;
            if let Err(error) = this.update(cx, |view, cx| {
                if view.text_models_generation != generation {
                    return;
                }
                view.text_models_loaded = true;
                match models {
                    Ok(models) => {
                        let previous = view.selected_model.take();
                        view.selected_model = previous.and_then(|selection| {
                            models
                                .iter()
                                .find(|choice| choice.selection() == &selection)
                                .map(|choice| choice.selection().clone())
                        });
                        view.text_models = models;
                    }
                    Err(error) => {
                        view.text_models_failed = true;
                        ErrorCenter::report("home.text_models", error, cx);
                    }
                }
                cx.notify();
            }) {
                logging::debug!(reason = ?error, "home model list dropped");
            }
        })
        .detach();
    }

    fn selected_selection(&self) -> Option<app::ModelSelection> {
        self.selected_model.clone().or_else(|| {
            self.text_models
                .first()
                .map(|choice| choice.selection().clone())
        })
    }

    fn start_input(&self, cx: &App) -> StartInput {
        StartInput {
            draft_empty: self.composer.read(cx).value().trim().is_empty(),
            attachments_empty: self.attachments.is_empty(),
            new_project: self.create_new_project || self.current_directory(cx).is_none(),
            busy: self.starting,
            project_switching: self.project_switching,
            models_loading: !self.text_models_loaded && !self.text_models_failed,
            has_model: !self.text_models.is_empty(),
        }
    }

    fn start_block(&self, cx: &App) -> Option<StartBlock> {
        start_block_reason(&self.start_input(cx))
    }

    fn start_creation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.start_block(cx).is_some() {
            return;
        }
        let text = self.composer.read(cx).value().to_string();
        if self.start_input(cx).new_project {
            self.open_new_project(Some(text), window, cx);
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let selection = self.selected_selection();
        let message = app::UserMessage::new(text).with_attachments(self.attachments.clone());
        self.starting = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let session = handle.open_agent_session(None).await;
            let session = match this.update_in(cx, |view, _, cx| match session {
                Ok(session) => Some(session),
                Err(error) => {
                    view.starting = false;
                    ErrorCenter::report("home.start", error, cx);
                    cx.notify();
                    None
                }
            }) {
                Ok(Some(session)) => session,
                Ok(None) => return,
                Err(error) => {
                    logging::warn!(reason = ?error, "home view released before session opened");
                    return;
                }
            };
            let request = app::AgentMessage::new(
                session,
                message,
                app::RunOptions {
                    delivery: None,
                    selection,
                },
            );
            let sent = handle.send_agent_message(request).await;
            let updated = this.update_in(cx, |view, window, cx| {
                view.starting = false;
                match sent {
                    Ok(_) => {
                        view.attachments.clear();
                        view.composer
                            .update(cx, |input, cx| input.set_value("", window, cx));
                        cx.emit(Navigate(Route::Workspace));
                    }
                    Err(error) => ErrorCenter::report("home.start", error, cx),
                }
                cx.notify();
            });
            if let Err(error) = updated {
                logging::warn!(reason = ?error, "home view released before sending");
            }
        })
        .detach();
    }

    fn open_new_project(
        &mut self,
        initial_prompt: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dialog = show_new_project_dialog(initial_prompt, self.app_state.clone(), window, cx);
        self.new_project_dialog =
            Some(cx.subscribe(&dialog, |_, _, event: &Navigate, cx| cx.emit(event.clone())));
    }

    fn choose_new_project(&mut self, cx: &mut Context<Self>) {
        if self.starting || self.project_switching {
            return;
        }
        self.project_generation = self.project_generation.wrapping_add(1);
        self.create_new_project = true;
        self.attachments.clear();
        self.pending_attachment_paths.clear();
        self.attachment_importing = false;
        cx.notify();
    }

    fn select_project(&mut self, directory: PathBuf, cx: &mut Context<Self>) {
        if self.starting || self.project_switching {
            return;
        }
        if !self.create_new_project
            && self.current_directory(cx).as_deref() == Some(directory.as_path())
        {
            return;
        }
        self.project_generation = self.project_generation.wrapping_add(1);
        self.create_new_project = false;
        self.pending_attachment_paths.clear();
        self.attachment_importing = false;
        if self.current_directory(cx).as_deref() == Some(directory.as_path()) {
            cx.notify();
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let app_state = self.app_state.clone();
        let window_handle = self.window_handle;
        let generation = self.project_generation;
        self.project_switching = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let opened = open_project_request(&handle, directory.clone()).await;
            match opened {
                Ok(()) => {
                    if let Err(error) = this.update(cx, |view, cx| {
                        view.project_switching = false;
                        if view.project_generation == generation {
                            view.attachments.clear();
                            view.thumbs_cleared();
                        }
                        cx.notify();
                    }) {
                        logging::debug!(reason = ?error, "home project switch dropped");
                    }
                }
                Err(failure) => {
                    if let Err(error) = this.update(cx, |view, cx| {
                        view.project_switching = false;
                        cx.notify();
                    }) {
                        logging::debug!(reason = ?error, "home project switch dropped");
                    }
                    let on_started: OpenProjectCallback = {
                        let this = this.clone();
                        Rc::new(move |_: &mut Window, cx: &mut App| {
                            if let Some(this) = this.upgrade() {
                                this.update(cx, |_, cx| cx.emit(Navigate(Route::Workspace)));
                            }
                        })
                    };
                    cx.update(|cx| match failure {
                        ProjectOpenFailure::IdentityConflict(conflicts) => {
                            let on_started = on_started.clone();
                            if let Err(error) = window_handle.update(cx, move |_, window, cx| {
                                show_identity_conflict_dialog(
                                    app_state, directory, conflicts, on_started, window, cx,
                                );
                            }) {
                                logging::warn!(
                                    reason = ?error,
                                    "identity conflict dialog failed"
                                );
                            }
                        }
                        ProjectOpenFailure::Legacy(inspection) => {
                            if let Err(error) = window_handle.update(cx, move |_, window, cx| {
                                show_legacy_migration_dialog(
                                    app_state, inspection, on_started, window, cx,
                                );
                            }) {
                                logging::warn!(
                                    reason = ?error,
                                    "legacy migration dialog failed"
                                );
                            }
                        }
                        ProjectOpenFailure::Error(error) => {
                            ErrorCenter::report("home.open_project", error, cx);
                        }
                    });
                }
            }
        })
        .detach();
    }

    fn open_recent_project(&mut self, directory: PathBuf, cx: &mut Context<Self>) {
        if self.project_switching || self.starting {
            return;
        }
        self.project_generation = self.project_generation.wrapping_add(1);
        self.pending_attachment_paths.clear();
        self.attachment_importing = false;
        let handle = self.app_state.read(cx).handle().clone();
        let app_state = self.app_state.clone();
        let window_handle = self.window_handle;
        self.project_switching = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            match open_project_request(&handle, directory.clone()).await {
                Ok(()) => {
                    if let Err(error) = this.update(cx, |view, cx| {
                        view.project_switching = false;
                        cx.emit(Navigate(Route::Workspace));
                        cx.notify();
                    }) {
                        logging::debug!(reason = ?error, "home recent project open dropped");
                    }
                }
                Err(ProjectOpenFailure::IdentityConflict(conflicts)) => {
                    if let Err(error) = this.update(cx, |view, cx| {
                        view.project_switching = false;
                        cx.notify();
                    }) {
                        logging::debug!(reason = ?error, "home recent project open dropped");
                    }
                    let on_opened = {
                        let this = this.clone();
                        Rc::new(move |_: &mut Window, cx: &mut App| {
                            if let Some(this) = this.upgrade() {
                                this.update(cx, |_, cx| cx.emit(Navigate(Route::Workspace)));
                            }
                        })
                    };
                    cx.update(|cx| {
                        if let Err(error) = window_handle.update(cx, |_, window, cx| {
                            show_identity_conflict_dialog(
                                app_state, directory, conflicts, on_opened, window, cx,
                            );
                        }) {
                            logging::warn!(reason = ?error, "identity conflict dialog failed");
                        }
                    });
                }
                Err(ProjectOpenFailure::Legacy(inspection)) => {
                    if let Err(error) = this.update(cx, |view, cx| {
                        view.project_switching = false;
                        cx.notify();
                    }) {
                        logging::debug!(reason = ?error, "home recent project open dropped");
                    }
                    let on_started = {
                        let this = this.clone();
                        Rc::new(move |_: &mut Window, cx: &mut App| {
                            if let Some(this) = this.upgrade() {
                                this.update(cx, |_, cx| cx.emit(Navigate(Route::Workspace)));
                            }
                        })
                    };
                    cx.update(|cx| {
                        if let Err(error) = window_handle.update(cx, move |_, window, cx| {
                            show_legacy_migration_dialog(
                                app_state, inspection, on_started, window, cx,
                            );
                        }) {
                            logging::warn!(reason = ?error, "legacy migration dialog failed");
                        }
                    });
                }
                Err(ProjectOpenFailure::Error(error)) => {
                    if let Err(update_error) = this.update(cx, |view, cx| {
                        view.project_switching = false;
                        ErrorCenter::report("home.open_project", error, cx);
                        cx.notify();
                    }) {
                        logging::debug!(
                            reason = ?update_error,
                            "home recent project open dropped"
                        );
                    }
                }
            }
        })
        .detach();
    }

    fn thumbs_cleared(&mut self) {
        self.thumbnail_key.clear();
        self.thumbnail_scale = 0.;
    }

    fn pick_attachments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.attachment_block(cx).is_some() {
            return;
        }
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t!("home.composer.attach").into_owned().into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = receiver.await;
            match picked {
                Ok(Ok(Some(paths))) => {
                    if let Err(error) = this.update(cx, |view, cx| {
                        view.add_attachment_paths(paths, cx);
                    }) {
                        logging::warn!(reason = ?error, "home view released before attachments");
                    }
                }
                Ok(Ok(None)) => {}
                Ok(Err(_)) | Err(_) => {
                    if let Err(error) = this.update_in(cx, |_, window, cx| {
                        Toast::error(t!("home.composer.attach_picker_failed").into_owned())
                            .push(window, cx);
                    }) {
                        logging::warn!(reason = ?error, "home picker toast failed");
                    }
                }
            }
        })
        .detach();
    }

    fn attachment_block(&self, cx: &App) -> Option<&'static str> {
        if self.starting {
            return Some("home.composer.starting");
        }
        if self.project_switching {
            return Some("home.composer.project_switching");
        }
        attachment_rejection(
            self.attachments.len(),
            self.create_new_project || self.current_directory(cx).is_none(),
        )
    }

    fn add_attachment_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if paths.is_empty() || self.attachment_block(cx).is_some() {
            return;
        }
        self.pending_attachment_paths.extend(paths);
        self.start_attachment_import(cx);
    }

    fn start_attachment_import(&mut self, cx: &mut Context<Self>) {
        if self.attachment_importing || self.pending_attachment_paths.is_empty() {
            return;
        }
        let paths = std::mem::take(&mut self.pending_attachment_paths);
        self.attachment_importing = true;
        self.attachment_import_generation = self.attachment_import_generation.wrapping_add(1);
        let import_generation = self.attachment_import_generation;
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.project_generation;
        let project = self.current_directory(cx);
        cx.spawn(async move |this, cx| {
            let mut stale = false;
            for path in paths {
                let imported = handle.import_attachment(path).await;
                let Some(this) = this.upgrade() else {
                    return;
                };
                let applied = this.update(cx, |view, cx| {
                    if view.project_generation != generation
                        || view.current_directory(cx) != project
                    {
                        return false;
                    }
                    match imported {
                        Ok(attachment) => {
                            if app::WorkspacePath::parse(attachment.path()).is_err() {
                                ErrorCenter::report(
                                    "home.attach",
                                    app::AppError::new(app::ErrorCode::from_static(
                                        "agent.attachment_invalid",
                                    )),
                                    cx,
                                );
                            } else if view.attachments.len() < MAX_ATTACHMENTS {
                                view.attachments.push(attachment);
                            }
                            cx.notify();
                        }
                        Err(error) => ErrorCenter::report("home.attach", error, cx),
                    }
                    true
                });
                if !applied {
                    stale = true;
                    break;
                }
            }
            if let Err(error) = this.update(cx, |view, cx| {
                if view.attachment_import_generation == import_generation {
                    view.attachment_importing = false;
                }
                if !stale && view.project_generation == generation {
                    view.start_attachment_import(cx);
                }
                cx.notify();
            }) {
                logging::debug!(reason = ?error, "home attachment import dropped");
            }
        })
        .detach();
    }

    fn restore_text_attachment(
        &mut self,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Ok(workspace_path) = app::WorkspacePath::parse(&path) else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let generation = self.project_generation;
        let project = self.current_directory(cx);
        cx.spawn_in(window, async move |this, cx| {
            let read = handle.read_project_file(&workspace_path).await;
            let text = match read {
                Ok(bytes) => String::from_utf8(bytes).ok(),
                Err(_) => None,
            };
            if let Err(error) = this.update_in(cx, |view, window, cx| {
                if view.project_generation != generation || view.current_directory(cx) != project {
                    return;
                }
                match text {
                    Some(text) => {
                        view.composer.update(cx, |input, cx| {
                            input.set_value(text, window, cx);
                        });
                        view.attachments
                            .retain(|attachment| attachment.path() != path);
                        cx.notify();
                    }
                    None => {
                        Toast::error(t!("home.composer.restore_failed").into_owned())
                            .push(window, cx);
                    }
                }
            }) {
                logging::warn!(reason = ?error, "home restore dropped");
            }
        })
        .detach();
    }

    fn remove_attachment(&mut self, path: &str, cx: &mut Context<Self>) {
        self.attachments
            .retain(|attachment| attachment.path() != path);
        cx.notify();
    }

    fn fill_template(&mut self, prompt_key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = t!(prompt_key).into_owned();
        self.composer.update(cx, |input, cx| {
            input.set_value(prompt, window, cx);
            input.focus(window, cx);
        });
    }

    fn cancel_task(&mut self, id: app::TaskId, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        if let Err(error) = handle.cancel(&id) {
            ErrorCenter::report("home.task_cancel", error, cx);
        }
    }

    fn retry_task(&mut self, id: app::TaskId, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        if let Err(error) = handle.retry(&id) {
            ErrorCenter::report("home.task_retry", error, cx);
        }
    }

    fn open_activity_target(
        &mut self,
        directory: Option<PathBuf>,
        node: Option<app::NodeId>,
        cx: &mut Context<Self>,
    ) {
        if let Some(node) = node {
            self.app_state.update(cx, |state, cx| {
                state.request_generation_node(directory, node, cx);
            });
            return;
        }
        let current = self.current_directory(cx);
        match directory {
            Some(directory) if current.as_deref() != Some(directory.as_path()) => {
                self.open_recent_project(directory, cx);
            }
            _ => {
                if self.app_state.read(cx).project().is_some() {
                    cx.emit(Navigate(Route::Workspace));
                }
            }
        }
    }

    fn resume_generation_task(
        &mut self,
        id: app::TaskId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.resuming_tasks.contains(&id) {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        self.resuming_tasks.insert(id.clone());
        self.still_unknown_tasks.remove(&id);
        cx.notify();
        let view = cx.weak_entity();
        cx.spawn_in(window, async move |_this, cx| {
            let result = match handle.resume_semantic_generation(id.clone()) {
                Ok(task) => run_task(Ok(task))
                    .await
                    .unwrap_or_else(|_| Err(runtime_unavailable())),
                Err(error) => Err(error),
            };
            let applied = cx.update(|window, cx| {
                let Some(view) = view.upgrade() else {
                    return;
                };
                view.update(cx, |this, cx| {
                    this.resuming_tasks.remove(&id);
                    match result {
                        Ok(candidates) => {
                            this.still_unknown_tasks.remove(&id);
                            let message = if candidates.is_empty() {
                                t!("tasks.notice.resume_empty")
                            } else {
                                t!("tasks.notice.resumed")
                            };
                            Toast::info(message).push(window, cx);
                        }
                        Err(error) if error.code().as_str() == "providers.result_unknown" => {
                            this.still_unknown_tasks.insert(id.clone());
                        }
                        Err(error) => ErrorCenter::report("home.task_resume", error, cx),
                    }
                    cx.notify();
                });
            });
            if let Err(error) = applied {
                logging::warn!(reason = ?error, "home task resume window unavailable");
            }
        })
        .detach();
    }

    fn dismiss_generation_task(
        &mut self,
        id: app::TaskId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dismissing_tasks.contains(&id) {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        self.dismissing_tasks.insert(id.clone());
        self.still_unknown_tasks.remove(&id);
        cx.notify();
        let view = cx.weak_entity();
        cx.spawn_in(window, async move |_this, cx| {
            let result = handle.dismiss_generation_task(id.clone()).await;
            let applied = cx.update(|_window, cx| {
                let Some(view) = view.upgrade() else {
                    return;
                };
                view.update(cx, |this, cx| {
                    this.dismissing_tasks.remove(&id);
                    if let Err(error) = result {
                        ErrorCenter::report("home.task_dismiss", error, cx);
                    }
                    cx.notify();
                });
            });
            if let Err(error) = applied {
                logging::warn!(reason = ?error, "home task dismiss window unavailable");
            }
        })
        .detach();
    }

    fn generation_milestone(&self, cx: &App) -> bool {
        let state = self.app_state.read(cx);
        let has_output = state
            .semantic_snapshot()
            .is_some_and(|snapshot| snapshot_has_generation_output(snapshot.as_ref()));
        generation_milestone(
            self.prefs.read(cx).first_generation_celebrated(),
            has_output,
            tasks_have_generation(state.tasks()),
        )
    }

    fn dismiss_checklist(&mut self, cx: &mut Context<Self>) {
        self.prefs.update(cx, |prefs, cx| {
            prefs.set_tips_dismissed(true, cx);
        });
        cx.notify();
    }

    fn refresh_attachment_interest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let scale = window.scale_factor();
        let items = self.image_attachments(cx);
        let covers = self.cover_paths();
        let key = items
            .iter()
            .map(|item| (item.id().clone(), item.revision_tag()))
            .chain(covers.iter().map(|cover| {
                (
                    ElementId::Name(SharedString::from(format!(
                        "home-project-cover-{}",
                        cover.display()
                    ))),
                    self.recent_generation,
                )
            }))
            .collect::<Vec<_>>();
        if key == self.thumbnail_key && scale == self.thumbnail_scale {
            return;
        }
        self.thumbnail_key = key;
        self.thumbnail_scale = scale;
        let mut requests = items
            .into_iter()
            .map(|item| attachment_request(item, scale))
            .collect::<Vec<_>>();
        requests.extend(
            covers
                .iter()
                .map(|cover| self.home_cover_request(cover, scale)),
        );
        self.thumbnail_cache.update(cx, |cache, cx| {
            cache.replace_interest(requests, Vec::new(), window, cx);
        });
    }

    fn cover_paths(&self) -> Vec<PathBuf> {
        let mut paths = self
            .recent_details
            .values()
            .filter_map(|details| match details {
                ProjectDetails::Ready(summary) => summary.cover().map(Path::to_path_buf),
                ProjectDetails::Loading | ProjectDetails::Missing | ProjectDetails::Unavailable => {
                    None
                }
            })
            .collect::<Vec<_>>();
        paths.sort();
        paths.dedup();
        paths
    }

    fn image_attachments(&self, _cx: &App) -> Vec<MediaItem> {
        self.attachments
            .iter()
            .filter_map(image_attachment_item)
            .collect()
    }

    fn after_paint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_attachment_interest(window, cx);
        let startup_animation = self.prefs.read(cx).startup_animation();
        match self.reveal {
            RevealState::Unseen => {
                let consumed = REVEAL_CONSUMED.with(|latch| latch.replace(true));
                let start = reveal_start(
                    consumed,
                    window.is_window_active(),
                    cx.reduce_motion(),
                    self.composer_focused(window, cx),
                    startup_animation,
                );
                self.reveal = match start {
                    RevealStart::Prime => RevealState::Priming,
                    RevealStart::Finish => RevealState::Finished,
                };
                if self.reveal == RevealState::Priming {
                    cx.notify();
                }
            }
            RevealState::Priming => {
                if reveal_cancelled(
                    window.is_window_active(),
                    cx.reduce_motion(),
                    self.composer_focused(window, cx),
                    startup_animation,
                ) {
                    self.reveal = RevealState::Finished;
                } else {
                    self.reveal = RevealState::Revealing;
                    self.reveal_started = Some(cx.background_executor().now());
                }
                cx.notify();
            }
            RevealState::Revealing => {
                let cancelled = reveal_cancelled(
                    window.is_window_active(),
                    cx.reduce_motion(),
                    self.composer_focused(window, cx),
                    startup_animation,
                );
                let elapsed = self.reveal_started.is_some_and(|started| {
                    cx.background_executor()
                        .now()
                        .saturating_duration_since(started)
                        >= self.reveal_total(cx)
                });
                if cancelled || elapsed {
                    self.reveal = RevealState::Finished;
                    cx.notify();
                }
            }
            RevealState::Finished => {}
        }
    }

    fn reveal_blocks(&self, cx: &App) -> usize {
        let has_recent = !self.app_state.read(cx).projects().is_empty();
        if has_recent { 4 } else { 3 }
    }

    fn reveal_total(&self, cx: &App) -> std::time::Duration {
        let motion = cx.global::<AppTheme>().style.motion;
        motion.normal + motion::stagger_delay(self.reveal_blocks(cx).saturating_sub(1), cx)
    }

    fn block_progress(
        &self,
        id: &'static str,
        index: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> f32 {
        if self.reveal == RevealState::Finished {
            return 1.;
        }
        let startup_animation = self.prefs.read(cx).startup_animation();
        if reveal_cancelled(
            window.is_window_active(),
            cx.reduce_motion(),
            self.composer_focused(window, cx),
            startup_animation,
        ) {
            return 1.;
        }
        let policy = motion::transition_policy(
            MotionDuration::Normal,
            MotionEasing::Enter,
            MotionChannel::Spatial,
            cx,
        )
        .delay(motion::stagger_delay(index, cx));
        let target = match self.reveal {
            RevealState::Unseen => {
                if reveal_start(
                    REVEAL_CONSUMED.with(Cell::get),
                    window.is_window_active(),
                    cx.reduce_motion(),
                    self.composer_focused(window, cx),
                    startup_animation,
                ) == RevealStart::Prime
                {
                    0.
                } else {
                    1.
                }
            }
            RevealState::Priming => 0.,
            RevealState::Revealing | RevealState::Finished => 1.,
        };
        let sample = gpui_kit::base::motion::transition_with_status(
            ElementId::Name(id.into()),
            target,
            policy,
            window,
            cx,
        );
        if self.reveal == RevealState::Revealing
            && matches!(sample.status, MotionStatus::Idle | MotionStatus::Finished)
            && sample.value >= 1.
        {
            return 1.;
        }
        sample.value.clamp(0., 1.)
    }
}

impl gpui_kit::EventEmitter<Navigate> for HomeView {}

impl Render for HomeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let window_class = WindowClass::from_width(viewport.width);
        let height_class = HeightClass::from_height(viewport.height);
        let compact = window_class == WindowClass::Compact;
        let (layout, page_gap, inner_gap, home_background) = {
            let theme = cx.global::<AppTheme>();
            (
                theme.style.layout,
                if compact {
                    theme.style.space.section_gap
                } else {
                    theme.style.layout.section_gap
                },
                theme.style.space.section_gap,
                theme.home_background(),
            )
        };
        let padding_x = match window_class {
            WindowClass::Compact => layout.page_padding_x_compact,
            WindowClass::Regular | WindowClass::Wide | WindowClass::Ultra => layout.page_padding_x,
        };
        let padding_top = match height_class {
            HeightClass::Short => layout.page_padding_top_compact,
            HeightClass::Regular => layout.page_padding_top_hero,
        };
        let has_recent = !self.app_state.read(cx).projects().is_empty();

        let greeting = self.render_greeting(window, cx);
        let composer = self.render_composer(window, cx);
        let quick = self.render_quick_start(window, cx);
        let recent = if has_recent {
            Some(self.render_recent(window, cx))
        } else {
            None
        };
        let activity = self.render_activity_column(window, cx);

        let greeting = self.reveal_wrap(greeting, "home-reveal-greeting", 0, window, cx);
        let composer = self.reveal_wrap(composer, "home-reveal-composer", 0, window, cx);
        let recent =
            recent.map(|recent| self.reveal_wrap(recent, "home-reveal-recent", 1, window, cx));
        let quick = self.reveal_wrap(
            quick,
            "home-reveal-quick",
            if has_recent { 2 } else { 1 },
            window,
            cx,
        );
        let activity = self.reveal_wrap(
            activity,
            "home-reveal-activity",
            if has_recent { 3 } else { 2 },
            window,
            cx,
        );

        let intro = v_flex()
            .w_full()
            .min_w_0()
            .gap(inner_gap)
            .child(greeting)
            .child(composer);
        let main = v_flex()
            .w_full()
            .min_w_0()
            .gap(page_gap)
            .child(intro)
            .children(recent)
            .child(quick);
        let page = v_flex()
            .w_full()
            .max_w(layout.browse_max_width)
            .mx_auto()
            .px(padding_x)
            .pt(padding_top)
            .pb(layout.page_padding_bottom)
            .gap(page_gap);
        let content = if compact {
            page.child(main).child(activity)
        } else {
            page.child(
                h_flex()
                    .w_full()
                    .items_start()
                    .gap(layout.grid_gutter)
                    .child(div().flex_1().min_w_0().child(main))
                    .child(div().w(layout.activity_width).flex_none().child(activity)),
            )
        };

        div()
            .id("home-page")
            .size_full()
            .min_h_0()
            .bg(home_background)
            .tab_index(0)
            .tab_stop(false)
            .track_focus(&self.region_focus)
            .on_prepaint({
                let view = cx.entity().downgrade();
                move |_, window, cx| {
                    let view = view.clone();
                    window.defer(cx, move |window, cx| {
                        if let Err(error) = view.update(cx, |view, cx| view.after_paint(window, cx))
                        {
                            logging::debug!(reason = ?error, "home view released before paint finished");
                        }
                    });
                }
            })
            .child(
                ScrollRegion::new("home-scroll")
                    .restore_key("home-scroll")
                    .child(content),
            )
    }
}

impl HomeView {
    fn reveal_wrap(
        &self,
        element: impl IntoElement,
        id: &'static str,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let progress = self.block_progress(id, index, window, cx);
        let distance = cx.global::<AppTheme>().style.motion.distance_medium;
        div()
            .relative()
            .top(distance * (1. - progress))
            .opacity(progress)
            .child(element)
            .into_any_element()
    }

    fn render_greeting(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let height_class = HeightClass::from_height(window.viewport_size().height);
        let role = match height_class {
            HeightClass::Short => TypographyRole::PageTitle,
            HeightClass::Regular => TypographyRole::Display,
        };
        let title_line = theme.style.typography(role, Size::Medium).line_height;
        let button_height = theme.style.size_metrics(Size::Medium).button_height;
        let slot_height = title_line.max(button_height);
        let greeting = greeting_key(crate::snapshot::snapshot_local_now().hour());
        let palette_label = t!("home.command_palette");
        h_flex()
            .id("home-greeting")
            .test_support()
            .w_full()
            .min_w_0()
            .items_start()
            .gap(theme.style.space.section_gap)
            .child(
                div().flex_1().min_w_0().child(
                    crate::design::HeroHeader::new("home-hero", t!(greeting))
                        .variant(crate::design::HeroHeaderVariant::Display)
                        .subtitle(t!("home.subtitle")),
                ),
            )
            .child(
                div()
                    .h(slot_height)
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .child(
                        action_button("home-command-palette", true, cx)
                            .icon(Icon::new(concept(Concept::Search)))
                            .label(palette_label.clone())
                            .accessibility_label(palette_label)
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(OpenCommandPalette), cx);
                            }),
                    ),
            )
            .into_any_element()
    }

    fn render_composer(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let colors = &theme.colors;
        let style = &theme.style;
        let size = style.default_size;
        let button_height = scaled(style.size_metrics(size).button_height, cx);
        let muted = colors.text.muted;
        let focused = self.composer_focused(window, cx);
        let current = self.current_directory(cx);
        let projects = self
            .app_state
            .read(cx)
            .projects()
            .iter()
            .map(|project| (project.directory().to_path_buf(), project.name().to_owned()))
            .collect::<Vec<_>>();
        let create_new_project = self.create_new_project || current.is_none();
        let project_label = if self.project_switching {
            t!("home.composer.project_switching").into_owned()
        } else if create_new_project {
            t!("home.composer.new_project").into_owned()
        } else {
            self.app_state
                .read(cx)
                .project()
                .map(|project| project.name().to_owned())
                .unwrap_or_else(|| t!("home.composer.new_project").into_owned())
        };
        let project_view = cx.weak_entity();
        let menu_projects = projects.clone();
        let menu_current = current.clone();
        let picker_max_width = style.layout.reading_width * 0.4;
        let project_tooltip = project_label.clone();
        let project_picker = SelectTrigger::new("home-project-picker")
            .icon(Icon::new(concept(Concept::Folder)))
            .label(project_label)
            .tooltip(project_tooltip)
            .max_w(picker_max_width)
            .disabled(self.project_switching || self.starting)
            .dropdown_menu(move |menu, _, _| {
                let mut app = AppMenu::new();
                for (directory, name) in menu_projects.iter().take(MENU_COMMAND_LIMIT) {
                    let view = project_view.clone();
                    let target = directory.clone();
                    app = app.item(
                        AppMenuItem::new(name.clone())
                            .concept(Concept::Folder)
                            .checked(
                                !create_new_project
                                    && menu_current.as_deref() == Some(directory.as_path()),
                            )
                            .on_select(move |_, _, cx| {
                                if let Err(error) = view.update(cx, |view, cx| {
                                    view.select_project(target.clone(), cx);
                                }) {
                                    logging::debug!(reason = ?error, "home project choice dropped");
                                }
                            }),
                    );
                }
                let view = project_view.clone();
                app.separator()
                    .item(
                        AppMenuItem::new(t!("home.composer.new_project"))
                            .concept(Concept::Add)
                            .checked(create_new_project)
                            .on_select(move |_, _, cx| {
                                if let Err(error) =
                                    view.update(cx, |view, cx| view.choose_new_project(cx))
                                {
                                    logging::debug!(
                                        reason = ?error,
                                        "home new project choice dropped"
                                    );
                                }
                            }),
                    )
                    .build(menu)
            });

        let selected = self.selected_selection();
        let model_selection = selected.clone();
        let model_view = cx.weak_entity();
        let menu_models = self
            .text_models
            .iter()
            .map(|choice| (choice.label().to_owned(), choice.selection().clone()))
            .collect::<Vec<_>>();
        let model_control = if !self.text_models.is_empty() {
            let current_label = selected
                .as_ref()
                .and_then(|selection| {
                    self.text_models
                        .iter()
                        .find(|choice| choice.selection() == selection)
                        .map(|choice| choice.label().to_owned())
                })
                .unwrap_or_default();
            SelectTrigger::new("home-model-picker")
                .icon(Icon::new(concept(Concept::Model)))
                .label(current_label)
                .tooltip(t!("home.composer.model"))
                .max_w(picker_max_width)
                .dropdown_menu(move |menu, _, _| {
                    let mut app = AppMenu::new();
                    for (label, selection) in menu_models.iter().take(MENU_COMMAND_LIMIT) {
                        let view = model_view.clone();
                        let choice = selection.clone();
                        app = app.item(
                            AppMenuItem::new(label.clone())
                                .checked(model_selection.as_ref() == Some(selection))
                                .on_select(move |_, _, cx| {
                                    if let Err(error) = view.update(cx, |view, cx| {
                                        view.selected_model = Some(choice.clone());
                                        cx.notify();
                                    }) {
                                        logging::debug!(reason = ?error, "home model choice dropped");
                                    }
                                }),
                        );
                    }
                    app.build(menu)
                })
                .into_any_element()
        } else if self.text_models_loaded || self.text_models_failed {
            action_button("home-configure-model", true, cx)
                .h(button_height)
                .icon(Icon::new(concept(Concept::Model)))
                .label(t!("home.composer.no_model"))
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(Navigate(Route::Settings(SettingsSection::TextModels)));
                }))
                .into_any_element()
        } else {
            typography(div(), TypographyRole::Caption, size, cx)
                .text_color(muted)
                .child(t!("home.composer.loading_model"))
                .into_any_element()
        };

        let attach_reason = self.attachment_block(cx);
        let attach_label = attach_reason
            .map(|key| t!(key).into_owned())
            .unwrap_or_else(|| t!("home.composer.attach").into_owned());
        let attach_disabled = attach_reason.is_some();

        let start_block = self.start_block(cx);
        let start_label = if self.starting {
            t!("home.composer.starting").into_owned()
        } else {
            t!("home.composer.start").into_owned()
        };
        let start_tooltip = start_block.map(|block| t!(block_key(block)).into_owned());

        let field = DropZone::new("home-composer-drop")
            .frameless()
            .accepts(vec![
                app::AssetType::Image,
                app::AssetType::Video,
                app::AssetType::Audio,
                app::AssetType::Document,
                app::AssetType::Model3d,
                app::AssetType::Other,
            ])
            .on_drop_paths(cx.listener(|this, paths: &[std::path::PathBuf], _, cx| {
                this.add_attachment_paths(paths.to_vec(), cx);
            }))
            .w_full()
            .min_w_0()
            .p(style.space.panel_padding)
            .bg(colors.surface.panel)
            .border(style.border.width)
            .border_color(if focused {
                colors.border.focus
            } else {
                colors.border.default
            })
            .rounded(style.radius.card)
            .when(focused, |field| {
                field.shadow(theme.composer_focus_shadow(colors.surface.panel))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .min_w_0()
                    .gap(style.space.control_gap)
                    .child(TextareaField::new(&self.composer).frameless(true))
                    .when(!self.attachments.is_empty(), |field| {
                        let attachments = h_flex().flex_wrap().gap(style.space.control_gap);
                        field.child(attachments.children(self.attachments.iter().map(
                            |attachment| {
                                let item = attachment_item(attachment);
                                let path = attachment.path().to_owned();
                                let chip = match item {
                                    Some(item) => {
                                        let remove_path = path.clone();
                                        let mut chip = AttachmentChip::new(
                                            ElementId::Name(
                                                format!("home-attachment-{path}").into(),
                                            ),
                                            item.clone(),
                                        )
                                        .disabled(self.starting)
                                        .on_remove(cx.listener(move |this, _, _, cx| {
                                            this.remove_attachment(&remove_path, cx);
                                        }));
                                        if item.asset_type() == app::AssetType::Image {
                                            let request =
                                                attachment_request(item, window.scale_factor());
                                            chip = chip.presentation(
                                                self.thumbnail_cache
                                                    .read(cx)
                                                    .presentation(&request),
                                            );
                                        }
                                        chip.into_any_element()
                                    }
                                    None => typography(div(), TypographyRole::Caption, size, cx)
                                        .text_color(muted)
                                        .child(attachment.name().to_owned())
                                        .into_any_element(),
                                };
                                let restore =
                                    (attachment.mime_type().starts_with("text/")).then(|| {
                                        action_button_sized(
                                            ElementId::Name(
                                                format!("home-attachment-restore-{path}").into(),
                                            ),
                                            true,
                                            Size::Small,
                                            cx,
                                        )
                                        .ghost()
                                        .label(t!("home.composer.restore_text"))
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                this.restore_text_attachment(
                                                    path.clone(),
                                                    window,
                                                    cx,
                                                );
                                            }),
                                        )
                                    });
                                h_flex()
                                    .items_center()
                                    .gap(style.space.control_gap)
                                    .child(chip)
                                    .children(restore)
                                    .into_any_element()
                            },
                        )))
                    })
                    .child(
                        h_flex()
                            .id("home-composer-toolbar")
                            .border_t(style.border.width)
                            .border_color(colors.border.default)
                            .pt(style.space.control_gap)
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .gap(style.space.control_gap)
                            .child(
                                h_flex()
                                    .flex_auto()
                                    .min_w_0()
                                    .flex_wrap()
                                    .gap(style.space.control_gap)
                                    .items_center()
                                    .child(
                                        IconButton::new(
                                            "home-attach",
                                            Icon::new(concept(Concept::Attachment)),
                                            attach_label,
                                        )
                                        .with_size(size)
                                        .disabled(attach_disabled)
                                        .on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.pick_attachments(window, cx);
                                            }),
                                        ),
                                    )
                                    .child(project_picker)
                                    .child(model_control),
                            )
                            .child(
                                action_button("home-start", start_block.is_none(), cx)
                                    .primary()
                                    .h(button_height)
                                    .icon(Icon::new(concept(Concept::Generate)))
                                    .label(start_label)
                                    .ml_auto()
                                    .flex_shrink_0()
                                    .when_some(start_tooltip, |button, reason| {
                                        button.tooltip(reason)
                                    })
                                    .when(start_block.is_none(), |button| {
                                        button.on_click(cx.listener(|this, _, window, cx| {
                                            this.start_creation(window, cx);
                                        }))
                                    }),
                            ),
                    ),
            );

        v_flex()
            .w_full()
            .min_w_0()
            .gap(style.space.control_gap)
            .id("home-composer")
            .test_support()
            .child(field)
            .when(self.text_models_failed, |column| {
                column.child(
                    InlineAlert::new("home-model-error", t!("home.composer.model_failed"))
                        .tone(StatusTone::Warning)
                        .action(
                            action_button("home-model-retry", true, cx)
                                .ghost()
                                .label(t!("shell.action.retry"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.load_text_models(cx);
                                })),
                        ),
                )
            })
            .into_any_element()
    }

    fn render_quick_start(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let style = &theme.style;
        let layout = style.layout;
        let size = style.default_size;
        let window_class = WindowClass::from_width(window.viewport_size().width);
        let measured =
            window.use_keyed_state(ElementId::from("home-quick-start-width"), cx, |_, _| {
                QuickStartWidth(None)
            });
        let available = measured.read(cx).0;
        let columns = quick_start_columns(window_class, available, layout.reading_width);
        let gutter = match window_class {
            WindowClass::Compact => layout.grid_gutter_compact,
            WindowClass::Regular | WindowClass::Wide | WindowClass::Ultra => layout.grid_gutter,
        };
        let min_height =
            style.size_metrics(Size::Medium).button_height * 2. + style.space.control_gap;
        let templates: [QuickStartTemplate; 4] = [
            (
                "home-quick-blank",
                "home.quickstart.blank",
                "home.quickstart.blank_description",
                concept(Concept::Add),
                Category::Tool,
                None,
            ),
            (
                "home-quick-storyboard",
                "home.quickstart.storyboard",
                "home.quickstart.storyboard_description",
                concept(Concept::Canvas),
                Category::Video,
                Some("home.quickstart.storyboard_prompt"),
            ),
            (
                "home-quick-character",
                "home.quickstart.character",
                "home.quickstart.character_description",
                concept(Concept::Document),
                Category::Language,
                Some("home.quickstart.character_prompt"),
            ),
            (
                "home-quick-img2vid",
                "home.quickstart.img2vid",
                "home.quickstart.img2vid_description",
                concept(Concept::Video),
                Category::Image,
                Some("home.quickstart.img2vid_prompt"),
            ),
        ];
        let probe = {
            let measured_width = available;
            container_query(move |size, window, cx| {
                if measured_width != Some(size.width) && measured.read(cx).0 != Some(size.width) {
                    let width = size.width;
                    window.defer(cx, move |_, cx| {
                        measured.update(cx, |state, cx| {
                            if state.0 != Some(width) {
                                state.0 = Some(width);
                                cx.notify();
                            }
                        });
                    });
                }
                div()
            })
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h_0()
        };
        v_flex()
            .id("home-quick-start")
            .test_support()
            .relative()
            .w_full()
            .min_w_0()
            .gap(style.space.section_gap)
            .child(SectionHeader::new(t!("home.quickstart.title")))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .grid()
                    .grid_cols(columns)
                    .gap(gutter)
                    .items_stretch()
                    .children(templates.into_iter().map(
                        |(id, title_key, description_key, icon, category, prompt_key)| {
                            let title = t!(title_key).into_owned();
                            let action = if prompt_key.is_some() {
                                t!("home.quickstart.fill").into_owned()
                            } else {
                                t!("home.composer.new_project").into_owned()
                            };
                            let card = Surface::new()
                                .interactive(id)
                                .w_full()
                                .min_w_0()
                                .min_h(min_height)
                                .child(
                                    h_flex()
                                        .w_full()
                                        .min_w_0()
                                        .items_center()
                                        .gap(style.space.control_gap)
                                        .child(
                                            Icon::new(icon)
                                                .with_size(style.size_metrics(Size::Medium).icon)
                                                .text_color(theme.category(category))
                                                .flex_shrink_0(),
                                        )
                                        .child(
                                            v_flex()
                                                .flex_1()
                                                .min_w_0()
                                                .gap(style.space.field_detail_gap)
                                                .child(
                                                    typography(
                                                        div().w_full().min_w_0().truncate(),
                                                        TypographyRole::Control,
                                                        size,
                                                        cx,
                                                    )
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(title),
                                                )
                                                .child(
                                                    typography(
                                                        div().w_full().min_w_0().truncate(),
                                                        TypographyRole::Caption,
                                                        size,
                                                        cx,
                                                    )
                                                    .text_color(theme.colors.text.secondary)
                                                    .child(t!(description_key).into_owned()),
                                                ),
                                        )
                                        .child(
                                            typography(
                                                div().flex_shrink_0(),
                                                TypographyRole::Caption,
                                                size,
                                                cx,
                                            )
                                            .text_color(theme.colors.text.muted)
                                            .child(action),
                                        ),
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| match prompt_key {
                                        Some(prompt_key) => {
                                            this.fill_template(prompt_key, window, cx)
                                        }
                                        None => this.open_new_project(None, window, cx),
                                    },
                                ));
                            card.into_any_element()
                        },
                    )),
            )
            .child(probe)
            .into_any_element()
    }

    fn render_recent(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let layout = theme.style.layout;
        let window_class = WindowClass::from_width(window.viewport_size().width);
        let current = self.current_directory(cx);
        let projects = self
            .app_state
            .read(cx)
            .projects()
            .iter()
            .take(RECENT_LIMIT)
            .cloned()
            .collect::<Vec<_>>();
        let compact = window_class == WindowClass::Compact;
        let cards = projects
            .iter()
            .map(|project| self.project_card(project, current.as_deref(), window, cx))
            .collect::<Vec<_>>();
        let gutter = match window_class {
            WindowClass::Compact => layout.grid_gutter_compact,
            WindowClass::Regular | WindowClass::Wide | WindowClass::Ultra => layout.grid_gutter,
        };
        let measured =
            window.use_keyed_state(ElementId::from("home-continue-width"), cx, |_, _| {
                RecentWidth(None)
            });
        let available = measured.read(cx).0;
        let probe = {
            let measured_width = available;
            container_query(move |size, window, cx| {
                if measured_width != Some(size.width) && measured.read(cx).0 != Some(size.width) {
                    let width = size.width;
                    window.defer(cx, move |_, cx| {
                        measured.update(cx, |state, cx| {
                            if state.0 != Some(width) {
                                state.0 = Some(width);
                                cx.notify();
                            }
                        });
                    });
                }
                div()
            })
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h_0()
        };
        let body = if compact {
            let item_width = compact_recent_item_width(available, gutter, layout.activity_width);
            div()
                .relative()
                .w_full()
                .min_w_0()
                .child(
                    HorizontalScroller::new("home-continue-compact")
                        .item_width(item_width)
                        .fade_color(theme.home_background())
                        .children(cards),
                )
                .child(probe)
                .into_any_element()
        } else {
            let min_card_width = layout.reading_width * (1. / 3.);
            let columns = recent_grid_columns(available, gutter, min_card_width);
            div()
                .relative()
                .w_full()
                .min_w_0()
                .child(
                    div()
                        .id("home-continue")
                        .test_support()
                        .w_full()
                        .min_w_0()
                        .grid()
                        .grid_cols(columns)
                        .gap(gutter)
                        .items_stretch()
                        .children(cards),
                )
                .child(probe)
                .into_any_element()
        };
        v_flex()
            .id("home-recent")
            .test_support()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.section_gap)
            .child(
                SectionHeader::new(t!("home.recent.title")).trailing(
                    action_button("home-all-projects", true, cx)
                        .ghost()
                        .label(t!("home.recent.all"))
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(Navigate(Route::Projects));
                        })),
                ),
            )
            .child(body)
            .into_any_element()
    }

    fn home_cover_item(&self, cover: &Path) -> MediaItem {
        let label = cover
            .file_name()
            .map(|name| SharedString::from(name.to_string_lossy().into_owned()))
            .unwrap_or_default();
        MediaItem::new(
            ElementId::Name(SharedString::from(format!(
                "home-project-cover-{}",
                cover.display()
            ))),
            label,
            app::AssetType::Image,
            MediaSource::LocalFile(cover.to_path_buf()),
        )
        .revision(self.recent_generation)
    }

    fn home_cover_request(&self, cover: &Path, scale: f32) -> ThumbnailRequest {
        ThumbnailRequest::new(
            self.home_cover_item(cover),
            GeometrySize::new(px(480.), px(300.)),
            scale,
            MediaFit::Cover,
            DecodeTier::Thumbnail,
        )
    }

    fn home_cover_image(&self, cover: &Path, window: &Window, cx: &App) -> Option<ImageSource> {
        let request = self.home_cover_request(cover, window.scale_factor());
        let presentation = self.thumbnail_cache.read(cx).presentation(&request);
        presentation.image().cloned().map(ImageSource::Render)
    }

    fn project_card(
        &self,
        project: &app::ProjectSummary,
        current: Option<&Path>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let style = &theme.style;
        let size = style.default_size;
        let directory = project.directory().to_path_buf();
        let details = self.recent_details.get(project.directory());
        let missing = matches!(details, Some(ProjectDetails::Missing));
        let is_current = current == Some(project.directory());
        let status = if missing {
            Some(StatusBadge::new(
                StatusTone::Danger,
                t!("projects.status.missing"),
            ))
        } else if is_current {
            Some(StatusBadge::new(
                StatusTone::Info,
                t!("projects.status.current"),
            ))
        } else {
            None
        };
        let overview = match details {
            Some(ProjectDetails::Ready(overview)) => Some(overview),
            Some(
                ProjectDetails::Loading | ProjectDetails::Missing | ProjectDetails::Unavailable,
            )
            | None => None,
        };
        let canvases = overview
            .and_then(|overview| overview.canvas_count())
            .map(|count| crate::i18n::localize_count("projects.card.canvases", count));
        let opened_ms = overview.and_then(|overview| overview.last_opened_ms());
        let opened = opened_ms
            .map(|opened| format::relative_time(opened, crate::snapshot::snapshot_now_millis()));
        let metadata = project_metadata([canvases.as_deref(), opened.as_deref()]);
        let exact = opened_ms.and_then(format::exact_timestamp);
        let name = overview
            .and_then(|overview| overview.name().map(str::to_owned))
            .unwrap_or_else(|| project.name().to_owned());
        let description = overview.and_then(|overview| overview.description().map(str::to_owned));
        let seed = overview
            .map(|overview| overview.seed().to_owned())
            .unwrap_or_else(|| project.directory().display().to_string());
        let cover_image = overview
            .and_then(|overview| overview.cover())
            .and_then(|cover| self.home_cover_image(cover, window, cx));
        let cover = CoverArt::new(&seed, name.clone().into())
            .image(cover_image)
            .status(status);
        let min_cover = style.size_metrics(Size::Medium).button_height * 2.;
        let id = ElementId::Name(format!("home-project-{}", project.directory().display()).into());
        let card = project_card_surface(id, cx)
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .h_full()
            .disabled(missing)
            .when(!missing, |card| {
                card.on_click(cx.listener({
                    let directory = directory.clone();
                    move |this, _, _, cx| {
                        this.open_recent_project(directory.clone(), cx);
                    }
                }))
            })
            .child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .min_h(min_cover)
                    .min_w_0()
                    .overflow_hidden()
                    .child(div().w_full().child(cover).map(|cover| {
                        let mut cover = cover;
                        cover.style().aspect_ratio = Some(HOME_PROJECT_COVER_ASPECT);
                        cover
                    })),
            )
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(style.space.control_gap)
                    .p(style.space.panel_padding)
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "home-project-name-{}",
                                directory.display()
                            ))))
                            .w_full()
                            .min_w_0()
                            .tooltip({
                                let name = name.clone();
                                move |window, cx| Tooltip::new(name.clone()).build(window, cx)
                            })
                            .child(
                                typography(div().truncate(), TypographyRole::Control, size, cx)
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(name.clone()),
                            ),
                    )
                    .when_some(description, |card, description| {
                        let tooltip = description.clone();
                        card.child(
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "home-project-description-{}",
                                    directory.display()
                                ))))
                                .w_full()
                                .min_w_0()
                                .tooltip(move |window, cx| {
                                    Tooltip::new(tooltip.clone()).build(window, cx)
                                })
                                .child(
                                    typography(div().truncate(), TypographyRole::Caption, size, cx)
                                        .text_color(theme.colors.text.secondary)
                                        .child(description),
                                ),
                        )
                    })
                    .when_some(metadata, |card, metadata| {
                        card.child(
                            typography(div().truncate(), TypographyRole::Caption, size, cx)
                                .text_color(if missing {
                                    theme.colors.status.danger
                                } else {
                                    theme.colors.text.secondary
                                })
                                .child(metadata),
                        )
                    }),
            );
        let wrapper = div()
            .id(ElementId::Name(
                format!("home-project-tooltip-{}", project.directory().display()).into(),
            ))
            .w_full()
            .min_w_0();
        match exact {
            Some(exact) => wrapper
                .tooltip(move |window, cx| Tooltip::new(exact.clone()).build(window, cx))
                .child(card)
                .into_any_element(),
            None => wrapper.child(card).into_any_element(),
        }
    }

    fn render_activity_column(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let window_class = WindowClass::from_width(window.viewport_size().width);
        let gap = match window_class {
            WindowClass::Compact => theme.style.space.section_gap,
            WindowClass::Regular | WindowClass::Wide | WindowClass::Ultra => {
                theme.style.layout.section_gap
            }
        };
        v_flex()
            .w_full()
            .min_w_0()
            .gap(gap)
            .children(self.render_checklist(cx))
            .children(self.render_tasks(window, cx))
            .child(self.render_activity(window, cx))
            .into_any_element()
    }

    fn render_checklist(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.global::<AppTheme>().clone();
        let style = &theme.style;
        let size = style.default_size;
        let has_model = !self.text_models.is_empty();
        let has_project = self.app_state.read(cx).project().is_some()
            || !self.app_state.read(cx).projects().is_empty();
        let generation = self.generation_milestone(cx);
        let dismissed = self.prefs.read(cx).tips_dismissed();
        if !checklist_visible(has_model, has_project, generation, dismissed) {
            return None;
        }
        let metrics = style.size_metrics(size);
        let step = |id: &'static str, done: bool, label: String| {
            let accessible = if done {
                t!("home.checklist.done", step = label.clone()).into_owned()
            } else {
                label.clone()
            };
            let leading = if done {
                Icon::new(concept(Concept::Copied))
                    .with_size(metrics.icon)
                    .text_color(theme.colors.status.success)
                    .into_any_element()
            } else {
                Icon::new(IconName::Circle)
                    .with_size(metrics.icon)
                    .text_color(theme.colors.text.muted)
                    .into_any_element()
            };
            Row::new(id)
                .with_size(size)
                .leading(leading)
                .label(accessible)
        };
        let model_label = t!("home.checklist.model").into_owned();
        let project_label = t!("home.checklist.project").into_owned();
        let generation_label = t!("home.checklist.generation").into_owned();
        let model_step = step("home-checklist-model", has_model, model_label);
        let model_step = if has_model {
            model_step
        } else {
            model_step.on_click(cx.listener(|_, _, _, cx| {
                cx.emit(Navigate(Route::Settings(SettingsSection::TextModels)));
            }))
        };
        let project_step = step("home-checklist-project", has_project, project_label);
        let project_step = if has_project {
            project_step
        } else {
            project_step.on_click(cx.listener(|this, _, window, cx| {
                this.open_new_project(None, window, cx);
            }))
        };
        Some(
            Surface::new()
                .w_full()
                .min_w_0()
                .gap(style.space.control_gap)
                .child(
                    SectionHeader::new(t!("home.checklist.title")).trailing(
                        IconButton::new(
                            "home-checklist-dismiss",
                            concept(Concept::Close),
                            t!("home.checklist.dismiss"),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.dismiss_checklist(cx);
                        })),
                    ),
                )
                .child(model_step)
                .child(project_step)
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .gap(style.space.control_gap)
                        .child(step(
                            "home-checklist-generation",
                            generation,
                            generation_label,
                        ))
                        .when(!generation, |column| {
                            column.child(
                                v_flex()
                                    .w_full()
                                    .min_w_0()
                                    .items_start()
                                    .gap(style.space.control_gap)
                                    .pl(style.space.control_padding_x + metrics.icon + metrics.gap)
                                    .child(
                                        typography(div(), TypographyRole::Caption, size, cx)
                                            .text_color(theme.colors.text.secondary)
                                            .child(t!("home.checklist.generation_hint")),
                                    )
                                    .child(
                                        action_button("home-checklist-media-models", true, cx)
                                            .label(t!("home.checklist.open_media_models"))
                                            .child(
                                                Icon::new(concept(Concept::Expand))
                                                    .with_size(metrics.icon),
                                            )
                                            .on_click(cx.listener(|_, _, _, cx| {
                                                cx.emit(Navigate(Route::Settings(
                                                    SettingsSection::MediaModels,
                                                )));
                                            })),
                                    ),
                            )
                        }),
                )
                .into_any_element(),
        )
    }

    fn render_tasks(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tasks = self
            .app_state
            .read(cx)
            .tasks()
            .iter()
            .filter(|task| is_unfinished(task.state()))
            .cloned()
            .collect::<Vec<_>>();
        if tasks.is_empty() {
            return None;
        }
        let theme = cx.global::<AppTheme>().clone();
        let style = &theme.style;
        let size = style.default_size;
        let metrics = style.size_metrics(size);
        let window_active = window.is_window_active();
        let mut queue_position = 0_u32;
        Some(
            div()
                .id("home-tasks-panel")
                .test_support()
                .w_full()
                .min_w_0()
                .child(
                    Surface::new()
                        .w_full()
                        .min_w_0()
                        .gap(style.space.control_gap)
                        .child(SectionHeader::new(t!("home.tasks.title")))
                        .children(tasks.into_iter().map(|task| {
                            let queue_position = if matches!(task.state(), TaskState::Queued) {
                                queue_position += 1;
                                Some(queue_position)
                            } else {
                                None
                            };
                            let id = task.id().clone();
                            let title = task_identity_title(&task);
                            let tone = task_tone(task.state());
                            let state_label = task_state_label(task.state(), queue_position);
                            let phase = task_phase_label(&task, &title, &state_label);
                            let source =
                                task_source_detail(&task, &title).filter(|source| !source.is_empty());
                            let percent = task_progress_percent(task.state(), task.progress());
                            let mut status_parts = vec![state_label.clone()];
                            if let Some(phase) = phase.as_ref() {
                                status_parts.push(phase.clone());
                            }
                            if let Some(source) = source.as_ref() {
                                status_parts.push(source.clone());
                            }
                            let status_tooltip = status_parts.join(SOURCE_SEPARATOR);
                            let accessible_label =
                                format!("{title}{SOURCE_SEPARATOR}{status_tooltip}");
                            let title_tooltip = title.clone();
                            let progress_label = title.clone();
                            let requesting_cancel = task.cancellation_requested();
                            let cancel_label = if requesting_cancel {
                                t!("home.tasks.cancel_requested").into_owned()
                            } else {
                                t!("shell.action.cancel").into_owned()
                            };
                            let cancel_id = id.clone();
                            Row::new(SharedString::from(format!("home-task-{id}")))
                                .multiline()
                                .label(accessible_label)
                                .hide_label()
                                .trailing(
                                    IconButton::new(
                                        ElementId::Name(
                                            format!("home-task-cancel-{id}").into(),
                                        ),
                                        concept(Concept::Close),
                                        cancel_label,
                                    )
                                    .with_size(Size::Small)
                                    .disabled(requesting_cancel)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.cancel_task(cancel_id.clone(), cx);
                                    })),
                                )
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap(style.space.control_gap)
                                        .child(
                                            h_flex()
                                                .w_full()
                                                .min_w_0()
                                                .items_center()
                                                .gap(metrics.gap)
                                                .child(StatusDot::new(tone))
                                                .child(
                                                    typography(
                                                        div().truncate(),
                                                        TypographyRole::Control,
                                                        size,
                                                        cx,
                                                    )
                                                    .flex_1()
                                                    .min_w_0()
                                                    .id(SharedString::from(format!(
                                                        "home-task-title-{id}"
                                                    )))
                                                    .tooltip(move |window, cx| {
                                                        Tooltip::new(title_tooltip.clone())
                                                            .build(window, cx)
                                                    })
                                                    .child(title),
                                                ),
                                        )
                                        .child(
                                            h_flex()
                                                .id(SharedString::from(format!(
                                                    "home-task-status-{id}"
                                                )))
                                                .w_full()
                                                .min_w_0()
                                                .items_center()
                                                .tooltip(move |window, cx| {
                                                    Tooltip::new(status_tooltip.clone())
                                                        .build(window, cx)
                                                })
                                                .child(
                                                    typography(
                                                        div(),
                                                        TypographyRole::Caption,
                                                        size,
                                                        cx,
                                                    )
                                                    .flex_shrink_0()
                                                    .text_color(tone.color(&theme))
                                                    .child(state_label),
                                                )
                                                .when_some(phase, |row, phase| {
                                                    row.child(
                                                        typography(
                                                            div().truncate(),
                                                            TypographyRole::Caption,
                                                            size,
                                                            cx,
                                                        )
                                                        .min_w_0()
                                                        .text_color(theme.colors.text.secondary)
                                                        .child(format!(
                                                            "{SOURCE_SEPARATOR}{phase}"
                                                        )),
                                                    )
                                                })
                                                .when_some(source, |row, source| {
                                                    row.child(
                                                        typography(
                                                            div().truncate(),
                                                            TypographyRole::Caption,
                                                            size,
                                                            cx,
                                                        )
                                                        .flex_1()
                                                        .min_w_0()
                                                        .text_color(theme.colors.text.secondary)
                                                        .child(format!(
                                                            "{SOURCE_SEPARATOR}{source}"
                                                        )),
                                                    )
                                                }),
                                        )
                                        .when_some(percent, |body, percent| {
                                            let progress_bar = window_active.then(|| {
                                                div().flex_1().min_w_0().child(
                                                    Progress::new(SharedString::from(format!(
                                                        "home-task-progress-{id}"
                                                    )))
                                                    .small()
                                                    .loading(false)
                                                    .value(percent)
                                                    .accessibility_label(progress_label),
                                                )
                                            });
                                            body.child(
                                                h_flex()
                                                    .w_full()
                                                    .min_w_0()
                                                    .items_center()
                                                    .gap(metrics.gap)
                                                    .when_some(progress_bar, |row, bar| {
                                                        row.child(bar)
                                                    })
                                                    .when(!window_active, |row| {
                                                        row.child(div().flex_1().min_w_0())
                                                    })
                                                    .child(
                                                        typography(
                                                            div(),
                                                            TypographyRole::Metadata,
                                                            size,
                                                            cx,
                                                        )
                                                        .flex_shrink_0()
                                                        .text_color(theme.colors.text.muted)
                                                        .child(format::percentage(
                                                            percent.round() as u32,
                                                        )),
                                                    ),
                                            )
                                        }),
                                )
                        }))
                        .into_any_element(),
                )
                .into_any_element(),
        )
    }

    fn render_activity(&self, _window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let entries = {
            let state = self.app_state.read(cx);
            let current = state.project();
            let projects = state.projects();
            let approvals = state.approvals().iter().map(|approval| {
                let project = approval.project();
                let project_name = project.map(|project| project.name().to_owned());
                let target = project.map(|project| project.directory().to_path_buf());
                let title = activity_title(
                    t!("home.activity.approval").into_owned(),
                    project_name.as_deref(),
                );
                ActivityEntry {
                    id: format!("home-approval-{}", approval.id()),
                    title,
                    detail: approval_activity_detail(approval),
                    tone: StatusTone::Warning,
                    needs_attention: true,
                    target: target.clone(),
                    target_node: None,
                    action: Some(ActivityAction::Open(target)),
                }
            });
            let questions = state.questions().iter().map(|question| {
                let project = question.project();
                let project_name = project.map(|project| project.name().to_owned());
                let target = project.map(|project| project.directory().to_path_buf());
                let request = question.request();
                let base = if request.title.trim().is_empty() {
                    t!("home.activity.question").into_owned()
                } else {
                    request.title.trim().to_owned()
                };
                ActivityEntry {
                    id: format!("home-question-{}", question.id()),
                    title: activity_title(base, project_name.as_deref()),
                    detail: request.question.trim().to_owned(),
                    tone: StatusTone::Warning,
                    needs_attention: true,
                    target: target.clone(),
                    target_node: None,
                    action: Some(ActivityAction::Open(target)),
                }
            });
            let tasks = state.tasks().iter().rev().filter_map(|task| {
                task_activity(task, task_project_directory(task, current, projects))
            });
            approvals.chain(questions).chain(tasks).collect::<Vec<_>>()
        };
        let all_empty = entries.is_empty();
        let entries = filter_activity(entries, self.activity_filter);
        let empty_kind = entries
            .is_empty()
            .then(|| ActivityEmpty::from_contents(all_empty));
        let theme = cx.global::<AppTheme>().clone();
        let style = &theme.style;
        let size = style.default_size;
        let resuming_tasks = self.resuming_tasks.clone();
        let dismissing_tasks = self.dismissing_tasks.clone();
        let still_unknown_tasks = self.still_unknown_tasks.clone();
        let filter = SegmentedControl::new("home-activity-filter", self.activity_filter)
            .item(
                SegmentedItem::text(ActivityFilter::All, t!("home.activity.all"))
                    .id("home-activity-filter-all"),
            )
            .item(
                SegmentedItem::text(
                    ActivityFilter::NeedsAttention,
                    t!("home.activity.needs_attention"),
                )
                .id("home-activity-filter-attention"),
            )
            .full_width(false)
            .on_change(cx.listener(|this, filter, _, cx| {
                this.activity_filter = *filter;
                cx.notify();
            }));
        let header = v_flex()
            .w_full()
            .min_w_0()
            .gap(style.space.control_gap)
            .child(
                h_flex()
                    .items_center()
                    .gap(style.space.control_gap)
                    .child(
                        Icon::new(concept(Concept::Assistant))
                            .with_size(style.size_metrics(size).icon),
                    )
                    .child(
                        typography(div(), TypographyRole::SectionTitle, size, cx)
                            .child(t!("home.activity.title")),
                    ),
            )
            .child(h_flex().w_full().min_w_0().child(filter));
        let body = if let Some(empty) = empty_kind {
            let empty_state = EmptyState::new(
                "home-activity-empty",
                Icon::new(empty.icon()),
                t!(empty.title_key()),
            )
            .variant(EmptyStateVariant::Inline);
            match empty {
                ActivityEmpty::NoActivity => {
                    let actions = h_flex()
                        .gap(style.space.control_gap)
                        .flex_wrap()
                        .child(
                            action_button("home-empty-new-project", true, cx)
                                .ghost()
                                .icon(Icon::new(concept(Concept::Add)))
                                .label(t!("home.composer.new_project"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_new_project(None, window, cx);
                                })),
                        )
                        .child(
                            action_button("home-empty-open-folder", true, cx)
                                .ghost()
                                .icon(Icon::new(concept(Concept::FolderOpen)))
                                .label(t!("home.activity.open_folder"))
                                .on_click(cx.listener({
                                    let app_state = self.app_state.clone();
                                    move |_, _, _, cx| {
                                        pick_and_open_project(&app_state, cx);
                                    }
                                })),
                        );
                    empty_state.action(actions).into_any_element()
                }
                ActivityEmpty::NoMatches => empty_state
                    .action(
                        action_button("home-activity-clear-filter", true, cx)
                            .ghost()
                            .label(t!("projects.filter.clear"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.activity_filter = ActivityFilter::All;
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            }
        } else {
            v_flex()
                .w_full()
                .min_w_0()
                .gap(style.space.control_gap)
                .children(entries.into_iter().map(|entry| {
                    let ActivityEntry {
                        id,
                        title,
                        detail,
                        tone,
                        target,
                        target_node,
                        action,
                        ..
                    } = entry;
                    let accessible_label = if detail.is_empty() {
                        title.clone()
                    } else {
                        format!("{} · {}", title, detail)
                    };
                    let detail_tooltip = detail.clone();
                    let title_tooltip = title.clone();
                    let still_unknown_note = match &action {
                        Some(ActivityAction::GenerationTask { id, .. })
                            if still_unknown_tasks.contains(id) =>
                        {
                            Some(t!("tasks.note.still_unknown").into_owned())
                        }
                        _ => None,
                    };
                    let title_line = div()
                        .id(SharedString::from(format!("{id}-title")))
                        .w_full()
                        .min_w_0()
                        .tooltip(move |window, cx| {
                            Tooltip::new(title_tooltip.clone()).build(window, cx)
                        })
                        .child(
                            typography(div().truncate(), TypographyRole::Control, size, cx)
                                .font_weight(FontWeight::MEDIUM)
                                .child(title),
                        );
                    let detail_line = if detail.is_empty() {
                        div().into_any_element()
                    } else {
                        div()
                            .id(SharedString::from(format!("{id}-detail")))
                            .w_full()
                            .min_w_0()
                            .tooltip(move |window, cx| {
                                Tooltip::new(detail_tooltip.clone()).build(window, cx)
                            })
                            .child(
                                typography(div().truncate(), TypographyRole::Caption, size, cx)
                                    .text_color(theme.colors.text.muted)
                                    .child(detail),
                            )
                            .into_any_element()
                    };
                    let mut row = Row::new(SharedString::from(id.clone()))
                        .with_size(size)
                        .multiline()
                        .leading(StatusDot::new(tone))
                        .label(accessible_label)
                        .hide_label()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(style.space.field_detail_gap)
                                .child(title_line)
                                .child(detail_line)
                                .when_some(still_unknown_note, |body, note| {
                                    body.child(
                                        typography(div(), TypographyRole::Caption, size, cx)
                                            .id(SharedString::from(format!("{id}-still-unknown")))
                                            .text_color(theme.colors.status.warning)
                                            .child(note),
                                    )
                                }),
                        )
                        .region_focused(false);
                    if target.is_some() || target_node.is_some() {
                        row = row.on_click(cx.listener({
                            let target = target.clone();
                            let target_node = target_node.clone();
                            move |this, _, _, cx| {
                                this.open_activity_target(
                                    target.clone(),
                                    target_node.clone(),
                                    cx,
                                );
                            }
                        }));
                    }
                    match action {
                        Some(ActivityAction::Retry(task_id)) => {
                            row = row.trailing_actions(
                                action_button_sized(
                                    SharedString::from(format!("home-activity-retry-{task_id}")),
                                    true,
                                    Size::Small,
                                    cx,
                                )
                                .ghost()
                                .label(t!("shell.action.retry"))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.retry_task(task_id.clone(), cx);
                                    },
                                )),
                            );
                        }
                        Some(ActivityAction::Open(target)) => {
                            row = row.trailing_actions(
                                action_button_sized(
                                    SharedString::from(format!("home-activity-open-{id}")),
                                    true,
                                    Size::Small,
                                    cx,
                                )
                                .ghost()
                                .label(t!("home.activity.open_task"))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.open_activity_target(target.clone(), None, cx);
                                    },
                                )),
                            );
                        }
                        Some(ActivityAction::GenerationTask { id: task_id, accepted }) => {
                            let resuming = resuming_tasks.contains(&task_id);
                            let dismissing = dismissing_tasks.contains(&task_id);
                            let check_label = if resuming {
                                t!("tasks.action.checking")
                            } else {
                                t!("tasks.action.check_again")
                            };
                            let dismiss_label = if dismissing {
                                t!("tasks.action.dismissing")
                            } else {
                                t!("tasks.action.dismiss")
                            };
                            let check_id = task_id.clone();
                            let dismiss_id = task_id.clone();
                            row = row.trailing_actions(
                                h_flex()
                                    .items_center()
                                    .gap(style.space.control_gap)
                                    .when(accepted, |actions| {
                                        actions.child(
                                            action_button_sized(
                                                SharedString::from(format!(
                                                    "home-activity-check-again-{task_id}"
                                                )),
                                                !resuming,
                                                Size::Small,
                                                cx,
                                            )
                                            .ghost()
                                            .label(check_label)
                                            .tooltip(
                                                t!("tasks.tooltip.check_again").into_owned(),
                                            )
                                            .on_click(cx.listener(
                                                move |this, _, window, cx| {
                                                    this.resume_generation_task(
                                                        check_id.clone(),
                                                        window,
                                                        cx,
                                                    );
                                                },
                                            )),
                                        )
                                    })
                                    .child(
                                        action_button_sized(
                                            SharedString::from(format!(
                                                "home-activity-dismiss-{task_id}"
                                            )),
                                            !dismissing,
                                            Size::Small,
                                            cx,
                                        )
                                        .ghost()
                                        .label(dismiss_label)
                                        .tooltip(t!("tasks.tooltip.dismiss").into_owned())
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.dismiss_generation_task(
                                                dismiss_id.clone(),
                                                window,
                                                cx,
                                            );
                                        })),
                                    ),
                            );
                        }
                        None => {}
                    }
                    row
                }))
                .into_any_element()
        };
        div()
            .id("home-activity-panel")
            .test_support()
            .w_full()
            .min_w_0()
            .child(
                Surface::new()
                    .w_full()
                    .min_w_0()
                    .gap(style.space.control_gap)
                    .child(header)
                    .child(body),
            )
            .into_any_element()
    }
}

impl gpui_kit::EventEmitter<Navigate> for PrevizHomeView {}

const PREVIZ_RATIO_VALUE: f32 = 16.0 / 9.0;
const PREVIZ_RATIO_LABEL: &str = "16:9";

pub struct PrevizHomeView;

impl PrevizHomeView {
    pub fn new(
        _app_state: Entity<AppState>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Self {
        Self
    }
}

impl Render for PrevizHomeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let style = &theme.style;
        let layout = style.layout;
        let size = style.default_size;
        let space = style.space.clone();
        let viewport = window.viewport_size();
        let padding_x = match WindowClass::from_width(viewport.width) {
            WindowClass::Compact => layout.page_padding_x_compact,
            WindowClass::Regular | WindowClass::Wide | WindowClass::Ultra => layout.page_padding_x,
        };
        let available = f32::from((viewport.width - padding_x * 2.).min(layout.reading_width));
        let (preview_width, preview_height) =
            preview_size(available, f32::from(viewport.height), PREVIZ_RATIO_VALUE);
        PageScaffold::new("previz-page")
            .width(PageWidth::Reading)
            .title(t!("home.previz.title"))
            .child(
                div()
                    .id("previz-frame")
                    .test_support()
                    .relative()
                    .flex_shrink_0()
                    .mx_auto()
                    .w(px(preview_width))
                    .max_w_full()
                    .h(px(preview_height))
                    .overflow_hidden()
                    .rounded(style.radius.md)
                    .border(style.border.width)
                    .border_color(theme.colors.border.default)
                    .bg(theme.colors.surface.sunken)
                    .child(
                        v_flex()
                            .id("previz-empty")
                            .test_support()
                            .size_full()
                            .items_center()
                            .justify_center()
                            .gap(space.control_gap)
                            .child(
                                Icon::new(concept(Concept::Scene))
                                    .with_size(style.size_metrics(size).icon)
                                    .text_color(theme.colors.text.muted),
                            )
                            .child(
                                typography(div(), TypographyRole::SectionTitle, size, cx)
                                    .text_color(theme.colors.text.primary)
                                    .child(t!("scene.preview.empty")),
                            )
                            .child(
                                typography(div(), TypographyRole::Caption, size, cx)
                                    .text_color(theme.colors.text.secondary)
                                    .child(t!("scene.preview.empty_detail")),
                            ),
                    ),
            )
            .child(
                Surface::new()
                    .w_full()
                    .min_w_0()
                    .gap(space.section_gap)
                    .child(
                        InlineAlert::new(
                            "previz-generate-unavailable",
                            t!("scene.generate.unavailable"),
                        )
                        .tone(StatusTone::Info),
                    )
                    .child(
                        FieldRow::new()
                            .child(
                                Field::new(t!("home.previz.ratio"))
                                    .child(InputField::read_only_value(PREVIZ_RATIO_LABEL)),
                            )
                            .child(Field::new(t!("home.previz.duration")).child(
                                InputField::read_only_value(
                                    t!("home.previz.duration_auto").into_owned(),
                                ),
                            )),
                    ),
            )
    }
}

const MIN_PREVIZ_PREVIEW_HEIGHT: f32 = 120.0;
const PREVIZ_PREVIEW_VIEWPORT_HEIGHT_RATIO: f32 = 0.56;

fn preview_size(available_width: f32, viewport_height: f32, ratio: f32) -> (f32, f32) {
    let max_height =
        (viewport_height * PREVIZ_PREVIEW_VIEWPORT_HEIGHT_RATIO).max(MIN_PREVIZ_PREVIEW_HEIGHT);
    let width = (max_height * ratio).min(available_width).max(1.);
    (width, (width / ratio).min(max_height))
}

fn greeting_key(hour: u32) -> &'static str {
    match hour {
        0..=11 => "home.greeting.morning",
        12..=17 => "home.greeting.afternoon",
        _ => "home.greeting.evening",
    }
}

fn compact_recent_item_width(
    available: Option<Pixels>,
    gutter: Pixels,
    fallback: Pixels,
) -> Pixels {
    available
        .map(|width| ((width - gutter) / 2.).max(px(1.)))
        .unwrap_or(fallback)
}

fn recent_grid_columns(
    available: Option<Pixels>,
    gutter: Pixels,
    min_card_width: Pixels,
) -> u16 {
    let Some(width) = available else {
        return 2;
    };
    let stride = (min_card_width + gutter).max(px(1.));
    ((width + gutter) / stride)
        .floor()
        .clamp(1., RECENT_LIMIT as f32) as u16
}

fn quick_start_columns(
    window_class: WindowClass,
    available: Option<Pixels>,
    reading: Pixels,
) -> u16 {
    if window_class == WindowClass::Compact {
        return 2;
    }
    match available {
        Some(width) if width >= reading => 4,
        Some(_) | None => 2,
    }
}

fn filter_activity(entries: Vec<ActivityEntry>, filter: ActivityFilter) -> Vec<ActivityEntry> {
    entries
        .into_iter()
        .filter(|entry| match filter {
            ActivityFilter::All => true,
            ActivityFilter::NeedsAttention => entry.needs_attention,
        })
        .take(ACTIVITY_LIMIT)
        .collect()
}

fn start_block_reason(input: &StartInput) -> Option<StartBlock> {
    if input.busy {
        return Some(StartBlock::Busy);
    }
    if input.project_switching {
        return Some(StartBlock::ProjectSwitching);
    }
    if input.models_loading {
        return Some(StartBlock::Loading);
    }
    if !input.has_model {
        return Some(StartBlock::NoModel);
    }
    if input.draft_empty && input.attachments_empty {
        return Some(StartBlock::EmptyDraft);
    }
    if input.new_project && input.draft_empty {
        return Some(StartBlock::EmptyDraft);
    }
    None
}

fn block_key(block: StartBlock) -> &'static str {
    match block {
        StartBlock::Busy => "home.composer.starting",
        StartBlock::ProjectSwitching => "home.composer.project_switching",
        StartBlock::Loading => "home.composer.loading_model",
        StartBlock::NoModel => "home.composer.no_model",
        StartBlock::EmptyDraft => "home.composer.start_empty",
    }
}

fn reveal_start(
    consumed: bool,
    window_active: bool,
    reduced_motion: bool,
    composer_focused: bool,
    startup_animation: bool,
) -> RevealStart {
    if consumed || !window_active || reduced_motion || composer_focused || !startup_animation {
        RevealStart::Finish
    } else {
        RevealStart::Prime
    }
}

fn reveal_cancelled(
    window_active: bool,
    reduced_motion: bool,
    composer_focused: bool,
    startup_animation: bool,
) -> bool {
    !window_active || reduced_motion || composer_focused || !startup_animation
}

fn checklist_visible(
    has_model: bool,
    has_project: bool,
    generation: bool,
    dismissed: bool,
) -> bool {
    !(dismissed || (has_model && has_project && generation))
}

fn generation_milestone(celebrated: bool, has_output: bool, has_task: bool) -> bool {
    celebrated || has_output || has_task
}

pub(crate) fn persist_generation_milestone(
    app_state: &Entity<AppState>,
    prefs: &Entity<UiPreferences>,
    cx: &mut App,
) {
    if prefs.read(cx).first_generation_celebrated() {
        return;
    }
    let reached = {
        let state = app_state.read(cx);
        let has_output = state
            .semantic_snapshot()
            .is_some_and(|snapshot| snapshot_has_generation_output(snapshot.as_ref()));
        generation_milestone(false, has_output, tasks_have_generation(state.tasks()))
    };
    if reached {
        prefs.update(cx, |prefs, cx| {
            prefs.set_first_generation_celebrated(true, cx);
        });
    }
}

fn snapshot_has_generation_output(snapshot: &SemanticSnapshot) -> bool {
    snapshot.core().generation_nodes().any(|row| {
        let key = app::NodeKey::new(row.scope().clone(), row.root().clone());
        snapshot
            .core()
            .node_state_in(&key)
            .is_some_and(|state| matches!(state, app::NodeState::Ready))
    })
}

fn task_marks_generation_milestone(task_type: TaskType, state: &TaskState) -> bool {
    matches!(
        (task_type, state),
        (
            TaskType::ImageGeneration | TaskType::VideoGeneration | TaskType::AudioGeneration,
            TaskState::Succeeded
        )
    )
}

fn tasks_have_generation(tasks: &[TaskSnapshot]) -> bool {
    tasks
        .iter()
        .any(|task| task_marks_generation_milestone(task.task_type(), task.state()))
}

fn activity_title(base: String, project: Option<&str>) -> String {
    match project.filter(|name| !name.trim().is_empty()) {
        Some(project) => format!("{base} · {project}"),
        None => base,
    }
}

fn approval_activity_detail(approval: &app::PendingApproval) -> String {
    match approval.request() {
        ApprovalRequest::AgentCommand { approval } => {
            let command = approval.command.join(" ");
            if command.trim().is_empty() {
                approval.reason.clone().unwrap_or_default()
            } else {
                command
            }
        }
        ApprovalRequest::AgentPatch { approval } => {
            let files = approval
                .files
                .iter()
                .map(|file| file.path.clone())
                .collect::<Vec<_>>()
                .join(", ");
            if files.is_empty() {
                approval.reason.clone().unwrap_or_default()
            } else {
                files
            }
        }
        ApprovalRequest::SemanticGenerationGate { .. } => {
            t!("home.activity.approval_generation").into_owned()
        }
        _ => String::new(),
    }
}

fn task_activity(task: &TaskSnapshot, project_directory: Option<PathBuf>) -> Option<ActivityEntry> {
    let (tone, detail) = match task.state() {
        TaskState::Queued | TaskState::Running => return None,
        TaskState::Succeeded => (
            StatusTone::Success,
            t!("home.activity.succeeded").into_owned(),
        ),
        TaskState::Failed(_) => (
            StatusTone::Danger,
            task_failure_reason(task.state())
                .unwrap_or_else(|| t!("home.activity.failed").into_owned()),
        ),
        TaskState::Cancelled => (
            StatusTone::Neutral,
            t!("home.activity.cancelled").into_owned(),
        ),
        TaskState::Interrupted => (
            StatusTone::Warning,
            t!("home.activity.interrupted").into_owned(),
        ),
        TaskState::ResultUnknown(_) => (
            StatusTone::Warning,
            task_result_unknown_detail(task.state(), task.task_type())
                .unwrap_or_else(|| t!("home.activity.result_unknown").into_owned()),
        ),
        _ => (StatusTone::Neutral, t!("home.activity.failed").into_owned()),
    };
    let type_label = home_task_type_label(task);
    let generation_action = generation_task_action(task.state(), task.task_type());
    let title = if generation_action {
        task_generation_title(task).unwrap_or(type_label)
    } else {
        match task_source_label(task.source()) {
            Some(source) if !source.trim().is_empty() => format!("{type_label} · {source}"),
            _ => type_label,
        }
    };
    let action = match task.state() {
        TaskState::Failed(_) | TaskState::Interrupted if task.retryable() => {
            Some(ActivityAction::Retry(task.id().clone()))
        }
        TaskState::ResultUnknown(_) if generation_action => {
            Some(ActivityAction::GenerationTask {
                id: task.id().clone(),
                accepted: task_result_unknown_accepted(task.state()),
            })
        }
        TaskState::Failed(_) | TaskState::Interrupted | TaskState::ResultUnknown(_) => {
            Some(ActivityAction::Open(project_directory.clone()))
        }
        _ => None,
    };
    Some(ActivityEntry {
        id: format!("home-activity-task-{}", task.id()),
        title,
        detail,
        tone,
        needs_attention: task_needs_attention(task.state()),
        target: project_directory,
        target_node: generation_action
            .then(|| task.source().node().cloned())
            .flatten(),
        action,
    })
}

fn home_task_type_label(task: &TaskSnapshot) -> String {
    task_type_label_for_name(task.name(), task.task_type())
}

fn attachment_rejection(existing: usize, project_required: bool) -> Option<&'static str> {
    if project_required {
        return Some("home.composer.attach_project_required");
    }
    if existing >= MAX_ATTACHMENTS {
        return Some(ATTACHMENT_LIMIT_CODE);
    }
    None
}

fn attachment_item(attachment: &app::Attachment) -> Option<MediaItem> {
    let source = MediaSource::ProjectFile(app::WorkspacePath::parse(attachment.path()).ok()?);
    let asset_type = if attachment.mime_type().starts_with("image/") {
        app::AssetType::Image
    } else if attachment.mime_type().starts_with("video/") {
        app::AssetType::Video
    } else if attachment.mime_type().starts_with("audio/") {
        app::AssetType::Audio
    } else if attachment.mime_type().starts_with("text/") {
        app::AssetType::Document
    } else {
        app::AssetType::Other
    };
    Some(MediaItem::new(
        ElementId::Name(format!("home-attachment-media-{}", attachment.path()).into()),
        attachment.name().to_owned(),
        asset_type,
        source,
    ))
}

fn image_attachment_item(attachment: &app::Attachment) -> Option<MediaItem> {
    let item = attachment_item(attachment)?;
    (item.asset_type() == app::AssetType::Image).then_some(item)
}

fn attachment_request(item: MediaItem, scale: f32) -> ThumbnailRequest {
    ThumbnailRequest::new(
        item,
        gpui_kit::Size::new(px(56.), px(56.)),
        scale,
        MediaFit::Cover,
        DecodeTier::Thumbnail,
    )
}

fn is_unfinished(state: &TaskState) -> bool {
    matches!(state, TaskState::Queued | TaskState::Running)
}

fn task_tone(state: &TaskState) -> StatusTone {
    match state {
        TaskState::Queued => StatusTone::Neutral,
        TaskState::Running => StatusTone::Running,
        TaskState::Succeeded => StatusTone::Success,
        TaskState::Failed(_) => StatusTone::Danger,
        TaskState::Cancelled => StatusTone::Neutral,
        TaskState::Interrupted => StatusTone::Warning,
        TaskState::ResultUnknown(_) => StatusTone::Warning,
        _ => StatusTone::Neutral,
    }
}

fn task_needs_attention(state: &TaskState) -> bool {
    matches!(
        state,
        TaskState::Failed(_) | TaskState::Interrupted | TaskState::ResultUnknown(_)
    )
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use std::time::{Duration, Instant};

    use app::test_support::TestAppHarness;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, Pixels, Role, TestAppContext, px, size};
    use theme::{AppTheme, AppearanceMode, StyleTheme, ThemePreference, ThemeRegistry};

    use super::{
        ACTIVITY_LIMIT, ATTACHMENT_LIMIT_CODE, ActivityEmpty, ActivityEntry, ActivityFilter,
        HomeView, MAX_ATTACHMENTS, PrevizHomeView, RevealStart, StartBlock, StartInput,
        activity_title, approval_activity_detail, attachment_rejection, checklist_visible,
        compact_recent_item_width, filter_activity, generation_milestone, greeting_key,
        preview_size, quick_start_columns, recent_grid_columns, reveal_cancelled, reveal_start,
        start_block_reason, task_marks_generation_milestone, task_needs_attention,
    };
    use crate::design::StatusTone;
    use crate::layout::WindowClass;
    use crate::state::{AppState, UiPreferences};

    fn install_theme(cx: &mut gpui_kit::App) {
        gpui_kit::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
        cx.set_reduce_motion(true);
    }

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

    fn start_input() -> StartInput {
        StartInput {
            draft_empty: false,
            attachments_empty: true,
            new_project: false,
            busy: false,
            project_switching: false,
            models_loading: false,
            has_model: true,
        }
    }

    fn open_home(
        cx: &mut TestAppContext,
        harness: &TestAppHarness,
        width: Pixels,
        height: Pixels,
    ) -> (gpui_kit::Entity<HomeView>, gpui_kit::VisualTestContext) {
        let handle = harness.handle();
        let (view, window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let prefs = cx.new(|cx| UiPreferences::new(handle.clone(), None, cx));
            HomeView::new(app_state, prefs, window, cx)
        });
        window.simulate_resize(size(width, height));
        window.update(|window, cx| window.render_frame(cx));
        (view, window.clone())
    }

    fn assert_close(actual: Pixels, expected: Pixels, label: &str) {
        assert!(
            (f32::from(actual) - f32::from(expected)).abs() <= 1.,
            "{label}: expected {expected:?}, got {actual:?}"
        );
    }

    #[test]
    fn greeting_follows_local_hour_buckets() {
        assert_eq!(greeting_key(0), "home.greeting.morning");
        assert_eq!(greeting_key(11), "home.greeting.morning");
        assert_eq!(greeting_key(12), "home.greeting.afternoon");
        assert_eq!(greeting_key(17), "home.greeting.afternoon");
        assert_eq!(greeting_key(18), "home.greeting.evening");
        assert_eq!(greeting_key(23), "home.greeting.evening");
    }

    #[test]
    fn recent_metadata_joins_each_available_field() {
        assert_eq!(super::project_metadata([None, Some("")]), None);
        assert_eq!(
            super::project_metadata([Some("2 canvases"), None]).as_deref(),
            Some("2 canvases")
        );
        assert_eq!(
            super::project_metadata([None, Some("now")]).as_deref(),
            Some("now")
        );
        assert_eq!(
            super::project_metadata([Some("2 canvases"), Some("now")]).as_deref(),
            Some("2 canvases · now")
        );
    }

    #[test]
    fn quick_start_switches_to_four_columns_at_reading_width() {
        let reading = px(720.);
        assert_eq!(
            quick_start_columns(WindowClass::Regular, Some(reading), reading),
            4
        );
        assert_eq!(
            quick_start_columns(WindowClass::Regular, Some(reading - px(1.)), reading),
            2
        );
        assert_eq!(
            quick_start_columns(WindowClass::Wide, Some(reading), reading),
            4
        );
        assert_eq!(quick_start_columns(WindowClass::Regular, None, reading), 2);
        assert_eq!(
            quick_start_columns(WindowClass::Compact, Some(px(1440.)), reading),
            2
        );
    }

    #[test]
    fn compact_continue_cards_split_the_measured_width_in_half() {
        assert_eq!(
            compact_recent_item_width(Some(px(844.)), px(16.), px(300.)),
            px(414.)
        );
        assert_eq!(compact_recent_item_width(None, px(16.), px(300.)), px(300.));
        assert_eq!(
            compact_recent_item_width(Some(px(10.)), px(16.), px(300.)),
            px(1.)
        );
    }

    #[test]
    fn recent_grid_columns_keep_equal_cards_within_safe_widths() {
        let gutter = px(24.);
        let min_card_width = px(240.);
        assert_eq!(recent_grid_columns(None, gutter, min_card_width), 2);
        assert_eq!(
            recent_grid_columns(Some(px(448.)), gutter, min_card_width),
            1
        );
        assert_eq!(
            recent_grid_columns(Some(px(628.)), gutter, min_card_width),
            2
        );
        assert_eq!(
            recent_grid_columns(Some(px(768.)), gutter, min_card_width),
            3
        );
        assert_eq!(
            recent_grid_columns(Some(px(1020.)), gutter, min_card_width),
            3
        );
        assert_eq!(
            recent_grid_columns(Some(px(1032.)), gutter, min_card_width),
            4
        );
        assert_eq!(
            recent_grid_columns(Some(px(4000.)), gutter, min_card_width),
            4
        );
        assert_eq!(
            recent_grid_columns(Some(px(1.)), gutter, min_card_width),
            1
        );
    }

    #[test]
    fn activity_titles_pair_type_with_project_and_keep_concrete_approval_detail() {
        assert_eq!(
            activity_title("Waiting for approval".to_owned(), Some("Inn")),
            "Waiting for approval · Inn"
        );
        assert_eq!(
            activity_title("Waiting for approval".to_owned(), None),
            "Waiting for approval"
        );
        let approval = app::PendingApproval::for_snapshot(
            app::ApprovalId::from_host("approval-1"),
            app::ApprovalRequest::AgentCommand {
                approval: app::CommandApproval::new(
                    "call-1",
                    vec!["echo".to_owned(), "hello".to_owned()],
                    "/tmp",
                ),
            },
        );
        assert_eq!(approval_activity_detail(&approval), "echo hello");
    }

    #[test]
    fn activity_empty_kind_keeps_no_activity_and_no_matches_distinct() {
        let start = ActivityEmpty::from_contents(true);
        let filtered = ActivityEmpty::from_contents(false);
        assert_eq!(start, ActivityEmpty::NoActivity);
        assert_eq!(filtered, ActivityEmpty::NoMatches);
        assert_ne!(start.title_key(), filtered.title_key());
        assert!(start.offers_start_actions());
        assert!(!filtered.offers_start_actions());
    }

    #[test]
    fn activity_filter_keeps_attention_entries_and_caps_the_list() {
        fn entry(id: &str, needs_attention: bool) -> ActivityEntry {
            ActivityEntry {
                id: id.to_owned(),
                title: id.to_owned(),
                detail: String::new(),
                tone: StatusTone::Neutral,
                needs_attention,
                target: None,
                target_node: None,
                action: None,
            }
        }

        let all = filter_activity(
            vec![
                entry("home-activity-ok", false),
                entry("home-activity-attention", true),
            ],
            ActivityFilter::All,
        );
        assert_eq!(all.len(), 2);
        let attention = filter_activity(
            vec![
                entry("home-activity-ok", false),
                entry("home-activity-attention", true),
            ],
            ActivityFilter::NeedsAttention,
        );
        assert_eq!(attention.len(), 1);
        assert_eq!(
            attention.first().map(|entry| entry.id.as_str()),
            Some("home-activity-attention")
        );
        let capped = (0..ACTIVITY_LIMIT + 4)
            .map(|index| entry(&format!("home-activity-{index}"), true))
            .collect();
        assert_eq!(
            filter_activity(capped, ActivityFilter::All).len(),
            ACTIVITY_LIMIT
        );
    }

    #[test]
    fn home_reveal_is_consumed_on_first_paint() {
        assert_eq!(
            reveal_start(false, true, false, false, true),
            RevealStart::Prime
        );
        assert_eq!(
            reveal_start(true, true, false, false, true),
            RevealStart::Finish
        );
        assert_eq!(
            reveal_start(false, false, false, false, true),
            RevealStart::Finish
        );
        assert_eq!(
            reveal_start(false, true, true, false, true),
            RevealStart::Finish
        );
        assert_eq!(
            reveal_start(false, true, false, true, true),
            RevealStart::Finish
        );
        assert_eq!(
            reveal_start(false, true, false, false, false),
            RevealStart::Finish
        );
        assert!(!reveal_cancelled(true, false, false, true));
        assert!(reveal_cancelled(false, false, false, true));
        assert!(reveal_cancelled(true, true, false, true));
        assert!(reveal_cancelled(true, false, true, true));
        assert!(reveal_cancelled(true, false, false, false));
    }

    #[test]
    fn checklist_requires_a_real_generation_milestone() {
        assert!(checklist_visible(false, false, false, false));
        assert!(checklist_visible(true, false, false, false));
        assert!(checklist_visible(true, true, false, false));
        assert!(!checklist_visible(true, true, true, false));
        assert!(!checklist_visible(true, true, false, true));
        assert!(!checklist_visible(false, false, false, true));
        assert!(!generation_milestone(false, false, false));
        assert!(generation_milestone(true, false, false));
        assert!(generation_milestone(false, true, false));
        assert!(generation_milestone(false, false, true));
        assert!(task_marks_generation_milestone(
            app::TaskType::ImageGeneration,
            &app::TaskState::Succeeded
        ));
        assert!(task_marks_generation_milestone(
            app::TaskType::VideoGeneration,
            &app::TaskState::Succeeded
        ));
        assert!(!task_marks_generation_milestone(
            app::TaskType::AssetImport,
            &app::TaskState::Succeeded
        ));
        assert!(!task_marks_generation_milestone(
            app::TaskType::ImageGeneration,
            &app::TaskState::Running
        ));
        assert!(!task_needs_attention(&app::TaskState::Succeeded));
    }

    #[test]
    fn start_requires_a_valid_draft_and_available_model() {
        let mut input = start_input();
        input.draft_empty = true;
        input.attachments_empty = true;
        assert_eq!(start_block_reason(&input), Some(StartBlock::EmptyDraft));

        input.attachments_empty = false;
        assert_eq!(start_block_reason(&input), None);

        input.new_project = true;
        assert_eq!(start_block_reason(&input), Some(StartBlock::EmptyDraft));

        let mut input = start_input();
        input.busy = true;
        assert_eq!(start_block_reason(&input), Some(StartBlock::Busy));
        input.busy = false;
        input.project_switching = true;
        assert_eq!(
            start_block_reason(&input),
            Some(StartBlock::ProjectSwitching)
        );
        input.project_switching = false;
        input.models_loading = true;
        assert_eq!(start_block_reason(&input), Some(StartBlock::Loading));
        input.models_loading = false;
        input.has_model = false;
        assert_eq!(start_block_reason(&input), Some(StartBlock::NoModel));
        input.has_model = true;
        assert_eq!(start_block_reason(&input), None);
    }

    #[test]
    fn previz_preview_dominates_the_page_at_every_ratio() {
        for (available, viewport_height) in [(720.0_f32, 800.0_f32), (720.0, 700.0)] {
            for ratio_value in [16.0 / 9.0, 9.0 / 16.0, 2.39, 1.85, 4.0 / 3.0] {
                let (width, preview_height) = preview_size(available, viewport_height, ratio_value);
                assert!((width / preview_height - ratio_value).abs() < 1e-4);
                assert!(width <= available + 1e-4);
                assert!(preview_height <= viewport_height * 0.56 + 1e-4);
            }
            let (width, preview_height) = preview_size(available, viewport_height, 16.0 / 9.0);
            assert!(width >= available * 0.9);
            assert!(preview_height >= viewport_height * 0.5);
        }
        let (portrait_width, portrait_height) = preview_size(720.0, 800.0, 9.0 / 16.0);
        assert!(portrait_height > portrait_width);
    }

    #[test]
    fn attachment_admission_stops_at_twenty() {
        assert_eq!(attachment_rejection(0, false), None);
        assert_eq!(attachment_rejection(19, false), None);
        assert_eq!(
            attachment_rejection(MAX_ATTACHMENTS, false),
            Some(ATTACHMENT_LIMIT_CODE)
        );
        assert_eq!(
            attachment_rejection(0, true),
            Some("home.composer.attach_project_required")
        );
    }

    #[gpui_kit::test]
    fn home_activity_panel_fits_every_builtin_theme_in_english(cx: &mut TestAppContext) {
        let _locale = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        cx.update(install_theme);
        let (_view, mut window) = open_home(cx, &harness, px(1280.), px(800.));
        let registry = ThemeRegistry::with_builtins();
        let palettes = registry
            .palettes()
            .map(|palette| palette.id.clone())
            .collect::<Vec<_>>();
        for palette in palettes {
            for appearance in [AppearanceMode::Light, AppearanceMode::Dark] {
                for style in [StyleTheme::Precision, StyleTheme::Tactile] {
                    let mut preference = ThemePreference::default();
                    preference.palette = palette.clone();
                    preference.appearance = appearance;
                    preference.style = style;
                    let theme = registry.resolve(&preference, None);
                    let activity_width = theme.style.layout.activity_width;
                    let page_padding = theme.style.layout.page_padding_x;
                    cx.update(|cx| theme::install(theme, cx));
                    window.update(|window, cx| {
                        window.render_frame(cx);
                        let panel = window.find("home-activity-panel").bounds();
                        assert_close(panel.size.width, activity_width, "activity panel width");
                        assert_close(
                            panel.right(),
                            px(1280.) - page_padding,
                            "activity panel right edge",
                        );
                        let filter = window.find("home-activity-filter-attention").bounds();
                        let track = window.find("home-activity-filter").bounds();
                        assert!(filter.left() >= panel.left());
                        assert!(filter.right() <= panel.right());
                        assert!(filter.top() > panel.top());
                        let empty = window.find("home-activity-empty").bounds();
                        assert!(track.size.width < empty.size.width);
                        assert!(empty.left() >= panel.left());
                        assert!(empty.right() <= panel.right());
                        for action in ["home-empty-new-project", "home-empty-open-folder"] {
                            let bounds = window.find(action).bounds();
                            assert!(bounds.left() >= panel.left());
                            assert!(bounds.right() <= panel.right());
                        }
                    });
                }
            }
        }
        cx.update(|cx| {
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        window.simulate_resize(size(px(1610.), px(1224.)));
        window.update(|window, cx| {
            window.render_frame(cx);
            let panel = window.find("home-activity-panel").bounds();
            let layout = cx.global::<AppTheme>().style.layout;
            let page_width = px(1610.).min(layout.browse_max_width);
            let page_left = (px(1610.) - page_width) / 2.;
            assert_close(panel.size.width, layout.activity_width, "wide panel width");
            assert_close(
                panel.right(),
                page_left + page_width - layout.page_padding_x,
                "wide panel right edge",
            );
        });
        window.simulate_resize(size(px(960.), px(700.)));
        window.update(|window, cx| {
            window.render_frame(cx);
            let panel = window.find("home-activity-panel").bounds();
            let layout = cx.global::<AppTheme>().style.layout;
            assert_close(
                panel.left(),
                layout.page_padding_x_compact,
                "compact activity panel left",
            );
            assert_close(
                panel.right(),
                px(960.) - layout.page_padding_x_compact,
                "compact activity panel right",
            );
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn home_activity_empty_state_offers_start_actions(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        cx.update(install_theme);
        cx.update(|cx| {
            cx.bind_keys([gpui_kit::KeyBinding::new(
                "ctrl-k",
                super::OpenCommandPalette,
                None,
            )]);
        });
        let (_view, mut window) = open_home(cx, &harness, px(1280.), px(800.));
        window.update(|window, cx| {
            window.render_frame(cx);
            let greeting = window.find("home-greeting").bounds();
            let composer = window.find("home-composer").bounds();
            assert_close(greeting.left(), composer.left(), "intro left edge");
            assert_close(greeting.right(), composer.right(), "intro right edge");
            assert!(window.try_find("home-command-shortcut").is_none());
            assert_eq!(window.find("home-start").disabled(), Some(true));
            for id in [
                "home-project-picker",
                "home-checklist-media-models",
                "home-empty-new-project",
                "home-empty-open-folder",
            ] {
                assert_eq!(window.find(id).role(), Some(Role::Button), "{id}");
            }
            for name in ["blank", "storyboard", "character", "img2vid"] {
                assert_eq!(
                    window.find(format!("home-quick-{name}")).role(),
                    Some(Role::Button),
                    "{name}"
                );
            }
            assert!(window.try_find("home-activity-empty").is_some());
            assert!(window.try_find("home-tasks-panel").is_none());
            assert!(window.try_find("home-activity-clear-filter").is_none());
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn home_activity_populated_and_filtered_empty_states(cx: &mut TestAppContext) {
        let _locale_guard =
            crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        harness.seed_snapshot_completed_activity();
        cx.update(install_theme);
        let (_view, mut window) = open_home(cx, &harness, px(1280.), px(800.));
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("home-activity-empty").is_none());
            assert!(window.try_find("home-tasks-panel").is_none());
        });
        window.update(|window, cx| {
            window.click("home-activity-filter-attention", cx);
            window.render_frame(cx);
            assert!(window.try_find("home-activity-empty").is_some());
            assert!(window.try_find("home-activity-clear-filter").is_some());
            assert!(window.try_find("home-empty-new-project").is_none());
        });
        window.update(|window, cx| {
            window.click("home-activity-clear-filter", cx);
            window.render_frame(cx);
            assert!(window.try_find("home-activity-empty").is_none());
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn home_task_queue_groups_with_the_activity_column(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        harness.seed_snapshot_tasks();
        let (snapshot, _events) = harness.handle().subscribe();
        let running = snapshot
            .tasks()
            .iter()
            .find(|task| matches!(task.state(), app::TaskState::Running))
            .cloned()
            .expect("running task");
        let queued = snapshot
            .tasks()
            .iter()
            .find(|task| matches!(task.state(), app::TaskState::Queued))
            .cloned()
            .expect("queued task");
        cx.update(install_theme);
        let (_view, mut window) = open_home(cx, &harness, px(1280.), px(800.));
        window.update(|window, _| window.activate_window());
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.is_window_active());
            let layout = cx.global::<AppTheme>().style.layout;
            let tasks = window.find("home-tasks-panel").bounds();
            let activity = window.find("home-activity-panel").bounds();
            assert_close(tasks.size.width, layout.activity_width, "task queue width");
            assert_close(
                activity.size.width,
                layout.activity_width,
                "activity panel width",
            );
            assert!(tasks.bottom() <= activity.top());
            assert!(
                window
                    .try_find(format!("home-task-progress-{}", running.id()))
                    .is_some(),
                "an active window shows the running progress bar"
            );
            assert!(
                window
                    .try_find(format!("home-task-progress-{}", queued.id()))
                    .is_none(),
                "a queued task without progress has no bar"
            );
            assert!(
                window
                    .try_find(format!("home-task-cancel-{}", running.id()))
                    .is_some(),
                "the running task cancel action is reachable"
            );
            assert!(
                window
                    .try_find(format!("home-task-cancel-{}", queued.id()))
                    .is_some(),
                "the queued task cancel action is reachable"
            );
            window.click("home-activity-filter-attention", cx);
            window.render_frame(cx);
            assert!(window.try_find("home-activity-empty").is_none());
        });
        window.deactivate_window();
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(!window.is_window_active());
            assert!(
                window
                    .try_find(format!("home-task-progress-{}", running.id()))
                    .is_none(),
                "an inactive window suppresses the running progress bar"
            );
            assert!(
                window
                    .try_find(format!("home-task-progress-{}", queued.id()))
                    .is_none(),
                "a queued task keeps its progress bar hidden while inactive"
            );
            assert!(
                window
                    .try_find(format!("home-task-cancel-{}", running.id()))
                    .is_some(),
                "the running task cancel action stays reachable while inactive"
            );
            assert!(
                window
                    .try_find(format!("home-task-cancel-{}", queued.id()))
                    .is_some(),
                "the queued task cancel action stays reachable while inactive"
            );
        });
        window.update(|window, _| window.activate_window());
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.is_window_active());
            assert!(
                window
                    .try_find(format!("home-task-progress-{}", running.id()))
                    .is_some(),
                "reactivating the window restores the running progress bar"
            );
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn home_generation_task_row_requests_opening_the_node(cx: &mut TestAppContext) {
        let _locale_guard =
            crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        harness.seed_snapshot_tasks();
        let handle = harness.handle();
        let (snapshot, _events) = handle.subscribe();
        let accepted = snapshot
            .tasks()
            .iter()
            .find(|task| {
                task.task_type() == app::TaskType::ImageGeneration
                    && matches!(task.state(), app::TaskState::ResultUnknown(_))
            })
            .cloned()
            .expect("accepted generation task");
        let unaccepted = snapshot
            .tasks()
            .iter()
            .find(|task| {
                task.task_type() == app::TaskType::VideoGeneration
                    && matches!(task.state(), app::TaskState::ResultUnknown(_))
            })
            .cloned()
            .expect("unaccepted generation task");
        cx.update(install_theme);
        let (view, mut window) = open_home(cx, &harness, px(1280.), px(1200.));
        window.update(|window, cx| {
            window.render_frame(cx);
            let accepted_id = format!("home-activity-task-{}", accepted.id());
            assert!(
                window
                    .try_find(format!("home-activity-check-again-{}", accepted.id()))
                    .is_some()
            );
            assert!(
                window
                    .try_find(format!("home-activity-dismiss-{}", accepted.id()))
                    .is_some()
            );
            assert!(
                window
                    .try_find(format!("home-activity-check-again-{}", unaccepted.id()))
                    .is_none()
            );
            assert!(
                window
                    .try_find(format!("home-activity-dismiss-{}", unaccepted.id()))
                    .is_some()
            );
            window.click_at(
                accepted_id.clone(),
                gpui_kit::point(px(6.), px(6.)),
                cx,
            );
            window.render_frame(cx);
            let state = view.read(cx).app_state.read(cx);
            let pending = state
                .pending_generation_node()
                .expect("row click requests the generation node");
            assert_eq!(pending.node().as_str(), "hero");
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn removed_generation_task_leaves_the_activity_list(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        harness.seed_snapshot_tasks();
        let handle = harness.handle();
        let (snapshot, _events) = handle.subscribe();
        let task_id = snapshot
            .tasks()
            .iter()
            .find(|task| {
                task.task_type() == app::TaskType::ImageGeneration
                    && matches!(task.state(), app::TaskState::ResultUnknown(_))
            })
            .map(|task| task.id().clone())
            .expect("generation task");
        cx.update(install_theme);
        let (view, mut window) = open_home(cx, &harness, px(1280.), px(1200.));
        let row_id = format!("home-activity-task-{task_id}");
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(row_id.clone()).is_some());
        });
        assert!(harness.remove_snapshot_task(task_id.clone()));
        let view_for_wait = view.clone();
        let task_for_wait = task_id.clone();
        wait_until(&runtime, &mut window, "task removal", |window| {
            window.update(|_, cx| {
                !view_for_wait
                    .read(cx)
                    .app_state
                    .read(cx)
                    .tasks()
                    .iter()
                    .any(|task| task.id() == &task_for_wait)
            })
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(row_id.clone()).is_none());
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn home_template_fill_attachment_and_cancel_use_stable_targets(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        cx.update(install_theme);
        let handle = harness.handle();
        let (view, window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let prefs = cx.new(|cx| UiPreferences::new(handle.clone(), None, cx));
            HomeView::new(app_state, prefs, window, cx)
        });
        window.update(|window, cx| window.render_frame(cx));
        window.run_until_parked();
        window.update(|window, cx| {
            for _ in 0..3 {
                window.click("home-quick-storyboard", cx);
                window.render_frame(cx);
                if !view.read(cx).composer.read(cx).value().is_empty() {
                    break;
                }
            }
            let text = view.read(cx).composer.read(cx).value().to_string();
            assert!(!text.is_empty());
            assert!(
                view.read(cx)
                    .composer
                    .read(cx)
                    .presentation()
                    .focus_handle()
                    .is_focused(window)
            );
            let attach = window.find("home-attach").bounds().size;
            let start = window.find("home-start").bounds().size;
            assert_eq!(attach.height, start.height);
            let first = app::Attachment {
                name: "same.png".to_owned(),
                path: ".agent/attachments/first.png".to_owned(),
                mime_type: "image/png".to_owned(),
            };
            let second = app::Attachment {
                name: "same.png".to_owned(),
                path: ".agent/attachments/second.png".to_owned(),
                mime_type: "image/png".to_owned(),
            };
            view.update(cx, |view, cx| {
                view.attachments = vec![first.clone(), second.clone()];
                view.remove_attachment(first.path(), cx);
                assert_eq!(view.attachments.len(), 1);
                assert_eq!(view.attachments[0].path(), second.path());
            });
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn home_open_project_card_activates_once(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        cx.update(install_theme);
        let handle = harness.handle();
        let second_directory = harness
            .data_directory()
            .join("project")
            .with_file_name("home-project-card-current");
        std::fs::create_dir_all(&second_directory).expect("current project directory");
        let second_directory =
            std::fs::canonicalize(&second_directory).expect("canonical current project directory");
        let directory = harness
            .data_directory()
            .join("project")
            .with_file_name("home-project-card");
        std::fs::create_dir_all(&directory).expect("project directory");
        let directory = std::fs::canonicalize(&directory).expect("canonical project directory");
        runtime
            .block_on(handle.create_semantic_project(app::NewSemanticProject::new(
                second_directory.clone(),
                "Current",
            )))
            .expect("create current project");
        runtime
            .block_on(
                handle.create_semantic_project(app::NewSemanticProject::new(
                    directory.clone(),
                    "Card",
                )),
            )
            .expect("create project");
        runtime
            .block_on(handle.open_semantic_project(app::ProjectLocation::new(second_directory)))
            .expect("open current project");
        let (view, window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let prefs = cx.new(|cx| UiPreferences::new(handle.clone(), None, cx));
            HomeView::new(app_state, prefs, window, cx)
        });
        wait_until(&runtime, window, "home projects loaded", |window| {
            window.update(|_, cx| !view.read(cx).app_state.read(cx).projects().is_empty())
        });
        let card_id = format!("home-project-{}", directory.display());
        window.update(|window, cx| {
            window.render_frame(cx);
            let recent = window.find("home-recent").bounds();
            let quick = window.find("home-quick-start").bounds();
            assert!(
                recent.top() < quick.top(),
                "returning users see recent projects before quick start"
            );
            assert_eq!(window.find(card_id.clone()).role(), Some(Role::Button));
            window.click_at(
                card_id,
                gpui_kit::point(gpui_kit::px(8.), gpui_kit::px(8.)),
                cx,
            );
        });
        wait_until(&runtime, window, "project card activation", |window| {
            window.update(|_, cx| {
                view.read(cx)
                    .app_state
                    .read(cx)
                    .project()
                    .map(|project| project.directory().to_path_buf())
                    .as_deref()
                    == Some(directory.as_path())
            })
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn home_recent_cards_keep_equal_grid_and_tight_section_gap_at_regular_and_compact_sizes(
        cx: &mut TestAppContext,
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        cx.update(install_theme);
        let handle = harness.handle();
        let mut directories = Vec::new();
        for name in ["recent-grid-a", "recent-grid-b"] {
            let directory = harness
                .data_directory()
                .join("project")
                .with_file_name(name);
            std::fs::create_dir_all(&directory).expect("project directory");
            let directory = std::fs::canonicalize(&directory).expect("canonical project directory");
            runtime
                .block_on(
                    handle.create_semantic_project(app::NewSemanticProject::new(
                        directory.clone(),
                        name,
                    )),
                )
                .expect("create project");
            directories.push(directory);
        }
        let (view, mut window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let prefs = cx.new(|cx| UiPreferences::new(handle.clone(), None, cx));
            HomeView::new(app_state, prefs, window, cx)
        });
        window.simulate_resize(size(px(1280.), px(800.)));
        wait_until(&runtime, &mut window, "home recent projects loaded", |window| {
            window.update(|_, cx| view.read(cx).app_state.read(cx).projects().len() == 2)
        });
        for _ in 0..4 {
            window.update(|window, cx| window.render_frame(cx));
            window.run_until_parked();
        }
        let card_ids = directories
            .iter()
            .map(|directory| format!("home-project-{}", directory.display()))
            .collect::<Vec<_>>();
        window.update(|window, cx| {
            let mut cards = card_ids
                .iter()
                .map(|id| {
                    assert_eq!(window.find(id.clone()).role(), Some(Role::Button));
                    window.find(id.clone()).bounds()
                })
                .collect::<Vec<_>>();
            cards.sort_by_key(|bounds| bounds.left());
            let layout = cx.global::<AppTheme>().style.layout;
            let min_card_width = layout.reading_width * (1. / 3.);
            assert_close(cards[0].size.width, cards[1].size.width, "regular card width");
            assert_close(cards[0].size.height, cards[1].size.height, "regular card height");
            assert_close(cards[0].top(), cards[1].top(), "regular card top");
            assert_close(cards[0].bottom(), cards[1].bottom(), "regular card bottom");
            assert!(cards[0].size.width >= min_card_width);
            assert!(cards[1].size.width >= min_card_width);
            assert!(cards[0].right() < cards[1].left());
            let recent = window.find("home-recent").bounds();
            let quick = window.find("home-quick-start").bounds();
            assert_close(recent.bottom(), cards[0].bottom(), "regular recent bottom");
            assert_close(
                quick.top() - recent.bottom(),
                layout.section_gap,
                "regular recent gap",
            );
        });
        window.simulate_resize(size(px(960.), px(700.)));
        for _ in 0..4 {
            window.update(|window, cx| window.render_frame(cx));
            window.run_until_parked();
        }
        window.update(|window, cx| {
            let mut cards = card_ids
                .iter()
                .map(|id| window.find(id.clone()).bounds())
                .collect::<Vec<_>>();
            cards.sort_by_key(|bounds| bounds.left());
            let style = cx.global::<AppTheme>().style.clone();
            let min_card_width = style.layout.reading_width * (1. / 3.);
            assert_close(cards[0].size.width, cards[1].size.width, "compact card width");
            assert_close(cards[0].size.height, cards[1].size.height, "compact card height");
            assert_close(cards[0].top(), cards[1].top(), "compact card top");
            assert_close(cards[0].bottom(), cards[1].bottom(), "compact card bottom");
            assert!(cards[0].size.width >= min_card_width);
            assert!(cards[1].size.width >= min_card_width);
            assert!(cards[0].right() < cards[1].left());
            let recent = window.find("home-recent").bounds();
            let quick = window.find("home-quick-start").bounds();
            assert_close(recent.bottom(), cards[0].bottom(), "compact recent bottom");
            assert_close(
                quick.top() - recent.bottom(),
                style.space.section_gap,
                "compact recent gap",
            );
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn previz_unavailable_page_shows_preview_alert(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        cx.update(install_theme);
        let handle = harness.handle();
        let (_view, window) = cx.add_window_view(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            PrevizHomeView::new(app_state, window, cx)
        });
        window.simulate_resize(size(px(1280.), px(800.)));
        window.update(|window, cx| {
            window.render_frame(cx);
            let frame = window.find("previz-frame").bounds();
            let empty = window.find("previz-empty").bounds();
            assert_close(frame.center().x, empty.center().x, "empty state center");
            assert_close(frame.center().y, empty.center().y, "empty state center");
            assert!(frame.size.width >= px(560.));
            assert!(frame.size.height >= px(300.));
            assert!(window.try_find("previz-generate-unavailable").is_some());
            assert!(window.try_find("previz-open-pose-studio").is_none());
            assert!(window.try_find("previz-ratio-classic").is_none());
            assert!(window.try_find("previz-generate").is_none());
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }
}
