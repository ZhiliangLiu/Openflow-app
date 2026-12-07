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
        xs: px(0.),
        sm: px(0.),
        md: px(0.),
        lg: px(0.),
        full: px(0.),
        panel: px(0.),
    },
    border: BorderTokens {
        width: px(0.),
        divider_width: px(0.),
        control_width: px(0.),
        panel_outline: px(0.),
    },
    space: SpaceTokens {
        panel_gap: px(0.),
        panel_inset: px(0.),
        panel_padding: px(0.),
        section_gap: px(0.),
        control_height: px(0.),
        control_padding_x: px(0.),
        control_gap: px(0.),
        node_padding: px(0.),
        row_height: px(0.),
    },
    font: FontTokens {
        size_sm: px(0.),
        size_md: px(0.),
        size_lg: px(0.),
    },
    elevation: ElevationTokens {
        panel_blur: px(0.),
        panel_y: px(0.),
        panel_spread: px(0.),
        popover_blur: px(0.),
        popover_y: px(0.),
        popover_spread: px(0.),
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
        grid_size: px(0.),
        grid_dot: px(0.),
        edge_width: px(0.),
        edge_active_width: px(0.),
    },
};

static TACTILE: StyleTokens = StyleTokens {
    default_size: Size::Medium,
    radius: RadiusTokens {
        xs: px(0.),
        sm: px(0.),
        md: px(0.),
        lg: px(0.),
        full: px(0.),
        panel: px(0.),
    },
    border: BorderTokens {
        width: px(0.),
        divider_width: px(0.),
        control_width: px(0.),
        panel_outline: px(0.),
    },
    space: SpaceTokens {
        panel_gap: px(0.),
        panel_inset: px(0.),
        panel_padding: px(0.),
        section_gap: px(0.),
        control_height: px(0.),
        control_padding_x: px(0.),
        control_gap: px(0.),
        node_padding: px(0.),
        row_height: px(0.),
    },
    font: FontTokens {
        size_sm: px(0.),
        size_md: px(0.),
        size_lg: px(0.),
    },
    elevation: ElevationTokens {
        panel_blur: px(0.),
        panel_y: px(0.),
        panel_spread: px(0.),
        popover_blur: px(0.),
        popover_y: px(0.),
        popover_spread: px(0.),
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
        grid_size: px(0.),
        grid_dot: px(0.),
        edge_width: px(0.),
        edge_active_width: px(0.),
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
