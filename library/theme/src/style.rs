use gpui_kit::FontWeight;
use gpui_kit::Pixels;
use gpui_kit::component::Size;
use gpui_kit::px;
use serde::Deserialize;
use serde::Serialize;
use std::time::Duration;

pub const DEFAULT_FONT_FAMILY: &str = ".SystemUIFont";
pub const DEFAULT_MONO_FONT_FAMILY: &str = if cfg!(target_os = "macos") {
    "Menlo"
} else if cfg!(target_os = "windows") {
    "Consolas"
} else {
    "DejaVu Sans Mono"
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum StyleTheme {
    #[default]
    Precision,
    Tactile,
}

impl StyleTokens {
    pub fn for_style(style: StyleTheme) -> &'static StyleTokens {
        match style {
            StyleTheme::Precision => &PRECISION,
            StyleTheme::Tactile => &TACTILE,
        }
    }
}

static PRECISION: StyleTokens = StyleTokens {
    default_size: Size::Medium,
    motion: PRECISION_MOTION,
    layout: PRECISION_LAYOUT,
    radius: RadiusTokens {
        xs: px(2.),
        sm: px(4.),
        md: px(6.),
        lg: px(6.),
        full: px(999.),
        panel: px(0.),
        overlay: px(10.),
        card: px(8.),
    },
    border: BorderTokens {
        width: px(1.),
        divider_width: px(1.),
        control_width: px(1.),
        panel_outline: px(0.),
    },
    space: SpaceTokens {
        panel_gap: px(0.),
        panel_inset: px(0.),
        panel_padding: px(16.),
        section_gap: px(16.),
        control_height: px(32.),
        control_padding_x: px(10.),
        control_gap: px(8.),
        node_padding: px(12.),
        row_height: px(32.),
        field_label_gap: px(6.),
        field_detail_gap: px(4.),
        field_gap: px(12.),
        row_padding_y: px(10.),
    },
    dialog: PRECISION_DIALOG,
    font: FontTokens {
        size_sm: px(12.),
        size_md: px(14.),
        size_lg: px(16.),
        family: DEFAULT_FONT_FAMILY,
        mono_family: DEFAULT_MONO_FONT_FAMILY,
    },
    elevation: ElevationTokens {
        panel_blur: px(0.),
        panel_y: px(0.),
        panel_spread: px(0.),
        popover_blur: px(16.),
        popover_y: px(4.),
        popover_spread: px(-4.),
        overlay_blur: px(32.),
        overlay_y: px(12.),
        overlay_spread: px(-8.),
        node_blur: px(0.),
        node_y: px(0.),
        control_blur: px(0.),
        control_y: px(0.),
    },
    highlight: HighlightTokens { offset_y: px(0.) },
    material: MaterialTokens {
        backdrop_blur: px(0.),
    },
    canvas: CanvasStyleTokens {
        grid_size: px(16.),
        grid_dot: px(2.),
        edge_width: px(1.5),
        edge_active_width: px(2.),
        edge_quiet_width: px(1.),
        edge_quiet_strength: 0.75,
        edge_dimmed_strength: 0.55,
    },
};

static TACTILE: StyleTokens = StyleTokens {
    default_size: Size::Medium,
    motion: MotionTokens {
        fast: Duration::from_millis(120),
        normal: TACTILE_NORMAL,
        emphasis: Duration::from_millis(280),
        slow: TACTILE_SLOW,
        stagger_step: Duration::from_millis(30),
        spring_control: SpringTokens {
            response: TACTILE_NORMAL,
            ..PRECISION_MOTION.spring_control
        },
        spring_move: SpringTokens {
            response: TACTILE_SLOW,
            ..PRECISION_MOTION.spring_move
        },
        ..PRECISION_MOTION
    },
    layout: LayoutTokens {
        canvas_edge_margin: px(16.),
        ..PRECISION_LAYOUT
    },
    radius: RadiusTokens {
        xs: px(6.),
        sm: px(8.),
        md: px(10.),
        lg: px(14.),
        full: px(999.),
        panel: px(14.),
        overlay: px(16.),
        card: px(14.),
    },
    border: BorderTokens {
        width: px(1.),
        divider_width: px(0.),
        control_width: px(0.),
        panel_outline: px(1.),
    },
    space: SpaceTokens {
        panel_gap: px(8.),
        panel_inset: px(8.),
        panel_padding: px(16.),
        section_gap: px(16.),
        control_height: px(32.),
        control_padding_x: px(10.),
        control_gap: px(8.),
        node_padding: px(14.),
        row_height: px(32.),
        field_label_gap: px(6.),
        field_detail_gap: px(4.),
        field_gap: px(12.),
        row_padding_y: px(10.),
    },
    dialog: PRECISION_DIALOG,
    font: FontTokens {
        size_sm: px(12.),
        size_md: px(14.),
        size_lg: px(16.),
        family: DEFAULT_FONT_FAMILY,
        mono_family: DEFAULT_MONO_FONT_FAMILY,
    },
    elevation: ElevationTokens {
        panel_blur: px(24.),
        panel_y: px(8.),
        panel_spread: px(-4.),
        popover_blur: px(40.),
        popover_y: px(16.),
        popover_spread: px(-8.),
        overlay_blur: px(56.),
        overlay_y: px(24.),
        overlay_spread: px(-12.),
        node_blur: px(12.),
        node_y: px(4.),
        control_blur: px(2.),
        control_y: px(1.),
    },
    highlight: HighlightTokens { offset_y: px(1.) },
    material: MaterialTokens {
        backdrop_blur: px(24.),
    },
    canvas: CanvasStyleTokens {
        grid_size: px(24.),
        grid_dot: px(2.),
        edge_width: px(2.),
        edge_active_width: px(2.5),
        edge_quiet_width: px(1.5),
        edge_quiet_strength: 0.75,
        edge_dimmed_strength: 0.55,
    },
};

const PRECISION_NORMAL: Duration = Duration::from_millis(160);
const PRECISION_SLOW: Duration = Duration::from_millis(300);
const TACTILE_NORMAL: Duration = Duration::from_millis(200);
const TACTILE_SLOW: Duration = Duration::from_millis(340);

const PRECISION_MOTION: MotionTokens = MotionTokens {
    instant: Duration::ZERO,
    fast: Duration::from_millis(100),
    normal: PRECISION_NORMAL,
    emphasis: Duration::from_millis(240),
    slow: PRECISION_SLOW,
    hold: Duration::from_millis(1000),
    confirm_hold: Duration::from_millis(1600),
    stagger_step: Duration::from_millis(24),
    stagger_max_items: 8,
    distance_short: px(4.),
    distance_medium: px(8.),
    easing_enter: CubicBezier {
        x1: 0.16,
        y1: 1.,
        x2: 0.3,
        y2: 1.,
    },
    easing_exit: CubicBezier {
        x1: 0.4,
        y1: 0.,
        x2: 1.,
        y2: 1.,
    },
    easing_move: CubicBezier {
        x1: 0.2,
        y1: 0.,
        x2: 0.,
        y2: 1.,
    },
    spring_control: SpringTokens {
        response: PRECISION_NORMAL,
        damping: 1.,
    },
    spring_move: SpringTokens {
        response: PRECISION_SLOW,
        damping: 0.85,
    },
};

const PRECISION_LAYOUT: LayoutTokens = LayoutTokens {
    page_padding_top: px(48.),
    page_padding_top_hero: px(56.),
    page_padding_top_compact: px(24.),
    page_padding_x: px(48.),
    page_padding_x_compact: px(32.),
    page_padding_bottom: px(40.),
    section_gap: px(28.),
    reading_width: px(720.),
    wide_width: px(1080.),
    browse_max_width: px(1440.),
    grid_columns: 12,
    grid_gutter: px(24.),
    grid_gutter_compact: px(16.),
    sidebar_width: px(232.),
    sidebar_min_width: px(180.),
    sidebar_max_width: px(320.),
    rail_width: px(52.),
    activity_width: px(300.),
    agent_panel_width: px(400.),
    dialog_sm: px(360.),
    dialog_md: px(440.),
    dialog_lg: px(560.),
    overlay_edge_margin: px(24.),
    canvas_edge_margin: px(12.),
    editor_padding_y: px(40.),
    inspector_padding: px(16.),
    field_group_gap: px(20.),
    popover_width: px(320.),
    creative_studio_width: px(460.),
    template_preview_width: px(380.),
    workspace_top_bar_height: px(44.),
    workspace_top_bar_padding_x: px(14.),
    workspace_top_bar_gap: px(12.),
    workspace_tab_strip_height: px(36.),
    workspace_tab_strip_padding_x: px(8.),
    workspace_tab_strip_gap: px(4.),
    workspace_status_bar_height: px(24.),
    workspace_status_bar_padding_x: px(10.),
    workspace_status_bar_gap: px(16.),
    panel_header_height: px(44.),
    panel_header_padding_x: px(12.),
    panel_header_gap: px(8.),
    floating_toolbar_height: px(44.),
    floating_toolbar_padding_x: px(4.),
    floating_toolbar_gap: px(2.),
    zoom_bar_min_width: px(166.),
    form_actions_height: px(56.),
    settings_slider_width: px(192.),
    settings_value_width: px(64.),
    accent_input_width: px(120.),
    instructions_textarea_height: px(160.),
    memory_textarea_height: px(128.),
    developer_prompt_height: px(192.),
    about_description_max_width: px(480.),
    candidate_card_width: px(240.),
    candidate_thumbnail_height: px(124.),
    project_table_row_height: px(44.),
};

const PRECISION_DIALOG: DialogTokens = DialogTokens {
    header_padding_x: px(16.),
    header_padding_y: px(12.),
    body_padding: px(16.),
    footer_padding_x: px(16.),
    footer_padding_y: px(12.),
    action_gap: px(8.),
    alert_padding: px(20.),
    alert_gap: px(14.),
};

#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub struct StyleTokens {
    pub default_size: Size,
    pub motion: MotionTokens,
    pub layout: LayoutTokens,
    pub radius: RadiusTokens,
    pub border: BorderTokens,
    pub space: SpaceTokens,
    pub dialog: DialogTokens,
    pub font: FontTokens,
    pub elevation: ElevationTokens,
    pub highlight: HighlightTokens,
    pub material: MaterialTokens,
    pub canvas: CanvasStyleTokens,
}

impl Default for StyleTokens {
    fn default() -> Self {
        PRECISION.clone()
    }
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionTokens {
    pub instant: Duration,
    pub fast: Duration,
    pub normal: Duration,
    pub emphasis: Duration,
    pub slow: Duration,
    pub hold: Duration,
    pub confirm_hold: Duration,
    pub stagger_step: Duration,
    pub stagger_max_items: usize,
    pub distance_short: Pixels,
    pub distance_medium: Pixels,
    pub easing_enter: CubicBezier,
    pub easing_exit: CubicBezier,
    pub easing_move: CubicBezier,
    pub spring_control: SpringTokens,
    pub spring_move: SpringTokens,
}

impl Default for MotionTokens {
    fn default() -> Self {
        PRECISION_MOTION
    }
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CubicBezier {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

impl Default for CubicBezier {
    fn default() -> Self {
        PRECISION_MOTION.easing_move
    }
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringTokens {
    pub response: Duration,
    pub damping: f32,
}

impl Default for SpringTokens {
    fn default() -> Self {
        PRECISION_MOTION.spring_control
    }
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutTokens {
    pub page_padding_top: Pixels,
    pub page_padding_top_hero: Pixels,
    pub page_padding_top_compact: Pixels,
    pub page_padding_x: Pixels,
    pub page_padding_x_compact: Pixels,
    pub page_padding_bottom: Pixels,
    pub section_gap: Pixels,
    pub reading_width: Pixels,
    pub wide_width: Pixels,
    pub browse_max_width: Pixels,
    pub grid_columns: u16,
    pub grid_gutter: Pixels,
    pub grid_gutter_compact: Pixels,
    pub sidebar_width: Pixels,
    pub sidebar_min_width: Pixels,
    pub sidebar_max_width: Pixels,
    pub rail_width: Pixels,
    pub activity_width: Pixels,
    pub agent_panel_width: Pixels,
    pub dialog_sm: Pixels,
    pub dialog_md: Pixels,
    pub dialog_lg: Pixels,
    pub overlay_edge_margin: Pixels,
    pub canvas_edge_margin: Pixels,
    pub editor_padding_y: Pixels,
    pub inspector_padding: Pixels,
    pub field_group_gap: Pixels,
    pub popover_width: Pixels,
    pub creative_studio_width: Pixels,
    pub template_preview_width: Pixels,
    pub workspace_top_bar_height: Pixels,
    pub workspace_top_bar_padding_x: Pixels,
    pub workspace_top_bar_gap: Pixels,
    pub workspace_tab_strip_height: Pixels,
    pub workspace_tab_strip_padding_x: Pixels,
    pub workspace_tab_strip_gap: Pixels,
    pub workspace_status_bar_height: Pixels,
    pub workspace_status_bar_padding_x: Pixels,
    pub workspace_status_bar_gap: Pixels,
    pub panel_header_height: Pixels,
    pub panel_header_padding_x: Pixels,
    pub panel_header_gap: Pixels,
    pub floating_toolbar_height: Pixels,
    pub floating_toolbar_padding_x: Pixels,
    pub floating_toolbar_gap: Pixels,
    pub zoom_bar_min_width: Pixels,
    pub form_actions_height: Pixels,
    pub settings_slider_width: Pixels,
    pub settings_value_width: Pixels,
    pub accent_input_width: Pixels,
    pub instructions_textarea_height: Pixels,
    pub memory_textarea_height: Pixels,
    pub developer_prompt_height: Pixels,
    pub about_description_max_width: Pixels,
    pub candidate_card_width: Pixels,
    pub candidate_thumbnail_height: Pixels,
    pub project_table_row_height: Pixels,
}

impl Default for LayoutTokens {
    fn default() -> Self {
        PRECISION_LAYOUT
    }
}

#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub struct RadiusTokens {
    pub xs: Pixels,
    pub sm: Pixels,
    pub md: Pixels,
    pub lg: Pixels,
    pub full: Pixels,
    pub panel: Pixels,
    pub overlay: Pixels,
    pub card: Pixels,
}

impl Default for RadiusTokens {
    fn default() -> Self {
        PRECISION.radius.clone()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BorderTokens {
    pub width: Pixels,
    pub divider_width: Pixels,
    pub control_width: Pixels,
    pub panel_outline: Pixels,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpaceTokens {
    pub panel_gap: Pixels,
    pub panel_inset: Pixels,
    pub panel_padding: Pixels,
    pub section_gap: Pixels,
    pub control_height: Pixels,
    pub control_padding_x: Pixels,
    pub control_gap: Pixels,
    pub node_padding: Pixels,
    pub row_height: Pixels,
    pub field_label_gap: Pixels,
    pub field_detail_gap: Pixels,
    pub field_gap: Pixels,
    pub row_padding_y: Pixels,
}

#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub struct DialogTokens {
    pub header_padding_x: Pixels,
    pub header_padding_y: Pixels,
    pub body_padding: Pixels,
    pub footer_padding_x: Pixels,
    pub footer_padding_y: Pixels,
    pub action_gap: Pixels,
    pub alert_padding: Pixels,
    pub alert_gap: Pixels,
}

impl Default for DialogTokens {
    fn default() -> Self {
        PRECISION_DIALOG
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FontTokens {
    pub size_sm: Pixels,
    pub size_md: Pixels,
    pub size_lg: Pixels,
    pub family: &'static str,
    pub mono_family: &'static str,
}

#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub struct ElevationTokens {
    pub panel_blur: Pixels,
    pub panel_y: Pixels,
    pub panel_spread: Pixels,
    pub popover_blur: Pixels,
    pub popover_y: Pixels,
    pub popover_spread: Pixels,
    pub overlay_blur: Pixels,
    pub overlay_y: Pixels,
    pub overlay_spread: Pixels,
    pub node_blur: Pixels,
    pub node_y: Pixels,
    pub control_blur: Pixels,
    pub control_y: Pixels,
}

impl Default for ElevationTokens {
    fn default() -> Self {
        PRECISION.elevation.clone()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HighlightTokens {
    pub offset_y: Pixels,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MaterialTokens {
    pub backdrop_blur: Pixels,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CanvasStyleTokens {
    pub grid_size: Pixels,
    pub grid_dot: Pixels,
    pub edge_width: Pixels,
    pub edge_active_width: Pixels,
    pub edge_quiet_width: Pixels,
    pub edge_quiet_strength: f32,
    pub edge_dimmed_strength: f32,
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SizeMetrics {
    pub button_height: Pixels,
    pub input_height: Pixels,
    pub text: Pixels,
    pub button_text: Pixels,
    pub button_padding_x: Pixels,
    pub input_padding_x: Pixels,
    pub gap: Pixels,
    pub icon: Pixels,
    pub switch_width: Pixels,
    pub switch_height: Pixels,
    pub checkbox: Pixels,
    pub tag_text: Pixels,
    pub tag_padding_x: Pixels,
    pub list_row_height: Pixels,
    pub table_row_height: Pixels,
    pub tab_height: Pixels,
    pub tab_underline_height: Pixels,
}

const MEDIUM_METRICS: SizeMetrics = SizeMetrics {
    button_height: px(32.),
    input_height: px(32.),
    text: px(14.),
    button_text: px(14.),
    button_padding_x: px(10.),
    input_padding_x: px(10.),
    gap: px(8.),
    icon: px(16.),
    switch_width: px(36.),
    switch_height: px(20.),
    checkbox: px(16.),
    tag_text: px(12.),
    tag_padding_x: px(8.),
    list_row_height: px(32.),
    table_row_height: px(32.),
    tab_height: px(32.),
    tab_underline_height: px(36.),
};

const SMALL_METRICS: SizeMetrics = SizeMetrics {
    button_height: px(28.),
    input_height: px(28.),
    text: px(13.),
    button_text: px(13.),
    button_padding_x: px(10.),
    input_padding_x: px(10.),
    gap: px(6.),
    icon: px(14.),
    switch_width: px(28.),
    switch_height: px(16.),
    checkbox: px(14.),
    tag_text: px(10.),
    tag_padding_x: px(6.),
    list_row_height: px(28.),
    table_row_height: px(32.),
    tab_height: px(28.),
    tab_underline_height: px(30.),
};

impl Default for SizeMetrics {
    fn default() -> Self {
        MEDIUM_METRICS
    }
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TypographyRole {
    PageTitle,
    ModalTitle,
    SectionTitle,
    PanelTitle,
    #[default]
    Control,
    Button,
    Multiline,
    Navigation,
    Caption,
    FieldLabel,
    Eyebrow,
    Tag,
    Shortcut,
    Metadata,
    Code,
    Display,
    Body,
    Hero,
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TypographyMetrics {
    pub family: &'static str,
    pub size: Pixels,
    pub line_height: Pixels,
    pub weight: FontWeight,
}

impl Default for TypographyMetrics {
    fn default() -> Self {
        TACTILE.typography(TypographyRole::Control, Size::Medium)
    }
}

impl StyleTokens {
    pub const fn focus_ring_width(&self) -> Pixels {
        px(2.)
    }

    pub const fn disabled_opacity(&self) -> f32 {
        0.45
    }

    pub fn size_metrics(&self, size: Size) -> SizeMetrics {
        match size {
            Size::XSmall => SizeMetrics {
                button_height: px(20.),
                input_height: px(20.),
                text: px(12.),
                button_text: px(12.),
                button_padding_x: px(4.),
                input_padding_x: px(4.),
                gap: px(4.),
                icon: px(12.),
                checkbox: px(12.),
                list_row_height: px(20.),
                table_row_height: px(26.),
                tab_height: px(20.),
                tab_underline_height: px(26.),
                ..SMALL_METRICS
            },
            Size::Small => SMALL_METRICS,
            Size::Medium => MEDIUM_METRICS,
            Size::Large => SizeMetrics {
                button_height: px(32.),
                input_height: px(44.),
                text: px(16.),
                button_text: px(16.),
                button_padding_x: px(12.),
                input_padding_x: px(12.),
                gap: px(8.),
                icon: px(18.),
                switch_width: px(44.),
                switch_height: px(24.),
                checkbox: px(18.),
                tag_text: px(14.),
                tag_padding_x: px(10.),
                list_row_height: px(40.),
                table_row_height: px(40.),
                tab_height: px(36.),
                tab_underline_height: px(44.),
            },
            Size::Size(length) => SizeMetrics {
                button_height: length,
                text: length * 0.875,
                button_text: px(16.),
                button_padding_x: length * 0.2,
                input_padding_x: size.input_px(),
                icon: length * 0.75,
                list_row_height: length,
                table_row_height: size.table_row_height(),
                ..SMALL_METRICS
            },
        }
    }

    pub fn typography(&self, role: TypographyRole, size: Size) -> TypographyMetrics {
        use TypographyRole::*;

        let metrics = self.size_metrics(size);
        let control_line_height = match size {
            Size::XSmall => px(17.),
            Size::Small | Size::Medium => px(20.),
            Size::Large => px(22.),
            Size::Size(_) => metrics.text * 1.4,
        };
        let (font_size, line_height, weight) = match role {
            Display => (px(32.), px(40.), FontWeight::SEMIBOLD),
            Body => (px(13.), px(21.), FontWeight::NORMAL),
            Hero => (px(40.), px(48.), FontWeight::SEMIBOLD),
            PageTitle => (px(26.), px(36.), FontWeight::SEMIBOLD),
            ModalTitle => (px(16.), px(22.), FontWeight::SEMIBOLD),
            SectionTitle => (self.font.size_lg, px(22.), FontWeight::SEMIBOLD),
            PanelTitle => (self.font.size_md, px(20.), FontWeight::SEMIBOLD),
            Control => (metrics.text, control_line_height, FontWeight::NORMAL),
            Button => (
                metrics.button_text,
                match size {
                    Size::Size(_) => px(22.),
                    Size::XSmall | Size::Small | Size::Medium | Size::Large => control_line_height,
                },
                FontWeight::MEDIUM,
            ),
            Multiline => (self.font.size_md, px(23.), FontWeight::NORMAL),
            Navigation => (px(13.), px(20.), FontWeight::NORMAL),
            Caption => (self.font.size_sm, px(18.), FontWeight::NORMAL),
            FieldLabel => (self.font.size_sm, px(18.), FontWeight::MEDIUM),
            Eyebrow => (px(11.), px(16.), FontWeight::MEDIUM),
            Tag => (
                metrics.tag_text,
                match size {
                    Size::XSmall | Size::Small | Size::Size(_) => px(14.),
                    Size::Medium => px(17.),
                    Size::Large => px(20.),
                },
                FontWeight::MEDIUM,
            ),
            Shortcut | Metadata | Code => {
                let (font_size, line_height) = match size {
                    Size::XSmall => (px(10.), px(13.)),
                    Size::Small | Size::Size(_) => (px(11.), px(16.)),
                    Size::Medium => (px(12.), px(18.)),
                    Size::Large => (px(14.), px(20.)),
                };
                (font_size, line_height, FontWeight::NORMAL)
            }
        };
        TypographyMetrics {
            family: match role {
                Shortcut | Metadata | Code => self.font.mono_family,
                PageTitle | ModalTitle | SectionTitle | PanelTitle | Control | Button
                | Multiline | Navigation | Caption | FieldLabel | Eyebrow | Tag | Display
                | Body | Hero => self.font.family,
            },
            size: font_size,
            line_height,
            weight,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DialogTokens, StyleTheme, StyleTokens, TypographyRole};
    use gpui_kit::component::Size;
    use gpui_kit::{FontWeight, px};

    #[test]
    fn size_metrics_match_spec_for_both_styles() {
        for style in [StyleTheme::Precision, StyleTheme::Tactile] {
            let style = StyleTokens::for_style(style);
            assert_eq!(style.focus_ring_width(), px(2.));
            assert_eq!(style.disabled_opacity(), 0.45);
            for (size, expected) in [
                (
                    Size::XSmall,
                    [
                        20., 20., 12., 12., 4., 4., 4., 12., 28., 16., 12., 10., 6., 20., 26., 20.,
                        26.,
                    ],
                ),
                (
                    Size::Small,
                    [
                        28., 28., 13., 13., 10., 10., 6., 14., 28., 16., 14., 10., 6., 28., 32.,
                        28., 30.,
                    ],
                ),
                (
                    Size::Medium,
                    [
                        32., 32., 14., 14., 10., 10., 8., 16., 36., 20., 16., 12., 8., 32., 32.,
                        32., 36.,
                    ],
                ),
                (
                    Size::Large,
                    [
                        32., 44., 16., 16., 12., 12., 8., 18., 44., 24., 18., 14., 10., 40., 40.,
                        36., 44.,
                    ],
                ),
            ] {
                let metrics = style.size_metrics(size);
                assert_eq!(
                    [
                        metrics.button_height,
                        metrics.input_height,
                        metrics.text,
                        metrics.button_text,
                        metrics.button_padding_x,
                        metrics.input_padding_x,
                        metrics.gap,
                        metrics.icon,
                        metrics.switch_width,
                        metrics.switch_height,
                        metrics.checkbox,
                        metrics.tag_text,
                        metrics.tag_padding_x,
                        metrics.list_row_height,
                        metrics.table_row_height,
                        metrics.tab_height,
                        metrics.tab_underline_height,
                    ],
                    expected.map(px),
                    "{size:?}",
                );
            }
        }
    }

    #[test]
    fn document_and_inspector_layout_tokens_match_precision_for_both_styles() {
        let expected = [px(40.), px(16.), px(20.), px(320.)];
        for style in [StyleTheme::Precision, StyleTheme::Tactile] {
            let layout = StyleTokens::for_style(style).layout;
            assert_eq!(
                [
                    layout.editor_padding_y,
                    layout.inspector_padding,
                    layout.field_group_gap,
                    layout.popover_width,
                ],
                expected,
                "{style:?}"
            );
        }
    }

    #[test]
    fn creative_studio_and_template_preview_tokens_match_precision_for_both_styles() {
        let expected = [px(460.), px(380.)];
        for style in [StyleTheme::Precision, StyleTheme::Tactile] {
            let layout = StyleTokens::for_style(style).layout;
            assert_eq!(
                [layout.creative_studio_width, layout.template_preview_width],
                expected,
                "{style:?}"
            );
        }
    }

    #[test]
    fn default_size_spacing_dialog_and_layout_tokens_match_spec() {
        let expected_space = [
            [
                0., 0., 16., 16., 32., 10., 8., 12., 32., 6., 4., 12., 10.,
            ],
            [
                8., 8., 16., 16., 32., 10., 8., 14., 32., 6., 4., 12., 10.,
            ],
        ];
        let expected_dialog = [16., 12., 16., 16., 12., 8., 20., 14.].map(px);
        let expected_layout = [
            44., 14., 12., 36., 8., 4., 24., 10., 16., 44., 12., 8., 44., 4., 2., 166., 56.,
            192., 64., 120., 160., 128., 192., 480., 240., 124., 44.,
        ]
        .map(px);
        for (style, expected_space) in [StyleTheme::Precision, StyleTheme::Tactile]
            .into_iter()
            .zip(expected_space)
        {
            let tokens = StyleTokens::for_style(style);
            assert_eq!(tokens.default_size, Size::Medium, "{style:?}");
            assert_eq!(
                [
                    tokens.space.panel_gap,
                    tokens.space.panel_inset,
                    tokens.space.panel_padding,
                    tokens.space.section_gap,
                    tokens.space.control_height,
                    tokens.space.control_padding_x,
                    tokens.space.control_gap,
                    tokens.space.node_padding,
                    tokens.space.row_height,
                    tokens.space.field_label_gap,
                    tokens.space.field_detail_gap,
                    tokens.space.field_gap,
                    tokens.space.row_padding_y,
                ],
                expected_space.map(px),
                "{style:?}"
            );
            assert_eq!(
                [
                    tokens.dialog.header_padding_x,
                    tokens.dialog.header_padding_y,
                    tokens.dialog.body_padding,
                    tokens.dialog.footer_padding_x,
                    tokens.dialog.footer_padding_y,
                    tokens.dialog.action_gap,
                    tokens.dialog.alert_padding,
                    tokens.dialog.alert_gap,
                ],
                expected_dialog,
                "{style:?}"
            );
            assert_eq!(tokens.dialog, DialogTokens::default(), "{style:?}");
            let layout = tokens.layout;
            assert_eq!(
                [
                    layout.workspace_top_bar_height,
                    layout.workspace_top_bar_padding_x,
                    layout.workspace_top_bar_gap,
                    layout.workspace_tab_strip_height,
                    layout.workspace_tab_strip_padding_x,
                    layout.workspace_tab_strip_gap,
                    layout.workspace_status_bar_height,
                    layout.workspace_status_bar_padding_x,
                    layout.workspace_status_bar_gap,
                    layout.panel_header_height,
                    layout.panel_header_padding_x,
                    layout.panel_header_gap,
                    layout.floating_toolbar_height,
                    layout.floating_toolbar_padding_x,
                    layout.floating_toolbar_gap,
                    layout.zoom_bar_min_width,
                    layout.form_actions_height,
                    layout.settings_slider_width,
                    layout.settings_value_width,
                    layout.accent_input_width,
                    layout.instructions_textarea_height,
                    layout.memory_textarea_height,
                    layout.developer_prompt_height,
                    layout.about_description_max_width,
                    layout.candidate_card_width,
                    layout.candidate_thumbnail_height,
                    layout.project_table_row_height,
                ],
                expected_layout,
                "{style:?}"
            );
        }
        assert_eq!(
            StyleTokens::for_style(StyleTheme::Precision).layout.canvas_edge_margin,
            px(12.)
        );
        assert_eq!(
            StyleTokens::for_style(StyleTheme::Tactile).layout.canvas_edge_margin,
            px(16.)
        );
    }

    #[test]
    fn typography_roles_match_spec() {
        use TypographyRole::*;

        let style = StyleTokens::for_style(StyleTheme::Precision);
        for (role, size, weight) in [
            (Display, [32., 40.], FontWeight::SEMIBOLD),
            (Body, [13., 21.], FontWeight::NORMAL),
            (Hero, [40., 48.], FontWeight::SEMIBOLD),
            (PageTitle, [26., 36.], FontWeight::SEMIBOLD),
            (ModalTitle, [16., 22.], FontWeight::SEMIBOLD),
            (SectionTitle, [16., 22.], FontWeight::SEMIBOLD),
            (PanelTitle, [14., 20.], FontWeight::SEMIBOLD),
            (Multiline, [14., 23.], FontWeight::NORMAL),
            (Navigation, [13., 20.], FontWeight::NORMAL),
            (Caption, [12., 18.], FontWeight::NORMAL),
            (FieldLabel, [12., 18.], FontWeight::MEDIUM),
            (Eyebrow, [11., 16.], FontWeight::MEDIUM),
        ] {
            let metrics = style.typography(role, style.default_size);
            assert_eq!(metrics.family, style.font.family);
            assert_eq!([metrics.size, metrics.line_height], size.map(px));
            assert_eq!(metrics.weight, weight);
        }
        for (size, control, tag, mono, shortcut) in [
            (Size::XSmall, [12., 17.], [10., 14.], [10., 13.], [10., 13.]),
            (Size::Small, [13., 20.], [10., 14.], [11., 16.], [11., 16.]),
            (Size::Medium, [14., 20.], [12., 17.], [12., 18.], [12., 18.]),
            (Size::Large, [16., 22.], [14., 20.], [14., 20.], [14., 20.]),
        ] {
            for (role, expected, weight, family) in [
                (Control, control, FontWeight::NORMAL, style.font.family),
                (Button, control, FontWeight::MEDIUM, style.font.family),
                (Tag, tag, FontWeight::MEDIUM, style.font.family),
                (Metadata, mono, FontWeight::NORMAL, style.font.mono_family),
                (Code, mono, FontWeight::NORMAL, style.font.mono_family),
                (Shortcut, shortcut, FontWeight::NORMAL, style.font.mono_family),
            ] {
                let metrics = style.typography(role, size);
                assert_eq!(metrics.family, family);
                assert_eq!([metrics.size, metrics.line_height], expected.map(px));
                assert_eq!(metrics.weight, weight);
            }
        }
    }
}
