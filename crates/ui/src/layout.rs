use gpui_kit::{Pixels, px};

const COMPACT_MAX_WIDTH: f32 = 1100.0;
const WIDE_MIN_WIDTH: f32 = 1600.0;
const ULTRA_MIN_WIDTH: f32 = 2400.0;
const SHORT_MAX_HEIGHT: f32 = 760.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowClass {
    Compact,
    Regular,
    Wide,
    Ultra,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeightClass {
    Short,
    Regular,
}

impl WindowClass {
    pub fn from_width(width: Pixels) -> Self {
        if width < px(COMPACT_MAX_WIDTH) {
            WindowClass::Compact
        } else if width < px(WIDE_MIN_WIDTH) {
            WindowClass::Regular
        } else if width < px(ULTRA_MIN_WIDTH) {
            WindowClass::Wide
        } else {
            WindowClass::Ultra
        }
    }
}

impl HeightClass {
    pub fn from_height(height: Pixels) -> Self {
        if height < px(SHORT_MAX_HEIGHT) {
            HeightClass::Short
        } else {
            HeightClass::Regular
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn width_classes_follow_the_window_thresholds() {
        assert_eq!(WindowClass::from_width(px(0.0)), WindowClass::Compact);
        assert_eq!(WindowClass::from_width(px(1099.0)), WindowClass::Compact);
        assert_eq!(WindowClass::from_width(px(1100.0)), WindowClass::Regular);
        assert_eq!(WindowClass::from_width(px(1599.0)), WindowClass::Regular);
        assert_eq!(WindowClass::from_width(px(1600.0)), WindowClass::Wide);
        assert_eq!(WindowClass::from_width(px(2399.0)), WindowClass::Wide);
        assert_eq!(WindowClass::from_width(px(2400.0)), WindowClass::Ultra);
    }

    #[test]
    fn height_classes_follow_the_short_threshold() {
        assert_eq!(HeightClass::from_height(px(0.0)), HeightClass::Short);
        assert_eq!(HeightClass::from_height(px(759.0)), HeightClass::Short);
        assert_eq!(HeightClass::from_height(px(760.0)), HeightClass::Regular);
    }
}
