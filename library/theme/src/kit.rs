use crate::AppTheme;
use crate::ResolvedMode;
use gpui_kit::App;
use gpui_kit::component::Theme;
use gpui_kit::component::ThemeMode;

pub fn install(theme: AppTheme, cx: &mut App) {
    cx.set_global(theme.clone());
    let mode = match theme.mode {
        ResolvedMode::Light => ThemeMode::Light,
        ResolvedMode::Dark => ThemeMode::Dark,
    };
    Theme::change(mode, None, cx);
    Theme::update(cx, |kit| apply_to_kit(&theme, kit));
}

pub fn apply_to_kit(theme: &AppTheme, kit: &mut Theme) {
    let colors = &theme.colors;
    let style = &theme.style;
    let on_accent = colors.text.on_accent;

    kit.mode = match theme.mode {
        ResolvedMode::Light => ThemeMode::Light,
        ResolvedMode::Dark => ThemeMode::Dark,
    };
    kit.background = colors.surface.canvas;
    kit.popover = colors.surface.panel;
    kit.popover_foreground = colors.text.primary;
    kit.foreground = colors.text.primary;
    kit.muted = colors.surface.sunken;
    kit.muted_foreground = colors.text.muted;
    kit.border = colors.border.default;
    kit.input = colors.border.default;
    kit.window_border = colors.border.default;
    kit.primary = colors.accent.default;
    kit.primary_hover = colors.accent.hover;
    kit.primary_active = colors.accent.hover;
    kit.primary_foreground = on_accent;
    kit.danger = colors.status.danger;
    kit.danger_hover = colors.status.danger;
    kit.danger_active = colors.status.danger;
    kit.danger_foreground = on_accent;
    kit.success = colors.status.success;
    kit.success_hover = colors.status.success;
    kit.success_active = colors.status.success;
    kit.success_foreground = on_accent;
    kit.warning = colors.status.warning;
    kit.warning_hover = colors.status.warning;
    kit.warning_active = colors.status.warning;
    kit.warning_foreground = on_accent;
    kit.info = colors.status.info;
    kit.info_hover = colors.status.info;
    kit.info_active = colors.status.info;
    kit.info_foreground = on_accent;
    kit.accent = colors.accent.subtle;
    kit.accent_foreground = colors.text.primary;
    kit.secondary = colors.surface.raised;
    kit.secondary_hover = colors.state.hover;
    kit.secondary_active = colors.state.pressed;
    kit.secondary_foreground = colors.text.primary;
    kit.ring = colors.border.focus;
    kit.drag_border = colors.border.focus;
    kit.selection = colors.state.selected;
    kit.drop_target = colors.state.selected;
    kit.list_active = colors.state.selected;
    kit.tab_active = colors.state.selected;
    kit.table_active = colors.state.selected;
    kit.caret = colors.text.primary;
    kit.link = colors.accent.text;
    kit.link_hover = colors.accent.hover;
    kit.link_active = colors.accent.default;
    kit.colors.list = colors.surface.panel;
    kit.list_hover = colors.state.hover;
    kit.list_even = colors.surface.sunken;
    kit.list_head = colors.surface.raised;
    kit.list_active_border = colors.border.focus;
    kit.list_highlight_foreground = colors.accent.text;
    kit.table_active_border = colors.border.focus;
    kit.table = colors.surface.panel;
    kit.table_hover = colors.state.hover;
    kit.table_even = colors.surface.sunken;
    kit.table_head = colors.surface.raised;
    kit.table_foot = colors.surface.sunken;
    kit.table_head_foreground = colors.text.secondary;
    kit.table_foot_foreground = colors.text.secondary;
    kit.table_row_border = colors.border.subtle;
    kit.tab = colors.surface.panel;
    kit.tab_bar = colors.surface.sunken;
    kit.tab_bar_segmented = colors.surface.raised;
    kit.tab_foreground = colors.text.secondary;
    kit.tab_active_foreground = colors.text.primary;
    kit.sidebar = colors.surface.panel;
    kit.sidebar_border = colors.border.default;
    kit.sidebar_foreground = colors.text.secondary;
    kit.sidebar_accent = colors.state.selected;
    kit.sidebar_accent_foreground = colors.text.primary;
    kit.sidebar_primary = colors.accent.default;
    kit.sidebar_primary_foreground = on_accent;
    kit.scrollbar = colors.surface.sunken;
    kit.scrollbar_thumb = colors.border.default;
    kit.scrollbar_thumb_hover = colors.text.muted;
    kit.button = colors.surface.raised;
    kit.button_hover = colors.state.hover;
    kit.button_active = colors.state.pressed;
    kit.button_foreground = colors.text.primary;
    kit.button_primary = colors.accent.default;
    kit.button_primary_hover = colors.accent.hover;
    kit.button_primary_active = colors.accent.hover;
    kit.button_primary_foreground = on_accent;
    kit.button_secondary = colors.surface.raised;
    kit.button_secondary_hover = colors.state.hover;
    kit.button_secondary_active = colors.state.pressed;
    kit.button_secondary_foreground = colors.text.primary;
    kit.button_danger = colors.status.danger;
    kit.button_danger_hover = colors.status.danger;
    kit.button_danger_active = colors.status.danger;
    kit.button_danger_foreground = on_accent;
    kit.button_success = colors.status.success;
    kit.button_success_hover = colors.status.success;
    kit.button_success_active = colors.status.success;
    kit.button_success_foreground = on_accent;
    kit.button_warning = colors.status.warning;
    kit.button_warning_hover = colors.status.warning;
    kit.button_warning_active = colors.status.warning;
    kit.button_warning_foreground = on_accent;
    kit.button_info = colors.status.info;
    kit.button_info_hover = colors.status.info;
    kit.button_info_active = colors.status.info;
    kit.button_info_foreground = on_accent;
    kit.group_box = colors.surface.panel;
    kit.group_box_foreground = colors.text.primary;
    kit.description_list_label = colors.surface.sunken;
    kit.description_list_label_foreground = colors.text.secondary;
    kit.progress_bar = colors.accent.default;
    kit.slider_thumb = colors.accent.default;
    kit.slider_bar = colors.border.default;
    kit.switch = colors.surface.sunken;
    kit.switch_thumb = colors.surface.panel;
    kit.skeleton = colors.surface.sunken;
    kit.title_bar = colors.surface.panel;
    kit.title_bar_border = colors.border.default;
    kit.status_bar = colors.surface.sunken;
    kit.status_bar_border = colors.border.default;
    kit.overlay = colors.surface.scrim;
    kit.radius = style.radius.md;
    kit.radius_lg = style.radius.lg;
    kit.font_size = style.font.size_md;
    kit.shadow = true;
    kit.focus_ring = true;
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use super::install;
    use crate::AppTheme;
    use crate::ResolvedMode;
    use crate::StyleTheme;
    use crate::palette::builtin_palettes;
    use gpui_kit::TestAppContext;
    use gpui_kit::base::ThemeAppearance;
    use gpui_kit::component::Theme;
    use gpui_kit::component::ThemeMode;

    fn app_theme(style: StyleTheme, palette_id: &str, mode: ResolvedMode) -> AppTheme {
        let palette = builtin_palettes()
            .into_iter()
            .find(|palette| palette.id.0 == palette_id)
            .unwrap();
        AppTheme::resolve(style, &palette, mode, None)
    }

    fn kit_mode(mode: ResolvedMode) -> ThemeMode {
        match mode {
            ResolvedMode::Light => ThemeMode::Light,
            ResolvedMode::Dark => ThemeMode::Dark,
        }
    }

    fn base_appearance(mode: ResolvedMode) -> ThemeAppearance {
        match mode {
            ResolvedMode::Light => ThemeAppearance::Light,
            ResolvedMode::Dark => ThemeAppearance::Dark,
        }
    }

    #[gpui_kit::test]
    fn kit_fields_follow_app_theme(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            for (style, palette_id, mode) in [
                (StyleTheme::Precision, "graphite", ResolvedMode::Light),
                (StyleTheme::Tactile, "tide", ResolvedMode::Dark),
            ] {
                let app_theme = app_theme(style, palette_id, mode);
                install(app_theme.clone(), cx);
                let kit = Theme::global(cx);
                assert_eq!(kit.mode, kit_mode(mode));
                assert_eq!(kit.background, app_theme.colors.surface.canvas);
                assert_eq!(kit.popover, app_theme.colors.surface.panel);
                assert_eq!(kit.foreground, app_theme.colors.text.primary);
                assert_eq!(kit.muted, app_theme.colors.surface.sunken);
                assert_eq!(kit.border, app_theme.colors.border.default);
                assert_eq!(kit.primary, app_theme.colors.accent.default);
                assert_eq!(kit.danger, app_theme.colors.status.danger);
                assert_eq!(kit.primary_foreground, app_theme.colors.text.on_accent);
                assert_eq!(kit.primary_hover, app_theme.colors.accent.hover);
                assert_eq!(kit.selection, app_theme.colors.state.selected);
                assert_eq!(kit.link, app_theme.colors.accent.text);
                assert_eq!(kit.list_hover, app_theme.colors.state.hover);
                assert_eq!(kit.table_row_border, app_theme.colors.border.subtle);
                assert_eq!(kit.radius, app_theme.style.radius.md);
                assert_eq!(kit.radius_lg, app_theme.style.radius.lg);
                assert_eq!(kit.font_size, app_theme.style.font.size_md);

                let base = gpui_kit::base::Theme::global(cx);
                assert_eq!(base.appearance, base_appearance(mode));
                assert_eq!(base.tokens.colors.primary, app_theme.colors.accent.default);
                assert_eq!(base.tokens.radius.md, app_theme.style.radius.md);
            }
        });
    }

    #[gpui_kit::test]
    fn kit_projection_survives_mode_switch(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            let light = app_theme(StyleTheme::Precision, "graphite", ResolvedMode::Light);
            install(light, cx);
            let dark = app_theme(StyleTheme::Precision, "graphite", ResolvedMode::Dark);
            install(dark.clone(), cx);
            let kit = Theme::global(cx);
            assert_eq!(kit.background, dark.colors.surface.canvas);
            assert_eq!(kit.mode, ThemeMode::Dark);
        });
    }
}
