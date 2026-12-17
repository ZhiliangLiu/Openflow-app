use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use app::test_support::{ScriptedTextProvider, ScriptedTextStep, TestAppHarness, TextEvent};
use app::{
    AppHandle, CreativeDefaults, FinishReason, ModelConfig, NewSemanticProject, NodeId, NodeLayout,
    Point, Protocol, ProviderConfig, SemanticCanvasEdit, SymbolId, TextProviderChange, ViewPatch,
    WorkspacePath,
};
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AppContext as _, Entity, Modifiers, SharedString, TestAppContext, point, px, size,
};
use project_model::{
    BudgetPolicy, MatrixAxis, MatrixShootSpec, ProjectBudgetLedger, RecipeNodeTemplate,
    RecipeParamKind, RecipeParamSpec, SubgraphRecipe,
};
use theme::{ThemePreference, ThemeRegistry};

use ui::canvas::nodes::semantic::SemanticCanvasActions;
use ui::state::{AppState, UiPreferences};
use ui::workspace::{CreativeStudioDrawer, WorkspaceShell};

const ENTITY_XML: &str = r#"<entity id="linxiao" kind="character" name="林霄">
  <summary>主角</summary>
  <variant id="default" name="少年">
    <desc>黑发微乱。</desc>
    <media id="primary" src="media/imports/linxiao.png" name="Linxiao" />
  </variant>
</entity>
"#;

const POSTER_XML: &str = r#"<image-gen id="poster" name="Poster">
  <params provider="studio" model="image-preview" aspect-ratio="16:9" />
  <prompt>paint a rainy doorway @{ep01/shot-1}</prompt>
</image-gen>
"#;

const TEXT_NODE_XML: &str = r#"<text-gen id="line" name="Line">
  <params provider="local-test" model="test-model" />
  <prompt>write a line</prompt>
</text-gen>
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
    let request = NewSemanticProject::new(directory.to_path_buf(), "Creative")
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

fn app_state(handle: &AppHandle, cx: &mut TestAppContext) -> Entity<AppState> {
    cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)))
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

fn install_text_provider(
    harness: &TestAppHarness,
    runtime: &tokio::runtime::Runtime,
) -> Arc<ScriptedTextProvider> {
    let provider = Arc::new(ScriptedTextProvider::new());
    provider.push_step(ScriptedTextStep::events(vec![
        TextEvent::TextDelta {
            block_id: "block-1".to_owned(),
            text: "the written line".to_owned(),
        },
        TextEvent::Finished {
            reason: FinishReason::Stop,
        },
    ]));
    harness.install_text_provider(provider.clone());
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
    provider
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

fn open_shell<'a>(
    handle: &AppHandle,
    runtime: &tokio::runtime::Runtime,
    cx: &'a mut TestAppContext,
    canvas: &WorkspacePath,
) -> (Entity<WorkspaceShell>, &'a mut gpui_kit::VisualTestContext) {
    let canvas = canvas.clone();
    runtime
        .block_on(handle.update_local_project_state(move |local| {
            local.set_last_canvas(Some(canvas.as_str()));
            Ok(())
        }))
        .expect("local state saved");
    let state = app_state(handle, cx);
    let prefs = cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), None, cx)));
    let (shell, window) =
        cx.add_window_view(|window, cx| WorkspaceShell::new(state, prefs, window, cx));
    window.update(|window, cx| {
        window.resize(size(px(1280.), px(800.)));
        window.bounds_changed(cx);
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    (shell, window)
}

#[gpui_kit::test]
fn creative_drawers_load_selected_node_candidates_and_script_context(cx: &mut TestAppContext) {
    let _locale_guard = ui::i18n::scope_locale(ui::i18n::LocalePreference::En, None);
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_file(&handle, &runtime, "entities/linxiao.xml", ENTITY_XML);
    write_file(
        &handle,
        &runtime,
        "media/imports/linxiao.png",
        "linxiao placeholder",
    );
    write_file(&handle, &runtime, "canvases/main/nodes/poster.xml", POSTER_XML);
    write_file(
        &handle,
        &runtime,
        "docs/ep01.md",
        "---\nid: ep01\nkind: script\nname: EP01\n---\n\n# Shot 1 {#shot-1}\nEstablish the rainy doorway.\n",
    );
    refresh(&handle, &runtime);
    let canvas_path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    let actions = SemanticCanvasActions::new(handle.clone(), canvas_path.clone());
    runtime
        .block_on(actions.bind_role(
            SymbolId::parse("poster").expect("poster"),
            "reference-image",
            "linxiao/default",
        ))
        .expect("input binding");
    refresh(&handle, &runtime);
    place_generation_card(&handle, &runtime, &canvas_path, "poster", 80.0);
    install_test_theme(cx);
    let (shell, window) = open_shell(&handle, &runtime, cx, &canvas_path);
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        assert!(
            window.try_find("workspace-more").is_some(),
            "the title bar exposes the overflow menu that contains creative studio"
        );
    });
    wait_until(&runtime, window, "workspace canvas", |window| {
        window.update(|_, cx| shell.read(cx).has_semantic_canvas())
    });
    window.update(|_, cx| {
        let panel = shell
            .read(cx)
            .semantic_canvas_panel()
            .cloned()
            .expect("semantic canvas panel");
        panel.update(cx, |panel, cx| {
            panel.focus_node_on_layout(&NodeId::parse("poster").expect("generation card"), cx);
        });
    });

    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_creative_drawer(CreativeStudioDrawer::RoughCutStrip, window, cx);
        });
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    window.update(|window, cx| {
        let state = shell.read(cx).creative_studio_state(cx);
        assert_eq!(state.active_drawer, CreativeStudioDrawer::RoughCutStrip);
        let rough_cut = state.rough_cut.as_ref().expect("rough cut");
        assert!(
            rough_cut.shots.iter().any(|shot| shot.node_id == "poster"),
            "the selected node appears in the rough cut"
        );
        assert!(window.try_find("studio-drawer-close").is_some());
        assert!(window.try_find("creative-studio-overlay-close").is_none());
        assert!(window.try_find("rough-cut-summary").is_some());
        assert!(window.try_find("rough-cut-export-bar").is_some());
        assert!(window.try_find("rough-cut-export-menu").is_some());
        assert!(window.try_find("render-rough-cut-mp4").is_some());
        assert!(window.try_find("export-otio").is_none());
        assert!(window.try_find("export-fcpxml").is_none());
        assert!(window.try_find("export-capcut").is_none());
        let rough_cut_tab = window.find_by_label("Rough-Cut & Animatic Strip");
        assert_eq!(rough_cut_tab.role(), Some(gpui_kit::Role::Tab));
        assert_eq!(rough_cut_tab.selected(), Some(true));
    });

    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_creative_drawer(CreativeStudioDrawer::EntityContactSheet, window, cx);
        });
    });
    window.update(|_, cx| {
        let state = shell.read(cx).creative_studio_state(cx);
        let sheet = state.contact_sheet.as_ref().expect("contact sheet");
        assert_eq!(sheet.entity_id, "linxiao");
        assert!(sheet.entries.iter().any(|entry| entry.node_id == "poster"));
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        assert_eq!(window.find("contact-bind-voice").disabled(), Some(true));
    });

    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_creative_drawer(CreativeStudioDrawer::MatrixShoot, window, cx);
        });
    });
    window.update(|_, cx| {
        let state = shell.read(cx).creative_studio_state(cx);
        let spec = state.active_matrix_spec.as_ref().expect("matrix spec");
        assert_eq!(spec.target_node, "poster");
        let plan = state.matrix_plan.as_ref().expect("matrix plan");
        assert_eq!(plan.plan.cells.len(), 2);
    });

    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_creative_drawer(CreativeStudioDrawer::AudioFirstPlanner, window, cx);
        });
    });
    window.update(|_, cx| {
        let state = shell.read(cx).creative_studio_state(cx);
        assert!(state.audio_first.is_some());
    });

    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn workspace_more_menu_opens_creative_studio_drawer(cx: &mut TestAppContext) {
    let _locale_guard = ui::i18n::scope_locale(ui::i18n::LocalePreference::En, None);
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    install_test_theme(cx);
    let canvas_path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    let (shell, window) = open_shell(&handle, &runtime, cx, &canvas_path);
    wait_until(&runtime, window, "workspace canvas", |window| {
        window.update(|_, cx| shell.read(cx).has_semantic_canvas())
    });
    window.update(|window, cx| window.click(SharedString::from("workspace-more"), cx));
    window.run_until_parked();
    let bounds = window.update(|window, cx| {
        window.render_frame(cx);
        window
            .within("popup-menu")
            .find_by_label("Creative Studio")
            .bounds()
    });
    window.simulate_click(bounds.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(
            shell.read(cx).creative_studio_state(cx).active_drawer,
            CreativeStudioDrawer::RoughCutStrip
        );
        assert!(window.try_find("studio-drawer-close").is_some());
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn lightbox_waits_for_app_confirmation_before_marking_a_take_adopted(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    install_text_provider(&harness, &runtime);
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_file(&handle, &runtime, "canvases/main/nodes/line.xml", TEXT_NODE_XML);
    refresh(&handle, &runtime);
    let node = app::NodeKey::new(
        app::SymbolScope::Canvas(SymbolId::parse("main").expect("canvas")),
        SymbolId::parse("line").expect("node"),
    );
    let takes = runtime
        .block_on(handle.semantic_generation_execute_text_for_test(
            node,
            app::TaskId::new(),
            "write a line".to_owned(),
            "local-test".to_owned(),
            "test-model".to_owned(),
        ))
        .expect("candidate takes");
    assert_eq!(takes.len(), 1);
    install_test_theme(cx);
    let canvas_path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    let (shell, window) = open_shell(&handle, &runtime, cx, &canvas_path);
    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_creative_drawer(CreativeStudioDrawer::LightboxTriage, window, cx);
        });
    });
    wait_until(&runtime, window, "lightbox candidates", |window| {
        window.update(|_, cx| {
            shell
                .read(cx)
                .creative_studio_state(cx)
                .lightbox
                .as_ref()
                .is_some_and(|session| !session.takes.is_empty())
        })
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        assert!(window.try_find("lightbox-region-grid").is_some());
        assert!(window.try_find_by_label("Row 2 · Column 2").is_some());
    });
    let take_id = window.update(|_, cx| {
        shell
            .read(cx)
            .creative_studio_state(cx)
            .lightbox
            .as_ref()
            .expect("lightbox")
            .takes[0]
            .take_id
            .clone()
    });
    window.update(|window, cx| {
        window.click(SharedString::from(format!("lightbox-adopt-{take_id}")), cx);
    });
    window.update(|_, cx| {
        let state = shell.read(cx).creative_studio_state(cx);
        let session = state.lightbox.as_ref().expect("lightbox");
        assert_eq!(
            session.takes[0].decision,
            project_model::TakeDecision::Pending
        );
        assert_eq!(
            state.adoption_in_flight.as_deref(),
            Some(session.takes[0].take_id.as_str())
        );
    });
    wait_until(&runtime, window, "take adoption", |window| {
        window.update(|_, cx| {
            shell
                .read(cx)
                .creative_studio_state(cx)
                .lightbox
                .as_ref()
                .is_some_and(|session| {
                    session.takes[0].decision == project_model::TakeDecision::Adopted
                })
        })
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert!(window.try_find("lightbox-shortcuts").is_some());
        assert!(
            window
                .try_find(SharedString::from(format!("lightbox-adopt-{take_id}")))
                .is_none(),
            "an adopted take does not offer another adoption"
        );
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn recipe_parameters_gate_instantiation_and_nodes_mount_at_draft_coordinates(
    cx: &mut TestAppContext,
) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    let recipe = SubgraphRecipe {
        id: "cine".into(),
        name: "Cinematic".into(),
        description: String::new(),
        params: vec![RecipeParamSpec {
            key: "hero".into(),
            label: "Hero".into(),
            kind: RecipeParamKind::Text,
            required: true,
            default_value: None,
            choices: Vec::new(),
        }],
        nodes: vec![
            RecipeNodeTemplate {
                slot_id: "keyframe".into(),
                display_name: "Keyframe {{hero}}".into(),
                kind: "image-gen".into(),
                provider: Some("studio".into()),
                model: Some("image-preview".into()),
                prompt_template: "Keyframe for {{hero}}".into(),
                params: std::collections::BTreeMap::new(),
                offset_x: 0.0,
                offset_y: 0.0,
            },
            RecipeNodeTemplate {
                slot_id: "video".into(),
                display_name: "Video {{hero}}".into(),
                kind: "video-gen".into(),
                provider: Some("studio".into()),
                model: Some("video-preview".into()),
                prompt_template: "Animate @{{{slot:keyframe}}}".into(),
                params: std::collections::BTreeMap::new(),
                offset_x: 360.0,
                offset_y: 0.0,
            },
        ],
        edges: Vec::new(),
    };
    runtime
        .block_on(handle.save_subgraph_recipe(recipe))
        .expect("recipe saved");
    install_test_theme(cx);
    let canvas_path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    let (shell, window) = open_shell(&handle, &runtime, cx, &canvas_path);
    wait_until(&runtime, window, "workspace canvas", |window| {
        window.update(|_, cx| shell.read(cx).has_semantic_canvas())
    });
    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_creative_drawer(CreativeStudioDrawer::RecipeLibrary, window, cx);
        });
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    window.update(|window, cx| {
        window.click("recipe-configure-cine", cx);
        assert_eq!(
            shell
                .read(cx)
                .creative_studio_state(cx)
                .active_recipe
                .as_deref(),
            Some("cine")
        );
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    window.run_until_parked();
    window.update(|window, cx| {
        window.click_at("recipe-apply-cine", point(px(16.), px(14.)), cx);
    });
    window.run_until_parked();
    window.update(|window, cx| window.draw(cx).clear(cx));
    window.update(|_, cx| {
        let state = shell.read(cx).creative_studio_state(cx);
        assert!(
            state
                .recipe_issues
                .iter()
                .any(|issue| issue.code == "project_model.recipe.missing_param"),
            "missing required parameters are reported"
        );
        assert!(
            handle
                .semantic_snapshot()
                .expect("snapshot")
                .core()
                .generation_nodes()
                .next()
                .is_none(),
            "nothing is written before the required parameters are present"
        );
    });
    window.update(|window, cx| {
        let panel = shell.read(cx).creative_studio_panel().clone();
        panel.update(cx, |panel, cx| {
            panel.set_recipe_param("hero", "linxiao", window, cx);
        });
        window.draw(cx).clear(cx);
    });
    window.update(|window, cx| {
        window.click_at("recipe-apply-cine", point(px(16.), px(14.)), cx);
    });
    wait_until(&runtime, window, "recipe nodes", |window| {
        window.run_until_parked();
        runtime
            .block_on(handle.open_semantic_canvas(&canvas_path))
            .is_ok_and(|view| view.document().layouts().len() == 2)
    });
    let view = runtime
        .block_on(handle.open_semantic_canvas(&canvas_path))
        .expect("canvas view");
    let mut xs = view
        .document()
        .layouts()
        .iter()
        .map(|layout| layout.position().x())
        .collect::<Vec<_>>();
    xs.sort_by(|left, right| left.partial_cmp(right).expect("ordered"));
    assert!((xs[0] - 0.0).abs() < 0.01);
    assert!((xs[1] - 360.0).abs() < 0.01);
    let keyframe = WorkspacePath::parse("canvases/main/nodes/r_cine_1_keyframe.xml").expect("keyframe path");
    assert!(
        runtime
            .block_on(handle.read_project_file(&keyframe))
            .is_ok()
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn creative_studio_matrix_footer_tracks_selection_and_budget_blocking(cx: &mut TestAppContext) {
    let _locale_guard = ui::i18n::scope_locale(ui::i18n::LocalePreference::En, None);
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    install_test_theme(cx);
    let canvas_path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    let (shell, window) = open_shell(&handle, &runtime, cx, &canvas_path);
    let spec = MatrixShootSpec {
        target_node: "poster".into(),
        base_prompt: "rainy doorway".into(),
        default_cost_cents: 100,
        axes: vec![MatrixAxis::Seed {
            label: "Seeds".into(),
            seeds: vec![1, 2],
        }],
    };
    window.update(|window, cx| {
        let panel = shell.read(cx).creative_studio_panel().clone();
        panel.update(cx, |panel, cx| {
            panel.state_mut().budget_ledger = ProjectBudgetLedger {
                policy: BudgetPolicy {
                    per_run_soft_cap_cents: Some(150),
                    project_soft_cap_cents: None,
                    warn_threshold_percent: 80,
                },
                ..ProjectBudgetLedger::default()
            };
            panel
                .state_mut()
                .prepare_matrix_shoot(&spec)
                .expect("matrix plan");
            panel.open_drawer(CreativeStudioDrawer::MatrixShoot, cx);
        });
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    window.update(|window, cx| {
        assert!(window.try_find("studio-drawer-close").is_some());
        assert!(window.try_find("creative-studio-overlay-close").is_none());
        assert!(window.try_find("matrix-header").is_some());
        assert!(window.try_find("matrix-footer").is_some());
        assert!(window.try_find("matrix-select-all").is_some());
        assert!(window.try_find("matrix-cell-0").is_some());
        assert!(window.try_find("matrix-cell-1").is_some());
        assert!(window.try_find("studio-matrix-budget").is_some());
        assert_eq!(window.find("matrix-dispatch-run").disabled(), Some(true));
        assert_eq!(window.find("matrix-cell-0").selected(), Some(true));
        assert_eq!(
            shell.read(cx).creative_studio_state(cx).active_drawer,
            CreativeStudioDrawer::MatrixShoot
        );
        let state = shell.read(cx).creative_studio_state(cx);
        assert_eq!(state.selected_matrix_indices(), vec![0, 1]);
        assert_eq!(state.selected_matrix_total_cents(), 200);
    });
    window.update(|window, cx| {
        let panel = shell.read(cx).creative_studio_panel().clone();
        panel.update(cx, |panel, cx| {
            panel.state_mut().set_all_matrix_cells(false);
            cx.notify();
        });
        window.draw(cx).clear(cx);
    });
    window.update(|window, cx| {
        assert_eq!(window.find("matrix-dispatch-run").disabled(), Some(true));
        assert_eq!(window.find("matrix-cell-0").selected(), Some(false));
        assert_eq!(window.find("matrix-select-all").checked(), Some(false));
        assert!(
            shell
                .read(cx)
                .creative_studio_state(cx)
                .matrix_selection_is_empty()
        );
    });
    window.update(|window, cx| {
        let panel = shell.read(cx).creative_studio_panel().clone();
        panel.update(cx, |panel, cx| {
            panel
                .state_mut()
                .budget_ledger
                .policy
                .per_run_soft_cap_cents = Some(10_000);
            panel.state_mut().set_all_matrix_cells(true);
            cx.notify();
        });
        window.draw(cx).clear(cx);
    });
    window.update(|window, _| {
        assert_eq!(window.find("matrix-dispatch-run").disabled(), None);
        assert_eq!(window.find("matrix-select-all").checked(), Some(true));
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}
