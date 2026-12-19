use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use app::test_support::TestAppHarness;
use app::{
    AppHandle, CreativeDefaults, NewSemanticProject, NodeId, NodeLayout, Point, SemanticCanvasEdit,
    ViewPatch, WorkspacePath,
};
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AppContext as _, TestAppContext, px, size};
use theme::{ThemePreference, ThemeRegistry};
use ui::state::{AppState, UiPreferences};
use ui::workspace::WorkspaceShell;

fn install_test_theme(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
    });
}

fn start_runtime() -> tokio::runtime::Runtime {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime");
    ui::state::runtime::install(runtime.handle().clone());
    runtime
}

fn pump(runtime: &tokio::runtime::Runtime) {
    runtime.block_on(async {
        tokio::time::sleep(Duration::from_millis(10)).await;
    });
}

fn create_project(handle: &AppHandle, runtime: &tokio::runtime::Runtime, directory: &Path) -> PathBuf {
    let request = NewSemanticProject::new(directory.to_path_buf(), "Assemble")
        .with_creative_defaults(
            CreativeDefaults::new("16:9", "1080p", 24, "en").expect("creative defaults"),
        );
    runtime
        .block_on(handle.create_semantic_project(request))
        .expect("project created");
    directory.to_path_buf()
}

fn write_file(handle: &AppHandle, runtime: &tokio::runtime::Runtime, path: &str, body: &str) {
    let path = WorkspacePath::parse(path).expect("workspace path");
    runtime
        .block_on(handle.write_project_file(&path, body, None))
        .expect("file written");
}

fn refresh(handle: &AppHandle, runtime: &tokio::runtime::Runtime) {
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
}

fn place_generation_card(
    handle: &AppHandle,
    runtime: &tokio::runtime::Runtime,
    canvas: &WorkspacePath,
    node_id: &str,
    x: f64,
) {
    let view = runtime
        .block_on(handle.open_semantic_canvas(canvas))
        .expect("canvas view");
    let layout = NodeLayout::new(
        NodeId::parse(node_id).expect("node id"),
        Point::new(x, 80.0).expect("point"),
    );
    let edit = SemanticCanvasEdit::new(canvas.clone())
        .expected_revision(view.revision().clone())
        .with_patch(ViewPatch::SetLayout { layout });
    runtime
        .block_on(handle.apply_semantic_canvas_edit(edit, Default::default()))
        .expect("canvas layout");
}

fn wait_until(
    runtime: &tokio::runtime::Runtime,
    window: &mut gpui_kit::VisualTestContext,
    label: &str,
    mut ready: impl FnMut(&mut gpui_kit::VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        window.run_until_parked();
        if ready(window) {
            return;
        }
        assert!(Instant::now() < deadline, "{label} never became true");
        pump(runtime);
    }
}

const SHOT_A_XML: &str = r#"<video-gen id="shot_a" name="Shot A">
  <params provider="studio" model="video-preview" duration="4" />
  <prompt>first shot</prompt>
</video-gen>
"#;

const SHOT_B_XML: &str = r#"<video-gen id="shot_b" name="Shot B">
  <params provider="studio" model="video-preview" duration="4" />
  <prompt>second shot</prompt>
</video-gen>
"#;

const SHOT_B_SEQUENCED_XML: &str = r#"<video-gen id="shot_b" name="Shot B">
  <params provider="studio" model="video-preview" duration="4" />
  <inputs>
    <ref role="sequence" target="shot_a" />
  </inputs>
  <prompt>second shot</prompt>
</video-gen>
"#;

const SHOT_C_XML: &str = r#"<video-gen id="shot_c" name="Shot C">
  <params provider="studio" model="video-preview" duration="4" />
  <prompt>missing video</prompt>
</video-gen>
"#;

const KEYFRAME_XML: &str = r#"<image-gen id="keyframe" name="Keyframe">
  <params provider="studio" model="image-preview" />
  <prompt>a keyframe is not a shot</prompt>
</image-gen>
"#;

#[gpui_kit::test]
fn assemble_film_panel_orders_video_clips_and_lists_missing_shots(cx: &mut TestAppContext) {
    let _locale_guard = ui::i18n::scope_locale(ui::i18n::LocalePreference::En, None);
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_file(&handle, &runtime, "canvases/main/nodes/shot_b.xml", SHOT_B_XML);
    write_file(&handle, &runtime, "canvases/main/nodes/shot_a.xml", SHOT_A_XML);
    write_file(&handle, &runtime, "canvases/main/nodes/shot_c.xml", SHOT_C_XML);
    write_file(&handle, &runtime, "canvases/main/nodes/keyframe.xml", KEYFRAME_XML);
    write_file(
        &handle,
        &runtime,
        "canvases/main/results/shot_a.json",
        r#"{"version":2,"node":"shot_a","src":"media/outputs/shot_a.mp4"}"#,
    );
    write_file(
        &handle,
        &runtime,
        "canvases/main/results/shot_b.json",
        r#"{"version":2,"node":"shot_b","src":"media/outputs/shot_b.mp4"}"#,
    );
    refresh(&handle, &runtime);
    let canvas_path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    place_generation_card(&handle, &runtime, &canvas_path, "shot_b", 360.0);
    place_generation_card(&handle, &runtime, &canvas_path, "shot_a", 80.0);
    place_generation_card(&handle, &runtime, &canvas_path, "shot_c", 640.0);
    place_generation_card(&handle, &runtime, &canvas_path, "keyframe", 900.0);
    refresh(&handle, &runtime);
    install_test_theme(cx);
    runtime
        .block_on(handle.update_local_project_state(move |local| {
            local.set_last_canvas(Some(canvas_path.as_str()));
            Ok(())
        }))
        .expect("local state saved");
    let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
    let prefs = cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), None, cx)));
    let (shell, window) =
        cx.add_window_view(|window, cx| WorkspaceShell::new(state, prefs, window, cx));
    window.update(|window, cx| {
        window.resize(size(px(1280.), px(800.)));
        window.bounds_changed(cx);
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    wait_until(&runtime, window, "workspace canvas", |window| {
        window.update(|_, cx| shell.read(cx).has_semantic_canvas())
    });
    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_assemble_film_panel(window, cx);
        });
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        let state = shell.read(cx).assemble_film_state(cx);
        let timeline = state.timeline.as_ref().expect("film timeline");
        assert_eq!(
            timeline
                .clips
                .iter()
                .map(|clip| clip.node_id.as_str())
                .collect::<Vec<_>>(),
            vec!["shot_a", "shot_b"]
        );
        assert_eq!(
            timeline
                .missing_video
                .iter()
                .map(|shot| shot.node_id.as_str())
                .collect::<Vec<_>>(),
            vec!["shot_c"]
        );
        assert!(
            timeline
                .clips
                .iter()
                .all(|clip| clip.node_id != "keyframe")
        );
        assert_eq!(window.find("assemble-film-render").disabled(), None);
        assert!(window.try_find("assemble-film-preview").is_some());
        assert!(window.try_find("assemble-film-clip-shot_a").is_some());
        assert!(window.try_find("assemble-film-clip-shot_b").is_some());
        assert!(window.try_find("assemble-film-clip-check-shot_a").is_some());
        assert!(window.try_find("assemble-film-clip-check-shot_b").is_some());
        assert!(window.try_find("assemble-film-missing-shot_c").is_some());
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn assemble_film_inserts_a_title_card_after_a_clip_and_focuses_its_text_field(
    cx: &mut TestAppContext,
) {
    let _locale_guard = ui::i18n::scope_locale(ui::i18n::LocalePreference::En, None);
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_file(
        &handle,
        &runtime,
        "canvases/main/nodes/shot_b.xml",
        SHOT_B_SEQUENCED_XML,
    );
    write_file(&handle, &runtime, "canvases/main/nodes/shot_a.xml", SHOT_A_XML);
    write_file(&handle, &runtime, "canvases/main/nodes/shot_c.xml", SHOT_C_XML);
    write_file(
        &handle,
        &runtime,
        "canvases/main/results/shot_a.json",
        r#"{"version":2,"node":"shot_a","src":"media/outputs/shot_a.mp4"}"#,
    );
    write_file(
        &handle,
        &runtime,
        "canvases/main/results/shot_b.json",
        r#"{"version":2,"node":"shot_b","src":"media/outputs/shot_b.mp4"}"#,
    );
    refresh(&handle, &runtime);
    let canvas_path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    place_generation_card(&handle, &runtime, &canvas_path, "shot_a", 80.0);
    place_generation_card(&handle, &runtime, &canvas_path, "shot_b", 360.0);
    place_generation_card(&handle, &runtime, &canvas_path, "shot_c", 640.0);
    refresh(&handle, &runtime);
    install_test_theme(cx);
    runtime
        .block_on(handle.update_local_project_state(move |local| {
            local.set_last_canvas(Some(canvas_path.as_str()));
            Ok(())
        }))
        .expect("local state saved");
    let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
    let prefs = cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), None, cx)));
    let (shell, window) =
        cx.add_window_view(|window, cx| WorkspaceShell::new(state, prefs, window, cx));
    window.update(|window, cx| {
        window.resize(size(px(1280.), px(800.)));
        window.bounds_changed(cx);
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    wait_until(&runtime, window, "workspace canvas", |window| {
        window.update(|_, cx| shell.read(cx).has_semantic_canvas())
    });
    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_assemble_film_panel(window, cx);
        });
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert!(window.try_find("assemble-film-clip-menu-shot_a").is_some());
        assert!(window.try_find("assemble-film-insert-after-shot_a").is_some());
        assert!(window.try_find("assemble-film-missing-render-shot_c").is_some());
        window.click("assemble-film-insert-after-shot_a", cx);
    });
    let mut inserted_id = String::new();
    wait_until(&runtime, window, "title card inserted", |window| {
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            let Some(timeline) = shell.read(cx).assemble_film_state(cx).timeline.clone() else {
                return false;
            };
            let Some(new_shot) = timeline
                .missing_video
                .iter()
                .find(|shot| shot.node_id != "shot_c")
            else {
                return false;
            };
            inserted_id = new_shot.node_id.clone();
            shell.read(cx).inspector_selection(cx).as_deref() == Some(inserted_id.as_str())
                && shell
                    .read(cx)
                    .inspector_panel()
                    .read(cx)
                    .generation_prompt_focused(window, cx)
        })
    });
    assert!(!inserted_id.is_empty());
    let timeline = window.update(|_, cx| {
        shell
            .read(cx)
            .assemble_film_state(cx)
            .timeline
            .clone()
            .expect("film timeline")
    });
    assert_eq!(
        timeline
            .missing_video
            .iter()
            .map(|shot| shot.node_id.as_str())
            .collect::<Vec<_>>(),
        vec![inserted_id.as_str(), "shot_c"]
    );
    let node_path = WorkspacePath::parse(&format!("canvases/main/nodes/{inserted_id}.xml"))
        .expect("node path");
    let saved = runtime
        .block_on(handle.read_project_file(&node_path))
        .expect("title card node");
    let saved = String::from_utf8(saved).expect("utf8");
    assert!(saved.contains("provider=\"openflow-local\""), "{saved}");
    assert!(saved.contains("model=\"title-card\""), "{saved}");
    assert!(saved.contains("<ref role=\"sequence\" target=\"shot_a\" />"), "{saved}");
    assert!(
        saved.contains("<prompt />") || saved.contains("<prompt></prompt>"),
        "{saved}"
    );
    let successor_path =
        WorkspacePath::parse("canvases/main/nodes/shot_b.xml").expect("successor path");
    let successor = runtime
        .block_on(handle.read_project_file(&successor_path))
        .expect("successor node");
    let successor = String::from_utf8(successor).expect("utf8");
    assert!(
        successor.contains(&format!(
            "<ref role=\"sequence\" target=\"{inserted_id}\" />"
        )),
        "{successor}"
    );
    assert!(
        !successor.contains("target=\"shot_a\""),
        "{successor}"
    );
    window.update(|_, cx| {
        let panel = shell
            .read(cx)
            .semantic_canvas_panel()
            .cloned()
            .expect("canvas panel");
        let projection = panel.read(cx).projection().clone();
        let clip_x = projection
            .cards()
            .iter()
            .find(|card| card.address() == Some("shot_a"))
            .map(|card| card.position().x())
            .expect("clip card");
        let inserted_x = projection
            .cards()
            .iter()
            .find(|card| card.address() == Some(inserted_id.as_str()))
            .map(|card| card.position().x())
            .expect("inserted card");
        assert!(inserted_x > clip_x, "{inserted_x} should be right of {clip_x}");
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[test]
fn relink_failure_keeps_the_existing_sequence_successor() {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_file(
        &handle,
        &runtime,
        "canvases/main/nodes/shot_b.xml",
        SHOT_B_SEQUENCED_XML,
    );
    write_file(&handle, &runtime, "canvases/main/nodes/shot_a.xml", SHOT_A_XML);
    refresh(&handle, &runtime);
    let successor = app::NodeKey::new(
        app::SymbolScope::Canvas(app::SymbolId::parse("main").expect("canvas")),
        app::SymbolId::parse("shot_b").expect("successor"),
    );
    let result = runtime.block_on(ui::workspace::assemble_film::relink_sequence_successors(
        &handle,
        &[(successor, "shot_a".to_owned())],
        "missing_card",
    ));
    assert!(result.is_err());
    let path = WorkspacePath::parse("canvases/main/nodes/shot_b.xml").expect("successor path");
    let successor = runtime
        .block_on(handle.read_project_file(&path))
        .expect("successor node");
    let successor = String::from_utf8(successor).expect("utf8");
    assert!(
        successor.contains("<ref role=\"sequence\" target=\"shot_a\" />"),
        "{successor}"
    );
    assert!(!successor.contains("missing_card"), "{successor}");
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}
