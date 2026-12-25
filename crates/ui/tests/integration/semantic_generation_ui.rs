use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use app::test_support::{ScriptedMediaProvider, ScriptedTextProvider, TestAppHarness};
use app::{
    AppHandle, CanvasDocument, CreativeDefaults, GeneratedMedia, MediaSource, MediaType,
    ModelConfig, NewSemanticProject, NodeId, NodeLayout, Point, Protocol, ProviderConfig,
    ProviderDescriptor, ProviderModel, ProviderModelType, SemanticCanvasEdit, NodeKey, SymbolId,
    SymbolScope, TextProviderChange, ViewPatch, WorkspacePath,
};
use gpui_kit::base::h_flex;
use gpui_kit::base::test_support::texts;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    TestAppContext, Window, div, px, size,
};
use theme::{ThemePreference, ThemeRegistry};

use ui::canvas::candidate_strip::{
    CandidateStrip, CandidateStripPhase, candidate_cost, remaining_days,
};
use ui::canvas::nodes::semantic::{
    ProjectionPurpose, SemanticCanvasActions, SemanticCanvasPanel, SemanticCardStatus,
    project_semantic_canvas,
};
use ui::canvas::run_bar::{RunBar, RunBarPhase, RunBarReason};
use ui::state::{AppState, UiPreferences};
use ui::workspace::WorkspaceTabTarget;
use ui::workspace::semantic_inspector::SemanticInspector;
use ui::workspace::workspace::WorkspaceShell;

const IMAGE_NODE: &str = r#"<image-gen id="shot01" name="Shot 01">
  <params provider="studio" model="image-preview" />
  <prompt>paint a doorway</prompt>
</image-gen>
"#;

const LOCKED_NODE: &str = r#"<image-gen id="shot02" name="Shot 02" locked="true">
  <params provider="studio" model="image-preview" />
  <prompt>paint a window</prompt>
</image-gen>
"#;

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

fn create_project(
    handle: &AppHandle,
    runtime: &tokio::runtime::Runtime,
    directory: &Path,
) -> PathBuf {
    let request = NewSemanticProject::new(directory.to_path_buf(), "Generation")
        .with_creative_defaults(
            CreativeDefaults::new("16:9", "1080p", 24, "zh-CN").expect("creative defaults"),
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

fn canvas_node(id: &str) -> NodeKey {
    NodeKey::new(
        SymbolScope::Canvas(SymbolId::parse("main").expect("canvas")),
        SymbolId::parse(id).expect("node"),
    )
}

fn app_state(handle: &AppHandle, cx: &mut TestAppContext) -> Entity<AppState> {
    cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)))
}

const WAIT_DEADLINE: Duration = Duration::from_secs(120);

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
                    .w(px(420.))
                    .h_full()
                    .min_w_0()
                    .child(self.inspector.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .child(self.canvas.clone()),
            )
    }
}

fn visible_texts(window: &mut gpui_kit::VisualTestContext) -> Vec<String> {
    window.update(|window, cx| {
        window.render_frame(cx);
        texts(window)
            .into_iter()
            .filter(|text| text.visible())
            .map(|text| text.text().to_owned())
            .collect()
    })
}

fn wait_until(
    runtime: &tokio::runtime::Runtime,
    window: &mut gpui_kit::VisualTestContext,
    label: &str,
    mut ready: impl FnMut(&mut gpui_kit::VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + WAIT_DEADLINE;
    loop {
        window.run_until_parked();
        if ready(window) {
            return;
        }
        assert!(Instant::now() < deadline, "{label} never became true");
        pump(runtime);
    }
}

fn advance_to(
    runtime: &tokio::runtime::Runtime,
    window: &mut gpui_kit::VisualTestContext,
    bar: &Entity<RunBar>,
    phase: RunBarPhase,
) {
    let deadline = Instant::now() + WAIT_DEADLINE;
    loop {
        window.run_until_parked();
        let current = window.update(|_, cx| bar.read(cx).phase());
        if current == phase {
            return;
        }
        if current == RunBarPhase::Failed {
            let error = window.update(|_, cx| bar.read(cx).last_error().cloned());
            panic!("run failed before {phase:?}: {error:?}");
        }
        if Instant::now() >= deadline {
            let (actual, error) = window.update(|_, cx| {
                let bar = bar.read(cx);
                (bar.phase(), bar.last_error().cloned())
            });
            panic!("phase never became {phase:?}: {actual:?} {error:?}");
        }
        pump(runtime);
    }
}

fn install_text_provider(harness: &TestAppHarness, runtime: &tokio::runtime::Runtime) {
    harness.install_text_provider(Arc::new(ScriptedTextProvider::new()));
    let handle = harness.handle();
    let config = ProviderConfig::new(
        "local-test",
        "https://example.com/v1".parse().expect("url"),
        Protocol::OpenAiCompletions,
    )
    .with_label("Local Test")
    .with_models(vec![ModelConfig::new("test-model", "Test Model")]);
    let settings = runtime.block_on(handle.settings()).expect("settings");
    runtime
        .block_on(handle.apply_text_provider_settings(
            settings.revision().clone(),
            TextProviderChange::Upsert {
                config,
                api_key: Some("test-key".to_owned()),
            },
        ))
        .expect("text provider settings");
}

fn install_controllable_image_provider(
    harness: &TestAppHarness,
    confirmed_cancel: bool,
) -> (
    Arc<ScriptedMediaProvider>,
    Arc<tokio::sync::Notify>,
    Arc<tokio::sync::Notify>,
) {
    let mut descriptor = ProviderDescriptor::new("studio", "Studio", "1.0.0");
    descriptor.requires_secret = false;
    descriptor.models = vec![ProviderModel::new(
        "image-preview",
        "Image Preview",
        ProviderModelType::Image,
    )];
    let provider = Arc::new(
        ScriptedMediaProvider::new(descriptor)
            .with_enum_parameter("image-preview", MediaType::Image, "quality", None, &["high", "low"], None, false),
    );
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    provider.set_resume_pending(true);
    provider.push_accepted_generation("remote-generation-job");
    provider.configure_cancel(Arc::clone(&entered), Arc::clone(&release), confirmed_cancel);
    harness.install_media_provider(provider.clone());
    (provider, entered, release)
}

fn install_parameter_image_provider(harness: &TestAppHarness) {
    let mut descriptor = ProviderDescriptor::new("studio", "Studio", "1.0.0");
    descriptor.requires_secret = false;
    descriptor.models = vec![ProviderModel::new(
        "image-preview",
        "Image Preview",
        ProviderModelType::Image,
    )];
    harness.install_media_provider(Arc::new(
        ScriptedMediaProvider::new(descriptor)
            .with_enum_parameter(
                "image-preview",
                MediaType::Image,
                "quality",
                None,
                &["high", "low"],
                None,
                false,
            )
            .with_enum_parameter(
                "image-preview",
                MediaType::Image,
                "output-format",
                None,
                &["png"],
                None,
                false,
            )
            .with_boolean_parameter(
                "image-preview",
                MediaType::Image,
                "transparent-background",
                false,
            ),
    ));
}

fn install_image_provider(
    harness: &TestAppHarness,
    responses: usize,
) -> Arc<ScriptedMediaProvider> {
    let mut descriptor = ProviderDescriptor::new("studio", "Studio", "1.0.0");
    descriptor.requires_secret = false;
    descriptor.models = vec![ProviderModel::new(
        "image-preview",
        "Image Preview",
        ProviderModelType::Image,
    )];
    let provider = Arc::new(
        ScriptedMediaProvider::new(descriptor)
            .with_input_roles(
                "image-preview",
                MediaType::Image,
                &[app::ReferenceRole::ReferenceImage],
            )
            .with_enum_parameter(
                "image-preview",
                MediaType::Image,
                "quality",
                None,
                &["high", "low"],
                None,
                false,
            ),
    );
    for index in 0..responses {
        provider.push_generation(Ok(vec![GeneratedMedia::new(
            0,
            MediaType::Image,
            MediaSource::Bytes(format!("scripted-image-{index}").into_bytes()),
            "image/png",
        )]));
    }
    harness.install_media_provider(provider.clone());
    provider
}

fn write_line_node(handle: &AppHandle, runtime: &tokio::runtime::Runtime) {
    write_file(
        handle,
        runtime,
        "canvases/main/nodes/line.xml",
        r#"<image-gen id="line" name="Line">
  <params provider="studio" model="image-preview" />
  <prompt>paint a line</prompt>
</image-gen>
"#,
    );
}

#[test]
fn semantic_card_status_covers_node_states() {
    assert_eq!(
        SemanticCardStatus::from_node_state(None),
        SemanticCardStatus::Neutral
    );
    assert_eq!(
        SemanticCardStatus::from_node_state(Some(app::NodeState::MissingOutput)),
        SemanticCardStatus::Missing
    );
    assert_eq!(
        SemanticCardStatus::from_node_state(Some(app::NodeState::Ready)),
        SemanticCardStatus::Ready
    );
    assert_eq!(
        SemanticCardStatus::from_node_state(Some(app::NodeState::Invalid)),
        SemanticCardStatus::Invalid
    );
}

#[gpui_kit::test]
fn a_mounted_generation_node_reports_its_card_state_from_the_snapshot(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_file(&handle, &runtime, "canvases/main/nodes/shot01.xml", IMAGE_NODE);
    write_file(&handle, &runtime, "canvases/main/nodes/shot02.xml", LOCKED_NODE);
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let snapshot = state
        .read_with(cx, |state, _| state.semantic_snapshot().cloned())
        .expect("snapshot");
    let layout = |id: &str, x: f64| {
        NodeLayout::new(
            NodeId::parse(id).expect("node id"),
            Point::new(x, 0.0).expect("point"),
        )
    };
    let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
        .expect("canvas")
        .with_layout(vec![layout("shot01", 0.0), layout("shot02", 400.0)])
        .expect("layout");
    let projection = project_semantic_canvas(&document, &snapshot);
    let missing = canvas_node("shot01");
    let locked = canvas_node("shot02");
    assert_eq!(
        SemanticCardStatus::from_node_state(snapshot.core().node_state_in(&missing)),
        SemanticCardStatus::Missing
    );
    assert!(
        projection
            .cards()
            .iter()
            .any(|card| card.id().as_str() == "shot02" && card.locked())
    );
    assert!(
        projection
            .cards()
            .iter()
            .any(|card| card.id().as_str() == "shot01" && !card.locked())
    );
    assert!(
        !snapshot
            .core()
            .node_state_in(&locked)
            .is_some_and(|state| matches!(state, app::NodeState::Invalid))
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn the_inspector_builds_schema_fields_with_defaults(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    install_parameter_image_provider(&harness);
    write_line_node(&handle, &runtime);
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (inspector, window) =
        cx.add_window_view(|window, cx| SemanticInspector::new(state, window, cx));
    window.update(|window, cx| {
        inspector.update(cx, |inspector, cx| {
            inspector.select("line", window, cx);
        });
    });
    wait_until(&runtime, window, "generation schema fields", |window| {
        window.update(|_, cx| {
            inspector
                .read(cx)
                .generation_schema()
                .is_some_and(|schema| schema.parameters().len() >= 2)
        })
    });
    window.update(|_, cx| {
        let inspector = inspector.read(cx);
        let schema = inspector.generation_schema().expect("schema loaded");
        assert_eq!(schema.provider(), "studio");
        assert_eq!(schema.model(), "image-preview");
        assert!(
            schema
                .parameters()
                .iter()
                .any(|parameter| parameter.key() == "transparent-background")
        );
        assert!(inspector.generation_incompatible_params().is_empty());
        let transparency = schema
            .parameters()
            .iter()
            .find(|parameter| parameter.key() == "transparent-background")
            .expect("transparent-background");
        assert_eq!(transparency.default_value(), Some("false"));
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert!(
            window
                .try_find("semantic-generation-param-transparent-background-switch")
                .is_some(),
            "a boolean parameter renders a switch"
        );
        assert!(
            window
                .try_find("semantic-generation-param-output-format-fixed")
                .is_some(),
            "a single allowed value renders as fixed"
        );
        assert!(
            window
                .try_find("semantic-generation-param-output-format-input")
                .is_none()
        );
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn switching_generation_nodes_rebuilds_the_schema_values_for_the_new_recipe(
    cx: &mut TestAppContext,
) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    install_parameter_image_provider(&harness);
    write_file(
        &handle,
        &runtime,
        "canvases/main/nodes/first.xml",
        r#"<image-gen id="first" name="First">
  <params provider="studio" model="image-preview" quality="high" />
  <prompt>first</prompt>
</image-gen>
"#,
    );
    write_file(
        &handle,
        &runtime,
        "canvases/main/nodes/second.xml",
        r#"<image-gen id="second" name="Second">
  <params provider="studio" model="image-preview" quality="low" />
  <prompt>second</prompt>
</image-gen>
"#,
    );
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (inspector, window) =
        cx.add_window_view(|window, cx| SemanticInspector::new(state, window, cx));
    window.update(|window, cx| {
        inspector.update(cx, |inspector, cx| inspector.select("first", window, cx));
    });
    wait_until(&runtime, window, "first generation schema", |window| {
        window.update(|_, cx| inspector.read(cx).generation_schema().is_some())
    });
    window.update(|_, cx| {
        assert_eq!(
            inspector.read(cx).generation_parameter_value("quality", cx),
            Some("high".to_owned())
        );
    });
    window.update(|window, cx| {
        inspector.update(cx, |inspector, cx| inspector.select("second", window, cx));
    });
    window.update(|_, cx| {
        assert_eq!(
            inspector.read(cx).generation_parameter_value("quality", cx),
            Some("low".to_owned())
        );
        assert_eq!(
            inspector
                .read(cx)
                .generation_parameter_value("transparent-background", cx),
            Some("false".to_owned())
        );
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn ai_help_action_opens_the_prompt_help_bar_and_disables_on_locked_nodes(
    cx: &mut TestAppContext,
) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    install_text_provider(&harness, &runtime);
    write_file(&handle, &runtime, "canvases/main/nodes/shot01.xml", IMAGE_NODE);
    write_file(&handle, &runtime, "canvases/main/nodes/shot02.xml", LOCKED_NODE);
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (inspector, window) =
        cx.add_window_view(|window, cx| SemanticInspector::new(state, window, cx));
    window.update(|window, cx| {
        inspector.update(cx, |inspector, cx| inspector.select("shot01", window, cx));
        window.draw(cx).clear(cx);
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert_eq!(window.find("generation-ai-help").disabled(), None);
        window.click("generation-ai-help", cx);
        window.draw(cx).clear(cx);
        assert!(window.try_find("prompt-help-bar").is_some());
        assert!(window.try_find("prompt-help-placeholder").is_some());
        assert!(window.try_find("prompt-help-chip-write_fully").is_some());
        assert!(window.try_find("prompt-help-chip-change_scene").is_some());
    });
    pump(&runtime);
    window.update(|window, cx| {
        inspector.update(cx, |inspector, cx| inspector.select("shot02", window, cx));
        window.draw(cx).clear(cx);
        assert_eq!(window.find("generation-ai-help").disabled(), Some(true));
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn a_prompt_older_than_its_source_clip_is_marked_and_can_match_its_neighbors(
    cx: &mut TestAppContext,
) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    install_text_provider(&harness, &runtime);
    write_file(&handle, &runtime, "canvases/main/nodes/shot01.xml", IMAGE_NODE);
    write_file(
        &handle,
        &runtime,
        "canvases/main/nodes/opening.xml",
        r#"<video-gen id="opening" name="Opening">
  <params provider="studio" model="video-preview" />
  <prompt>walk to the door</prompt>
</video-gen>
"#,
    );
    write_file(
        &handle,
        &runtime,
        "canvases/main/nodes/closing.xml",
        r#"<video-gen id="closing" name="Closing">
  <params provider="studio" model="video-preview" />
  <inputs>
    <ref role="sequence" target="opening" />
  </inputs>
  <prompt>open the door</prompt>
</video-gen>
"#,
    );
    write_file(
        &handle,
        &runtime,
        "canvases/main/results/opening.json",
        r#"{"version":2,"node":"opening","src":"media/outputs/opening.mp4"}"#,
    );
    std::fs::File::open(directory.path().join("canvases/main/nodes/closing.xml"))
        .expect("open node")
        .set_times(
            std::fs::FileTimes::new()
                .set_modified(std::time::SystemTime::now() - Duration::from_secs(3_600)),
        )
        .expect("set modified time");
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (inspector, window) =
        cx.add_window_view(|window, cx| SemanticInspector::new(state, window, cx));
    window.update(|window, cx| {
        inspector.update(cx, |inspector, cx| inspector.select("closing", window, cx));
    });
    wait_until(&runtime, window, "outdated prompt mark", |window| {
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.try_find("generation-prompt-outdated").is_some()
        })
    });
    window.simulate_resize(size(px(420.), px(620.)));
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.click("generation-ai-help", cx);
        window.draw(cx).clear(cx);
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert!(window.try_find("prompt-help-chip-match_neighbors").is_some());
        let visible = window.find("semantic-inspector-scroll").bounds();
        let bar = window.find("prompt-help-bar").bounds();
        assert!(bar.top() >= visible.top() && bar.bottom() <= visible.bottom());
        inspector.update(cx, |inspector, cx| inspector.select("shot01", window, cx));
        window.draw(cx).clear(cx);
        assert!(window.try_find("generation-prompt-outdated").is_none());
        window.click("generation-ai-help", cx);
        window.draw(cx).clear(cx);
        assert!(window.try_find("prompt-help-chip-write_fully").is_some());
        assert!(window.try_find("prompt-help-chip-match_neighbors").is_none());
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn the_inspector_builds_the_generation_form_from_the_node_recipe(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_file(&handle, &runtime, "canvases/main/nodes/shot01.xml", IMAGE_NODE);
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (inspector, window) =
        cx.add_window_view(|window, cx| SemanticInspector::new(state, window, cx));
    window.update(|window, cx| {
        inspector.update(cx, |inspector, cx| {
            inspector.select("shot01", window, cx);
        });
    });
    let recipe = window.update(|window, cx| {
        let _ = window;
        inspector
            .read(cx)
            .generation_recipe()
            .cloned()
            .expect("generation recipe")
    });
    assert_eq!(recipe.provider(), "studio");
    assert_eq!(recipe.model(), "image-preview");
    assert_eq!(recipe.prompt(), "paint a doorway");
    assert!(recipe.params().is_empty());
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn candidate_strip_shows_preview_trash_days_and_adopts_then_undoes(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    install_image_provider(&harness, 1);
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_line_node(&handle, &runtime);
    refresh(&handle, &runtime);
    let node = canvas_node("line");
    let takes = runtime
        .block_on(handle.semantic_generation_execute_media_for_test(
            node.clone(),
            app::TaskId::new(),
            app::MediaRequest::Image(app::ImageRequest::new(
                app::MediaSelection::new("studio", "image-preview"),
                "paint a line",
            )),
        ))
        .expect("candidate takes");
    assert_eq!(takes.len(), 1);
    let expiry = takes[0]
        .trash_expires_at_milliseconds()
        .expect("trash expiry");
    assert!(remaining_days(expiry, takes[0].created_at_milliseconds() as i64) >= 6);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (strip, window) = cx.add_window_view(|_, cx| CandidateStrip::new(state, node.clone(), cx));
    wait_until(&runtime, window, "candidate strip loads", |window| {
        window.update(|_, cx| {
            let strip = strip.read(cx);
            !strip.is_loading() && strip.candidates().len() == 1
        })
    });
    window.update(|_, cx| {
        strip.update(cx, |strip, cx| {
            assert_eq!(strip.phase(), CandidateStripPhase::AwaitingChoice);
            assert_eq!(strip.selected_index(), 0);
            assert!(!strip.candidates().is_empty());
            assert!(candidate_cost(strip.selected_candidate().expect("selected")).is_none());
            strip.select_next(cx);
        })
    });
    window.update(|window, cx| {
        strip.update(cx, |strip, cx| strip.adopt_selected(window, cx));
    });
    wait_until(&runtime, window, "candidate adoption", |window| {
        window.update(|_, cx| {
            let strip = strip.read(cx);
            assert!(
                strip.last_error().is_none(),
                "adoption failed: {:?}",
                strip.last_error()
            );
            strip.last_adopted().is_some()
        })
    });
    let result = WorkspacePath::parse("canvases/main/results/line.json").expect("result path");
    assert!(
        runtime.block_on(handle.read_project_file(&result)).is_ok(),
        "adoption writes the output record"
    );
    runtime
        .block_on(handle.undo_project())
        .expect("undo")
        .expect("undo step");
    assert!(
        runtime.block_on(handle.read_project_file(&result)).is_err(),
        "undo removes the adopted record"
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn run_bar_plans_and_runs_an_automatic_cascade_with_a_fake_provider(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let provider = install_image_provider(&harness, 1);
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_line_node(&handle, &runtime);
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (bar, window) = cx.add_window_view(|_, cx| RunBar::new(state, cx));
    let node = canvas_node("line");
    window.update(|_, cx| {
        bar.update(cx, |bar, cx| {
            bar.set_targets(vec![node.clone()], cx);
            bar.plan(cx);
        });
    });
    advance_to(&runtime, window, &bar, RunBarPhase::Planned);
    window.update(|_, cx| {
        bar.update(cx, |bar, cx| {
            let plan = bar.plan_view().expect("plan");
            assert_eq!(plan.scheduled_count(), 1);
            assert_eq!(plan.layers.len(), 1);
            assert_eq!(plan.layers[0][0].name.as_ref(), "Line");
            assert!(bar.pause_after_each_layer());
            bar.start_from_plan(cx);
        });
    });
    advance_to(&runtime, window, &bar, RunBarPhase::Finished);
    window.update(|_, cx| {
        bar.update(cx, |bar, _| {
            assert_eq!(bar.last_mode(), app::CascadeMode::Automatic);
            let outcomes = bar.outcomes();
            assert_eq!(outcomes.len(), 1);
            assert!(matches!(
                outcomes[0].disposition,
                app::RunDisposition::Adopted | app::RunDisposition::Ready
            ));
        })
    });
    let result = WorkspacePath::parse("canvases/main/results/line.json").expect("result path");
    assert!(
        runtime.block_on(handle.read_project_file(&result)).is_ok(),
        "the cascade adopts the generated image"
    );
    assert_eq!(
        provider.recorded_requests().len(),
        1,
        "the fake provider receives exactly one request"
    );
    window.update(|_, cx| {
        let other = canvas_node("other");
        bar.update(cx, |bar, cx| {
            bar.set_targets(vec![node.clone()], cx);
            assert_eq!(bar.phase(), RunBarPhase::Finished);
            assert_eq!(bar.outcomes().len(), 1);
            bar.set_targets(vec![other], cx);
            assert_eq!(bar.phase(), RunBarPhase::Finished);
            assert_eq!(bar.outcomes().len(), 1);
            bar.set_targets(Vec::new(), cx);
            assert_eq!(bar.phase(), RunBarPhase::Finished);
            assert_eq!(bar.outcomes().len(), 1);
            bar.set_targets(vec![node.clone()], cx);
            assert_eq!(bar.phase(), RunBarPhase::Finished);
            assert_eq!(bar.outcomes().len(), 1);
        });
    });
    window.update(|_, cx| bar.update(cx, |bar, cx| bar.plan(cx)));
    advance_to(&runtime, window, &bar, RunBarPhase::Planned);
    window.update(|_, cx| {
        bar.update(cx, |bar, _| {
            let plan = bar.plan_view().expect("replanned view");
            assert_eq!(plan.scheduled_count(), 1);
            assert_eq!(plan.quoted, 0);
            assert_eq!(plan.unknown, 1);
            assert!(
                plan.layers
                    .iter()
                    .flatten()
                    .any(|entry| entry.name.as_ref() == "Line"),
                "the target node is scheduled again"
            );
            assert!(
                !plan
                    .skipped
                    .iter()
                    .any(|entry| entry.name.as_ref() == "Line"),
                "a ready unlocked node is not skipped"
            );
        })
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn run_bar_step_with_gate_waits_after_the_layer_and_continues(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let provider = install_image_provider(&harness, 1);
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_line_node(&handle, &runtime);
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (bar, window) = cx.add_window_view(|_, cx| RunBar::new(state.clone(), cx));
    let node = SymbolId::parse("line").expect("node");
    window.update(|_, cx| {
        bar.update(cx, |bar, cx| {
            bar.set_targets(vec![canvas_node("line")], cx);
            bar.plan(cx);
        });
    });
    advance_to(&runtime, window, &bar, RunBarPhase::Planned);
    window.update(|_, cx| {
        bar.update(cx, |bar, cx| {
            bar.start(app::CascadeMode::StepWithGate, cx);
        });
    });
    advance_to(&runtime, window, &bar, RunBarPhase::Gate);
    let gate_strip = window.update(|_, cx| {
        let bar = bar.read(cx);
        let gate = bar.gate().expect("gate");
        assert_eq!(gate.layer(), 0);
        assert_eq!(gate.strips().len(), 1);
        gate.strips()[0].clone()
    });
    window.update(|window, cx| {
        assert!(!gate_strip.read(cx).candidates().is_empty());
        assert_eq!(gate_strip.read(cx).phase(), CandidateStripPhase::AwaitingChoice);
        assert!(
            !state.read(cx).node_is_generating(&node),
            "a node waiting for take adoption at a gate is no longer generating"
        );
        window.draw(cx).clear(cx);
    });
    window.update(|_, cx| bar.update(cx, |bar, cx| bar.continue_gate(cx)));
    window.update(|_, cx| {
        assert!(
            !state.read(cx).node_is_generating(&node),
            "the final layer has no next layer to register"
        );
    });
    advance_to(&runtime, window, &bar, RunBarPhase::Finished);
    window.update(|_, cx| {
        bar.update(cx, |bar, _| {
            assert_eq!(bar.last_mode(), app::CascadeMode::StepWithGate);
            assert_eq!(bar.outcomes().len(), 1);
        })
    });
    assert_eq!(provider.recorded_requests().len(), 1);
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn run_bar_pauses_a_multi_layer_plan_by_default(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let provider = install_image_provider(&harness, 3);
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_line_node(&handle, &runtime);
    write_file(
        &handle,
        &runtime,
        "canvases/main/nodes/next.xml",
        r#"<image-gen id="next" name="Next">
  <params provider="studio" model="image-preview" />
  <prompt>continue @{line}</prompt>
</image-gen>
"#,
    );
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (bar, window) = cx.add_window_view(|_, cx| RunBar::new(state, cx));
    window.update(|_, cx| {
        bar.update(cx, |bar, cx| {
            assert!(bar.pause_after_each_layer());
            assert_eq!(bar.last_mode(), app::CascadeMode::StepWithGate);
            bar.set_pause_after_each_layer(false, cx);
            bar.set_targets(vec![canvas_node("next")], cx);
            assert!(bar.pause_after_each_layer(), "new targets restore the default");
            bar.set_pause_after_each_layer(false, cx);
            bar.plan(cx);
            assert!(bar.pause_after_each_layer(), "a new plan restores the default");
        });
    });
    advance_to(&runtime, window, &bar, RunBarPhase::Planned);
    window.update(|_, cx| {
        bar.update(cx, |bar, cx| {
            assert_eq!(bar.plan_view().expect("plan").layers.len(), 2);
            bar.start_from_plan(cx);
        });
    });
    advance_to(&runtime, window, &bar, RunBarPhase::Gate);
    window.update(|_, cx| {
        let bar = bar.read(cx);
        assert_eq!(bar.last_mode(), app::CascadeMode::StepWithGate);
        assert_eq!(bar.gate().expect("gate").layer(), 0);
    });
    let result = WorkspacePath::parse("canvases/main/results/line.json").expect("result path");
    assert!(
        runtime.block_on(handle.read_project_file(&result)).is_err(),
        "the upstream output is not adopted without the user"
    );
    window.update(|_, cx| bar.update(cx, |bar, cx| bar.continue_gate(cx)));
    advance_to(&runtime, window, &bar, RunBarPhase::Finished);
    assert_eq!(
        provider.recorded_requests().len(),
        1,
        "the next layer is not submitted while its upstream output is not adopted"
    );
    window.update(|_, cx| bar.update(cx, |bar, cx| bar.plan(cx)));
    advance_to(&runtime, window, &bar, RunBarPhase::Planned);
    window.update(|_, cx| {
        bar.update(cx, |bar, cx| {
            assert_eq!(bar.plan_view().expect("replanned view").layers.len(), 2);
            bar.set_pause_after_each_layer(false, cx);
            bar.start_from_plan(cx);
        });
    });
    advance_to(&runtime, window, &bar, RunBarPhase::Finished);
    window.update(|_, cx| {
        assert_eq!(bar.read(cx).last_mode(), app::CascadeMode::Automatic);
    });
    assert!(
        runtime.block_on(handle.read_project_file(&result)).is_ok(),
        "a run without the pause adopts the upstream output"
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn candidate_strip_reports_running_when_opened_during_an_active_generation(
    cx: &mut TestAppContext,
) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let node = SymbolId::parse("line").expect("node");
    let task = app::TaskId::new();
    cx.update(|cx| {
        state.update(cx, |state, cx| {
            state.begin_generation_start(node.clone(), cx);
        });
    });
    let (strip, window) = cx.add_window_view(|_, cx| {
        CandidateStrip::new(state.clone(), canvas_node("line"), cx)
    });
    window.update(|_, cx| {
        assert!(state.read(cx).node_is_starting_generation(&node));
        assert_eq!(strip.read(cx).phase(), CandidateStripPhase::Running);
        state.update(cx, |state, cx| {
            state.register_generation_task(node.clone(), task.clone(), cx);
        });
        assert!(!state.read(cx).node_is_starting_generation(&node));
        assert!(state.read(cx).node_is_generating(&node));
        state.update(cx, |state, cx| {
            state.clear_generation_task(&node, &task, cx);
        });
    });
    window.run_until_parked();
    window.update(|_, cx| {
        assert!(!state.read(cx).node_is_generating(&node));
        assert_eq!(strip.read(cx).phase(), CandidateStripPhase::Idle);
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn run_bar_marks_invalid_parameter_entries_blocked_and_disables_run(
    cx: &mut TestAppContext,
) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    let mut descriptor = ProviderDescriptor::new("studio", "Studio", "1.0.0");
    descriptor.requires_secret = false;
    descriptor.models = vec![ProviderModel::new(
        "image-preview",
        "Image Preview",
        ProviderModelType::Image,
    )];
    harness.install_media_provider(Arc::new(
        ScriptedMediaProvider::new(descriptor).with_enum_parameter(
            "image-preview",
            MediaType::Image,
            "resolution",
            Some("Resolution"),
            &["1080p", "720p"],
            Some("1080p"),
            true,
        ),
    ));
    write_file(
        &handle,
        &runtime,
        "canvases/main/nodes/bad-param.xml",
        r#"<image-gen id="bad-param" name="Bad Param">
  <params provider="studio" model="image-preview" resolution="768p" />
  <prompt>paint a doorway</prompt>
</image-gen>
"#,
    );
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (bar, window) = cx.add_window_view(|_, cx| RunBar::new(state, cx));
    window.update(|_, cx| {
        bar.update(cx, |bar, cx| {
            bar.set_targets(vec![canvas_node("bad-param")], cx);
            bar.plan(cx);
        });
    });
    advance_to(&runtime, window, &bar, RunBarPhase::Planned);
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        bar.update(cx, |bar, _| {
            let plan = bar.plan_view().expect("plan");
            assert_eq!(plan.runnable_count(), 0);
            let entry = &plan.layers[0][0];
            assert_eq!(entry.reason, RunBarReason::Blocked);
            let detail = entry
                .detail
                .as_ref()
                .expect("diagnostic detail")
                .to_string();
            assert!(detail.contains("768p"), "{detail}");
            assert!(detail.contains("1080p"), "{detail}");
        });
        assert_eq!(window.find("run-bar-run").disabled(), Some(true));
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn run_bar_marks_locked_nodes_as_skipped_without_submitting(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_file(&handle, &runtime, "canvases/main/nodes/shot01.xml", IMAGE_NODE);
    write_file(&handle, &runtime, "canvases/main/nodes/shot02.xml", LOCKED_NODE);
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (bar, window) = cx.add_window_view(|_, cx| RunBar::new(state, cx));
    window.update(|_, cx| {
        bar.update(cx, |bar, cx| {
            bar.set_targets(
                vec![canvas_node("shot01"), canvas_node("shot02")],
                cx,
            );
            bar.plan(cx);
        });
    });
    advance_to(&runtime, window, &bar, RunBarPhase::Planned);
    window.update(|_, cx| {
        bar.update(cx, |bar, _| {
            let plan = bar.plan_view().expect("plan");
            assert!(
                plan.skipped
                    .iter()
                    .any(|entry| entry.name.as_ref() == "Shot 02")
            );
            assert!(
                plan.layers
                    .iter()
                    .flatten()
                    .any(|entry| entry.name.as_ref() == "Shot 01")
            );
        })
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

const REGRESSION_ENTITY: &str = r#"<entity id="linxiao" kind="character" name="林霄">
  <summary>主角</summary>
  <variant id="default" name="少年">
    <media id="primary" src="media/imports/portrait.png" name="Portrait" />
    <desc>黑发微乱。</desc>
  </variant>
</entity>
"#;

const REGRESSION_POSTER: &str = r#"<image-gen id="poster" name="Poster">
  <params provider="studio" model="image-preview" />
  <prompt>paint a doorway</prompt>
</image-gen>
"#;

#[gpui_kit::test]
fn a_real_workspace_tab_mounts_inputs_runs_and_adopts_one_revision(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let provider = install_image_provider(&harness, 1);
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    let media_directory = directory.path().join("media/imports");
    std::fs::create_dir_all(&media_directory).expect("media directory");
    std::fs::write(media_directory.join("portrait.png"), b"portrait").expect("portrait");
    write_file(&handle, &runtime, "entities/linxiao.xml", REGRESSION_ENTITY);
    write_file(&handle, &runtime, "canvases/main/nodes/poster.xml", REGRESSION_POSTER);
    write_line_node(&handle, &runtime);
    refresh(&handle, &runtime);
    let canvas_path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    let view = runtime
        .block_on(handle.open_semantic_canvas(&canvas_path))
        .expect("canvas view");
    let placement = |id: &str, x: f64| {
        NodeLayout::new(
            NodeId::parse(id).expect("node id"),
            Point::new(x, 0.0).expect("point"),
        )
    };
    let edit = SemanticCanvasEdit::new(canvas_path.clone())
        .expected_revision(view.revision().clone())
        .with_patches(vec![
            ViewPatch::SetLayout {
                layout: placement("poster", 400.0),
            },
            ViewPatch::SetLayout {
                layout: placement("line", 800.0),
            },
        ]);
    runtime
        .block_on(handle.apply_semantic_canvas_edit(edit, Default::default()))
        .expect("canvas layout");
    let actions = SemanticCanvasActions::new(handle.clone(), canvas_path.clone());
    runtime
        .block_on(actions.bind_role(
            SymbolId::parse("poster").expect("node"),
            "reference-image",
            "linxiao",
        ))
        .expect("input binding");
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let prefs = cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), None, cx)));
    let (shell, window) =
        cx.add_window_view(|window, cx| WorkspaceShell::new(state, prefs, window, cx));
    window.update(|window, cx| {
        window.resize(size(px(1280.), px(800.)));
        window.bounds_changed(cx);
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        shell.update(cx, |shell, cx| {
            shell.open_target(
                WorkspaceTabTarget::Canvas(canvas_path.clone()),
                window,
                cx,
            );
        });
    });
    wait_until(&runtime, window, "workspace semantic canvas", |window| {
        window.update(|_, cx| shell.read(cx).has_semantic_canvas())
    });
    let (bar, has_input_line) = window.update(|_, cx| {
        let panel = shell
            .read(cx)
            .semantic_canvas_panel()
            .cloned()
            .expect("semantic canvas panel");
        let projection = panel.read(cx).projection();
        let has_input_line = projection.lines().iter().any(|line| {
            line.purpose() == ProjectionPurpose::Input
                && line.source().as_str() == "rail:linxiao"
                && line.target().as_str() == "poster"
        });
        (panel.read(cx).run_bar().clone(), has_input_line)
    });
    assert!(
        has_input_line,
        "the workspace tab draws the structured input line"
    );
    window.update(|_, cx| {
        let panel = shell
            .read(cx)
            .semantic_canvas_panel()
            .cloned()
            .expect("semantic canvas panel");
        panel.update(cx, |panel, cx| {
            panel.focus_node_on_layout(
                &NodeId::parse("line").expect("line node"),
                cx,
            );
        });
        bar.update(cx, |bar, cx| bar.plan(cx));
    });
    advance_to(&runtime, window, &bar, RunBarPhase::Planned);
    window.update(|_, cx| {
        bar.update(cx, |bar, cx| bar.start_from_plan(cx));
    });
    advance_to(&runtime, window, &bar, RunBarPhase::Finished);
    let result = WorkspacePath::parse("canvases/main/results/line.json").expect("result path");
    assert!(
        runtime.block_on(handle.read_project_file(&result)).is_ok(),
        "the workspace tab adopts the generated output"
    );
    assert_eq!(provider.recorded_requests().len(), 1);
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

fn scratch_node_count(directory: &Path) -> usize {
    let root = directory.join(".openflow/scratch");
    let Ok(sessions) = std::fs::read_dir(&root) else {
        return 0;
    };
    sessions
        .flatten()
        .filter(|session| session.path().is_dir())
        .map(|session| {
            std::fs::read_dir(session.path().join("nodes"))
                .map(|nodes| nodes.flatten().filter(|node| node.path().is_file()).count())
                .unwrap_or_default()
        })
        .sum()
}

#[gpui_kit::test]
fn generating_an_entity_image_in_the_inspector_does_not_create_a_canvas_card(
    cx: &mut TestAppContext,
) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    let directory = create_project(&handle, &runtime, directory.path());
    write_file(
        &handle,
        &runtime,
        "entities/linxiao.xml",
        r#"<entity id="linxiao" kind="character" name="林霄">
  <variant id="default" name="少年">
    <desc>黑发微乱，穿青色布衣。</desc>
  </variant>
</entity>
"#,
    );
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let canvas = directory.join("canvases/main/canvas.json");
    let canvas_before = std::fs::read(&canvas).expect("canvas before");
    let state = app_state(&handle, cx);
    let (inspector, window) =
        cx.add_window_view(|window, cx| SemanticInspector::new(state, window, cx));
    window.update(|window, cx| {
        inspector.update(cx, |inspector, cx| {
            inspector.select("linxiao", window, cx);
        });
        window.draw(cx).clear(cx);
        window.click("semantic-inspector-entity-generate-image", cx);
    });
    wait_until(&runtime, window, "scratch generation node", |_window| {
        scratch_node_count(&directory) == 1
    });
    window.run_until_parked();
    assert_eq!(
        std::fs::read(&canvas).expect("canvas after"),
        canvas_before,
        "generating in the Inspector must not create a canvas card"
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn queued_generation_starts_after_the_running_single_node_generation_finishes(
    cx: &mut TestAppContext,
) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    let provider = install_image_provider(&harness, 2);
    write_file(&handle, &runtime, "canvases/main/nodes/shot01.xml", IMAGE_NODE);
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (inspector, window) = cx.add_window_view(|window, cx| {
        SemanticInspector::new(state.clone(), window, cx)
    });
    window.update(|window, cx| {
        inspector.update(cx, |inspector, cx| inspector.select("shot01", window, cx));
        window.draw(cx).clear(cx);
    });
    let node = SymbolId::parse("shot01").expect("node");
    wait_until(&runtime, window, "generation schema", |window| {
        window.update(|_, cx| inspector.read(cx).generation_schema().is_some())
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.click("generation-generate", cx);
    });
    wait_until(&runtime, window, "single-node generation running", |window| {
        window.update(|_, cx| {
            state.read(cx).active_generation_task_id(&node).is_some()
                && !inspector.read(cx).is_saving()
        })
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert_eq!(window.find("generation-queue-again").disabled(), None);
        window.click("generation-queue-again", cx);
        assert_eq!(state.read(cx).queued_generation_count(&node), 1);
    });
    wait_until(&runtime, window, "queued generation finishes", |window| {
        window.update(|_, cx| {
            provider.recorded_requests().len() == 2
                && !state.read(cx).node_is_generating(&node)
                && state.read(cx).queued_generation_count(&node) == 0
        })
    });
    assert_eq!(provider.recorded_requests().len(), 2);
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn cancelling_a_running_generation_clears_its_queue(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    let (provider, _entered, release) = install_controllable_image_provider(&harness, true);
    write_file(&handle, &runtime, "canvases/main/nodes/shot01.xml", IMAGE_NODE);
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (inspector, window) = cx.add_window_view(|window, cx| {
        SemanticInspector::new(state.clone(), window, cx)
    });
    window.update(|window, cx| {
        inspector.update(cx, |inspector, cx| inspector.select("shot01", window, cx));
        window.draw(cx).clear(cx);
    });
    let node = SymbolId::parse("shot01").expect("node");
    wait_until(&runtime, window, "generation schema", |window| {
        window.update(|_, cx| inspector.read(cx).generation_schema().is_some())
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.click("generation-generate", cx);
    });
    wait_until(&runtime, window, "single-node generation running", |window| {
        window.update(|_, cx| {
            state.read(cx).active_generation_task_id(&node).is_some()
                && !inspector.read(cx).is_saving()
        })
    });
    wait_until(&runtime, window, "accepted generation polling", |_window| {
        provider.resume_calls() == 1
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.click("generation-queue-again", cx);
        window.draw(cx).clear(cx);
        window.click("generation-queue-again", cx);
        assert_eq!(state.read(cx).queued_generation_count(&node), 2);
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.click("generation-cancel-run", cx);
        assert_eq!(state.read(cx).queued_generation_count(&node), 0);
    });
    wait_until(&runtime, window, "cancellation requested", |window| {
        window.update(|_, cx| {
            state
                .read(cx)
                .active_generation_task(&node)
                .is_some_and(|snapshot| snapshot.cancellation_requested())
                && provider.cancel_calls() == 1
        })
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert_eq!(window.find("generation-cancel-run").disabled(), Some(true));
        assert_eq!(window.find("generation-banner-cancel").disabled(), Some(true));
    });
    release.notify_one();
    wait_until(&runtime, window, "cancelled generation finishes", |window| {
        window.update(|_, cx| !state.read(cx).node_is_generating(&node))
    });
    for _ in 0..3 {
        pump(&runtime);
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert_eq!(state.read(cx).queued_generation_count(&node), 0);
            assert!(!state.read(cx).node_is_generating(&node));
            assert!(window.try_find("generation-recipe-error").is_none());
        });
    }
    assert_eq!(provider.recorded_requests().len(), 1);
    assert_eq!(provider.resume_calls(), 1);
    assert_eq!(provider.cancel_calls(), 1);
    assert!(!provider.cancel_context_was_cancelled());
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn unconfirmed_generation_cancellation_surfaces_result_unknown(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    let (provider, _entered, release) = install_controllable_image_provider(&harness, false);
    write_file(&handle, &runtime, "canvases/main/nodes/shot01.xml", IMAGE_NODE);
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (inspector, window) = cx.add_window_view(|window, cx| {
        SemanticInspector::new(state.clone(), window, cx)
    });
    window.update(|window, cx| {
        inspector.update(cx, |inspector, cx| inspector.select("shot01", window, cx));
        window.draw(cx).clear(cx);
    });
    let node = SymbolId::parse("shot01").expect("node");
    wait_until(&runtime, window, "generation schema", |window| {
        window.update(|_, cx| inspector.read(cx).generation_schema().is_some())
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.click("generation-generate", cx);
    });
    wait_until(&runtime, window, "single-node generation running", |window| {
        window.update(|_, cx| {
            state.read(cx).active_generation_task_id(&node).is_some()
                && !inspector.read(cx).is_saving()
        })
    });
    wait_until(&runtime, window, "accepted generation polling", |_window| {
        provider.resume_calls() == 1
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.click("generation-cancel-run", cx);
    });
    wait_until(&runtime, window, "cancellation requested", |window| {
        window.update(|_, cx| {
            state
                .read(cx)
                .active_generation_task(&node)
                .is_some_and(|snapshot| snapshot.cancellation_requested())
                && provider.cancel_calls() == 1
        })
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert_eq!(window.find("generation-cancel-run").disabled(), Some(true));
        assert_eq!(window.find("generation-banner-cancel").disabled(), Some(true));
    });
    release.notify_one();
    wait_until(&runtime, window, "unconfirmed generation finish", |window| {
        window.update(|_, cx| !state.read(cx).node_is_generating(&node))
    });
    for _ in 0..3 {
        pump(&runtime);
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(window.try_find("generation-recipe-error").is_some());
        });
    }
    assert_eq!(provider.resume_calls(), 1);
    assert_eq!(provider.cancel_calls(), 1);
    assert!(!provider.cancel_context_was_cancelled());
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn inspector_generation_runs_with_elapsed_and_shows_result_without_reselection(
    cx: &mut TestAppContext,
) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    let mut descriptor = ProviderDescriptor::new("studio", "Studio", "1.0.0");
    descriptor.requires_secret = false;
    descriptor.models = vec![ProviderModel::new(
        "video-preview",
        "Video Preview",
        ProviderModelType::Video,
    )];
    let provider = Arc::new(
        ScriptedMediaProvider::new(descriptor).with_empty_schema("video-preview", MediaType::Video),
    );
    let release = Arc::new(tokio::sync::Notify::new());
    provider.push_gated_generation(
        release.clone(),
        Ok(vec![GeneratedMedia::new(
            0,
            MediaType::Video,
            MediaSource::Bytes(b"scripted-video".to_vec()),
            "video/mp4",
        )]),
    );
    harness.install_media_provider(provider.clone());
    write_file(
        &handle,
        &runtime,
        "canvases/main/nodes/clip.xml",
        r#"<video-gen id="clip" name="Clip">
  <params provider="studio" model="video-preview" />
  <prompt>animate a doorway</prompt>
</video-gen>
"#,
    );
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let canvas_path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    let view = runtime
        .block_on(handle.open_semantic_canvas(&canvas_path))
        .expect("canvas view");
    let state = app_state(&handle, cx);
    cx.update(|cx| {
        state.update(cx, |state, cx| {
            state.set_active_canvas(Some(canvas_path.clone()), cx);
        });
    });
    let inspector_slot = Rc::new(RefCell::new(None));
    let canvas_slot = Rc::new(RefCell::new(None));
    let inspector_output = inspector_slot.clone();
    let canvas_output = canvas_slot.clone();
    let state_for_view = state.clone();
    let (_host, window) = cx.add_window_view(move |window, cx| {
        let inspector = cx.new(|cx| SemanticInspector::new(state_for_view.clone(), window, cx));
        let canvas =
            cx.new(|cx| SemanticCanvasPanel::from_view(state_for_view.clone(), view.clone(), cx));
        *inspector_output.borrow_mut() = Some(inspector.clone());
        *canvas_output.borrow_mut() = Some(canvas.clone());
        let host = cx.new(|_| InspectorCanvasHost { inspector, canvas });
        Root::new(host, window, cx)
    });
    let inspector = inspector_slot.borrow_mut().take().expect("inspector view");
    let canvas = canvas_slot.borrow_mut().take().expect("canvas view");
    window.simulate_resize(size(px(1440.), px(1200.)));
    window.update(|window, cx| {
        window.activate_window();
        canvas.update(cx, |canvas, cx| {
            canvas.set_zoom(2.0, cx);
            canvas.focus_node_on_layout(&NodeId::parse("clip").expect("node id"), cx);
        });
        inspector.update(cx, |inspector, cx| inspector.select("clip", window, cx));
    });
    wait_until(&runtime, window, "video generation schema", |window| {
        window.update(|_, cx| {
            inspector
                .read(cx)
                .generation_schema()
                .is_some_and(|schema| schema.model() == "video-preview")
                && !inspector.read(cx).is_saving()
                && canvas.read(cx).candidate_strip().is_some()
        })
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.click("generation-generate", cx);
    });
    let node = SymbolId::parse("clip").expect("node");
    wait_until(&runtime, window, "generation running", |window| {
        window.update(|_, cx| {
            provider.recorded_requests().len() == 1
                && state
                    .read(cx)
                    .active_generation_task(&node)
                    .is_some_and(|task| matches!(task.state(), app::TaskState::Running))
        })
    });
    let strip = window.update(|_, cx| {
        canvas
            .read(cx)
            .candidate_strip()
            .cloned()
            .expect("candidate strip")
    });
    let media_running = ui::i18n::localize_key("media.generation.running");
    let inspector_running = ui::i18n::localize_key("workspace.inspector.generation.running");
    let media_queued = ui::i18n::localize_key("media.generation.queued");
    let inspector_queued = ui::i18n::localize_key("workspace.inspector.generation.queued");
    window.update(|window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
    });
    window.run_until_parked();
    let clock_lag =
        Instant::now().saturating_duration_since(window.background_executor.now());
    window.background_executor.advance_clock(clock_lag);
    window.run_until_parked();
    window
        .background_executor
        .advance_clock(Duration::from_secs(1));
    window.run_until_parked();
    let before_elapsed = window.update(|_, cx| {
        state
            .read(cx)
            .active_generation_task(&node)
            .expect("active task")
            .elapsed(cx.background_executor().now())
    });
    let before_label = ui::format::elapsed(before_elapsed);
    let before_texts = visible_texts(window);
    assert!(before_texts.iter().any(|text| text.contains(&media_running)));
    assert!(before_texts.iter().any(|text| text.contains(&inspector_running)));
    assert!(
        before_texts
            .iter()
            .all(|text| !text.contains(&media_queued) && !text.contains(&inspector_queued)),
        "{before_texts:?}"
    );
    assert!(
        before_texts
            .iter()
            .filter(|text| text.contains(&before_label))
            .count()
            >= 2,
        "{before_texts:?}"
    );
    window
        .background_executor
        .advance_clock(Duration::from_secs(1));
    window.run_until_parked();
    let after_elapsed = window.update(|_, cx| {
        state
            .read(cx)
            .active_generation_task(&node)
            .expect("active task")
            .elapsed(cx.background_executor().now())
    });
    let after_label = ui::format::elapsed(after_elapsed);
    assert_ne!(before_label, after_label);
    let after_texts = visible_texts(window);
    assert!(
        after_texts.iter().any(|text| text.contains(&after_label)),
        "{after_texts:?}"
    );
    release.notify_one();
    wait_until(&runtime, window, "generation finished", |window| {
        window.update(|_, cx| {
            provider.recorded_requests().len() == 1
                && state.read(cx).active_generation_task(&node).is_none()
                && !state.read(cx).node_is_generating(&node)
                && strip.read(cx).candidates().len() == 1
                && strip.read(cx).phase() == CandidateStripPhase::AwaitingChoice
        })
    });
    window.update(|window, cx| {
        strip.update(cx, |strip, cx| strip.adopt_selected(window, cx));
    });
    wait_until(&runtime, window, "adopted output appears", |window| {
        window.update(|_, cx| {
            let snapshot_has_output = state.read(cx).semantic_snapshot().is_some_and(|snapshot| {
                snapshot.core().output_media_in(&canvas_node("clip")).is_some()
            });
            let card_has_output = canvas
                .read(cx)
                .projection()
                .cards()
                .iter()
                .any(|card| card.id().as_str() == "clip" && card.output().is_some());
            snapshot_has_output && card_has_output
        })
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert!(window.try_find("semantic-generation-output").is_some());
        let card = canvas
            .read(cx)
            .projection()
            .cards()
            .iter()
            .find(|card| card.id().as_str() == "clip")
            .cloned()
            .expect("canvas card");
        assert!(
            card.output().is_some(),
            "the canvas card should carry the adopted output"
        );
    });
    let finished_texts = visible_texts(window);
    assert!(
        finished_texts.iter().all(|text| {
            !text.contains(&media_running)
                && !text.contains(&inspector_running)
                && !text.contains(&media_queued)
                && !text.contains(&inspector_queued)
        }),
        "{finished_texts:?}"
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn a_missing_tracked_generation_task_clears_when_tasks_update(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    let _provider = install_image_provider(&harness, 1);
    write_file(&handle, &runtime, "canvases/main/nodes/shot01.xml", IMAGE_NODE);
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let node = SymbolId::parse("shot01").expect("node");
    let missing_task = app::TaskId::new();
    cx.update(|cx| {
        state.update(cx, |state, cx| {
            state.register_generation_task(node.clone(), missing_task, cx);
        });
    });
    assert!(cx.update(|cx| state.read(cx).node_is_generating(&node)));
    let task = handle
        .plan_semantic_node(canvas_node("shot01"))
        .expect("plan task");
    assert!(runtime.block_on(task.result()).is_ok());
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        if cx.update(|cx| !state.read(cx).node_is_generating(&node)) {
            break;
        }
        assert!(Instant::now() < deadline, "missing tracked task was not pruned");
        pump(&runtime);
    }
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}
