use crate::common;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use app::{
    App, AppConfig, FileManager, MentionCandidateRef, MentionQuery, MentionScope, MentionSource,
    PlatformPorts, PortFuture, TemplateKind, TemplateScope,
};
use logging::LogConfig;

#[derive(Default)]
struct RecordingFileManager {
    opened: Mutex<Vec<PathBuf>>,
    revealed: Mutex<Vec<PathBuf>>,
}

impl FileManager for RecordingFileManager {
    fn reveal(&self, path: PathBuf) -> PortFuture<'_, Result<(), app::AppError>> {
        self.revealed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(path);
        Box::pin(async { Ok(()) })
    }

    fn open(&self, path: PathBuf) -> PortFuture<'_, Result<(), app::AppError>> {
        self.opened
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(path);
        Box::pin(async { Ok(()) })
    }
}

fn write_template(path: &std::path::Path, name: &str, kind: &str, body: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("template directory");
    }
    let content =
        format!("---\nname: {name}\nkind: {kind}\ndescription: Test template.\n---\n{body}\n");
    std::fs::write(path, content).expect("template file");
}

#[tokio::test]
async fn templates_follow_precedence_read_as_plain_text_and_copy_once() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, project) = common::create_project(&handle, &temp, "templates").await;
    let user = temp.path().join("user");
    write_template(
        &project.join(".agents/templates/custom/note.md"),
        "Custom note",
        "fragment",
        "Project fragment",
    );
    write_template(
        &project.join(".openflow/templates/custom/plain.txt"),
        "Plain text",
        "drafting",
        "Plain body",
    );
    write_template(
        &user.join("templates/lighting/studio-neutral.md"),
        "User studio lighting",
        "fragment",
        "User lighting body",
    );

    let listed = handle.list_templates().await.expect("templates");
    assert!(listed.iter().any(|entry| entry.id() == "custom/note"
        && entry.scope() == TemplateScope::Project
        && entry.kind() == TemplateKind::Fragment));
    assert!(listed.iter().any(|entry| entry.id() == "custom/plain"
        && entry.scope() == TemplateScope::Project
        && entry.kind() == TemplateKind::Drafting));
    assert!(
        listed
            .iter()
            .any(|entry| entry.id() == "lighting/studio-neutral"
                && entry.scope() == TemplateScope::Global)
    );
    assert_eq!(
        listed
            .iter()
            .filter(|entry| entry.id() == "lighting/studio-neutral")
            .count(),
        1
    );

    let global_override = handle
        .read_template("lighting/studio-neutral")
        .await
        .expect("global override");
    assert_eq!(global_override.entry().scope(), TemplateScope::Global);
    assert_eq!(global_override.body(), "User lighting body");

    let builtin = handle
        .read_template("template:character/profile")
        .await
        .expect("builtin");
    assert_eq!(builtin.entry().scope(), TemplateScope::Builtin);
    assert_eq!(builtin.entry().kind(), TemplateKind::Drafting);
    assert!(builtin.body().contains("{年龄}"));

    let copied = handle
        .copy_template_to_global("character/profile")
        .await
        .expect("copy");
    assert_eq!(copied.scope(), TemplateScope::Global);
    let copied_file = user.join("templates/character/profile.md");
    assert!(copied_file.exists());
    let after_copy = handle
        .read_template("character/profile")
        .await
        .expect("global copy");
    assert_eq!(after_copy.entry().scope(), TemplateScope::Global);
    assert_eq!(after_copy.body(), builtin.body());
    assert!(
        handle
            .copy_template_to_global("character/profile")
            .await
            .is_err()
    );

    for invalid in ["../secret", "character/../profile", ""] {
        assert!(handle.read_template(invalid).await.is_err());
    }

    let page = handle
        .mention_candidates(MentionQuery::new(MentionScope::Templates))
        .await
        .expect("mentions");
    let candidate = page
        .items()
        .iter()
        .find(|item| item.label() == "template:character/profile")
        .expect("template mention");
    assert_eq!(
        candidate.reference(),
        &MentionCandidateRef::Template {
            id: "character/profile".to_owned(),
            kind: TemplateKind::Drafting,
            scope: TemplateScope::Global,
        }
    );
    let mention = handle
        .resolve_mention(candidate.reference().clone())
        .await
        .expect("resolve");
    assert_eq!(mention.data_type, "STRING");
    assert_eq!(
        mention.value,
        serde_json::Value::String(after_copy.body().to_owned())
    );
    assert!(matches!(
        mention.source,
        MentionSource::Template {
            ref id,
            ref template_kind
        } if id == "character/profile" && template_kind == "drafting"
    ));

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn open_template_in_editor_copies_builtin_once_and_opens_project_files() {
    let temp = tempfile::tempdir().expect("temp");
    let data = temp.path().join("data");
    let install = temp.path().join("install");
    let logs = temp.path().join("logs");
    let user = temp.path().join("user");
    for directory in [&data, &install, &logs] {
        std::fs::create_dir_all(directory).expect("app directory");
    }
    let manager = Arc::new(RecordingFileManager::default());
    let config = AppConfig::new(
        data,
        install,
        LogConfig::new(logs, "0.1.0").with_stderr(false),
    )
    .with_user_directory(user.clone())
    .with_runtime(tokio::runtime::Handle::current());
    let mut app = App::start(
        config,
        PlatformPorts::default().with_file_manager(manager.clone()),
    )
    .await
    .expect("start app");
    let handle = app.handle();

    let copied = handle
        .open_template_in_editor("character/profile")
        .await
        .expect("open builtin template");
    let target = user.join("templates/character/profile.md");
    assert_eq!(copied.scope(), TemplateScope::Global);
    assert!(target.is_file());
    assert_eq!(
        manager
            .opened
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .last(),
        Some(&target)
    );

    let second = handle
        .open_template_in_editor("character/profile")
        .await
        .expect("reopen builtin template");
    assert_eq!(second.scope(), TemplateScope::Global);
    assert_eq!(
        manager
            .opened
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .len(),
        2
    );
    handle
        .reveal_template("character/profile")
        .await
        .expect("reveal global template");
    assert_eq!(
        manager
            .revealed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .last(),
        Some(&target)
    );

    let (_, project) = common::create_project(&handle, &temp, "templates").await;
    let project_template = project.join(".openflow/templates/project/only.md");
    write_template(
        &project_template,
        "Project only",
        "fragment",
        "Project body",
    );
    let project_entry = handle
        .open_template_in_editor("project/only")
        .await
        .expect("open project template");
    assert_eq!(project_entry.scope(), TemplateScope::Project);
    let expected_project_template = project_template
        .canonicalize()
        .expect("canonical project template");
    assert_eq!(
        manager
            .opened
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .last()
            .and_then(|path| path.canonicalize().ok()),
        Some(expected_project_template.clone())
    );
    handle
        .reveal_template("project/only")
        .await
        .expect("reveal project template");
    assert_eq!(
        manager
            .revealed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .last()
            .and_then(|path| path.canonicalize().ok()),
        Some(expected_project_template)
    );

    let missing = handle
        .open_template_in_editor("missing")
        .await
        .expect_err("missing template");
    assert_eq!(missing.code().as_str(), "app.not_found");
    let traversal = handle
        .open_template_in_editor("../escape")
        .await
        .expect_err("traversal template");
    assert_eq!(traversal.code().as_str(), "app.invalid_path");

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn template_written_in_the_authored_format_parses_as_a_project_template() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, project) = common::create_project(&handle, &temp, "templates").await;
    let path = project.join(".agents/templates/lighting/neon-rain.md");
    std::fs::create_dir_all(path.parent().expect("template directory"))
        .expect("template directory");
    std::fs::write(
        &path,
        "---\nname: Neon rain lighting\nkind: fragment\ndescription: 'Wet neon street lighting preset.'\n---\n潮湿夜街，霓虹{主色／辅色}侧光，地面反光，{雨量}。\n",
    )
    .expect("template file");

    let listed = handle.list_templates().await.expect("templates");
    let entry = listed
        .iter()
        .find(|entry| entry.id() == "lighting/neon-rain")
        .expect("project template");
    assert_eq!(entry.display_name(), "Neon rain lighting");
    assert_eq!(entry.kind(), TemplateKind::Fragment);
    assert_eq!(entry.description(), "Wet neon street lighting preset.");
    assert_eq!(entry.scope(), TemplateScope::Project);
    assert_eq!(entry.location(), ".agents/templates/lighting/neon-rain.md");

    let document = handle
        .read_template("lighting/neon-rain")
        .await
        .expect("read template");
    assert_eq!(
        document.body(),
        "潮湿夜街，霓虹{主色／辅色}侧光，地面反光，{雨量}。"
    );

    let page = handle
        .mention_candidates(MentionQuery::new(MentionScope::Templates))
        .await
        .expect("mentions");
    assert!(
        page.items()
            .iter()
            .any(|item| item.label() == "template:lighting/neon-rain")
    );

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn creative_skill_default_templates_all_exist() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (mut app, handle) = common::start_app(&temp).await;
    let expected = [
        "character/profile",
        "character/variant-state",
        "sheet/character-turnaround",
        "portrait/front-closeup",
        "lighting/studio-neutral",
        "location/scene-design",
        "framing/location-establishing",
        "prop/design",
        "sheet/prop-2x2",
        "style/art-direction",
        "voice/profile",
        "doc/script-scene",
        "doc/storyboard-table",
        "doc/idea-bank",
        "lighting/cinematic-mood",
    ];
    for id in expected {
        let document = handle
            .read_template(id)
            .await
            .unwrap_or_else(|error| panic!("default template {id} missing: {error}"));
        assert_eq!(document.entry().id(), id);
        assert!(!document.body().trim().is_empty());
    }
    let portrait = handle
        .read_template("portrait/front-closeup")
        .await
        .expect("portrait template");
    for forbidden in ["锁骨", "内衣", "肩带"] {
        assert!(
            !portrait.body().contains(forbidden),
            "portrait/front-closeup must not mention {forbidden}"
        );
    }
    app.shutdown().await.expect("shutdown");
}
