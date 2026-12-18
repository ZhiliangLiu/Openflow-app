use gpui_kit::{Pixels, px};

pub mod candidate_strip;
pub mod inline_prompt;
pub mod nodes;
pub mod perf;
pub mod run_bar;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CanvasInsets {
    left: Pixels,
    right: Pixels,
}

impl CanvasInsets {
    pub fn new(left: Pixels, right: Pixels) -> Self {
        Self {
            left: sanitize(left),
            right: sanitize(right),
        }
    }

    pub fn left(self) -> Pixels {
        self.left
    }

    pub fn right(self) -> Pixels {
        self.right
    }

    pub fn visible_range(self, width: f32) -> (f32, f32) {
        let width = if width.is_finite() {
            width.max(0.0)
        } else {
            0.0
        };
        let left = f32::from(self.left).min(width);
        let right = f32::from(self.right).min((width - left).max(0.0));
        (left, (width - left - right).max(0.0))
    }

    pub fn visible_width(self, width: f32) -> f32 {
        self.visible_range(width).1
    }
}

fn sanitize(value: Pixels) -> Pixels {
    let value = f32::from(value);
    if value.is_finite() {
        px(value.max(0.0))
    } else {
        px(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_insets_clamp_to_surface_width_and_reject_invalid_values() {
        assert_eq!(
            CanvasInsets::new(px(200.0), px(300.0)).visible_range(1000.0),
            (200.0, 500.0)
        );
        assert_eq!(
            CanvasInsets::new(px(600.0), px(500.0)).visible_range(800.0),
            (600.0, 0.0)
        );
        assert_eq!(
            CanvasInsets::new(px(10.0), px(10.0)).visible_range(f32::NAN),
            (0.0, 0.0)
        );
        let invalid = CanvasInsets::new(px(f32::NAN), px(f32::INFINITY));
        assert_eq!(invalid.left(), px(0.0));
        assert_eq!(invalid.right(), px(0.0));
        let negative = CanvasInsets::new(px(-20.0), px(-10.0));
        assert_eq!(negative.left(), px(0.0));
        assert_eq!(negative.right(), px(0.0));
        let valid = CanvasInsets::new(px(24.0), px(16.0));
        assert_eq!(valid.left(), px(24.0));
        assert_eq!(valid.right(), px(16.0));
    }
}
