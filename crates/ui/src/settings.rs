pub mod connectors;
pub mod logs;
pub mod media_and_local_models;
pub mod models;
pub mod shell_and_general;

use gpui_kit::base::v_flex;
use gpui_kit::*;

use crate::shell::root::SettingsSection;
use crate::state::{AppState, UiPreferences};

pub fn render_settings_section(
    section: SettingsSection,
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    _window: &mut Window,
    _cx: &mut App,
) -> AnyElement {
    let _ = (app_state, prefs);
    v_flex()
        .p_6()
        .child(gpui_kit::component::label::Label::new(rust_i18n::t!(
            section.title()
        )))
        .into_any_element()
}
