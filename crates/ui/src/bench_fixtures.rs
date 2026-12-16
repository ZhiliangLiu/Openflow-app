use std::sync::Arc;

use app::{
    AgentEvent, AssetType, CanvasDocumentV2, CanvasNode, CanvasNodeData, MessagePart, NodeId,
    Point, ReferenceView, SessionMessage, SessionMessageRole,
};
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

pub const DENSE_GRID_COLUMNS: usize = 40;
pub const DENSE_COLUMN_SPACING: f64 = 160.0;
pub const DENSE_ROW_SPACING: f64 = 120.0;

pub struct DenseSemanticFixture {
    pub canvas: CanvasDocumentV2,
    pub files: Vec<(String, String)>,
    pub generation_nodes: usize,
    pub lines: usize,
}

pub fn build_dense_semantic_fixture(
    node_count: usize,
    edge_count: usize,
) -> Result<DenseSemanticFixture, app::AppError> {
    let node_count = node_count.max(1);
    let generation_nodes = (node_count / 20)
        .max(usize::from(edge_count > 0))
        .min(node_count);
    let entity_count = node_count.saturating_sub(generation_nodes);
    let entity_identifiers = (0..entity_count)
        .map(|offset| format!("e{}", generation_nodes + offset))
        .collect::<Vec<_>>();
    let mut files = Vec::with_capacity(node_count);
    for (offset, identifier) in entity_identifiers.iter().enumerate() {
        let index = generation_nodes + offset;
        let xml = format!(
            "<entity id=\"{identifier}\" kind=\"character\" name=\"Entity {index}\">\n  <summary>benchmark entity {index}</summary>\n  <variant id=\"default\" name=\"Default\">\n    <desc>benchmark</desc>\n  </variant>\n</entity>\n"
        );
        files.push((format!("entities/{identifier}.xml"), xml));
    }
    let references_base = edge_count.checked_div(generation_nodes).unwrap_or_default();
    let references_extra = edge_count.checked_rem(generation_nodes).unwrap_or_default();
    let mut nodes = Vec::with_capacity(node_count);
    let mut lines = 0usize;
    for index in 0..node_count {
        let target = if index < generation_nodes {
            let references =
                (references_base + usize::from(index < references_extra)).min(entity_count);
            let targets = (0..references)
                .map(|offset| {
                    let position = index.saturating_mul(references_base).saturating_add(offset)
                        % entity_count.max(1);
                    entity_identifiers
                        .get(position)
                        .cloned()
                        .unwrap_or_default()
                })
                .collect::<Vec<_>>();
            let references = targets
                .iter()
                .map(|target| format!("    <ref role=\"reference-image\" target=\"{target}\" />\n"))
                .collect::<String>();
            let xml = format!(
                "<image-gen id=\"g{index}\" name=\"Shot {index}\">\n  <params model=\"poster-preview\" provider=\"studio\" />\n  <inputs>\n{references}  </inputs>\n  <prompt>benchmark shot {index}</prompt>\n</image-gen>\n"
            );
            files.push((format!("canvases/main/nodes/g{index}.xml"), xml));
            lines = lines.saturating_add(targets.len());
            format!("g{index}")
        } else {
            entity_identifiers
                .get(index.saturating_sub(generation_nodes))
                .cloned()
                .unwrap_or_default()
        };
        let column = index % DENSE_GRID_COLUMNS;
        let row = index / DENSE_GRID_COLUMNS;
        let position = Point::new(
            column as f64 * DENSE_COLUMN_SPACING,
            row as f64 * DENSE_ROW_SPACING,
        )
        .map_err(app::AppError::from)?;
        let reference = ReferenceView::new(target).map_err(app::AppError::from)?;
        let id = NodeId::parse(&format!("mounted-{index}")).map_err(app::AppError::from)?;
        nodes.push(CanvasNode::new(
            id,
            CanvasNodeData::Reference(reference),
            position,
        ));
    }
    let canvas = CanvasDocumentV2::new("main".to_owned(), "Benchmark".to_owned())
        .map_err(app::AppError::from)?
        .with_nodes(nodes)
        .map_err(app::AppError::from)?;
    Ok(DenseSemanticFixture {
        canvas,
        files,
        generation_nodes,
        lines,
    })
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
        duration_ms: None,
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
                        duration_ms: None,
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

#[cfg(test)]
mod tests {
    use super::{build_dense_semantic_fixture, build_million_char_session_fixture, generated_png};

    #[test]
    fn dense_canvas_has_expected_size() {
        let fixture = build_dense_semantic_fixture(1000, 3000).expect("fixture");
        assert_eq!(fixture.canvas.nodes().len(), 1000);
        assert!(fixture.generation_nodes > 0);
        assert!(fixture.lines > 0);
        assert!(fixture.files.len() >= 1000);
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
