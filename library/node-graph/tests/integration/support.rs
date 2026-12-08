use std::fmt;
use std::sync::Arc;
use std::sync::LazyLock;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use node_graph::EdgeId;
use node_graph::EdgeStyle;
use node_graph::GraphEdge;
use node_graph::GraphNode;
use node_graph::GraphPort;
use node_graph::NodeId;
use node_graph::Point;
use node_graph::PortDirection;
use node_graph::PortId;
use node_graph::PortRef;
use node_graph::PortSide;
use node_graph::Size;
use tracing::Dispatch;
use tracing::Event;
use tracing::Level;
use tracing::Metadata;
use tracing::field::Field;
use tracing::field::Visit;
use tracing::level_filters::LevelFilter;
use tracing::span::Attributes;
use tracing::span::Id;
use tracing::span::Record;
use tracing::subscriber::NoSubscriber;
use tracing::subscriber::Subscriber;

#[derive(Clone, Debug)]
pub struct RecordedEvent {
    pub level: Level,
    pub message: String,
    pub fields: Vec<(String, String)>,
}

pub fn capture<R>(run: impl FnOnce() -> R) -> (R, Vec<RecordedEvent>) {
    static UNCAPTURED_DISPATCH: LazyLock<Dispatch> =
        LazyLock::new(|| Dispatch::new(NoSubscriber::default()));
    LazyLock::force(&UNCAPTURED_DISPATCH);
    let subscriber = RecordingSubscriber::default();
    let events = subscriber.events.clone();
    let result = tracing::subscriber::with_default(subscriber, run);
    let events = events
        .lock()
        .map(|events| events.clone())
        .unwrap_or_default();
    (result, events)
}

pub fn count(events: &[RecordedEvent], message: &str) -> usize {
    events
        .iter()
        .filter(|event| event.message == message)
        .count()
}

pub fn grid_graph(
    columns: usize,
    rows: usize,
    spacing: f32,
    size: Option<Size>,
) -> (Vec<GraphNode>, Vec<GraphEdge>) {
    let offset = size.map_or(0.0, |size| size.height / 2.0);
    let mut nodes = Vec::with_capacity(columns * rows);
    let mut edges = Vec::new();
    for row in 0..rows {
        for column in 0..columns {
            let id = NodeId::new(format!("n-{row}-{column}"));
            let mut input = GraphPort::default();
            input.id = PortId::new("in");
            input.side = PortSide::Left;
            input.direction = PortDirection::Input;
            input.offset = offset;
            let mut output = GraphPort::default();
            output.id = PortId::new("out");
            output.side = PortSide::Right;
            output.direction = PortDirection::Output;
            output.offset = offset;
            let mut node = GraphNode::default();
            node.id = id.clone();
            node.position = Point::new(column as f32 * spacing, row as f32 * spacing);
            node.size = size;
            node.layer = 0;
            node.ports = vec![input, output];
            node.resizable = false;
            node.draggable = true;
            nodes.push(node);
            if column + 1 < columns {
                let mut edge = GraphEdge::default();
                edge.id = EdgeId::new(format!("e-{row}-{column}"));
                let mut from = PortRef::default();
                from.node = id;
                from.port = PortId::new("out");
                let mut to = PortRef::default();
                to.node = NodeId::new(format!("n-{row}-{}", column + 1));
                to.port = PortId::new("in");
                edge.from = from;
                edge.to = to;
                edge.style = EdgeStyle::Bezier;
                edges.push(edge);
            }
        }
    }
    (nodes, edges)
}

#[derive(Clone, Default)]
struct RecordingSubscriber {
    events: Arc<Mutex<Vec<RecordedEvent>>>,
    next_span: Arc<AtomicU64>,
}

impl Subscriber for RecordingSubscriber {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        true
    }

    fn max_level_hint(&self) -> Option<LevelFilter> {
        Some(LevelFilter::TRACE)
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(self.next_span.fetch_add(1, Ordering::Relaxed))
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut visitor = FieldVisitor::default();
        event.record(&mut visitor);
        if let Ok(mut events) = self.events.lock() {
            events.push(RecordedEvent {
                level: *event.metadata().level(),
                message: visitor.message,
                fields: visitor.fields,
            });
        }
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

#[derive(Default)]
struct FieldVisitor {
    message: String,
    fields: Vec<(String, String)>,
}

impl FieldVisitor {
    fn push(&mut self, name: &str, value: String) {
        if name == "message" {
            self.message = value;
        } else {
            self.fields.push((name.to_string(), value));
        }
    }
}

impl Visit for FieldVisitor {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.push(field.name(), value.to_string());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.push(field.name(), format!("{value:?}"));
    }
}
