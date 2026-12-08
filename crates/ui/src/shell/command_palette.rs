use gpui_kit::*;

use crate::state::{AppState, UiPreferences};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteInitialMode {
    All,
    Files,
    CanvasNodes,
    Commands,
}

pub struct CommandPaletteModal;

pub fn open_command_palette(
    mode: PaletteInitialMode,
    _app_state: Entity<AppState>,
    _prefs: Entity<UiPreferences>,
    _window: &mut Window,
    _cx: &mut App,
) {
    logging::debug!(mode = ?mode, "command palette opened");
}
