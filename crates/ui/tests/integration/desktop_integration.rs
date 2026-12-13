use gpui_kit::{Bounds, point, px, size};
use ui::shell::menu_and_window::{clamp_window_bounds, drain_protocol_urls, enqueue_protocol_urls};
use ui::state::WindowGeometryState;

#[test]
fn clamps_offscreen_window_to_display() {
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
fn protocol_queue_is_bounded() {
    enqueue_protocol_urls(
        (0..30)
            .map(|index| format!("openflow://x/{index}"))
            .collect(),
    );
    let drained = drain_protocol_urls();
    assert_eq!(drained.len(), 20);
}
