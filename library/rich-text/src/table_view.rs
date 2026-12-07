use gpui_kit::base::text::editor_host::RenderContext;
use gpui_kit::{AnyElement, App, IntoElement, Window, div};

use crate::document::{BlockId, TableGrid};

pub(crate) fn render_table(
    _grid: &TableGrid,
    _block: BlockId,
    _selected_leaves: &[u32],
    _render_context: &RenderContext,
    _window: &mut Window,
    _cx: &mut App,
) -> AnyElement {
    div().into_any_element()
}
