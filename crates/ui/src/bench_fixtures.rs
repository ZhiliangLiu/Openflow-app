use std::sync::Arc;

use app::{AgentEvent, AssetType, CanvasDocument, MessagePart, SessionMessage, SessionMessageRole};
use serde_json::json;

use crate::design::media::frame::{MediaItem, MediaMetadata, MediaSource};

pub const SNAPSHOT_MEDIA_WIDTH: u32 = 320;
pub const SNAPSHOT_MEDIA_HEIGHT: u32 = 200;

pub fn generated_png(seed: u64, width: u32, height: u32) -> Arc<[u8]> {
    let palette: [[u8; 3]; 5] = [
        [42, 56, 84],
        [52, 90, 128],
        [96, 68, 138],
        [146, 94, 62],
        [58, 116, 100],
    ];
    let image = image::RgbaImage::from_fn(width, height, |x, y| {
        let band = ((x + (seed as u32).wrapping_mul(11)) / 14) % palette.len() as u32;
        let base = palette[band as usize];
        let tint = ((y + (seed as u32).wrapping_mul(3)) % 28) as u8;
        image::Rgba([
            base[0].saturating_add(tint),
            base[1].saturating_add(tint / 2),
            base[2].saturating_add(tint / 3),
            255,
        ])
    });
    let mut bytes = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut bytes);
    if let Err(error) = image::ImageEncoder::write_image(
        encoder,
        image.as_raw(),
        width,
        height,
        image::ExtendedColorType::Rgba8,
    ) {
        logging::warn!(reason = ?error, "snapshot image fixture failed");
        return Arc::from(Vec::new());
    }
    Arc::from(bytes)
}

pub fn snapshot_wav(seconds: u32) -> Vec<u8> {
    let sample_rate = 8_000u32;
    let samples = sample_rate.saturating_mul(seconds).max(1);
    let data_length = samples.saturating_mul(2);
    let mut bytes = Vec::with_capacity(44 + data_length as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_length).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&sample_rate.to_le_bytes());
    bytes.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_length.to_le_bytes());
    for index in 0..samples {
        let phase = index as f32 * 440. * std::f32::consts::TAU / sample_rate as f32;
        let sample = (phase.sin() * 0.2 * f32::from(i16::MAX)) as i16;
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    bytes
}

pub fn snapshot_video_bytes() -> Vec<u8> {
    let mut bytes = Vec::with_capacity(2_048);
    bytes.extend_from_slice(&[0x1a, 0x45, 0xdf, 0xa3]);
    let mut state = 0x9e37_79b9u32;
    while bytes.len() < 2_048 {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        bytes.extend_from_slice(&state.to_be_bytes());
    }
    bytes
}

pub fn snapshot_media_items(count: usize) -> Vec<MediaItem> {
    (0..count)
        .map(|index| {
            MediaItem::new(
                format!("snapshot-media-{index}"),
                format!("frame-{:02}.png", index + 1),
                AssetType::Image,
                MediaSource::Encoded(generated_png(
                    index as u64 + 1,
                    SNAPSHOT_MEDIA_WIDTH,
                    SNAPSHOT_MEDIA_HEIGHT,
                )),
            )
            .metadata(
                MediaMetadata::default()
                    .dimensions(SNAPSHOT_MEDIA_WIDTH, SNAPSHOT_MEDIA_HEIGHT)
                    .format("PNG"),
            )
        })
        .collect()
}

pub fn build_dense_canvas_fixture(
    node_count: usize,
    edge_count: usize,
    image_ratio: f64,
) -> CanvasDocument {
    let mut nodes = Vec::with_capacity(node_count);
    let mut rng = Deterministic::new(0x5eed);
    for index in 0..node_count {
        let id = format!("node-{index}");
        let x = rng.range(-4000.0, 4000.0);
        let y = rng.range(-4000.0, 4000.0);
        let image = (index as f64 / node_count.max(1) as f64) < image_ratio;
        let data = if image {
            json!({
                "label": format!("Image {index}"),
                "outputs": {
                    "image": {
                        "dataType": "IMAGE",
                        "value": {
                            "url": format!("assets/{id}/image.png"),
                            "mimeType": "image/png"
                        }
                    }
                }
            })
        } else {
            json!({
                "label": format!("Node {index}"),
                "textSnapshot": format!("summary for node {index}")
            })
        };
        nodes.push(json!({
            "id": id,
            "type": if image { "remote-imageNode" } else { "remote-textNode" },
            "position": { "x": x, "y": y },
            "data": data
        }));
    }
    let mut edges = Vec::with_capacity(edge_count);
    for index in 0..edge_count {
        let source = index % node_count.max(1);
        let target = rng.index(node_count.max(1));
        if source == target {
            continue;
        }
        edges.push(json!({
            "id": format!("edge-{index}"),
            "source": format!("node-{source}"),
            "target": format!("node-{target}"),
            "sourceHandle": "output",
            "targetHandle": "input"
        }));
    }
    let document = json!({
        "openflowCanvas": true,
        "nodes": nodes,
        "edges": edges,
        "viewport": { "x": 0.0, "y": 0.0, "zoom": 1.0 }
    });
    CanvasDocument::parse(document.to_string().as_bytes()).expect("fixture canvas")
}

pub struct MillionCharFixture {
    pub messages: Vec<SessionMessage>,
    pub total_chars: usize,
}

pub fn build_million_char_session_fixture() -> MillionCharFixture {
    let long_reply = "长".repeat(300_000);
    let thinking = "思".repeat(100_000);
    let mut messages = Vec::new();
    messages.push(SessionMessage {
        id: "user-1".to_owned(),
        entry_id: "user-1".to_owned(),
        role: SessionMessageRole::User,
        content: "生成一个长回复".to_owned(),
        parts: Vec::new(),
        reply_to: None,
        error: None,
        streaming: false,
        attachments: Vec::new(),
        mentions: Vec::new(),
        automation: None,
        queue_id: None,
        delivery: None,
        report: None,
        peer_message: None,
    });
    let mut parts = Vec::new();
    parts.push(MessagePart::Thinking {
        id: "thinking-1".to_owned(),
        content: thinking,
        collapsed: false,
    });
    parts.push(MessagePart::Text {
        id: "text-1".to_owned(),
        content: long_reply,
        collapsed: false,
    });
    for index in 0..50 {
        parts.push(MessagePart::Tool {
            id: format!("tool-{index}"),
            call: app::ToolCallView {
                id: format!("tool-{index}"),
                name: "canvas".to_owned(),
                arguments: json!({"payload": "x".repeat(20_000)}),
                status: app::ToolStatus::Success,
                result: Some("y".repeat(20_000)),
                question: None,
            },
        });
    }
    messages.push(SessionMessage {
        id: "assistant-1".to_owned(),
        entry_id: "assistant-1".to_owned(),
        role: SessionMessageRole::Assistant,
        content: "完成".to_owned(),
        parts,
        reply_to: None,
        error: None,
        streaming: false,
        attachments: Vec::new(),
        mentions: Vec::new(),
        automation: None,
        queue_id: None,
        delivery: None,
        report: None,
        peer_message: None,
    });
    let total_chars = messages
        .iter()
        .flat_map(|message| &message.parts)
        .map(|part| match part {
            MessagePart::Text { content, .. } | MessagePart::Thinking { content, .. } => {
                content.chars().count()
            }
            MessagePart::Tool { call, .. } => {
                call.arguments.to_string().chars().count()
                    + call.result.as_deref().unwrap_or_default().chars().count()
            }
        })
        .sum();
    MillionCharFixture {
        messages,
        total_chars,
    }
}

pub fn million_char_stream(fixture: &MillionCharFixture, rate: usize) -> Vec<AgentEvent> {
    let mut events = Vec::new();
    let mut block = 0usize;
    for message in &fixture.messages {
        for part in &message.parts {
            match part {
                MessagePart::Text { content, .. } => {
                    let chunk = rate.max(1);
                    for piece in content.chars().collect::<Vec<_>>().chunks(chunk) {
                        events.push(AgentEvent::Text {
                            block_id: format!("text-{block}"),
                            delta: Some(piece.iter().collect()),
                            content: None,
                            done: false,
                        });
                    }
                    block += 1;
                }
                MessagePart::Thinking { content, .. } => {
                    events.push(AgentEvent::Thinking {
                        block_id: format!("thinking-{block}"),
                        delta: Some(content.clone()),
                        content: None,
                        done: false,
                    });
                    block += 1;
                }
                MessagePart::Tool { .. } => {}
            }
        }
    }
    events
}

pub fn fixture_counters() -> Arc<crate::perf::WorkloadCounters> {
    Arc::new(crate::perf::WorkloadCounters::new())
}

struct Deterministic {
    state: u64,
}

impl Deterministic {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next(&mut self) -> u64 {
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.state
    }

    fn range(&mut self, minimum: f64, maximum: f64) -> f64 {
        let unit = (self.next() >> 11) as f64 / ((1u64 << 53) as f64);
        minimum + (maximum - minimum) * unit
    }

    fn index(&mut self, length: usize) -> usize {
        if length == 0 {
            0
        } else {
            (self.next() as usize) % length
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{build_dense_canvas_fixture, build_million_char_session_fixture, generated_png};

    #[test]
    fn dense_canvas_has_expected_size() {
        let document = build_dense_canvas_fixture(1000, 3000, 0.10);
        assert_eq!(document.nodes().len(), 1000);
        assert!(document.edges().len() <= 3000);
        let images = document
            .nodes()
            .iter()
            .filter(|node| node.node_type() == Some("remote-imageNode"))
            .count();
        assert!(images > 50);
    }

    #[test]
    fn million_char_session_is_large_enough() {
        let fixture = build_million_char_session_fixture();
        assert!(fixture.total_chars >= 1_000_000);
    }

    #[test]
    fn generated_png_is_deterministic_per_seed() {
        let first = generated_png(7, 32, 24);
        let second = generated_png(7, 32, 24);
        assert!(!first.is_empty());
        assert_eq!(first, second);
        assert_ne!(first, generated_png(8, 32, 24));
    }
}
