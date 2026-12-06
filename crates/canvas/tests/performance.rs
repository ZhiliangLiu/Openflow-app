use std::time::Instant;

use canvas::{CanvasCommand, CanvasDocument, CanvasError, CanvasSession, NodeId, Point};
use serde_json::json;

const SIZES: [usize; 2] = [2_000, 5_000];
const RUNS: usize = 5;
const PAYLOAD_BYTES: usize = 2 * 1024;

fn canvas_bytes(nodes: usize) -> Result<Vec<u8>, CanvasError> {
    let payload = "x".repeat(PAYLOAD_BYTES);
    let mut values = Vec::with_capacity(nodes);
    for index in 0..nodes {
        values.push(json!({
            "id": format!("node-{index}"),
            "type": "testNode",
            "position": {
                "x": (index % 100) as f64 * 160.0,
                "y": (index / 100) as f64 * 120.0
            },
            "data": {"label": format!("node-{index}"), "payload": payload}
        }));
    }
    let mut edges = Vec::with_capacity(nodes / 5);
    for index in (0..nodes).step_by(5) {
        edges.push(json!({
            "id": format!("edge-{index}"),
            "source": format!("node-{index}"),
            "target": format!("node-{}", index + 1),
            "sourceHandle": "out",
            "targetHandle": "in"
        }));
    }
    let root = json!({
        "openflowCanvas": true,
        "nodes": values,
        "edges": edges,
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    });
    serde_json::to_vec(&root).map_err(CanvasError::Json)
}

fn node_id(index: usize) -> Result<NodeId, CanvasError> {
    NodeId::parse(&format!("node-{index}"))
}

fn moves(count: usize, offset: f64) -> Result<Vec<(NodeId, Point)>, CanvasError> {
    (0..count)
        .map(|index| {
            let x = index as f64 * 160.0 + offset;
            let y = index as f64 * 120.0 + offset;
            Ok((node_id(index)?, Point::new(x, y)?))
        })
        .collect()
}

fn open_session(bytes: &[u8]) -> Result<CanvasSession, CanvasError> {
    CanvasDocument::parse(bytes).map(CanvasSession::open)
}

fn median_ms<T, R>(
    mut prepare: impl FnMut() -> Result<T, CanvasError>,
    mut operation: impl FnMut(&mut T) -> Result<R, CanvasError>,
) -> Result<f64, CanvasError> {
    let mut samples = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let mut state = prepare()?;
        let started = Instant::now();
        let result = operation(&mut state)?;
        let elapsed = started.elapsed();
        drop(result);
        samples.push(elapsed.as_secs_f64() * 1000.0);
    }
    samples.sort_by(f64::total_cmp);
    Ok(samples[RUNS / 2])
}

fn report(nodes: usize, name: &str, median: f64) {
    println!("name={name} nodes={nodes} median_ms={median:.3}");
}

#[test]
#[ignore = "performance measurement; run in release with --ignored"]
fn measure_parse_and_serialize() -> Result<(), CanvasError> {
    for nodes in SIZES {
        let bytes = canvas_bytes(nodes)?;
        {
            let parsed = CanvasDocument::parse(&bytes)?;
            assert_eq!(parsed.nodes().len(), nodes);
            assert_eq!(parsed.edges().len(), nodes / 5);
        }

        let parse = median_ms(|| Ok(()), |_| CanvasDocument::parse(&bytes))?;
        report(nodes, "parse", parse);

        let serialize = median_ms(
            || {
                let mut session = open_session(&bytes)?;
                session.apply(CanvasCommand::MoveNodes {
                    moves: moves(1, 40.0)?,
                })?;
                Ok(session)
            },
            |session| session.document().to_bytes(),
        )?;
        report(nodes, "to_bytes", serialize);
    }
    Ok(())
}

#[test]
#[ignore = "performance measurement; run in release with --ignored"]
fn measure_moves_and_history() -> Result<(), CanvasError> {
    for nodes in SIZES {
        let bytes = canvas_bytes(nodes)?;
        let one_node = moves(1, 40.0)?;
        let hundred_nodes = moves(100, 40.0)?;

        let move_one = median_ms(
            || open_session(&bytes).map(|session| (session, one_node.clone())),
            |(session, command_moves)| {
                session.apply(CanvasCommand::MoveNodes {
                    moves: std::mem::take(command_moves),
                })
            },
        )?;
        report(nodes, "move_one_node", move_one);

        let move_hundred = median_ms(
            || open_session(&bytes).map(|session| (session, hundred_nodes.clone())),
            |(session, command_moves)| {
                session.apply(CanvasCommand::MoveNodes {
                    moves: std::mem::take(command_moves),
                })
            },
        )?;
        report(nodes, "move_one_hundred_nodes", move_hundred);

        let undo_redo = median_ms(
            || {
                let mut session = open_session(&bytes)?;
                session.apply(CanvasCommand::MoveNodes {
                    moves: one_node.clone(),
                })?;
                Ok(session)
            },
            |session| {
                let undone = session.undo()?;
                let redone = session.redo()?;
                Ok((undone, redone))
            },
        )?;
        report(nodes, "undo_then_redo", undo_redo);
    }
    Ok(())
}

#[test]
#[ignore = "performance measurement; run in release with --ignored"]
fn measure_shared_snapshot() -> Result<(), CanvasError> {
    for nodes in SIZES {
        let bytes = canvas_bytes(nodes)?;
        let one_node = moves(1, 40.0)?;

        let shared = median_ms(
            || open_session(&bytes),
            |session| Ok(session.shared_document()),
        )?;
        report(nodes, "shared_document", shared);

        let edit_with_snapshot = median_ms(
            || {
                let session = open_session(&bytes)?;
                let snapshot = session.shared_document();
                Ok((session, snapshot, one_node.clone()))
            },
            |(session, _snapshot, command_moves)| {
                session.apply(CanvasCommand::MoveNodes {
                    moves: std::mem::take(command_moves),
                })
            },
        )?;
        report(nodes, "edit_with_live_snapshot", edit_with_snapshot);
    }
    Ok(())
}
