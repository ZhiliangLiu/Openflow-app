use std::collections::BTreeSet;
use std::sync::{Arc, Weak};

use agent::{
    ExecutionMode, Tool, ToolAccess, ToolContext, ToolDefinition, ToolError, ToolInvocation,
    ToolOutput,
};
use project_model::{
    ImportedSourceChapter, NovelSourceImportPlan, SemanticSnapshot, SourceImportError,
    SourceImportOptions, split_novel_to_source_documents,
};
use serde_json::{Value, json};
use types::CancellationToken;
use workspace::{Workspace, WorkspaceError, WorkspacePath, WriteMode};

use crate::adapters::semantic_tools::{SemanticToolRun, is_private_path, workspace_tool_error};
use crate::perf::block_cpu_work;
use crate::{AppHandle, PortFuture, Shared};

const MAX_NOVEL_BYTES: u64 = 20 * 1024 * 1024;
const MIN_CHAPTER_BYTES: u64 = 16 * 1024;
const MAX_CHAPTER_BYTES: u64 = 240 * 1024;
const MAX_LISTED_CHAPTERS: usize = 40;

pub(crate) struct ImportNovelSourceTool {
    run: Arc<SemanticToolRun>,
    handle: Weak<Shared>,
}

impl ImportNovelSourceTool {
    pub(crate) fn new(run: Arc<SemanticToolRun>, handle: Weak<Shared>) -> Self {
        Self { run, handle }
    }

    async fn refresh_snapshot(&self) {
        let Some(handle) = self.handle.upgrade().map(AppHandle) else {
            return;
        };
        if let Err(error) = handle.refresh_semantic_snapshot().await {
            logging::warn!(
                error.code = %error.code(),
                "app.semantic_refresh_after_source_import_failed"
            );
        }
    }
}

fn optional_text<'a>(arguments: &'a Value, field: &str) -> Result<Option<&'a str>, ToolError> {
    match arguments.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.as_str()).filter(|text| !text.trim().is_empty())),
        Some(_) => Err(ToolError::InvalidArguments(field.to_owned())),
    }
}

fn import_options(arguments: &Value) -> Result<SourceImportOptions, ToolError> {
    let mut options = SourceImportOptions::default();
    match arguments.get("maxChapterBytes") {
        None | Some(Value::Null) => {}
        Some(value) => {
            options.max_chapter_bytes = value
                .as_u64()
                .filter(|limit| (MIN_CHAPTER_BYTES..=MAX_CHAPTER_BYTES).contains(limit))
                .and_then(|limit| usize::try_from(limit).ok())
                .ok_or_else(|| {
                    ToolError::InvalidArguments(format!(
                        "maxChapterBytes: use {MIN_CHAPTER_BYTES} to {MAX_CHAPTER_BYTES}"
                    ))
                })?;
        }
    }
    Ok(options)
}

fn import_error(error: SourceImportError) -> ToolError {
    ToolError::InvalidArguments(error.to_string())
}

async fn read_novel(
    workspace: &Workspace,
    path: &WorkspacePath,
    cancel: &CancellationToken,
) -> Result<String, ToolError> {
    if is_private_path(path.as_str()) {
        return Err(ToolError::Denied("protected_path".to_owned()));
    }
    let content = workspace
        .read_limited(path, MAX_NOVEL_BYTES, cancel)
        .await
        .map_err(|error| match error {
            WorkspaceError::FileTooLarge => ToolError::Failed(format!(
                "app.file_too_large: a novel file can have at most {MAX_NOVEL_BYTES} bytes"
            )),
            other => workspace_tool_error(other),
        })?;
    String::from_utf8(content.into_parts().0).map_err(|_| {
        ToolError::Failed(
            "app.invalid_utf8: ask the user to save the novel file as UTF-8 text".to_owned(),
        )
    })
}

fn refuse_used_ids(
    plan: &NovelSourceImportPlan,
    snapshot: &SemanticSnapshot,
) -> Result<(), ToolError> {
    let used = snapshot
        .symbols()
        .map(|row| row.root().as_str())
        .collect::<BTreeSet<_>>();
    let taken = plan
        .chapters
        .iter()
        .map(|chapter| chapter.doc_id.as_str())
        .chain([plan.index_doc_id.as_str()])
        .find(|id| used.contains(id));
    match taken {
        Some(id) => Err(already_exists(&format!("id {id}"))),
        None => Ok(()),
    }
}

fn already_exists(subject: &str) -> ToolError {
    ToolError::Failed(format!(
        "source_import.already_exists: {subject} is already in the project and nothing was written; use the existing import, or pass another slug for another version or when its index is missing because an earlier import stopped early"
    ))
}

async fn write_plan(
    workspace: &Workspace,
    plan: &NovelSourceImportPlan,
    cancel: &CancellationToken,
) -> Result<(), ToolError> {
    let index_path = WorkspacePath::parse(&plan.index_path).map_err(workspace_tool_error)?;
    let mut files = Vec::with_capacity(plan.chapters.len() + 1);
    for chapter in &plan.chapters {
        let path = WorkspacePath::parse(&chapter.relative_path).map_err(workspace_tool_error)?;
        files.push((path, chapter.markdown.as_str()));
    }
    let directory = index_path.parent();
    files.push((index_path, plan.index_markdown.as_str()));
    for (path, _) in &files {
        match workspace.stat(path).await {
            Ok(None) | Err(WorkspaceError::NotFound) => {}
            Ok(Some(_)) => return Err(already_exists(path.as_str())),
            Err(error) => return Err(workspace_tool_error(error)),
        }
    }
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    if let Some(directory) = directory {
        workspace
            .create_directory(&directory)
            .await
            .map_err(workspace_tool_error)?;
    }
    for (written, (path, markdown)) in files.iter().enumerate() {
        if let Err(error) = workspace
            .write(path, markdown.as_bytes(), WriteMode::CreateNew)
            .await
        {
            return Err(ToolError::Failed(format!(
                "source_import.incomplete: {path} failed with {} after {written} of {} files were written; the written files stay in the project, so ask the user to remove them or import again with another slug",
                error.code().as_str(),
                files.len(),
            )));
        }
    }
    Ok(())
}

fn chapter_value(chapter: &ImportedSourceChapter) -> Value {
    json!({
        "id": chapter.doc_id,
        "path": chapter.relative_path,
        "title": chapter.title,
        "sourceLines": format!("{}-{}", chapter.source_start_line, chapter.source_end_line),
        "characters": chapter.character_count,
        "anchors": chapter.anchor_ids,
    })
}

fn import_output(plan: &NovelSourceImportPlan) -> ToolOutput {
    let chapter_count = plan
        .chapters
        .iter()
        .map(|chapter| chapter.chapter_number)
        .collect::<BTreeSet<_>>()
        .len();
    let summary = |listed: usize| {
        json!({
            "slug": plan.slug,
            "indexId": plan.index_doc_id,
            "indexPath": plan.index_path,
            "chapterCount": chapter_count,
            "documentCount": plan.chapters.len(),
            "totalCharacters": plan.total_characters,
            "totalSourceLines": plan.total_source_lines,
            "chapters": plan.chapters.iter().take(listed).map(chapter_value).collect::<Vec<_>>(),
            "documentsNotListed": plan.chapters.len().saturating_sub(listed),
        })
    };
    ToolOutput::text(summary(MAX_LISTED_CHAPTERS).to_string())
        .with_details(summary(plan.chapters.len()))
}

impl Tool for ImportNovelSourceTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "import_novel_source",
            "Import a novel as kind: source documents under docs/source/, one per chapter, without retyping it. Chapters are recognized by heading lines such as 第十二章, Chapter 12, Prologue, or Markdown # and ##; long chapters and text without headings are split at paragraphs. Each document records its source line range and groups paragraphs under anchored headings, so a fact can cite @{<slug>-ch001/p01}. Also creates docs/source/<slug>-index.md, a coverage table that starts every chapter as unread. Existing files and ids are never overwritten. Pass either sourcePath or text.",
            json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string", "description": "Title of the novel." },
                    "sourcePath": { "type": "string", "description": "Project-relative path of a UTF-8 .txt or .md file with the whole novel, up to 20 MiB. Prefer this over text." },
                    "text": { "type": "string", "description": "Novel text, for a short passage the user pasted into the chat." },
                    "slug": { "type": "string", "description": "Prefix of the document ids: starts with a-z, then a-z, 0-9, _ or -, at most 40 characters. Derived from the title by default." },
                    "maxChapterBytes": { "type": "integer", "minimum": MIN_CHAPTER_BYTES, "maximum": MAX_CHAPTER_BYTES, "description": "Size limit of one document in bytes. Default 184320." }
                },
                "required": ["title"]
            }),
        )
        .with_access(ToolAccess::Mutating)
        .with_execution_mode(ExecutionMode::Sequential)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, true)?;
            let arguments = &call.arguments;
            let title = optional_text(arguments, "title")?
                .ok_or_else(|| ToolError::InvalidArguments("title".to_owned()))?;
            let slug = optional_text(arguments, "slug")?;
            let options = import_options(arguments)?;
            let source_path = optional_text(arguments, "sourcePath")?;
            let inline_text = optional_text(arguments, "text")?;
            let workspace = self.run.workspace()?;
            let novel = match (source_path, inline_text) {
                (Some(_), None) => {
                    let path = self.run.path_argument(arguments, "sourcePath")?;
                    read_novel(&workspace, &path, &context.cancel).await?
                }
                (None, Some(text)) => text.to_owned(),
                (Some(_), Some(_)) | (None, None) => {
                    return Err(ToolError::InvalidArguments(
                        "sourcePath, text: pass exactly one of them".to_owned(),
                    ));
                }
            };
            let plan = block_cpu_work(|| {
                split_novel_to_source_documents(title, slug, &novel, &options)
            })
            .map_err(import_error)?;
            self.run.verify_active(&context, true)?;
            refuse_used_ids(&plan, self.run.snapshot()?.core())?;
            let written = write_plan(&workspace, &plan, &context.cancel).await;
            self.refresh_snapshot().await;
            written?;
            Ok(import_output(&plan))
        })
    }
}

#[cfg(test)]
mod tests {
    use project_model::{ProjectId, SemanticUpdate, SourceFile, parse_source, update_snapshot};
    use types::RunId;
    use workspace::WorkspaceRoot;

    use super::*;
    use crate::adapters::semantic_tools::build_semantic_tools;
    use crate::project_transaction::ProjectEpoch;

    const NOVEL: &str = "楔子\n    船沉了。\n第一章 客栈 @{ghost}\n<!-- 未闭合\n```\n# 不是标题 {#p01}\n- # 列表 {#p01}\n---\n他说：“@{ghost/s01}”\n第二章 夜谈\n雨停了。\n";

    fn plan(text: &str) -> NovelSourceImportPlan {
        split_novel_to_source_documents("雨夜", None, text, &SourceImportOptions::default())
            .expect("import plan")
    }

    #[test]
    fn the_import_is_offered_only_with_write_access() {
        for read_only in [false, true] {
            let run = Arc::new(SemanticToolRun::new(
                Weak::new(),
                1,
                RunId::new(),
                ProjectEpoch::new(ProjectId::new(), 1),
                read_only,
                None,
                None,
            ));
            let definition = build_semantic_tools(run)
                .iter()
                .map(|tool| tool.definition())
                .find(|definition| definition.name == "import_novel_source");
            assert_eq!(definition.is_none(), read_only);
            if let Some(definition) = definition {
                assert_eq!(definition.access, ToolAccess::Mutating);
                assert_eq!(definition.execution_mode, ExecutionMode::Sequential);
            }
        }
    }

    #[tokio::test]
    async fn imports_write_scannable_documents_and_never_overwrite() {
        let directory = tempfile::tempdir().expect("tempdir");
        std::fs::write(directory.path().join("novel.txt"), NOVEL).expect("novel");
        std::fs::write(directory.path().join("legacy.txt"), [0xb5, 0xda]).expect("legacy novel");
        let root = WorkspaceRoot::open(directory.path())
            .await
            .expect("open root");
        let workspace = Workspace::new(root);
        let cancel = CancellationToken::new();

        let path = WorkspacePath::parse("novel.txt").expect("path");
        let novel = read_novel(&workspace, &path, &cancel).await.expect("read");
        let legacy = WorkspacePath::parse("legacy.txt").expect("path");
        assert!(matches!(
            read_novel(&workspace, &legacy, &cancel).await,
            Err(ToolError::Failed(message)) if message.starts_with("app.invalid_utf8")
        ));

        let first = plan(&novel);
        write_plan(&workspace, &first, &cancel)
            .await
            .expect("first import");
        for chapter in &first.chapters {
            let markdown = std::fs::read_to_string(directory.path().join(&chapter.relative_path))
                .expect("chapter");
            assert_eq!(markdown, chapter.markdown);
            let scan = text::scan_markdown(&markdown);
            assert!(scan.is_valid(), "{:?}", scan.errors());
            let anchors = scan
                .headings()
                .iter()
                .filter_map(|heading| heading.anchor())
                .map(|anchor| anchor.id().to_owned())
                .collect::<Vec<_>>();
            assert_eq!(anchors, chapter.anchor_ids);
            assert_eq!(scan.headings().len(), anchors.len() + 1);
            let references =
                project_model::scan_references(&markdown, scan.scannable_ranges()).count();
            assert_eq!(references, 0);
        }
        let index = std::fs::read_to_string(directory.path().join(&first.index_path))
            .expect("index");
        let scan = text::scan_markdown(&index);
        assert!(scan.is_valid(), "{:?}", scan.errors());
        assert_eq!(
            project_model::scan_references(&index, scan.scannable_ranges()).count(),
            first.chapters.len()
        );

        std::fs::remove_file(directory.path().join(&first.chapters[0].relative_path))
            .expect("remove first chapter");
        let repeated = write_plan(&workspace, &plan("第一章\n改写。\n"), &cancel).await;
        assert!(matches!(
            repeated,
            Err(ToolError::Failed(message)) if message.starts_with("source_import.already_exists")
        ));
        assert!(
            !directory
                .path()
                .join(&first.chapters[0].relative_path)
                .exists()
        );
        assert_eq!(
            std::fs::read_to_string(directory.path().join(&first.index_path)).expect("index"),
            index
        );
    }

    #[test]
    fn ids_used_elsewhere_are_refused() {
        let entity = "<entity id=\"yuye-index\" kind=\"character\" name=\"Rain\"><variant id=\"default\" name=\"Default\"><desc>plain</desc></variant></entity>";
        let snapshot = update_snapshot(
            None,
            SemanticUpdate::new().with_file(parse_source(
                SourceFile::new(
                    "entities/yuye-index.xml".to_owned(),
                    "rev-1".to_owned(),
                    Arc::from(entity.as_bytes()),
                ),
                None,
            )),
        );
        assert!(matches!(
            refuse_used_ids(&plan(NOVEL), &snapshot),
            Err(ToolError::Failed(message)) if message.contains("id yuye-index")
        ));
        assert!(refuse_used_ids(&plan(NOVEL), &update_snapshot(None, SemanticUpdate::new())).is_ok());
    }

    #[test]
    fn chapter_size_must_stay_within_the_offered_range() {
        assert_eq!(
            import_options(&json!({ "maxChapterBytes": 16_384 }))
                .expect("options")
                .max_chapter_bytes,
            16_384
        );
        for limit in [json!(16_383), json!(245_761), json!("20000")] {
            assert!(matches!(
                import_options(&json!({ "maxChapterBytes": limit })),
                Err(ToolError::InvalidArguments(message)) if message.starts_with("maxChapterBytes")
            ));
        }
    }
}
