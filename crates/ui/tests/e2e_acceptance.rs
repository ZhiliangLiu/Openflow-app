use app::test_support::TestAppHarness;
use app::{NewProject, NodeId, WorkspacePath};
use serde_json::json;

fn path(text: &str) -> WorkspacePath {
    WorkspacePath::parse(text).expect("path")
}

#[test]
fn real_app_starts_and_lists_projects() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let harness = runtime.block_on(TestAppHarness::start()).expect("harness");
    let handle = harness.handle();
    let projects = runtime
        .block_on(handle.list_projects())
        .expect("list projects");
    assert!(projects.is_empty());
    runtime.block_on(harness.shutdown()).expect("shutdown");
}

#[test]
fn real_app_canvas_commands_persist_through_ui_surface() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let harness = runtime.block_on(TestAppHarness::start()).expect("harness");
    let handle = harness.handle();
    let directory = harness
        .data_directory()
        .join("project")
        .with_file_name("ui-first-round-project");
    std::fs::create_dir_all(&directory).expect("project directory");
    runtime
        .block_on(handle.create_project(NewProject::new(directory.clone())))
        .expect("create project");
    let canvas = runtime
        .block_on(handle.open_canvas(&path("画布1.json")))
        .expect("canvas");
    let first = NodeId::new();
    let second = NodeId::new();
    runtime
        .block_on(handle.apply_canvas(
            canvas.id(),
            app::CanvasCommand::Batch {
                commands: vec![
                    app::CanvasCommand::AddNode {
                        id: Some(first.clone()),
                        node_type: "remote-textNode".into(),
                        position: app::Point::new(0.0, 0.0).expect("point"),
                        data: json!({"label": "first"}),
                        parent: None,
                    },
                    app::CanvasCommand::AddNode {
                        id: Some(second.clone()),
                        node_type: "remote-imageNode".into(),
                        position: app::Point::new(240.0, 0.0).expect("point"),
                        data: json!({"label": "second"}),
                        parent: None,
                    },
                    app::CanvasCommand::Connect {
                        connections: vec![app::NewConnection::new(
                            first.clone(),
                            "output".to_owned(),
                            second.clone(),
                            "input".to_owned(),
                        )
                        .expect("connection")],
                    },
                ],
            },
        ))
        .expect("canvas commands");
    let view = handle.canvas_view(canvas.id()).expect("canvas view");
    assert_eq!(view.document().nodes().len(), 2);
    assert_eq!(view.document().edges().len(), 1);
    let state = handle.canvas_save_state(canvas.id()).expect("canvas state");
    assert!(state.is_modified());
    runtime
        .block_on(handle.save_canvas(canvas.id(), None))
        .expect("save canvas");
    let bytes = std::fs::read(directory.join("画布1.json")).expect("canvas file");
    let text = String::from_utf8(bytes).expect("utf8");
    assert!(text.contains(first.as_str()));
    assert!(text.contains(second.as_str()));
    runtime.block_on(harness.shutdown()).expect("shutdown");
}
