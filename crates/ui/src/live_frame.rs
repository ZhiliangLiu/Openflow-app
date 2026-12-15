use std::sync::Arc;

use gpui_kit::*;

pub struct LiveFrameSurface {
    generation: u64,
}

impl LiveFrameSurface {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self { generation: 0 }
    }

    pub fn reset(
        &mut self,
        _keep_current: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> u64 {
        self.generation = self.generation.saturating_add(1);
        self.generation
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "frame upload keeps the pixel payload in one call"
    )]
    pub fn submit(
        &mut self,
        generation: u64,
        _sequence: u64,
        width: u32,
        height: u32,
        rgba8: Arc<[u8]>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> bool {
        if generation != self.generation || width == 0 || height == 0 {
            return false;
        }
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4));
        expected == Some(rgba8.len())
    }
}
