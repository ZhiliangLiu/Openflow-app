use crate::AppTheme;
use crate::ColorTokens;
use crate::CubicBezier;
use crate::Interaction;
use crate::MotionTokens;
use crate::ResolvedMode;
use crate::SpringTokens;
use crate::TypographyRole;
use crate::color::contrast_ratio;
use gpui_kit::App;
use gpui_kit::Hsla;
use gpui_kit::SharedString;
use gpui_kit::base::Easing;
use gpui_kit::base::Spring;
use gpui_kit::component::MotionTokens as KitMotionTokens;
use gpui_kit::component::Theme;
use gpui_kit::component::ThemeMode;
use gpui_kit::px;
use gpui_kit::rems;
use std::sync::Once;

pub fn install(theme: AppTheme, cx: &mut App) {
    cx.set_global(theme.clone());
    let mode = match theme.mode {
        ResolvedMode::Light => ThemeMode::Light,
        ResolvedMode::Dark => ThemeMode::Dark,
    };
    if !cx.has_global::<Theme>() || Theme::global(cx).mode != mode {
        Theme::change(mode, None, cx);
    }
    let fonts = cx.text_system().all_font_names();
    Theme::update(cx, |kit| {
        let fallback_sans = kit.font_family.clone();
        let fallback_mono = kit.mono_font_family.clone();
        apply_to_kit(&theme, kit);
        kit.font_family = installed_font(
            kit.font_family.clone(),
            &["Noto Sans CJK SC", "Microsoft YaHei UI", "Microsoft YaHei"],
            fallback_sans,
            &fonts,
        );
        kit.mono_font_family = installed_font(
            kit.mono_font_family.clone(),
            &[
                "Maple Mono NF CN",
                "Menlo",
                "Cascadia Mono",
                "Consolas",
                "DejaVu Sans Mono",
            ],
            fallback_mono,
            &fonts,
        );
    });
}

fn installed_font(
    preferred: SharedString,
    fallbacks: &[&'static str],
    platform_default: SharedString,
    installed: &[String],
) -> SharedString {
    let available = |family: &str| installed.iter().any(|name| name == family);
    if available(preferred.as_ref()) {
        return preferred;
    }
    fallbacks
        .iter()
        .copied()
        .find(|family| available(family))
        .map_or(platform_default, SharedString::new_static)
}

pub fn apply_to_kit(theme: &AppTheme, kit: &mut Theme) {
    let colors = &theme.colors;
    let style = &theme.style;
    let on_accent = colors.text.on_accent;
    let accent_pressed = theme.accent_pressed();
    let danger_hover = theme.state_layer(colors.status.danger, Interaction::Hover);
    let danger_pressed = theme.state_layer(colors.status.danger, Interaction::Pressed);
    let secondary_pressed = theme.state_layer(colors.state.pressed, Interaction::Hover);
    let success_foreground = status_foreground(colors.status.success, colors);
    let warning_foreground = status_foreground(colors.status.warning, colors);
    let info_foreground = status_foreground(colors.status.info, colors);

    kit.mode = match theme.mode {
        ResolvedMode::Light => ThemeMode::Light,
        ResolvedMode::Dark => ThemeMode::Dark,
    };
    kit.background = colors.surface.canvas;
    kit.popover = colors.surface.raised;
    kit.popover_foreground = colors.text.primary;
    kit.foreground = colors.text.primary;
    kit.muted = colors.surface.sunken;
    kit.muted_foreground = colors.text.muted;
    kit.border = colors.border.default;
    kit.input = colors.border.default;
    kit.window_border = colors.border.default;
    kit.primary = colors.accent.default;
    kit.primary_hover = colors.accent.hover;
    kit.primary_active = accent_pressed;
    kit.primary_foreground = on_accent;
    kit.danger = colors.status.danger;
    kit.danger_hover = danger_hover;
    kit.danger_active = danger_pressed;
    kit.danger_foreground = colors.surface.canvas;
    kit.success = colors.status.success;
    kit.success_hover = colors.status.success;
    kit.success_active = colors.status.success;
    kit.success_foreground = success_foreground;
    kit.warning = colors.status.warning;
    kit.warning_hover = colors.status.warning;
    kit.warning_active = colors.status.warning;
    kit.warning_foreground = warning_foreground;
    kit.info = colors.status.info;
    kit.info_hover = colors.status.info;
    kit.info_active = colors.status.info;
    kit.info_foreground = info_foreground;
    kit.accent = colors.accent.subtle;
    kit.accent_foreground = colors.accent.text;
    kit.secondary = colors.state.hover;
    kit.secondary_hover = colors.state.pressed;
    kit.secondary_active = secondary_pressed;
    kit.secondary_foreground = colors.text.primary;
    kit.ring = colors.border.focus;
    kit.drag_border = colors.border.focus;
    kit.selection = colors.accent.default.alpha(match theme.mode {
        ResolvedMode::Light => 0.24,
        ResolvedMode::Dark => 0.32,
    });
    kit.drop_target = colors.state.selected;
    kit.list_active = colors.state.selected;
    kit.tab_active = colors.state.selected;
    kit.table_active = colors.state.selected;
    kit.caret = colors.text.primary;
    kit.link = colors.accent.text;
    kit.link_hover = colors.accent.text;
    kit.link_active = colors.accent.text;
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
    kit.table_head = colors.surface.sunken;
    kit.table_foot = colors.surface.sunken;
    kit.table_head_foreground = colors.text.secondary;
    kit.table_foot_foreground = colors.text.secondary;
    kit.table_row_border = colors.border.subtle;
    kit.tab = colors.surface.panel;
    kit.tab_bar = colors.surface.sunken;
    kit.tab_bar_segmented = colors.state.hover;
    kit.tab_foreground = colors.text.secondary;
    kit.tab_active_foreground = colors.text.primary;
    kit.sidebar = colors.surface.panel;
    kit.sidebar_border = colors.border.subtle;
    kit.sidebar_foreground = colors.text.secondary;
    kit.sidebar_accent = colors.state.selected;
    kit.sidebar_accent_foreground = colors.accent.text;
    kit.sidebar_primary = colors.accent.default;
    kit.sidebar_primary_foreground = on_accent;
    kit.scrollbar = colors.surface.sunken;
    kit.scrollbar_thumb = colors.border.default;
    kit.scrollbar_thumb_hover = colors.text.muted;
    kit.button = colors.surface.raised;
    kit.button_hover = theme.state_layer(colors.surface.raised, Interaction::Hover);
    kit.button_active = theme.state_layer(colors.surface.raised, Interaction::Pressed);
    kit.button_foreground = colors.text.primary;
    kit.button_primary = colors.accent.default;
    kit.button_primary_hover = colors.accent.hover;
    kit.button_primary_active = accent_pressed;
    kit.button_primary_foreground = on_accent;
    kit.button_secondary = colors.state.hover;
    kit.button_secondary_hover = colors.state.pressed;
    kit.button_secondary_active = secondary_pressed;
    kit.button_secondary_foreground = colors.text.primary;
    kit.button_danger = colors.status.danger;
    kit.button_danger_hover = danger_hover;
    kit.button_danger_active = danger_pressed;
    kit.button_danger_foreground = colors.surface.canvas;
    kit.button_success = colors.status.success;
    kit.button_success_hover = colors.status.success;
    kit.button_success_active = colors.status.success;
    kit.button_success_foreground = success_foreground;
    kit.button_warning = colors.status.warning;
    kit.button_warning_hover = colors.status.warning;
    kit.button_warning_active = colors.status.warning;
    kit.button_warning_foreground = warning_foreground;
    kit.button_info = colors.status.info;
    kit.button_info_hover = colors.status.info;
    kit.button_info_active = colors.status.info;
    kit.button_info_foreground = info_foreground;
    kit.group_box = colors.surface.panel;
    kit.group_box_foreground = colors.text.primary;
    kit.description_list_label = colors.surface.sunken;
    kit.description_list_label_foreground = colors.text.secondary;
    kit.progress_bar = colors.accent.default;
    kit.slider_thumb = colors.accent.default;
    kit.slider_bar = colors.border.default;
    kit.switch = colors.state.pressed;
    kit.switch_thumb = colors.surface.raised;
    kit.skeleton = colors.state.pressed;
    kit.title_bar = colors.surface.panel;
    kit.title_bar_border = colors.border.subtle;
    kit.status_bar = colors.surface.panel;
    kit.status_bar_border = colors.border.subtle;
    kit.overlay = colors.surface.scrim;
    kit.notification.width = px(340.);
    kit.radius = style.radius.md;
    kit.radius_lg = style.radius.lg;
    kit.font_size = style.font.size_md;
    kit.font_family = style
        .typography(TypographyRole::Control, style.default_size)
        .family
        .into();
    kit.mono_font_family = style
        .typography(TypographyRole::Code, style.default_size)
        .family
        .into();
    kit.shadow = true;
    kit.focus_ring = true;
    apply_motion(&style.motion, &mut kit.motion);
}

fn status_foreground(background: Hsla, colors: &ColorTokens) -> Hsla {
    let mut best = gpui_kit::white();
    let mut best_score = contrast_ratio(best, background);
    for candidate in [
        gpui_kit::black(),
        colors.surface.canvas,
        colors.text.primary,
        colors.text.on_accent,
    ] {
        let score = contrast_ratio(candidate, background);
        if score > best_score {
            best = candidate;
            best_score = score;
        }
    }
    best
}

fn apply_motion(motion: &MotionTokens, kit: &mut KitMotionTokens) {
    let defaults = KitMotionTokens::default();
    kit.duration_instant = motion.instant;
    kit.duration_fast = motion.fast;
    kit.duration_normal = motion.normal;
    kit.duration_slow = motion.emphasis;
    kit.easing_enter = kit_easing(motion.easing_enter, defaults.easing_enter);
    kit.easing_exit = kit_easing(motion.easing_exit, defaults.easing_exit);
    kit.easing_move = kit_easing(motion.easing_move, defaults.easing_move);
    kit.spring_control = kit_spring(motion.spring_control, defaults.spring_control);
    kit.spring_move = kit_spring(motion.spring_move, defaults.spring_move);
    kit.distance_short = rems(f32::from(motion.distance_short) / 16.);
    kit.distance_medium = rems(f32::from(motion.distance_medium) / 16.);
}

fn kit_easing(curve: CubicBezier, fallback: Easing) -> Easing {
    static WARNED: Once = Once::new();
    match Easing::cubic_bezier(curve.x1, curve.y1, curve.x2, curve.y2) {
        Ok(easing) => easing,
        Err(_) => {
            WARNED.call_once(|| {
                tracing::warn!(
                    error.code = "theme.invalid_easing",
                    "invalid theme easing; using Kit default"
                );
            });
            fallback
        }
    }
}

fn kit_spring(tokens: SpringTokens, fallback: Spring) -> Spring {
    static WARNED: Once = Once::new();
    match Spring::new(tokens.response).try_with_damping(tokens.damping) {
        Ok(spring) => spring,
        Err(_) => {
            WARNED.call_once(|| {
                tracing::warn!(
                    error.code = "theme.invalid_spring",
                    "invalid theme spring; using Kit default"
                );
            });
            fallback
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use super::apply_motion;
    use super::install;
    use crate::AppTheme;
    use crate::MotionTokens;
    use crate::ResolvedMode;
    use crate::StyleTheme;
    use crate::palette::builtin_palettes;
    use gpui_kit::TestAppContext;
    use gpui_kit::base::Easing;
    use gpui_kit::base::Spring;
    use gpui_kit::base::ThemeAppearance;
    use gpui_kit::component::MotionTokens as KitMotionTokens;
    use gpui_kit::component::Theme;
    use gpui_kit::component::ThemeMode;
    use gpui_kit::rems;
    use std::time::Duration;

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
            for palette in builtin_palettes() {
                for mode in [ResolvedMode::Light, ResolvedMode::Dark] {
                    for style in [StyleTheme::Precision, StyleTheme::Tactile] {
                        let app_theme = AppTheme::resolve(style, &palette, mode, None);
                        install(app_theme.clone(), cx);
                        let kit = Theme::global(cx);
                        assert_eq!(kit.mode, kit_mode(mode));
                        assert_eq!(kit.background, app_theme.colors.surface.canvas);
                        assert_eq!(kit.sidebar, app_theme.colors.surface.panel);
                        assert_eq!(kit.status_bar, app_theme.colors.surface.panel);
                        assert_eq!(kit.popover, app_theme.colors.surface.raised);
                        assert_eq!(kit.input, app_theme.colors.border.default);
                        assert_eq!(kit.table_head, app_theme.colors.surface.sunken);
                        assert_eq!(kit.status_bar_border, app_theme.colors.border.subtle);
                        assert_eq!(kit.sidebar_border, app_theme.colors.border.subtle);
                        assert_eq!(kit.title_bar_border, app_theme.colors.border.subtle);
                        assert_eq!(kit.button_primary_active, app_theme.accent_pressed());
                        assert_eq!(kit.tokens.popover.color, app_theme.colors.surface.raised);
                        assert_eq!(kit.foreground, app_theme.colors.text.primary);
                        assert_eq!(kit.muted, app_theme.colors.surface.sunken);
                        assert_eq!(kit.border, app_theme.colors.border.default);
                        assert_eq!(kit.primary, app_theme.colors.accent.default);
                        assert_eq!(kit.danger, app_theme.colors.status.danger);
                        assert_eq!(kit.primary_foreground, app_theme.colors.text.on_accent);
                        assert_eq!(kit.primary_hover, app_theme.colors.accent.hover);
                        assert_eq!(
                            kit.selection,
                            app_theme.colors.accent.default.alpha(match mode {
                                ResolvedMode::Light => 0.24,
                                ResolvedMode::Dark => 0.32,
                            })
                        );
                        assert_eq!(kit.ring, app_theme.colors.border.focus);
                        assert_eq!(kit.overlay, app_theme.colors.surface.scrim);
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
                }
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

    #[gpui_kit::test]
    fn kit_motion_follows_style_switch_in_the_same_mode(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            let defaults = KitMotionTokens::default();
            for (style, fast, normal, emphasis, slow) in [
                (StyleTheme::Tactile, 120, 200, 280, 340),
                (StyleTheme::Precision, 100, 160, 240, 300),
            ] {
                let [fast, normal, emphasis, slow] =
                    [fast, normal, emphasis, slow].map(Duration::from_millis);
                install(app_theme(style, "graphite", ResolvedMode::Dark), cx);
                let motion = &Theme::global(cx).motion;
                assert_eq!(motion.duration_instant, Duration::ZERO);
                assert_eq!(motion.duration_fast, fast);
                assert_eq!(motion.duration_normal, normal);
                assert_eq!(motion.duration_slow, emphasis);
                assert_eq!(motion.distance_short, rems(0.25));
                assert_eq!(motion.distance_medium, rems(0.5));
                for (easing, expected) in [
                    (&motion.easing_enter, &defaults.easing_enter),
                    (&motion.easing_exit, &defaults.easing_exit),
                    (&motion.easing_move, &defaults.easing_move),
                ] {
                    assert_eq!(format!("{easing:?}"), format!("{expected:?}"));
                }
                assert_eq!(
                    format!("{:?}", motion.spring_control),
                    format!("{:?}", Spring::new(normal))
                );
                assert_eq!(
                    format!("{:?}", motion.spring_move),
                    format!("{:?}", Spring::new(slow).with_damping(0.85))
                );
            }
        });
    }

    #[test]
    fn invalid_easing_uses_kit_default_even_after_previous_projection() {
        let mut kit = KitMotionTokens::default();
        kit.easing_enter = Easing::Linear;
        let mut motion = MotionTokens::default();
        motion.easing_enter.x1 = -1.;
        apply_motion(&motion, &mut kit);
        assert_eq!(
            format!("{:?}", kit.easing_enter),
            format!("{:?}", KitMotionTokens::default().easing_enter)
        );
    }
}
