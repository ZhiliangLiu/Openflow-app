use crate::common;

fn write_skill(
    root: &std::path::Path,
    folder: &str,
    name: &str,
    description: &str,
    extra_front_matter: &str,
) {
    let directory = root.join(folder);
    std::fs::create_dir_all(&directory).expect("skill directory");
    let content = format!(
        "---\nname: {name}\ndescription: {description}\n{extra_front_matter}---\n\n# Skill\n",
    );
    std::fs::write(directory.join("SKILL.md"), content).expect("skill file");
}

#[tokio::test]
async fn builtin_protocol_skills_are_read_only_and_creative_skills_follow_precedence() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, project) = common::create_project(&handle, &temp, "skills").await;
    let user = temp.path().join("user");
    let data = temp.path().join("data");

    write_skill(
        &project.join(".agents/skills"),
        "workflow",
        "workflow",
        "Project workflow override.",
        "",
    );
    write_skill(
        &project.join(".agents/skills"),
        "entity",
        "protocol/entity",
        "Project protocol override.",
        "",
    );
    write_skill(
        &user.join("skills"),
        "workflow",
        "workflow",
        "User workflow override.",
        "",
    );
    write_skill(
        &user.join("skills"),
        "user-only",
        "user-only",
        "User global skill.",
        "disable-model-invocation: true\n",
    );
    write_skill(
        &data.join("skills"),
        "data-only",
        "data-only",
        "Legacy data skill.",
        "",
    );
    write_skill(
        &data.join("skills"),
        "shared",
        "shared",
        "Data shared skill.",
        "",
    );
    write_skill(
        &user.join("skills"),
        "shared",
        "shared",
        "User shared skill.",
        "",
    );

    let skills = handle.list_skills().await.expect("skills");
    assert!(skills.iter().any(|skill| skill.name == "protocol/entity"
        && skill.description.contains("Openflow V3 entity XML schema")));
    assert_eq!(
        skills
            .iter()
            .filter(|skill| skill.name == "protocol/entity")
            .count(),
        1
    );
    assert!(skills.iter().any(|skill| skill.name == "protocol/gen-node"));
    assert!(
        skills
            .iter()
            .any(|skill| skill.name == "workflow"
                && skill.description == "Project workflow override.")
    );
    assert!(
        skills
            .iter()
            .filter(|skill| skill.name == "workflow")
            .count()
            == 1
    );
    assert!(skills.iter().any(|skill| skill.name == "user-only"
        && skill.disable_model_invocation
        && skill.location.starts_with("skills/user-only/")));
    assert!(
        skills
            .iter()
            .any(|skill| skill.name == "data-only" && skill.description == "Legacy data skill.")
    );
    assert!(
        skills
            .iter()
            .any(|skill| skill.name == "shared" && skill.description == "User shared skill.")
    );
    assert!(skills.iter().filter(|skill| skill.name == "shared").count() == 1);

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn template_authoring_builtin_skill_is_listed_with_its_guide() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    common::create_project(&handle, &temp, "skills").await;

    let skills = handle.list_skills().await.expect("skills");
    let skill = skills
        .iter()
        .find(|skill| skill.name == "template-authoring")
        .expect("template authoring skill");
    assert_eq!(skill.display_name, "Create template");
    assert!(!skill.disable_model_invocation);
    assert_eq!(
        skill.location,
        "builtin://skills/template-authoring/SKILL.md"
    );
    assert!(
        skill
            .description
            .contains("project template saved under .agents/templates")
    );

    app.shutdown().await.expect("shutdown");
}
