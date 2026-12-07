use gpui_kit::Pixels;
use gpui_kit::component::Size;
use gpui_kit::px;
use serde::Deserialize;
use serde::Serialize;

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
    default_size: Size::Small,
    radius: RadiusTokens {
        xs: px(2.),
        sm: px(4.),
        md: px(6.),
        lg: px(6.),
        full: px(999.),
        panel: px(0.),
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
        panel_padding: px(12.),
        section_gap: px(12.),
        control_height: px(24.),
        control_padding_x: px(8.),
        control_gap: px(4.),
        node_padding: px(10.),
        row_height: px(24.),
    },
    font: FontTokens {
        size_sm: px(12.),
        size_md: px(14.),
        size_lg: px(16.),
    },
    elevation: ElevationTokens {
        panel_blur: px(0.),
        panel_y: px(0.),
        panel_spread: px(0.),
        popover_blur: px(16.),
        popover_y: px(4.),
        popover_spread: px(-4.),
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
    },
};

static TACTILE: StyleTokens = StyleTokens {
    default_size: Size::Medium,
    radius: RadiusTokens {
        xs: px(6.),
        sm: px(8.),
        md: px(10.),
        lg: px(14.),
        full: px(999.),
        panel: px(14.),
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
    },
    font: FontTokens {
        size_sm: px(12.),
        size_md: px(14.),
        size_lg: px(16.),
    },
    elevation: ElevationTokens {
        panel_blur: px(24.),
        panel_y: px(8.),
        panel_spread: px(-4.),
        popover_blur: px(40.),
        popover_y: px(16.),
        popover_spread: px(-8.),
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
    },
};

#[derive(Clone, Debug, PartialEq)]
pub struct StyleTokens {
    pub default_size: Size,
    pub radius: RadiusTokens,
    pub border: BorderTokens,
    pub space: SpaceTokens,
    pub font: FontTokens,
    pub elevation: ElevationTokens,
    pub highlight: HighlightTokens,
    pub material: MaterialTokens,
    pub canvas: CanvasStyleTokens,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RadiusTokens {
    pub xs: Pixels,
    pub sm: Pixels,
    pub md: Pixels,
    pub lg: Pixels,
    pub full: Pixels,
    pub panel: Pixels,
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
}

#[derive(Clone, Debug, PartialEq)]
pub struct FontTokens {
    pub size_sm: Pixels,
    pub size_md: Pixels,
    pub size_lg: Pixels,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ElevationTokens {
    pub panel_blur: Pixels,
    pub panel_y: Pixels,
    pub panel_spread: Pixels,
    pub popover_blur: Pixels,
    pub popover_y: Pixels,
    pub popover_spread: Pixels,
    pub node_blur: Pixels,
    pub node_y: Pixels,
    pub control_blur: Pixels,
    pub control_y: Pixels,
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
}
