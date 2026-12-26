use crate::common;

use app::{
    AppHandle, CreativeDefaults, FileRevision, NewSemanticProject, SemanticGenerationModel,
    SemanticGenerationRecipeEdit, SemanticSnapshot, SymbolId, WorkspacePath,
};

fn path(text: &str) -> WorkspacePath {
    WorkspacePath::parse(text).expect("workspace path")
}

fn node_key(value: &str) -> app::NodeKey {
    app::NodeKey::new(
        app::SymbolScope::Canvas(SymbolId::parse("main").expect("canvas")),
        SymbolId::parse(value).expect("node"),
    )
}

async fn create_project(handle: &AppHandle, temp: &tempfile::TempDir) {
    let directory = temp.path().join("semantic-recipe");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(
            NewSemanticProject::new(directory, "Recipe API")
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
}

async fn write(handle: &AppHandle, text: &str, contents: &str) {
    handle
        .write_project_file(&path(text), contents, None)
        .await
        .expect("write project file");
}

async fn refresh(handle: &AppHandle) -> std::sync::Arc<SemanticSnapshot> {
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    handle.semantic_snapshot().expect("semantic snapshot")
}

async fn read(handle: &AppHandle, text: &str) -> String {
    let bytes = handle
        .read_project_file(&path(text))
        .await
        .expect("read project file");
    String::from_utf8(bytes).expect("utf-8 project file")
}

fn revision(handle: &AppHandle, text: &str) -> FileRevision {
    handle
        .semantic_source_revision(&path(text))
        .expect("source revision")
        .expect("revision present")
}

const RECIPE: &str = "<image-gen id=\"shot\" name=\"Shot\">\n  <params provider=\"studio\" model=\"image-preview\" size=\"1024x1024\" />\n  <prompt>paint a doorway</prompt>\n</image-gen>\n";

#[tokio::test]
async fn quotes_and_entities_in_values_are_escaped_and_reparse() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    write(&handle, "canvases/main/nodes/shot.xml", RECIPE).await;
    refresh(&handle).await;
    let shot = node_key("shot");

    let receipt = handle
        .update_semantic_generation_recipe(
            shot,
            SemanticGenerationRecipeEdit::new()
                .with_parameter("note", "say \"hi\" & <bye>")
                .with_prompt("a < b & c"),
            revision(&handle, "canvases/main/nodes/shot.xml"),
        )
        .await
        .expect("recipe updated");
    let text = read(&handle, "canvases/main/nodes/shot.xml").await;
    assert!(text.contains("note=\"say &quot;hi&quot; &amp; &lt;bye&gt;\""));
    assert!(text.contains("<prompt>a &lt; b &amp; c</prompt>"));
    assert!(receipt.diagnostics().is_empty());
    assert_eq!(
        receipt.revision(),
        &FileRevision::from_bytes(text.as_bytes())
    );
}

#[tokio::test]
async fn a_self_closing_prompt_expands_when_a_body_is_written() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    write(
        &handle,
        "canvases/main/nodes/line.xml",
        "<image-gen id=\"line\" name=\"Line\">\n  <params provider=\"studio\" model=\"image-preview\" />\n  <prompt />\n</image-gen>\n",
    )
    .await;
    refresh(&handle).await;
    let line = node_key("line");

    handle
        .update_semantic_generation_recipe(
            line,
            SemanticGenerationRecipeEdit::new().with_prompt("hello"),
            revision(&handle, "canvases/main/nodes/line.xml"),
        )
        .await
        .expect("recipe updated");
    let text = read(&handle, "canvases/main/nodes/line.xml").await;
    assert!(text.contains("<prompt>hello</prompt>"));
    assert!(!text.contains("<prompt />"));
}

#[tokio::test]
async fn a_quoted_greater_than_in_params_survives_an_unrelated_edit() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    write(
        &handle,
        "canvases/main/nodes/shot.xml",
        "<image-gen id=\"shot\" name=\"Shot\">\n  <params provider=\"studio\" model=\"image-preview\" note=\"a > b\" />\n  <prompt>old</prompt>\n</image-gen>\n",
    )
    .await;
    refresh(&handle).await;
    let shot = node_key("shot");

    handle
        .update_semantic_generation_recipe(
            shot,
            SemanticGenerationRecipeEdit::new().with_prompt("new"),
            revision(&handle, "canvases/main/nodes/shot.xml"),
        )
        .await
        .expect("recipe updated");
    let text = read(&handle, "canvases/main/nodes/shot.xml").await;
    assert!(text.contains("note=\"a > b\""));
    assert!(text.contains("<prompt>new</prompt>"));
}

#[tokio::test]
async fn an_inherited_model_pair_stays_unwritten() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    write(
        &handle,
        "canvases/main/nodes/line.xml",
        "<image-gen id=\"line\" name=\"Line\">\n  <params />\n  <prompt>old</prompt>\n</image-gen>\n",
    )
    .await;
    refresh(&handle).await;
    let line = node_key("line");

    handle
        .update_semantic_generation_recipe(
            line,
            SemanticGenerationRecipeEdit::new()
                .with_model(SemanticGenerationModel::Inherit)
                .with_prompt("new"),
            revision(&handle, "canvases/main/nodes/line.xml"),
        )
        .await
        .expect("recipe updated");
    let text = read(&handle, "canvases/main/nodes/line.xml").await;
    assert!(text.contains("<params />"));
    assert!(!text.contains("provider="));
    assert!(!text.contains("model="));
    assert!(text.contains("<prompt>new</prompt>"));
}

#[tokio::test]
async fn clearing_an_explicit_model_pair_removes_both_attributes() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    write(&handle, "canvases/main/nodes/shot.xml", RECIPE).await;
    refresh(&handle).await;
    let shot = node_key("shot");

    handle
        .update_semantic_generation_recipe(
            shot,
            SemanticGenerationRecipeEdit::new().with_model(SemanticGenerationModel::Inherit),
            revision(&handle, "canvases/main/nodes/shot.xml"),
        )
        .await
        .expect("recipe updated");
    let text = read(&handle, "canvases/main/nodes/shot.xml").await;
    assert!(!text.contains("provider="));
    assert!(!text.contains("model="));
    assert!(text.contains("size=\"1024x1024\""));
}

#[tokio::test]
async fn unknown_parameters_are_preserved_across_individual_edits() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    write(
        &handle,
        "canvases/main/nodes/shot.xml",
        "<image-gen id=\"shot\" name=\"Shot\">\n  <params provider=\"studio\" model=\"image-preview\" custom=\"keep me\" size=\"1024x1024\" />\n  <prompt>old</prompt>\n</image-gen>\n",
    )
    .await;
    refresh(&handle).await;
    let shot = node_key("shot");

    handle
        .update_semantic_generation_recipe(
            shot,
            SemanticGenerationRecipeEdit::new()
                .with_parameter("quality", "high")
                .without_parameter("size"),
            revision(&handle, "canvases/main/nodes/shot.xml"),
        )
        .await
        .expect("recipe updated");
    let text = read(&handle, "canvases/main/nodes/shot.xml").await;
    assert!(text.contains("custom=\"keep me\""));
    assert!(text.contains("quality=\"high\""));
    assert!(!text.contains("size="));
    assert!(text.contains("provider=\"studio\""));
    assert!(text.contains("model=\"image-preview\""));
}

#[tokio::test]
async fn a_stale_revision_is_refused_without_writing() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    write(&handle, "canvases/main/nodes/shot.xml", RECIPE).await;
    refresh(&handle).await;
    let shot = node_key("shot");

    let error = handle
        .update_semantic_generation_recipe(
            shot,
            SemanticGenerationRecipeEdit::new().with_prompt("new"),
            FileRevision::from_bytes(b"stale"),
        )
        .await
        .expect_err("stale revision refused");
    assert_eq!(error.code().as_str(), "project_model.revision_conflict");
    assert_eq!(read(&handle, "canvases/main/nodes/shot.xml").await, RECIPE);
}

#[tokio::test]
async fn one_undo_step_restores_the_exact_original_bytes() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    write(&handle, "canvases/main/nodes/shot.xml", RECIPE).await;
    refresh(&handle).await;
    let shot = node_key("shot");

    handle
        .update_semantic_generation_recipe(
            shot,
            SemanticGenerationRecipeEdit::new()
                .with_model(SemanticGenerationModel::explicit("studio", "image-next"))
                .with_parameter("quality", "high")
                .with_prompt("paint @{hero}")
                .with_parameter("note", "say \"hi\" & <bye>"),
            revision(&handle, "canvases/main/nodes/shot.xml"),
        )
        .await
        .expect("recipe updated");
    let edited = read(&handle, "canvases/main/nodes/shot.xml").await;
    assert_ne!(edited, RECIPE);

    handle
        .undo_project()
        .await
        .expect("undo")
        .expect("undo step");
    assert_eq!(read(&handle, "canvases/main/nodes/shot.xml").await, RECIPE);
}

#[tokio::test]
async fn edits_leave_bytes_outside_the_changed_ranges_identical() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    let original = "\u{feff}<image-gen id=\"shot\" name=\"镜头\">\r\n  <params provider=\"studio\" model=\"image-preview\" note=\"旧 &amp; 值\" />\r\n  <prompt>旧文本 &amp; 更多</prompt>\r\n</image-gen>\r\n";
    write(&handle, "canvases/main/nodes/shot.xml", original).await;
    refresh(&handle).await;
    let shot = node_key("shot");

    let receipt = handle
        .update_semantic_generation_recipe(
            shot,
            SemanticGenerationRecipeEdit::new()
                .with_parameter("note", "新 \"值\" & <x>")
                .with_prompt("新文本 & <更多> 中文"),
            revision(&handle, "canvases/main/nodes/shot.xml"),
        )
        .await
        .expect("recipe updated");
    let updated = read(&handle, "canvases/main/nodes/shot.xml").await;
    let expected = original
        .replace(
            "note=\"旧 &amp; 值\"",
            "note=\"新 &quot;值&quot; &amp; &lt;x&gt;\"",
        )
        .replace("旧文本 &amp; 更多", "新文本 &amp; &lt;更多&gt; 中文");
    assert_eq!(updated, expected);
    assert!(updated.starts_with('\u{feff}'));
    assert_eq!(
        receipt.revision(),
        &FileRevision::from_bytes(updated.as_bytes())
    );
    assert!(receipt.diagnostics().is_empty());
}

#[tokio::test]
async fn an_explicit_model_on_an_empty_params_element_inserts_the_pair() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    let original =
        "<image-gen id=\"line\" name=\"Line\">\n  <params />\n  <prompt>old</prompt>\n</image-gen>\n";
    write(&handle, "canvases/main/nodes/line.xml", original).await;
    refresh(&handle).await;
    let line = node_key("line");

    handle
        .update_semantic_generation_recipe(
            line,
            SemanticGenerationRecipeEdit::new()
                .with_model(SemanticGenerationModel::explicit("studio", "image-preview")),
            revision(&handle, "canvases/main/nodes/line.xml"),
        )
        .await
        .expect("recipe updated");
    assert_eq!(
        read(&handle, "canvases/main/nodes/line.xml").await,
        original.replace(
            "<params />",
            "<params provider=\"studio\" model=\"image-preview\" />"
        )
    );
}

#[tokio::test]
async fn a_prompt_that_breaks_xml_is_refused_without_writing() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    write(&handle, "canvases/main/nodes/shot.xml", RECIPE).await;
    refresh(&handle).await;
    let shot = node_key("shot");

    let error = handle
        .update_semantic_generation_recipe(
            shot,
            SemanticGenerationRecipeEdit::new().with_prompt("bad \u{0} prompt"),
            revision(&handle, "canvases/main/nodes/shot.xml"),
        )
        .await
        .expect_err("invalid prompt refused");
    assert_eq!(error.code().as_str(), "project_model.invalid_schema");
    assert_eq!(read(&handle, "canvases/main/nodes/shot.xml").await, RECIPE);
}

#[tokio::test]
async fn clearing_a_prompt_in_a_self_closing_element_keeps_it_self_closing() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    let original = "<image-gen id=\"line\" name=\"Line\">\n  <params provider=\"studio\" model=\"image-preview\" />\n  <prompt />\n</image-gen>\n";
    write(&handle, "canvases/main/nodes/line.xml", original).await;
    refresh(&handle).await;
    let line = node_key("line");

    handle
        .update_semantic_generation_recipe(
            line,
            SemanticGenerationRecipeEdit::new().with_prompt(""),
            revision(&handle, "canvases/main/nodes/line.xml"),
        )
        .await
        .expect("recipe unchanged");
    assert_eq!(read(&handle, "canvases/main/nodes/line.xml").await, original);
}

#[tokio::test]
async fn the_language_choice_stays_with_its_model_and_legacy_prompts_stay_unmarked() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    let file = "canvases/main/nodes/clip.xml";
    write(
        &handle,
        file,
        "<video-gen id=\"clip\" name=\"Clip\">\n  <params provider=\"studio\" model=\"night-shift\" />\n  <prompt>雨夜。</prompt>\n</video-gen>\n",
    )
    .await;
    for (edit, expected) in [
        (
            SemanticGenerationRecipeEdit::new().with_prompt("雨停了。"),
            "<prompt>雨停了。</prompt>",
        ),
        (
            SemanticGenerationRecipeEdit::new().with_kept_language("studio", "night-shift"),
            "<prompt keep-language-for=\"studio/night-shift\">雨停了。</prompt>",
        ),
        (
            SemanticGenerationRecipeEdit::new()
                .with_model(SemanticGenerationModel::explicit("studio", "day-shift"))
                .with_prompt(""),
            "<prompt keep-language-for=\"studio/night-shift\"></prompt>",
        ),
        (
            SemanticGenerationRecipeEdit::new()
                .with_prompt("Rain & wind.")
                .with_checked_prompt(),
            "<prompt checks=\"1\" keep-language-for=\"studio/night-shift\">Rain &amp; wind.</prompt>",
        ),
        (
            SemanticGenerationRecipeEdit::new().without_kept_language(),
            "<prompt checks=\"1\">Rain &amp; wind.</prompt>",
        ),
    ] {
        refresh(&handle).await;
        handle
            .update_semantic_generation_recipe(node_key("clip"), edit, revision(&handle, file))
            .await
            .expect("recipe updated");
        let text = read(&handle, file).await;
        assert!(text.contains(expected), "{text}");
    }
}

#[tokio::test]
async fn a_self_closing_prompt_keeps_its_attributes_when_a_body_is_written() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    let file = "canvases/main/nodes/clip.xml";
    write(
        &handle,
        file,
        "<video-gen id=\"clip\" name=\"Clip\">\n  <params provider=\"studio\" model=\"night-shift\" />\n  <prompt checks=\"1\" />\n</video-gen>\n",
    )
    .await;
    refresh(&handle).await;
    handle
        .update_semantic_generation_recipe(
            node_key("clip"),
            SemanticGenerationRecipeEdit::new().with_prompt("Rain."),
            revision(&handle, file),
        )
        .await
        .expect("recipe updated");
    assert!(
        read(&handle, file)
            .await
            .contains("<prompt checks=\"1\">Rain.</prompt>")
    );
}
