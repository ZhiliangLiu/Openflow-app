use app::{ToolCallView, ToolStatus};
use rust_i18n::t;
use serde_json::Value;

pub(crate) const PREVIEW_MAX_BYTES: usize = 8_192;
pub(crate) const PREVIEW_MAX_LINES: usize = 200;
const JSON_WRAP_COLUMNS: usize = 96;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SectionLabel {
    Content,
    Arguments,
    Result,
    Output,
    Stdout,
    Stderr,
    Diff,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CodeLanguage {
    Markdown,
    Json,
    Text,
    Diff,
}

impl CodeLanguage {
    fn fence_tag(self) -> &'static str {
        match self {
            Self::Markdown => "",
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
    pub title: Option<String>,
    pub subtitle: Option<String>,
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
            title: None,
            subtitle: None,
            content,
            preview,
            truncated,
        }
    }

    fn titled(
        label: SectionLabel,
        language: CodeLanguage,
        title: String,
        subtitle: Option<String>,
        content: String,
    ) -> Self {
        let mut section = Self::new(label, language, content);
        section.title = Some(title);
        section.subtitle = subtitle;
        section
    }

    fn text(&self, full: bool) -> &str {
        if full || !self.truncated {
            &self.content
        } else {
            &self.preview
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToolPresentation {
    pub target: Option<String>,
    pub files: Vec<PatchEntry>,
    pub exit_status: Option<String>,
    pub missing: Vec<String>,
    pub sections: Vec<ToolSection>,
    pub error: Option<String>,
}

impl ToolPresentation {
    fn empty() -> Self {
        Self {
            target: None,
            files: Vec::new(),
            exit_status: None,
            missing: Vec::new(),
            sections: Vec::new(),
            error: None,
        }
    }

    pub fn truncated(&self) -> bool {
        self.sections.iter().any(|section| section.truncated)
    }

    pub fn body_markdown(&self, full: bool) -> String {
        let mut markdown = String::new();
        if let Some(error) = self.error.as_ref() {
            push_block(&mut markdown, &t!("agent.tool.error").to_string());
            markdown.push('\n');
            markdown.push_str(error.trim());
            markdown.push_str("\n\n");
        }
        if !self.files.is_empty() {
            push_block(&mut markdown, &t!("agent.tool.files").to_string());
            markdown.push('\n');
            for file in &self.files {
                markdown.push_str("- `");
                markdown.push_str(&file.path);
                markdown.push_str("` · ");
                markdown.push_str(change_label(file.change));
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
            markdown.push_str(&t!("agent.tool.exit_status", status = status.as_str()).to_string());
            markdown.push_str("\n\n");
        }
        if !self.missing.is_empty() {
            markdown.push_str(&format!(
                "{}: {}\n\n",
                t!("agent.tool.missing"),
                self.missing.join(", ")
            ));
        }
        for section in &self.sections {
            if let Some(title) = section.title.as_ref() {
                markdown.push_str("### ");
                markdown.push_str(title);
                markdown.push('\n');
            }
            if let Some(subtitle) = section.subtitle.as_ref() {
                markdown.push_str("`");
                markdown.push_str(subtitle);
                markdown.push_str("`\n\n");
            }
            if section.title.is_none() {
                push_block(&mut markdown, &section_label(section.label));
                markdown.push('\n');
            }
            if section.language == CodeLanguage::Markdown {
                markdown.push_str(section.text(full));
            } else {
                let fence = fence_for(section.text(full));
                markdown.push_str(&fence);
                markdown.push_str(section.language.fence_tag());
                markdown.push('\n');
                markdown.push_str(section.text(full));
                if !section.text(full).ends_with('\n') {
                    markdown.push('\n');
                }
                markdown.push_str(&fence);
            }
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
    }
}

fn fence_for(content: &str) -> String {
    let longest = content
        .split('\n')
        .flat_map(|line| line.split(|ch| ch != '`'))
        .map(str::len)
        .max()
        .unwrap_or(0);
    "`".repeat((longest + 1).max(3))
}

pub(crate) fn truncate_preview(text: &str) -> (String, bool) {
    if text.len() <= PREVIEW_MAX_BYTES && text.matches('\n').count() < PREVIEW_MAX_LINES {
        return (text.to_owned(), false);
    }
    let mut end = 0;
    let mut lines = 0;
    for (offset, ch) in text.char_indices() {
        if offset >= PREVIEW_MAX_BYTES || (lines >= PREVIEW_MAX_LINES && ch == '\n') {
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

pub(crate) fn format_tool(tool: &ToolCallView) -> ToolPresentation {
    let mut presentation = match tool.name.as_str() {
        "read_skill" => skill_presentation(tool),
        "exec_command" | "write_stdin" | "ls" | "shell" => command_presentation(tool),
        "apply_patch" | "write" => patch_presentation(tool),
        _ => generic_presentation(tool),
    };
    if matches!(tool.status, ToolStatus::Error | ToolStatus::Interrupted) {
        presentation.error = tool
            .result
            .as_deref()
            .map(str::trim)
            .filter(|result| !result.is_empty())
            .map(str::to_owned);
    }
    presentation
}

fn skill_presentation(tool: &ToolCallView) -> ToolPresentation {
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
    if !names.is_empty() {
        presentation.target = Some(names.join(", "));
    }
    let reference = tool
        .arguments
        .get("reference")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty());
    let Some(result) = tool.result.as_deref() else {
        return presentation;
    };
    let Ok(payload) = serde_json::from_str::<Value>(result) else {
        presentation.sections.push(ToolSection::new(
            SectionLabel::Result,
            CodeLanguage::Text,
            result.to_owned(),
        ));
        return presentation;
    };
    if let Some(skills) = payload.get("skills").and_then(Value::as_array) {
        for skill in skills {
            let name = skill
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let location = skill
                .get("location")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let content = skill
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let subtitle = match (location, reference) {
                (Some(location), Some(reference)) => Some(format!("{location} · {reference}")),
                (Some(location), None) => Some(location),
                (None, Some(reference)) => Some(reference.to_owned()),
                (None, None) => None,
            };
            presentation.sections.push(ToolSection::titled(
                SectionLabel::Content,
                CodeLanguage::Markdown,
                name,
                subtitle,
                content,
            ));
        }
    }
    if let Some(missing) = payload.get("missing").and_then(Value::as_array) {
        presentation.missing = missing
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
    }
    presentation
}

fn command_presentation(tool: &ToolCallView) -> ToolPresentation {
    let mut presentation = ToolPresentation::empty();
    let command = match tool.name.as_str() {
        "ls" => {
            let path = tool
                .arguments
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or(".");
            format!("ls {path}")
        }
        "write_stdin" => {
            let session = tool
                .arguments
                .get("session_id")
                .and_then(Value::as_str)
                .unwrap_or_default();
            format!("write_stdin {session}")
        }
        _ => command_line(&tool.arguments),
    };
    presentation.target = Some(command);
    let Some(result) = tool.result.as_deref() else {
        return presentation;
    };
    let (status, stdout, stderr) = split_command_result(result);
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
    if presentation.sections.is_empty()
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
            .map(|file| file.path.clone())
            .or_else(|| Some(t!("agent.tool.name.apply_patch").to_string()));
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
        presentation.target = Some(path.clone());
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
    let mut count = 0;
    let mut end = rest.len();
    for (offset, _) in rest.char_indices() {
        if count == JSON_WRAP_COLUMNS {
            end = offset;
            break;
        }
        count += 1;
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
    use app::{ToolCallView, ToolStatus};
    use serde_json::json;

    use super::{
        CodeLanguage, PatchChange, format_tool, json_display, parse_patch, split_command_result,
        truncate_preview,
    };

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
    fn skill_results_list_each_skill_with_markdown_content() {
        let result = json!({
            "skills": [{
                "name": "workflow",
                "scope": "builtin",
                "location": "builtin/workflow",
                "content": "# Workflow\n\nStep one."
            }],
            "missing": ["nope"]
        })
        .to_string();
        let presentation = format_tool(&tool(
            "read_skill",
            json!({"names": ["workflow"]}),
            Some(&result),
        ));
        assert_eq!(presentation.sections.len(), 1);
        assert_eq!(presentation.sections[0].language, CodeLanguage::Markdown);
        assert!(presentation.sections[0].content.contains("# Workflow"));
        assert_eq!(presentation.missing, vec!["nope".to_owned()]);
        let markdown = presentation.body_markdown(false);
        assert!(markdown.contains("### workflow"));
        assert!(markdown.contains("# Workflow"));
        assert!(!markdown.contains("```"));
    }

    #[test]
    fn command_results_split_stdout_and_stderr() {
        let result = "exit_code: 2\nsandboxed: true\nstdout:\nhello\nstderr:\nboom";
        let presentation = format_tool(&tool(
            "exec_command",
            json!({"cmd": "echo hello", "workdir": "docs"}),
            Some(result),
        ));
        assert_eq!(presentation.exit_status.as_deref(), Some("2"));
        assert_eq!(presentation.sections.len(), 2);
        assert_eq!(presentation.sections[0].label, super::SectionLabel::Stdout);
        assert_eq!(presentation.sections[0].content, "hello");
        assert_eq!(presentation.sections[1].content, "boom");
        let markdown = presentation.body_markdown(false);
        assert!(markdown.contains("```text"));
    }

    #[test]
    fn command_result_without_markers_stays_one_output_section() {
        let (status, stdout, stderr) = split_command_result("one\ntwo");
        assert_eq!(status, None);
        assert_eq!(stdout, "");
        assert_eq!(stderr, "");
        let presentation = format_tool(&tool("ls", json!({"path": "docs"}), Some("one\ntwo")));
        assert_eq!(presentation.target.as_deref(), Some("ls docs"));
        assert_eq!(presentation.sections[0].content, "one\ntwo");
    }

    #[test]
    fn unknown_tools_keep_arguments_and_result_separate() {
        let presentation = format_tool(&tool(
            "custom_tool",
            json!({"path": "a.md"}),
            Some("{\"ok\": true}"),
        ));
        assert_eq!(presentation.sections.len(), 2);
        assert_eq!(
            presentation.sections[0].label,
            super::SectionLabel::Arguments
        );
        assert_eq!(presentation.sections[1].language, CodeLanguage::Json);
    }

    #[test]
    fn failed_tools_surface_the_error_first() {
        let mut call = tool(
            "write",
            json!({"path": "a.md", "expectedRevision": "rev"}),
            Some("app.file_too_large"),
        );
        call.status = ToolStatus::Error;
        let presentation = format_tool(&call);
        assert_eq!(presentation.error.as_deref(), Some("app.file_too_large"));
        let markdown = presentation.body_markdown(false);
        assert!(markdown.starts_with("**Failed**") || markdown.starts_with("**失败**"));
    }

    #[test]
    fn nested_backticks_use_a_longer_fence() {
        let content = "```rust\nlet value = 1;\n```";
        let presentation = format_tool(&tool("custom_tool", json!({}), Some(content)));
        let markdown = presentation.body_markdown(false);
        assert!(markdown.contains("````text"));
        assert!(markdown.contains(content));
    }
}
