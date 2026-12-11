use std::sync::Arc;

use agent::{
    AttachmentStore, ImageInput, MentionMedia, ModelResolveRequest, ModelResolver, SessionStore,
    TeamCatalog, Tool, ToolContext, ToolDefinition, ToolError, ToolInvocation, ToolOutput,
    ToolProvider, ToolRequest, ToolScope, WorkspaceId,
};
use providers::{
    CachedFile, CheckpointFile, FileCache, FileCacheKey, MediaCheckpoint, ProviderTaskData,
};
use serde_json::{Map, Value, json};
use tempfile::TempDir;
use types::CancellationToken;
use workspace::{Workspace, WorkspaceRoot};

pub use app::*;

#[path = "../src/adapters/attachment_store.rs"]
mod attachment_store;
#[path = "../src/adapters/file_cache.rs"]
mod file_cache;
#[path = "../src/adapters/legacy_providers.rs"]
mod legacy_providers;
#[path = "../src/adapters/media_checkpoint.rs"]
mod media_checkpoint;
#[path = "../src/adapters/model_resolver.rs"]
mod model_resolver;
#[expect(dead_code, reason = "AgentCoordinator is wired by the app assembly")]
#[path = "../src/adapters/session_store.rs"]
mod session_store;
#[path = "../src/adapters/team_catalog.rs"]
mod team_catalog;
#[expect(dead_code, reason = "host ports are wired by the app assembly")]
#[path = "../src/adapters/temporary_session.rs"]
mod temporary_session;
#[expect(dead_code, reason = "host ports are wired by the app assembly")]
#[path = "../src/adapters/tool_provider.rs"]
mod tool_provider;

mod adapters {
    pub(crate) use crate::attachment_store;
    pub(crate) use crate::session_store;
}

use attachment_store::{WorkspaceAttachmentStore, sha256_hex};
use file_cache::WorkspaceFileCache;
use legacy_providers::{delete_provider, scan_providers};
use media_checkpoint::{CheckpointStore, MAX_LEGACY_BLOB_BYTES, restore_legacy_blob};
use model_resolver::SettingsModelResolver;
use session_store::WorkspaceSessionStore;
use team_catalog::WorkspaceTeamCatalog;
use temporary_session::TemporaryDirectories;
use tool_provider::{RunToolProvider, ToolGrant};

fn setting_value(api_key: &str) -> Value {
    json!({
        "id": "deepseek",
        "apiUrl": "https://api.deepseek.com",
        "protocol": "openai-completions",
        "apiKey": api_key,
        "models": [{
            "id": "deepseek-chat",
            "label": "DeepSeek Chat",
            "contextWindow": 128000,
            "maxOutputTokens": 8192,
            "reasoningEfforts": {"high": "high"}
        }]
    })
}

async fn workspace_root(directory: &TempDir) -> WorkspaceRoot {
    WorkspaceRoot::open(directory.path())
        .await
        .expect("workspace root")
}

fn team_manifest() -> Value {
    json!({
        "name": "storyboardTeam",
        "displayName": "Storyboard",
        "description": "Storyboard team",
        "version": "1.0.0",
        "entry": "director",
        "members": {
            "director": {
                "description": "Directs",
                "instructions": "members/director.md",
                "delegates": ["writer"],
                "skills": ["storyboard"],
                "knowledge": ["continuity.md"]
            },
            "writer": {
                "description": "Writes",
                "instructions": "members/writer.md"
            }
        }
    })
}

#[tokio::test]
async fn model_resolver_selects_validated_settings() {
    let resolver =
        SettingsModelResolver::from_settings(&[setting_value("secret")]).expect("resolver");
    let selection = resolver
        .resolve(
            ModelResolveRequest::new("deepseek", "deepseek-chat")
                .with_thinking_level(ThinkingLevel::High),
            CancellationToken::new(),
        )
        .await
        .expect("selection");
    assert_eq!(selection.provider_id, "deepseek");
    assert_eq!(selection.model_id, "deepseek-chat");
    assert_eq!(selection.protocol, Protocol::OpenAiCompletions);
    assert_eq!(selection.thinking_level, ThinkingLevel::High);
    assert_eq!(selection.context_window, 128000);
    assert_eq!(selection.max_output_tokens, 8192);
    assert_eq!(selection.connection_revision.len(), 64);

    let unsupported = resolver
        .resolve(
            ModelResolveRequest::new("deepseek", "deepseek-chat")
                .with_thinking_level(ThinkingLevel::Low),
            CancellationToken::new(),
        )
        .await
        .expect_err("unsupported thinking level");
    assert_eq!(unsupported.code(), "agent.unsupported_reasoning_effort");

    let missing_model = resolver
        .resolve(
            ModelResolveRequest::new("deepseek", "missing"),
            CancellationToken::new(),
        )
        .await
        .expect_err("missing model");
    assert_eq!(missing_model.code(), "agent.model_unavailable");

    let missing_provider = resolver
        .resolve(
            ModelResolveRequest::new("missing", "deepseek-chat"),
            CancellationToken::new(),
        )
        .await
        .expect_err("missing provider");
    assert_eq!(missing_provider.code(), "agent.model_unavailable");

    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let error = resolver
        .resolve(
            ModelResolveRequest::new("deepseek", "deepseek-chat"),
            cancelled,
        )
        .await
        .expect_err("cancelled");
    assert_eq!(error.code(), "agent.cancelled");

    let duplicate =
        SettingsModelResolver::from_settings(&[setting_value("first"), setting_value("second")])
            .map(|_| ())
            .expect_err("duplicate provider");
    assert_eq!(duplicate.code(), "agent.provider_error");
}

#[tokio::test]
async fn model_resolver_revision_changes_with_connection_settings() {
    let first = SettingsModelResolver::from_settings(&[setting_value("first")]).expect("resolver");
    let second =
        SettingsModelResolver::from_settings(&[setting_value("second")]).expect("resolver");
    let request = ModelResolveRequest::new("deepseek", "deepseek-chat");
    let left = first
        .resolve(request.clone(), CancellationToken::new())
        .await
        .expect("left");
    let right = second
        .resolve(request, CancellationToken::new())
        .await
        .expect("right");
    assert_ne!(left.connection_revision, right.connection_revision);

    let same = SettingsModelResolver::from_settings(&[setting_value("first")]).expect("resolver");
    let repeated = same
        .resolve(
            ModelResolveRequest::new("deepseek", "deepseek-chat"),
            CancellationToken::new(),
        )
        .await
        .expect("repeated");
    assert_eq!(left.connection_revision, repeated.connection_revision);
}

struct FakeTool {
    name: String,
}

impl Tool for FakeTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(self.name.clone(), "test", json!({"type": "object"}))
    }

    fn execute(
        &self,
        _call: ToolInvocation,
        _context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async { Err(ToolError::Denied("not used".to_owned())) })
    }
}

fn fake_tool(name: &str) -> Arc<dyn Tool> {
    Arc::new(FakeTool {
        name: name.to_owned(),
    })
}

#[tokio::test]
async fn tool_provider_enforces_scope_session_and_team_grants() {
    let workspace = WorkspaceId::new();
    let other = WorkspaceId::new();
    let session = SessionFile::new();
    let mut provider = RunToolProvider::new();
    provider
        .register(
            fake_tool("main"),
            ToolGrant::new(vec![ToolScope::Main]).with_workspace(workspace.clone()),
        )
        .expect("main");
    provider
        .register(
            fake_tool("shared"),
            ToolGrant::new(vec![
                ToolScope::Main,
                ToolScope::Child,
                ToolScope::Temporary,
            ])
            .with_workspace(workspace.clone()),
        )
        .expect("shared");
    provider
        .register(
            fake_tool("session"),
            ToolGrant::new(vec![ToolScope::Main])
                .with_workspace(workspace.clone())
                .with_session(session.clone()),
        )
        .expect("session");
    provider
        .register(
            fake_tool("team"),
            ToolGrant::new(vec![ToolScope::Child])
                .with_workspace(workspace.clone())
                .with_team_member("writer"),
        )
        .expect("team");

    let main = provider
        .tools(
            ToolRequest::new(workspace.clone(), RunId::new(), ToolScope::Main),
            CancellationToken::new(),
        )
        .await
        .expect("main tools");
    let names = main
        .iter()
        .map(|tool| tool.definition().name)
        .collect::<Vec<_>>();
    assert_eq!(names, vec!["main", "shared"]);

    let with_session = provider
        .tools(
            ToolRequest::new(workspace.clone(), RunId::new(), ToolScope::Main)
                .with_session(session),
            CancellationToken::new(),
        )
        .await
        .expect("session tools");
    let names = with_session
        .iter()
        .map(|tool| tool.definition().name)
        .collect::<Vec<_>>();
    assert_eq!(names, vec!["main", "shared", "session"]);

    let temporary = provider
        .tools(
            ToolRequest::new(workspace.clone(), RunId::new(), ToolScope::Temporary),
            CancellationToken::new(),
        )
        .await
        .expect("temporary tools");
    assert_eq!(temporary.len(), 1);
    assert_eq!(temporary[0].definition().name, "shared");

    let child = provider
        .tools(
            ToolRequest::new(workspace, RunId::new(), ToolScope::Child).with_team_member("writer"),
            CancellationToken::new(),
        )
        .await
        .expect("team tools");
    let names = child
        .iter()
        .map(|tool| tool.definition().name)
        .collect::<Vec<_>>();
    assert_eq!(names, vec!["shared", "team"]);

    let foreign = provider
        .tools(
            ToolRequest::new(other, RunId::new(), ToolScope::Child).with_team_member("writer"),
            CancellationToken::new(),
        )
        .await
        .expect("foreign workspace");
    assert!(foreign.is_empty());

    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let error = provider
        .tools(
            ToolRequest::new(WorkspaceId::new(), RunId::new(), ToolScope::Main),
            cancelled,
        )
        .await
        .map(|_| ())
        .expect_err("cancelled");
    assert_eq!(error.code(), "agent.cancelled");

    let duplicate = provider
        .register(fake_tool("main"), ToolGrant::new(vec![ToolScope::Main]))
        .expect_err("duplicate");
    assert_eq!(duplicate.code(), "agent.tool_duplicate");
}

#[tokio::test]
async fn session_store_lists_loads_and_rejects_stale_revisions() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = workspace_root(&directory).await;
    let workspace = WorkspaceId::new();
    let store = WorkspaceSessionStore::new(root, workspace.clone());
    let file = SessionFile::new();
    let first = store
        .create(workspace.clone(), file.clone(), b"first".to_vec())
        .await
        .expect("create");

    let duplicate = store
        .create(workspace.clone(), file.clone(), b"again".to_vec())
        .await
        .map(|_| ())
        .expect_err("duplicate");
    assert_eq!(duplicate.code(), "agent.session_write_conflict");

    let listings = store.list(workspace.clone()).await.expect("list");
    assert_eq!(listings.len(), 1);
    assert_eq!(listings[0].file, file);
    assert_eq!(listings[0].bytes, 5);
    assert_eq!(listings[0].revision.as_str(), first.as_str());

    let loaded = store
        .load(workspace.clone(), file.clone())
        .await
        .expect("load");
    assert_eq!(loaded.bytes, b"first");
    assert_eq!(loaded.revision.as_str(), first.as_str());

    let second = store
        .replace(
            workspace.clone(),
            file.clone(),
            first.clone(),
            b"second".to_vec(),
        )
        .await
        .expect("replace");
    assert_ne!(second.as_str(), first.as_str());

    let stale = store
        .replace(workspace.clone(), file.clone(), first, b"third".to_vec())
        .await
        .expect_err("stale revision");
    assert_eq!(stale.code(), "agent.session_write_conflict");

    let missing = store
        .load(workspace, SessionFile::new())
        .await
        .expect_err("missing");
    assert_eq!(missing.code(), "agent.session_not_found");
}

#[tokio::test]
async fn attachment_store_publishes_and_reads_content_addressed_files() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = workspace_root(&directory).await;
    let workspace = WorkspaceId::new();
    let store = WorkspaceAttachmentStore::new(root, workspace.clone());
    let bytes = b"\x89PNG\r\n\x1a\nimage".to_vec();
    let reference = store
        .publish(
            workspace.clone(),
            ImageInput {
                id: "image-1".to_owned(),
                bytes: bytes.clone(),
                mime_type: "image/png".to_owned(),
                max_send_bytes: None,
            },
            CancellationToken::new(),
        )
        .await
        .expect("publish");
    assert_eq!(
        reference.path,
        format!(".openflow/attachments/{}.png", sha256_hex(&bytes))
    );
    assert_eq!(reference.bytes, bytes.len() as u64);

    let read = store
        .read(
            workspace.clone(),
            reference.clone(),
            CancellationToken::new(),
        )
        .await
        .expect("read");
    assert_eq!(read, bytes);

    let repeated = store
        .publish(
            workspace.clone(),
            ImageInput {
                id: "image-2".to_owned(),
                bytes: bytes.clone(),
                mime_type: "image/png".to_owned(),
                max_send_bytes: Some(1),
            },
            CancellationToken::new(),
        )
        .await
        .expect("repeated publish");
    assert_eq!(repeated.path, reference.path);

    let mut wrong_size = reference.clone();
    wrong_size.bytes += 1;
    let error = store
        .read(workspace.clone(), wrong_size, CancellationToken::new())
        .await
        .expect_err("wrong size");
    assert_eq!(error.code(), "agent.attachment_invalid");

    let mut escaped = reference;
    escaped.path = "../outside.png".to_owned();
    let error = store
        .read(workspace, escaped, CancellationToken::new())
        .await
        .expect_err("escaped");
    assert_eq!(error.code(), "agent.attachment_invalid");
}

#[tokio::test]
async fn attachment_store_snapshots_mentions_without_duplicates() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = workspace_root(&directory).await;
    std::fs::create_dir_all(directory.path().join("assets")).expect("assets");
    std::fs::write(directory.path().join("assets/picture.png"), b"png-bytes").expect("picture");
    let workspace = WorkspaceId::new();
    let store = WorkspaceAttachmentStore::new(root, workspace.clone());
    let source = MentionMedia::new("assets/picture.png", "image/png");

    let first = store
        .snapshot_media(workspace.clone(), source.clone(), CancellationToken::new())
        .await
        .expect("snapshot");
    let second = store
        .snapshot_media(workspace.clone(), source, CancellationToken::new())
        .await
        .expect("snapshot again");
    assert_eq!(first.path, second.path);
    assert!(first.path.starts_with(".openflow/attachments/"));

    let missing = store
        .snapshot_media(
            workspace.clone(),
            MentionMedia::new("assets/missing.png", "image/png"),
            CancellationToken::new(),
        )
        .await
        .expect_err("missing");
    assert_eq!(missing.code(), "agent.mention_invalid");

    let oversized = directory.path().join("assets/large.png");
    let file = std::fs::File::create(&oversized).expect("large");
    file.set_len(attachment_store::MAX_MENTION_BYTES + 1)
        .expect("length");
    let error = store
        .snapshot_media(
            workspace,
            MentionMedia::new("assets/large.png", "image/png"),
            CancellationToken::new(),
        )
        .await
        .expect_err("oversized");
    assert_eq!(error.code(), "agent.mention_invalid");
}

#[tokio::test]
async fn team_catalog_loads_members_and_writes_authorized_resources() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = workspace_root(&directory).await;
    let team = directory.path().join("storyboardTeam");
    std::fs::create_dir_all(team.join("members")).expect("members");
    std::fs::create_dir_all(team.join("knowledge")).expect("knowledge");
    std::fs::create_dir_all(team.join("skills/storyboard")).expect("skills");
    std::fs::write(
        team.join("team.json"),
        serde_json::to_vec(&team_manifest()).expect("manifest"),
    )
    .expect("team.json");
    std::fs::write(team.join("members/director.md"), b"Director instructions").expect("director");
    std::fs::write(team.join("members/writer.md"), b"Writer instructions").expect("writer");
    std::fs::write(team.join("knowledge/continuity.md"), b"Continuity notes").expect("notes");
    std::fs::write(team.join("skills/storyboard/SKILL.md"), b"Storyboard skill").expect("skill");

    let workspace = WorkspaceId::new();
    let catalog = WorkspaceTeamCatalog::new(root, workspace.clone());
    let summaries = catalog
        .list(workspace.clone(), CancellationToken::new())
        .await
        .expect("list");
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].name, "storyboardTeam");
    assert!(summaries[0].enabled);

    let definition = catalog
        .load(
            workspace.clone(),
            "storyboardTeam".to_owned(),
            CancellationToken::new(),
        )
        .await
        .expect("load");
    assert_eq!(definition.entry, "director");
    assert_eq!(
        definition
            .members
            .get("director")
            .expect("director")
            .instructions_content,
        "Director instructions"
    );
    assert!(definition.resources.contains_key("knowledge/continuity.md"));
    assert!(
        definition
            .resources
            .contains_key("skills/storyboard/SKILL.md")
    );

    catalog
        .write_resource(
            workspace.clone(),
            "storyboardTeam".to_owned(),
            "knowledge/continuity.md".to_owned(),
            "Updated notes".to_owned(),
            CancellationToken::new(),
        )
        .await
        .expect("write");
    let updated = catalog
        .load(
            workspace.clone(),
            "storyboardTeam".to_owned(),
            CancellationToken::new(),
        )
        .await
        .expect("reload");
    assert_eq!(
        updated.resources.get("knowledge/continuity.md"),
        Some(&vec!["Updated notes".to_owned()])
    );

    let traversal = catalog
        .write_resource(
            workspace.clone(),
            "storyboardTeam".to_owned(),
            "../secret".to_owned(),
            "x".to_owned(),
            CancellationToken::new(),
        )
        .await
        .expect_err("traversal");
    assert_eq!(traversal.code(), "agent.invalid_command");

    let ungranted = catalog
        .write_resource(
            workspace.clone(),
            "storyboardTeam".to_owned(),
            "assets/secret.md".to_owned(),
            "x".to_owned(),
            CancellationToken::new(),
        )
        .await
        .expect_err("ungranted");
    assert_eq!(ungranted.code(), "agent.invalid_command");

    let mismatch = catalog
        .list(WorkspaceId::new(), CancellationToken::new())
        .await
        .expect_err("workspace mismatch");
    assert_eq!(mismatch.code(), "agent.invalid_command");
}

#[tokio::test]
async fn file_cache_hits_expires_and_isolates_connection_revisions() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = workspace_root(&directory).await;
    let first = WorkspaceFileCache::new(root.clone(), "revision-1");
    let key = FileCacheKey::new("deepseek", sha256_hex(b"image"));
    first.put(&key, CachedFile::new("file-1", i64::MAX)).await;
    assert_eq!(
        first.get(&key).await.map(|file| file.file_id),
        Some("file-1".to_owned())
    );

    let same_revision = WorkspaceFileCache::new(root.clone(), "revision-1");
    assert_eq!(
        same_revision.get(&key).await.map(|file| file.file_id),
        Some("file-1".to_owned())
    );

    let other_revision = WorkspaceFileCache::new(root.clone(), "revision-2");
    assert!(other_revision.get(&key).await.is_none());

    let expired = FileCacheKey::new("deepseek", sha256_hex(b"expired"));
    first.put(&expired, CachedFile::new("file-2", 1)).await;
    assert!(first.get(&expired).await.is_none());

    let other_provider = FileCacheKey::new("other", sha256_hex(b"image"));
    assert!(first.get(&other_provider).await.is_none());

    first.remove(&key).await;
    assert!(same_revision.get(&key).await.is_none());
}

#[tokio::test]
async fn temporary_directories_create_and_remove_private_directories() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = workspace_root(&directory).await;
    let directories = TemporaryDirectories::open(&root)
        .await
        .expect("temporary root");
    let first = directories.create("assistant").await.expect("first");
    let second = directories.create("assistant").await.expect("second");
    assert!(first.path().is_dir());
    assert!(second.path().is_dir());
    assert_ne!(first.path(), second.path());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(first.path())
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0);
    }
    let path = first.path().to_path_buf();
    first.remove().await.expect("remove");
    assert!(!path.exists());
}

#[tokio::test]
async fn legacy_provider_manifest_lists_files_and_requires_confirmation_to_delete() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = workspace_root(&directory).await;
    let providers = directory.path().join("providers");
    std::fs::create_dir_all(&providers).expect("providers");
    std::fs::write(providers.join("custom.ts"), b"const secretSource = 1;").expect("custom");
    std::fs::write(providers.join("Bad.ts"), b"invalid").expect("bad");
    std::fs::write(providers.join("notes.txt"), b"ignored").expect("notes");
    let configs: Map<String, Value> = serde_json::from_value(json!({
        "custom": {"apiKey": "secret", "endpoint": "https://example.com"}
    }))
    .expect("configs");

    let entries = scan_providers(&root, &configs).await.expect("scan");
    assert_eq!(entries.len(), 1);
    let entry = &entries[0];
    assert_eq!(entry.file_name, "custom.ts");
    assert_eq!(entry.provider_id, "custom");
    assert_eq!(entry.config_keys, vec!["apiKey", "endpoint"]);
    assert_eq!(entry.size, b"const secretSource = 1;".len() as u64);
    assert_eq!(entry.sha256, sha256_hex(b"const secretSource = 1;"));
    assert!(!format!("{entry:?}").contains("secretSource"));

    let error = delete_provider(&root, entry, "other.ts")
        .await
        .expect_err("confirmation");
    assert_eq!(
        error.code().as_str(),
        "app.legacy_provider_confirmation_required"
    );
    assert!(providers.join("custom.ts").exists());

    delete_provider(&root, entry, "custom.ts")
        .await
        .expect("delete");
    assert!(!providers.join("custom.ts").exists());
    assert!(providers.join("Bad.ts").exists());
}

#[tokio::test]
async fn media_checkpoint_merges_files_and_keeps_remote_identity() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = workspace_root(&directory).await;
    let store = CheckpointStore::new(root.clone());
    let task = TaskId::new();

    let mut first = MediaCheckpoint::prepared("provider", "adapter", "revision");
    first.files = vec![CheckpointFile::new(
        0,
        "assets/result.png",
        4,
        sha256_hex(b"data"),
        "image/png",
        None,
    )];
    first.extra.insert("app".to_owned(), json!(1));
    store.save(&task, &first).await.expect("first");

    let mut second = MediaCheckpoint::prepared("provider", "adapter", "revision");
    second.provider_data = Some(ProviderTaskData::new("remote-1"));
    second.extra.insert("provider".to_owned(), json!(2));
    store.save(&task, &second).await.expect("second");

    let reopened = CheckpointStore::new(root);
    let loaded = reopened
        .load(&task)
        .await
        .expect("load")
        .expect("checkpoint");
    assert_eq!(
        loaded.provider_data.expect("provider data").remote_id,
        Some("remote-1".to_owned())
    );
    assert_eq!(loaded.files.len(), 1);
    assert_eq!(loaded.files[0].path, "assets/result.png");
    assert_eq!(loaded.extra.get("app"), Some(&json!(1)));
    assert_eq!(loaded.extra.get("provider"), Some(&json!(2)));
}

#[tokio::test]
async fn media_checkpoint_retains_remote_identity_when_disk_write_fails() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = workspace_root(&directory).await;
    std::fs::write(
        directory.path().join("media-checkpoints"),
        b"not a directory",
    )
    .expect("blocker");
    let store = CheckpointStore::new(root);
    let task = TaskId::new();
    let mut checkpoint = MediaCheckpoint::prepared("provider", "adapter", "revision");
    checkpoint.provider_data = Some(ProviderTaskData::new("remote-2"));
    assert!(store.save(&task, &checkpoint).await.is_err());

    let loaded = store.load(&task).await.expect("load").expect("checkpoint");
    assert_eq!(
        loaded.provider_data.expect("provider data").remote_id,
        Some("remote-2".to_owned())
    );
}

#[tokio::test]
async fn legacy_blob_restore_verifies_hash_and_size_limit() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = workspace_root(&directory).await;
    let workspace = Workspace::new(root);
    let content = "data:image/png;base64,AA==";
    let hash = sha256_hex(content.as_bytes());
    let name = format!("media{hash}.bin");
    std::fs::write(directory.path().join(&name), content.as_bytes()).expect("blob");
    let path = WorkspacePath::parse(&name).expect("path");
    let restored = restore_legacy_blob(&workspace, &path, &hash, content.len() as u64)
        .await
        .expect("restore");
    assert_eq!(restored, content);

    std::fs::write(directory.path().join(&name), b"data:image/png;base64,BB==").expect("corrupt");
    let corrupt = restore_legacy_blob(
        &workspace,
        &path,
        &hash,
        b"data:image/png;base64,BB==".len() as u64,
    )
    .await
    .expect_err("corrupt");
    assert_eq!(corrupt.code(), "providers.invalid_config");

    let oversized_name = format!("media{}.bin", sha256_hex(b"large"));
    let oversized = directory.path().join(&oversized_name);
    let file = std::fs::File::create(&oversized).expect("oversized");
    file.set_len(MAX_LEGACY_BLOB_BYTES + 1).expect("length");
    let path = WorkspacePath::parse(&oversized_name).expect("path");
    let error = restore_legacy_blob(
        &workspace,
        &path,
        &sha256_hex(b"large"),
        MAX_LEGACY_BLOB_BYTES + 1,
    )
    .await
    .expect_err("oversized");
    assert_eq!(error.code(), "providers.invalid_config");
}
