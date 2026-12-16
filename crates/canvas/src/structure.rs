use std::collections::HashSet;

use crate::document::NodeId;

pub(crate) fn selection_roots_v2(selection: &[NodeId]) -> Vec<NodeId> {
    let mut seen = HashSet::with_capacity(selection.len());
    selection
        .iter()
        .filter(|id| seen.insert((*id).clone()))
        .cloned()
        .collect()
}
