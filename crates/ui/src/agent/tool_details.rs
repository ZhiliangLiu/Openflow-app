use app::{SkillEntry, ToolCallView, ToolStatus};
use rust_i18n::t;
use serde_json::Value;

pub(crate) const PREVIEW_MAX_BYTES: usize = 8_192;
pub(crate) const PREVIEW_MAX_LINES: usize = 12;
const JSON_WRAP_COLUMNS: usize = 96;
const LEGACY_QUESTION_SUMMARY_CHARS: usize = 96;
const REDACTED_TARGET_VALUE: &str = "•••";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SectionLabel {
    Content,
    Arguments,
    Result,
    Output,
    Stdout,
    Stderr,
    Diff,
    Command,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CodeLanguage {
    Json,
    Text,
    Diff,
}

impl CodeLanguage {
    fn fence_tag(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Text => "text",
            Self::Diff => "diff",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PatchChange {
    Added,
    Updated,
    Deleted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PatchEntry {
    pub path: String,
    pub change: PatchChange,
    pub additions: usize,
    pub deletions: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToolSection {
    pub label: SectionLabel,
    pub language: CodeLanguage,
    pub content: String,
    pub preview: String,
    pub truncated: bool,
}

impl ToolSection {
    fn new(label: SectionLabel, language: CodeLanguage, content: String) -> Self {
        let (preview, truncated) = truncate_preview(&content);
        Self {
            label,
            language,
            content,
            preview,
            truncated,
        }
    }

    fn text(&self, full: bool) -> &str {
        if full || !self.truncated {
            &self.content
        } else {
            &self.preview
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SkillRead {
    pub name: String,
    pub display_name: Option<String>,
    pub description: Option<String>,
    pub location: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AskedQuestion {
    pub id: Option<String>,
    pub header: Option<String>,
    pub question: String,
    pub selected: Vec<String>,
    pub text: Option<String>,
    pub custom: Option<String>,
    pub note: Option<String>,
    pub skipped: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToolPresentation {
    pub summary: Option<String>,
    pub target: Option<String>,
    pub files: Vec<PatchEntry>,
    pub exit_status: Option<String>,
    pub sections: Vec<ToolSection>,
    pub skills: Vec<SkillRead>,
    pub skill_reference: Option<String>,
    pub asked_questions: Vec<AskedQuestion>,
    pub error: Option<String>,
}

impl ToolPresentation {
    fn empty() -> Self {
        Self {
            summary: None,
            target: None,
            files: Vec::new(),
            exit_status: None,
            sections: Vec::new(),
            skills: Vec::new(),
            skill_reference: None,
            asked_questions: Vec::new(),
            error: None,
        }
    }

    pub fn truncated(&self) -> bool {
        self.sections.iter().any(|section| section.truncated)
    }

    pub fn body_markdown(&self, full: bool) -> String {
        let mut markdown = String::new();
        if !self.files.is_empty() {
            push_block(&mut markdown, t!("agent.tool.files").as_ref());
            markdown.push('\n');
            for file in &self.files {
                markdown.push_str("- `");
                markdown.push_str(&file.path);
                markdown.push_str("` · ");
                markdown.push_str(&change_label(file.change));
                markdown.push_str(" +");
                markdown.push_str(&file.additions.to_string());
                markdown.push(' ');
                markdown.push('−');
                markdown.push_str(&file.deletions.to_string());
                markdown.push('\n');
            }
            markdown.push('\n');
        }
        if let Some(status) = self.exit_status.as_ref() {
            markdown.push_str(t!("agent.tool.exit_status", status = status.as_str()).as_ref());
            markdown.push_str("\n\n");
        }
        for section in &self.sections {
            push_block(&mut markdown, &section_label(section.label));
            markdown.push('\n');
            let fence = fence_for(section.text(full));
            markdown.push_str(&fence);
            markdown.push_str(section.language.fence_tag());
            markdown.push('\n');
            markdown.push_str(section.text(full));
            if !section.text(full).ends_with('\n') {
                markdown.push('\n');
            }
            markdown.push_str(&fence);
            markdown.push_str("\n\n");
        }
        markdown.trim_end().to_owned()
    }
}

fn push_block(markdown: &mut String, title: &str) {
    markdown.push_str("**");
    markdown.push_str(title);
    markdown.push_str("**");
}

fn change_label(change: PatchChange) -> String {
    match change {
        PatchChange::Added => t!("agent.tool.added").to_string(),
        PatchChange::Updated => t!("agent.tool.updated").to_string(),
        PatchChange::Deleted => t!("agent.tool.deleted").to_string(),
    }
}

fn section_label(label: SectionLabel) -> String {
    match label {
        SectionLabel::Content => t!("agent.tool.content").to_string(),
        SectionLabel::Arguments => t!("agent.tool.arguments").to_string(),
        SectionLabel::Result => t!("agent.tool.result").to_string(),
        SectionLabel::Output => t!("agent.tool.output").to_string(),
        SectionLabel::Stdout => t!("agent.tool.stdout").to_string(),
        SectionLabel::Stderr => t!("agent.tool.stderr").to_string(),
        SectionLabel::Diff => t!("agent.tool.diff").to_string(),
        SectionLabel::Command => t!("agent.tool.command").to_string(),
    }
}

pub(crate) fn single_line_summary(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn fence_for(content: &str) -> String {
    let longest = content
        .split('\n')
        .flat_map(|line| line.split(|ch| ch != '`'))
        .map(str::len)
        .max()
        .unwrap_or(0);
    "`".repeat((longest + 1).max(3))
}

pub(crate) fn markdown_preview(text: &str) -> (String, bool) {
    let (preview, truncated) = truncate_preview(text);
    if truncated {
        (close_open_fence(&preview), true)
    } else {
        (preview, false)
    }
}

fn close_open_fence(preview: &str) -> String {
    let mut open: Option<(char, usize)> = None;
    for line in preview.lines() {
        let trimmed = line.trim_start_matches(' ');
        let indent = line.len().saturating_sub(trimmed.len());
        if indent >= 4 {
            continue;
        }
        let Some(marker) = fence_marker(trimmed) else {
            continue;
        };
        let run = trimmed.chars().take_while(|ch| *ch == marker).count();
        open = match open {
            Some((active, active_run)) if active == marker && run >= active_run => None,
            other => other.or(Some((marker, run))),
        };
    }
    let Some((marker, run)) = open else {
        return preview.to_owned();
    };
    let mut closed = preview.to_owned();
    if !closed.ends_with('\n') {
        closed.push('\n');
    }
    closed.extend(std::iter::repeat_n(marker, run));
    closed
}

fn fence_marker(line: &str) -> Option<char> {
    let marker = line.chars().next()?;
    if !matches!(marker, '`' | '~') {
        return None;
    }
    let run = line.chars().take_while(|ch| *ch == marker).count();
    (run >= 3).then_some(marker)
}

pub(crate) fn truncate_preview(text: &str) -> (String, bool) {
    if text.len() <= PREVIEW_MAX_BYTES && text.matches('\n').count() < PREVIEW_MAX_LINES {
        return (text.to_owned(), false);
    }
    let mut end = 0;
    let mut lines = 0;
    for (offset, ch) in text.char_indices() {
        if offset + ch.len_utf8() > PREVIEW_MAX_BYTES || (lines >= PREVIEW_MAX_LINES && ch == '\n')
        {
            break;
        }
        if ch == '\n' {
            lines += 1;
        }
        end = offset + ch.len_utf8();
    }
    if end >= text.len() {
        return (text.to_owned(), false);
    }
    (text[..end].to_owned(), true)
}

pub(crate) fn format_tool(tool: &ToolCallView, skills: &[SkillEntry]) -> ToolPresentation {
    let mut presentation = match tool.name.as_str() {
        "read_skill" => skill_presentation(tool, skills),
        "exec_command" | "write_stdin" | "ls" | "shell" => command_presentation(tool),
        "apply_patch" | "write" => patch_presentation(tool),
        "requestInput" => request_input_presentation(tool).unwrap_or_else(|| generic_presentation(tool)),
        _ => generic_presentation(tool),
    };
    if presentation.target.is_none() {
        presentation.target = safe_target(&tool.name, &tool.arguments);
    }
    if matches!(tool.status, ToolStatus::Error | ToolStatus::Interrupted) {
        presentation.error = tool
            .result
            .as_deref()
            .map(str::trim)
            .filter(|result| !result.is_empty())
            .map(str::to_owned);
    }
    if let Some(error) = presentation.error.as_deref() {
        presentation.sections.retain(|section| {
            !matches!(section.label, SectionLabel::Output | SectionLabel::Result)
                || section.content.trim() != error
        });
    }
    presentation
}

fn skill_presentation(tool: &ToolCallView, skills: &[SkillEntry]) -> ToolPresentation {
    let mut presentation = ToolPresentation::empty();
    let names = tool
        .arguments
        .get("names")
        .and_then(Value::as_array)
        .map(|names| {
            names
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    presentation.skill_reference = tool
        .arguments
        .get("reference")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    for name in names {
        let entry = skills.iter().find(|entry| entry.name == name);
        presentation.skills.push(SkillRead {
            name,
            display_name: entry
                .map(|entry| entry.display_name.trim().to_owned())
                .filter(|display_name| !display_name.is_empty()),
            description: entry
                .map(|entry| entry.description.trim().to_owned())
                .filter(|description| !description.is_empty()),
            location: entry.map(|entry| entry.location.clone()),
        });
    }
    presentation
}

fn command_presentation(tool: &ToolCallView) -> ToolPresentation {
    let mut presentation = ToolPresentation::empty();
    let command = command_line(&tool.arguments);
    if matches!(tool.name.as_str(), "exec_command" | "shell") && !command.trim().is_empty() {
        presentation.sections.push(ToolSection::new(
            SectionLabel::Command,
            CodeLanguage::Text,
            command,
        ));
    }
    let Some(result) = tool.result.as_deref() else {
        return presentation;
    };
    let (status, stdout, stderr) = split_command_result(result);
    let has_stream_output = !stdout.is_empty() || !stderr.is_empty();
    presentation.exit_status = status;
    if !stdout.is_empty() {
        presentation.sections.push(ToolSection::new(
            SectionLabel::Stdout,
            CodeLanguage::Text,
            stdout,
        ));
    }
    if !stderr.is_empty() {
        presentation.sections.push(ToolSection::new(
            SectionLabel::Stderr,
            CodeLanguage::Text,
            stderr,
        ));
    }
    if !has_stream_output
        && presentation.exit_status.is_none()
        && !result.trim().is_empty()
    {
        presentation.sections.push(ToolSection::new(
            SectionLabel::Output,
            CodeLanguage::Text,
            result.to_owned(),
        ));
    }
    presentation
}

fn command_line(arguments: &Value) -> String {
    match arguments.get("cmd") {
        Some(Value::String(command)) => command.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" "),
        _ => String::new(),
    }
}

fn split_command_result(result: &str) -> (Option<String>, String, String) {
    let mut status = None;
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let mut stream = 0;
    for line in result.lines() {
        if let Some(code) = line.strip_prefix("exit_code:") {
            status = Some(code.trim().to_owned());
            continue;
        }
        if line.starts_with("sandboxed:") {
            continue;
        }
        if line == "stdout:" {
            stream = 1;
            continue;
        }
        if line == "stderr:" {
            stream = 2;
            continue;
        }
        match stream {
            1 => stdout.push(line),
            2 => stderr.push(line),
            _ => {}
        }
    }
    (status, stdout.join("\n"), stderr.join("\n"))
}

fn patch_presentation(tool: &ToolCallView) -> ToolPresentation {
    let mut presentation = ToolPresentation::empty();
    if tool.name == "apply_patch" {
        let patch = tool
            .arguments
            .get("patch")
            .and_then(Value::as_str)
            .unwrap_or_default();
        presentation.files = parse_patch(patch);
        presentation.target = presentation
            .files
            .first()
            .map(|file| file.path.clone());
        if !patch.is_empty() {
            presentation.sections.push(ToolSection::new(
                SectionLabel::Diff,
                CodeLanguage::Diff,
                patch.to_owned(),
            ));
        }
    } else {
        let path = tool
            .arguments
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let content = tool
            .arguments
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let created = tool
            .arguments
            .get("expectedRevision")
            .is_none_or(Value::is_null);
        let change = if created {
            PatchChange::Added
        } else {
            PatchChange::Updated
        };
        let summary = single_line_summary(&path);
        presentation.target = (!summary.is_empty()).then_some(summary);
        presentation.files.push(PatchEntry {
            path,
            change,
            additions: content.lines().count(),
            deletions: 0,
        });
        if !content.is_empty() {
            presentation.sections.push(ToolSection::new(
                SectionLabel::Content,
                CodeLanguage::Text,
                content,
            ));
        }
    }
    if let Some(result) = tool
        .result
        .as_deref()
        .map(str::trim)
        .filter(|result| !result.is_empty())
    {
        presentation.sections.push(ToolSection::new(
            SectionLabel::Result,
            CodeLanguage::Text,
            result.to_owned(),
        ));
    }
    presentation
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct QuestionArgument {
    id: Option<String>,
    header: Option<String>,
    question: String,
}

fn request_input_presentation(tool: &ToolCallView) -> Option<ToolPresentation> {
    let payload = parse_json_line(tool.result.as_deref()?)?;
    let status = payload.get("status").and_then(Value::as_str)?;
    let arguments = parse_question_arguments(&tool.arguments);
    let legacy_question = tool
        .arguments
        .get("question")
        .and_then(Value::as_str)
        .map(single_line_summary)
        .filter(|question| !question.is_empty());
    let has_structured_arguments = tool
        .arguments
        .get("questions")
        .or_else(|| tool.arguments.get("fields"))
        .and_then(Value::as_array)
        .is_some_and(|items| !items.is_empty());
    let legacy = !has_structured_arguments && legacy_question.is_some();
    let (asked_questions, summary) = match status {
        "answered" => {
            let answers = payload.get("answers").and_then(Value::as_array)?;
            let mut questions = Vec::new();
            for (index, answer) in answers.iter().enumerate() {
                let Some(answer) = answer.as_object() else {
                    continue;
                };
                let id = answer.get("id").and_then(Value::as_str);
                let matched = id
                    .and_then(|id| {
                        arguments
                            .iter()
                            .find(|argument| argument.id.as_deref() == Some(id))
                    })
                    .or_else(|| arguments.get(index));
                let header = non_empty_string(answer.get("header"))
                    .or_else(|| matched.and_then(|argument| argument.header.clone()));
                let question = non_empty_string(answer.get("question"))
                    .or_else(|| matched.map(|argument| argument.question.clone()))
                    .unwrap_or_default();
                let selected = answer
                    .get("selected")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                questions.push(AskedQuestion {
                    id: id.map(str::to_owned),
                    header,
                    question,
                    selected,
                    text: non_empty_string(answer.get("text")),
                    custom: non_empty_string(answer.get("custom")),
                    note: non_empty_string(answer.get("note")),
                    skipped: false,
                });
            }
            if questions.is_empty() {
                return None;
            }
            let summary = if legacy {
                legacy_question
                    .as_deref()
                    .map(|question| truncate_question(question, LEGACY_QUESTION_SUMMARY_CHARS))
                    .unwrap_or_else(|| asked_questions_summary(questions.len()))
            } else {
                asked_questions_summary(questions.len())
            };
            (questions, summary)
        }
        "skipped" => {
            let mut questions = arguments
                .iter()
                .map(|argument| AskedQuestion {
                    id: argument.id.clone(),
                    header: argument.header.clone(),
                    question: argument.question.clone(),
                    selected: Vec::new(),
                    text: None,
                    custom: None,
                    note: None,
                    skipped: true,
                })
                .collect::<Vec<_>>();
            if questions.is_empty() {
                questions.push(AskedQuestion {
                    id: None,
                    header: None,
                    question: String::new(),
                    selected: Vec::new(),
                    text: None,
                    custom: None,
                    note: None,
                    skipped: true,
                });
            }
            let summary = if legacy {
                legacy_question
                    .as_deref()
                    .map(|question| truncate_question(question, LEGACY_QUESTION_SUMMARY_CHARS))
                    .unwrap_or_else(|| asked_questions_summary(questions.len()))
            } else if questions.len() == 1 && questions[0].question.is_empty() {
                t!("agent.question.summary.skipped").into_owned()
            } else {
                asked_questions_summary(questions.len())
            };
            (questions, summary)
        }
        _ => return None,
    };
    let mut presentation = ToolPresentation::empty();
    presentation.summary = Some(summary);
    presentation.target = asked_questions
        .first()
        .and_then(|question| question.header.clone());
    presentation.asked_questions = asked_questions;
    Some(presentation)
}

fn parse_json_line(text: &str) -> Option<Value> {
    let trimmed = text.trim();
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        return Some(value);
    }
    let first = trimmed.lines().next()?.trim();
    if !first.starts_with('{') {
        return None;
    }
    serde_json::from_str::<Value>(first).ok()
}

fn parse_question_arguments(arguments: &Value) -> Vec<QuestionArgument> {
    let list = arguments
        .get("questions")
        .or_else(|| arguments.get("fields"))
        .and_then(Value::as_array);
    if let Some(items) = list {
        let parsed = items
            .iter()
            .filter_map(|item| {
                let object = item.as_object()?;
                let id = non_empty_string(object.get("id"))
                    .or_else(|| non_empty_string(object.get("field")))
                    .or_else(|| non_empty_string(object.get("key")));
                let header = non_empty_string(object.get("header"))
                    .or_else(|| non_empty_string(object.get("title")));
                let question = non_empty_string(object.get("question"))
                    .or_else(|| non_empty_string(object.get("prompt")))
                    .or_else(|| non_empty_string(object.get("text")))
                    .unwrap_or_default();
                Some(QuestionArgument {
                    id,
                    header,
                    question,
                })
            })
            .collect::<Vec<_>>();
        if !parsed.is_empty() {
            return parsed;
        }
    }
    arguments
        .get("question")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|question| !question.is_empty())
        .map(|question| {
            vec![QuestionArgument {
                id: None,
                header: None,
                question: question.to_owned(),
            }]
        })
        .unwrap_or_default()
}

fn non_empty_string(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn asked_questions_summary(count: usize) -> String {
    let integer = crate::format::integer(i64::try_from(count).unwrap_or(i64::MAX));
    let key = if count == 1 {
        "agent.question.summary.asked_one"
    } else {
        "agent.question.summary.asked"
    };
    t!(key, count = integer).into_owned()
}

fn truncate_question(question: &str, max_chars: usize) -> String {
    if question.chars().count() <= max_chars {
        return question.to_owned();
    }
    let mut truncated = question
        .chars()
        .take(max_chars.saturating_sub(1))
        .collect::<String>();
    truncated.push('…');
    truncated
}

fn generic_presentation(tool: &ToolCallView) -> ToolPresentation {
    let mut presentation = ToolPresentation::empty();
    if !tool.arguments.is_null() && tool.arguments.as_object().is_none_or(|map| !map.is_empty()) {
        presentation.sections.push(ToolSection::new(
            SectionLabel::Arguments,
            CodeLanguage::Json,
            json_display(&tool.arguments),
        ));
    }
    if let Some(result) = tool
        .result
        .as_deref()
        .map(str::trim)
        .filter(|result| !result.is_empty())
    {
        let payload = serde_json::from_str::<Value>(result).ok();
        let (language, content) = match payload {
            Some(value @ (Value::Object(_) | Value::Array(_))) => {
                (CodeLanguage::Json, json_display(&value))
            }
            Some(Value::String(text)) => (CodeLanguage::Text, text),
            _ => (CodeLanguage::Text, result.to_owned()),
        };
        presentation
            .sections
            .push(ToolSection::new(SectionLabel::Result, language, content));
    }
    presentation
}

fn safe_target(name: &str, arguments: &Value) -> Option<String> {
    match name {
        "read" | "edit" => argument_text(arguments, &["path", "file_path"]),
        "grep" => argument_text(arguments, &["pattern"])
            .or_else(|| argument_text(arguments, &["path"])),
        "find" => argument_text(arguments, &["pattern"])
            .filter(|pattern| pattern != "*")
            .or_else(|| argument_text(arguments, &["path"])),
        "web_search" => argument_text(arguments, &["query"]),
        "web_fetch" => argument_text(arguments, &["url"])
            .and_then(|url| safe_url_target(&url)),
        "browser" => argument_text(arguments, &["url"])
            .and_then(|url| safe_url_target(&url)),
        "spawn_agent" => argument_text(arguments, &["name"])
            .or_else(|| argument_text(arguments, &["team"])),
        "wait_agent" => wait_targets(arguments),
        "ls" => argument_text(arguments, &["path"]),
        "write_stdin" => argument_text(arguments, &["session_id"]),
        "exec_command" | "shell" => {
            let command = single_line_summary(&command_line(arguments));
            let redacted = redact_command_target(&command);
            (!redacted.is_empty()).then_some(redacted)
        }
        _ => None,
    }
}

fn argument_text(arguments: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        arguments
            .get(*key)
            .and_then(Value::as_str)
            .map(single_line_summary)
            .filter(|value| !value.is_empty())
    })
}

fn wait_targets(arguments: &Value) -> Option<String> {
    let targets = arguments.get("targets")?.as_array()?;
    let names = targets
        .iter()
        .filter_map(Value::as_str)
        .map(single_line_summary)
        .filter(|target| !target.is_empty())
        .collect::<Vec<_>>();
    (!names.is_empty()).then(|| names.join(", "))
}

fn safe_url_target(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let scheme_len = if lower.starts_with("https://") {
        8
    } else if lower.starts_with("http://") {
        7
    } else {
        return None;
    };
    let prefix = trimmed.get(..scheme_len)?;
    let rest = trimmed.get(scheme_len..)?;
    let without_fragment = rest.split('#').next().unwrap_or("");
    let without_query = without_fragment.split('?').next().unwrap_or("");
    let authority_end = without_query.find('/').unwrap_or(without_query.len());
    let authority = without_query.get(..authority_end)?;
    let host = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    if host.is_empty() {
        return None;
    }
    let path = without_query.get(authority_end..)?;
    let shown = format!("{prefix}{host}{path}");
    let summary = single_line_summary(&shown);
    (!summary.is_empty()).then_some(summary)
}

fn redact_command_target(command: &str) -> String {
    if command.is_empty() {
        return String::new();
    }
    let mut output = Vec::new();
    let mut mask_next = false;
    for token in command.split(' ') {
        if mask_next {
            let bare = token.trim_matches(|character: char| character == '"' || character == '\'');
            if token.starts_with('-') {
                mask_next = false;
            } else if bare.eq_ignore_ascii_case("bearer") || bare.eq_ignore_ascii_case("basic") {
                output.push(token.to_owned());
                continue;
            } else {
                output.push(REDACTED_TARGET_VALUE.to_owned());
                mask_next = false;
                continue;
            }
        }
        if let Some((key, _)) = token.split_once('=') {
            if sensitive_key(key) {
                output.push(format!("{key}={}", REDACTED_TARGET_VALUE));
            } else {
                output.push(token.to_owned());
            }
            continue;
        }
        let trimmed = token.trim_matches(|character: char| {
            character == '"' || character == '\'' || character == ':'
        });
        let lower = trimmed.to_ascii_lowercase();
        if sensitive_key(trimmed) && (token.starts_with('-') || token.ends_with(':')) {
            output.push(token.to_owned());
            mask_next = true;
            continue;
        }
        if lower == "bearer" || lower == "basic" {
            output.push(token.to_owned());
            mask_next = true;
            continue;
        }
        output.push(token.to_owned());
    }
    output.join(" ")
}

fn sensitive_key(raw: &str) -> bool {
    let normalized = raw
        .trim_matches(|character: char| {
            !character.is_ascii_alphanumeric() && character != '-' && character != '_'
        })
        .trim_start_matches('-')
        .chars()
        .map(|character| {
            if character == '-' {
                '_'
            } else {
                character.to_ascii_lowercase()
            }
        })
        .collect::<String>();
    if normalized.is_empty() {
        return false;
    }
    let joined = normalized.replace('_', "");
    if joined.contains("apikey")
        || joined.contains("accesskey")
        || joined.contains("privatekey")
        || joined.contains("secretkey")
    {
        return true;
    }
    normalized.split('_').any(|part| {
        matches!(
            part,
            "password"
                | "passwd"
                | "secret"
                | "token"
                | "credential"
                | "credentials"
                | "authorization"
        )
    })
}

pub(crate) fn parse_patch(patch: &str) -> Vec<PatchEntry> {
    let mut files: Vec<PatchEntry> = Vec::new();
    for line in patch.lines() {
        if let Some(path) = line.strip_prefix("*** Add File: ") {
            files.push(PatchEntry {
                path: path.trim().to_owned(),
                change: PatchChange::Added,
                additions: 0,
                deletions: 0,
            });
            continue;
        }
        if let Some(path) = line.strip_prefix("*** Update File: ") {
            files.push(PatchEntry {
                path: path.trim().to_owned(),
                change: PatchChange::Updated,
                additions: 0,
                deletions: 0,
            });
            continue;
        }
        if let Some(path) = line.strip_prefix("*** Delete File: ") {
            files.push(PatchEntry {
                path: path.trim().to_owned(),
                change: PatchChange::Deleted,
                additions: 0,
                deletions: 0,
            });
            continue;
        }
        let Some(file) = files.last_mut() else {
            continue;
        };
        if line.starts_with('+') {
            file.additions = file.additions.saturating_add(1);
        } else if line.starts_with('-') {
            file.deletions = file.deletions.saturating_add(1);
        }
    }
    files
}

pub(crate) fn json_display(value: &Value) -> String {
    let mut out = String::new();
    write_json(value, 0, &mut out);
    out
}

fn write_json(value: &Value, depth: usize, out: &mut String) {
    let indent = depth.saturating_mul(2);
    match value {
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push_str("{\n");
            for (index, (key, value)) in map.iter().enumerate() {
                push_indent(out, indent + 2);
                out.push('"');
                out.push_str(key);
                out.push_str("\": ");
                write_json(value, depth + 1, out);
                if index + 1 < map.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            push_indent(out, indent);
            out.push('}');
        }
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (index, item) in items.iter().enumerate() {
                push_indent(out, indent + 2);
                write_json(item, depth + 1, out);
                if index + 1 < items.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            push_indent(out, indent);
            out.push(']');
        }
        Value::String(text) => {
            out.push('"');
            push_wrapped(out, text, indent + 2);
            out.push('"');
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => out.push_str(&value.to_string()),
    }
}

fn push_indent(out: &mut String, indent: usize) {
    for _ in 0..indent {
        out.push(' ');
    }
}

fn push_wrapped(out: &mut String, text: &str, indent: usize) {
    for (line_index, line) in text.split('\n').enumerate() {
        if line_index > 0 {
            out.push('\n');
            push_indent(out, indent);
        }
        let mut rest = line;
        while !rest.is_empty() {
            let cut = wrap_width(rest);
            out.push_str(rest[..cut].trim_end());
            rest = &rest[cut..];
            if !rest.is_empty() {
                out.push('\n');
                push_indent(out, indent);
            }
        }
    }
}

fn wrap_width(rest: &str) -> usize {
    let mut end = rest.len();
    for (count, (offset, _)) in rest.char_indices().enumerate() {
        if count == JSON_WRAP_COLUMNS {
            end = offset;
            break;
        }
    }
    if end >= rest.len() {
        return rest.len();
    }
    match rest[..end].rfind(' ') {
        Some(space) if space > 0 => space + 1,
        _ => end,
    }
}

#[cfg(test)]
mod tests {
    use app::{SkillEntry, ToolCallView, ToolStatus};
    use serde_json::json;

    use super::{
        CodeLanguage, PatchChange, SectionLabel, format_tool, json_display, markdown_preview,
        parse_patch, single_line_summary, split_command_result, truncate_preview,
        truncate_question,
    };

    fn catalog() -> Vec<SkillEntry> {
        vec![
            SkillEntry {
                name: "workflow".to_owned(),
                display_name: "Video production workflow".to_owned(),
                description: "From brief to delivery.".to_owned(),
                location: "builtin://skills/workflow/SKILL.md".to_owned(),
                disable_model_invocation: false,
            },
            SkillEntry {
                name: "asset-design".to_owned(),
                display_name: "Asset design".to_owned(),
                description: "Reusable project entities.".to_owned(),
                location: ".agents/skills/asset-design/SKILL.md".to_owned(),
                disable_model_invocation: false,
            },
        ]
    }

    fn tool(name: &str, arguments: serde_json::Value, result: Option<&str>) -> ToolCallView {
        ToolCallView {
            id: format!("call-{name}"),
            name: name.to_owned(),
            arguments,
            status: ToolStatus::Success,
            result: result.map(str::to_owned),
            question: None,
        }
    }

    #[test]
    fn json_display_keeps_string_line_breaks_unescaped() {
        let value =
            json!({ "content": "# Attitude\n\nThe user is calm.\n\n- one\n- two", "ok": true });
        let text = json_display(&value);
        assert!(text.contains("# Attitude\n"));
        assert!(text.contains("The user is calm."));
        assert!(!text.contains("\\n"));
        assert!(text.contains("\"ok\": true"));
    }

    #[test]
    fn json_display_wraps_long_strings() {
        let value = json!({ "path": "a".repeat(400) });
        let text = json_display(&value);
        assert!(text.lines().count() > 1);
        assert!(text.lines().all(|line| line.chars().count() <= 110));
    }

    #[test]
    fn truncates_after_the_line_limit() {
        let text = "line\n".repeat(500);
        let (preview, truncated) = truncate_preview(&text);
        assert!(truncated);
        assert_eq!(preview.matches('\n').count(), super::PREVIEW_MAX_LINES);
    }

    #[test]
    fn truncates_after_the_byte_limit_at_a_char_boundary() {
        let text = "中文内容".repeat(4_000);
        let (preview, truncated) = truncate_preview(&text);
        assert!(truncated);
        assert!(preview.len() <= super::PREVIEW_MAX_BYTES);
        assert!(preview.is_char_boundary(preview.len()));
    }

    #[test]
    fn parses_patch_file_headers_and_line_counts() {
        let files = parse_patch(
            "*** Begin Patch\n*** Add File: a.md\n+one\n+two\n*** Update File: b.md\n-old\n+new\n+more\n*** Delete File: c.md\n*** End Patch",
        );
        assert_eq!(files.len(), 3);
        assert_eq!(files[0].path, "a.md");
        assert_eq!(files[0].change, PatchChange::Added);
        assert_eq!(files[0].additions, 2);
        assert_eq!(files[1].change, PatchChange::Updated);
        assert_eq!(files[1].additions, 2);
        assert_eq!(files[1].deletions, 1);
        assert_eq!(files[2].change, PatchChange::Deleted);
    }

    #[test]
    fn skill_reads_resolve_names_and_descriptions_from_the_catalog() {
        let skills = catalog();
        let presentation = format_tool(
            &tool(
                "read_skill",
                json!({"names": ["workflow", "asset-design"]}),
                Some("{\"skills\":[],\"missing\":[]}"),
            ),
            &skills,
        );
        assert!(presentation.sections.is_empty());
        assert_eq!(presentation.skills.len(), 2);
        assert_eq!(presentation.skills[0].name, "workflow");
        assert_eq!(
            presentation.skills[0].display_name.as_deref(),
            Some("Video production workflow")
        );
        assert_eq!(
            presentation.skills[0].location.as_deref(),
            Some("builtin://skills/workflow/SKILL.md")
        );
        assert_eq!(
            presentation.skills[1].location.as_deref(),
            Some(".agents/skills/asset-design/SKILL.md")
        );
        assert!(presentation.skill_reference.is_none());
    }

    #[test]
    fn skill_reference_reads_keep_the_reference_path() {
        let presentation = format_tool(
            &tool(
                "read_skill",
                json!({"names": ["workflow"], "reference": "references/nodes.md"}),
                None,
            ),
            &catalog(),
        );
        assert_eq!(presentation.skills.len(), 1);
        assert_eq!(
            presentation.skill_reference.as_deref(),
            Some("references/nodes.md")
        );
    }

    #[test]
    fn unknown_skills_keep_the_raw_name_and_no_metadata() {
        let presentation = format_tool(
            &tool("read_skill", json!({"names": ["missing-skill"]}), None),
            &catalog(),
        );
        assert_eq!(presentation.skills.len(), 1);
        assert_eq!(presentation.skills[0].name, "missing-skill");
        assert!(presentation.skills[0].display_name.is_none());
        assert!(presentation.skills[0].location.is_none());
    }

    #[test]
    fn malformed_skill_arguments_do_not_panic() {
        let presentation = format_tool(
            &tool("read_skill", json!({"names": "workflow"}), None),
            &catalog(),
        );
        assert!(presentation.skills.is_empty());
    }

    #[test]
    fn a_preview_that_cuts_a_code_fence_closes_it() {
        let source = format!("```rust\n{}\n", "let value = 1;\n".repeat(2_000));
        let (preview, truncated) = markdown_preview(&source);
        assert!(truncated);
        assert!(preview.ends_with("\n```"));
        assert_eq!(preview.matches("```").count() % 2, 0);
    }

    #[test]
    fn parses_malformed_patches_without_panicking() {
        assert!(parse_patch("").is_empty());
        assert!(parse_patch("just some text\n*** Not A Header: x").is_empty());
        let files = parse_patch("*** Update File: a.md\n+one\nnot a diff line");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].additions, 1);
        assert_eq!(files[0].deletions, 0);
    }

    #[test]
    fn command_results_split_stdout_and_stderr() {
        let result = "exit_code: 2\nsandboxed: true\nstdout:\nhello\nstderr:\nboom";
        let presentation = format_tool(
            &tool(
                "exec_command",
                json!({"cmd": "echo hello", "workdir": "docs"}),
                Some(result),
            ),
            &[],
        );
        assert_eq!(presentation.exit_status.as_deref(), Some("2"));
        assert_eq!(presentation.sections.len(), 3);
        assert_eq!(presentation.sections[0].label, SectionLabel::Command);
        assert_eq!(presentation.sections[0].content, "echo hello");
        assert_eq!(presentation.sections[1].label, SectionLabel::Stdout);
        assert_eq!(presentation.sections[1].content, "hello");
        assert_eq!(presentation.sections[2].content, "boom");
        let markdown = presentation.body_markdown(false);
        assert!(markdown.contains("```text"));
    }

    #[test]
    fn single_line_summary_collapses_whitespace_and_trims_edges() {
        assert_eq!(
            single_line_summary(" \r\n\tfirst   line\nsecond\tpart  \r\n"),
            "first line second part"
        );
        assert_eq!(single_line_summary("\r\n\t  \n"), "");
        assert_eq!(single_line_summary(""), "");
        assert_eq!(
            single_line_summary("python3 -c \"\n\tprint(1)\n\""),
            "python3 -c \" print(1) \""
        );
    }

    #[test]
    fn multiline_commands_keep_a_single_line_target_and_full_command_section() {
        let command = "python3 -c \"\nfor i in [1, 5, 8]:\n    print(i)\n\"";
        for name in ["exec_command", "shell"] {
            let presentation = format_tool(&tool(name, json!({"cmd": command}), None), &[]);
            let target = presentation.target.as_deref().unwrap_or_default();
            assert!(!target.contains('\n'));
            assert!(!target.contains('\r'));
            assert_eq!(target, single_line_summary(command));
            assert_eq!(presentation.sections.len(), 1);
            assert_eq!(presentation.sections[0].label, SectionLabel::Command);
            assert_eq!(presentation.sections[0].language, CodeLanguage::Text);
            assert_eq!(presentation.sections[0].content, command);
            let markdown = presentation.body_markdown(false);
            assert!(markdown.contains(command));
        }
    }

    #[test]
    fn empty_command_omits_the_target_and_command_section() {
        for name in ["exec_command", "shell"] {
            let presentation = format_tool(&tool(name, json!({"cmd": " \r\n\t "}), None), &[]);
            assert_eq!(presentation.target, None);
            assert!(
                presentation
                    .sections
                    .iter()
                    .all(|section| section.label != SectionLabel::Command)
            );
        }
    }

    #[test]
    fn command_result_without_markers_stays_one_output_section() {
        let (status, stdout, stderr) = split_command_result("one\ntwo");
        assert_eq!(status, None);
        assert_eq!(stdout, "");
        assert_eq!(stderr, "");
        let presentation = format_tool(&tool("ls", json!({"path": "docs"}), Some("one\ntwo")), &[]);
        assert_eq!(presentation.target.as_deref(), Some("docs"));
        assert_eq!(presentation.sections[0].content, "one\ntwo");
    }

    #[test]
    fn known_tools_expose_safe_targets_and_unknown_tools_keep_none() {
        let read = format_tool(&tool("read", json!({"path": "entities/linxiao.xml"}), None), &[]);
        assert_eq!(read.target.as_deref(), Some("entities/linxiao.xml"));
        let edit = format_tool(&tool("edit", json!({"path": "docs/script.md"}), None), &[]);
        assert_eq!(edit.target.as_deref(), Some("docs/script.md"));
        let grep = format_tool(
            &tool("grep", json!({"pattern": "雨夜", "path": "docs"}), None),
            &[],
        );
        assert_eq!(grep.target.as_deref(), Some("雨夜"));
        let find = format_tool(
            &tool("find", json!({"pattern": "shot", "path": "nodes"}), None),
            &[],
        );
        assert_eq!(find.target.as_deref(), Some("shot"));
        let find_all = format_tool(
            &tool("find", json!({"pattern": "*", "path": "nodes"}), None),
            &[],
        );
        assert_eq!(find_all.target.as_deref(), Some("nodes"));
        let search = format_tool(&tool("web_search", json!({"query": "openflow docs"}), None), &[]);
        assert_eq!(search.target.as_deref(), Some("openflow docs"));
        let fetch = format_tool(
            &tool(
                "web_fetch",
                json!({"url": "https://user:pass@example.com/a/b?token=secret#part"}),
                None,
            ),
            &[],
        );
        assert_eq!(fetch.target.as_deref(), Some("https://example.com/a/b"));
        let local = format_tool(
            &tool("web_fetch", json!({"url": "file:///etc/passwd"}), None),
            &[],
        );
        assert_eq!(local.target, None);
        let browser = format_tool(
            &tool("browser", json!({"action": "navigate", "url": "https://example.com/p?q=1"}), None),
            &[],
        );
        assert_eq!(browser.target.as_deref(), Some("https://example.com/p"));
        let browser_snapshot = format_tool(&tool("browser", json!({"action": "snapshot"}), None), &[]);
        assert_eq!(browser_snapshot.target, None);
        let spawn = format_tool(
            &tool("spawn_agent", json!({"task": "Review the shots", "name": "review"}), None),
            &[],
        );
        assert_eq!(spawn.target.as_deref(), Some("review"));
        let spawn_team = format_tool(
            &tool("spawn_agent", json!({"task": "Review the shots", "team": "story"}), None),
            &[],
        );
        assert_eq!(spawn_team.target.as_deref(), Some("story"));
        let spawn_task_only = format_tool(
            &tool("spawn_agent", json!({"task": "Review the shots"}), None),
            &[],
        );
        assert_eq!(spawn_task_only.target, None);
        let wait = format_tool(
            &tool("wait_agent", json!({"targets": ["a.jsonl", "b.jsonl"]}), None),
            &[],
        );
        assert_eq!(wait.target.as_deref(), Some("a.jsonl, b.jsonl"));
        let report = format_tool(&tool("report", json!({"content": "secret"}), None), &[]);
        assert_eq!(report.target, None);
        let plan = format_tool(
            &tool("update_plan", json!({"plan": [{"step": "x", "status": "pending"}]}), None),
            &[],
        );
        assert_eq!(plan.target, None);
        let unknown = format_tool(
            &tool("custom_tool", json!({"path": "secret.txt"}), Some("{\"ok\": true}")),
            &[],
        );
        assert_eq!(unknown.target, None);
    }

    #[test]
    fn command_targets_redact_credentials_while_details_keep_the_raw_command() {
        let command = "curl -H \"Authorization: Bearer sk-secret\" --token top-secret https://example.com";
        let presentation = format_tool(
            &tool("exec_command", json!({"cmd": command}), None),
            &[],
        );
        let target = presentation.target.as_deref().unwrap_or_default();
        assert!(!target.contains("sk-secret"));
        assert!(!target.contains("top-secret"));
        assert!(target.contains("•"));
        assert_eq!(
            presentation.sections[0].content,
            command
        );
        let env = format_tool(
            &tool(
                "shell",
                json!({"cmd": "export OPENAI_API_KEY=sk-env-secret && echo ok"}),
                None,
            ),
            &[],
        );
        let env_target = env.target.as_deref().unwrap_or_default();
        assert!(!env_target.contains("sk-env-secret"));
        assert!(env_target.contains("OPENAI_API_KEY=•"));
        let normal = format_tool(
            &tool("shell", json!({"cmd": "git commit -m \"fix token refresh\""}), None),
            &[],
        );
        assert_eq!(
            normal.target.as_deref(),
            Some("git commit -m \"fix token refresh\"")
        );
    }

    #[test]
    fn previews_fold_after_twelve_lines_until_show_more() {
        let text = "line\n".repeat(super::PREVIEW_MAX_LINES + 1);
        let (preview, truncated) = truncate_preview(&text);
        assert!(truncated);
        assert_eq!(preview.matches('\n').count(), super::PREVIEW_MAX_LINES);
        let short = "line\n".repeat(super::PREVIEW_MAX_LINES - 1);
        let (preview, truncated) = truncate_preview(&short);
        assert!(!truncated);
        assert_eq!(preview, short);
    }

    #[test]
    fn command_target_trims_whitespace_and_crlf_while_section_keeps_full_command() {
        let command = "  echo hello  \r\n";
        let presentation = format_tool(&tool("exec_command", json!({"cmd": command}), None), &[]);
        assert_eq!(presentation.target.as_deref(), Some("echo hello"));
        assert_eq!(presentation.sections.len(), 1);
        assert_eq!(presentation.sections[0].label, SectionLabel::Command);
        assert_eq!(presentation.sections[0].content, command);
    }

    #[test]
    fn commands_without_markers_keep_command_and_output_sections() {
        for name in ["exec_command", "shell"] {
            let presentation = format_tool(
                &tool(name, json!({"cmd": "echo hello"}), Some("one\ntwo")),
                &[],
            );
            assert_eq!(presentation.sections.len(), 2);
            assert_eq!(presentation.sections[0].label, SectionLabel::Command);
            assert_eq!(presentation.sections[1].label, SectionLabel::Output);
            assert_eq!(presentation.sections[1].content, "one\ntwo");
        }
    }

    #[test]
    fn failed_commands_keep_command_section_without_repeating_error_output() {
        for name in ["exec_command", "shell"] {
            let mut failed = tool(name, json!({"cmd": "boom"}), Some("boom"));
            failed.status = ToolStatus::Error;
            let presentation = format_tool(&failed, &[]);
            assert_eq!(presentation.error.as_deref(), Some("boom"));
            assert_eq!(presentation.sections.len(), 1);
            assert_eq!(presentation.sections[0].label, SectionLabel::Command);
            assert_eq!(presentation.sections[0].content, "boom");
        }
    }

    #[test]
    fn unknown_tools_keep_arguments_and_result_separate() {
        let presentation = format_tool(
            &tool(
                "custom_tool",
                json!({"path": "a.md"}),
                Some("{\"ok\": true}"),
            ),
            &[],
        );
        assert_eq!(presentation.sections.len(), 2);
        assert_eq!(
            presentation.sections[0].label,
            super::SectionLabel::Arguments
        );
        assert_eq!(presentation.sections[1].language, CodeLanguage::Json);
    }

    #[test]
    fn failed_tool_cards_show_the_error_once_and_keep_distinct_output() {
        let mut duplicate = tool(
            "read",
            json!({"path": "scripts/ep1.md"}),
            Some("tool arguments are invalid: path"),
        );
        duplicate.status = ToolStatus::Error;
        let presentation = format_tool(&duplicate, &[]);
        assert_eq!(
            presentation.error.as_deref(),
            Some("tool arguments are invalid: path")
        );
        assert_eq!(presentation.sections.len(), 1);
        assert_eq!(
            presentation.sections[0].label,
            super::SectionLabel::Arguments
        );
        let markdown = presentation.body_markdown(false);
        let card_text = format!(
            "{} {markdown}",
            presentation.error.as_deref().unwrap_or_default()
        );
        assert_eq!(card_text.matches("tool arguments are invalid: path").count(), 1);

        let mut distinct = tool(
            "exec_command",
            json!({"cmd": "echo hello"}),
            Some("exit_code: 2\nstdout:\nhello\nstderr:\nboom"),
        );
        distinct.status = ToolStatus::Error;
        let presentation = format_tool(&distinct, &[]);
        assert!(
            presentation
                .sections
                .iter()
                .any(|section| section.content == "hello")
        );
        assert!(presentation.body_markdown(false).contains("hello"));

        let mut detailed = tool("custom_tool", json!({ "path": "a.md" }), Some("{\"ok\": true}"));
        detailed.status = ToolStatus::Error;
        let presentation = format_tool(&detailed, &[]);
        assert!(
            presentation
                .sections
                .iter()
                .any(|section| section.label == super::SectionLabel::Result),
            "a result that differs from the error stays visible"
        );

        let mut duplicate_output = tool("ls", json!({ "path": "." }), Some("permission denied"));
        duplicate_output.status = ToolStatus::Error;
        let presentation = format_tool(&duplicate_output, &[]);
        assert!(
            presentation
                .sections
                .iter()
                .all(|section| section.label != super::SectionLabel::Output),
            "an output that only repeats the error is dropped"
        );
    }

    #[test]
    fn nested_backticks_use_a_longer_fence() {
        let content = "```rust\nlet value = 1;\n```";
        let presentation = format_tool(&tool("custom_tool", json!({}), Some(content)), &[]);
        let markdown = presentation.body_markdown(false);
        assert!(markdown.contains("````text"));
        assert!(markdown.contains(content));
    }

    #[test]
    fn structured_request_input_summarizes_questions_and_answers() {
        let _locale = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let arguments = json!({
            "question": "Confirm the look",
            "questions": [
                {"id": "look", "header": "Look", "question": "Which look?", "type": "choice", "options": [{"label": "Rain coat"}, {"label": "Robe"}]},
                {"id": "notes", "header": "Notes", "question": "Anything else?", "type": "text"}
            ]
        });
        let result = json!({
            "status": "answered",
            "answers": [
                {"id": "look", "header": "Look", "question": "Which look?", "selected": ["Rain coat"], "text": null, "custom": "Hood", "note": "Keep the collar"},
                {"id": "notes", "header": "Notes", "question": "Anything else?", "selected": [], "text": "Bring fog", "custom": null, "note": null}
            ]
        })
        .to_string();
        let presentation = format_tool(
            &tool("requestInput", arguments, Some(result.as_str())),
            &[],
        );
        assert_eq!(presentation.summary.as_deref(), Some("Asked 2 questions"));
        assert_eq!(presentation.target.as_deref(), Some("Look"));
        assert_eq!(presentation.asked_questions.len(), 2);
        assert_eq!(
            presentation.asked_questions[0].selected,
            vec!["Rain coat".to_owned()]
        );
        assert_eq!(presentation.asked_questions[0].custom.as_deref(), Some("Hood"));
        assert_eq!(
            presentation.asked_questions[0].note.as_deref(),
            Some("Keep the collar")
        );
        assert_eq!(presentation.asked_questions[1].text.as_deref(), Some("Bring fog"));
    }

    #[test]
    fn skipped_request_input_marks_each_question_skipped() {
        let _locale = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let arguments = json!({
            "question": "Confirm the look",
            "questions": [
                {"id": "look", "header": "Look", "question": "Which look?", "type": "choice", "options": [{"label": "Rain coat"}, {"label": "Robe"}]}
            ]
        });
        let result = "{\"status\":\"skipped\"}\nNever treat an unanswered question or silence as agreement.";
        let presentation = format_tool(
            &tool("requestInput", arguments, Some(result)),
            &[],
        );
        assert_eq!(presentation.summary.as_deref(), Some("Asked 1 question"));
        assert_eq!(presentation.target.as_deref(), Some("Look"));
        assert_eq!(presentation.asked_questions.len(), 1);
        assert!(presentation.asked_questions[0].skipped);
    }

    #[test]
    fn legacy_request_input_uses_the_truncated_question_and_raw_fallback() {
        let _locale = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let question = "Describe the rain on the inn door and the lantern light in one sentence";
        let result = json!({
            "status": "answered",
            "answers": [{
                "id": "answer",
                "header": "",
                "question": question,
                "selected": [],
                "text": "Rain on the door",
                "custom": null,
                "note": null
            }]
        })
        .to_string();
        let presentation = format_tool(
            &tool(
                "requestInput",
                json!({"question": question}),
                Some(result.as_str()),
            ),
            &[],
        );
        let expected = truncate_question(question, super::LEGACY_QUESTION_SUMMARY_CHARS);
        assert_eq!(presentation.summary.as_deref(), Some(expected.as_str()));
        assert_eq!(presentation.target, None);
        assert_eq!(
            presentation.asked_questions[0].text.as_deref(),
            Some("Rain on the door")
        );

        let old = format_tool(
            &tool("requestInput", json!({"question": "Old"}), Some("调用方回答：{}")),
            &[],
        );
        assert_eq!(old.summary, None);
        assert!(old.asked_questions.is_empty());
        assert!(!old.sections.is_empty());
    }
}
