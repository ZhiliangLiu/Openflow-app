use crate::common;

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use app::{
    App, AppConfig, AppHandle, GeneratedMedia, MediaSource, MediaType, NleExportFormat,
    PlatformPorts, ProjectLocation, ProviderBalance, ProviderDescriptor, ProviderModel,
    ProviderModelType, ProviderPrice, Viewport, WorkspacePath,
};
use futures::future::BoxFuture;
use project_model::{
    AdoptedDigestRecord, BudgetPolicy, DialogueLine, InstantiatedSubgraph, MatrixAxis,
    MatrixShootSpec, ProjectBudgetLedger, RecipeEdgeTemplate, RecipeNodeTemplate, RoughCutTimeline,
    SpendCategory, SpendEntry, SubgraphRecipe, SymbolId, VoiceBinding,
};
use providers::{
    KeyBalance, MediaCancel, MediaPoll, MediaProviderPlugin, MediaRequest, MediaSubmission,
    ModelParameterSchema, ParameterSpec, ParameterValueType, PluginContext, PriceRequest,
    ProviderError, ProviderTaskData,
};
use types::CancellationToken;

#[tokio::test]
async fn creative_studio_state_persists_to_the_project_local_state_file() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = temp.path().join("studio-state");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(app::NewSemanticProject::new(
            directory.clone(),
            "Studio State",
        ))
        .await
        .expect("create semantic project");

    handle
        .record_budget_spend(SpendEntry {
            node_id: node_key("shot_01").to_string(),
            take_id: "take-1".into(),
            category: SpendCategory::Video,
            cost_cents: 240,
            adopted: false,
        })
        .await
        .expect("budget spend");
    handle
        .save_adopted_digest(
            node_key("shot_01"),
            AdoptedDigestRecord {
                prompt_digest: Some("prompt".into()),
                params_digest: Some("params".into()),
                upstream_revisions: BTreeMap::from([("char_lin".into(), "rev-3".into())]),
                media_digests: BTreeMap::new(),
                consumed_references: Vec::new(),
            },
        )
        .await
        .expect("adopted digest");
    handle
        .save_subgraph_recipe(recipe())
        .await
        .expect("recipe saved");

    let state_text =
        std::fs::read_to_string(directory.join(".openflow/state.json")).expect("state file");
    let state: serde_json::Value = serde_json::from_str(&state_text).expect("state json");
    assert_eq!(
        state["creative_studio"]["budget_ledger"]["entries"][0]["cost_cents"],
        serde_json::json!(240)
    );
    assert_eq!(
        state["creative_studio"]["adopted_digests"][&node_key("shot_01").to_string()]["prompt_digest"],
        serde_json::json!("prompt")
    );
    assert_eq!(
        state["creative_studio"]["recipes"][0]["id"],
        serde_json::json!("cine_still")
    );

    let local = handle.local_project_state().expect("local state");
    assert_eq!(local.budget_ledger().total_spend_cents(), 240);
    assert_eq!(
        local
            .adopted_digests()
            .get(&node_key("shot_01"))
            .and_then(|record| record.prompt_digest.as_deref()),
        Some("prompt")
    );
    assert_eq!(local.subgraph_recipes(), vec![recipe()]);

    handle
        .open_project(ProjectLocation::new(directory))
        .await
        .expect("reopen project");
    let reopened = handle.local_project_state().expect("reopened state");
    assert_eq!(reopened.budget_ledger().total_spend_cents(), 240);
    assert_eq!(
        reopened
            .adopted_digests()
            .get(&node_key("shot_01"))
            .and_then(|record| record.params_digest.as_deref()),
        Some("params")
    );

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn instantiated_recipe_commits_atomically_and_undoes_in_one_step() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = temp.path().join("recipe-commit");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(app::NewSemanticProject::new(directory, "Recipe Commit"))
        .await
        .expect("create semantic project");

    let instantiated = instantiate_recipe();
    let receipt = handle
        .commit_instantiated_recipe(&instantiated)
        .await
        .expect("recipe commit");
    assert!(receipt.can_undo());
    assert_eq!(receipt.paths().len(), 2);

    for node in &instantiated.nodes {
        let path = WorkspacePath::parse(&node.relative_path).expect("path");
        let content = handle.read_project_file(&path).await.expect("node file");
        assert_eq!(String::from_utf8(content).expect("utf8"), node.xml_content);
    }

    let undo = handle.undo_project().await.expect("undo").expect("receipt");
    assert!(undo.can_redo());
    for node in &instantiated.nodes {
        let path = WorkspacePath::parse(&node.relative_path).expect("path");
        assert!(handle.read_project_file(&path).await.is_err());
    }

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn rough_cut_export_writes_through_the_workspace_root() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let timeline = RoughCutTimeline::project(
        "Export Cut",
        &project_model::SemanticSnapshot::empty(),
        &[SymbolId::parse("shot_01").expect("node")],
        &BTreeMap::new(),
        3000,
    );
    let output_directory = tempfile::tempdir().expect("output");
    let output = output_directory.path().join("rough-cut.otio");
    let written = handle
        .export_rough_cut_to_path(&timeline, NleExportFormat::Otio, &output)
        .await
        .expect("rough cut export");
    assert!(written > 0);
    let content = std::fs::read_to_string(&output).expect("exported file");
    assert!(content.contains("\"OTIO_SCHEMA\": \"Timeline.1\""));

    let relative = std::path::Path::new("rough-cut.otio");
    let error = handle
        .export_rough_cut_to_path(&timeline, NleExportFormat::Otio, relative)
        .await
        .expect_err("relative export path");
    assert_eq!(error.code().as_str(), "app.invalid_path");

    app.shutdown().await.expect("shutdown");
}

fn recipe() -> SubgraphRecipe {
    SubgraphRecipe {
        id: "cine_still".into(),
        name: "Cine Still".into(),
        description: "Keyframe followed by a short video".into(),
        params: Vec::new(),
        nodes: vec![
            RecipeNodeTemplate {
                slot_id: "keyframe".into(),
                display_name: "Keyframe".into(),
                kind: "image-gen".into(),
                provider: Some("studio".into()),
                model: Some("image-preview".into()),
                prompt_template: "Rainy street establishing shot".into(),
                params: BTreeMap::new(),
                offset_x: 0.0,
                offset_y: 0.0,
            },
            RecipeNodeTemplate {
                slot_id: "video".into(),
                display_name: "Video".into(),
                kind: "video-gen".into(),
                provider: Some("studio".into()),
                model: Some("video-preview".into()),
                prompt_template: "Animate the keyframe".into(),
                params: BTreeMap::new(),
                offset_x: 360.0,
                offset_y: 0.0,
            },
        ],
        edges: vec![RecipeEdgeTemplate {
            from_slot: "keyframe".into(),
            from_selector: None,
            to_slot: "video".into(),
            role: "first-frame".into(),
        }],
    }
}

fn instantiate_recipe() -> InstantiatedSubgraph {
    recipe()
        .instantiate("ep01", &BTreeMap::new(), 0.0, 0.0)
        .expect("instantiate")
}

fn node_key(value: &str) -> app::NodeKey {
    app::NodeKey::new(
        app::SymbolScope::Canvas(SymbolId::parse("main").expect("canvas")),
        SymbolId::parse(value).expect("node"),
    )
}

const CREATIVE_PROVIDER: &str = "studio";
const CREATIVE_MODEL: &str = "image-preview";

struct ScriptedCreativeProvider {
    descriptor: ProviderDescriptor,
    generations: Mutex<VecDeque<Vec<GeneratedMedia>>>,
    price: Mutex<Option<ProviderPrice>>,
    generate_calls: AtomicUsize,
}

impl ScriptedCreativeProvider {
    fn new() -> Self {
        let mut descriptor = ProviderDescriptor::new(CREATIVE_PROVIDER, "Scripted creative", "1");
        descriptor.models.push(ProviderModel::new(
            CREATIVE_MODEL,
            "Image preview",
            ProviderModelType::Image,
        ));
        Self {
            descriptor,
            generations: Mutex::new(VecDeque::new()),
            price: Mutex::new(None),
            generate_calls: AtomicUsize::new(0),
        }
    }

    fn push_image(&self) {
        let index = self.generate_calls.load(Ordering::SeqCst);
        self.generations
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push_back(vec![GeneratedMedia::new(
                0,
                MediaType::Image,
                MediaSource::Bytes(format!("scripted-image-{index}").into_bytes()),
                "image/png",
            )]);
    }

    fn set_price_cents(&self, cents: u64) {
        let mut price = ProviderPrice::default();
        price.total_amount = Some(cents as f64 / 100.0);
        price.price = format!("${:.2}", cents as f64 / 100.0);
        *self.price.lock().unwrap_or_else(|error| error.into_inner()) = Some(price);
    }

    fn generate_calls(&self) -> usize {
        self.generate_calls.load(Ordering::SeqCst)
    }
}

impl MediaProviderPlugin for ScriptedCreativeProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        self.descriptor.clone()
    }

    fn parameter_schema(&self, model_id: &str) -> Option<ModelParameterSchema> {
        if model_id == CREATIVE_MODEL {
            Some(
                ModelParameterSchema::new(
                    CREATIVE_PROVIDER,
                    CREATIVE_MODEL,
                    "scripted",
                    MediaType::Image,
                )
                .with_parameter(ParameterSpec::new(
                    "seed",
                    ParameterValueType::Integer {
                        minimum: None,
                        maximum: None,
                    },
                )),
            )
        } else {
            None
        }
    }

    fn adapter_identity(&self) -> &str {
        "scripted-creative-1"
    }

    fn generate(
        &self,
        _request: MediaRequest,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaSubmission, ProviderError>> {
        self.generate_calls.fetch_add(1, Ordering::SeqCst);
        let outcome = self
            .generations
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .pop_front()
            .unwrap_or_default();
        Box::pin(async move { Ok(MediaSubmission::Complete(outcome)) })
    }

    fn resume(
        &self,
        _data: ProviderTaskData,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaPoll, ProviderError>> {
        Box::pin(async { Err(ProviderError::unsupported("no resume")) })
    }

    fn cancel(
        &self,
        _data: ProviderTaskData,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaCancel, ProviderError>> {
        Box::pin(async { Ok(MediaCancel::NotCancellable) })
    }

    fn price(
        &self,
        _request: PriceRequest,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<Option<ProviderPrice>, ProviderError>> {
        let price = self
            .price
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        Box::pin(async move { Ok(price) })
    }

    fn balance(
        &self,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<ProviderBalance, ProviderError>> {
        Box::pin(async { Ok(ProviderBalance::new(0.0, "credits", KeyBalance::Unlimited)) })
    }
}

async fn start_app_with_provider(
    temp: &tempfile::TempDir,
    provider: Arc<ScriptedCreativeProvider>,
) -> (App, AppHandle) {
    let data = temp.path().join("data");
    let install = temp.path().join("install");
    std::fs::create_dir_all(&data).expect("data dir");
    std::fs::create_dir_all(&install).expect("install dir");
    let config = AppConfig::new(
        data,
        install,
        app::LogConfig::new(temp.path().join("logs"), "0.1.0").with_stderr(false),
    )
    .with_runtime(tokio::runtime::Handle::current())
    .with_credential_store(Arc::new(common::MemoryCredentials::default()));
    let ports = PlatformPorts::default().with_semantic_media_provider(provider);
    let app = App::start(config, ports).await.expect("start app");
    let handle = app.handle();
    (app, handle)
}

async fn write_image_node(handle: &AppHandle, node_id: &str) {
    let xml = format!(
        "<image-gen id=\"{node_id}\" name=\"{node_id}\"><params provider=\"{CREATIVE_PROVIDER}\" model=\"{CREATIVE_MODEL}\" /><prompt>{node_id} prompt</prompt></image-gen>"
    );
    let path = WorkspacePath::parse(&format!("canvases/main/nodes/{node_id}.xml")).expect("node path");
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            app::ProjectTransaction::new(epoch).with_patch(app::ProjectPatch::write(
                path,
                xml.into_bytes(),
                None,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("write image node");
}

#[tokio::test]
async fn matrix_shoot_dispatches_unique_batches_and_settles_actual_cost() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedCreativeProvider::new());
    provider.set_price_cents(150);
    provider.push_image();
    provider.push_image();
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let directory = temp.path().join("matrix-shoot");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(app::NewSemanticProject::new(directory, "Matrix Shoot"))
        .await
        .expect("create semantic project");

    let target_path = WorkspacePath::parse("canvases/main/nodes/shot_01.xml").expect("target path");
    let target_xml = r#"<image-gen id="shot_01" name="Matrix Target"><params provider="studio" model="image-preview" /><prompt>Rainy neon alley</prompt></image-gen>"#;
    let epoch = handle.project_epoch().expect("epoch");
    let tx = app::ProjectTransaction::new(epoch).with_patch(app::ProjectPatch::write(
        target_path,
        target_xml.as_bytes().to_vec(),
        None,
    ));
    handle
        .commit_project_edit(tx, types::CancellationToken::new())
        .await
        .expect("create target node");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");

    let expensive_spec = MatrixShootSpec {
        target_node: "shot_01".into(),
        base_prompt: "Rainy neon alley".into(),
        default_cost_cents: 1_500,
        axes: vec![MatrixAxis::Seed {
            label: "Seed".into(),
            seeds: vec![101, 202],
        }],
    };
    let blocked = handle
        .dispatch_matrix_shoot(&expensive_spec, true)
        .await
        .expect_err("over per-run soft cap should be blocked");
    assert_eq!(blocked.code().as_str(), "creative.budget_exceeded");

    let affordable_spec = MatrixShootSpec {
        default_cost_cents: 150,
        ..expensive_spec
    };
    let dispatched = handle
        .dispatch_matrix_shoot(&affordable_spec, true)
        .await
        .expect("affordable matrix shoot");
    assert_eq!(dispatched.created_nodes.len(), 2);
    assert!(dispatched.created_nodes[0].starts_with("shot_01_m1_"));
    assert!(dispatched.created_nodes[1].starts_with("shot_01_m2_"));
    assert_eq!(dispatched.total_estimated_cost_cents, 300);
    assert!(dispatched.generation_error.is_none());
    assert!(dispatched.receipt.can_undo());
    assert_eq!(provider.generate_calls(), 2);

    let p1 =
        WorkspacePath::parse(&format!("canvases/main/nodes/{}.xml", dispatched.created_nodes[0])).expect("path1");
    let p2 =
        WorkspacePath::parse(&format!("canvases/main/nodes/{}.xml", dispatched.created_nodes[1])).expect("path2");
    assert!(handle.read_project_file(&p1).await.is_ok());
    assert!(handle.read_project_file(&p2).await.is_ok());
    let matrix_xml = String::from_utf8(
        handle
            .read_project_file(&p1)
            .await
            .expect("matrix node bytes"),
    )
    .expect("matrix node utf8");
    let parsed = project_model::parse_generation_node(&matrix_xml, "rev-1");
    assert!(
        parsed.diagnostics().is_empty(),
        "{:?}",
        parsed.diagnostics()
    );
    assert!(matrix_xml.contains("seed=\"101\""));
    assert!(matrix_xml.contains("provider=\"studio\""));
    assert!(matrix_xml.contains("model=\"image-preview\""));
    assert_eq!(matrix_xml.matches("seed=").count(), 1);
    for node_id in &dispatched.created_nodes {
        let takes = handle
            .semantic_candidate_takes(node_key(node_id))
            .expect("candidate task")
            .result()
            .await
            .expect("candidate takes");
        assert!(!takes.is_empty());
    }
    assert_eq!(
        handle
            .load_budget_ledger()
            .expect("ledger")
            .total_spend_cents(),
        300
    );

    handle.undo_project().await.expect("undo").expect("receipt");
    assert!(handle.read_project_file(&p1).await.is_err());
    assert!(handle.read_project_file(&p2).await.is_err());
    assert_eq!(
        handle
            .load_budget_ledger()
            .expect("ledger after undo")
            .total_spend_cents(),
        300
    );

    provider.push_image();
    provider.push_image();
    let repeated = handle
        .dispatch_matrix_shoot(&affordable_spec, true)
        .await
        .expect("repeated matrix shoot");
    assert_eq!(repeated.created_nodes.len(), 2);
    for repeated_id in &repeated.created_nodes {
        assert!(!dispatched.created_nodes.contains(repeated_id));
    }
    assert!(handle.read_project_file(&p1).await.is_err());
    assert!(
        handle
            .read_project_file(
                &WorkspacePath::parse(&format!("canvases/main/nodes/{}.xml", repeated.created_nodes[0]))
                    .expect("repeated path")
            )
            .await
            .is_ok()
    );
    assert_eq!(
        handle
            .load_budget_ledger()
            .expect("ledger after repeat")
            .total_spend_cents(),
        600
    );

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn matrix_shoot_selected_cells_create_only_selected_variants() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedCreativeProvider::new());
    provider.set_price_cents(150);
    provider.push_image();
    provider.push_image();
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let directory = temp.path().join("matrix-selected");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(app::NewSemanticProject::new(directory, "Matrix Selected"))
        .await
        .expect("create semantic project");

    let target_path = WorkspacePath::parse("canvases/main/nodes/shot_01.xml").expect("target path");
    let target_xml = r#"<image-gen id="shot_01" name="Matrix Target"><params provider="studio" model="image-preview" /><prompt>Rainy neon alley</prompt></image-gen>"#;
    let epoch = handle.project_epoch().expect("epoch");
    let tx = app::ProjectTransaction::new(epoch).with_patch(app::ProjectPatch::write(
        target_path,
        target_xml.as_bytes().to_vec(),
        None,
    ));
    handle
        .commit_project_edit(tx, types::CancellationToken::new())
        .await
        .expect("create target node");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");

    let spec = MatrixShootSpec {
        target_node: "shot_01".into(),
        base_prompt: "Rainy neon alley".into(),
        default_cost_cents: 150,
        axes: vec![MatrixAxis::Seed {
            label: "Seed".into(),
            seeds: vec![101, 202, 303],
        }],
    };
    let selected = handle
        .dispatch_matrix_shoot_selected(&spec, &[0, 2], true)
        .await
        .expect("selected matrix shoot");
    assert_eq!(selected.created_nodes.len(), 2);
    assert!(selected.created_nodes[0].starts_with("shot_01_m1_"));
    assert!(selected.created_nodes[1].starts_with("shot_01_m3_"));
    assert_eq!(selected.total_estimated_cost_cents, 300);
    assert_eq!(provider.generate_calls(), 2);
    assert!(selected.receipt.can_undo());

    handle.undo_project().await.expect("undo").expect("receipt");
    provider.push_image();
    provider.push_image();
    provider.push_image();
    let all = handle
        .dispatch_matrix_shoot_selected(&spec, &[], true)
        .await
        .expect("all matrix shoot");
    assert_eq!(all.created_nodes.len(), 3);
    assert!(all.created_nodes[0].starts_with("shot_01_m1_"));
    assert!(all.created_nodes[1].starts_with("shot_01_m2_"));
    assert!(all.created_nodes[2].starts_with("shot_01_m3_"));
    assert_eq!(all.total_estimated_cost_cents, 450);
    assert_eq!(provider.generate_calls(), 5);

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn matrix_shoot_creates_variants_without_charging_when_generation_is_unavailable() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = temp.path().join("matrix-no-provider");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(app::NewSemanticProject::new(
            directory,
            "Matrix Without Provider",
        ))
        .await
        .expect("create semantic project");
    let target_path = WorkspacePath::parse("canvases/main/nodes/shot_01.xml").expect("target path");
    let target_xml = r#"<image-gen id="shot_01" name="Matrix Target"><params provider="studio" model="image-preview" /><prompt>Rainy neon alley</prompt></image-gen>"#;
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            app::ProjectTransaction::new(epoch).with_patch(app::ProjectPatch::write(
                target_path,
                target_xml.as_bytes().to_vec(),
                None,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("create target node");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");

    let spec = MatrixShootSpec {
        target_node: "shot_01".into(),
        base_prompt: "Rainy neon alley".into(),
        default_cost_cents: 150,
        axes: vec![MatrixAxis::Seed {
            label: "Seed".into(),
            seeds: vec![101, 202],
        }],
    };
    let dispatched = handle
        .dispatch_matrix_shoot(&spec, true)
        .await
        .expect("variants are created even without a provider");
    assert_eq!(dispatched.created_nodes.len(), 2);
    assert!(dispatched.generation_error.is_some());
    assert_eq!(dispatched.total_estimated_cost_cents, 0);
    assert_eq!(
        handle
            .load_budget_ledger()
            .expect("ledger")
            .total_spend_cents(),
        0
    );
    handle.undo_project().await.expect("undo").expect("receipt");
    assert_eq!(
        handle
            .load_budget_ledger()
            .expect("ledger after undo")
            .total_spend_cents(),
        0
    );

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn concurrent_creative_state_writes_keep_every_update() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = temp.path().join("concurrent-state");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(app::NewSemanticProject::new(directory, "Concurrent State"))
        .await
        .expect("create semantic project");

    let writes = (0..6).map(|index| {
        let handle = handle.clone();
        async move {
            handle
                .record_budget_spend(SpendEntry {
                    node_id: node_key(&format!("shot_{index}")).to_string(),
                    take_id: format!("take-{index}"),
                    category: SpendCategory::Image,
                    cost_cents: 10,
                    adopted: false,
                })
                .await?;
            handle
                .save_adopted_digest(
                    node_key(&format!("shot_{index}")),
                    AdoptedDigestRecord {
                        prompt_digest: Some(format!("prompt-{index}")),
                        params_digest: None,
                        upstream_revisions: BTreeMap::new(),
                        media_digests: BTreeMap::new(),
                        consumed_references: Vec::new(),
                    },
                )
                .await?;
            let mut saved = recipe();
            saved.id = format!("recipe_{index}");
            saved.name = format!("Recipe {index}");
            handle.save_subgraph_recipe(saved).await?;
            Ok::<(), app::AppError>(())
        }
    });
    futures::future::try_join_all(writes)
        .await
        .expect("concurrent creative state writes");

    let local = handle.local_project_state().expect("local state");
    assert_eq!(local.budget_ledger().total_spend_cents(), 60);
    assert_eq!(local.adopted_digests().len(), 6);
    assert_eq!(local.subgraph_recipes().len(), 6);

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn budget_reservation_survives_a_concurrent_canvas_viewport_write() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = temp.path().join("reservation-race");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(app::NewSemanticProject::new(directory, "Reservation Race"))
        .await
        .expect("create semantic project");

    let reservation = serde_json::json!([{
        "batch_id": "batch-race",
        "node_id": "shot_01",
        "take_id": "batch-race:shot_01",
        "category": "Image",
        "cost_cents": 240,
    }]);
    let reserved = reservation.clone();
    let reserve = {
        let handle = handle.clone();
        async move {
            handle
                .update_local_project_state(move |local| {
                    local.set_creative_studio_value("budget_reservations", Some(reserved));
                    Ok(())
                })
                .await
        }
    };
    let viewport = handle.set_semantic_canvas_viewport(
        WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path"),
        Viewport::new(12.0, 24.0, 1.5).expect("viewport"),
    );
    futures::future::try_join(reserve, viewport)
        .await
        .expect("concurrent local state writes");

    let local = handle.local_project_state().expect("local state");
    assert_eq!(
        local.creative_studio_value("budget_reservations"),
        Some(&reservation)
    );
    assert_eq!(
        local
            .viewport("canvases/main/canvas.json")
            .map(|viewport| viewport.zoom()),
        Some(1.5)
    );

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn cascade_rerun_reserves_real_quotes_and_serializes_concurrent_runs() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScriptedCreativeProvider::new());
    provider.set_price_cents(200);
    provider.push_image();
    let (mut app, handle) = start_app_with_provider(&temp, Arc::clone(&provider)).await;
    let directory = temp.path().join("cascade-budget");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(app::NewSemanticProject::new(directory, "Cascade Budget"))
        .await
        .expect("create semantic project");
    write_image_node(&handle, "shot_a").await;
    write_image_node(&handle, "shot_b").await;

    let policy = ProjectBudgetLedger::new(BudgetPolicy {
        per_run_soft_cap_cents: Some(300),
        project_soft_cap_cents: Some(300),
        warn_threshold_percent: 80,
    });
    handle
        .update_local_project_state(move |local| {
            local.set_budget_ledger(&policy);
            Ok(())
        })
        .await
        .expect("save budget policy");

    let both = handle
        .rerun_stale_unlocked_nodes(
            vec![node_key("shot_a"), node_key("shot_b")],
            true,
        )
        .await
        .expect_err("two quoted nodes exceed the per-run cap");
    assert_eq!(both.code().as_str(), "creative.budget_exceeded");
    assert_eq!(provider.generate_calls(), 0);

    let left = tokio::spawn({
        let handle = handle.clone();
        async move {
            handle
                .rerun_stale_unlocked_nodes(vec![node_key("shot_a")], true)
                .await
        }
    });
    let right = tokio::spawn({
        let handle = handle.clone();
        async move {
            handle
                .rerun_stale_unlocked_nodes(vec![node_key("shot_b")], true)
                .await
        }
    });
    let left = left.await.expect("left join");
    let right = right.await.expect("right join");
    assert!(left.is_ok() ^ right.is_ok());
    let success = left.or(right).expect("one concurrent rerun succeeds");
    assert_eq!(success.estimated_cost_cents, 200);
    assert_eq!(success.launched_nodes.len(), 1);
    assert_eq!(provider.generate_calls(), 1);
    assert_eq!(
        handle
            .load_budget_ledger()
            .expect("ledger")
            .total_spend_cents(),
        200
    );

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn audio_first_writes_placeholder_wavs_and_exports_srt_safely() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = temp.path().join("audio-first");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(app::NewSemanticProject::new(
            directory.clone(),
            "Audio First",
        ))
        .await
        .expect("create semantic project");

    let lines = vec![DialogueLine {
        index: 0,
        shot_heading: "Shot 1".into(),
        speaker_id: "char_lin".into(),
        text: "Tonight we cross the bridge.".into(),
        byte_range: 0..26,
    }];
    let measured = BTreeMap::from([(0usize, 1800u64)]);
    let tracks = handle
        .write_scratch_audio_placeholders(&lines, &measured)
        .await
        .expect("placeholder wav tracks");
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].duration_ms, 1800);
    assert!(tracks[0].is_placeholder);
    assert!(tracks[0].relative_path.contains("audio-placeholders"));
    assert!(tracks[0].relative_path.contains("placeholder_line_001"));
    let wav_path = directory.join(&tracks[0].relative_path);
    let wav_bytes = std::fs::read(&wav_path).expect("wav file");
    assert_eq!(&wav_bytes[0..4], b"RIFF");
    assert_eq!(&wav_bytes[8..12], b"WAVE");

    let second = handle
        .write_scratch_audio_placeholders(&lines, &measured)
        .await
        .expect("independent placeholder batch");
    assert_ne!(tracks[0].relative_path, second[0].relative_path);
    assert!(directory.join(&second[0].relative_path).is_file());

    let out_dir = tempfile::tempdir().expect("srt out");
    let srt_path = out_dir.path().join("dialogue.srt");
    let written = handle
        .export_dialogue_srt_to_path(&lines, &srt_path)
        .await
        .expect("srt export");
    assert!(written > 0);
    let srt_text = std::fs::read_to_string(&srt_path).expect("srt content");
    assert!(srt_text.contains("Tonight we cross the bridge."));

    let rel_err = handle
        .export_dialogue_srt_to_path(&lines, std::path::Path::new("dialogue.srt"))
        .await
        .expect_err("relative srt path rejected");
    assert_eq!(rel_err.code().as_str(), "app.invalid_path");

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn bind_entity_voice_persists_voice_element_and_supports_undo() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = temp.path().join("voice-bind");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(app::NewSemanticProject::new(
            directory.clone(),
            "Voice Bind",
        ))
        .await
        .expect("create semantic project");

    let entity_path = WorkspacePath::parse("entities/char_lin.xml").expect("entity path");
    let entity_xml = r#"<entity id="char_lin" kind="character" name="Lin"><summary>Lead</summary><variant id="default" name="Lin"><desc /></variant></entity>"#;
    let epoch = handle.project_epoch().expect("epoch");
    let tx = app::ProjectTransaction::new(epoch).with_patch(app::ProjectPatch::write(
        entity_path.clone(),
        entity_xml.as_bytes().to_vec(),
        None,
    ));
    handle
        .commit_project_edit(tx, types::CancellationToken::new())
        .await
        .expect("create entity");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");

    let voice = VoiceBinding {
        provider: "elevenlabs".into(),
        voice_id: "voice_lin_01".into(),
        reference_audio: Some("assets/lin_ref.wav".into()),
        speech_rate: 1.05,
        pitch_semitones: 0.0,
        emotion_default: Some("calm".into()),
    };
    let receipt = handle
        .bind_entity_voice(&SymbolId::parse("char_lin").expect("id"), voice)
        .await
        .expect("bind voice");
    assert!(receipt.can_undo());

    let updated = String::from_utf8(
        handle
            .read_project_file(&entity_path)
            .await
            .expect("read updated entity"),
    )
    .expect("utf8");
    assert!(updated.contains("<voice"));
    assert!(updated.contains("voice_lin_01"));

    handle.undo_project().await.expect("undo").expect("receipt");
    let reverted = String::from_utf8(
        handle
            .read_project_file(&entity_path)
            .await
            .expect("read reverted entity"),
    )
    .expect("utf8");
    assert!(!reverted.contains("<voice"));

    app.shutdown().await.expect("shutdown");
}
