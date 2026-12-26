use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use app::{
    AppHandle, ModelSelection, NodeKey, PromptReadbackMismatch, PromptReadbackRequest,
    PromptReadbackView, SymbolId, WorkspacePath,
};
use media::contracts::{FakeMediaFactsBackend, MediaFacts, MediaFactsBackend, MediaType};
use media::playback::PixelSize;
use serde_json::{Value, json};
use types::CancellationToken;

use crate::common;
use crate::prompt_help::{
    FakeProviderServer, FakeVideoProvider, ScriptedResponse, adopt_clip, configure_test_provider,
    node_key, prepare_project, request_text, request_tool_names, run_refine_turn, set_age,
    sse_text_response, storyboard_document, write_video_node,
};

const PROMPT: &str = "@{linxiao#image} turns to the door. <d>[Chinese] 末班车走了。</d>";

struct Project {
    app: app::App,
    handle: AppHandle,
    facts: Arc<FakeMediaFactsBackend>,
    reader: ModelSelection,
    directory: PathBuf,
    node: NodeKey,
}

async fn start_project(temp: &tempfile::TempDir, server: &FakeProviderServer) -> Project {
    let facts = Arc::new(FakeMediaFactsBackend::new());
    let ports = app::PlatformPorts::default()
        .with_semantic_media_facts(Arc::clone(&facts) as Arc<dyn MediaFactsBackend>)
        .with_semantic_media_provider(Arc::new(FakeVideoProvider {
            model: "video-test",
        }));
    let (app, handle) = common::start_app_with_ports(temp, ports).await;
    let reader = configure_test_provider(&handle, &server.base_url).await;
    let (directory, _) = prepare_project(&handle, temp).await;
    facts.set_facts(
        std::fs::canonicalize(&directory)
            .expect("project directory")
            .join("media/imports/young.png"),
        MediaFacts::new()
            .with_media_type(MediaType::Image)
            .with_size_bytes(11)
            .with_dimensions(PixelSize(64, 64)),
    );
    write_video_node(&handle, "clip", "fake", "video-test").await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    Project {
        app,
        handle,
        facts,
        reader,
        directory,
        node: node_key(&SymbolId::parse("clip").expect("node id")),
    }
}

impl Project {
    fn request(&self, prompt: &str) -> PromptReadbackRequest {
        PromptReadbackRequest::new(self.node.clone(), prompt, "zh-CN")
    }

    async fn view(&self, prompt: &str) -> PromptReadbackView {
        self.handle
            .prompt_readback_view(
                self.request(prompt),
                Some(self.reader.clone()),
                CancellationToken::new(),
            )
            .await
            .expect("readback view")
    }

    async fn read(&self, prompt: &str) -> Result<PromptReadbackView, app::AppError> {
        self.handle
            .read_back_prompt(
                self.request(prompt),
                self.reader.clone(),
                CancellationToken::new(),
            )
            .await
    }

    async fn write(&self, path: &str, text: &str) {
        let path = WorkspacePath::parse(path).expect("workspace path");
        let expected = self
            .handle
            .project_file_revision(&path)
            .await
            .expect("file revision");
        self.handle
            .write_project_file(&path, text, expected)
            .await
            .expect("write file");
        self.handle
            .refresh_semantic_snapshot()
            .await
            .expect("refresh snapshot");
    }
}

fn reply(line: &str) -> ScriptedResponse {
    sse_text_response(
        &json!({
            "join": null,
            "opening": null,
            "action": "他转向门口",
            "ending": null,
            "contact": null,
            "speaker": "他",
            "dialogue": [{"speaker": "他", "line": line}],
            "onScreenText": []
        })
        .to_string(),
    )
}

#[tokio::test]
async fn reading_back_sends_only_the_compiled_text_and_its_input_list() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![
        sse_text_response("session reply"),
        reply("末班车走了。"),
    ]);
    let mut project = start_project(&temp, &server).await;
    project
        .write("docs/ep01.md", &storyboard_document("ep01"))
        .await;
    run_refine_turn(&project.handle, &project.reader, "clip").await;

    let unread = project.view(PROMPT).await;
    assert!(unread.readback().is_none());
    assert_eq!(server.recorded_requests().len(), 1);

    let view = project.read(PROMPT).await.expect("readback");
    let readback = view.readback().expect("stored readback");
    assert_eq!(readback.action(), Some("他转向门口"));
    assert_eq!(readback.opening(), None);
    assert_eq!(readback.dialogue()[0].text(), "末班车走了。");
    assert!(view.mismatches().is_empty());
    assert_eq!(view.storyboard()[0].opening_state, "她坐着");
    let marker = view.inputs()[0].marker().expect("input marker");
    assert!(view.compiled_text().contains(marker));

    let requests = server.recorded_requests();
    assert_eq!(requests.len(), 2);
    let body: Value = serde_json::from_str(&requests[1]).expect("request json");
    assert_eq!(body["messages"].as_array().map(Vec::len), Some(2));
    assert!(request_tool_names(&requests[1]).is_empty());
    let sent = request_text(&requests[1]);
    assert!(sent.contains("turns to the door."));
    assert!(sent.contains("末班车走了。"));
    assert!(sent.contains("Simplified Chinese"));
    assert!(sent.contains("reference-image"));
    for private in [
        "看懂她在等人",
        "她抬头",
        "storyboard",
        "Refine",
        "session reply",
        "prompt_help_context",
        "young.png",
        "media/imports",
        "@{",
        "test-key",
        temp.path().to_str().expect("temp path"),
    ] {
        assert!(!sent.contains(private), "sent {private}");
    }

    let cached = project.read(PROMPT).await.expect("cached readback");
    assert_eq!(cached, view);
    assert_eq!(server.recorded_requests().len(), 2);
    project.app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn readbacks_expire_with_the_content_they_describe() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![reply("末班车走了。")]);
    let mut project = start_project(&temp, &server).await;
    project.read(PROMPT).await.expect("readback");
    assert!(project.view(PROMPT).await.readback().is_some());

    let edited = PROMPT.replace("door", "window");
    assert!(project.view(&edited).await.readback().is_none());
    assert!(project.view(PROMPT).await.readback().is_some());

    let mut other_model = project.reader.clone();
    other_model.model_id = "other-model".to_owned();
    let mut other_connection = project.reader.clone();
    other_connection.connection_revision = "other-revision".to_owned();
    for reader in [other_model, other_connection] {
        let view = project
            .handle
            .prompt_readback_view(
                project.request(PROMPT),
                Some(reader),
                CancellationToken::new(),
            )
            .await
            .expect("other reader");
        assert!(view.readback().is_none());
    }
    let english = project
        .handle
        .prompt_readback_view(
            PromptReadbackRequest::new(project.node.clone(), PROMPT, "en"),
            Some(project.reader.clone()),
            CancellationToken::new(),
        )
        .await
        .expect("english view");
    assert!(english.readback().is_none());

    write_video_node(&project.handle, "twin", "fake", "video-test").await;
    project
        .handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    let twin = project
        .handle
        .prompt_readback_view(
            PromptReadbackRequest::new(
                node_key(&SymbolId::parse("twin").expect("node id")),
                PROMPT,
                "zh-CN",
            ),
            Some(project.reader.clone()),
            CancellationToken::new(),
        )
        .await
        .expect("other node");
    assert!(twin.readback().is_none());

    let picture = "media/imports/young.png";
    let modified = std::fs::metadata(project.directory.join(picture))
        .and_then(|metadata| metadata.modified())
        .expect("modified time");
    std::fs::write(
        project.directory.join(picture),
        [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 3, 2, 1],
    )
    .expect("replace picture");
    std::fs::File::open(project.directory.join(picture))
        .expect("open picture")
        .set_times(std::fs::FileTimes::new().set_modified(modified))
        .expect("restore modified time");
    assert!(project.view(PROMPT).await.readback().is_none());
    set_age(&project.directory, picture, Duration::from_secs(3_600));
    assert!(project.view(PROMPT).await.readback().is_none());
    assert_eq!(server.recorded_requests().len(), 1);
    project.app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn readbacks_expire_when_an_input_uses_another_frame() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![reply("末班车走了。")]);
    let mut project = start_project(&temp, &server).await;
    write_video_node(&project.handle, "opening", "fake", "video-test").await;
    adopt_clip(
        &project.handle,
        &project.directory,
        &project.facts,
        "opening",
    )
    .await;
    let node = |frame: &str| {
        format!(
            "<video-gen id=\"clip\" name=\"clip\">\n  <params provider=\"fake\" model=\"video-test\" />\n  <inputs><ref role=\"first-frame\" target=\"opening#{frame}\" /></inputs>\n  <prompt>Rain.</prompt>\n</video-gen>\n"
        )
    };
    let path = "canvases/main/nodes/clip.xml";
    project.write(path, &node("last")).await;
    let last = project.read("Rain.").await.expect("readback");
    let frame = last.inputs()[0].frame().expect("selected frame").to_owned();
    project.write(path, &node("first")).await;
    let first = project.view("Rain.").await;
    assert!(first.readback().is_none());
    assert_ne!(first.inputs()[0].frame(), Some(frame.as_str()));
    project.write(path, &node("last")).await;
    assert!(project.view("Rain.").await.readback().is_some());
    project.app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn unusable_and_cancelled_replies_are_not_kept() {
    let temp = tempfile::tempdir().expect("temp");
    let (release, held) = std::sync::mpsc::channel();
    let server = FakeProviderServer::start(vec![
        sse_text_response("He turns to the door."),
        ScriptedResponse::held_sse(Vec::new(), held),
        reply("末班车还没走。"),
    ]);
    let mut project = start_project(&temp, &server).await;
    let invalid = project.read(PROMPT).await.expect_err("unusable reply");
    assert_eq!(invalid.code().as_str(), "app.prompt_readback_invalid");
    assert!(project.view(PROMPT).await.readback().is_none());

    let cancel = CancellationToken::new();
    let reading = project.handle.read_back_prompt(
        project.request(PROMPT),
        project.reader.clone(),
        cancel.clone(),
    );
    let stop = async {
        while server.recorded_requests().len() < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        cancel.cancel();
    };
    let (cancelled, ()) = tokio::join!(reading, stop);
    assert_eq!(
        cancelled.expect_err("cancelled reading").code().as_str(),
        "app.cancelled"
    );
    drop(release);
    assert!(project.view(PROMPT).await.readback().is_none());

    let view = project.read(PROMPT).await.expect("readback");
    assert_eq!(
        view.mismatches(),
        [
            PromptReadbackMismatch::ReadbackTextNotInPrompt("末班车还没走。".to_owned()),
            PromptReadbackMismatch::PromptTextNotInReadback("末班车走了。".to_owned()),
        ]
    );
    project.app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn readbacks_stay_inside_the_project_session_that_asked_for_them() {
    let temp = tempfile::tempdir().expect("temp");
    let (release, held) = std::sync::mpsc::channel();
    let server = FakeProviderServer::start(vec![
        reply("末班车走了。"),
        reply("末班车走了。").held_until(held),
    ]);
    let mut project = start_project(&temp, &server).await;
    project.read(PROMPT).await.expect("readback");
    let pending = PROMPT.replace("door", "window");
    let switch = async {
        while server.recorded_requests().len() < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        project.handle.close_project().await.expect("close project");
        project
            .handle
            .open_project(app::ProjectLocation::new(project.directory.clone()))
            .await
            .expect("reopen project");
        drop(release);
    };
    let (late, ()) = tokio::join!(project.read(&pending), switch);
    assert_eq!(
        late.expect_err("a reading for a closed project").code().as_str(),
        "project_model.stale_plan"
    );
    for prompt in [PROMPT, pending.as_str()] {
        assert!(project.view(prompt).await.readback().is_none());
    }
    project.app.shutdown().await.expect("shutdown");
}
