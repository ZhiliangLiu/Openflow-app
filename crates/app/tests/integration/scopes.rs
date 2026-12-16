use crate::common;

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use app::{
    AdoptSemanticTake, App, AppError, AppHandle, CanvasDocumentV2, CanvasNode, CanvasNodeData,
    CascadeMode, ClipboardAccess, EntityMediaPlacement, EntityMediaTarget, GeneratedMedia,
    GenerationKind, MediaSource, MediaType, NodeId, PlatformPorts, Point, PortFuture,
    ProjectLocation, ProviderBalance, ProviderDescriptor, ProviderModel, ProviderModelType,
    ReferenceView, RunDisposition, SemanticCanvasCreation, SemanticCanvasEdit,
    SemanticCanvasMount, SemanticCanvasPaste, SemanticEntityRequest, SemanticGenerationModel,
    SemanticGenerationNodeRequest, SemanticGenerationNodeReceipt, SemanticNodeTarget,
    SemanticScratchMove, SymbolId, SymbolScope, Target, TrashQuery, ViewPatch, WorkspacePath,
};
use futures::future::BoxFuture;
use providers::{
    KeyBalance, MediaCancel, MediaPoll, MediaProviderPlugin, MediaRequest, MediaSubmission,
    ModelParameterSchema, PluginContext, PriceRequest, ProviderError, ProviderPrice,
    ProviderTaskData,
};
use types::CancellationToken;

const PROVIDER: &str = "studio";
const MODEL: &str = "image-preview";

const MINIMAL_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
    0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
    0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8,
    0xCF, 0xC0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D, 0xB0, 0x00, 0x00, 0x00,
    0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

#[derive(Default)]
struct TestClipboard {
    text: Mutex<Option<String>>,
}

impl TestClipboard {
    fn current(&self) -> Option<String> {
        self.text
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }
}

impl ClipboardAccess for TestClipboard {
    fn read_text(&self) -> PortFuture<'_, Result<Option<String>, AppError>> {
        Box::pin(async move { Ok(self.current()) })
    }

    fn write_text(&self, text: String) -> PortFuture<'_, Result<(), AppError>> {
        Box::pin(async move {
            *self.text.lock().unwrap_or_else(|error| error.into_inner()) = Some(text);
            Ok(())
        })
    }
}

struct ScopedMediaProvider {
    descriptor: ProviderDescriptor,
    generations: Mutex<VecDeque<Vec<GeneratedMedia>>>,
    requests: Mutex<Vec<MediaRequest>>,
    generate_calls: AtomicUsize,
}

impl ScopedMediaProvider {
    fn new() -> Self {
        let mut descriptor = ProviderDescriptor::new(PROVIDER, "Scoped media", "1");
        descriptor.models.push(ProviderModel::new(
            MODEL,
            "Image preview",
            ProviderModelType::Image,
        ));
        Self {
            descriptor,
            generations: Mutex::new(VecDeque::new()),
            requests: Mutex::new(Vec::new()),
            generate_calls: AtomicUsize::new(0),
        }
    }

    fn push_image(&self, bytes: &[u8]) {
        self.generations
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push_back(vec![GeneratedMedia::new(
                0,
                MediaType::Image,
                MediaSource::Bytes(bytes.to_vec()),
                "image/png",
            )]);
    }

    fn generate_calls(&self) -> usize {
        self.generate_calls.load(Ordering::SeqCst)
    }

    fn prompts(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .iter()
            .map(|request| request.prompt().to_owned())
            .collect()
    }
}

impl MediaProviderPlugin for ScopedMediaProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        self.descriptor.clone()
    }

    fn parameter_schema(&self, model_id: &str) -> Option<ModelParameterSchema> {
        (model_id == MODEL).then(|| {
            ModelParameterSchema::new(PROVIDER, MODEL, "scoped", MediaType::Image)
        })
    }

    fn adapter_identity(&self) -> &str {
        "scoped-media-1"
    }

    fn generate(
        &self,
        request: MediaRequest,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaSubmission, ProviderError>> {
        self.generate_calls.fetch_add(1, Ordering::SeqCst);
        self.requests
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(request);
        let generations = self
            .generations
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .pop_front()
            .unwrap_or_default();
        Box::pin(async move { Ok(MediaSubmission::Complete(generations)) })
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
        let mut price = ProviderPrice::default();
        price.total_amount = Some(0.0);
        price.price = "free".to_owned();
        Box::pin(async move { Ok(Some(price)) })
    }

    fn balance(
        &self,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<ProviderBalance, ProviderError>> {
        Box::pin(async { Ok(ProviderBalance::new(0.0, "credits", KeyBalance::Unlimited)) })
    }
}

fn path(text: &str) -> WorkspacePath {
    WorkspacePath::parse(text).expect("workspace path")
}

fn symbol(text: &str) -> SymbolId {
    SymbolId::parse(text).expect("symbol id")
}

fn point(x: f64, y: f64) -> Point {
    Point::new(x, y).expect("point")
}

fn canvas_path(id: &str) -> WorkspacePath {
    path(&format!("canvases/{id}/canvas.json"))
}

fn node_path(canvas: &str, node: &SymbolId) -> WorkspacePath {
    path(&format!("canvases/{canvas}/nodes/{node}.xml"))
}

fn result_path(canvas: &str, node: &SymbolId) -> PathBuf {
    PathBuf::from(format!("canvases/{canvas}/results/{node}.json"))
}

async fn start_scoped_app(
    temp: &tempfile::TempDir,
    provider: Arc<ScopedMediaProvider>,
    clipboard: Option<Arc<TestClipboard>>,
) -> (App, AppHandle) {
    let mut ports = PlatformPorts::default().with_semantic_media_provider(provider);
    if let Some(clipboard) = clipboard {
        ports = ports.with_clipboard(clipboard);
    }
    common::start_app_with_ports(temp, ports).await
}

async fn create_scoped_project(handle: &AppHandle, temp: &tempfile::TempDir) -> PathBuf {
    let (_, directory) = common::create_semantic_project(handle, temp, "scopes").await;
    directory
}

async fn create_canvas(handle: &AppHandle, id: &str, name: &str) -> WorkspacePath {
    let path = canvas_path(id);
    handle
        .create_semantic_canvas(
            SemanticCanvasCreation::new(path.clone(), id, name),
            CancellationToken::new(),
        )
        .await
        .expect("create canvas");
    path
}

async fn create_mounted_node(
    handle: &AppHandle,
    canvas: &WorkspacePath,
    prompt: &str,
) -> SemanticGenerationNodeReceipt {
    let epoch = handle.project_epoch().expect("project epoch");
    handle
        .create_generation_node(
            SemanticGenerationNodeRequest::new(epoch, "Shared Shot", GenerationKind::Image)
                .with_model(SemanticGenerationModel::explicit(PROVIDER, MODEL))
                .with_prompt(prompt),
            SemanticNodeTarget::canvas(canvas.clone()),
            Some(SemanticCanvasMount::new(canvas.clone(), point(10.0, 20.0))),
            CancellationToken::new(),
        )
        .await
        .expect("create generation node")
}

async fn run_and_adopt(
    handle: &AppHandle,
    node: &app::NodeKey,
) -> app::TransactionReceipt {
    let quote = handle
        .plan_semantic_node(node.clone())
        .expect("plan handle")
        .result()
        .await
        .expect("plan quote");
    let summary = handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle")
        .result()
        .await
        .expect("run summary");
    assert_eq!(summary.outcomes().len(), 1);
    assert_eq!(summary.outcomes()[0].disposition(), RunDisposition::Ready);
    let takes = handle
        .semantic_candidate_takes(node.clone())
        .expect("candidate handle")
        .result()
        .await
        .expect("candidate takes");
    assert_eq!(takes.len(), 1);
    let epoch = handle.project_epoch().expect("project epoch");
    let mut attempts = 0;
    loop {
        let version = handle.semantic_snapshot().expect("snapshot").version();
        let request = AdoptSemanticTake::new(
            epoch.clone(),
            node.clone(),
            takes[0].id().clone(),
            version,
        );
        match handle
            .adopt_semantic_take(request, CancellationToken::new())
            .await
        {
            Ok(receipt) => return receipt,
            Err(error)
                if error.code().as_str() == "project_model.stale_plan" && attempts < 16 =>
            {
                attempts += 1;
                tokio::task::yield_now().await;
            }
            Err(error) => panic!("adopt semantic take failed: {error:?}"),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct FileState {
    bytes: Vec<u8>,
    length: u64,
    modified: Option<SystemTime>,
    readonly: bool,
    mode: u32,
    inode: u64,
    device: u64,
}

#[derive(Debug, PartialEq, Eq)]
struct DirectoryState {
    modified: Option<SystemTime>,
    readonly: bool,
    mode: u32,
    inode: u64,
    device: u64,
}

#[derive(Debug, PartialEq, Eq)]
struct TreeState {
    files: BTreeMap<String, FileState>,
    directories: BTreeMap<String, DirectoryState>,
}

fn snapshot_tree(root: &Path) -> TreeState {
    let mut state = TreeState {
        files: BTreeMap::new(),
        directories: BTreeMap::new(),
    };
    collect_tree(root, root, &mut state);
    state
}

fn collect_tree(root: &Path, directory: &Path, state: &mut TreeState) {
    for entry in fs::read_dir(directory).expect("read tree") {
        let entry = entry.expect("tree entry");
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .expect("relative tree path")
            .to_string_lossy()
            .replace('\\', "/");
        let metadata = entry.metadata().expect("tree metadata");
        #[cfg(unix)]
        let (mode, inode, device) = {
            use std::os::unix::fs::MetadataExt;
            (metadata.mode(), metadata.ino(), metadata.dev())
        };
        #[cfg(not(unix))]
        let (mode, inode, device) = (0, 0, 0);
        if entry.file_type().expect("tree type").is_dir() {
            state.directories.insert(
                relative,
                DirectoryState {
                    modified: metadata.modified().ok(),
                    readonly: metadata.permissions().readonly(),
                    mode,
                    inode,
                    device,
                },
            );
            collect_tree(root, &path, state);
        } else {
            state.files.insert(
                relative,
                FileState {
                    bytes: fs::read(&path).expect("read tree file"),
                    length: metadata.len(),
                    modified: metadata.modified().ok(),
                    readonly: metadata.permissions().readonly(),
                    mode,
                    inode,
                    device,
                },
            );
        }
    }
}

#[tokio::test]
async fn same_name_nodes_stay_scoped_and_a_run_adopts_only_in_its_canvas() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScopedMediaProvider::new());
    provider.push_image(b"scoped-image-bytes");
    let (mut app, handle) = start_scoped_app(&temp, provider.clone(), None).await;
    let directory = create_scoped_project(&handle, &temp).await;
    let canvas_a = create_canvas(&handle, "a", "Canvas A").await;
    let canvas_b = create_canvas(&handle, "b", "Canvas B").await;

    let node_a = create_mounted_node(&handle, &canvas_a, "prompt A").await;
    let node_b = create_mounted_node(&handle, &canvas_b, "prompt B").await;
    assert_eq!(node_a.id(), node_b.id(), "canvases share the same local id");
    assert_eq!(
        node_a.scope(),
        &SymbolScope::Canvas(symbol("a")),
        "node A belongs to canvas a"
    );
    assert_eq!(
        node_b.scope(),
        &SymbolScope::Canvas(symbol("b")),
        "node B belongs to canvas b"
    );
    assert_eq!(node_a.path(), &node_path("a", node_a.id()));
    assert_eq!(node_b.path(), &node_path("b", node_b.id()));

    let snapshot = handle.semantic_snapshot().expect("semantic snapshot");
    let row_a = snapshot
        .core()
        .row_in_scope(node_a.scope(), node_a.id().as_str())
        .expect("row A");
    let row_b = snapshot
        .core()
        .row_in_scope(node_b.scope(), node_b.id().as_str())
        .expect("row B");
    assert_eq!(row_a.file(), node_a.path().as_str());
    assert_eq!(row_b.file(), node_b.path().as_str());

    run_and_adopt(&handle, node_a.key()).await;
    assert_eq!(provider.generate_calls(), 1);
    let prompts = provider.prompts();
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].contains("prompt A"));

    let result_a = directory.join(result_path("a", node_a.id()));
    let result_b = directory.join(result_path("b", node_b.id()));
    assert!(result_a.is_file(), "adoption writes into canvas a");
    assert!(!result_b.exists(), "adoption must not touch canvas b");
    let record: serde_json::Value =
        serde_json::from_slice(&fs::read(&result_a).expect("result record")).expect("result json");
    assert_eq!(record["node"], serde_json::json!(node_a.id().as_str()));

    let takes_a = handle
        .semantic_candidate_takes(node_a.key().clone())
        .expect("candidate handle a")
        .result()
        .await
        .expect("takes a");
    assert_eq!(takes_a.len(), 1);
    assert!(takes_a[0].is_adopted());
    let takes_b = handle
        .semantic_candidate_takes(node_b.key().clone())
        .expect("candidate handle b")
        .result()
        .await
        .expect("takes b");
    assert!(takes_b.is_empty());

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn deleting_a_canvas_node_trashes_scoped_files_and_undo_restores_them() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScopedMediaProvider::new());
    provider.push_image(b"delete-image-bytes");
    let (mut app, handle) = start_scoped_app(&temp, provider, None).await;
    let directory = create_scoped_project(&handle, &temp).await;
    let canvas_a = create_canvas(&handle, "a", "Canvas A").await;
    let canvas_b = create_canvas(&handle, "b", "Canvas B").await;

    let node_a = create_mounted_node(&handle, &canvas_a, "delete A").await;
    let node_b = create_mounted_node(&handle, &canvas_b, "keep B").await;
    assert_eq!(node_a.id(), node_b.id());
    let card_a = node_a
        .canvas()
        .expect("canvas receipt a")
        .node_ids()[0]
        .clone();
    let card_b = node_b
        .canvas()
        .expect("canvas receipt b")
        .node_ids()[0]
        .clone();
    run_and_adopt(&handle, node_a.key()).await;
    let result_a = directory.join(result_path("a", node_a.id()));
    assert!(result_a.is_file());

    let receipt = handle
        .delete_canvas_generation_node(canvas_a.clone(), card_a.clone(), CancellationToken::new())
        .await
        .expect("delete canvas node");
    assert!(receipt.recorded_in_history());

    let view_a = handle
        .open_semantic_canvas(&canvas_a)
        .await
        .expect("view a after delete");
    assert!(view_a.document().node(&card_a).is_none());
    let view_b = handle
        .open_semantic_canvas(&canvas_b)
        .await
        .expect("view b after delete");
    assert!(view_b.document().node(&card_b).is_some());
    assert!(!directory.join(node_a.path().as_str()).exists());
    assert!(!result_a.exists());
    assert!(directory.join(node_b.path().as_str()).is_file());

    let trash = handle
        .project_trash(TrashQuery::new())
        .expect("trash handle")
        .result()
        .await
        .expect("trash page");
    let originals = trash
        .entries()
        .iter()
        .map(|entry| entry.original_path().as_str().to_owned())
        .collect::<Vec<_>>();
    assert!(
        originals
            .iter()
            .any(|path| path == node_a.path().as_str())
    );
    assert!(
        originals
            .iter()
            .any(|path| path == &format!("canvases/a/results/{}.json", node_a.id()))
    );

    handle.undo_project().await.expect("undo handle");
    let view_a = handle
        .open_semantic_canvas(&canvas_a)
        .await
        .expect("view a after undo");
    assert!(view_a.document().node(&card_a).is_some());
    assert!(directory.join(node_a.path().as_str()).is_file());
    assert!(result_a.is_file());
    let view_b = handle
        .open_semantic_canvas(&canvas_b)
        .await
        .expect("view b after undo");
    assert!(view_b.document().node(&card_b).is_some());
    assert!(directory.join(node_b.path().as_str()).is_file());

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn pasting_a_node_card_clones_the_node_with_a_new_id_and_refuses_global_refs() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScopedMediaProvider::new());
    let clipboard = Arc::new(TestClipboard::default());
    let (mut app, handle) = start_scoped_app(&temp, provider, Some(clipboard.clone())).await;
    let directory = create_scoped_project(&handle, &temp).await;
    let canvas_a = create_canvas(&handle, "a", "Canvas A").await;
    let node = create_mounted_node(&handle, &canvas_a, "copy prompt").await;
    let card_id = node
        .canvas()
        .expect("canvas receipt")
        .node_ids()[0]
        .clone();

    handle
        .write_project_file(
            &path("entities/hero.xml"),
            "<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Base\"><desc>Base</desc></variant></entity>\n",
            None,
        )
        .await
        .expect("write entity");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    let view = handle
        .open_semantic_canvas(&canvas_a)
        .await
        .expect("open canvas");
    let global_card_id = NodeId::parse("global-ref-card").expect("card id");
    handle
        .apply_semantic_canvas_edit(
            SemanticCanvasEdit::new(canvas_a.clone())
                .expected_revision(view.revision().clone())
                .with_patch(ViewPatch::AddNode {
                    index: 0,
                    node: CanvasNode::new(
                        global_card_id.clone(),
                        CanvasNodeData::Reference(
                            ReferenceView::new("hero".to_owned()).expect("global reference"),
                        ),
                        point(0.0, 0.0),
                    ),
                }),
            CancellationToken::new(),
        )
        .await
        .expect("add global reference card");

    let copied = handle
        .copy_semantic_canvas_nodes(&canvas_a, std::slice::from_ref(&card_id))
        .await
        .expect("copy node card");
    assert_eq!(clipboard.current().as_deref(), Some(copied.token()));
    let view = handle
        .open_semantic_canvas(&canvas_a)
        .await
        .expect("view before paste");
    let pasted = handle
        .paste_semantic_canvas_nodes(
            SemanticCanvasPaste::new(
                canvas_a.clone(),
                view.revision().clone(),
                copied.token(),
                point(400.0, 300.0),
            ),
            CancellationToken::new(),
        )
        .await
        .expect("paste node card");
    assert_eq!(pasted.node_ids().len(), 1);
    let pasted_card_id = pasted.node_ids()[0].clone();
    assert_ne!(pasted_card_id, card_id);
    let view = handle
        .open_semantic_canvas(&canvas_a)
        .await
        .expect("view after paste");
    let pasted_card = view
        .document()
        .node(&pasted_card_id)
        .expect("pasted card");
    let CanvasNodeData::Reference(reference) = pasted_card.data() else {
        panic!("pasted node card is a reference");
    };
    let target = Target::parse(reference.target()).expect("pasted target");
    let cloned_id = target.root().expect("cloned node id");
    assert_ne!(cloned_id, node.id());
    let cloned_path = node_path("a", cloned_id);
    let cloned_xml = fs::read_to_string(directory.join(cloned_path.as_str())).expect("cloned node");
    assert!(cloned_xml.contains(&format!("id=\"{cloned_id}\"")));
    assert!(directory.join(node.path().as_str()).is_file());
    assert!(view.document().node(&card_id).is_some());
    let snapshot = handle.semantic_snapshot().expect("snapshot");
    assert!(
        snapshot
            .core()
            .row_in_scope(&SymbolScope::Canvas(symbol("a")), cloned_id.as_str())
            .is_some()
    );

    let copied_global = handle
        .copy_semantic_canvas_nodes(&canvas_a, std::slice::from_ref(&global_card_id))
        .await
        .expect("copy global reference card");
    let view = handle
        .open_semantic_canvas(&canvas_a)
        .await
        .expect("view before global paste");
    let nodes_before = view.document().nodes().len();
    let error = handle
        .paste_semantic_canvas_nodes(
            SemanticCanvasPaste::new(
                canvas_a.clone(),
                view.revision().clone(),
                copied_global.token(),
                point(600.0, 300.0),
            ),
            CancellationToken::new(),
        )
        .await
        .expect_err("global reference paste must be refused");
    assert_eq!(error.code().as_str(), "project_model.ref.root_missing");
    let view = handle
        .open_semantic_canvas(&canvas_a)
        .await
        .expect("view after refused paste");
    assert_eq!(view.document().nodes().len(), nodes_before);
    assert_eq!(
        fs::read_dir(directory.join("canvases/a/nodes"))
            .expect("nodes directory")
            .count(),
        2
    );

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn canvas_duplication_copies_scoped_files_and_deletion_moves_them_to_trash() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScopedMediaProvider::new());
    provider.push_image(b"duplicate-image-bytes");
    let (mut app, handle) = start_scoped_app(&temp, provider, None).await;
    let directory = create_scoped_project(&handle, &temp).await;
    let canvas_a = create_canvas(&handle, "a", "Canvas A").await;
    let node = create_mounted_node(&handle, &canvas_a, "duplicate prompt").await;
    run_and_adopt(&handle, node.key()).await;
    let result_a = directory.join(result_path("a", node.id()));
    assert!(result_a.is_file());

    let duplicate = handle
        .duplicate_semantic_canvas(&canvas_a, "Canvas Copy", CancellationToken::new())
        .await
        .expect("duplicate canvas");
    let duplicate_path = duplicate.path().clone();
    let duplicate_id = duplicate.document().id().to_owned();
    assert_ne!(duplicate_path, canvas_a);
    assert_ne!(duplicate_id, "a");
    assert_eq!(
        duplicate_path,
        canvas_path(&duplicate_id),
        "duplicate path follows the canvas id"
    );
    let duplicate_node = node_path(&duplicate_id, node.id());
    let duplicate_result = directory.join(result_path(&duplicate_id, node.id()));
    assert!(directory.join(duplicate_node.as_str()).is_file());
    assert!(duplicate_result.is_file());
    assert!(directory.join(node.path().as_str()).is_file());
    assert!(result_a.is_file());

    let receipt = handle
        .delete_semantic_canvas(duplicate_path.clone(), CancellationToken::new())
        .await
        .expect("delete canvas");
    assert!(receipt.recorded_in_history());
    assert!(!directory.join(duplicate_path.as_str()).exists());
    assert!(!directory.join(duplicate_node.as_str()).exists());
    assert!(!duplicate_result.exists());
    assert!(directory.join(canvas_a.as_str()).is_file());
    assert!(directory.join(node.path().as_str()).is_file());
    assert!(result_a.is_file());
    handle
        .open_semantic_canvas(&canvas_a)
        .await
        .expect("original canvas still opens");

    let trash = handle
        .project_trash(TrashQuery::new())
        .expect("trash handle")
        .result()
        .await
        .expect("trash page");
    let originals = trash
        .entries()
        .iter()
        .map(|entry| entry.original_path().as_str().to_owned())
        .collect::<Vec<_>>();
    for expected in [
        duplicate_path.as_str().to_owned(),
        duplicate_node.as_str().to_owned(),
        format!("canvases/{duplicate_id}/results/{}.json", node.id()),
    ] {
        assert!(
            originals.iter().any(|path| path == &expected),
            "missing trash entry for {expected}"
        );
    }

    handle.undo_project().await.expect("undo handle");
    assert!(directory.join(duplicate_path.as_str()).is_file());
    assert!(directory.join(duplicate_node.as_str()).is_file());
    assert!(duplicate_result.is_file());
    let restored = handle
        .open_semantic_canvas(&duplicate_path)
        .await
        .expect("restored duplicate canvas");
    assert_eq!(restored.document().id(), duplicate_id);

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn scratch_generation_saves_into_the_entity_without_touching_the_canvas() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScopedMediaProvider::new());
    provider.push_image(MINIMAL_PNG);
    let (mut app, handle) = start_scoped_app(&temp, provider, None).await;
    let directory = create_scoped_project(&handle, &temp).await;
    let entity = handle
        .create_semantic_entity(
            SemanticEntityRequest::new("林霄", "character"),
            CancellationToken::new(),
        )
        .await
        .expect("create entity");
    let epoch = handle.project_epoch().expect("project epoch");
    let node = handle
        .create_generation_node(
            SemanticGenerationNodeRequest::new(epoch.clone(), "林霄 定妆", GenerationKind::Image)
                .with_model(SemanticGenerationModel::explicit(PROVIDER, MODEL))
                .with_prompt(format!("@{{{}/default#desc}}", entity.id().as_str()))
                .with_source_entity(entity.id().clone(), symbol("default")),
            SemanticNodeTarget::scratch("inspector"),
            None,
            CancellationToken::new(),
        )
        .await
        .expect("create scratch node");
    assert!(!node.transaction().recorded_in_history());

    let canvas_path = directory.join("canvases/main/canvas.json");
    let canvas_before = fs::read(&canvas_path).expect("canvas before");
    let canvases_before = snapshot_tree(&directory.join("canvases"));
    let roots_before = handle
        .semantic_snapshot()
        .expect("snapshot")
        .core()
        .global_rows()
        .filter(|row| row.category() == app::SymbolCategory::GenerationNode)
        .count();

    let quote = handle
        .plan_semantic_node(node.key().clone())
        .expect("plan handle")
        .result()
        .await
        .expect("plan quote");
    let summary = handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle")
        .result()
        .await
        .expect("run summary");
    assert_eq!(summary.outcomes().len(), 1);
    assert_eq!(summary.outcomes()[0].disposition(), RunDisposition::Ready);
    let takes = handle
        .semantic_candidate_takes(node.key().clone())
        .expect("candidate handle")
        .result()
        .await
        .expect("candidate takes");
    assert_eq!(takes.len(), 1);
    assert!(!takes[0].is_adopted());

    let entity_bytes = handle
        .read_project_file(entity.path())
        .await
        .expect("entity bytes");
    let target = EntityMediaTarget::new(
        entity.id().clone(),
        symbol("default"),
        app::FileRevision::from_bytes(&entity_bytes),
        EntityMediaPlacement::Append,
    );
    let version = handle.semantic_snapshot().expect("snapshot").version();
    let adoption = AdoptSemanticTake::new(
        epoch,
        node.key().clone(),
        takes[0].id().clone(),
        version,
    );
    let receipt = handle
        .adopt_semantic_take_and_save(adoption, target, CancellationToken::new())
        .await
        .expect("save scratch image to entity");
    assert!(receipt.media_path().as_str().starts_with("media/imports/"));
    assert_eq!(
        handle
            .read_project_file(receipt.media_path())
            .await
            .expect("saved media"),
        MINIMAL_PNG
    );
    let updated_entity = String::from_utf8(
        handle
            .read_project_file(entity.path())
            .await
            .expect("updated entity"),
    )
    .expect("utf8");
    assert!(updated_entity.contains(receipt.media_path().as_str()));
    assert_eq!(
        fs::read(&canvas_path).expect("canvas after"),
        canvas_before,
        "scratch generation must not touch the canvas document"
    );
    assert_eq!(
        snapshot_tree(&directory.join("canvases")),
        canvases_before,
        "scratch generation must not add canvas files"
    );
    assert_eq!(
        handle
            .semantic_snapshot()
            .expect("snapshot")
            .core()
            .global_rows()
            .filter(|row| row.category() == app::SymbolCategory::GenerationNode)
            .count(),
        roots_before,
        "scratch generation must not add global generation nodes"
    );

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn continuing_a_scratch_node_on_canvas_moves_it_and_undo_removes_the_card() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(ScopedMediaProvider::new());
    provider.push_image(MINIMAL_PNG);
    let (mut app, handle) = start_scoped_app(&temp, provider, None).await;
    let directory = create_scoped_project(&handle, &temp).await;
    let canvas = canvas_path("main");
    let existing = create_mounted_node(&handle, &canvas, "prompt existing").await;
    let epoch = handle.project_epoch().expect("project epoch");
    let scratch = handle
        .create_generation_node(
            SemanticGenerationNodeRequest::new(epoch.clone(), "Shared Shot", GenerationKind::Image)
                .with_model(SemanticGenerationModel::explicit(PROVIDER, MODEL))
                .with_prompt("prompt scratch"),
            SemanticNodeTarget::scratch("continuing"),
            None,
            CancellationToken::new(),
        )
        .await
        .expect("create scratch node");
    assert_eq!(scratch.id(), existing.id());
    run_and_adopt(&handle, scratch.key()).await;
    let scratch_result = directory.join(format!(
        ".openflow/scratch/continuing/results/{}.json",
        scratch.id()
    ));
    assert!(scratch_result.is_file());

    let moved = handle
        .move_semantic_scratch_node_to_canvas(
            SemanticScratchMove::new(
                epoch.clone(),
                scratch.key().clone(),
                canvas.clone(),
                point(420.0, 260.0),
            ),
            CancellationToken::new(),
        )
        .await
        .expect("move scratch node to canvas");
    assert_eq!(
        moved.scope(),
        &SymbolScope::Canvas(symbol("main")),
        "moved node belongs to the canvas"
    );
    assert_ne!(moved.id(), scratch.id(), "the canvas allocates a fresh local id");
    assert_eq!(
        moved.path(),
        &node_path("main", moved.id()),
        "the node file moves under the canvas"
    );
    assert!(directory.join(moved.path().as_str()).is_file());
    assert!(!directory.join(scratch.path().as_str()).exists());
    assert!(!scratch_result.exists());
    let moved_result = directory.join(result_path("main", moved.id()));
    assert!(moved_result.is_file());
    let record: serde_json::Value =
        serde_json::from_slice(&fs::read(&moved_result).expect("moved result")).expect("json");
    assert_eq!(record["node"], serde_json::json!(moved.id().as_str()));
    let takes = handle
        .semantic_candidate_takes(moved.key().clone())
        .expect("candidate handle")
        .result()
        .await
        .expect("moved candidates");
    assert_eq!(takes.len(), 1);
    assert!(takes[0].is_adopted());

    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("canvas view");
    let card = view
        .document()
        .nodes()
        .iter()
        .find_map(|node| match node.data() {
            CanvasNodeData::Reference(reference) if reference.target() == moved.id().as_str() => {
                Some(node.id().clone())
            }
            _ => None,
        })
        .expect("moved canvas card");
    let position = view
        .document()
        .node(&card)
        .expect("moved card")
        .position();
    assert_eq!((position.x(), position.y()), (420.0, 260.0));

    handle.undo_project().await.expect("undo handle").expect("undo step");
    assert!(!directory.join(moved.path().as_str()).exists());
    assert!(!moved_result.exists());
    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("canvas after undo");
    assert!(view.document().node(&card).is_none());

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn scratch_sessions_are_removed_on_close_and_only_old_ones_on_open() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = common::create_semantic_project(&handle, &temp, "scratch-sweep").await;
    let scratch = directory.join(".openflow/scratch");
    let closing = scratch.join("closing");
    fs::create_dir_all(closing.join("nodes")).expect("closing session");
    fs::write(closing.join("nodes/node.xml"), "<image-gen />").expect("closing node");
    handle.close_project().await.expect("close project");
    assert!(!closing.exists(), "closing the project removes scratch sessions");

    let old = scratch.join("old-session");
    let fresh = scratch.join("fresh-session");
    fs::create_dir_all(old.join("nodes")).expect("old session");
    fs::write(old.join("nodes/node.xml"), "<image-gen />").expect("old node");
    fs::create_dir_all(fresh.join("nodes")).expect("fresh session");
    fs::write(fresh.join("nodes/node.xml"), "<image-gen />").expect("fresh node");
    let now = SystemTime::now();
    set_modified(&old, now - Duration::from_secs(8 * 24 * 60 * 60));
    set_modified(&fresh, now - Duration::from_secs(6 * 24 * 60 * 60));
    handle
        .open_semantic_project(ProjectLocation::new(directory.clone()))
        .await
        .expect("reopen project");
    assert!(!old.exists(), "sessions older than seven days are swept");
    assert!(fresh.exists(), "recent scratch sessions are kept");
    assert!(!scratch.join("closing").exists());

    app.shutdown().await.expect("shutdown");
}

fn set_modified(path: &Path, modified: SystemTime) {
    let file = fs::File::open(path).expect("open for modified time");
    file.set_times(fs::FileTimes::new().set_modified(modified))
        .expect("set modified time");
}

#[tokio::test]
async fn opening_a_schema_two_project_is_refused_without_writing_the_source() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = temp.path().join("schema-two");
    fs::create_dir_all(directory.join("canvases/main")).expect("canvas directory");
    fs::write(
        directory.join("openflow.toml"),
        "schema_version = 2\nid = \"01a25f49-c5c0-7012-8b56-4f90d9b941a2\"\nname = \"Legacy\"\ncreated_at = \"2026-12-10T09:30:00Z\"\ncreated_with = \"0.1.0\"\n\n[creative_defaults]\naspect_ratio = \"16:9\"\nresolution = \"1080p\"\nfps = 24\nlanguage = \"en\"\n",
    )
    .expect("schema 2 manifest");
    let canvas = CanvasDocumentV2::new("main".to_owned(), "Main".to_owned()).expect("canvas");
    fs::write(
        directory.join("canvases/main/canvas.json"),
        canvas.to_bytes().expect("canvas bytes"),
    )
    .expect("canvas file");
    let before = snapshot_tree(&directory);

    let error = handle
        .open_semantic_project(ProjectLocation::new(directory.clone()))
        .await
        .expect_err("schema 2 project must be refused");
    assert_eq!(error.code().as_str(), "project_model.invalid_manifest");
    assert!(
        error
            .causes()
            .iter()
            .any(|cause| cause.as_str() == "manifest.unsupported_version"),
        "causes: {:?}",
        error.causes()
    );
    let after = snapshot_tree(&directory);
    assert_eq!(before, after, "refused open must not write the project tree");

    app.shutdown().await.expect("shutdown");
}
