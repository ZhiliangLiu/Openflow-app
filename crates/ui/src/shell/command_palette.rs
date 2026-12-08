use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::*;
use rust_i18n::t;

use crate::shell::root::{Navigate, Route, SettingsSection};
use crate::state::{AppState, UiPreferences};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteMode {
    All,
    Files,
    CanvasNodes,
    Commands,
}

#[derive(Clone, Debug)]
struct PaletteItem {
    id: String,
    label: String,
    group: String,
    route: Route,
}

pub struct CommandPalette {
    app_state: Entity<AppState>,
    input: Entity<InputState>,
    mode: PaletteMode,
    visible: bool,
    items: Vec<PaletteItem>,
    _subscriptions: Vec<Subscription>,
}

impl CommandPalette {
    pub fn new(
        app_state: Entity<AppState>,
        _prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("command.placeholder").into_owned())
        });
        let mut palette = Self {
            app_state: app_state.clone(),
            input,
            mode: PaletteMode::All,
            visible: false,
            items: Vec::new(),
            _subscriptions: Vec::new(),
        };
        let subscription = cx.subscribe(&palette.input, |_this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        palette._subscriptions.push(subscription);
        let subscription = cx.subscribe(
            &app_state,
            |this, _, _: &crate::state::AppStateEvent, cx| {
                if this.visible {
                    this.refresh(cx);
                }
            },
        );
        palette._subscriptions.push(subscription);
        palette.refresh(cx);
        palette
    }

    pub fn open(&mut self, mode: PaletteMode, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = mode;
        self.visible = true;
        self.refresh(cx);
        self.input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        let focus = self.input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.visible = false;
        cx.notify();
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let mut items = vec![
            PaletteItem {
                id: "cmd-new-project".to_owned(),
                label: t!("projects.action.new").into_owned(),
                group: t!("command.group.commands").into_owned(),
                route: Route::Projects,
            },
            PaletteItem {
                id: "cmd-projects".to_owned(),
                label: t!("shell.sidebar.projects").into_owned(),
                group: t!("command.group.commands").into_owned(),
                route: Route::Projects,
            },
            PaletteItem {
                id: "cmd-assets".to_owned(),
                label: t!("shell.sidebar.assets").into_owned(),
                group: t!("command.group.commands").into_owned(),
                route: Route::Assets,
            },
            PaletteItem {
                id: "cmd-settings".to_owned(),
                label: t!("settings.title").into_owned(),
                group: t!("command.group.commands").into_owned(),
                route: Route::Settings(SettingsSection::General),
            },
        ];
        for project in self.app_state.read(cx).projects() {
            items.push(PaletteItem {
                id: format!("project-{}", project.directory().display()),
                label: project.name().to_owned(),
                group: t!("command.group.projects").into_owned(),
                route: Route::Workspace,
            });
        }
        self.items = items;
    }

    fn filtered(&self, cx: &Context<Self>) -> Vec<PaletteItem> {
        let query = self.input.read(cx).value().to_ascii_lowercase();
        self.items
            .iter()
            .filter(|item| {
                (self.mode == PaletteMode::All || self.mode == PaletteMode::Commands)
                    && (query.is_empty() || item.label.to_ascii_lowercase().contains(&query))
            })
            .take(100)
            .cloned()
            .collect()
    }
}

impl gpui_kit::EventEmitter<Navigate> for CommandPalette {}

impl Render for CommandPalette {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.visible {
            return div().into_any_element();
        }
        let items = self.filtered(cx);
        v_flex()
            .absolute()
            .top(px(48.0))
            .left(px(24.0))
            .right(px(24.0))
            .max_w(px(640.0))
            .mx_auto()
            .bg(cx.theme().popover)
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius_lg)
            .p_3()
            .gap_2()
            .child(Input::new(&self.input))
            .child(v_flex().gap_1().children(items.into_iter().map(|item| {
                let route = item.route;
                v_flex()
                    .gap_1()
                    .child(
                        Label::new(item.group)
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .child(
                        Button::new(item.id)
                            .ghost()
                            .w_full()
                            .label(item.label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.visible = false;
                                cx.emit(Navigate(route));
                                cx.notify();
                            })),
                    )
            })))
            .child(
                Button::new("palette-close")
                    .ghost()
                    .label(t!("shell.action.close"))
                    .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
            )
            .into_any_element()
    }
}
