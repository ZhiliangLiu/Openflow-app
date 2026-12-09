use std::path::PathBuf;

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
    OpenFile(WorkspaceTabTarget),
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

    fn file(path: &app::WorkspacePath) -> Self {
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
            command: PaletteCommand::Emit(PaletteAction::OpenFile(target)),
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

pub struct CommandPalette {
    app_state: Entity<AppState>,
    command: Entity<CommandState>,
    visible: bool,
    entries: Vec<PaletteEntry>,
    files: Vec<app::WorkspacePath>,
    files_loading: bool,
    file_scan: Option<Task<()>>,
    recent: Vec<PaletteCommand>,
    shown_sections: Vec<Vec<usize>>,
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
                AppStateEvent::SnapshotReplaced
                | AppStateEvent::ProjectChanged
                | AppStateEvent::CanvasChanged { .. }
                | AppStateEvent::CanvasSaveStateChanged { .. }
                | AppStateEvent::DocumentChanged
                | AppStateEvent::NodeRunBatchUpdated { .. }
                | AppStateEvent::TasksUpdated
                | AppStateEvent::PendingInteractionsUpdated
                | AppStateEvent::ExternalChange { .. }
                | AppStateEvent::CapabilitiesChanged
                | AppStateEvent::LocalModelsChanged
                | AppStateEvent::SettingsChanged
                | AppStateEvent::UpdateChanged => {}
            },
        );
        let entries = build_entries(app_state.read(cx), &[]);
        Self {
            app_state,
            command,
            visible: false,
            entries,
            files: Vec::new(),
            files_loading: false,
            file_scan: None,
            recent: Vec::new(),
            shown_sections: Vec::new(),
            _subscriptions: vec![subscription],
        }
    }

    pub fn open(&mut self, mode: PaletteMode, window: &mut Window, cx: &mut Context<Self>) {
        self.visible = true;
        self.scan_files(cx);
        self.rebuild_entries(cx);
        self.command.update(cx, |command, cx| {
            command.set_query(mode.prefix(), window, cx);
            command.focus(window, cx);
        });
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.visible = false;
        cx.notify();
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    fn rebuild_entries(&mut self, cx: &mut Context<Self>) {
        self.entries = build_entries(self.app_state.read(cx), &self.files);
        cx.notify();
    }

    fn scan_files(&mut self, cx: &mut Context<Self>) {
        self.files.clear();
        let app_state = self.app_state.read(cx);
        if app_state.project().is_none() {
            self.files_loading = false;
            self.file_scan = None;
            return;
        }
        let handle = app_state.handle().clone();
        self.files_loading = true;
        self.file_scan = Some(cx.spawn(async move |this, cx| {
            let result = list_project_files(&handle).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |palette, cx| {
                    palette.files_loading = false;
                    match result {
                        Ok(files) => palette.files = files,
                        Err(error) => ErrorCenter::report("shell.quick_open", error, cx),
                    }
                    palette.rebuild_entries(cx);
                });
            }
        }));
    }

    fn confirm(&mut self, index: IndexPath, cx: &mut Context<Self>) {
        let Some(command) = self
            .shown_sections
            .get(index.section)
            .and_then(|rows| rows.get(index.row))
            .and_then(|entry_index| self.entries.get(*entry_index))
            .map(|entry| entry.command.clone())
        else {
            return;
        };
        self.recent.retain(|recent| recent != &command);
        self.recent.insert(0, command.clone());
        self.recent.truncate(RECENT_LIMIT);
        self.close(cx);
        match command {
            PaletteCommand::Emit(action) => cx.emit(action),
            PaletteCommand::CreateProject | PaletteCommand::PickProjectDirectory => {}
        }
    }
}

async fn list_project_files(
    handle: &app::AppHandle,
) -> Result<Vec<app::WorkspacePath>, app::AppError> {
    let mut pending = vec![app::WorkspacePath::parse("")?];
    let mut files = Vec::new();
    let mut visited = 0;
    'scan: while let Some(directory) = pending.pop() {
        for entry in handle.list_project_entries(&directory).await? {
            visited += 1;
            if visited > FILE_SCAN_LIMIT {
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
    Ok(files)
}

fn is_agent_directory(path: &str) -> bool {
    path.rsplit('/')
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case(".agent"))
}

fn build_entries(app_state: &AppState, files: &[app::WorkspacePath]) -> Vec<PaletteEntry> {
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
        .chain(files.iter().map(PaletteEntry::file))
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
) -> Vec<(PaletteSection, Vec<usize>)> {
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
                    ranked.sort_by_key(|(rank, _)| *rank);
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
        let empty_message = match parse_query(&query).0 {
            PaletteMode::Files if self.app_state.read(cx).project().is_none() => {
                t!("command.files.no_project")
            }
            PaletteMode::Files if self.files_loading => t!("command.files.loading"),
            PaletteMode::All
            | PaletteMode::Files
            | PaletteMode::CanvasNodes
            | PaletteMode::Commands => t!("command.empty"),
        }
        .into_owned();
        let sections = visible_sections(&self.entries, &self.recent, &query);
        let groups = sections
            .iter()
            .map(|(section, indices)| {
                CommandGroup::new().label(section.heading()).items(
                    indices
                        .iter()
                        .filter_map(|index| self.entries.get(*index))
                        .map(PaletteEntry::command_item),
                )
            })
            .collect::<Vec<_>>();
        self.shown_sections = sections.into_iter().map(|(_, indices)| indices).collect();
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
                        palette.update(cx, |_, cx| cx.notify());
                    }
                }
            })
            .on_confirm({
                let palette = palette.clone();
                move |index, _, cx| {
                    if let Some(palette) = palette.upgrade() {
                        palette.update(cx, |palette, cx| palette.confirm(index, cx));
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
                    .child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(muted)
                            .child(t!("command.footer.hints")),
                    )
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
    use std::path::PathBuf;

    use gpui_kit::assets::IconName;

    use super::{
        PaletteAction, PaletteCommand, PaletteEntry, PaletteMode, PaletteSection, parse_query,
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
        PaletteEntry::file(&app::WorkspacePath::parse(path).expect("valid workspace path"))
    }

    #[test]
    fn file_entries_open_like_the_file_tree() {
        let canvas = app::WorkspacePath::parse("story/main.json").expect("valid workspace path");
        let document = app::WorkspacePath::parse("notes.md").expect("valid workspace path");
        let image = app::WorkspacePath::parse("assets/cover.png").expect("valid workspace path");

        let entries = [&canvas, &document, &image].map(PaletteEntry::file);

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
                PaletteCommand::Emit(PaletteAction::OpenFile(WorkspaceTabTarget::Canvas(canvas))),
                PaletteCommand::Emit(PaletteAction::OpenFile(WorkspaceTabTarget::Document(
                    document
                ))),
                PaletteCommand::Emit(PaletteAction::OpenFile(WorkspaceTabTarget::Document(image))),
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
