use crate::common;

use app::{
    AgentEditError, AgentTurnKey, AppHandle, CreativeDefaults, FileRevision, NewSemanticProject,
    ProjectEpoch, ProjectPatch, ProjectSummary, ProjectTransaction, RenameSubject,
    SemanticRenameRequest, SymbolId, Target, WorkspacePath,
};
use types::CancellationToken;
use types::RunId;

const MANIFEST: &str = "openflow.toml";

async fn create_semantic_project(
    handle: &AppHandle,
    temp: &tempfile::TempDir,
    name: &str,
) -> (ProjectSummary, std::path::PathBuf) {
    let directory = temp.path().join(name);
    std::fs::create_dir_all(&directory).expect("project directory");
    let summary = handle
        .create_semantic_project(
            NewSemanticProject::new(directory.clone(), name)
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
    (summary, directory)
}

fn path(text: &str) -> WorkspacePath {
    WorkspacePath::parse(text).expect("workspace path")
}

fn revision(bytes: &[u8]) -> FileRevision {
    FileRevision::from_bytes(bytes)
}

async fn create_file(
    handle: &AppHandle,
    epoch: &ProjectEpoch,
    text: &str,
    bytes: impl Into<Vec<u8>>,
) {
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch.clone()).with_patch(ProjectPatch::write(
                path(text),
                bytes.into(),
                None,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("create file");
}

async fn agent_replace(
    handle: &AppHandle,
    epoch: &ProjectEpoch,
    turn: &AgentTurnKey,
    text: &str,
    observed: &[u8],
    bytes: impl Into<Vec<u8>>,
) -> Result<(), AgentEditError> {
    handle
        .commit_agent_edit(
            turn.clone(),
            ProjectTransaction::new(epoch.clone()).with_patch(ProjectPatch::agent_replace(
                path(text),
                observed.to_vec(),
                revision(observed),
                None,
                bytes.into(),
            )),
            CancellationToken::new(),
        )
        .await
        .map(|_| ())
}

fn entity(id: &str, name: &str) -> String {
    format!(
        "<entity id=\"{id}\" kind=\"character\" name=\"{name}\"><variant id=\"default\" name=\"Base\"><desc /></variant></entity>"
    )
}

#[tokio::test]
async fn write_edit_and_patch_preserve_source_bytes() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "bytes").await;
    let epoch = handle.project_epoch().expect("epoch");
    let original = b"\xef\xbb\xbf<entity id=\"hero\" kind=\"character\" name=\"Hero\">\r\n  <variant id=\"default\" name=\"Base\"><desc>A &amp; B</desc></variant>\r\n</entity>".to_vec();
    create_file(&handle, &epoch, "entities/hero.xml", original.clone()).await;
    assert_eq!(
        std::fs::read(directory.join("entities/hero.xml")).expect("read"),
        original
    );
    let turn = AgentTurnKey::new(RunId::new(), "byte-preserving");
    agent_replace(
        &handle,
        &epoch,
        &turn,
        "entities/hero.xml",
        &original,
        original.clone(),
    )
    .await
    .expect("noop");
    let unchanged = std::fs::read(directory.join("entities/hero.xml")).expect("read");
    assert_eq!(unchanged, original);
    agent_replace(
        &handle,
        &epoch,
        &turn,
        "entities/hero.xml",
        &original,
        original.clone(),
    )
    .await
    .expect("identical edit");
    assert_eq!(
        std::fs::read(directory.join("entities/hero.xml")).expect("read"),
        original
    );
    handle
        .finish_agent_turn(&epoch, &turn)
        .await
        .expect("finish");
    let creation = handle
        .undo_project()
        .await
        .expect("undo")
        .expect("creation step");
    assert!(
        creation
            .paths()
            .iter()
            .any(|path| path.as_str() == "entities/hero.xml")
    );
    assert!(!handle.undo_project().await.expect("undo").is_some());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn stale_edit_replays_only_nonoverlapping_intervals() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "stale").await;
    let epoch = handle.project_epoch().expect("epoch");
    let base = b"<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Base\"><desc>calm</desc></variant></entity>".to_vec();
    create_file(&handle, &epoch, "entities/hero.xml", base.clone()).await;
    let user_edit = String::from_utf8(base.clone())
        .expect("utf8")
        .replace("name=\"Hero\"", "name=\"Chosen\"");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch.clone()).with_patch(ProjectPatch::write(
                path("entities/hero.xml"),
                user_edit.as_bytes().to_vec(),
                Some(revision(&base)),
            )),
            CancellationToken::new(),
        )
        .await
        .expect("user edit");
    let agent_edit = String::from_utf8(base.clone())
        .expect("utf8")
        .replace("<desc>calm</desc>", "<desc>bold</desc>");
    let turn = AgentTurnKey::new(RunId::new(), "stale");
    agent_replace(
        &handle,
        &epoch,
        &turn,
        "entities/hero.xml",
        &base,
        agent_edit.as_bytes().to_vec(),
    )
    .await
    .expect("disjoint rebase");
    let merged =
        String::from_utf8(std::fs::read(directory.join("entities/hero.xml")).expect("read"))
            .expect("utf8");
    assert!(merged.contains("name=\"Chosen\""));
    assert!(merged.contains("<desc>bold</desc>"));
    let overlapping = String::from_utf8(agent_edit.as_bytes().to_vec())
        .expect("utf8")
        .replace("bold", "loud");
    let error = handle
        .commit_agent_edit(
            turn.clone(),
            ProjectTransaction::new(epoch.clone()).with_patch(ProjectPatch::agent_replace(
                path("entities/hero.xml"),
                base.clone(),
                revision(&base),
                None,
                overlapping.as_bytes().to_vec(),
            )),
            CancellationToken::new(),
        )
        .await
        .expect_err("overlap conflicts");
    match error {
        AgentEditError::Conflict(conflict) => {
            assert_eq!(conflict.path().as_str(), "entities/hero.xml");
            assert!(conflict.latest().is_some());
            assert!(conflict.revision().is_some());
            assert!(!conflict.ranges().is_empty());
            assert!(!conflict.fragment().is_empty());
        }
        AgentEditError::Error(error) => panic!("expected a conflict, got {}", error.code()),
        AgentEditError::Manifest(diagnostics) => {
            panic!("expected a conflict, got {} diagnostics", diagnostics.len())
        }
        _ => panic!("unexpected agent edit error"),
    }
    let collision = handle
        .commit_agent_edit(
            turn.clone(),
            ProjectTransaction::new(epoch.clone()).with_patch(ProjectPatch::agent_create(
                path("entities/hero.xml"),
                b"x".to_vec(),
            )),
            CancellationToken::new(),
        )
        .await
        .expect_err("create collision");
    assert!(matches!(collision, AgentEditError::Conflict(_)));
    let stale_epoch = ProjectEpoch::new(epoch.project().clone(), epoch.session() + 1);
    let stale = handle
        .commit_agent_edit(
            turn,
            ProjectTransaction::new(stale_epoch).with_patch(ProjectPatch::agent_create(
                path("entities/new.xml"),
                b"x".to_vec(),
            )),
            CancellationToken::new(),
        )
        .await
        .expect_err("stale epoch");
    assert!(matches!(stale, AgentEditError::Error(_)));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn file_tools_protect_paths_and_manifest_fields() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "protected").await;
    let epoch = handle.project_epoch().expect("epoch");
    let turn = AgentTurnKey::new(RunId::new(), "protected");
    for protected in [
        ".git/note.txt",
        ".agent/note.txt",
        ".openflow/note.txt",
        "canvases/main/results/note.json",
        ".GIT/note.txt",
        ".OpenFlow/note.txt",
    ] {
        let error = handle
            .commit_agent_edit(
                turn.clone(),
                ProjectTransaction::new(epoch.clone())
                    .with_patch(ProjectPatch::agent_create(path(protected), b"x".to_vec())),
                CancellationToken::new(),
            )
            .await
            .expect_err("protected path");
        match error {
            AgentEditError::Error(error) => {
                assert_eq!(error.code().as_str(), "project_model.protected_path")
            }
            AgentEditError::Conflict(_) | AgentEditError::Manifest(_) => {
                panic!("unexpected error for {protected}")
            }
            _ => panic!("unexpected agent edit error for {protected}"),
        }
    }
    let manifest = std::fs::read(directory.join(MANIFEST)).expect("manifest");
    let manifest_text = String::from_utf8(manifest.clone()).expect("utf8");
    let project_id = handle
        .project_epoch()
        .expect("epoch")
        .project()
        .as_str()
        .to_owned();
    let changed_id = manifest_text.replace(&project_id, RunId::new().as_str());
    let error = handle
        .commit_agent_edit(
            turn.clone(),
            ProjectTransaction::new(epoch.clone()).with_patch(ProjectPatch::agent_replace(
                path(MANIFEST),
                manifest.clone(),
                revision(&manifest),
                None,
                changed_id.into_bytes(),
            )),
            CancellationToken::new(),
        )
        .await
        .expect_err("identity change");
    match error {
        AgentEditError::Manifest(diagnostics) => {
            assert!(diagnostics.iter().any(|diagnostic| {
                diagnostic.field() == Some("id")
                    && diagnostic.code().as_str() == "manifest.read_only_field"
            }));
        }
        AgentEditError::Conflict(_) | AgentEditError::Error(_) => {
            panic!("expected manifest diagnostics")
        }
        _ => panic!("unexpected agent edit error"),
    }
    let with_unknown_key = format!("unknown_agent_key = 1\n{manifest_text}");
    handle
        .commit_agent_edit(
            turn.clone(),
            ProjectTransaction::new(epoch.clone()).with_patch(ProjectPatch::agent_replace(
                path(MANIFEST),
                manifest.clone(),
                revision(&manifest),
                None,
                with_unknown_key.clone().into_bytes(),
            )),
            CancellationToken::new(),
        )
        .await
        .unwrap_or_else(|error| panic!("manifest publish: {error:?}"));
    let snapshot = handle.semantic_snapshot().expect("snapshot");
    assert!(
        snapshot
            .diagnostics(MANIFEST)
            .iter()
            .any(|diagnostic| { diagnostic.code().as_str() == "manifest.unknown_key" })
    );
    let current = std::fs::read(directory.join(MANIFEST)).expect("manifest");
    let fixed = String::from_utf8(current.clone())
        .expect("utf8")
        .replace("unknown_agent_key = 1\n", "");
    handle
        .commit_agent_edit(
            turn.clone(),
            ProjectTransaction::new(epoch.clone()).with_patch(ProjectPatch::agent_replace(
                path(MANIFEST),
                current.clone(),
                revision(&current),
                None,
                fixed.into_bytes(),
            )),
            CancellationToken::new(),
        )
        .await
        .expect("fix manifest");
    let error = handle
        .commit_agent_edit(
            turn,
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::agent_delete(
                path(MANIFEST),
                current.clone(),
                revision(&current),
                None,
            )),
            CancellationToken::new(),
        )
        .await
        .expect_err("manifest deletion is app-owned");
    assert!(matches!(error, AgentEditError::Error(_)));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn undo_groups_published_writes_by_user_turn() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "undo").await;
    let epoch = handle.project_epoch().expect("epoch");
    let first = entity("hero", "Hero");
    let second = entity("villain", "Villain");
    create_file(
        &handle,
        &epoch,
        "entities/hero.xml",
        first.clone().into_bytes(),
    )
    .await;
    create_file(
        &handle,
        &epoch,
        "entities/villain.xml",
        second.clone().into_bytes(),
    )
    .await;
    let turn = AgentTurnKey::new(RunId::new(), "turn");
    let hero_next = first.replace("name=\"Hero\"", "name=\"Hero Two\"");
    agent_replace(
        &handle,
        &epoch,
        &turn,
        "entities/hero.xml",
        first.as_bytes(),
        hero_next.clone().into_bytes(),
    )
    .await
    .expect("hero edit");
    let villain_next = second.replace("name=\"Villain\"", "name=\"Villain Two\"");
    agent_replace(
        &handle,
        &epoch,
        &turn,
        "entities/villain.xml",
        second.as_bytes(),
        villain_next.clone().into_bytes(),
    )
    .await
    .expect("villain edit");
    let villain_before_user = std::fs::read(directory.join("entities/villain.xml")).expect("read");
    let user_edit = villain_next.replace("name=\"Base\"", "name=\"Renamed Base\"");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch.clone()).with_patch(ProjectPatch::write(
                path("entities/villain.xml"),
                user_edit.clone().into_bytes(),
                Some(revision(&villain_before_user)),
            )),
            CancellationToken::new(),
        )
        .await
        .expect("user edit during the agent turn");
    handle
        .finish_agent_turn(&epoch, &turn)
        .await
        .expect("finish");
    let undone = handle
        .undo_project()
        .await
        .expect("undo")
        .expect("agent step");
    assert!(
        undone
            .paths()
            .iter()
            .any(|path| path.as_str() == "entities/hero.xml")
    );
    assert_eq!(
        std::fs::read(directory.join("entities/hero.xml")).expect("read"),
        first.as_bytes()
    );
    let restored =
        String::from_utf8(std::fs::read(directory.join("entities/villain.xml")).expect("read"))
            .expect("utf8");
    assert!(restored.contains("name=\"Villain\""));
    assert!(restored.contains("Renamed Base"));
    handle.redo_project().await.expect("redo").expect("step");
    assert_eq!(
        std::fs::read(directory.join("entities/hero.xml")).expect("read"),
        hero_next.as_bytes()
    );
    let overlap_turn = AgentTurnKey::new(RunId::new(), "overlap");
    let hero_agent = hero_next.replace("name=\"Hero Two\"", "name=\"Agent\"");
    agent_replace(
        &handle,
        &epoch,
        &overlap_turn,
        "entities/hero.xml",
        hero_next.as_bytes(),
        hero_agent.clone().into_bytes(),
    )
    .await
    .expect("agent edit");
    let hero_user = hero_agent.replace("name=\"Agent\"", "name=\"User\"");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch.clone()).with_patch(ProjectPatch::write(
                path("entities/hero.xml"),
                hero_user.clone().into_bytes(),
                Some(revision(hero_agent.as_bytes())),
            )),
            CancellationToken::new(),
        )
        .await
        .expect("user overlap edit");
    handle
        .finish_agent_turn(&epoch, &overlap_turn)
        .await
        .expect("finish");
    let error = handle
        .undo_project()
        .await
        .expect_err("whole undo step is rejected");
    assert_eq!(error.code().as_str(), "project_model.revision_conflict");
    assert!(handle.undo_project().await.is_err());
    assert_eq!(
        std::fs::read(directory.join("entities/hero.xml")).expect("read"),
        hero_user.as_bytes()
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn rename_checks_unopened_canvases_and_concurrent_sources() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "rename").await;
    let epoch = handle.project_epoch().expect("epoch");
    let hero = "<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Base\"><desc /></variant><variant id=\"calm\" name=\"Calm\"><desc /></variant><variant id=\"calmish\" name=\"Calmish\"><desc /></variant></entity>".to_owned();
    create_file(
        &handle,
        &epoch,
        "entities/hero.xml",
        hero.clone().into_bytes(),
    )
    .await;
    let doc = "---\nid: script\nkind: script\nname: Script\n---\n\n@{hero} and @{hero/calm} and @{hero/calmish}\n";
    create_file(&handle, &epoch, "docs/script.md", doc.as_bytes()).await;
    let canvas = "{\n  \"openflowCanvas\": true,\n  \"version\": 2,\n  \"id\": \"extra\",\n  \"name\": \"Extra\",\n  \"nodes\": [\n    {\n      \"id\": \"ref1\",\n      \"type\": \"ref\",\n      \"position\": {\"x\": 10, \"y\": 20},\n      \"data\": {\"target\": \"@{hero/calm}\", \"view\": {\"activeVariant\": \"calm\"}}\n    },\n    {\n      \"id\": \"ref2\",\n      \"type\": \"ref\",\n      \"position\": {\"x\": 40, \"y\": 20},\n      \"data\": {\"target\": \"@{hero/calmish}\", \"view\": {\"activeVariant\": \"calm\"}}\n    }\n  ]\n}\n";
    create_file(&handle, &epoch, "canvases/extra/canvas.json", canvas.as_bytes()).await;
    let target = Target::symbol(SymbolId::parse("hero").expect("id"), Vec::new());
    handle
        .rename_symbol(
            RenameSubject::Reference(target),
            SymbolId::parse("hero2").expect("id"),
            CancellationToken::new(),
        )
        .await
        .expect("root rename");
    assert!(!directory.join("entities/hero.xml").exists());
    assert!(directory.join("entities/hero2.xml").exists());
    let renamed_doc = std::fs::read_to_string(directory.join("docs/script.md")).expect("doc");
    assert!(renamed_doc.contains("@{hero2}"));
    assert!(renamed_doc.contains("@{hero2/calm}"));
    assert!(renamed_doc.contains("@{hero2/calmish}"));
    let renamed_canvas =
        std::fs::read_to_string(directory.join("canvases/extra/canvas.json")).expect("canvas");
    assert!(renamed_canvas.contains("@{hero2/calm}"));
    assert!(renamed_canvas.contains("\"activeVariant\": \"calm\""));
    let member = Target::symbol(
        SymbolId::parse("hero2").expect("id"),
        vec![SymbolId::parse("calm").expect("member")],
    );
    handle
        .rename_symbol(
            RenameSubject::Reference(member),
            SymbolId::parse("serene").expect("id"),
            CancellationToken::new(),
        )
        .await
        .expect("member rename");
    let member_doc = std::fs::read_to_string(directory.join("docs/script.md")).expect("doc");
    assert!(member_doc.contains("@{hero2/serene}"));
    assert!(member_doc.contains("@{hero2/calmish}"));
    let member_canvas =
        std::fs::read_to_string(directory.join("canvases/extra/canvas.json")).expect("canvas");
    assert!(member_canvas.contains("@{hero2/serene}"));
    assert!(member_canvas.contains("@{hero2/calmish}"));
    assert!(member_canvas.contains("\"activeVariant\": \"serene\""));
    assert!(member_canvas.contains("\"activeVariant\": \"calm\""));
    assert_eq!(
        member_canvas.matches("\"activeVariant\": \"calm\"").count(),
        1
    );
    create_file(
        &handle,
        &epoch,
        "entities/rival.xml",
        entity("rival", "Rival").into_bytes(),
    )
    .await;
    let duplicate = handle
        .rename_symbol(
            RenameSubject::Reference(Target::symbol(
                SymbolId::parse("hero2").expect("id"),
                Vec::new(),
            )),
            SymbolId::parse("rival").expect("id"),
            CancellationToken::new(),
        )
        .await
        .expect_err("namespace conflict");
    assert_eq!(duplicate.code().as_str(), "project_model.duplicate_id");
    std::fs::write(directory.join("docs/script.md"), "external change").expect("write");
    let stale = handle
        .rename_symbol(
            RenameSubject::Reference(Target::symbol(
                SymbolId::parse("hero2").expect("id"),
                Vec::new(),
            )),
            SymbolId::parse("hero3").expect("id"),
            CancellationToken::new(),
        )
        .await
        .expect_err("stale coverage");
    assert!(
        matches!(
            stale.code().as_str(),
            "project_model.stale_plan" | "project_model.invalid_markdown"
        ),
        "unexpected code {}",
        stale.code()
    );
    assert!(directory.join("entities/hero2.xml").exists());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn hand_root_id_change_repairs_references_from_recorded_evidence() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "repair").await;
    let epoch = handle.project_epoch().expect("epoch");
    let lantern = entity("lantern", "Lantern");
    create_file(
        &handle,
        &epoch,
        "entities/lantern.xml",
        lantern.clone().into_bytes(),
    )
    .await;
    let doc = "---\nid: script\nkind: script\nname: Script\n---\n\n@{lantern}\n";
    create_file(&handle, &epoch, "docs/script.md", doc.as_bytes()).await;
    let turn = AgentTurnKey::new(RunId::new(), "repair");
    let renamed = lantern.replace("id=\"lantern\"", "id=\"lantern2\"");
    agent_replace(
        &handle,
        &epoch,
        &turn,
        "entities/lantern.xml",
        lantern.as_bytes(),
        renamed.clone().into_bytes(),
    )
    .await
    .expect("hand id change");
    let revision = revision(renamed.as_bytes());
    let (receipt, snapshot) = handle
        .rename_for_agent(
            epoch.clone(),
            turn.clone(),
            SemanticRenameRequest::repair_last(path("entities/lantern.xml"), revision.clone()),
            CancellationToken::new(),
        )
        .await
        .expect("repair");
    assert!(!receipt.paths().is_empty());
    assert!(directory.join("entities/lantern2.xml").exists());
    let repaired = std::fs::read_to_string(directory.join("docs/script.md")).expect("doc");
    assert!(repaired.contains("@{lantern2}"));
    assert!(
        snapshot
            .diagnostics("docs/script.md")
            .iter()
            .all(|diagnostic| !diagnostic.has_error())
    );
    create_file(
        &handle,
        &epoch,
        "entities/lantern.xml",
        lantern.clone().into_bytes(),
    )
    .await;
    let error = handle
        .rename_for_agent(
            epoch.clone(),
            turn.clone(),
            SemanticRenameRequest::repair_last(path("entities/lantern2.xml"), revision),
            CancellationToken::new(),
        )
        .await
        .expect_err("ambiguous evidence");
    assert!(matches!(error, AgentEditError::Error(_)));
    let unchanged = std::fs::read_to_string(directory.join("docs/script.md")).expect("doc");
    assert!(unchanged.contains("@{lantern2}"));
    handle
        .finish_agent_turn(&epoch, &turn)
        .await
        .expect("finish");
    app.shutdown().await.expect("shutdown");
}
