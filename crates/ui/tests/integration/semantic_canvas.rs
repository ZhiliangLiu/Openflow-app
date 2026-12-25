use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use app::test_support::TestAppHarness;
use app::{
    AppHandle, CanvasDocument, CanvasNode, CanvasNodeData, CreativeDefaults, GenerationKind,
    MediaContent, NewSemanticProject, NodeId, NodeLayout, NodeState, NoteContent, Point,
    ProjectLocation, SemanticGenerationModel, SemanticGenerationNodeRequest, SemanticSnapshot,
    SymbolId, Target, ViewPatch, WorkspacePath,
};
use gpui_kit::base::h_flex;
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Context, Entity, ExternalPaths, FileDropEvent, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _,
    TestAppContext, TestSupportExt as _, Window, div, point, px, size,
};
use node_graph::{PortId, PortRef};
use theme::{AppTheme, ThemePreference, ThemeRegistry};
use ui::canvas::CanvasInsets;
use ui::design::DragPreview;
use ui::workspace::semantic_inspector::SemanticInspector;
use ui::workspace::semantic_library::{LibraryEntryGroup, SemanticLibraryDrag};
use ui::workspace::{WorkspaceShell, WorkspaceTabTarget};

use ui::canvas::nodes::semantic::{
    DropRefusal, ProjectionPurpose, ReferenceMedia, SceneTool, SemanticCanvasActions,
    SemanticCanvasArrange, SemanticCanvasDelete, SemanticCanvasEvent, SemanticCanvasPanel,
    SemanticCard, SemanticCardStatus, SemanticGenerationCategory, SemanticRole,
    SemanticInspectorTarget, accepted_image_paths, connection_target, existing_input_roles,
    generation_prompt, line_for_edge, preview_prompt_drop, project_semantic_canvas,
    projection_edge_id, prompt_drop_refusal, role_options, scene_tools,
};
use ui::state::{AppState, UiPreferences};

const ENTITY_XML: &str = r#"<entity id="linxiao" kind="character" name="林霄">
  <summary>主角</summary>
  <variant id="default" name="少年">
    <desc>黑发微乱。</desc>
  </variant>
</entity>
"#;

const LOCATION_XML: &str = r#"<entity id="inn" kind="location" name="客栈">
  <summary>雨夜客栈</summary>
  <variant id="default" name="外观">
    <desc>木门与灯笼。</desc>
  </variant>
</entity>
"#;

const VIDEO_XML: &str = r#"<video-gen id="shot" name="转身">
  <params model="video-preview" provider="studio" />
  <inputs>
    <ref role="first-frame" target="inn" />
  </inputs>
  <prompt>@{linxiao} 缓缓转身，@{linxiao} 停住。</prompt>
</video-gen>
"#;

const WIRE_DOWNSTREAM_VIDEO_XML: &str = r#"<video-gen id="shot2" name="下一镜">
  <params model="video-preview" provider="studio" duration="5" />
  <prompt>镜头继续。</prompt>
</video-gen>
"#;

const SCRIPT_DOC: &str = "---\nid: script\nkind: script\nname: Episode\n---\n\n## Opening {#s01}\n\nBeat.\n";

const RAIL_ENTITY_XML: &str = r#"<entity id="linxiao" kind="character" name="林霄">
  <summary>主角</summary>
  <variant id="default" name="少年">
    <desc>黑发微乱。</desc>
    <media id="portrait" src="media/imports/linxiao.png" name="正面照" />
  </variant>
</entity>
"#;

const RAIL_TOP_NODE: &str = r#"<image-gen id="rail-top" name="Top">
  <params model="image-preview" provider="studio" />
  <prompt>@{linxiao} opens the door.</prompt>
</image-gen>
"#;

const RAIL_BOTTOM_NODE: &str = r#"<image-gen id="rail-bottom" name="Bottom">
  <params model="image-preview" provider="studio" />
  <inputs>
    <ref role="reference-image" target="linxiao" />
  </inputs>
  <prompt>@{script/s01} beat.</prompt>
</image-gen>
"#;

const MEDIA_PROMPT_XML: &str = r#"<video-gen id="look" name="Look">
  <params model="video-preview" provider="studio" />
  <prompt>@{media:imports/portrait.png} 看向镜头。</prompt>
</video-gen>
"#;

fn start_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime")
}

fn install_test_theme(cx: &mut TestAppContext) -> ui::i18n::LocaleGuard {
    let locale = ui::i18n::scope_locale(ui::i18n::LocalePreference::En, None);
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
    });
    locale
}

struct InspectorCanvasHost {
    inspector: Entity<SemanticInspector>,
    canvas: Entity<SemanticCanvasPanel>,
}

impl Render for InspectorCanvasHost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .size_full()
            .child(
                div()
                    .w(px(360.0))
                    .h_full()
                    .min_w_0()
                    .child(self.inspector.clone()),
            )
            .child(div().flex_1().h_full().min_w_0().child(self.canvas.clone()))
    }
}

fn click_popup_label(window: &mut gpui_kit::VisualTestContext, label: &str) {
    let bounds = window.update(|window, cx| {
        window.render_frame(cx);
        let menu = window.within("popup-menu");
        menu.find_by_label(label).bounds()
    });
    window.simulate_click(bounds.center(), gpui_kit::Modifiers::default());
    window.run_until_parked();
}

fn click_submenu_label(window: &mut gpui_kit::VisualTestContext, label: &str) {
    let bounds = window.update(|window, cx| {
        window.render_frame(cx);
        let menu = window.within("submenu");
        menu.find_by_label(label).bounds()
    });
    window.simulate_click(bounds.center(), gpui_kit::Modifiers::default());
    window.run_until_parked();
}

fn wait_for_projection_cards(
    window: &mut gpui_kit::VisualTestContext,
    runtime: &tokio::runtime::Runtime,
    panel: &Entity<SemanticCanvasPanel>,
    expected: usize,
) -> Vec<Point> {
    let mut positions = Vec::new();
    for _ in 0..300 {
        window.update(|window, _| window.refresh());
        window.run_until_parked();
        runtime.block_on(async {
            tokio::time::sleep(Duration::from_millis(10)).await;
        });
        positions = window.update(|_, cx| {
            panel
                .read(cx)
                .projection()
                .cards()
                .iter()
                .map(|card| card.position())
                .collect()
        });
        if positions.len() >= expected {
            return positions;
        }
    }
    panic!("expected at least {expected} projected cards, found {positions:?}");
}

fn create_project(handle: &AppHandle, runtime: &tokio::runtime::Runtime, directory: &Path) {
    let request = NewSemanticProject::new(directory.to_path_buf(), "Semantic Canvas")
        .with_creative_defaults(
            CreativeDefaults::new("16:9", "1080p", 24, "zh-CN").expect("creative defaults"),
        );
    runtime
        .block_on(handle.create_semantic_project(request))
        .expect("project created");
}

fn write(handle: &AppHandle, runtime: &tokio::runtime::Runtime, path: &str, text: &str) {
    let path = WorkspacePath::parse(path).expect("workspace path");
    runtime
        .block_on(handle.write_project_file(&path, text, None))
        .expect("file written");
}

fn seed(handle: &AppHandle, runtime: &tokio::runtime::Runtime) {
    write(handle, runtime, "entities/linxiao.xml", ENTITY_XML);
    write(handle, runtime, "entities/inn.xml", LOCATION_XML);
    write(handle, runtime, "canvases/main/nodes/shot.xml", VIDEO_XML);
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
}

fn snapshot(handle: &AppHandle) -> std::sync::Arc<SemanticSnapshot> {
    handle.semantic_snapshot().expect("semantic snapshot")
}

fn replace_canvas(
    handle: &AppHandle,
    runtime: &tokio::runtime::Runtime,
    path: &WorkspacePath,
    document: &CanvasDocument,
) {
    let text = String::from_utf8(document.to_bytes().expect("canvas bytes")).expect("canvas text");
    let revision = handle
        .semantic_source_revision(path)
        .expect("canvas revision")
        .expect("revision");
    runtime
        .block_on(handle.write_project_file(path, &text, Some(revision)))
        .expect("canvas written");
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
}

fn canvas_with_layout(placements: &[(&str, f64, f64)]) -> CanvasDocument {
    let layouts = placements
        .iter()
        .map(|(id, x, y)| {
            NodeLayout::new(
                NodeId::parse(id).expect("node id"),
                Point::new(*x, *y).expect("point"),
            )
        })
        .collect::<Vec<_>>();
    CanvasDocument::new("main".to_owned(), "主画布".to_owned())
        .expect("canvas")
        .with_layout(layouts)
        .expect("layout")
}

fn rail_canvas_document() -> CanvasDocument {
    canvas_with_layout(&[("rail-top", 480.0, 80.0), ("rail-bottom", 480.0, 300.0)])
}

fn seed_rail_canvas(
    handle: &AppHandle,
    runtime: &tokio::runtime::Runtime,
    path: &WorkspacePath,
    entity_xml: &str,
) {
    write(handle, runtime, "entities/linxiao.xml", entity_xml);
    write(handle, runtime, "docs/script.md", SCRIPT_DOC);
    write(handle, runtime, "canvases/main/nodes/rail-top.xml", RAIL_TOP_NODE);
    write(handle, runtime, "canvases/main/nodes/rail-bottom.xml", RAIL_BOTTOM_NODE);
    replace_canvas(handle, runtime, path, &rail_canvas_document());
}

#[gpui_kit::test]
fn rail_cards_are_absent_from_saved_bytes_and_cannot_be_deleted(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    ui::state::runtime::install(runtime.handle().clone());
    let _locale = install_test_theme(cx);
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    seed_rail_canvas(&handle, &runtime, &path, RAIL_ENTITY_XML);
    let original_bytes = runtime
        .block_on(handle.read_project_file(&path))
        .expect("canvas read");
    let view = runtime
        .block_on(handle.open_semantic_canvas(&path))
        .expect("canvas view");
    let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
    let panel = cx.update(|cx| cx.new(|cx| SemanticCanvasPanel::from_view(state, view, cx)));
    let host = cx.new(|_| PluginPanelHost {
        panel: panel.clone(),
    });
    let (_, window) = cx.add_window_view(|window, cx| Root::new(host, window, cx));
    wait_for_projection_cards(window, &runtime, &panel, 3);
    let rail_entity = app::NodeId::parse("rail:linxiao").expect("rail node id");
    window.update(|window, cx| {
        panel.update(cx, |panel, cx| panel.focus_node(&rail_entity, window, cx));
        window.dispatch_action(Box::new(SemanticCanvasDelete), cx);
    });
    window.run_until_parked();
    let after_delete = runtime
        .block_on(handle.read_project_file(&path))
        .expect("canvas read after delete");
    assert_eq!(after_delete, original_bytes);

    let anchor = NodeId::parse("rail-top").expect("stored card id");
    window.update(|window, cx| {
        panel.update(cx, |panel, cx| panel.focus_node(&anchor, window, cx));
        window.dispatch_action(Box::new(SemanticCanvasArrange), cx);
    });
    for _ in 0..300 {
        window.update(|window, _| window.refresh());
        window.run_until_parked();
        runtime.block_on(async {
            tokio::time::sleep(Duration::from_millis(10)).await;
        });
        let current = runtime
            .block_on(handle.read_project_file(&path))
            .expect("canvas read after arrange");
        if current != original_bytes {
            break;
        }
    }
    let saved = runtime
        .block_on(handle.read_project_file(&path))
        .expect("canvas read after arrange");
    assert_ne!(saved, original_bytes, "arrangement must commit a canvas save");
    let saved_text = String::from_utf8(saved.clone()).expect("canvas text");
    assert!(!saved_text.contains("rail:"), "rail ids must never be saved");
    let saved_document = CanvasDocument::parse(&saved).expect("saved canvas parsed");
    let ids: Vec<&str> = saved_document
        .layouts()
        .iter()
        .map(|entry| entry.id().as_str())
        .collect();
    assert_eq!(ids, ["rail-top", "rail-bottom"]);
    let expected_stored = NodeId::parse("rail-top").expect("stored card id");
    let expected_bottom = NodeId::parse("rail-bottom").expect("stored card id");
    window.update(|window, cx| {
        panel.read_with(cx, |panel, _cx| {
            let cards = panel.projection().cards();
            assert!(cards
                .iter()
                .any(|card| card.id() == &expected_stored && !card.derived()));
            assert!(cards
                .iter()
                .any(|card| card.id() == &expected_bottom && !card.derived()));
            let rail_cards: Vec<_> = cards.iter().filter(|card| card.derived()).collect();
            assert_eq!(rail_cards.len(), 1);
            assert!(rail_cards
                .iter()
                .all(|card| card.address() != Some("script/s01")));
            let leftmost = cards
                .iter()
                .filter(|card| !card.derived())
                .map(|card| card.position().x())
                .fold(f64::INFINITY, f64::min);
            assert!(rail_cards
                .iter()
                .all(|card| card.position().x() < leftmost));
            let mut ys: Vec<f64> = rail_cards.iter().map(|card| card.position().y()).collect();
            let sorted = {
                let mut sorted = ys.clone();
                sorted.sort_by(f64::total_cmp);
                sorted
            };
            ys.sort_by(f64::total_cmp);
            assert_eq!(ys, sorted);
        });
        window.render_frame(cx);
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[test]
fn reference_rail_groups_by_type_and_lines_up_with_the_cards_that_use_it() {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    for (id, entity_type) in [("inn", "location"), ("cook10", "character"), ("cook2", "character")]
    {
        write(
            &handle,
            &runtime,
            &format!("entities/{id}.xml"),
            &format!(
                "<entity id=\"{id}\" kind=\"{entity_type}\" name=\"{id}\">\n  <summary>{id}</summary>\n  <variant id=\"default\" name=\"base\">\n    <desc>{id}</desc>\n  </variant>\n  <variant id=\"armor\" name=\"armor\">\n    <desc>{id}</desc>\n  </variant>\n</entity>\n"
            ),
        );
    }
    for (id, prompt) in [
        ("top", "@{inn} @{cook2/armor}"),
        ("bottom", "@{cook10} @{cook2}"),
    ] {
        write(
            &handle,
            &runtime,
            &format!("canvases/main/nodes/{id}.xml"),
            &format!(
                "<image-gen id=\"{id}\" name=\"{id}\">\n  <params model=\"image-preview\" provider=\"studio\" />\n  <prompt>{prompt}</prompt>\n</image-gen>\n"
            ),
        );
    }
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
    let document = canvas_with_layout(&[("top", 420.0, 0.0), ("bottom", 420.0, 320.0)]);
    let projection = project_semantic_canvas(&document, &snapshot(&handle));
    let rail: Vec<(&str, f64, f64)> = projection
        .cards()
        .iter()
        .filter(|card| card.derived())
        .map(|card| (card.id().as_str(), card.position().x(), card.position().y()))
        .collect();
    assert_eq!(
        rail,
        [
            ("rail:cook2~armor", -20.0, 0.0),
            ("rail:cook2", -20.0, 376.0),
            ("rail:cook10", -20.0, 752.0),
            ("rail:inn", -20.0, 1128.0),
        ]
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[test]
fn reference_rail_derives_global_objects_with_lines() {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write(&handle, &runtime, "entities/linxiao.xml", RAIL_ENTITY_XML);
    write(&handle, &runtime, "docs/script.md", SCRIPT_DOC);
    write(&handle, &runtime, "canvases/main/nodes/rail-top.xml", RAIL_TOP_NODE);
    write(&handle, &runtime, "canvases/main/nodes/rail-bottom.xml", RAIL_BOTTOM_NODE);
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
    let snapshot = snapshot(&handle);
    let document = canvas_with_layout(&[("rail-top", 420.0, 0.0), ("rail-bottom", 420.0, 320.0)]);
    let projection = project_semantic_canvas(&document, &snapshot);
    let rail_cards: Vec<_> = projection
        .cards()
        .iter()
        .filter(|card| card.derived())
        .collect();
    assert_eq!(rail_cards.len(), 1);
    assert_eq!(rail_cards[0].address(), Some("linxiao"));
    assert_eq!(rail_cards[0].title().as_ref(), "林霄");
    assert_eq!(rail_cards[0].id().as_str(), "rail:linxiao");
    assert_eq!(rail_cards[0].thumbnail(), Some("media/imports/linxiao.png"));
    assert_eq!(projection.cards().first().map(SemanticCard::derived), Some(true));
    assert!(rail_cards[0].position().x() < 420.0);
    assert!(projection.cards().iter().all(|card| {
        !matches!(card.address(), Some("script") | Some("script/s01"))
    }));
    assert!(projection
        .lines()
        .iter()
        .all(|line| line.address() != "script/s01"));

    let rail_entity = rail_cards[0].id().as_str();
    let lines: Vec<(String, String, ProjectionPurpose, String)> = projection
        .lines()
        .iter()
        .filter(|line| line.source().as_str().starts_with("rail:"))
        .map(|line| {
            (
                line.source().as_str().to_owned(),
                line.target().as_str().to_owned(),
                line.purpose(),
                line.address().to_owned(),
            )
        })
        .collect();
    assert!(lines.contains(&(
        rail_entity.to_owned(),
        "rail-top".to_owned(),
        ProjectionPurpose::Prompt,
        "linxiao".to_owned(),
    )));
    assert!(
        lines.iter().any(|(source, target, purpose, address)| {
            source == rail_entity
                && target == "rail-bottom"
                && *purpose == ProjectionPurpose::Input
                && address == "linxiao"
        }),
        "missing rail entity input line: {lines:?}"
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[test]
fn an_unknown_node_file_opens_without_a_card_and_stays_unchanged() {
    const UNKNOWN_NODE: &str = r#"<text-gen id="talk" name="Talk">
  <params provider="studio" model="writer" vision="true" />
  <prompt>Write a line.</prompt>
</text-gen>
"#;
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    let project = directory.path();
    write(&handle, &runtime, "canvases/main/nodes/rail-top.xml", RAIL_TOP_NODE);
    let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    replace_canvas(
        &handle,
        &runtime,
        &path,
        &canvas_with_layout(&[("rail-top", 420.0, 0.0), ("talk", 420.0, 320.0)]),
    );
    runtime
        .block_on(handle.close_project())
        .expect("project closed");
    let node_path = project.join("canvases/main/nodes/talk.xml");
    let result_path = project.join("canvases/main/results/talk.md");
    std::fs::create_dir_all(project.join("canvases/main/results")).expect("results directory");
    std::fs::write(&node_path, UNKNOWN_NODE).expect("node file");
    std::fs::write(&result_path, "An adopted line.\n").expect("result file");

    runtime
        .block_on(handle.open_semantic_project(ProjectLocation::new(project.to_path_buf())))
        .expect("project opens");
    let view = runtime
        .block_on(handle.open_semantic_canvas(&path))
        .expect("canvas view");
    let projection = project_semantic_canvas(view.document(), &snapshot(&handle));
    let ids: Vec<_> = projection
        .cards()
        .iter()
        .filter(|card| !card.derived())
        .map(|card| card.id().as_str())
        .collect();
    assert_eq!(ids, ["rail-top"]);

    runtime.block_on(harness.shutdown()).expect("test shutdown");
    assert_eq!(
        std::fs::read_to_string(&node_path).expect("node file kept"),
        UNKNOWN_NODE
    );
    assert_eq!(
        std::fs::read_to_string(&result_path).expect("result file kept"),
        "An adopted line.\n"
    );
}

#[test]
fn projection_ignores_stale_layout_entries_and_creates_cards_without_layout() {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write(&handle, &runtime, "entities/linxiao.xml", ENTITY_XML);
    write(&handle, &runtime, "docs/script.md", SCRIPT_DOC);
    write(&handle, &runtime, "canvases/main/nodes/rail-top.xml", RAIL_TOP_NODE);
    write(&handle, &runtime, "canvases/main/nodes/rail-bottom.xml", RAIL_BOTTOM_NODE);
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
    let snapshot = snapshot(&handle);
    let document = canvas_with_layout(&[("stale-ghost", 64.0, 0.0)]);
    let projection = project_semantic_canvas(&document, &snapshot);
    let stored: Vec<_> = projection
        .cards()
        .iter()
        .filter(|card| !card.derived())
        .collect();
    let mut stored_ids: Vec<_> = stored.iter().map(|card| card.id().as_str()).collect();
    stored_ids.sort();
    assert_eq!(stored_ids, vec!["rail-bottom", "rail-top"]);
    assert!(projection.cards().iter().all(|card| card.id().as_str() != "stale-ghost"));
    let rail_cards: Vec<_> = projection
        .cards()
        .iter()
        .filter(|card| card.derived())
        .collect();
    assert_eq!(rail_cards.len(), 1);
    assert!(projection.lines().iter().any(|line| {
        line.source().as_str() == "rail:linxiao"
            && line.target().as_str() == "rail-top"
            && line.purpose() == ProjectionPurpose::Prompt
    }));
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[test]
fn projection_lines_follow_prompt_inputs_and_rail_cards() {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    seed(&handle, &runtime);

    let snapshot = snapshot(&handle);
    let document = canvas_with_layout(&[("shot", 400.0, 0.0)]);
    let projection = project_semantic_canvas(&document, &snapshot);

    assert_eq!(projection.cards().len(), 3);
    assert!(projection.unresolved().is_empty());

    let prompt_lines: Vec<_> = projection
        .lines()
        .iter()
        .filter(|line| line.purpose() == ProjectionPurpose::Prompt)
        .collect();
    assert_eq!(prompt_lines.len(), 1);
    assert_eq!(prompt_lines[0].source().as_str(), "rail:linxiao");
    assert_eq!(prompt_lines[0].target().as_str(), "shot");
    assert_eq!(prompt_lines[0].count(), 2);
    assert_eq!(prompt_lines[0].address(), "linxiao");

    let input_lines: Vec<_> = projection
        .lines()
        .iter()
        .filter(|line| line.purpose() == ProjectionPurpose::Input)
        .collect();
    assert_eq!(input_lines.len(), 1);
    assert_eq!(input_lines[0].source().as_str(), "rail:inn");
    assert_eq!(input_lines[0].target().as_str(), "shot");
    assert_eq!(input_lines[0].roles(), ["first-frame"]);
    let input_edge = projection_edge_id(input_lines[0]);
    assert_eq!(input_edge, "rail:inn:shot:input:inn");
    assert_eq!(
        line_for_edge(&projection, &input_edge).map(|line| line.source().as_str()),
        Some("rail:inn")
    );
    assert_eq!(
        projection_edge_id(prompt_lines[0]),
        "rail:linxiao:shot:prompt:linxiao"
    );

    let shot = projection
        .card(&NodeId::parse("shot").expect("node id"))
        .expect("generation card");
    assert_eq!(shot.generation(), Some(SemanticGenerationCategory::Video));
    assert_eq!(shot.status(), SemanticCardStatus::Missing);

    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[test]
fn projection_keeps_each_variant_binding_as_its_own_line() {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write(
        &handle,
        &runtime,
        "entities/hero.xml",
        r#"<entity id="hero" kind="character" name="Hero">
  <variant id="default" name="Young">
    <desc>Black hair.</desc>
  </variant>
  <variant id="armor" name="Armored">
    <desc>Steel plate.</desc>
  </variant>
</entity>
"#,
    );
    write(
        &handle,
        &runtime,
        "canvases/main/nodes/poster.xml",
        r#"<image-gen id="poster" name="Poster">
  <params model="image-preview" provider="studio" />
  <inputs>
    <ref role="reference-image" target="hero/default" />
    <ref role="reference-image" target="hero/armor" />
  </inputs>
  <prompt>@{hero} poster</prompt>
</image-gen>
"#,
    );
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
    let snapshot = snapshot(&handle);
    let document = canvas_with_layout(&[("poster", 400.0, 0.0)]);
    let projection = project_semantic_canvas(&document, &snapshot);
    let input_lines = projection
        .lines()
        .iter()
        .filter(|line| line.purpose() == ProjectionPurpose::Input)
        .collect::<Vec<_>>();
    assert_eq!(input_lines.len(), 2);
    let mut addresses = input_lines
        .iter()
        .map(|line| line.address().to_owned())
        .collect::<Vec<_>>();
    addresses.sort();
    assert_eq!(addresses, ["hero/armor", "hero/default"]);
    let default_line = input_lines
        .iter()
        .find(|line| line.address() == "hero/default")
        .expect("default line");
    assert_eq!(default_line.source().as_str(), "rail:hero");
    assert_eq!(default_line.target().as_str(), "poster");
    let armor_line = input_lines
        .iter()
        .find(|line| line.address() == "hero/armor")
        .expect("armor line");
    assert_eq!(armor_line.source().as_str(), "rail:hero~armor");
    assert_ne!(
        projection_edge_id(default_line),
        projection_edge_id(armor_line)
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[test]
fn role_selection_lists_only_valid_roles_and_marks_replacement() {
    let image_roles = role_options(
        SemanticGenerationCategory::Video,
        ReferenceMedia::Image,
        &["first-frame".to_owned()],
    );
    let first_frame = image_roles
        .iter()
        .find(|option| option.role() == SemanticRole::FirstFrame)
        .expect("first frame role");
    assert!(first_frame.taken());
    assert!(first_frame.replaces());
    let last_frame = image_roles
        .iter()
        .find(|option| option.role() == SemanticRole::LastFrame)
        .expect("last frame role");
    assert!(!last_frame.taken());
    assert!(!last_frame.replaces());
    assert!(
        !image_roles
            .iter()
            .any(|option| option.role() == SemanticRole::VoiceReference)
    );

    let video_source = role_options(
        SemanticGenerationCategory::Video,
        ReferenceMedia::Video,
        &[],
    );
    assert_eq!(
        video_source
            .iter()
            .map(|option| option.role())
            .collect::<Vec<_>>(),
        vec![SemanticRole::ReferenceVideo]
    );

    let audio_source = role_options(
        SemanticGenerationCategory::Video,
        ReferenceMedia::Audio,
        &[],
    );
    assert_eq!(
        audio_source
            .iter()
            .map(|option| option.role())
            .collect::<Vec<_>>(),
        vec![SemanticRole::AudioReference, SemanticRole::LipSyncAudio]
    );

    let image_generation = role_options(
        SemanticGenerationCategory::Image,
        ReferenceMedia::Image,
        &[],
    );
    assert!(
        !image_generation
            .iter()
            .any(|option| option.role() == SemanticRole::FirstFrame)
    );
    assert!(
        image_generation
            .iter()
            .any(|option| option.role() == SemanticRole::StyleReference)
    );

    let repeated_mask = role_options(
        SemanticGenerationCategory::Image,
        ReferenceMedia::Image,
        &["inpaint-mask".to_owned()],
    );
    let mask = repeated_mask
        .iter()
        .find(|option| option.role() == SemanticRole::InpaintMask)
        .expect("inpaint mask role");
    assert!(mask.taken());
    assert!(!mask.replaces());
}

#[test]
fn invalid_prompt_drop_reference_is_rejected() {
    assert_eq!(
        preview_prompt_drop("a rainy inn", "not a reference"),
        Err(DropRefusal::InvalidReference)
    );
}

#[test]
fn projection_links_raw_media_nodes_by_path() {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write(&handle, &runtime, "entities/linxiao.xml", ENTITY_XML);
    write(&handle, &runtime, "canvases/main/nodes/look.xml", MEDIA_PROMPT_XML);
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");

    let media = CanvasNode::new(
        NodeId::parse("m1").expect("node id"),
        CanvasNodeData::Media(
            MediaContent::new("media/imports/portrait.png".to_owned()).expect("media content"),
        ),
        Point::new(64.0, 32.0).expect("point"),
    );
    let document = CanvasDocument::new("main".to_owned(), "主画布".to_owned())
        .expect("canvas")
        .with_layout(vec![NodeLayout::new(
            NodeId::parse("look").expect("node id"),
            Point::new(400.0, 32.0).expect("point"),
        )])
        .unwrap()
        .with_nodes(vec![media])
        .expect("nodes");
    let snapshot = snapshot(&handle);
    let projection = project_semantic_canvas(&document, &snapshot);

    let line = projection
        .lines()
        .iter()
        .find(|line| line.purpose() == ProjectionPurpose::Prompt)
        .expect("prompt line");
    assert_eq!(line.source().as_str(), "m1");
    assert_eq!(line.target().as_str(), "look");
    assert_eq!(line.address(), "media:imports/portrait.png");

    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[test]
fn connection_ports_select_the_role_or_prompt_drop() {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    seed(&handle, &runtime);

    let snapshot = snapshot(&handle);
    let projection =
        project_semantic_canvas(&canvas_with_layout(&[("shot", 400.0, 0.0)]), &snapshot);
    let port = |node: &str, port: &str| {
        let mut reference = PortRef::default();
        reference.node = node_graph::NodeId::new(node);
        reference.port = PortId::new(port);
        reference
    };
    let from = port("rail:linxiao", "out");
    let to_role = port("shot", "in");
    let role = connection_target(&projection, &from, &to_role).expect("role target");
    assert_eq!(role.consumer().as_str(), "shot");
    assert_eq!(role.address(), "linxiao");
    assert_eq!(role.purpose(), ProjectionPurpose::Input);

    let to_prompt = port("shot", "prompt");
    let prompt = connection_target(&projection, &from, &to_prompt).expect("prompt target");
    assert_eq!(prompt.purpose(), ProjectionPurpose::Prompt);

    let to_source = port("rail:linxiao", "in");
    assert!(connection_target(&projection, &from, &to_source).is_none());
    let to_output = port("shot", "out");
    assert!(connection_target(&projection, &from, &to_output).is_none());

    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[test]
fn status_badges_follow_semantic_node_state() {
    assert_eq!(
        SemanticCardStatus::from_node_state(Some(NodeState::Ready)),
        SemanticCardStatus::Ready
    );
    assert_eq!(
        SemanticCardStatus::from_node_state(Some(NodeState::MissingOutput)),
        SemanticCardStatus::Missing
    );
    assert_eq!(
        SemanticCardStatus::from_node_state(Some(NodeState::Invalid)),
        SemanticCardStatus::Invalid
    );
    assert_eq!(
        SemanticCardStatus::from_node_state(None),
        SemanticCardStatus::Neutral
    );
}

#[test]
fn scene_tools_are_offered_for_image_generation_only() {
    assert_eq!(
        scene_tools(SemanticGenerationCategory::Image),
        vec![
            SceneTool::Panorama,
            SceneTool::Relighting,
            SceneTool::MultiAngle
        ]
    );
    assert!(scene_tools(SemanticGenerationCategory::Video).is_empty());
    assert!(scene_tools(SemanticGenerationCategory::Audio).is_empty());
}

#[test]
fn prompt_drop_previews_the_appended_reference() {
    let preview = preview_prompt_drop("a rainy inn", "linxiao").expect("preview");
    assert_eq!(preview.before(), "a rainy inn");
    assert_eq!(preview.reference(), "@{linxiao}");
    assert_eq!(preview.after(), "a rainy inn @{linxiao}");

    let empty = preview_prompt_drop("  ", "linxiao").expect("preview");
    assert_eq!(empty.after(), "@{linxiao}");
}

#[test]
fn canvas_actions_create_a_generation_node_and_layout_in_one_undo_step() {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    seed(&handle, &runtime);

    let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    let actions = SemanticCanvasActions::new(handle.clone(), path.clone());
    let epoch = handle.project_epoch().expect("epoch");
    let request = SemanticGenerationNodeRequest::new(epoch, "Poster", GenerationKind::Image)
        .with_model(SemanticGenerationModel::explicit("studio", "image-preview"));
    let receipt = runtime
        .block_on(actions.create_generation_node_and_mount(
            request,
            Point::new(32.0, 64.0).expect("point"),
        ))
        .expect("created");
    let card_id = NodeId::parse(receipt.id().as_str()).expect("node id");
    let node_path = receipt.path().clone();
    let bytes = runtime
        .block_on(handle.read_project_file(&path))
        .expect("canvas read");
    let document = CanvasDocument::parse(&bytes).expect("canvas parsed");
    let layout = document.layout(&card_id).expect("layout entry");
    assert_eq!(layout.position(), Point::new(32.0, 64.0).expect("point"));
    assert_eq!(receipt.canvas().expect("canvas receipt").node_ids(), [card_id.clone()]);
    assert!(
        runtime
            .block_on(handle.read_project_file(&node_path))
            .is_ok()
    );

    runtime
        .block_on(handle.undo_project())
        .expect("undo")
        .expect("undo step");
    let bytes = runtime
        .block_on(handle.read_project_file(&path))
        .expect("canvas read");
    let document = CanvasDocument::parse(&bytes).expect("canvas parsed");
    assert!(document.layout(&card_id).is_none());
    assert!(runtime.block_on(handle.read_project_file(&node_path)).is_err());
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[test]
fn generation_prompt_reads_the_prompt_body() {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    seed(&handle, &runtime);

    let snapshot = snapshot(&handle);
    let row = snapshot.resolve_row("shot").expect("generation row");
    assert_eq!(
        generation_prompt(&snapshot, row).as_deref(),
        Some("@{linxiao} 缓缓转身，@{linxiao} 停住。")
    );
    assert_eq!(Target::parse("shot").expect("target").as_str(), "shot");

    runtime.block_on(harness.shutdown()).expect("test shutdown");
}
#[test]
fn prompt_drop_appends_through_one_text_patch() {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    seed(&handle, &runtime);

    let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    let actions = SemanticCanvasActions::new(handle.clone(), path);
    let preview = runtime
        .block_on(actions.append_prompt_reference("canvases/main/nodes/shot.xml", "inn"))
        .expect("prompt appended");
    assert_eq!(preview.reference(), "@{inn}");

    let shot_path = WorkspacePath::parse("canvases/main/nodes/shot.xml").expect("node path");
    let bytes = runtime
        .block_on(handle.read_project_file(&shot_path))
        .expect("node read");
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("停住。 @{inn}</prompt>"));
    let snapshot = snapshot(&handle);
    let row = snapshot.resolve_row("shot").expect("generation row");
    assert_eq!(existing_input_roles(&snapshot, row), ["first-frame"]);

    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[test]
fn prompt_drop_rejects_document_references() {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    seed(&handle, &runtime);
    write(&handle, &runtime, "docs/script.md", SCRIPT_DOC);
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");

    let snapshot = snapshot(&handle);
    for document in ["script", "script/s01"] {
        assert_eq!(
            prompt_drop_refusal(&snapshot, &app::SymbolScope::Global, document),
            Err(DropRefusal::DocumentReferenceNotAllowed)
        );
    }
    assert_eq!(
        prompt_drop_refusal(&snapshot, &app::SymbolScope::Global, "linxiao"),
        Ok(())
    );

    let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    let actions = SemanticCanvasActions::new(handle.clone(), path);
    let error = runtime
        .block_on(actions.append_prompt_reference("canvases/main/nodes/shot.xml", "script/s01"))
        .expect_err("media node rejects document references");
    assert_eq!(
        error.code().as_str(),
        "canvas.semantic.prompt_drop.document_not_allowed"
    );
    let shot_path = WorkspacePath::parse("canvases/main/nodes/shot.xml").expect("node path");
    let shot = String::from_utf8(
        runtime
            .block_on(handle.read_project_file(&shot_path))
            .expect("shot read"),
    )
    .expect("shot text");
    assert!(!shot.contains("@{script/s01}"));
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn the_semantic_panel_hosts_the_run_bar_and_candidate_strip(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    ui::state::runtime::install(runtime.handle().clone());
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    seed(&handle, &runtime);
    let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    let bytes = canvas_with_layout(&[("shot", 400.0, 0.0)])
        .to_bytes()
        .expect("canvas bytes");
    let text = String::from_utf8(bytes).expect("canvas text");
    let revision = handle
        .semantic_source_revision(&path)
        .expect("canvas revision")
        .expect("revision");
    runtime
        .block_on(handle.write_project_file(&path, &text, Some(revision)))
        .expect("canvas written");
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
    let view = runtime
        .block_on(handle.open_semantic_canvas(&path))
        .expect("canvas view");
    let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
    let panel = cx.update(|cx| cx.new(|cx| SemanticCanvasPanel::from_view(state, view, cx)));
    panel.update(cx, |panel, cx| {
        assert!(panel.candidate_strip().is_none());
        panel.focus_node_on_layout(&NodeId::parse("shot").expect("generation card"), cx);
        assert!(panel.candidate_strip().is_some());
        let _run_bar: Entity<ui::canvas::run_bar::RunBar> = panel.run_bar().clone();
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn candidate_strip_stays_inside_the_canvas_insets(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    ui::state::runtime::install(runtime.handle().clone());
    let _locale = install_test_theme(cx);
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    seed(&handle, &runtime);
    let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    replace_canvas(
        &handle,
        &runtime,
        &path,
        &canvas_with_layout(&[("shot", 400.0, 0.0)]),
    );
    let view = runtime
        .block_on(handle.open_semantic_canvas(&path))
        .expect("canvas view");
    let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
    let panel = cx.update(|cx| cx.new(|cx| SemanticCanvasPanel::from_view(state, view, cx)));
    panel.update(cx, |panel, cx| {
        panel.set_canvas_insets(CanvasInsets::new(px(180.0), px(140.0)), cx);
        panel.focus_node_on_layout(&NodeId::parse("shot").expect("generation card"), cx);
    });
    let (padding, margin) = cx.update(|cx| {
        let style = &cx.global::<AppTheme>().style;
        (
            f32::from(style.space.panel_padding),
            f32::from(style.layout.canvas_edge_margin),
        )
    });
    let (_root, window) = cx.add_window_view(|window, cx| {
        Root::new(panel.clone(), window, cx)
    });
    window.update(|window, cx| {
        window.resize(size(px(1000.0), px(700.0)));
        window.bounds_changed(cx);
        window.render_frame(cx);
        window.render_frame(cx);
    });
    window.update(|window, _| {
        let surface = window.find("semantic-canvas-surface").bounds();
        let strip = window.find("candidate-strip-shot").bounds();
        let toolbar_add = window.find("semantic-canvas-add").bounds();
        let surface_left = f32::from(surface.origin.x);
        let surface_right = surface_left + f32::from(surface.size.width);
        let strip_left = f32::from(strip.origin.x);
        let strip_right = strip_left + f32::from(strip.size.width);
        assert!((f32::from(surface.size.width) - 1000.0).abs() < 1.5);
        assert!((strip_left - (surface_left + 180.0 + padding)).abs() < 1.5);
        assert!((strip_right - (surface_right - 140.0 - padding)).abs() < 1.5);
        assert!(f32::from(toolbar_add.origin.x) >= surface_left + 180.0 + margin - 1.5);
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn fit_view_keeps_the_top_left_card_clear_of_the_canvas_toolbar(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    ui::state::runtime::install(runtime.handle().clone());
    let _locale = install_test_theme(cx);
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    seed(&handle, &runtime);
    let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    replace_canvas(
        &handle,
        &runtime,
        &path,
        &canvas_with_layout(&[("shot", 0.0, 0.0)]),
    );
    let view = runtime
        .block_on(handle.open_semantic_canvas(&path))
        .expect("canvas view");
    let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
    let panel = cx.update(|cx| cx.new(|cx| SemanticCanvasPanel::from_view(state, view, cx)));
    let (_root, window) = cx.add_window_view(|window, cx| Root::new(panel.clone(), window, cx));
    window.update(|_, cx| cx.set_reduce_motion(true));
    window.update(|window, cx| {
        window.resize(size(px(960.0), px(700.0)));
        window.bounds_changed(cx);
        window.render_frame(cx);
        window.render_frame(cx);
    });
    window.update(|window, cx| {
        panel.update(cx, |panel, _| panel.fit_to_view(window));
    });
    for _ in 0..4 {
        window.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        });
        window.run_until_parked();
    }
    let toolbar = window.update(|window, _| window.find("semantic-canvas-toolbar").bounds());
    let rail = window.update(|window, _| window.find("semantic-card-rail:linxiao").bounds());
    let shot = window.update(|window, _| window.find("semantic-card-shot").bounds());
    let overlaps = |card: gpui_kit::Bounds<gpui_kit::Pixels>| {
        let card_left = f32::from(card.origin.x);
        let card_top = f32::from(card.origin.y);
        let card_right = card_left + f32::from(card.size.width);
        let card_bottom = card_top + f32::from(card.size.height);
        let bar_left = f32::from(toolbar.origin.x);
        let bar_top = f32::from(toolbar.origin.y);
        let bar_right = bar_left + f32::from(toolbar.size.width);
        let bar_bottom = bar_top + f32::from(toolbar.size.height);
        card_left < bar_right
            && bar_left < card_right
            && card_top < bar_bottom
            && bar_top < card_bottom
    };
    assert!(!overlaps(rail), "fitted rail card overlaps the canvas toolbar");
    assert!(!overlaps(shot), "fitted card overlaps the canvas toolbar");
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn fit_view_frames_the_isolated_generation_sample_inside_the_uncovered_canvas(
    cx: &mut TestAppContext,
) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    ui::state::runtime::install(runtime.handle().clone());
    let _locale = install_test_theme(cx);
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write(&handle, &runtime, "entities/linxiao.xml", ENTITY_XML);
    write(&handle, &runtime, "entities/inn.xml", LOCATION_XML);
    write(
        &handle,
        &runtime,
        "canvases/main/nodes/shot01.xml",
        "<image-gen id=\"shot01\" name=\"Shot\">\n  <params provider=\"studio\" model=\"image-preview\" />\n  <inputs>\n    <ref role=\"style-reference\" target=\"inn\" />\n  </inputs>\n  <prompt>@{linxiao} at @{inn}.</prompt>\n</image-gen>\n",
    );
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
    let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    let view = runtime
        .block_on(handle.open_semantic_canvas(&path))
        .expect("canvas view");
    let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
    let panel = cx.update(|cx| cx.new(|cx| SemanticCanvasPanel::from_view(state, view, cx)));
    panel.update(cx, |panel, cx| {
        panel.set_canvas_insets(CanvasInsets::new(px(232.0), px(400.0)), cx);
    });
    let (_root, window) = cx.add_window_view(|window, cx| Root::new(panel.clone(), window, cx));
    window.update(|_, cx| cx.set_reduce_motion(true));
    window.update(|window, cx| {
        window.resize(size(px(1280.0), px(800.0)));
        window.bounds_changed(cx);
        window.render_frame(cx);
        window.render_frame(cx);
    });
    for _ in 0..2 {
        window.update(|window, cx| {
            panel.update(cx, |panel, _| panel.fit_to_view(window));
        });
        for _ in 0..4 {
            window.update(|window, cx| {
                window.simulate_next_frame(cx);
                window.render_frame(cx);
            });
            window.run_until_parked();
        }
    }
    let (surface, toolbar, zoom_bar, cards) = window.update(|window, _| {
        let surface = window.find("semantic-canvas-surface").bounds();
        let toolbar = window.find("semantic-canvas-toolbar").bounds();
        let zoom_bar = window.find("semantic-canvas-zoom").bounds();
        let cards = [
            ("shot01", window.find("semantic-card-shot01").bounds()),
            (
                "rail:linxiao",
                window.find("semantic-card-rail:linxiao").bounds(),
            ),
            ("rail:inn", window.find("semantic-card-rail:inn").bounds()),
        ];
        (surface, toolbar, zoom_bar, cards)
    });
    let visible_left = f32::from(surface.origin.x) + 232.0;
    let visible_right = f32::from(surface.origin.x) + f32::from(surface.size.width) - 400.0;
    let toolbar_bottom = f32::from(toolbar.origin.y) + f32::from(toolbar.size.height);
    let zoom_bar_top = f32::from(zoom_bar.origin.y);
    for (id, card) in cards {
        let card_left = f32::from(card.origin.x);
        let card_top = f32::from(card.origin.y);
        let card_right = card_left + f32::from(card.size.width);
        let card_bottom = card_top + f32::from(card.size.height);
        assert!(
            card_left >= visible_left - 1.5 && card_right <= visible_right + 1.5,
            "fitted {id} card escapes the uncovered canvas width: {card_left}..{card_right} vs {visible_left}..{visible_right}"
        );
        assert!(
            card_top >= toolbar_bottom - 1.5,
            "fitted {id} card overlaps the canvas toolbar: card top {card_top}, toolbar bottom {toolbar_bottom}"
        );
        assert!(
            card_bottom <= zoom_bar_top + 1.5,
            "fitted {id} card overlaps the canvas zoom bar: card bottom {card_bottom}, zoom bar top {zoom_bar_top}"
        );
    }
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn compact_fit_at_minimum_zoom_keeps_tall_graph_clear_of_canvas_chrome(
    cx: &mut TestAppContext,
) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    ui::state::runtime::install(runtime.handle().clone());
    let _locale = install_test_theme(cx);
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    let nodes = (0..8)
        .flat_map(|row| {
            (0..4).map(move |column| {
                CanvasNode::new(
                    NodeId::parse(&format!("note-{row}-{column}")).expect("node id"),
                    CanvasNodeData::Note(NoteContent::new(format!("note {row} {column}"))),
                    Point::new((column * 500) as f64, (row * 400) as f64).expect("point"),
                )
                .with_size(app::Size::new(320.0, 200.0).expect("size"))
            })
        })
        .collect::<Vec<_>>();
    let document = CanvasDocument::new("main".to_owned(), "主画布".to_owned())
        .expect("canvas")
        .with_nodes(nodes)
        .expect("nodes");
    replace_canvas(&handle, &runtime, &path, &document);
    let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
    let prefs = cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), None, cx)));
    let (shell, window) =
        cx.add_window_view(|window, cx| WorkspaceShell::new(state, prefs, window, cx));
    window.update(|_, cx| cx.set_reduce_motion(true));
    window.update(|window, cx| {
        window.resize(size(px(960.0), px(700.0)));
        window.bounds_changed(cx);
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        shell.update(cx, |shell, cx| {
            shell.open_target(WorkspaceTabTarget::Canvas(path.clone()), window, cx);
        });
    });
    let mut panel = None;
    for _ in 0..300 {
        window.run_until_parked();
        if let Some(found) = window.update(|_, cx| shell.read(cx).semantic_canvas_panel().cloned())
        {
            panel = Some(found);
            break;
        }
        runtime.block_on(async {
            tokio::time::sleep(Duration::from_millis(10)).await;
        });
    }
    let panel = panel.expect("canvas panel opened");
    wait_for_projection_cards(window, &runtime, &panel, 32);
    for _ in 0..2 {
        window.update(|window, cx| window.render_frame(cx));
        window.run_until_parked();
    }
    window.update(|window, cx| window.click("semantic-canvas-fit", cx));
    for _ in 0..4 {
        window.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        });
        window.run_until_parked();
    }
    let (surface, toolbar, zoom_bar, cards, zoom) = window.update(|window, cx| {
        let surface = window.find("semantic-canvas-surface").bounds();
        let toolbar = window.find("semantic-canvas-toolbar").bounds();
        let zoom_bar = window.find("semantic-canvas-zoom").bounds();
        let panel = panel.read(cx);
        let viewport = panel.viewport();
        let cards: Vec<_> = panel
            .projection()
            .cards()
            .iter()
            .map(|card| {
                let position = card.position();
                let card_size = card.size().unwrap_or_default();
                gpui_kit::Bounds::new(
                    point(
                        surface.origin.x
                            + px(position.x() as f32 * viewport.zoom + viewport.offset.x),
                        surface.origin.y
                            + px(position.y() as f32 * viewport.zoom + viewport.offset.y),
                    ),
                    size(
                        px(card_size.width * viewport.zoom),
                        px(card_size.height * viewport.zoom),
                    ),
                )
            })
            .collect();
        (surface, toolbar, zoom_bar, cards, viewport.zoom)
    });
    let rect = |bounds: gpui_kit::Bounds<gpui_kit::Pixels>| {
        let left = f32::from(bounds.origin.x);
        let top = f32::from(bounds.origin.y);
        (
            left,
            top,
            left + f32::from(bounds.size.width),
            top + f32::from(bounds.size.height),
        )
    };
    let overlaps = |card: (f32, f32, f32, f32), chrome: (f32, f32, f32, f32)| {
        card.0 < chrome.2
            && chrome.0 < card.2
            && card.1 < chrome.3
            && chrome.1 < card.3
    };
    let surface = rect(surface);
    let toolbar = rect(toolbar);
    let zoom_bar = rect(zoom_bar);
    assert!(
        (zoom - app::Viewport::MIN_ZOOM as f32).abs() < 1e-4,
        "expected the minimum-zoom fit case, got {zoom}"
    );
    for (index, card) in cards.into_iter().map(rect).enumerate() {
        assert!(
            card.0 >= surface.0 - 1.5
                && card.1 >= surface.1 - 1.5
                && card.2 <= surface.2 + 1.5
                && card.3 <= surface.3 + 1.5,
            "fitted card {index} is clipped by the canvas surface: card {card:?}, surface {surface:?}"
        );
        assert!(
            !overlaps(card, toolbar),
            "fitted card {index} overlaps the canvas toolbar"
        );
        assert!(
            !overlaps(card, zoom_bar),
            "fitted card {index} overlaps the canvas zoom bar"
        );
    }
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[test]
fn image_paths_are_refused_when_any_file_is_not_an_image() {
    let temp = tempfile::tempdir().expect("temp");
    let image = temp.path().join("photo.png");
    let notes = temp.path().join("notes.txt");
    assert_eq!(
        accepted_image_paths(std::slice::from_ref(&image)),
        Some(vec![image.clone()])
    );
    assert_eq!(accepted_image_paths(&[image, notes]), None);
    assert_eq!(accepted_image_paths(&[]), None);
}

struct LibraryDropTestHost {
    panel: Entity<SemanticCanvasPanel>,
    drag: SemanticLibraryDrag,
}

impl Render for LibraryDropTestHost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .size_full()
            .child(
                div()
                    .id("test-library-drag-source")
                    .test_support()
                    .w(px(80.0))
                    .h(px(40.0))
                    .flex_shrink_0()
                    .on_drag(self.drag.clone(), |_, _, _, cx| {
                        cx.new(|_| DragPreview::new("林霄"))
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .child(self.panel.clone()),
            )
    }
}

#[gpui_kit::test]
fn rail_cards_focus_before_stored_cards_and_enter_opens_the_inspector(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    ui::state::runtime::install(runtime.handle().clone());
    let _locale = install_test_theme(cx);
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    seed_rail_canvas(&handle, &runtime, &path, RAIL_ENTITY_XML);
    let view = runtime
        .block_on(handle.open_semantic_canvas(&path))
        .expect("canvas view");
    let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
    let panel = cx.update(|cx| cx.new(|cx| SemanticCanvasPanel::from_view(state, view, cx)));
    let host = cx.new(|_| PluginPanelHost {
        panel: panel.clone(),
    });
    let (_, window) = cx.add_window_view(|window, cx| Root::new(host, window, cx));
    wait_for_projection_cards(window, &runtime, &panel, 3);
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    let _subscription = window.update(|_, cx| {
        cx.subscribe(&panel, move |_, event: &SemanticCanvasEvent, _| {
            if let SemanticCanvasEvent::OpenInspector(target) = event {
                sink.borrow_mut().push(target.clone());
            }
        })
    });
    window.update(|window, cx| {
        panel.update(cx, |panel, cx| panel.focus_canvas(window, cx));
        window.render_frame(cx);
    });
    let expected = [
        ("linxiao", SemanticInspectorTarget::Address("linxiao".to_owned())),
        (
            "rail-top",
            SemanticInspectorTarget::Address("rail-top".to_owned()),
        ),
        (
            "rail-bottom",
            SemanticInspectorTarget::Address("rail-bottom".to_owned()),
        ),
    ];
    for (index, (label, target)) in expected.iter().enumerate() {
        if index == 0 {
            window.update(|window, cx| {
                window.focus_next(cx);
                window.render_frame(cx);
            });
        } else {
            window.simulate_keystrokes("tab");
            window.update(|window, cx| window.render_frame(cx));
        }
        window.simulate_keystrokes("enter");
        window.run_until_parked();
        let opened = events.borrow().last().cloned();
        assert_eq!(
            opened.as_ref(),
            Some(target),
            "focus step {index} ({label}) opened {opened:?}"
        );
    }
    window.update(|window, cx| {
        window.render_frame(cx);
        window.click("semantic-card-rail:linxiao", cx);
    });
    window.run_until_parked();
    assert_eq!(
        events.borrow().last().cloned(),
        Some(SemanticInspectorTarget::Address("linxiao".to_owned()))
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn dropping_a_document_section_on_empty_canvas_is_refused(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    ui::state::runtime::install(runtime.handle().clone());
    let _locale = install_test_theme(cx);
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write(&handle, &runtime, "docs/script.md", SCRIPT_DOC);
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
    let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    let view = runtime
        .block_on(handle.open_semantic_canvas(&path))
        .expect("canvas view");
    let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
    let panel = cx.update(|cx| cx.new(|cx| SemanticCanvasPanel::from_view(state, view, cx)));
    let host = cx.new(|_| LibraryDropTestHost {
        panel: panel.clone(),
        drag: SemanticLibraryDrag::single(
            "script/s01",
            "Opening",
            LibraryEntryGroup::Document,
        ),
    });
    let (_, window) = cx.add_window_view(|window, cx| Root::new(host, window, cx));
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    let source_center = window.update(|window, _| {
        window.find("test-library-drag-source").bounds().center()
    });
    let surface = window.update(|window, _| window.find("semantic-canvas-surface").bounds());
    let target = point(
        surface.origin.x + px(80.0),
        surface.origin.y + surface.size.height * 0.75,
    );
    let canvas_file = directory.path().join("canvases/main/canvas.json");
    let canvas_before = std::fs::read(&canvas_file).expect("canvas before");
    window.update(|window, cx| window.drag(source_center, target, cx));
    window.run_until_parked();
    window.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("semantic-canvas-notice").is_some());
        assert!(panel.read(cx).projection().cards().is_empty());
    });
    assert_eq!(std::fs::read(&canvas_file).expect("canvas after"), canvas_before);
    assert!(
        std::fs::read_dir(directory.path().join("canvases/main/nodes"))
            .map_or(true, |mut entries| entries.next().is_none()),
        "a refused drop writes no node file"
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn dropping_a_document_section_on_a_media_card_does_not_offer_prompt_append(
    cx: &mut TestAppContext,
) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    ui::state::runtime::install(runtime.handle().clone());
    let _locale = install_test_theme(cx);
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    seed(&handle, &runtime);
    write(&handle, &runtime, "docs/script.md", SCRIPT_DOC);
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
    let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    let view = runtime
        .block_on(handle.open_semantic_canvas(&path))
        .expect("canvas view");
    let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
    let panel = cx.update(|cx| cx.new(|cx| SemanticCanvasPanel::from_view(state, view, cx)));
    let host = cx.new(|_| LibraryDropTestHost {
        panel: panel.clone(),
        drag: SemanticLibraryDrag::single(
            "script/s01",
            "Opening",
            LibraryEntryGroup::Document,
        ),
    });
    let (_, window) = cx.add_window_view(|window, cx| Root::new(host, window, cx));
    wait_for_projection_cards(window, &runtime, &panel, 3);
    window.update(|window, cx| {
        window.render_frame(cx);
        let toolbar_bottom = window.find("semantic-canvas-toolbar").bounds().bottom();
        let card_top = window.find("semantic-card-shot").bounds().top();
        let delta = toolbar_bottom - card_top + px(12.);
        if delta > px(0.) {
            panel.update(cx, |panel, cx| {
                panel.pan_viewport(0.0, f32::from(delta), cx);
            });
        }
        window.render_frame(cx);
    });
    let source_center = window.update(|window, _| {
        window.find("test-library-drag-source").bounds().center()
    });
    let target = window.update(|window, cx| {
        window.render_frame(cx);
        let bounds = window.find("semantic-card-shot").bounds();
        point(
            bounds.origin.x + bounds.size.width * 0.75,
            bounds.origin.y + bounds.size.height * 0.75,
        )
    });
    window.update(|window, cx| window.drag(source_center, target, cx));
    window.run_until_parked();
    window.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("semantic-prompt-preview").is_none());
        assert!(window.try_find("semantic-canvas-notice").is_some());
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn dropping_an_entity_on_empty_canvas_creates_a_bound_image_node_in_one_undo_step(
    cx: &mut TestAppContext,
) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    ui::state::runtime::install(runtime.handle().clone());
    let _locale = install_test_theme(cx);
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write(&handle, &runtime, "entities/linxiao.xml", RAIL_ENTITY_XML);
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
    let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    let view = runtime
        .block_on(handle.open_semantic_canvas(&path))
        .expect("canvas view");
    let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
    let panel = cx.update(|cx| cx.new(|cx| SemanticCanvasPanel::from_view(state, view, cx)));
    let host = cx.new(|_| LibraryDropTestHost {
        panel: panel.clone(),
        drag: SemanticLibraryDrag::single("linxiao", "林霄", LibraryEntryGroup::Entity),
    });
    let (_, window) = cx.add_window_view(|window, cx| Root::new(host, window, cx));
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    let source_center = window.update(|window, _| {
        window
            .find("test-library-drag-source")
            .bounds()
            .center()
    });
    let surface = window.update(|window, _| {
        window
            .find("semantic-canvas-surface")
            .bounds()
    });
    let target = point(
        surface.origin.x + px(80.0),
        surface.origin.y + surface.size.height * 0.75,
    );
    window.update(|window, cx| window.drag(source_center, target, cx));
    window.run_until_parked();
    window.update(|window, cx| window.render_frame(cx));
    let menu_label = ui::i18n::localize_key("canvas.semantic.drop.new_image_node");
    click_popup_label(window, &menu_label);
    window.run_until_parked();
    let mut created = None;
    for _ in 0..300 {
        window.update(|window, _| window.refresh());
        window.run_until_parked();
        runtime.block_on(async {
            tokio::time::sleep(Duration::from_millis(10)).await;
        });
        created = window.update(|_, cx| {
            panel.read(cx).projection().cards().iter().find_map(|card| {
                (!card.derived()).then(|| card.address().map(str::to_owned)).flatten()
            })
        });
        if created.is_some() {
            break;
        }
    }
    let created_id = created.expect("image generation node created and mounted");
    let canvas_bytes = runtime
        .block_on(handle.read_project_file(&path))
        .expect("canvas read");
    let document = CanvasDocument::parse(&canvas_bytes).expect("canvas parsed");
    assert!(document.nodes().is_empty());
    let created_card_id = NodeId::parse(&created_id).expect("created card id");
    assert!(document.layout(&created_card_id).is_some());
    let node_path =
        WorkspacePath::parse(&format!("canvases/main/nodes/{created_id}.xml")).expect("node path");
    let node_bytes = runtime
        .block_on(handle.read_project_file(&node_path))
        .expect("node read");
    let node_text = String::from_utf8(node_bytes).expect("node text");
    assert!(node_text.contains("<image-gen"), "{node_text}");
    assert!(
        node_text.contains("role=\"reference-image\"")
            && node_text.contains("target=\"linxiao#image\""),
        "{node_text}"
    );

    runtime
        .block_on(handle.undo_project())
        .expect("undo")
        .expect("one undo step");
    let canvas_bytes = runtime
        .block_on(handle.read_project_file(&path))
        .expect("canvas read after undo");
    let document = CanvasDocument::parse(&canvas_bytes).expect("canvas parsed after undo");
    assert!(document.nodes().is_empty());
    assert!(document.layout(&created_card_id).is_none());
    assert!(
        runtime
            .block_on(handle.read_project_file(&node_path))
            .is_err(),
        "undo must remove the created generation node file"
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn dropping_images_on_the_empty_canvas_places_media_nodes(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    ui::state::runtime::install(runtime.handle().clone());
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    let _locale = install_test_theme(cx);
    let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    let viewport = app::Viewport::new(12.0, 34.0, 1.5).expect("viewport");
    runtime
        .block_on(handle.set_semantic_canvas_viewport(path.clone(), viewport))
        .expect("viewport saved");
    let view = runtime
        .block_on(handle.open_semantic_canvas(&path))
        .expect("canvas view");
    let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
    let (panel, window) =
        cx.add_window_view(|_, cx| SemanticCanvasPanel::from_view(state, view, cx));
    window.update(|window, cx| window.draw(cx).clear(cx));
    let surface_bounds = window.update(|window, _| window.find("semantic-canvas-surface").bounds());
    let source = directory.path().join("drop.png");
    image::RgbaImage::from_pixel(4, 4, image::Rgba([120, 180, 200, 255]))
        .save(&source)
        .expect("image fixture");
    let mut paths = ExternalPaths::default();
    paths.0.push(source);
    let position = point(px(360.), px(280.));
    window.simulate_event(FileDropEvent::Entered {
        position,
        paths: paths.clone(),
    });
    window.simulate_event(FileDropEvent::Submit { position });
    window.run_until_parked();
    let positions = wait_for_projection_cards(window, &runtime, &panel, 1);
    assert_eq!(positions.len(), 1);
    let graph_origin_x = f32::from(surface_bounds.origin.x);
    let graph_origin_y = f32::from(surface_bounds.origin.y);
    let expected_x = (f32::from(position.x) - graph_origin_x - 12.0) / 1.5;
    let expected_y = (f32::from(position.y) - graph_origin_y - 34.0) / 1.5;
    assert!(
        (positions[0].x() - f64::from(expected_x)).abs() < 0.5,
        "expected x {expected_x}, got {}",
        positions[0].x()
    );
    assert!(
        (positions[0].y() - f64::from(expected_y)).abs() < 0.5,
        "expected y {expected_y}, got {}",
        positions[0].y()
    );
    let bytes = runtime
        .block_on(handle.read_project_file(&path))
        .expect("canvas read");
    assert!(String::from_utf8_lossy(&bytes).contains("media/imports/"));
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn dropping_unsupported_files_on_the_canvas_writes_nothing(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    ui::state::runtime::install(runtime.handle().clone());
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    let _locale = install_test_theme(cx);
    let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    let before = runtime
        .block_on(handle.read_project_file(&path))
        .expect("canvas read");
    let view = runtime
        .block_on(handle.open_semantic_canvas(&path))
        .expect("canvas view");
    let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
    let (panel, window) =
        cx.add_window_view(|_, cx| SemanticCanvasPanel::from_view(state, view, cx));
    window.update(|window, cx| window.draw(cx).clear(cx));
    let source = directory.path().join("notes.txt");
    std::fs::write(&source, b"not an image").expect("text fixture");
    let mut paths = ExternalPaths::default();
    paths.0.push(source);
    let position = point(px(360.), px(280.));
    window.simulate_event(FileDropEvent::Entered {
        position,
        paths: paths.clone(),
    });
    window.simulate_event(FileDropEvent::Submit { position });
    window.run_until_parked();
    assert!(
        window.update(|_, cx| panel.read(cx).notice().is_none()),
        "an unsupported drop must not leave a persistent notice"
    );
    let after = runtime
        .block_on(handle.read_project_file(&path))
        .expect("canvas read");
    assert_eq!(after, before);
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn choosing_the_cut_reference_wire_binds_the_previous_tail_frame_as_a_reference_image(
    cx: &mut TestAppContext,
) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    ui::state::runtime::install(runtime.handle().clone());
    let _locale = install_test_theme(cx);
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    seed(&handle, &runtime);
    write(
        &handle,
        &runtime,
        "canvases/main/nodes/shot2.xml",
        WIRE_DOWNSTREAM_VIDEO_XML,
    );
    let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    replace_canvas(
        &handle,
        &runtime,
        &path,
        &canvas_with_layout(&[("shot", 340.0, 80.0), ("shot2", 820.0, 80.0)]),
    );
    let view = runtime
        .block_on(handle.open_semantic_canvas(&path))
        .expect("canvas view");
    let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
    let panel = cx.update(|cx| cx.new(|cx| SemanticCanvasPanel::from_view(state, view, cx)));
    let host = cx.new(|_| LibraryDropTestHost {
        panel: panel.clone(),
        drag: SemanticLibraryDrag::single("shot", "转身", LibraryEntryGroup::Entity),
    });
    let (_, window) = cx.add_window_view(|window, cx| Root::new(host, window, cx));
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    wait_for_projection_cards(window, &runtime, &panel, 2);
    window.update(|window, cx| window.render_frame(cx));
    let source_center = window
        .update(|window, _| window.find("test-library-drag-source").bounds().center());
    let input_port = window.update(|window, _| {
        let card = window.find("semantic-card-shot2").bounds();
        point(card.origin.x - px(4.0), card.origin.y + px(22.0))
    });
    window.update(|window, cx| window.drag(source_center, input_port, cx));
    window.run_until_parked();
    window.update(|window, cx| window.render_frame(cx));
    let frame_group = ui::i18n::localize_key("canvas.semantic.video_wire.frame_group");
    click_popup_label(window, &frame_group);
    let menu_label = ui::i18n::localize_key("canvas.semantic.video_wire.reference_from_last");
    click_submenu_label(window, &menu_label);
    window.run_until_parked();
    let node_path = WorkspacePath::parse("canvases/main/nodes/shot2.xml").expect("node path");
    let mut node_text = String::new();
    for _ in 0..300 {
        window.update(|window, _| window.refresh());
        window.run_until_parked();
        runtime.block_on(async {
            tokio::time::sleep(Duration::from_millis(10)).await;
        });
        node_text = runtime
            .block_on(handle.read_project_file(&node_path))
            .map(|bytes| String::from_utf8(bytes).expect("node text"))
            .unwrap_or_default();
        if node_text.contains("role=\"reference-image\"") {
            break;
        }
    }
    assert!(
        node_text.contains("<ref role=\"reference-image\" target=\"shot#last\" />"),
        "{node_text}"
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn inspector_title_drag_creates_image_node_at_world_drop_point(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    ui::state::runtime::install(runtime.handle().clone());
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write(&handle, &runtime, "entities/linxiao.xml", ENTITY_XML);
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
    let _locale = install_test_theme(cx);
    let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    let viewport = app::Viewport::new(12.0, 34.0, 1.5).expect("viewport");
    runtime
        .block_on(handle.set_semantic_canvas_viewport(path.clone(), viewport))
        .expect("viewport saved");
    let view = runtime
        .block_on(handle.open_semantic_canvas(&path))
        .expect("canvas view");
    let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
    let canvas_slot = Rc::new(RefCell::new(None));
    let slot = canvas_slot.clone();
    let view = view.clone();
    let (_, window) = cx.add_window_view(move |window, cx| {
        let inspector = cx.new(|cx| SemanticInspector::new(state.clone(), window, cx));
        inspector.update(cx, |inspector, cx| inspector.select("linxiao", window, cx));
        let canvas = cx.new(|cx| SemanticCanvasPanel::from_view(state.clone(), view.clone(), cx));
        *slot.borrow_mut() = Some(canvas.clone());
        InspectorCanvasHost { inspector, canvas }
    });
    let canvas = canvas_slot.borrow().clone().expect("canvas panel");
    window.update(|window, cx| window.draw(cx).clear(cx));
    let graph_id = "semantic-canvas-empty";
    let surface_bounds = window.update(|window, _| window.find("semantic-canvas-surface").bounds());
    window.update(|window, cx| {
        window.drag_to("semantic-inspector-drag-handle", graph_id, cx);
    });
    window.run_until_parked();
    window.update(|window, cx| window.render_frame(cx));
    let menu_label = ui::i18n::localize_key("canvas.semantic.drop.new_image_node");
    click_popup_label(window, &menu_label);
    window.run_until_parked();
    let mut created = None;
    for _ in 0..300 {
        window.update(|window, _| window.refresh());
        window.run_until_parked();
        runtime.block_on(async {
            tokio::time::sleep(Duration::from_millis(10)).await;
        });
        created = window.update(|_, cx| {
            canvas.read(cx).projection().cards().iter().find_map(|card| {
                (!card.derived())
                    .then(|| card.address().map(str::to_owned))
                    .flatten()
                    .map(|address| (address, card.position()))
            })
        });
        if created.is_some() {
            break;
        }
    }
    let (created_id, position) = created.expect("generation card created and mounted");
    let graph_width = f32::from(surface_bounds.size.width);
    let graph_height = f32::from(surface_bounds.size.height);
    let expected_x = (graph_width / 2.0 - 12.0) / 1.5;
    let expected_y = (graph_height / 2.0 - 34.0) / 1.5;
    assert!(
        (position.x() - f64::from(expected_x)).abs() < 0.5,
        "expected x {expected_x}, got {}",
        position.x()
    );
    assert!(
        (position.y() - f64::from(expected_y)).abs() < 0.5,
        "expected y {expected_y}, got {}",
        position.y()
    );
    let node_path = WorkspacePath::parse(&format!("canvases/main/nodes/{created_id}.xml")).expect("node path");
    let node_bytes = runtime
        .block_on(handle.read_project_file(&node_path))
        .expect("node read");
    let node_text = String::from_utf8(node_bytes).expect("node text");
    assert!(node_text.contains("@{linxiao#desc}"), "{node_text}");
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[test]
fn moving_nodes_commits_one_undo_step() {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    seed(&handle, &runtime);
    let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    replace_canvas(
        &handle,
        &runtime,
        &path,
        &canvas_with_layout(&[("shot", 0.0, 0.0)]),
    );
    let actions = SemanticCanvasActions::new(handle.clone(), path.clone());
    let patches = vec![ViewPatch::MoveNode {
        node: NodeId::parse("shot").expect("node id"),
        position: Point::new(12.0, 24.0).expect("point"),
    }];
    runtime
        .block_on(
            actions.move_nodes(
                patches,
                handle
                    .semantic_source_revision(&path)
                    .expect("revision")
                    .expect("source revision"),
            ),
        )
        .expect("nodes moved");

    let bytes = runtime
        .block_on(handle.read_project_file(&path))
        .expect("canvas read");
    let document = CanvasDocument::parse(&bytes).expect("canvas parsed");
    let position = document
        .layout(&NodeId::parse("shot").expect("id"))
        .expect("layout")
        .position();
    assert_eq!((position.x(), position.y()), (12.0, 24.0));

    runtime
        .block_on(handle.undo_project())
        .expect("undo")
        .expect("undo step");
    let bytes = runtime
        .block_on(handle.read_project_file(&path))
        .expect("canvas read");
    let document = CanvasDocument::parse(&bytes).expect("canvas parsed");
    let position = document
        .layout(&NodeId::parse("shot").expect("id"))
        .expect("layout")
        .position();
    assert_eq!((position.x(), position.y()), (0.0, 0.0));
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[test]
fn moves_after_an_edit_use_the_returned_revision_without_a_reload() {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    seed(&handle, &runtime);
    let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    replace_canvas(
        &handle,
        &runtime,
        &path,
        &canvas_with_layout(&[("shot", 0.0, 0.0)]),
    );
    let actions = SemanticCanvasActions::new(handle.clone(), path.clone());
    let revision = handle
        .semantic_source_revision(&path)
        .expect("revision")
        .expect("source revision");
    let first = runtime
        .block_on(actions.move_nodes(
            vec![ViewPatch::MoveNode {
                node: NodeId::parse("shot").expect("node id"),
                position: Point::new(12.0, 24.0).expect("point"),
            }],
            revision,
        ))
        .expect("first move");
    runtime
        .block_on(actions.move_nodes(
            vec![ViewPatch::MoveNode {
                node: NodeId::parse("shot").expect("node id"),
                position: Point::new(48.0, 96.0).expect("point"),
            }],
            first.revision().clone(),
        ))
        .expect("second move without a reload");

    let bytes = runtime
        .block_on(handle.read_project_file(&path))
        .expect("canvas read");
    let document = CanvasDocument::parse(&bytes).expect("canvas parsed");
    let moved = document
        .layout(&NodeId::parse("shot").expect("node id"))
        .expect("layout");
    assert_eq!(moved.position().x(), 48.0);
    assert_eq!(moved.position().y(), 96.0);
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[test]
fn moving_nodes_with_a_stale_revision_rebases_onto_the_latest_canvas() {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    seed(&handle, &runtime);
    let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    replace_canvas(
        &handle,
        &runtime,
        &path,
        &canvas_with_layout(&[("shot", 0.0, 0.0)]),
    );
    let stale = handle
        .semantic_source_revision(&path)
        .expect("revision")
        .expect("source revision");
    replace_canvas(
        &handle,
        &runtime,
        &path,
        &canvas_with_layout(&[("shot", 40.0, 40.0)]),
    );

    let actions = SemanticCanvasActions::new(handle.clone(), path.clone());
    let shot = NodeId::parse("shot").expect("node id");
    let receipt = runtime
        .block_on(actions.move_nodes(
            vec![ViewPatch::MoveNode {
                node: shot.clone(),
                position: Point::new(500.0, 500.0).expect("point"),
            }],
            stale,
        ))
        .expect("a stale move rebases onto the latest canvas");
    assert!(receipt.rebased());
    assert_eq!(receipt.applied_nodes(), [shot.clone()].as_slice());

    let bytes = runtime
        .block_on(handle.read_project_file(&path))
        .expect("canvas read");
    let document = CanvasDocument::parse(&bytes).expect("canvas parsed");
    let first = document.layout(&shot).expect("layout");
    assert_eq!(first.position().x(), 500.0);
    assert_eq!(first.position().y(), 500.0);
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn the_panel_restores_the_saved_viewport(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    ui::state::runtime::install(runtime.handle().clone());
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    seed(&handle, &runtime);
    let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    replace_canvas(
        &handle,
        &runtime,
        &path,
        &canvas_with_layout(&[("shot", 0.0, 0.0)]),
    );
    let viewport = app::Viewport::new(12.0, 34.0, 1.5).expect("viewport");
    runtime
        .block_on(handle.set_semantic_canvas_viewport(path.clone(), viewport))
        .expect("viewport saved");
    let view = runtime
        .block_on(handle.open_semantic_canvas(&path))
        .expect("canvas view");
    let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
    let panel = cx.update(|cx| cx.new(|cx| SemanticCanvasPanel::from_view(state, view, cx)));
    let restored = cx.update(|cx| panel.read(cx).viewport());
    assert_eq!(restored.offset.x, 12.0);
    assert_eq!(restored.offset.y, 34.0);
    assert_eq!(restored.zoom, 1.5);
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[test]
fn card_plugin_media_type_maps_only_generation_and_media_cards() {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    seed(&handle, &runtime);

    let snapshot = snapshot(&handle);
    let projection =
        project_semantic_canvas(&canvas_with_layout(&[("shot", 400.0, 0.0)]), &snapshot);
    let shot = projection
        .card(&NodeId::parse("shot").expect("node id"))
        .expect("generation card");
    assert_eq!(
        ui::canvas::nodes::semantic::card_plugin_media_type(shot),
        Some(app::PluginNodeMediaType::Video)
    );
    let entity = projection
        .card(&NodeId::parse("rail:linxiao").expect("rail card id"))
        .expect("rail card");
    assert_eq!(
        ui::canvas::nodes::semantic::card_plugin_media_type(entity),
        None
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

const IMAGE_XML: &str = r#"<image-gen id="caption" name="Caption">
  <params model="image-preview" provider="studio" />
  <prompt>Caption @{linxiao}</prompt>
</image-gen>
"#;

#[test]
fn plugin_actions_expose_resolved_labels_and_destinations() {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write(&handle, &runtime, "canvases/main/nodes/caption.xml", IMAGE_XML);
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
    runtime
        .block_on(harness.install_plugin_fixture("example.captions"))
        .expect("captions fixture");
    let symbol = SymbolId::parse("caption").expect("symbol");
    let actions = handle
        .plugin_node_actions(&symbol, "en")
        .expect("plugin actions");
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].label(), "Caption image");
    assert_eq!(actions[0].destinations().len(), 1);
    assert_eq!(actions[0].destinations()[0], "https://captions.example.com");
    let localized = handle
        .plugin_node_actions(&symbol, "zh-CN")
        .expect("localized plugin actions");
    assert_eq!(localized.len(), 1);
    assert_eq!(localized[0].label(), "为图像添加说明");
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

struct PluginPanelHost {
    panel: Entity<SemanticCanvasPanel>,
}

impl Render for PluginPanelHost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.panel.clone())
    }
}

fn canvas_with_caption() -> CanvasDocument {
    canvas_with_layout(&[("caption", 0.0, 0.0)])
}

#[gpui_kit::test]
fn plugin_action_with_destinations_asks_before_invoking(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    ui::state::runtime::install(runtime.handle().clone());
    let _locale = install_test_theme(cx);
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write(&handle, &runtime, "canvases/main/nodes/caption.xml", IMAGE_XML);
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
    let path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    replace_canvas(&handle, &runtime, &path, &canvas_with_caption());
    runtime
        .block_on(harness.install_plugin_fixture("example.captions"))
        .expect("captions fixture");
    let view = runtime
        .block_on(handle.open_semantic_canvas(&path))
        .expect("canvas view");
    let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
    let panel =
        cx.update(|cx| cx.new(|cx| SemanticCanvasPanel::from_view(state.clone(), view, cx)));
    let host = cx.new(|_| PluginPanelHost {
        panel: panel.clone(),
    });
    let (_, window) = cx.add_window_view(|window, cx| Root::new(host, window, cx));
    wait_for_projection_cards(window, &runtime, &panel, 1);
    window.update(|window, cx| {
        panel
            .update(cx, |panel, cx| {
                panel.snapshot_open_plugin_action(window, cx)
            })
            .expect("plugin action dialog");
        window.render_frame(cx);
        assert!(window.has_active_dialog(cx));
        assert!(window.try_find("plugin-action-confirm-cancel").is_some());
        assert!(window.try_find("plugin-action-confirm-primary").is_some());
    });
    let plugin_id = app::PluginId::parse("example.captions").expect("plugin id");
    let display_name = cx.update(|cx| state.read(cx).plugin_display_name(&plugin_id));
    assert_eq!(
        display_name, "Example Captions",
        "the confirmation names the plugin by its display name"
    );
    assert_ne!(
        display_name, "example.captions",
        "the confirmation must not fall back to the plugin id"
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}
