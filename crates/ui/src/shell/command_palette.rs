use std::collections::HashMap;
use std::future::ready;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use app::{
    AppError, AppEvent, AppEventDelivery, AppHandle, ProjectEntry, ProjectSummary, WorkspacePath,
};
use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::{Icon, IndexPath, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, Elevation, TypographyRole};

use crate::design::{clickable, typography};
use crate::shell::menu_and_window::{NewProject, OpenProject};
use crate::shell::root::{Route, SettingsSection};
use crate::state::{AppState, AppStateEvent, ErrorCenter, UiPreferences};
use crate::workspace::file_tree::{is_canvas_path, is_document_path};
use crate::workspace::tabs::WorkspaceTabTarget;

const RECENT_LIMIT: usize = 5;
const SECTION_LIMIT: usize = 100;
const FILE_SCAN_LIMIT: usize = 10_000;
const FILE_CACHE_TTL: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteMode {
    All,
    Files,
    CanvasNodes,
    Commands,
}

impl PaletteMode {
    fn prefix(self) -> &'static str {
        match self {
            PaletteMode::All => "",
            PaletteMode::Files => "@",
            PaletteMode::CanvasNodes => "#",
            PaletteMode::Commands => ">",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaletteAction {
    Navigate(Route),
    OpenProject(PathBuf),
    OpenFile {
        project: Arc<Path>,
        target: WorkspaceTabTarget,
    },
}

impl PaletteAction {
    pub(super) fn applies_to_project(&self, current: Option<&ProjectSummary>) -> bool {
        match self {
            Self::OpenFile { project, .. } => {
                current.map(ProjectSummary::directory) == Some(project.as_ref())
            }
            Self::Navigate(_) | Self::OpenProject(_) => true,
        }
    }
}

impl EventEmitter<PaletteAction> for CommandPalette {}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PaletteCommand {
    Emit(PaletteAction),
    CreateProject,
    PickProjectDirectory,
}

impl PaletteCommand {
    fn dispatched_action(&self) -> Option<Box<dyn Action>> {
        match self {
            PaletteCommand::Emit(_) => None,
            PaletteCommand::CreateProject => Some(Box::new(NewProject)),
            PaletteCommand::PickProjectDirectory => Some(Box::new(OpenProject)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PaletteSection {
    Recent,
    Projects,
    Files,
    Commands,
}

impl PaletteSection {
    fn heading(self) -> SharedString {
        let heading = match self {
            PaletteSection::Recent => t!("command.group.recent"),
            PaletteSection::Projects => t!("command.group.projects"),
            PaletteSection::Files => t!("command.group.files"),
            PaletteSection::Commands => t!("command.group.commands"),
        };
        heading.into_owned().into()
    }
}

struct PaletteEntry {
    section: PaletteSection,
    label: SharedString,
    detail: Option<SharedString>,
    search_text: String,
    icon: IconName,
    command: PaletteCommand,
}

impl PaletteEntry {
    fn new(
        section: PaletteSection,
        label: String,
        icon: IconName,
        command: PaletteCommand,
    ) -> Self {
        Self {
            section,
            search_text: label.to_lowercase(),
            label: label.into(),
            detail: None,
            icon,
            command,
        }
    }

    fn file(project: &Arc<Path>, path: &WorkspacePath) -> Self {
        let path_text = path.as_str();
        let (directory, name) = path_text.rsplit_once('/').unwrap_or(("", path_text));
        let (icon, target) = if is_canvas_path(path_text) {
            (IconName::Workflow, WorkspaceTabTarget::Canvas(path.clone()))
        } else if is_document_path(path_text) {
            (
                IconName::FileText,
                WorkspaceTabTarget::Document(path.clone()),
            )
        } else {
            (IconName::File, WorkspaceTabTarget::Document(path.clone()))
        };
        Self {
            section: PaletteSection::Files,
            label: name.to_owned().into(),
            detail: Some(directory.to_owned().into()),
            search_text: path_text.to_lowercase(),
            icon,
            command: PaletteCommand::Emit(PaletteAction::OpenFile {
                project: project.clone(),
                target,
            }),
        }
    }

    fn command_item(&self) -> CommandItem {
        let label = self.label.clone();
        let icon = self.icon;
        let kind = self
            .detail
            .clone()
            .unwrap_or_else(|| self.section.heading());
        let action = self.command.dispatched_action();
        let shortcut_action = action.as_ref().map(|action| action.boxed_clone());
        let item = CommandItem::new()
            .label(self.label.clone())
            .child(move |window, cx| {
                let theme = cx.global::<AppTheme>();
                let size = theme.style.default_size;
                let shortcut = shortcut_action
                    .as_deref()
                    .and_then(|action| Kbd::global_binding_for_action(action, window));
                clickable(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .mx_neg_2()
                        .my_neg_1p5()
                        .px_2()
                        .py_1p5()
                        .gap_2()
                        .items_center(),
                    true,
                )
                .child(Icon::new(icon).size_4().text_color(theme.colors.text.muted))
                .child(
                    typography(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis(),
                        TypographyRole::Control,
                        size,
                        cx,
                    )
                    .child(label.clone()),
                )
                .child(
                    typography(
                        div()
                            .min_w_0()
                            .max_w_1_2()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis(),
                        TypographyRole::Caption,
                        size,
                        cx,
                    )
                    .text_color(theme.colors.text.muted)
                    .child(kind.clone()),
                )
                .when_some(shortcut, |row, shortcut| {
                    row.child(
                        typography(shortcut, TypographyRole::Shortcut, size, cx)
                            .text_color(theme.colors.text.muted)
                            .flex_shrink_0()
                            .p_0()
                            .border_0()
                            .bg(theme.colors.surface.raised.alpha(0.0)),
                    )
                })
            });
        match action {
            Some(action) => item.action(action),
            None => item,
        }
    }
}

struct ProjectFiles {
    entries: Vec<PaletteEntry>,
    truncated: bool,
}

struct CachedProjectFiles {
    files: ProjectFiles,
    loaded_at: Instant,
}

type RankedSections = Vec<(PaletteSection, Vec<usize>)>;

struct FileResults {
    project: PathBuf,
    query: SharedString,
    sections: RankedSections,
}

#[derive(Default)]
struct FileCache(HashMap<PathBuf, CachedProjectFiles>);

impl FileCache {
    fn get(&self, project: &Path) -> Option<&CachedProjectFiles> {
        self.0.get(project)
    }

    fn is_fresh(&self, project: &Path, now: Instant) -> bool {
        self.get(project)
            .is_some_and(|entry| now.duration_since(entry.loaded_at) < FILE_CACHE_TTL)
    }

    fn invalidate(&mut self, project: &Path) {
        self.0.remove(project);
    }

    fn store(&mut self, project: PathBuf, files: ProjectFiles, now: Instant) {
        self.0
            .retain(|_, entry| now.duration_since(entry.loaded_at) < FILE_CACHE_TTL);
        self.0.insert(
            project,
            CachedProjectFiles {
                files,
                loaded_at: now,
            },
        );
    }
}

pub struct CommandPalette {
    app_state: Entity<AppState>,
    command: Entity<CommandState>,
    visible: bool,
    entries: Vec<PaletteEntry>,
    file_cache: FileCache,
    file_scan: Option<Task<()>>,
    file_results: Option<FileResults>,
    recent: Vec<PaletteCommand>,
    _subscriptions: Vec<Subscription>,
}

impl CommandPalette {
    pub fn new(
        app_state: Entity<AppState>,
        _prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let command = cx.new(|cx| CommandState::new(window, cx));
        let subscription = cx.subscribe(
            &app_state,
            |this, _, event: &AppStateEvent, cx| match event {
                AppStateEvent::ProjectsListChanged => this.rebuild_entries(cx),
                AppStateEvent::SnapshotReplaced => {
                    this.file_cache = FileCache::default();
                    this.reset_file_scan(cx);
                }
                AppStateEvent::ProjectChanged => this.reset_file_scan(cx),
                AppStateEvent::ExternalChange { .. } => {
                    if let Some(project) = this.app_state.read(cx).project() {
                        this.file_cache.invalidate(project.directory());
                        this.reset_file_scan(cx);
                    }
                }
                AppStateEvent::CanvasChanged { .. }
                | AppStateEvent::CanvasSaveStateChanged { .. }
                | AppStateEvent::DocumentChanged
                | AppStateEvent::NodeRunBatchUpdated { .. }
                | AppStateEvent::TasksUpdated
                | AppStateEvent::PendingInteractionsUpdated
                | AppStateEvent::CapabilitiesChanged
                | AppStateEvent::LocalModelsChanged
                | AppStateEvent::SettingsChanged
                | AppStateEvent::UpdateChanged => {}
            },
        );
        let entries = build_entries(app_state.read(cx));
        Self {
            app_state,
            command,
            visible: false,
            entries,
            file_cache: FileCache::default(),
            file_scan: None,
            file_results: None,
            recent: Vec::new(),
            _subscriptions: vec![subscription],
        }
    }

    pub fn open(&mut self, mode: PaletteMode, window: &mut Window, cx: &mut Context<Self>) {
        self.visible = true;
        self.rebuild_entries(cx);
        self.command.update(cx, |command, cx| {
            command.set_query(mode.prefix(), window, cx);
            command.focus(window, cx);
        });
        self.update_file_query(cx);
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.visible = false;
        self.file_scan = None;
        cx.notify();
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    fn rebuild_entries(&mut self, cx: &mut Context<Self>) {
        self.entries = build_entries(self.app_state.read(cx));
        cx.notify();
    }

    fn reset_file_scan(&mut self, cx: &mut Context<Self>) {
        self.file_scan = None;
        self.file_results = None;
        self.update_file_query(cx);
    }

    fn update_file_query(&mut self, cx: &mut Context<Self>) {
        if self.visible {
            let query = self.command.read(cx).query(cx);
            if parse_query(&query).0 == PaletteMode::Files {
                self.load_files(cx);
                self.rank_files(query, cx);
            } else {
                self.file_scan = None;
            }
            cx.notify();
        }
    }

    fn rank_files(&mut self, query: SharedString, cx: &App) {
        let Some(project) = self
            .app_state
            .read(cx)
            .project()
            .map(ProjectSummary::directory)
        else {
            return;
        };
        if self
            .file_results
            .as_ref()
            .is_some_and(|results| results.project == project && results.query == query)
        {
            return;
        }
        self.file_results = self.file_cache.get(project).map(|cached| FileResults {
            project: project.to_path_buf(),
            sections: visible_sections(&cached.files.entries, &self.recent, &query),
            query,
        });
    }

    fn load_files(&mut self, cx: &mut Context<Self>) {
        let app_state = self.app_state.read(cx);
        let Some(project) = app_state.project().map(ProjectSummary::directory) else {
            return;
        };
        if self.file_scan.is_some() || self.file_cache.is_fresh(project, Instant::now()) {
            return;
        }
        self.file_cache.invalidate(project);
        self.file_results = None;
        let project = Arc::<Path>::from(project);
        let handle = app_state.handle().clone();
        let scan = cx.background_spawn({
            let project = project.clone();
            async move {
                let listing = list_project_files(&project, FILE_SCAN_LIMIT, |directory| {
                    let handle = &handle;
                    async move { handle.list_project_entries(&directory).await }
                });
                scan_current_project(&handle, &project, listing).await
            }
        });
        self.file_scan = Some(cx.spawn(async move |this, cx| {
            let result = scan.await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |palette, cx| {
                    palette.file_scan = None;
                    if palette
                        .app_state
                        .read(cx)
                        .project()
                        .map(ProjectSummary::directory)
                        != Some(project.as_ref())
                    {
                        return;
                    }
                    match result {
                        Some(Ok(files)) => {
                            palette
                                .file_cache
                                .store(project.to_path_buf(), files, Instant::now());
                            palette.rank_files(palette.command.read(cx).query(cx), cx);
                        }
                        Some(Err(error)) => ErrorCenter::report("shell.quick_open", error, cx),
                        None => {}
                    }
                    cx.notify();
                });
            }
        }));
    }

    fn confirm(
        &mut self,
        index: IndexPath,
        query: &SharedString,
        shown_sections: &[Vec<PaletteCommand>],
        cx: &mut Context<Self>,
    ) {
        if !self.visible || &self.command.read(cx).query(cx) != query {
            return;
        }
        let Some(command) = shown_sections
            .get(index.section)
            .and_then(|rows| rows.get(index.row))
            .cloned()
        else {
            return;
        };
        if let PaletteCommand::Emit(action) = &command
            && !action.applies_to_project(self.app_state.read(cx).project())
        {
            return;
        }
        self.recent.retain(|recent| recent != &command);
        self.recent.insert(0, command.clone());
        self.recent.truncate(RECENT_LIMIT);
        self.file_results = None;
        self.close(cx);
        match command {
            PaletteCommand::Emit(action) => cx.emit(action),
            PaletteCommand::CreateProject | PaletteCommand::PickProjectDirectory => {}
        }
    }
}

async fn scan_current_project(
    handle: &AppHandle,
    project: &Path,
    listing: impl Future<Output = Result<ProjectFiles, AppError>>,
) -> Option<Result<ProjectFiles, AppError>> {
    let (snapshot, mut events) = handle.subscribe();
    if snapshot.project().map(ProjectSummary::directory) != Some(project) {
        return None;
    }
    let mut project_switch = std::pin::pin!(async {
        loop {
            match events.next().await {
                Some(AppEventDelivery::Event { event, .. }) => {
                    if let AppEvent::ProjectChanged(_) = event {
                        break;
                    }
                }
                Some(AppEventDelivery::ResyncRequired) | None => break,
                Some(_) => break,
            }
        }
    });
    let result = tokio::select! {
        biased;
        () = &mut project_switch => return None,
        result = listing => result,
    };
    tokio::select! {
        biased;
        () = &mut project_switch => None,
        () = ready(()) => Some(result),
    }
}

async fn list_project_files<Listing>(
    project: &Arc<Path>,
    limit: usize,
    mut list_directory: impl FnMut(WorkspacePath) -> Listing,
) -> Result<ProjectFiles, AppError>
where
    Listing: Future<Output = Result<Vec<ProjectEntry>, AppError>>,
{
    let mut pending = vec![WorkspacePath::parse("")?];
    let mut files = Vec::new();
    let mut visited = 0;
    let mut truncated = false;
    'scan: while let Some(directory) = pending.pop() {
        let entries = match list_directory(directory.clone()).await {
            Ok(entries) => entries,
            Err(error) if directory.as_str().is_empty() => return Err(error),
            Err(error) => {
                logging::warn!(error.code = %error.code(), "quick open skipped a directory");
                continue;
            }
        };
        for entry in entries {
            visited += 1;
            if visited > limit {
                truncated = true;
                break 'scan;
            }
            if entry.is_directory() {
                if !is_agent_directory(entry.path().as_str()) {
                    pending.push(entry.path().clone());
                }
            } else {
                files.push(entry.path().clone());
            }
        }
    }
    files.sort_by(|left, right| left.as_str().cmp(right.as_str()));
    Ok(ProjectFiles {
        entries: files
            .iter()
            .map(|path| PaletteEntry::file(project, path))
            .collect(),
        truncated,
    })
}

fn is_agent_directory(path: &str) -> bool {
    path.rsplit('/')
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case(".agent"))
}

fn build_entries(app_state: &AppState) -> Vec<PaletteEntry> {
    let projects = app_state.projects().iter().map(|project| {
        PaletteEntry::new(
            PaletteSection::Projects,
            project.name().to_owned(),
            IconName::Folder,
            PaletteCommand::Emit(PaletteAction::OpenProject(
                project.directory().to_path_buf(),
            )),
        )
    });
    let project_commands = [
        PaletteEntry::new(
            PaletteSection::Commands,
            t!("command.item.new_project").into_owned(),
            IconName::Plus,
            PaletteCommand::CreateProject,
        ),
        PaletteEntry::new(
            PaletteSection::Commands,
            t!("command.item.open_project").into_owned(),
            IconName::FolderOpen,
            PaletteCommand::PickProjectDirectory,
        ),
    ];
    let routes = [
        (Route::Home, "shell.sidebar.home", IconName::House),
        (Route::Projects, "shell.sidebar.projects", IconName::Folder),
        (Route::Assets, "shell.sidebar.assets", IconName::Images),
        (Route::Plugins, "shell.sidebar.plugins", IconName::Puzzle),
        (Route::TrumanMap, "shell.sidebar.truman_map", IconName::Box),
    ]
    .into_iter()
    .map(|(route, page, icon)| {
        PaletteEntry::new(
            PaletteSection::Commands,
            t!("command.item.go_to", page = t!(page)).into_owned(),
            icon,
            PaletteCommand::Emit(PaletteAction::Navigate(route)),
        )
    });
    let settings = SettingsSection::ALL.into_iter().map(|section| {
        PaletteEntry::new(
            PaletteSection::Commands,
            t!("command.item.settings", section = t!(section.title())).into_owned(),
            section.icon(),
            PaletteCommand::Emit(PaletteAction::Navigate(Route::Settings(section))),
        )
    });
    projects
        .chain(project_commands)
        .chain(routes)
        .chain(settings)
        .collect()
}

fn file_match_rank(path: &str, terms: &[&str]) -> Option<usize> {
    let name = path.rsplit('/').next().unwrap_or(path);
    terms
        .iter()
        .map(|term| {
            if name.starts_with(term) {
                Some(0)
            } else if name.contains(term) {
                Some(1)
            } else if path.contains(term) {
                Some(2)
            } else if is_subsequence(term, path) {
                Some(3)
            } else {
                None
            }
        })
        .sum()
}

fn is_subsequence(needle: &str, haystack: &str) -> bool {
    let mut haystack = haystack.chars();
    needle
        .chars()
        .all(|character| haystack.any(|candidate| candidate == character))
}

fn parse_query(query: &str) -> (PaletteMode, &str) {
    let query = query.trim_start();
    [
        PaletteMode::Commands,
        PaletteMode::Files,
        PaletteMode::CanvasNodes,
    ]
    .into_iter()
    .find_map(|mode| query.strip_prefix(mode.prefix()).map(|terms| (mode, terms)))
    .unwrap_or((PaletteMode::All, query))
}

fn visible_sections(
    entries: &[PaletteEntry],
    recent: &[PaletteCommand],
    query: &str,
) -> RankedSections {
    let (mode, terms) = parse_query(query);
    let terms = terms.to_lowercase();
    let terms = terms.split_whitespace().collect::<Vec<_>>();
    let sections: &[PaletteSection] = match mode {
        PaletteMode::All => &[
            PaletteSection::Recent,
            PaletteSection::Projects,
            PaletteSection::Commands,
        ],
        PaletteMode::Files => &[PaletteSection::Recent, PaletteSection::Files],
        PaletteMode::Commands => &[PaletteSection::Commands],
        PaletteMode::CanvasNodes => &[],
    };
    let recent_shown = terms.is_empty()
        && match mode {
            PaletteMode::All | PaletteMode::Files => true,
            PaletteMode::Commands | PaletteMode::CanvasNodes => false,
        };
    let shown_elsewhere = |entry: &PaletteEntry| recent_shown && recent.contains(&entry.command);
    sections
        .iter()
        .filter_map(|section| {
            let mut indices = match section {
                PaletteSection::Recent if !recent_shown => Vec::new(),
                PaletteSection::Recent => recent
                    .iter()
                    .filter_map(|command| {
                        entries.iter().position(|entry| {
                            &entry.command == command
                                && (mode != PaletteMode::Files
                                    || entry.section == PaletteSection::Files)
                        })
                    })
                    .collect::<Vec<_>>(),
                PaletteSection::Files => {
                    let mut ranked = entries
                        .iter()
                        .enumerate()
                        .filter(|(_, entry)| {
                            entry.section == PaletteSection::Files && !shown_elsewhere(entry)
                        })
                        .filter_map(|(index, entry)| {
                            file_match_rank(&entry.search_text, &terms).map(|rank| (rank, index))
                        })
                        .collect::<Vec<_>>();
                    if ranked.len() > SECTION_LIMIT {
                        ranked.select_nth_unstable(SECTION_LIMIT);
                        ranked.truncate(SECTION_LIMIT);
                    }
                    ranked.sort_unstable();
                    ranked.into_iter().map(|(_, index)| index).collect()
                }
                PaletteSection::Projects | PaletteSection::Commands => {
                    let mut indices = entries
                        .iter()
                        .enumerate()
                        .filter(|(_, entry)| {
                            entry.section == *section
                                && !shown_elsewhere(entry)
                                && terms.iter().all(|term| entry.search_text.contains(term))
                        })
                        .map(|(index, _)| index)
                        .collect::<Vec<_>>();
                    if let Some(first_term) = terms.first() {
                        indices.sort_by_key(|index| {
                            !entries
                                .get(*index)
                                .is_some_and(|entry| entry.search_text.starts_with(first_term))
                        });
                    }
                    indices
                }
            };
            indices.truncate(SECTION_LIMIT);
            (!indices.is_empty()).then_some((*section, indices))
        })
        .collect()
}

impl Render for CommandPalette {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.visible {
            return div().into_any_element();
        }
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let muted = theme.colors.text.muted;
        let footer_width = theme.style.border.width;
        let footer_border = theme.colors.border.subtle;
        let footer_background = theme.colors.surface.sunken;
        let query = self.command.read(cx).query(cx);
        let mode = parse_query(&query).0;
        let project = self.app_state.read(cx).project();
        let files = project
            .filter(|_| mode == PaletteMode::Files)
            .and_then(|project| self.file_cache.get(project.directory()))
            .map(|cached| &cached.files);
        let truncated_file_count = files
            .filter(|files| files.truncated)
            .map(|files| files.entries.len());
        let entries = match mode {
            PaletteMode::Files => files.map_or(&[][..], |files| files.entries.as_slice()),
            PaletteMode::All | PaletteMode::Commands | PaletteMode::CanvasNodes => &self.entries,
        };
        let empty_message = match mode {
            PaletteMode::Files if project.is_none() => t!("command.files.no_project"),
            PaletteMode::Files if self.file_scan.is_some() => t!("command.files.loading"),
            PaletteMode::All
            | PaletteMode::Files
            | PaletteMode::CanvasNodes
            | PaletteMode::Commands => t!("command.empty"),
        }
        .into_owned();
        let command_sections;
        let sections = if mode == PaletteMode::Files {
            self.file_results
                .as_ref()
                .filter(|results| {
                    project.map(ProjectSummary::directory) == Some(results.project.as_path())
                        && results.query == query
                })
                .map_or(&[][..], |results| results.sections.as_slice())
        } else {
            command_sections = visible_sections(entries, &self.recent, &query);
            &command_sections
        };
        let (groups, shown_sections): (Vec<_>, Vec<_>) = sections
            .iter()
            .map(|(section, indices)| {
                let (items, commands): (Vec<_>, Vec<_>) = indices
                    .iter()
                    .filter_map(|index| entries.get(*index))
                    .map(|entry| (entry.command_item(), entry.command.clone()))
                    .unzip();
                (
                    CommandGroup::new().label(section.heading()).items(items),
                    commands,
                )
            })
            .unzip();
        let palette = cx.weak_entity();
        let command = Command::new(&self.command)
            .large()
            .filterable(false)
            .bordered(false)
            .max_h(px(380.0))
            .bg(theme.colors.surface.raised)
            .text_color(theme.colors.text.primary)
            .placeholder(t!("command.placeholder").into_owned())
            .on_query({
                let palette = palette.clone();
                move |_, _, cx| {
                    if let Some(palette) = palette.upgrade() {
                        palette.update(cx, |palette, cx| palette.update_file_query(cx));
                    }
                }
            })
            .on_confirm({
                let palette = palette.clone();
                move |index, _, cx| {
                    if let Some(palette) = palette.upgrade() {
                        palette.update(cx, |palette, cx| {
                            palette.confirm(index, &query, &shown_sections, cx);
                        });
                    }
                }
            })
            .on_cancel(move |_, cx| {
                if let Some(palette) = palette.upgrade() {
                    palette.update(cx, |palette, cx| palette.close(cx));
                }
            })
            .empty(move |_, _, cx| {
                typography(div().px_3().py_4(), TypographyRole::Control, size, cx)
                    .text_color(muted)
                    .child(empty_message.clone())
            })
            .footer(move |_, _, cx| {
                h_flex()
                    .w_full()
                    .px_3()
                    .py_2()
                    .border_t(footer_width)
                    .border_color(footer_border)
                    .bg(footer_background)
                    .gap_2()
                    .flex_wrap()
                    .justify_between()
                    .child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(muted)
                            .child(t!("command.footer.hints")),
                    )
                    .when_some(truncated_file_count, |footer, count| {
                        footer.child(
                            typography(div(), TypographyRole::Caption, size, cx)
                                .text_color(muted)
                                .child(t!("command.files.truncated", count = count)),
                        )
                    })
            });
        let command = groups.into_iter().fold(command, Command::group);
        v_flex()
            .absolute()
            .top(px(48.0))
            .left(px(24.0))
            .right(px(24.0))
            .max_w(px(520.0))
            .mx_auto()
            .bg(theme.colors.surface.raised)
            .border_1()
            .border_color(theme.colors.border.default)
            .rounded(theme.style.radius.md)
            .shadow(theme.shadow(Elevation::Popover))
            .overflow_hidden()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close(cx)))
            .child(command)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Instant;

    use app::test_support::TestAppHarness;
    use app::{ProjectLocation, WorkspacePath};
    use gpui_kit::assets::IconName;

    use super::{
        FILE_CACHE_TTL, FileCache, PaletteAction, PaletteCommand, PaletteEntry, PaletteMode,
        PaletteSection, ProjectFiles, list_project_files, parse_query, scan_current_project,
        visible_sections,
    };
    use crate::shell::root::Route;
    use crate::workspace::tabs::WorkspaceTabTarget;

    fn entry(section: PaletteSection, label: &str, command: PaletteCommand) -> PaletteEntry {
        PaletteEntry::new(section, label.to_owned(), IconName::Folder, command)
    }

    #[test]
    fn prefixes_select_palette_modes() {
        assert_eq!(parse_query("> new"), (PaletteMode::Commands, " new"));
        assert_eq!(parse_query("@main.rs"), (PaletteMode::Files, "main.rs"));
        assert_eq!(parse_query("#node"), (PaletteMode::CanvasNodes, "node"));
        assert_eq!(parse_query("demo"), (PaletteMode::All, "demo"));
        assert_eq!(parse_query("  >"), (PaletteMode::Commands, ""));
    }

    #[test]
    fn filtering_requires_every_term_and_respects_prefix_modes() {
        let demo = PaletteCommand::Emit(PaletteAction::OpenProject(PathBuf::from("/demo")));
        let entries = vec![
            entry(PaletteSection::Projects, "Demo Film", demo.clone()),
            entry(
                PaletteSection::Commands,
                "Go to Home",
                PaletteCommand::Emit(PaletteAction::Navigate(Route::Home)),
            ),
            entry(
                PaletteSection::Commands,
                "New project…",
                PaletteCommand::CreateProject,
            ),
        ];

        assert_eq!(
            visible_sections(&entries, &[], "film demo"),
            vec![(PaletteSection::Projects, vec![0])]
        );
        assert_eq!(
            visible_sections(&entries, &[], ">proj"),
            vec![(PaletteSection::Commands, vec![2])]
        );
        assert_eq!(
            visible_sections(&entries, &[], "> home"),
            vec![(PaletteSection::Commands, vec![1])]
        );
        assert!(visible_sections(&entries, &[], "@").is_empty());
        assert_eq!(
            visible_sections(&entries, &[demo], ""),
            vec![
                (PaletteSection::Recent, vec![0]),
                (PaletteSection::Commands, vec![1, 2]),
            ]
        );
    }

    fn file(path: &str) -> PaletteEntry {
        PaletteEntry::file(
            &Arc::from(Path::new("/demo")),
            &WorkspacePath::parse(path).expect("valid workspace path"),
        )
    }

    #[test]
    fn file_cache_reuses_a_project_listing_until_it_expires() {
        let now = Instant::now();
        let project = Path::new("project");
        let mut cache = FileCache::default();
        cache.store(
            project.to_path_buf(),
            ProjectFiles {
                entries: vec![file("notes.md")],
                truncated: true,
            },
            now,
        );

        assert!(cache.is_fresh(project, now));
        let cached = &cache.get(project).expect("cached project").files;
        assert_eq!(cached.entries[0].label.as_str(), "notes.md");
        assert!(cached.truncated);
        assert!(!cache.is_fresh(project, now + FILE_CACHE_TTL));
        assert!(!cache.is_fresh(Path::new("another-project"), now));
    }

    #[test]
    fn file_cache_invalidation_keeps_other_projects() {
        let now = Instant::now();
        let changed = Path::new("changed");
        let unchanged = Path::new("unchanged");
        let mut cache = FileCache::default();
        for project in [changed, unchanged] {
            cache.store(
                project.to_path_buf(),
                ProjectFiles {
                    entries: Vec::new(),
                    truncated: false,
                },
                now,
            );
        }

        cache.invalidate(changed);

        assert!(cache.get(changed).is_none());
        assert!(!cache.is_fresh(changed, now));
        assert!(cache.is_fresh(unchanged, now));
    }

    #[test]
    fn file_scan_flags_truncation_only_if_another_entry_exists() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        runtime.block_on(async {
            let harness = TestAppHarness::start().await.expect("test app");
            let handle = harness.handle();
            let project = tempfile::tempdir().expect("test project");
            handle
                .open_project(ProjectLocation::new(project.path().to_path_buf()))
                .await
                .expect("open project");
            for path in ["alpha.txt", "beta.txt"] {
                let path = WorkspacePath::parse(path).expect("valid workspace path");
                handle
                    .write_project_file(&path, "", None)
                    .await
                    .expect("write project file");
            }

            let project = Arc::from(project.path());
            let complete = list_project_files(&project, 2, |directory| {
                let handle = &handle;
                async move { handle.list_project_entries(&directory).await }
            })
            .await
            .expect("full scan");
            assert_eq!(complete.entries.len(), 2);
            assert!(!complete.truncated);

            let partial = list_project_files(&project, 1, |directory| {
                let handle = &handle;
                async move { handle.list_project_entries(&directory).await }
            })
            .await
            .expect("limited scan");
            assert_eq!(partial.entries.len(), 1);
            assert_eq!(partial.entries[0].label.as_str(), "alpha.txt");
            assert!(partial.truncated);
            harness.shutdown().await.expect("shut down test app");
        });
    }

    #[test]
    fn a_project_switch_discards_the_scan_and_rejects_old_rows() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        runtime.block_on(async {
            let harness = TestAppHarness::start().await.expect("test app");
            let handle = harness.handle();
            let first = tempfile::tempdir().expect("first project");
            let second = tempfile::tempdir().expect("second project");
            let notes = WorkspacePath::parse("notes.md").expect("valid workspace path");
            let scenes = WorkspacePath::parse("scenes").expect("valid workspace path");
            handle
                .open_project(ProjectLocation::new(second.path().to_path_buf()))
                .await
                .expect("open second project");
            handle
                .write_project_file(&notes, "second", None)
                .await
                .expect("write second notes");
            let first_project = handle
                .open_project(ProjectLocation::new(first.path().to_path_buf()))
                .await
                .expect("open first project");
            handle
                .write_project_file(&notes, "first", None)
                .await
                .expect("write first notes");
            handle
                .create_project_directory(&scenes)
                .await
                .expect("queue a child directory in the first project's scan");
            let first_directory = Arc::from(first_project.directory());
            let stale_row = PaletteEntry::file(&first_directory, &notes);
            let PaletteCommand::Emit(action) = stale_row.command else {
                panic!("file row should emit an action");
            };
            assert!(action.applies_to_project(Some(&first_project)));
            assert!(!action.applies_to_project(None));

            let scan = list_project_files(&first_directory, 10, |directory| {
                let handle = &handle;
                let second = second.path();
                async move {
                    if !directory.as_str().is_empty() {
                        handle
                            .open_project(ProjectLocation::new(second.to_path_buf()))
                            .await?;
                    }
                    handle.list_project_entries(&directory).await
                }
            });
            assert!(
                scan_current_project(&handle, &first_directory, scan)
                    .await
                    .is_none()
            );
            let (snapshot, _) = handle.subscribe();
            let second_project = snapshot.project().expect("second project remains open");
            assert_eq!(
                second_project.directory(),
                second
                    .path()
                    .canonicalize()
                    .expect("canonical project path")
            );
            assert!(!action.applies_to_project(Some(second_project)));

            let second_directory = Arc::from(second_project.directory());
            let scan = list_project_files(&second_directory, 10, |directory| {
                let handle = &handle;
                async move { handle.list_project_entries(&directory).await }
            });
            let files = scan_current_project(&handle, &second_directory, scan)
                .await
                .expect("current project's scan")
                .expect("read second project");
            assert_eq!(
                files.entries[0].command,
                PaletteCommand::Emit(PaletteAction::OpenFile {
                    project: second_directory,
                    target: WorkspaceTabTarget::Document(notes),
                })
            );
            harness.shutdown().await.expect("shut down test app");
        });
    }

    #[test]
    fn a_deleted_child_directory_keeps_root_and_sibling_files() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        runtime.block_on(async {
            let harness = TestAppHarness::start().await.expect("test app");
            let handle = harness.handle();
            let project = tempfile::tempdir().expect("test project");
            handle
                .open_project(ProjectLocation::new(project.path().to_path_buf()))
                .await
                .expect("open project");
            let deleted = WorkspacePath::parse("deleted").expect("valid workspace path");
            let sibling = WorkspacePath::parse("sibling").expect("valid workspace path");
            for directory in [&deleted, &sibling] {
                handle
                    .create_project_directory(directory)
                    .await
                    .expect("create directory");
            }
            for path in ["notes.md", "sibling/scene.md"] {
                handle
                    .write_project_file(&WorkspacePath::parse(path).expect("valid path"), "", None)
                    .await
                    .expect("write project file");
            }

            let files = list_project_files(&Arc::from(project.path()), 10, |directory| {
                let handle = &handle;
                let deleted = &deleted;
                async move {
                    if &directory == deleted {
                        handle
                            .delete_project_entry(&directory, false)
                            .await
                            .expect("delete queued directory");
                    }
                    handle.list_project_entries(&directory).await
                }
            })
            .await
            .expect("partial scan");

            assert_eq!(
                files
                    .entries
                    .iter()
                    .map(|entry| entry.label.as_str())
                    .collect::<Vec<_>>(),
                ["notes.md", "scene.md"]
            );
            assert!(!files.truncated);
            harness.shutdown().await.expect("shut down test app");
        });
    }

    #[test]
    fn file_entries_open_like_the_file_tree() {
        let canvas = app::WorkspacePath::parse("story/main.json").expect("valid workspace path");
        let document = app::WorkspacePath::parse("notes.md").expect("valid workspace path");
        let image = app::WorkspacePath::parse("assets/cover.png").expect("valid workspace path");

        let project = Arc::from(Path::new("/demo"));
        let entries = [&canvas, &document, &image].map(|path| PaletteEntry::file(&project, path));

        assert_eq!(
            entries
                .iter()
                .map(|entry| (
                    entry.label.to_string(),
                    entry.detail.clone().map(String::from)
                ))
                .collect::<Vec<_>>(),
            vec![
                ("main.json".to_owned(), Some("story".to_owned())),
                ("notes.md".to_owned(), Some(String::new())),
                ("cover.png".to_owned(), Some("assets".to_owned())),
            ]
        );
        assert_eq!(
            entries.map(|entry| entry.command),
            [
                PaletteCommand::Emit(PaletteAction::OpenFile {
                    project: project.clone(),
                    target: WorkspaceTabTarget::Canvas(canvas),
                }),
                PaletteCommand::Emit(PaletteAction::OpenFile {
                    project: project.clone(),
                    target: WorkspaceTabTarget::Document(document),
                }),
                PaletteCommand::Emit(PaletteAction::OpenFile {
                    project,
                    target: WorkspaceTabTarget::Document(image),
                }),
            ]
        );
    }

    #[test]
    fn files_mode_ranks_name_matches_above_path_and_fuzzy_matches() {
        let entries = vec![
            entry(
                PaletteSection::Commands,
                "Go to Home",
                PaletteCommand::Emit(PaletteAction::Navigate(Route::Home)),
            ),
            file("home/intro.md"),
            file("scenes/a_home.json"),
            file("scenes/home.json"),
            file("hero/omelette.png"),
            file("readme.md"),
        ];

        assert_eq!(
            visible_sections(&entries, &[], "@home"),
            vec![(PaletteSection::Files, vec![3, 2, 1, 4])]
        );
        assert_eq!(
            visible_sections(&entries, &[], "@ scenes json home"),
            vec![(PaletteSection::Files, vec![3, 2])]
        );
        assert!(visible_sections(&entries, &[], "@zzz").is_empty());
        assert_eq!(
            visible_sections(&entries, &[], "home"),
            vec![(PaletteSection::Commands, vec![0])]
        );
    }

    #[test]
    fn files_mode_lists_recent_files_first_until_a_query_is_typed() {
        let entries = vec![
            entry(
                PaletteSection::Commands,
                "Go to Home",
                PaletteCommand::Emit(PaletteAction::Navigate(Route::Home)),
            ),
            file("a.md"),
            file("b.json"),
            file("c.png"),
        ];
        let recent = [
            entries[3].command.clone(),
            entries[0].command.clone(),
            entries[1].command.clone(),
        ];

        assert_eq!(
            visible_sections(&entries, &recent, "@"),
            vec![
                (PaletteSection::Recent, vec![3, 1]),
                (PaletteSection::Files, vec![2]),
            ]
        );
        assert_eq!(
            visible_sections(&entries, &recent, "@c"),
            vec![(PaletteSection::Files, vec![3])]
        );
    }

    #[test]
    fn files_mode_without_a_project_has_no_results() {
        let entries = vec![entry(
            PaletteSection::Projects,
            "Demo Film",
            PaletteCommand::Emit(PaletteAction::OpenProject(PathBuf::from("/demo"))),
        )];

        assert!(visible_sections(&entries, &[], "@").is_empty());
        assert!(visible_sections(&entries, &[], "@demo").is_empty());
    }
}
