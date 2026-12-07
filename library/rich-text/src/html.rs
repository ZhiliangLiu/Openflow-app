use markup5ever_rcdom::Handle;

use crate::contracts::EditError;
use crate::document::{BlockContent, Leaf};

pub(crate) fn parse_legacy_block(_raw: &str) -> Option<BlockContent> {
    None
}

pub(crate) fn write_html_block(_content: &BlockContent) -> Result<String, EditError> {
    Err(EditError::UnsupportedStructure)
}

pub(crate) fn parse_fragment_nodes(_raw: &str) -> Result<Vec<Handle>, EditError> {
    Ok(Vec::new())
}

pub(crate) fn leaf_from_element(_element: &Handle) -> Option<Leaf> {
    None
}

pub(crate) fn write_leaf_html(_leaf: &Leaf) -> String {
    String::new()
}

pub(crate) fn escape_text(_value: &str) -> String {
    String::new()
}

pub(crate) fn escape_attribute(_value: &str) -> String {
    String::new()
}
