mod common;

use app::{
    MentionCandidateRef, MentionQuery, MentionScope, MentionSource, TemplateKind, TemplateScope,
};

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
            id: "character/profile".to_owned()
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
