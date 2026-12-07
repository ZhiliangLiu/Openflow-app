use crate::contracts::{GraphEdge, GraphNode};

pub struct GraphData {
    placeholder: (),
}

impl GraphData {
    pub fn new(_nodes: Vec<GraphNode>, _edges: Vec<GraphEdge>) -> Self {
        Self { placeholder: () }
    }

    pub fn replace(&mut self, _nodes: Vec<GraphNode>, _edges: Vec<GraphEdge>) {}
}
