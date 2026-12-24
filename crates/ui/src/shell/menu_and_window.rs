use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};

use gpui_kit::component::WindowExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use gpui_kit::*;
use rust_i18n::t;

use crate::design::dialog::AppDialogWindowExt;
use crate::design::{AppDialog, DialogActions, DialogVariant, action_button};
use crate::state::{AppState, ErrorCenter, WindowGeometryState};
use crate::workspace::workspace::{OpenInspector, OpenLibrary, ToggleLeftPanel, ToggleRightPanel};

actions!(
    openflow_shell,
    [
        NewProject,
        OpenProject,
        OpenSettings,
        OpenCommandPalette,
        QuickOpen,
        OpenGithub,
        ToggleSidebar,
        CycleRegionForward,
        CycleRegionBackward,
        MinimizeWindow,
        ZoomWindow,
        QuitApplication
    ]
);

static PROTOCOL_URLS: OnceLock<Mutex<Vec<String>>> = OnceLock::new();

fn protocol_queue() -> &'static Mutex<Vec<String>> {
    PROTOCOL_URLS.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn sync_keymap_and_menus(cx: &mut App) {
    let mut bindings: Vec<(&'static str, Option<&'static str>, Box<dyn Action>)> = vec![
        ("secondary-k", None, Box::new(OpenCommandPalette)),
        ("secondary-p", None, Box::new(QuickOpen)),
        ("secondary-,", None, Box::new(OpenSettings)),
        ("secondary-n", None, Box::new(NewProject)),
        ("secondary-o", None, Box::new(OpenProject)),
        ("secondary-q", None, Box::new(QuitApplication)),
        ("secondary-\\", None, Box::new(ToggleSidebar)),
        ("f6", None, Box::new(CycleRegionForward)),
        ("shift-f6", None, Box::new(CycleRegionBackward)),
        ("cmd-m", None, Box::new(MinimizeWindow)),
    ];
    bindings.extend(crate::workspace::workspace::workspace_key_bindings());
    let bindings = bindings
        .into_iter()
        .filter_map(|(keystrokes, context, action)| {
            let context = match context {
                Some(source) => match KeyBindingContextPredicate::parse(source) {
                    Ok(predicate) => Some(Rc::new(predicate)),
                    Err(error) => {
                        logging::warn!(source, reason = ?error, "key binding context rejected");
                        return None;
                    }
                },
                None => None,
            };
            match KeyBinding::load(keystrokes, action, context, false, None, cx) {
                Ok(binding) => Some(binding),
                Err(error) => {
                    logging::warn!(keystrokes, reason = ?error, "key binding rejected");
                    None
                }
            }
        })
        .collect::<Vec<_>>();
    cx.bind_keys(bindings);
    cx.set_menus([
        Menu::new("Openflow").items([
            MenuItem::action(t!("menu.settings").into_owned(), OpenSettings),
            MenuItem::separator(),
            MenuItem::action(t!("menu.quit").into_owned(), QuitApplication),
        ]),
        Menu::new(t!("menu.file").into_owned()).items([
            MenuItem::action(t!("menu.new_project").into_owned(), NewProject),
            MenuItem::action(t!("menu.open_project").into_owned(), OpenProject),
            MenuItem::separator(),
            MenuItem::action(t!("menu.quick_open").into_owned(), QuickOpen),
        ]),
        Menu::new(t!("menu.edit").into_owned()).items([
            MenuItem::action(t!("menu.undo").into_owned(), Undo),
            MenuItem::action(t!("menu.redo").into_owned(), Redo),
            MenuItem::separator(),
            MenuItem::os_action(t!("menu.cut").into_owned(), Cut, OsAction::Cut),
            MenuItem::os_action(t!("menu.copy").into_owned(), Copy, OsAction::Copy),
            MenuItem::os_action(t!("menu.paste").into_owned(), Paste, OsAction::Paste),
            MenuItem::os_action(
                t!("menu.select_all").into_owned(),
                SelectAll,
                OsAction::SelectAll,
            ),
        ]),
        Menu::new(t!("menu.view").into_owned()).items([
            MenuItem::action(t!("menu.command_palette").into_owned(), OpenCommandPalette),
            MenuItem::separator(),
            MenuItem::action(t!("menu.toggle_sidebar").into_owned(), ToggleSidebar),
            MenuItem::action(t!("menu.toggle_left_panel").into_owned(), ToggleLeftPanel),
            MenuItem::action(t!("menu.toggle_right_panel").into_owned(), ToggleRightPanel),
            MenuItem::separator(),
            MenuItem::action(
                t!("workspace.library.open_command").into_owned(),
                OpenLibrary,
            ),
            MenuItem::action(
                t!("workspace.inspector.open_command").into_owned(),
                OpenInspector,
            ),
            MenuItem::separator(),
            MenuItem::action(t!("menu.next_region").into_owned(), CycleRegionForward),
            MenuItem::action(t!("menu.previous_region").into_owned(), CycleRegionBackward),
        ]),
        Menu::new(t!("menu.window").into_owned()).items([
            MenuItem::action(t!("menu.minimize").into_owned(), MinimizeWindow),
            MenuItem::action(t!("menu.zoom").into_owned(), ZoomWindow),
        ]),
        Menu::new(t!("menu.help").into_owned())
            .items([MenuItem::action(t!("menu.github").into_owned(), OpenGithub)]),
    ]);
    logging::debug!("keymap and menus synchronized");
}

pub fn clamp_window_bounds(
    saved: WindowGeometryState,
    displays: &[Bounds<Pixels>],
) -> Bounds<Pixels> {
    let raw_width = if saved.width.is_finite() {
        saved.width
    } else {
        1280.0
    };
    let raw_height = if saved.height.is_finite() {
        saved.height
    } else {
        800.0
    };
    let raw_x = saved.x.filter(|value| value.is_finite()).unwrap_or(0.0);
    let raw_y = saved.y.filter(|value| value.is_finite()).unwrap_or(0.0);
    let width = px(raw_width.max(960.0));
    let height = px(raw_height.max(700.0));
    let origin = point(px(raw_x), px(raw_y));
    let candidate = Bounds::new(origin, size(width, height));
    if displays.is_empty() {
        return candidate;
    }
    if displays
        .iter()
        .any(|display| display.intersects(&candidate))
    {
        return candidate;
    }
    let display = displays
        .first()
        .copied()
        .unwrap_or_else(|| Bounds::new(point(px(0.0), px(0.0)), size(px(1280.0), px(800.0))));
    let x = display.origin.x + (display.size.width - width) / 2.0;
    let y = display.origin.y + (display.size.height - height) / 2.0;
    Bounds::new(point(x, y), size(width, height))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CloseChoice {
    Save,
    Discard,
}

pub fn install_close_guard(window: &mut Window, app_state: WeakEntity<AppState>, cx: &mut App) {
    let confirmed = Rc::new(Cell::new(false));
    window.on_window_should_close(cx, move |window, cx| {
        if confirmed.get() {
            return true;
        }
        let Some(state) = app_state.upgrade() else {
            return true;
        };
        let handle = state.read(cx).handle().clone();
        let snapshot = handle.subscribe().0;
        let needs_confirmation = snapshot.documents().iter().any(|document| {
            document.save_error().is_some() || document.external_change().is_some()
        });
        if !needs_confirmation {
            return true;
        }
        logging::info!(
            reason = "document_conflict",
            "window close needs confirmation"
        );
        let confirmed = confirmed.clone();
        let dialog_id = "window-close";
        window.open_app_dialog(cx, move |_window, cx| {
            let cancel_confirmed = confirmed.clone();
            let discard_handle = handle.clone();
            let discard_confirmed = confirmed.clone();
            let discard = action_button("close-discard", true, cx)
                .outline()
                .danger()
                .label(t!("window.close.dont_save").into_owned())
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    close_project_then_window(
                        discard_handle.clone(),
                        CloseChoice::Discard,
                        discard_confirmed.clone(),
                        window,
                        cx,
                    );
                });
            let save_handle = handle.clone();
            let save_confirmed = confirmed.clone();
            AppDialog::new(dialog_id)
                .variant(DialogVariant::Confirm)
                .title(t!("window.close.unsaved_title").into_owned())
                .subtitle(t!("window.close.unsaved_body").into_owned())
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel").into_owned())
                        .leading(discard)
                        .primary(t!("window.close.save").into_owned()),
                )
                .on_cancel(move |_, _, _| {
                    cancel_confirmed.set(false);
                })
                .on_confirm(move |_, window, cx| {
                    close_project_then_window(
                        save_handle.clone(),
                        CloseChoice::Save,
                        save_confirmed.clone(),
                        window,
                        cx,
                    );
                    true
                })
        });
        false
    });
}

fn close_project_then_window(
    handle: app::AppHandle,
    choice: CloseChoice,
    confirmed: Rc<Cell<bool>>,
    window: &mut Window,
    cx: &mut App,
) {
    let window_handle = window.window_handle();
    cx.spawn(async move |cx| {
        let result = match choice {
            CloseChoice::Save => handle.close_project().await,
            CloseChoice::Discard => handle.close_project_discarding_unsaved().await,
        };
        match result {
            Ok(()) => {
                confirmed.set(true);
                if let Err(error) = window_handle.update(cx, |_, window, _| window.remove_window())
                {
                    logging::warn!(reason = ?error, "window already closed");
                }
            }
            Err(error) => cx.update(|cx| ErrorCenter::report("window.close", error, cx)),
        }
    })
    .detach();
}

pub fn enqueue_protocol_urls(urls: Vec<String>) {
    if urls.is_empty() {
        return;
    }
    if let Ok(mut queue) = protocol_queue().lock() {
        let count = urls.len();
        queue.extend(urls);
        if queue.len() > 20 {
            let excess = queue.len() - 20;
            queue.drain(0..excess);
        }
        logging::debug!(count, "protocol urls queued");
    }
}

pub fn drain_protocol_urls() -> Vec<String> {
    protocol_queue()
        .lock()
        .map(|mut queue| std::mem::take(&mut *queue))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::clamp_window_bounds;
    use crate::state::WindowGeometryState;
    use gpui_kit::{Bounds, point, px, size};

    #[test]
    fn offscreen_bounds_are_centered() {
        let saved = WindowGeometryState {
            x: Some(9000.0),
            y: Some(9000.0),
            width: 1000.0,
            height: 700.0,
            fullscreen: false,
        };
        let display = Bounds::new(point(px(0.0), px(0.0)), size(px(1440.0), px(900.0)));
        let bounds = clamp_window_bounds(saved, &[display]);
        assert_eq!(bounds.size.width, px(1000.0));
        assert!(bounds.origin.x < px(1440.0));
    }

    #[test]
    fn saved_bounds_never_go_below_the_minimum_window_size() {
        let saved = WindowGeometryState {
            x: Some(0.0),
            y: Some(0.0),
            width: 640.0,
            height: 480.0,
            fullscreen: false,
        };
        let display = Bounds::new(point(px(0.0), px(0.0)), size(px(1440.0), px(900.0)));
        let bounds = clamp_window_bounds(saved, &[display]);
        assert_eq!(bounds.size.width, px(960.0));
        assert_eq!(bounds.size.height, px(700.0));
    }
}
