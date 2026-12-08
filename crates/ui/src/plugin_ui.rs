use gpui_kit::*;

pub const MAX_UI_TREE_NODES: usize = 512;
pub const MAX_UI_TREE_DEPTH: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiTreeValidationError {
    TooManyNodes,
    TooDeep,
    InvalidComponent,
}

pub fn validate_and_render_ui_tree(
    tree: &serde_json::Value,
    _on_event: impl Fn(serde_json::Value, &mut Window, &mut App) + 'static,
    _window: &mut Window,
    _cx: &mut App,
) -> Result<AnyElement, UiTreeValidationError> {
    let depth = tree_depth(tree);
    if depth > MAX_UI_TREE_DEPTH {
        return Err(UiTreeValidationError::TooDeep);
    }
    if node_count(tree) > MAX_UI_TREE_NODES {
        return Err(UiTreeValidationError::TooManyNodes);
    }
    Ok(div().into_any_element())
}

fn node_count(value: &serde_json::Value) -> usize {
    match value {
        serde_json::Value::Array(items) => items.iter().map(node_count).sum(),
        serde_json::Value::Object(object) => 1 + object.values().map(node_count).sum::<usize>(),
        _ => 1,
    }
}

fn tree_depth(value: &serde_json::Value) -> usize {
    match value {
        serde_json::Value::Array(items) => items.iter().map(tree_depth).max().unwrap_or(0) + 1,
        serde_json::Value::Object(object) => object.values().map(tree_depth).max().unwrap_or(0) + 1,
        _ => 1,
    }
}
