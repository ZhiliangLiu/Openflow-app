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
use crate::state::{AppState, AppStateEvent, UiPreferences};

const RECENT_LIMIT: usize = 5;
const SECTION_LIMIT: usize = 100;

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
    Commands,
}

impl PaletteSection {
    fn heading(self) -> SharedString {
        let heading = match self {
            PaletteSection::Recent => t!("command.group.recent"),
            PaletteSection::Projects => t!("command.group.projects"),
            PaletteSection::Commands => t!("command.group.commands"),
        };
        heading.into_owned().into()
    }
}

struct PaletteEntry {
    section: PaletteSection,
    label: SharedString,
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
            icon,
            command,
        }
    }

    fn command_item(&self) -> CommandItem {
        let label = self.label.clone();
        let icon = self.icon;
        let kind = self.section.heading();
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
                    typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(theme.colors.text.muted)
                        .flex_shrink_0()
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
        let entries = build_entries(app_state.read(cx));
        Self {
            app_state,
            command,
            visible: false,
            entries,
            recent: Vec::new(),
            shown_sections: Vec::new(),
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
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.visible = false;
        cx.notify();
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    fn rebuild_entries(&mut self, cx: &mut Context<Self>) {
        self.entries = build_entries(self.app_state.read(cx));
        cx.notify();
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
        PaletteMode::Commands => &[PaletteSection::Commands],
        PaletteMode::Files | PaletteMode::CanvasNodes => &[],
    };
    let recent_shown = mode == PaletteMode::All && terms.is_empty();
    sections
        .iter()
        .filter_map(|section| {
            let mut indices = match section {
                PaletteSection::Recent => recent
                    .iter()
                    .filter_map(|command| {
                        entries.iter().position(|entry| &entry.command == command)
                    })
                    .collect::<Vec<_>>(),
                PaletteSection::Projects | PaletteSection::Commands => entries
                    .iter()
                    .enumerate()
                    .filter(|(_, entry)| {
                        entry.section == *section
                            && !(recent_shown && recent.contains(&entry.command))
                            && terms.iter().all(|term| entry.search_text.contains(term))
                    })
                    .map(|(index, _)| index)
                    .collect::<Vec<_>>(),
            };
            if let Some(first_term) = terms.first() {
                indices.sort_by_key(|index| {
                    !entries
                        .get(*index)
                        .is_some_and(|entry| entry.search_text.starts_with(first_term))
                });
            }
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
                    .child(t!("command.empty"))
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
        assert!(visible_sections(&entries, &[], "@demo").is_empty());
        assert_eq!(
            visible_sections(&entries, &[demo], ""),
            vec![
                (PaletteSection::Recent, vec![0]),
                (PaletteSection::Commands, vec![1, 2]),
            ]
        );
    }
}
