use std::collections::HashMap;
use std::future::ready;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use app::{
    AppError, AppEvent, AppEventDelivery, AppHandle, ProjectEntry, ProjectSummary, WorkspacePath,
};
use gpui_kit::assets::IconName;
use gpui_kit::base::motion::Presence;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, Icon, IndexPath, Sizable, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::icons::{Concept, concept};
use crate::design::{Surface, SurfaceVariant, scaled, shortcut_keycap, typography};
use crate::motion::{MotionChannel, MotionDuration, MotionEasing, transition_policy};
use crate::shell::menu_and_window::{
    CycleRegionBackward, CycleRegionForward, NewProject, OpenProject, OpenSettings, QuickOpen,
    ToggleSidebar,
};
use crate::shell::root::{Route, SettingsSection};
use crate::state::{AppState, AppStateEvent, ErrorCenter, UiPreferences};
use crate::workspace::file_tree::{file_icon, is_canvas_path, is_hidden_path};
use crate::workspace::semantic_library::BeginEntityCreation;
use crate::workspace::workspace::{
    OpenInspector, OpenLibrary, ToggleAssembleFilm, ToggleLeftPanel, ToggleRightPanel,
};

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

    fn placeholder_key(self) -> &'static str {
        match self {
            PaletteMode::All => "command.placeholder",
            PaletteMode::Files => "command.placeholder.files",
            PaletteMode::CanvasNodes => "command.placeholder.nodes",
            PaletteMode::Commands => "command.placeholder.commands",
        }
    }

    fn label_key(self) -> Option<&'static str> {
        match self {
            PaletteMode::All => None,
            PaletteMode::Files => Some("command.mode.files"),
            PaletteMode::CanvasNodes => Some("command.mode.nodes"),
            PaletteMode::Commands => Some("command.mode.commands"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaletteAction {
    Navigate(Route),
    OpenProject(PathBuf),
    OpenFile {
        project: Arc<Path>,
        path: WorkspacePath,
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
    OpenSettings,
    ToggleSidebar,
    ToggleLeftPanel,
    ToggleRightPanel,
    OpenLibrary,
    NewEntity,
    OpenInspector,
    ToggleAssembleFilm,
    CycleRegionForward,
    CycleRegionBackward,
    SearchProjectFiles,
}

impl PaletteCommand {
    fn binding_action(&self) -> Option<Box<dyn Action>> {
        match self {
            PaletteCommand::Emit(_) => None,
            PaletteCommand::CreateProject => Some(Box::new(NewProject)),
            PaletteCommand::PickProjectDirectory => Some(Box::new(OpenProject)),
            PaletteCommand::OpenSettings => Some(Box::new(OpenSettings)),
            PaletteCommand::ToggleSidebar => Some(Box::new(ToggleSidebar)),
            PaletteCommand::ToggleLeftPanel => Some(Box::new(ToggleLeftPanel)),
            PaletteCommand::ToggleRightPanel => Some(Box::new(ToggleRightPanel)),
            PaletteCommand::OpenLibrary => Some(Box::new(OpenLibrary)),
            PaletteCommand::NewEntity => Some(Box::new(BeginEntityCreation)),
            PaletteCommand::OpenInspector => Some(Box::new(OpenInspector)),
            PaletteCommand::ToggleAssembleFilm => Some(Box::new(ToggleAssembleFilm)),
            PaletteCommand::CycleRegionForward => Some(Box::new(CycleRegionForward)),
            PaletteCommand::CycleRegionBackward => Some(Box::new(CycleRegionBackward)),
            PaletteCommand::SearchProjectFiles => Some(Box::new(QuickOpen)),
        }
    }

    fn available_in(&self, focus: Option<&FocusHandle>, window: &Window, cx: &App) -> bool {
        let action: &dyn Action = match self {
            Self::ToggleLeftPanel => &ToggleLeftPanel,
            Self::ToggleRightPanel => &ToggleRightPanel,
            Self::OpenLibrary => &OpenLibrary,
            Self::NewEntity => &BeginEntityCreation,
            Self::OpenInspector => &OpenInspector,
            Self::ToggleAssembleFilm => &ToggleAssembleFilm,
            _ => return true,
        };
        focus.is_some_and(|focus| {
            window.is_action_available_in(action, focus, cx)
                && (!matches!(self, Self::ToggleLeftPanel)
                    || window
                        .highest_precedence_binding_for_action_in(action, focus)
                        .is_some())
        })
    }

    fn dispatched_action(&self) -> Option<Box<dyn Action>> {
        match self {
            PaletteCommand::Emit(_)
            | PaletteCommand::ToggleLeftPanel
            | PaletteCommand::ToggleRightPanel
            | PaletteCommand::ToggleAssembleFilm
            | PaletteCommand::CycleRegionForward
            | PaletteCommand::CycleRegionBackward
            | PaletteCommand::SearchProjectFiles => None,
            PaletteCommand::CreateProject => Some(Box::new(NewProject)),
            PaletteCommand::PickProjectDirectory => Some(Box::new(OpenProject)),
            PaletteCommand::OpenSettings => Some(Box::new(OpenSettings)),
            PaletteCommand::ToggleSidebar => Some(Box::new(ToggleSidebar)),
            PaletteCommand::OpenLibrary
            | PaletteCommand::OpenInspector
            | PaletteCommand::NewEntity => None,
        }
    }
}

fn disabled_reason(command: &PaletteCommand, project_open: bool) -> Option<SharedString> {
    match command {
        PaletteCommand::SearchProjectFiles
        | PaletteCommand::OpenLibrary
        | PaletteCommand::NewEntity
        | PaletteCommand::OpenInspector
        | PaletteCommand::ToggleAssembleFilm
            if !project_open =>
        {
            Some(t!("command.disabled.no_project").into_owned().into())
        }
        PaletteCommand::Emit(_)
        | PaletteCommand::CreateProject
        | PaletteCommand::PickProjectDirectory
        | PaletteCommand::OpenSettings
        | PaletteCommand::ToggleSidebar
        | PaletteCommand::ToggleLeftPanel
        | PaletteCommand::ToggleRightPanel
        | PaletteCommand::OpenLibrary
        | PaletteCommand::NewEntity
        | PaletteCommand::OpenInspector
        | PaletteCommand::ToggleAssembleFilm
        | PaletteCommand::CycleRegionForward
        | PaletteCommand::CycleRegionBackward
        | PaletteCommand::SearchProjectFiles => None,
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
    id: SharedString,
    label: SharedString,
    accessibility_label: SharedString,
    detail: Option<SharedString>,
    search_text: String,
    keywords: Vec<SharedString>,
    icon: IconName,
    command: PaletteCommand,
    disabled_reason: Option<SharedString>,
}

fn footer_label(text: SharedString, theme: &AppTheme, cx: &App) -> Div {
    typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
        .text_color(theme.colors.text.muted)
        .child(text)
}

fn search_terms(terms: &str) -> Vec<String> {
    let mut result = Vec::new();
    for term in terms.split_whitespace() {
        let term = term.to_lowercase();
        if !term.is_empty() && !result.contains(&term) {
            result.push(term);
        }
    }
    result
}

fn lowercase_with_offsets(text: &str) -> (String, Vec<Range<usize>>) {
    let mut lowered = String::with_capacity(text.len());
    let mut offsets = Vec::with_capacity(text.len());
    for (offset, character) in text.char_indices() {
        let end = offset + character.len_utf8();
        for lower in character.to_lowercase() {
            lowered.push(lower);
            while offsets.len() < lowered.len() {
                offsets.push(offset..end);
            }
        }
    }
    (lowered, offsets)
}

fn match_ranges(text: &str, terms: &[String]) -> Vec<Range<usize>> {
    if text.is_empty() || terms.is_empty() {
        return Vec::new();
    }
    let (lowered, offsets) = lowercase_with_offsets(text);
    let mut ranges = Vec::new();
    for term in terms {
        let term = term.to_lowercase();
        if term.is_empty() {
            continue;
        }
        let mut search_from = 0;
        while search_from < lowered.len() {
            let Some(found) = lowered[search_from..].find(&term) else {
                break;
            };
            let start = search_from + found;
            let end = start + term.len();
            if let (Some(original_start), Some(original_end)) =
                (offsets.get(start), offsets.get(end.saturating_sub(1)))
            {
                let range = original_start.start..original_end.end;
                if range.start < range.end {
                    ranges.push(range);
                }
            }
            search_from = end.max(start + 1);
        }
    }
    ranges.sort_by_key(|range| (range.start, range.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        if let Some(last) = merged.last_mut()
            && range.start <= last.end
        {
            last.end = last.end.max(range.end);
            continue;
        }
        merged.push(range);
    }
    merged
}

fn highlighted_line(
    text: SharedString,
    ranges: Vec<Range<usize>>,
    role: TypographyRole,
    base_color: Option<Hsla>,
    size: Size,
    cx: &App,
) -> AnyElement {
    if ranges.is_empty() {
        let line = typography(div(), role, size, cx).child(text);
        return match base_color {
            Some(color) => line.text_color(color).into_any_element(),
            None => line.into_any_element(),
        };
    }
    let theme = cx.global::<AppTheme>();
    let metrics = theme.style.typography(role, size);
    let default_style = TextStyle {
        color: theme.colors.text.secondary,
        font_family: metrics.family.into(),
        font_size: scaled(metrics.size, cx).into(),
        line_height: scaled(metrics.line_height, cx).into(),
        font_weight: metrics.weight,
        ..Default::default()
    };
    let highlight_style = HighlightStyle {
        color: Some(theme.colors.text.primary),
        font_weight: Some(FontWeight::MEDIUM),
        ..Default::default()
    };
    StyledText::new(text)
        .with_default_highlights(
            &default_style,
            ranges.into_iter().map(|range| (range, highlight_style)),
        )
        .into_any_element()
}

impl PaletteEntry {
    fn new(
        section: PaletteSection,
        label: String,
        icon: IconName,
        command: PaletteCommand,
    ) -> Self {
        let id = SharedString::from(format!("{:?}", command));
        let label: SharedString = label.into();
        Self {
            section,
            id,
            search_text: label.to_lowercase(),
            accessibility_label: label.clone(),
            label,
            detail: None,
            keywords: Vec::new(),
            icon,
            command,
            disabled_reason: None,
        }
    }

    fn aliases<I, S>(mut self, aliases: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<SharedString>,
    {
        for alias in aliases {
            let alias = alias.into();
            let lowered = alias.to_lowercase();
            if !self.search_text.contains(lowered.as_str()) {
                self.search_text.push(' ');
                self.search_text.push_str(&lowered);
            }
            self.keywords.push(alias);
        }
        self
    }

    fn file(project: &Arc<Path>, path: &WorkspacePath) -> Self {
        let path_text = path.as_str();
        let (directory, name) = path_text.rsplit_once('/').unwrap_or(("", path_text));
        Self {
            section: PaletteSection::Files,
            id: SharedString::from(format!("file:{path_text}")),
            label: name.to_owned().into(),
            accessibility_label: path_text.to_owned().into(),
            detail: (!directory.is_empty()).then(|| SharedString::from(directory.to_owned())),
            search_text: path_text.to_lowercase(),
            keywords: Vec::new(),
            icon: file_icon(path_text, is_canvas_path(path_text)),
            command: PaletteCommand::Emit(PaletteAction::OpenFile {
                project: project.clone(),
                path: path.clone(),
            }),
            disabled_reason: None,
        }
    }

    fn command_item(&self, focus: Option<FocusHandle>, terms: &[String]) -> CommandItem {
        let label = self.label.clone();
        let detail = self.detail.clone();
        let reason = self.disabled_reason.clone();
        let accessibility_label = self.accessibility_label.clone();
        let label_tooltip = accessibility_label.clone();
        let detail_tooltip = accessibility_label.clone();
        let label_id = SharedString::from(format!("palette-label-{}", self.id));
        let detail_id = SharedString::from(format!("palette-detail-{}", self.id));
        let disabled = reason.is_some();
        let label_ranges = if disabled {
            Vec::new()
        } else {
            match_ranges(label.as_str(), terms)
        };
        let detail_ranges = detail.as_ref().map_or_else(Vec::new, |detail| {
            if disabled {
                Vec::new()
            } else {
                match_ranges(detail.as_str(), terms)
            }
        });
        let icon = self.icon;
        let action = self.command.binding_action();
        let item = CommandItem::new()
            .label(accessibility_label)
            .keywords(self.keywords.clone())
            .child(move |window, cx| {
                let theme = cx.global::<AppTheme>();
                let size = theme.style.default_size;
                let muted = theme.colors.text.muted;
                let shortcut = action.as_deref().and_then(|action| {
                    focus
                        .as_ref()
                        .and_then(|focus| Kbd::binding_for_action_in(action, focus, window))
                        .or_else(|| Kbd::global_binding_for_action(action, window))
                });
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap(theme.style.space.control_gap)
                    .items_center()
                    .child(
                        Icon::new(icon)
                            .size_4()
                            .flex_shrink_0()
                            .when(disabled, |icon| icon.text_color(muted)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(theme.style.space.field_detail_gap)
                            .child(
                                div()
                                    .id(label_id.clone())
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .tooltip({
                                        let tooltip = label_tooltip.clone();
                                        move |window, cx| {
                                            Tooltip::new(tooltip.clone()).build(window, cx)
                                        }
                                    })
                                    .child(highlighted_line(
                                        label.clone(),
                                        label_ranges.clone(),
                                        TypographyRole::Control,
                                        if disabled { Some(muted) } else { None },
                                        size,
                                        cx,
                                    )),
                            )
                            .when_some(reason.clone(), |column, reason| {
                                column.child(
                                    typography(
                                        div()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis(),
                                        TypographyRole::Caption,
                                        size,
                                        cx,
                                    )
                                    .text_color(muted)
                                    .child(reason),
                                )
                            }),
                    )
                    .when_some(detail.clone(), |row, detail| {
                        let tooltip = detail_tooltip.clone();
                        row.child(
                            div()
                                .id(detail_id.clone())
                                .min_w_0()
                                .max_w_1_2()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis_middle()
                                .tooltip(move |window, cx| {
                                    Tooltip::new(tooltip.clone()).build(window, cx)
                                })
                                .child(highlighted_line(
                                    detail,
                                    detail_ranges.clone(),
                                    TypographyRole::Code,
                                    Some(muted),
                                    size,
                                    cx,
                                )),
                        )
                    })
                    .when_some(shortcut, |row, shortcut| {
                        let keycap = shortcut_keycap(shortcut, cx);
                        row.child(if disabled {
                            keycap.text_color(muted)
                        } else {
                            keycap
                        })
                    })
            });
        let item = item.disabled(disabled);
        match self.command.dispatched_action() {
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
    base_mode: PaletteMode,
    visible: bool,
    entries: Vec<PaletteEntry>,
    file_cache: FileCache,
    file_scan: Option<Task<()>>,
    file_results: Option<FileResults>,
    recent: Vec<PaletteCommand>,
    previous_focus: Option<FocusHandle>,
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
                    this.rebuild_entries(cx);
                }
                AppStateEvent::ProjectChanged => {
                    this.reset_file_scan(cx);
                    this.rebuild_entries(cx);
                }
                AppStateEvent::ExternalChange { .. } => {
                    if let Some(project) = this.app_state.read(cx).project() {
                        this.file_cache.invalidate(project.directory());
                        this.reset_file_scan(cx);
                    }
                }
                AppStateEvent::DocumentChanged
                | AppStateEvent::TasksUpdated
                | AppStateEvent::PendingInteractionsUpdated
                | AppStateEvent::CapabilitiesChanged
                | AppStateEvent::LocalModelsChanged
                | AppStateEvent::SettingsChanged
                | AppStateEvent::RepositoryChanged
                | AppStateEvent::TrashChanged
                | AppStateEvent::PluginsChanged
                | AppStateEvent::PluginSettingsChanged { .. }
                | AppStateEvent::PluginActivityChanged { .. }
                | AppStateEvent::PluginNodeStatusChanged { .. }
                | AppStateEvent::UpdateChanged
                | AppStateEvent::SessionOpenRequested
                | AppStateEvent::OpenGenerationNode => {}
            },
        );
        let entries = build_entries(app_state.read(cx));
        Self {
            app_state,
            command,
            base_mode: PaletteMode::All,
            visible: false,
            entries,
            file_cache: FileCache::default(),
            file_scan: None,
            file_results: None,
            recent: Vec::new(),
            previous_focus: None,
            _subscriptions: vec![subscription],
        }
    }

    pub fn open(&mut self, mode: PaletteMode, window: &mut Window, cx: &mut Context<Self>) {
        if !self.visible {
            self.previous_focus = window.focused(cx);
        }
        self.visible = true;
        self.base_mode = mode;
        self.rebuild_entries(cx);
        self.command.update(cx, |command, cx| {
            command.set_query("", window, cx);
            command.focus(window, cx);
        });
        self.update_file_query(cx);
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.visible = false;
        self.file_scan = None;
        if let Some(previous) = self.previous_focus.take() {
            previous.focus(window, cx);
        }
        cx.notify();
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    fn rebuild_entries(&mut self, cx: &mut Context<Self>) {
        self.entries = build_entries(self.app_state.read(cx));
        cx.notify();
    }

    pub(crate) fn snapshot_files_ready(&self) -> bool {
        self.file_results.is_some()
    }

    fn reset_file_scan(&mut self, cx: &mut Context<Self>) {
        self.file_scan = None;
        self.file_results = None;
        self.update_file_query(cx);
    }

    fn update_file_query(&mut self, cx: &mut Context<Self>) {
        if self.visible {
            let query = self.command.read(cx).query(cx);
            let (mode, _) = query_mode(&query, self.base_mode);
            if mode == PaletteMode::Files {
                self.load_files(cx);
                self.rank_files(query, cx);
            } else {
                self.file_scan = None;
                self.file_results = None;
            }
            cx.notify();
        }
    }

    fn rank_files(&mut self, query: SharedString, cx: &App) {
        let (mode, terms) = query_mode(&query, self.base_mode);
        if mode != PaletteMode::Files {
            return;
        }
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
        let sections = self.file_cache.get(project).map(|cached| {
            visible_sections_for(&cached.files.entries, &self.recent, mode, terms)
        });
        self.file_results = sections.map(|sections| FileResults {
            project: project.to_path_buf(),
            sections,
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
        window: &mut Window,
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
        if !command.available_in(self.previous_focus.as_ref(), window, cx)
            || self
                .entries
                .iter()
                .any(|entry| entry.command == command && entry.disabled_reason.is_some())
        {
            return;
        }
        if let PaletteCommand::Emit(action) = &command
            && !action.applies_to_project(self.app_state.read(cx).project())
        {
            return;
        }
        self.recent.retain(|recent| recent != &command);
        self.recent.insert(0, command.clone());
        self.recent.truncate(RECENT_LIMIT);
        self.file_results = None;
        match command {
            PaletteCommand::SearchProjectFiles => self.open(PaletteMode::Files, window, cx),
            PaletteCommand::Emit(action) => {
                self.close(window, cx);
                cx.emit(action);
            }
            PaletteCommand::ToggleLeftPanel => {
                if let Some(focus) = self.previous_focus.clone() {
                    self.close(window, cx);
                    focus.dispatch_action(&ToggleLeftPanel, window, cx);
                }
            }
            PaletteCommand::ToggleRightPanel => {
                self.close(window, cx);
                window.dispatch_action(Box::new(ToggleRightPanel), cx);
            }
            PaletteCommand::OpenLibrary => {
                self.close(window, cx);
                window.dispatch_action(Box::new(OpenLibrary), cx);
            }
            PaletteCommand::NewEntity => {
                self.close(window, cx);
                window.dispatch_action(Box::new(OpenLibrary), cx);
                window.dispatch_action(Box::new(BeginEntityCreation), cx);
            }
            PaletteCommand::OpenInspector => {
                self.close(window, cx);
                window.dispatch_action(Box::new(OpenInspector), cx);
            }
            PaletteCommand::ToggleAssembleFilm => {
                self.close(window, cx);
                window.dispatch_action(Box::new(ToggleAssembleFilm), cx);
            }
            PaletteCommand::CycleRegionForward => {
                self.close(window, cx);
                window.dispatch_action(Box::new(CycleRegionForward), cx);
            }
            PaletteCommand::CycleRegionBackward => {
                self.close(window, cx);
                window.dispatch_action(Box::new(CycleRegionBackward), cx);
            }
            PaletteCommand::CreateProject
            | PaletteCommand::PickProjectDirectory
            | PaletteCommand::OpenSettings
            | PaletteCommand::ToggleSidebar => self.close(window, cx),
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
            if is_hidden_path(entry.path().as_str()) {
                continue;
            }
            visited += 1;
            if visited > limit {
                truncated = true;
                break 'scan;
            }
            if entry.is_directory() {
                pending.push(entry.path().clone());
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

fn build_entries(app_state: &AppState) -> Vec<PaletteEntry> {
    let project_open = app_state.project().is_some();
    let mut entries = app_state
        .projects()
        .iter()
        .map(|project| {
            PaletteEntry::new(
                PaletteSection::Projects,
                project.name().to_owned(),
                concept(Concept::Projects),
                PaletteCommand::Emit(PaletteAction::OpenProject(
                    project.directory().to_path_buf(),
                )),
            )
            .aliases(["open", "打开", "project", "项目"])
        })
        .collect::<Vec<_>>();
    entries.extend([
        PaletteEntry::new(
            PaletteSection::Commands,
            t!("command.item.new_project").into_owned(),
            concept(Concept::Add),
            PaletteCommand::CreateProject,
        )
        .aliases(["new", "create", "新建", "创建", "project", "项目"]),
        PaletteEntry::new(
            PaletteSection::Commands,
            t!("command.item.open_project").into_owned(),
            concept(Concept::FolderOpen),
            PaletteCommand::PickProjectDirectory,
        )
        .aliases(["open", "打开", "folder", "文件夹", "project", "项目"]),
        PaletteEntry::new(
            PaletteSection::Commands,
            t!("command.item.search_files").into_owned(),
            concept(Concept::Search),
            PaletteCommand::SearchProjectFiles,
        )
        .aliases([
            "quick open",
            "files",
            "file",
            "文件",
            "快速打开",
            "项目文件",
        ]),
        PaletteEntry::new(
            PaletteSection::Commands,
            t!("command.item.toggle_sidebar").into_owned(),
            concept(Concept::Sidebar),
            PaletteCommand::ToggleSidebar,
        )
        .aliases([
            "sidebar", "panel", "collapse", "expand", "侧栏", "面板", "收起", "展开",
        ]),
        PaletteEntry::new(
            PaletteSection::Commands,
            t!("command.item.toggle_left_panel").into_owned(),
            concept(Concept::LeftPanel),
            PaletteCommand::ToggleLeftPanel,
        )
        .aliases([
            "left panel",
            "panel",
            "collapse",
            "expand",
            "左侧面板",
            "面板",
            "收起",
            "展开",
        ]),
        PaletteEntry::new(
            PaletteSection::Commands,
            t!("command.item.toggle_right_panel").into_owned(),
            concept(Concept::RightPanel),
            PaletteCommand::ToggleRightPanel,
        )
        .aliases([
            "right panel",
            "panel",
            "collapse",
            "expand",
            "右侧面板",
            "面板",
            "收起",
            "展开",
        ]),
        PaletteEntry::new(
            PaletteSection::Commands,
            t!("workspace.library.open_command").into_owned(),
            concept(Concept::AssetLibrary),
            PaletteCommand::OpenLibrary,
        )
        .aliases(["library", "entities", "inspector", "库", "实体", "对象"]),
        PaletteEntry::new(
            PaletteSection::Commands,
            t!("workspace.library.new_entity_command").into_owned(),
            concept(Concept::Add),
            PaletteCommand::NewEntity,
        )
        .aliases(["new entity", "create", "新建实体", "创建", "实体"]),
        PaletteEntry::new(
            PaletteSection::Commands,
            t!("workspace.inspector.open_command").into_owned(),
            concept(Concept::Inspector),
            PaletteCommand::OpenInspector,
        )
        .aliases(["inspector", "entity", "properties", "检查器", "属性"]),
        PaletteEntry::new(
            PaletteSection::Commands,
            t!("assemble_film.title").into_owned(),
            concept(Concept::Video),
            PaletteCommand::ToggleAssembleFilm,
        )
        .aliases([
            "assemble film",
            "assemble",
            "film",
            "拼接成片",
            "成片",
            "拼接",
        ]),
        PaletteEntry::new(
            PaletteSection::Commands,
            t!("command.item.focus_next_region").into_owned(),
            concept(Concept::Focus),
            PaletteCommand::CycleRegionForward,
        )
        .aliases(["region", "focus", "next", "区域", "聚焦", "下一个"]),
        PaletteEntry::new(
            PaletteSection::Commands,
            t!("command.item.focus_previous_region").into_owned(),
            concept(Concept::Focus),
            PaletteCommand::CycleRegionBackward,
        )
        .aliases(["region", "focus", "previous", "区域", "聚焦", "上一个"]),
        PaletteEntry::new(
            PaletteSection::Commands,
            t!("command.item.open_settings").into_owned(),
            concept(Concept::Settings),
            PaletteCommand::OpenSettings,
        )
        .aliases(["settings", "preferences", "设置", "偏好设置"]),
    ]);
    let routes = [
        (
            Route::Home,
            "shell.sidebar.home",
            Concept::Home,
            &["home", "主页", "首页"][..],
        ),
        (
            Route::Projects,
            "shell.sidebar.projects",
            Concept::Projects,
            &["projects", "项目", "project"][..],
        ),
        (
            Route::Assets,
            "shell.sidebar.assets",
            Concept::AssetLibrary,
            &["assets", "素材", "素材库"][..],
        ),
        (
            Route::Plugins,
            "shell.sidebar.plugins",
            Concept::Plugins,
            &["plugins", "插件"][..],
        ),
        (
            Route::Previz,
            "shell.sidebar.previz",
            Concept::Scene,
            &["previs", "previz", "白模", "预演", "场景"][..],
        ),
    ];
    for (route, page, icon, aliases) in routes {
        entries.push(
            PaletteEntry::new(
                PaletteSection::Commands,
                t!("command.item.go_to", page = t!(page)).into_owned(),
                concept(icon),
                PaletteCommand::Emit(PaletteAction::Navigate(route)),
            )
            .aliases(aliases.iter().copied()),
        );
    }
    for section in SettingsSection::ALL {
        entries.push(
            PaletteEntry::new(
                PaletteSection::Commands,
                t!(
                    "command.item.open_settings_section",
                    section = t!(section.title())
                )
                .into_owned(),
                section.icon(),
                PaletteCommand::Emit(PaletteAction::Navigate(Route::Settings(section))),
            )
            .aliases(settings_aliases(section)),
        );
    }
    for entry in &mut entries {
        entry.disabled_reason = disabled_reason(&entry.command, project_open);
    }
    entries
}

fn settings_aliases(section: SettingsSection) -> Vec<SharedString> {
    [
        t!(section.title(), locale = "en").into_owned(),
        t!(section.title(), locale = "zh-CN").into_owned(),
        "settings".to_owned(),
        "设置".to_owned(),
        "preferences".to_owned(),
        "偏好设置".to_owned(),
    ]
    .into_iter()
    .map(SharedString::from)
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

fn query_mode<'a>(query: &'a str, base_mode: PaletteMode) -> (PaletteMode, &'a str) {
    let query = query.trim_start();
    [
        PaletteMode::Commands,
        PaletteMode::Files,
        PaletteMode::CanvasNodes,
    ]
    .into_iter()
    .find_map(|mode| query.strip_prefix(mode.prefix()).map(|terms| (mode, terms)))
    .unwrap_or((base_mode, query))
}

#[cfg(test)]
fn parse_query(query: &str) -> (PaletteMode, &str) {
    query_mode(query, PaletteMode::All)
}

#[cfg(test)]
fn visible_sections(
    entries: &[PaletteEntry],
    recent: &[PaletteCommand],
    query: &str,
) -> RankedSections {
    let (mode, terms) = parse_query(query);
    visible_sections_for(entries, recent, mode, terms)
}

fn visible_sections_for(
    entries: &[PaletteEntry],
    recent: &[PaletteCommand],
    mode: PaletteMode,
    terms: &str,
) -> RankedSections {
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let present = self.visible;
        let presence = Presence::new("command-palette", present)
            .transition(transition_policy(
                if present {
                    MotionDuration::Instant
                } else {
                    MotionDuration::Fast
                },
                MotionEasing::Exit,
                MotionChannel::Opacity,
                cx,
            ))
            .sample(window, cx);
        if !presence.should_render() {
            return div().into_any_element();
        }
        let opacity = presence.progress.clamp(0., 1.);
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let muted = theme.colors.text.muted;
        let query = self.command.read(cx).query(cx);
        let (mode, terms) = query_mode(&query, self.base_mode);
        let highlight_terms = search_terms(terms);
        let placeholder = t!(mode.placeholder_key()).into_owned();
        let mode_header = mode.label_key().map(|key| {
            let label = format!("{} {}", mode.prefix(), t!(key));
            SharedString::from(label)
        });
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
        let mut command_sections;
        let sections = if mode == PaletteMode::Files {
            self.file_results
                .as_ref()
                .filter(|results| {
                    project.map(ProjectSummary::directory) == Some(results.project.as_path())
                        && results.query == query
                })
                .map_or(&[][..], |results| results.sections.as_slice())
        } else {
            command_sections = visible_sections_for(entries, &self.recent, mode, terms);
            command_sections.retain_mut(|(_, indices)| {
                indices.retain(|index| {
                    entries[*index]
                        .command
                        .available_in(self.previous_focus.as_ref(), window, cx)
                });
                !indices.is_empty()
            });
            &command_sections
        };
        let (groups, shown_sections): (Vec<_>, Vec<_>) = sections
            .iter()
            .map(|(section, indices)| {
                let (items, commands): (Vec<_>, Vec<_>) = indices
                    .iter()
                    .filter_map(|index| entries.get(*index))
                    .map(|entry| {
                        (
                            entry.command_item(self.previous_focus.clone(), &highlight_terms),
                            entry.command.clone(),
                        )
                    })
                    .unzip();
                (
                    CommandGroup::new().label(section.heading()).items(items),
                    commands,
                )
            })
            .unzip();
        let palette = cx.weak_entity();
        let row_height = theme.style.size_metrics(size).list_row_height;
        let result_height =
            (window.viewport_size().height * 0.6).clamp(row_height * 6., row_height * 20.);
        let padding = theme.style.space.panel_padding;
        let command = Command::new(&self.command)
            .with_size(theme.style.default_size)
            .filterable(false)
            .bordered(false)
            .max_h(result_height)
            .bg(theme.colors.surface.raised)
            .text_color(theme.colors.text.primary)
            .placeholder(placeholder)
            .when_some(mode_header, |command, label| {
                command.header(move |_, _, cx| {
                    let theme = cx.global::<AppTheme>();
                    let style = &theme.style;
                    let size = style.default_size;
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap(style.space.control_gap)
                        .px(style.space.panel_padding)
                        .pt(style.space.control_gap)
                        .child(
                            div()
                                .flex_shrink_0()
                                .rounded(style.radius.full)
                                .bg(theme.colors.state.selected)
                                .px(style.space.control_gap)
                                .py(style.space.field_detail_gap)
                                .child(
                                    typography(div(), TypographyRole::Caption, size, cx)
                                        .text_color(theme.colors.accent.text)
                                        .child(label.clone()),
                                ),
                        )
                        .child(
                            typography(
                                div().min_w_0().truncate(),
                                TypographyRole::Caption,
                                size,
                                cx,
                            )
                            .text_color(theme.colors.text.muted)
                            .child(t!("command.mode.hint").into_owned()),
                        )
                        .into_any_element()
                })
            })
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
                move |index, window, cx| {
                    if let Some(palette) = palette.upgrade() {
                        palette.update(cx, |palette, cx| {
                            palette.confirm(index, &query, &shown_sections, window, cx);
                        });
                    }
                }
            })
            .on_cancel(move |window, cx| {
                if let Some(palette) = palette.upgrade() {
                    palette.update(cx, |palette, cx| palette.close(window, cx));
                }
            })
            .empty(move |_, _, cx| {
                typography(div().p(padding), TypographyRole::Control, size, cx)
                    .text_color(muted)
                    .child(empty_message.clone())
            })
            .footer(move |_, _, cx| {
                let theme = cx.global::<AppTheme>();
                let inner_radius =
                    (theme.style.radius.overlay - theme.style.border.width).max(Pixels::ZERO);
                h_flex()
                    .w_full()
                    .items_center()
                    .px(theme.style.space.panel_padding)
                    .py(theme.style.space.control_gap)
                    .border_t(theme.style.border.width)
                    .border_color(theme.colors.border.subtle)
                    .bg(theme.colors.surface.sunken)
                    .rounded_b(inner_radius)
                    .gap(theme.style.space.panel_padding)
                    .flex_wrap()
                    .justify_between()
                    .child(
                        h_flex()
                            .items_center()
                            .gap(theme.style.space.panel_padding)
                            .flex_wrap()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(theme.style.space.control_gap)
                                    .child(shortcut_keycap(Kbd::label("↑↓"), cx))
                                    .child(footer_label(
                                        t!("command.footer.select").into_owned().into(),
                                        theme,
                                        cx,
                                    )),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(theme.style.space.control_gap)
                                    .child(shortcut_keycap(Kbd::label("↵"), cx))
                                    .child(footer_label(
                                        t!("command.footer.open").into_owned().into(),
                                        theme,
                                        cx,
                                    )),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(theme.style.space.control_gap)
                                    .child(shortcut_keycap(Kbd::label("Esc"), cx))
                                    .child(footer_label(
                                        t!("command.footer.close").into_owned().into(),
                                        theme,
                                        cx,
                                    )),
                            ),
                    )
                    .when_some(truncated_file_count, |footer, count| {
                        footer.child(footer_label(
                            t!("command.files.truncated", count = count)
                                .into_owned()
                                .into(),
                            theme,
                            cx,
                        ))
                    })
            });
        let command = groups
            .into_iter()
            .enumerate()
            .fold(command, |command, (index, group)| {
                if index == 0 {
                    command.group(group)
                } else {
                    command.separator().group(group)
                }
            });
        let edge = theme.style.layout.overlay_edge_margin;
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .right_0()
            .occlude()
            .opacity(opacity)
            .bg(theme.scrim_soft())
            .child(
                div()
                    .absolute()
                    .top(relative(0.12))
                    .left(edge)
                    .right(edge)
                    .max_w(theme.style.layout.dialog_lg)
                    .mx_auto()
                    .on_mouse_down_out(cx.listener(|this, _, window, cx| this.close(window, cx)))
                    .child(
                        Surface::new()
                            .variant(SurfaceVariant::Overlay)
                            .padding(Pixels::ZERO)
                            .overflow_hidden()
                            .child(command),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Instant;

    use app::test_support::TestAppHarness;
    use app::{NewSemanticProject, ProjectLocation, WorkspacePath};
    use gpui_kit::assets::IconName;

    use super::{
        FILE_CACHE_TTL, FileCache, PaletteAction, PaletteCommand, PaletteEntry, PaletteMode,
        PaletteSection, ProjectFiles, disabled_reason, list_project_files, match_ranges,
        parse_query, query_mode, scan_current_project, search_terms, visible_sections,
    };
    use crate::shell::root::Route;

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
    fn quick_open_keeps_files_mode_without_injecting_the_at_prefix() {
        assert_eq!(query_mode("", PaletteMode::Files), (PaletteMode::Files, ""));
        assert_eq!(
            query_mode("notes", PaletteMode::Files),
            (PaletteMode::Files, "notes")
        );
        assert_eq!(
            query_mode("> settings", PaletteMode::Files),
            (PaletteMode::Commands, " settings")
        );
        assert_eq!(
            query_mode("", PaletteMode::Commands),
            (PaletteMode::Commands, "")
        );
        assert_eq!(
            PaletteMode::Files.placeholder_key(),
            "command.placeholder.files"
        );
        assert_eq!(
            PaletteMode::Files.label_key(),
            Some("command.mode.files")
        );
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
                .create_semantic_project(NewSemanticProject::new(
                    project.path().to_path_buf(),
                    "Palette Scan",
                ))
                .await
                .expect("create project");
            for path in ["alpha.txt", "beta.txt"] {
                let path = WorkspacePath::parse(path).expect("valid workspace path");
                handle
                    .write_project_file(&path, "", None)
                    .await
                    .expect("write project file");
            }

            let project = Arc::from(project.path());
            let complete = list_project_files(&project, 10_000, |directory| {
                let handle = &handle;
                async move { handle.list_project_entries(&directory).await }
            })
            .await
            .expect("full scan");
            let labels = complete
                .entries
                .iter()
                .map(|entry| entry.label.as_str())
                .collect::<Vec<_>>();
            assert!(labels.contains(&"alpha.txt"));
            assert!(labels.contains(&"beta.txt"));
            assert!(!complete.truncated);

            let partial = list_project_files(&project, 1, |directory| {
                let handle = &handle;
                async move { handle.list_project_entries(&directory).await }
            })
            .await
            .expect("limited scan");
            assert_eq!(partial.entries.len(), 1);
            assert!(partial.truncated);
            harness.shutdown().await.expect("shut down test app");
        });
    }

    #[test]
    fn file_scan_skips_machine_entries() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        runtime.block_on(async {
            let harness = TestAppHarness::start().await.expect("test app");
            let handle = harness.handle();
            let project = tempfile::tempdir().expect("test project");
            handle
                .create_semantic_project(NewSemanticProject::new(
                    project.path().to_path_buf(),
                    "Palette Machine Directories",
                ))
                .await
                .expect("create project");
            let sentinels = [
                ".git/objects/quick-open-git",
                ".openflow/tasks/quick-open-task",
                ".agent/sessions/quick-open-session",
            ];
            for sentinel in sentinels {
                let path = project.path().join(sentinel);
                std::fs::create_dir_all(path.parent().expect("sentinel parent"))
                    .expect("sentinel directory");
                std::fs::write(&path, b"{}").expect("sentinel file");
            }
            let notes = WorkspacePath::parse("notes.md").expect("valid workspace path");
            handle
                .write_project_file(&notes, "notes", None)
                .await
                .expect("write notes");

            let files = list_project_files(&Arc::from(project.path()), 10_000, |directory| {
                let handle = &handle;
                async move { handle.list_project_entries(&directory).await }
            })
            .await
            .expect("full scan");
            let labels = files
                .entries
                .iter()
                .map(|entry| entry.label.as_str())
                .collect::<Vec<_>>();
            assert!(labels.contains(&"notes.md"));
            for sentinel in ["quick-open-git", "quick-open-task", "quick-open-session"] {
                assert!(
                    !labels.contains(&sentinel),
                    "quick open must skip machine entries: {sentinel}"
                );
            }
            assert!(!files.truncated);
            harness.shutdown().await.expect("shut down test app");
        });
    }

    #[test]
    fn file_scan_truncates_only_after_visible_entries_exceed_the_limit() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        runtime.block_on(async {
            let harness = TestAppHarness::start().await.expect("test app");
            let handle = harness.handle();
            let project = tempfile::tempdir().expect("test project");
            handle
                .create_semantic_project(NewSemanticProject::new(
                    project.path().to_path_buf(),
                    "Palette Scan Limit",
                ))
                .await
                .expect("create project");
            let docs = WorkspacePath::parse("docs").expect("valid workspace path");
            for path in ["docs/alpha.md", "docs/beta.md"] {
                handle
                    .write_project_file(
                        &WorkspacePath::parse(path).expect("valid path"),
                        path,
                        None,
                    )
                    .await
                    .expect("write document");
            }
            let project_root = Arc::from(project.path());
            let complete_docs = docs.clone();
            let complete = list_project_files(&project_root, 2, |directory| {
                let handle = &handle;
                let docs = complete_docs.clone();
                async move {
                    let directory = if directory.as_str().is_empty() {
                        docs
                    } else {
                        directory
                    };
                    handle.list_project_entries(&directory).await
                }
            })
            .await
            .expect("complete scan");
            assert_eq!(complete.entries.len(), 2);
            assert!(!complete.truncated);

            let partial_docs = docs.clone();
            let partial = list_project_files(&project_root, 1, |directory| {
                let handle = &handle;
                let docs = partial_docs.clone();
                async move {
                    let directory = if directory.as_str().is_empty() {
                        docs
                    } else {
                        directory
                    };
                    handle.list_project_entries(&directory).await
                }
            })
            .await
            .expect("partial scan");
            assert_eq!(partial.entries.len(), 1);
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
                .create_semantic_project(NewSemanticProject::new(
                    second.path().to_path_buf(),
                    "Second Project",
                ))
                .await
                .expect("create second project");
            handle
                .write_project_file(&notes, "second", None)
                .await
                .expect("write second notes");
            let first_project = handle
                .create_semantic_project(NewSemanticProject::new(
                    first.path().to_path_buf(),
                    "First Project",
                ))
                .await
                .expect("create first project");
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

            let scan = list_project_files(&first_directory, 10_000, |directory| {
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
            let scan_result = scan_current_project(&handle, &first_directory, scan).await;
            assert!(
                scan_result.is_none(),
                "a project switch must discard the scan: {:?}",
                scan_result.map(|result| result.map(|files| files.entries.len()))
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
            let scan = list_project_files(&second_directory, 10_000, |directory| {
                let handle = &handle;
                async move { handle.list_project_entries(&directory).await }
            });
            let files = scan_current_project(&handle, &second_directory, scan)
                .await
                .expect("current project's scan")
                .expect("read second project");
            let notes_entry = files
                .entries
                .iter()
                .find(|entry| {
                    matches!(
                        &entry.command,
                        PaletteCommand::Emit(PaletteAction::OpenFile {
                            path,
                            ..
                        }) if path == &notes
                    )
                })
                .expect("notes entry in the second project's scan");
            assert_eq!(
                notes_entry.command,
                PaletteCommand::Emit(PaletteAction::OpenFile {
                    project: second_directory,
                    path: notes,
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
                .create_semantic_project(NewSemanticProject::new(
                    project.path().to_path_buf(),
                    "Deleted Child",
                ))
                .await
                .expect("create project");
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

            let files = list_project_files(&Arc::from(project.path()), 10_000, |directory| {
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

            let labels = files
                .entries
                .iter()
                .map(|entry| entry.label.as_str())
                .collect::<Vec<_>>();
            assert!(labels.contains(&"notes.md"));
            assert!(labels.contains(&"scene.md"));
            assert!(!files.truncated);
            harness.shutdown().await.expect("shut down test app");
        });
    }

    #[test]
    fn file_entries_open_like_the_file_tree() {
        let canvas = app::WorkspacePath::parse("canvases/main/canvas.json").expect("valid workspace path");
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
                ("canvas.json".to_owned(), Some("canvases/main".to_owned())),
                ("notes.md".to_owned(), None),
                ("cover.png".to_owned(), Some("assets".to_owned())),
            ]
        );
        assert_eq!(
            entries.map(|entry| entry.command),
            [
                PaletteCommand::Emit(PaletteAction::OpenFile {
                    project: project.clone(),
                    path: canvas,
                }),
                PaletteCommand::Emit(PaletteAction::OpenFile {
                    project: project.clone(),
                    path: document,
                }),
                PaletteCommand::Emit(PaletteAction::OpenFile {
                    project,
                    path: image,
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

    #[test]
    fn aliases_match_the_active_and_the_other_locale() {
        let entries = vec![
            entry(
                PaletteSection::Commands,
                "Toggle sidebar",
                PaletteCommand::ToggleSidebar,
            )
            .aliases(["sidebar", "侧栏"]),
            entry(
                PaletteSection::Commands,
                "Open appearance settings",
                PaletteCommand::Emit(PaletteAction::Navigate(Route::Settings(
                    crate::shell::root::SettingsSection::Appearance,
                ))),
            )
            .aliases(["外观", "appearance"]),
        ];

        assert_eq!(
            visible_sections(&entries, &[], "侧栏"),
            vec![(PaletteSection::Commands, vec![0])]
        );
        assert_eq!(
            visible_sections(&entries, &[], "外观"),
            vec![(PaletteSection::Commands, vec![1])]
        );
        assert_eq!(
            visible_sections(&entries, &[], "appearance"),
            vec![(PaletteSection::Commands, vec![1])]
        );
    }

    #[test]
    fn searching_project_files_is_disabled_until_a_project_is_open() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        assert_eq!(
            disabled_reason(&PaletteCommand::SearchProjectFiles, false)
                .map(|reason| reason.to_string()),
            Some(rust_i18n::t!("command.disabled.no_project").into_owned())
        );
        assert_eq!(
            disabled_reason(&PaletteCommand::SearchProjectFiles, true),
            None
        );
        assert_eq!(disabled_reason(&PaletteCommand::ToggleSidebar, false), None);
    }

    #[test]
    fn match_ranges_highlight_terms_without_splitting_cjk_or_unicode_characters() {
        assert_eq!(
            match_ranges("Home/home.md", &search_terms("HOME")),
            vec![0..4, 5..9]
        );
        assert_eq!(
            match_ranges("新建项目", &search_terms("项目")),
            vec![6..12]
        );
        assert_eq!(
            match_ranges("İstanbul", &search_terms("stan")),
            vec![2..6]
        );
        assert_eq!(match_ranges("İstanbul", &search_terms("i")), vec![0..2]);
        assert_eq!(match_ranges("İstanbul", &search_terms("İ")), vec![0..2]);
        assert_eq!(
            match_ranges("abcdef", &search_terms("abc bcd")),
            vec![0..4]
        );
        assert_eq!(match_ranges("Home", &search_terms("")), Vec::new());
    }

    #[test]
    fn file_entries_keep_the_full_path_for_accessible_identity() {
        let entry = file("canvases/main/canvas.json");

        assert_eq!(entry.label.as_str(), "canvas.json");
        assert_eq!(
            entry.detail.clone().map(String::from),
            Some("canvases/main".to_owned())
        );
        assert_eq!(
            entry.accessibility_label.as_str(),
            "canvases/main/canvas.json"
        );
        assert_eq!(entry.id.as_str(), "file:canvases/main/canvas.json");
    }
}
