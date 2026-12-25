use std::slice::from_ref;
use std::sync::Arc;

use agent::{
    ExecutionMode, Tool, ToolAccess, ToolContext, ToolDefinition, ToolError, ToolInvocation,
    ToolOutput,
};
use project_model::{
    CreativeLintCategory, CreativeLintReport, PromptLintOptions, SemanticSnapshot,
    StoryboardLintOptions, SymbolCategory, SymbolRow, Target, lint_entity,
    lint_prompt_with_scripts, lint_script, lint_storyboard, scan_references,
};
use serde_json::{Value, json};

use crate::PortFuture;
use crate::adapters::semantic_tools::SemanticToolRun;

const UNSUPPORTED_DOCUMENT_HINT: &str = "path: use an entity .xml under entities/, a generation node .xml, or a document whose front matter says kind: script or kind: storyboard";

pub(crate) struct CheckCreativeDocumentTool {
    run: Arc<SemanticToolRun>,
}

impl CheckCreativeDocumentTool {
    pub(crate) fn new(run: Arc<SemanticToolRun>) -> Self {
        Self { run }
    }
}

#[derive(Debug, Default)]
struct LintLimits {
    storyboard: StoryboardLintOptions,
    prompt: PromptLintOptions,
}

impl LintLimits {
    fn parse(arguments: &Value) -> Result<Self, ToolError> {
        let mut limits = Self::default();
        limits.storyboard.target_duration_ms = milliseconds(arguments, "targetDurationSeconds")?;
        if let Some(limit) = milliseconds(arguments, "clipLimitSeconds")? {
            limits.storyboard.clip_limit_ms = limit;
        }
        limits.prompt.max_chars = match arguments.get("maxCharacters") {
            None | Some(Value::Null) => None,
            Some(value) => Some(
                value
                    .as_u64()
                    .and_then(|limit| usize::try_from(limit).ok())
                    .filter(|limit| *limit > 0)
                    .ok_or_else(|| ToolError::InvalidArguments("maxCharacters".to_owned()))?,
            ),
        };
        Ok(limits)
    }
}

fn milliseconds(arguments: &Value, field: &str) -> Result<Option<u64>, ToolError> {
    match arguments.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_f64()
            .map(|seconds| (seconds * 1000.0).round() as u64)
            .filter(|milliseconds| *milliseconds > 0)
            .map(Some)
            .ok_or_else(|| ToolError::InvalidArguments(field.to_owned())),
    }
}

fn text_argument(arguments: &Value, field: &str) -> Result<Option<String>, ToolError> {
    match arguments.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(ToolError::InvalidArguments(field.to_owned())),
    }
}

fn has_entity_root(source: &str) -> bool {
    let mut rest = source.trim_start_matches('\u{feff}').trim_start();
    while let Some((_, after)) = [("<!--", "-->"), ("<?", "?>")]
        .into_iter()
        .find_map(|(open, close)| rest.strip_prefix(open)?.split_once(close))
    {
        rest = after.trim_start();
    }
    rest.strip_prefix("<entity").is_some_and(|tail| {
        tail.starts_with(|character: char| {
            character.is_whitespace() || matches!(character, '>' | '/')
        })
    })
}

fn category_of(path: &str, source: &str) -> Option<CreativeLintCategory> {
    if !path.ends_with(".xml") {
        CreativeLintCategory::of_document(source)
    } else if path.starts_with("entities/") || has_entity_root(source) {
        Some(CreativeLintCategory::Entity)
    } else {
        Some(CreativeLintCategory::Prompt)
    }
}

pub(crate) fn project_scripts(snapshot: &SemanticSnapshot) -> Vec<(&SymbolRow, &str)> {
    snapshot
        .global_rows()
        .filter(|row| row.category() == SymbolCategory::Document)
        .filter_map(|row| Some((row, snapshot.text(row.file())?)))
        .filter(|(_, text)| {
            CreativeLintCategory::of_document(text) == Some(CreativeLintCategory::Script)
        })
        .collect()
}

fn referenced_script<'a>(source: &str, scripts: &[(&SymbolRow, &'a str)]) -> Option<&'a str> {
    let whole = 0..source.len();
    scan_references(source, from_ref(&whole))
        .filter_map(|reference| Target::parse(reference.text()).ok())
        .find_map(|target| {
            scripts
                .iter()
                .find(|(row, _)| Some(row.root()) == target.root())
                .map(|(_, text)| *text)
        })
}

fn check_document(
    path: &str,
    source: &str,
    script: Option<&str>,
    snapshot: &SemanticSnapshot,
    limits: &LintLimits,
) -> Result<CreativeLintReport, ToolError> {
    let scripts = project_scripts(snapshot);
    let script_texts = scripts
        .iter()
        .map(|(_, text)| *text)
        .chain(script)
        .collect::<Vec<_>>();
    match category_of(path, source) {
        Some(CreativeLintCategory::Script) => {
            let peers = scripts
                .iter()
                .filter(|(row, _)| row.file() != path)
                .map(|(_, text)| *text)
                .collect::<Vec<_>>();
            Ok(lint_script(source, &peers))
        }
        Some(CreativeLintCategory::Storyboard) => {
            let script = script.or_else(|| referenced_script(source, &scripts));
            Ok(lint_storyboard(
                source,
                Some(snapshot),
                script,
                &limits.storyboard,
            ))
        }
        Some(CreativeLintCategory::Prompt) => Ok(lint_prompt_with_scripts(
            source,
            Some(snapshot),
            &script_texts,
            &limits.prompt,
        )),
        Some(CreativeLintCategory::Entity) => {
            Ok(lint_entity(source, Some(snapshot), &script_texts))
        }
        Some(_) | None => Err(ToolError::InvalidArguments(
            UNSUPPORTED_DOCUMENT_HINT.to_owned(),
        )),
    }
}

impl Tool for CheckCreativeDocumentTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "check_creative_document",
            "Check a script, a storyboard, an entity file or the prompt of a generation node for mechanical errors, and get each one with its line. Scripts: scene headers and numbering, cast lists, line lengths, camera and post-production tags, names spelled two ways. Storyboards: columns, durations, clip length, joins, references, and scripted dialogue left out or repeated. Prompts: character names outside dialogue, wording that points to another clip, cut times, trigger words, length. Entity files under entities/: character names in the descriptions of locations, props and styles, and style defaults that are too long. It changes nothing and does not judge the writing. `unchecked` lists the checks that lacked input.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Project-relative path of the script or storyboard under docs/, of the entity .xml under entities/, or of the generation node .xml." },
                    "text": { "type": "string", "description": "Unsaved content to check in place of the file at path: the whole document or entity file, or the prompt of the node." },
                    "script": { "type": "string", "description": "Storyboards: path of the script it breaks down. Defaults to the first script the storyboard references. Entity files and prompts: one more script whose cast lists supply character names, in addition to the scripts of the project." },
                    "targetDurationSeconds": { "type": "number", "minimum": 1, "description": "Storyboards: target length. Defaults to the target duration line of the document, such as `目标时长：50 秒`." },
                    "clipLimitSeconds": { "type": "number", "minimum": 1, "description": "Storyboards: longest clip the chosen video model can generate, default 15." },
                    "maxCharacters": { "type": "integer", "minimum": 1, "description": "Prompts: length limit of the active format file or model." }
                },
                "required": ["path"],
                "additionalProperties": false
            }),
        )
        .with_access(ToolAccess::ReadOnly)
        .with_execution_mode(ExecutionMode::Parallel)
        .with_guideline("Run check_creative_document on a script, storyboard, entity file or prompt before handing it off, instead of counting characters or searching for names by hand. Fix the errors, judge the warnings, and check it again after a fix.")
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, false)?;
            let limits = LintLimits::parse(&call.arguments)?;
            let path = self.run.path_argument(&call.arguments, "path")?;
            let source = match text_argument(&call.arguments, "text")? {
                Some(text) => text,
                None => self.run.read_text(&path, &context.cancel).await?,
            };
            let script = match text_argument(&call.arguments, "script")? {
                Some(_) => {
                    let script = self.run.path_argument(&call.arguments, "script")?;
                    Some(self.run.read_text(&script, &context.cancel).await?)
                }
                None => None,
            };
            let snapshot = self.run.snapshot()?;
            let report = check_document(
                path.as_str(),
                &source,
                script.as_deref(),
                snapshot.core(),
                &limits,
            )?;
            let value = json!({
                "path": path.as_str(),
                "category": report.category.as_str(),
                "findingCount": report.findings.len(),
                "findings": report.findings,
                "unchecked": report.unchecked,
            });
            Ok(ToolOutput::text(value.to_string()).with_details(value))
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Weak;

    use project_model::{
        DiagnosticCode, MarkdownField, MarkdownFrontMatter, MarkdownSourceView, ProjectId,
        STYLE_DEFAULT_MAX_CHARS, SemanticUpdate, SourceFile, parse_source, update_snapshot,
    };
    use types::RunId;

    use super::*;
    use crate::adapters::semantic_tools::build_semantic_tools;
    use crate::project_transaction::ProjectEpoch;

    const SCRIPT: &str = "---\nid: ep01-script\nkind: script\nname: 第一集\n---\n\n1-1 日 · 内 码头\n人物：小周\n小周：船走了。\n\n1-2 夜 · 内 码头\n人物：小周\n";
    const STORYBOARD: &str = "---\nid: ep01-storyboard\nkind: storyboard\nname: 分镜\n---\n\n对应剧本：@{ep01-script}\n\n| 镜号 | 片段/生成方式 | 时长 | 接上一镜 | 画面任务 | 镜头 | 开始状态 | 画面与动作 | 结束状态 | 台词/声音 | 关联资产 |\n| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n| S01 | shot01 / 文生 | 12s | 开场 | 船走了 | 全景 | 小周站着 | 船离岸 | 小周站着 | 水声 | 无 |\n";

    fn snapshot() -> SemanticSnapshot {
        let field = |text: &str| {
            let start = SCRIPT.find(text).expect("front matter value");
            MarkdownField::new(text, start..start + text.len())
        };
        let front_matter = MarkdownFrontMatter::new()
            .with_id(field("ep01-script"))
            .with_kind(field("script"))
            .with_name(field("第一集"));
        update_snapshot(
            None,
            SemanticUpdate::new().with_file(parse_source(
                SourceFile::new(
                    "docs/ep01-script.md".to_owned(),
                    "rev-1".to_owned(),
                    Arc::from(SCRIPT.as_bytes()),
                ),
                Some(MarkdownSourceView::new("rev-1").with_front_matter(front_matter)),
            )),
        )
    }

    fn codes(path: &str, source: &str, arguments: Value) -> Vec<String> {
        let limits = LintLimits::parse(&arguments).expect("limits");
        check_document(path, source, None, &snapshot(), &limits)
            .expect("report")
            .findings
            .into_iter()
            .map(|finding| finding.code)
            .collect()
    }

    #[test]
    fn the_check_is_offered_with_and_without_write_access() {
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
                .find(|definition| definition.name == "check_creative_document")
                .expect("creative check tool");
            assert_eq!(definition.access, ToolAccess::ReadOnly);
            assert_eq!(definition.execution_mode, ExecutionMode::Parallel);
        }
    }

    #[test]
    fn storyboards_are_checked_against_the_script_they_reference() {
        assert_eq!(
            codes("docs/ep01-storyboard.md", STORYBOARD, json!({})),
            ["storyboard.dialogue_missing"]
        );
        assert_eq!(
            codes(
                "docs/ep01-storyboard.md",
                STORYBOARD,
                json!({ "targetDurationSeconds": 6, "clipLimitSeconds": 10 }),
            ),
            [
                "storyboard.total_duration",
                "storyboard.dialogue_missing",
                "storyboard.clip_over_limit",
            ]
        );
    }

    #[test]
    fn scripts_are_compared_with_the_other_scripts_only() {
        let renamed = SCRIPT.replace("小周", "小洲");
        assert!(codes("docs/ep01-script.md", &renamed, json!({})).is_empty());
        let second = "---\nid: ep02-script\nkind: script\nname: 第二集\n---\n\n2-1 日 · 内 码头\n人物：小洲\n";
        assert_eq!(
            codes("docs/ep02-script.md", second, json!({})),
            ["script.similar_character"]
        );
    }

    #[test]
    fn drafts_limits_and_other_documents_are_told_apart() {
        assert_eq!(
            codes(
                "canvases/main/nodes/shot01.xml",
                "同上",
                json!({ "maxCharacters": 1 }),
            ),
            ["prompt.too_long", "prompt.cross_clip_reference"]
        );
        let limits = LintLimits::default();
        assert!(matches!(
            check_document("docs/notes.md", "# Notes", None, &snapshot(), &limits),
            Err(ToolError::InvalidArguments(_))
        ));
        assert!(LintLimits::parse(&json!({ "clipLimitSeconds": 0 })).is_err());
    }

    #[test]
    fn entity_files_are_recognized_by_folder_or_root_element() {
        let entity = "<entity id=\"pier\" kind=\"location\" name=\"码头\"/>";
        for (path, source, expected) in [
            ("entities/pier.xml", "", CreativeLintCategory::Entity),
            ("drafts/pier.xml", entity, CreativeLintCategory::Entity),
            (
                "drafts/pier.xml",
                "\u{feff}<?xml version=\"1.0\"?>\n<!-- <prompt> -->\n<entity\n id=\"pier\"/>",
                CreativeLintCategory::Entity,
            ),
            (
                "canvases/main/nodes/shot01.xml",
                "<!-- <entity> --><image-gen/>",
                CreativeLintCategory::Prompt,
            ),
            (
                "canvases/main/nodes/shot01.xml",
                "<entity-list/>",
                CreativeLintCategory::Prompt,
            ),
        ] {
            assert_eq!(category_of(path, source), Some(expected), "{path}: {source}");
        }
        assert_eq!(category_of("entities/notes.md", entity), None);
    }

    #[test]
    fn entity_files_are_checked_against_script_casts_and_the_style_limit() {
        let limits = LintLimits::default();
        let entity = |kind: &str, description: &str| {
            format!(
                "<entity id=\"sample\" kind=\"{kind}\" name=\"样本\">\n  <variant id=\"default\" name=\"默认\">\n    <desc>{description}</desc>\n  </variant>\n</entity>\n"
            )
        };
        let check = |source: &str, script: Option<&str>| {
            check_document("entities/sample.xml", source, script, &snapshot(), &limits)
                .expect("entity report")
        };
        let names = |report: &CreativeLintReport, name: &str| {
            report
                .findings
                .iter()
                .any(|finding| finding.message.contains(name))
        };

        let clean = check(&entity("location", "旧木板栈桥，铁灯柱。"), None);
        assert_eq!(clean.category, CreativeLintCategory::Entity);
        assert!(!names(&clean, "小周"));

        let cast = check(&entity("location", "小周常来的旧木板栈桥。"), None);
        assert!(names(&cast, "小周"));

        let unknown = entity("location", "老吴常来的旧木板栈桥。");
        assert!(!names(&check(&unknown, None), "老吴"));
        let script = SCRIPT.replace("小周", "老吴");
        assert!(names(&check(&unknown, Some(&script)), "老吴"));

        let style = check(
            &entity("style", &"墨".repeat(STYLE_DEFAULT_MAX_CHARS + 1)),
            None,
        );
        assert!(style.findings.iter().any(|finding| {
            finding.code == DiagnosticCode::STYLE_DEFAULT_LONG.as_str()
        }));
    }

    #[test]
    fn prompts_are_checked_against_script_casts() {
        let name = DiagnosticCode::PROMPT_CHARACTER_NAME.as_str();
        assert_eq!(
            codes("canvases/main/nodes/shot01.xml", "小周推门。", json!({})),
            [name]
        );
        assert!(
            codes("canvases/main/nodes/shot01.xml", "他说：“小周。”", json!({})).is_empty()
        );
    }
}
