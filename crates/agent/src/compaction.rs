use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::context::{pruned_tool_result_text, text_units};
use crate::session::SessionEntry;

pub(crate) const SYSTEM_PROMPT: &str = "You compress a coding-assistant conversation into a structured handoff summary that the same assistant will use to continue the work. Write in the user's language, matching the conversation's language and script. Output only the summary.";
pub(crate) const DEFAULT_INSTRUCTIONS: &str = "Write the summary with exactly these sections. Keep the English headings and write the content in the user's language:
## Goal
## Constraints & Preferences
## Progress
### Done
### In Progress
### Blocked
## Key Decisions
## Next Steps
## Critical Context

Rules: merge the previous summary with the new information; keep exact identifiers, file paths, commands, error messages, IDs and numbers; record each decision with its reason; drop resolved dead ends unless they constrain future work; never invent progress; do not write Files or Recent User Messages sections, they are added automatically.";
pub(crate) const MAX_SUMMARY_CHUNKS: usize = 6;

const MAX_TOOL_ARGUMENT_CHARS: usize = 500;
const MAX_TOOL_RESULT_CHARS: usize = 2_000;
const MAX_FILE_ENTRIES: usize = 100;
const MAX_RECENT_USER_MESSAGE_TOKENS: u64 = 1_500;
const MAX_RECENT_USER_TOTAL_TOKENS: u64 = 6_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FileChanges {
    pub(crate) read: Vec<String>,
    pub(crate) modified: Vec<String>,
}

impl FileChanges {
    pub(crate) fn render(&self) -> Option<String> {
        let mut lines = Vec::new();
        if !self.read.is_empty() {
            lines.push(format!("Read: {}", self.read.join(", ")));
        }
        if !self.modified.is_empty() {
            lines.push(format!("Modified: {}", self.modified.join(", ")));
        }
        if lines.is_empty() {
            None
        } else {
            Some(lines.join("\n"))
        }
    }
}

pub(crate) fn text_tokens(text: &str) -> u64 {
    text_units(text).div_ceil(4)
}

pub(crate) fn summary_prompt(
    previous: Option<&str>,
    transcript: &str,
    instructions: Option<&str>,
) -> String {
    let mut prompt =
        String::from("Update the context summary using the conversation excerpt below.\n\n");
    if let Some(previous) = previous.map(str::trim).filter(|text| !text.is_empty()) {
        prompt.push_str("<previous-summary>\n");
        prompt.push_str(previous);
        prompt.push_str("\n</previous-summary>\n\n");
    }
    prompt.push_str("<conversation>\n");
    prompt.push_str(transcript.trim_end());
    prompt.push_str("\n</conversation>\n\n");
    prompt.push_str(DEFAULT_INSTRUCTIONS);
    if let Some(instructions) = instructions.map(str::trim).filter(|text| !text.is_empty()) {
        prompt.push_str("\n\nAdditional focus from the user: ");
        prompt.push_str(instructions);
    }
    prompt
}

pub(crate) fn prompt_tokens(previous: Option<&str>, instructions: Option<&str>) -> u64 {
    text_tokens(SYSTEM_PROMPT) + text_tokens(&summary_prompt(previous, "", instructions))
}

pub(crate) fn serialize_entries(
    entries: &[&SessionEntry],
    pruned: &HashSet<String>,
) -> Vec<String> {
    let mut lines = Vec::new();
    for entry in entries {
        if entry.entry_type == "compaction" {
            continue;
        }
        if entry.entry_type == "custom_message" {
            let visible = entry
                .data()
                .and_then(|data| data.get("display"))
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let text = entry.text_content();
            let text = text.trim();
            if visible && !text.is_empty() {
                lines.push(format!("[Context]: {text}"));
            }
            continue;
        }
        match entry.role() {
            Some("user") => serialize_user_entry(entry, &mut lines),
            Some("assistant") => serialize_assistant_entry(entry, &mut lines),
            Some("toolResult") => serialize_tool_result(entry, pruned, &mut lines),
            _ => {}
        }
    }
    lines
}

fn serialize_user_entry(entry: &SessionEntry, lines: &mut Vec<String>) {
    let Some(content) = entry.content() else {
        return;
    };
    match content {
        Value::String(text) => push_entry(lines, "User", text),
        Value::Array(parts) => {
            for part in parts {
                if part.get("openflowImage").is_some() {
                    lines.push("[User]: [image]".to_owned());
                    continue;
                }
                match part.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        if let Some(text) = part.get("text").and_then(Value::as_str) {
                            push_entry(lines, "User", text);
                        }
                    }
                    Some("image") => lines.push("[User]: [image]".to_owned()),
                    Some("video") => lines.push("[User]: [video]".to_owned()),
                    Some("document") => lines.push("[User]: [document]".to_owned()),
                    Some(_) | None => {}
                }
            }
        }
        _ => {}
    }
}

fn serialize_assistant_entry(entry: &SessionEntry, lines: &mut Vec<String>) {
    let Some(content) = entry.content() else {
        return;
    };
    match content {
        Value::String(text) => push_entry(lines, "Assistant", text),
        Value::Array(parts) => {
            for part in parts {
                match part.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        if let Some(text) = part.get("text").and_then(Value::as_str) {
                            push_entry(lines, "Assistant", text);
                        }
                    }
                    Some("toolCall") => {
                        let name = part.get("name").and_then(Value::as_str).unwrap_or("tool");
                        let arguments = part.get("arguments").cloned().unwrap_or(Value::Null);
                        let arguments = omit_tail(&arguments.to_string(), MAX_TOOL_ARGUMENT_CHARS);
                        lines.push(format!("[Assistant tool call] {name}({arguments})"));
                    }
                    Some("image") => lines.push("[Assistant]: [image]".to_owned()),
                    Some("video") => lines.push("[Assistant]: [video]".to_owned()),
                    Some("document") => lines.push("[Assistant]: [document]".to_owned()),
                    Some(_) | None => {}
                }
            }
        }
        _ => {}
    }
}

fn serialize_tool_result(entry: &SessionEntry, pruned: &HashSet<String>, lines: &mut Vec<String>) {
    let message = entry.message();
    let name = message
        .and_then(|message| message.get("toolName"))
        .and_then(Value::as_str)
        .unwrap_or("tool");
    let failed = message
        .and_then(|message| message.get("isError"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let text = if pruned.contains(&entry.id) {
        pruned_tool_result_text(entry)
    } else {
        entry.text_content()
    };
    let text = omit_tail(text.trim(), MAX_TOOL_RESULT_CHARS);
    if text.is_empty() {
        return;
    }
    if failed {
        lines.push(format!("[Tool result {name}, failed]: {text}"));
    } else {
        lines.push(format!("[Tool result {name}]: {text}"));
    }
}

fn push_entry(lines: &mut Vec<String>, role: &str, text: &str) {
    let text = text.trim();
    if !text.is_empty() {
        lines.push(format!("[{role}]: {text}"));
    }
}

pub(crate) fn file_changes(entries: &[&SessionEntry], previous: Option<&Value>) -> FileChanges {
    let mut changes = FileChanges::default();
    if let Some(previous) = previous {
        changes.read.extend(path_list(previous.get("readFiles")));
        changes
            .modified
            .extend(path_list(previous.get("modifiedFiles")));
    }
    let mut calls: Vec<(&str, &str, &Value)> = Vec::new();
    let mut results: HashMap<&str, &SessionEntry> = HashMap::new();
    for entry in entries {
        if entry.role() == Some("toolResult")
            && let Some(id) = entry
                .message()
                .and_then(|message| message.get("toolCallId"))
                .and_then(Value::as_str)
        {
            results.insert(id, entry);
        }
        if entry.role() == Some("assistant")
            && let Some(content) = entry.content().and_then(Value::as_array)
        {
            for part in content {
                if part.get("type").and_then(Value::as_str) != Some("toolCall") {
                    continue;
                }
                let Some(id) = part.get("id").and_then(Value::as_str) else {
                    continue;
                };
                let name = part.get("name").and_then(Value::as_str).unwrap_or_default();
                let arguments = part.get("arguments").unwrap_or(&Value::Null);
                calls.push((id, name, arguments));
            }
        }
    }
    for (id, name, arguments) in calls {
        let Some(result) = results.get(id) else {
            continue;
        };
        let failed = result
            .message()
            .and_then(|message| message.get("isError"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if failed {
            continue;
        }
        let details = result.details();
        changes
            .modified
            .extend(modified_paths(name, arguments, details));
        changes.read.extend(read_paths(name, arguments));
    }
    deduplicate(&mut changes.read);
    deduplicate(&mut changes.modified);
    changes.read.retain(|path| !changes.modified.contains(path));
    changes.read.truncate(MAX_FILE_ENTRIES);
    changes.modified.truncate(MAX_FILE_ENTRIES);
    changes
}

fn modified_paths(name: &str, arguments: &Value, details: Option<&Value>) -> Vec<String> {
    let mut paths = Vec::new();
    if let Some(details) = details {
        paths.extend(path_list(details.get("files")));
        paths.extend(path_list(details.get("published")));
    }
    if matches!(name, "write" | "edit")
        && let Some(path) = arguments.get("path").and_then(Value::as_str)
    {
        paths.push(path.to_owned());
    }
    if name == "teamResources"
        && arguments.get("action").and_then(Value::as_str) == Some("write")
        && let Some(path) = arguments.get("path").and_then(Value::as_str)
    {
        paths.push(path.to_owned());
    }
    paths
}

fn read_paths(name: &str, arguments: &Value) -> Vec<String> {
    let path = arguments.get("path").and_then(Value::as_str);
    match name {
        "read" | "view_image" => path.map(str::to_owned).into_iter().collect(),
        "teamResources" if arguments.get("action").and_then(Value::as_str) == Some("read") => {
            path.map(str::to_owned).into_iter().collect()
        }
        _ => Vec::new(),
    }
}

fn path_list(value: Option<&Value>) -> Vec<String> {
    let Some(items) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| match item {
            Value::String(path) => Some(path.clone()),
            Value::Object(object) => object
                .get("path")
                .and_then(Value::as_str)
                .map(str::to_owned),
            _ => None,
        })
        .collect()
}

fn deduplicate(paths: &mut Vec<String>) {
    let mut seen = HashSet::new();
    paths.retain(|path| !path.trim().is_empty() && seen.insert(path.clone()));
}

pub(crate) fn recent_user_messages(entries: &[&SessionEntry]) -> String {
    let mut selected = Vec::new();
    let mut total = 0u64;
    for entry in entries.iter().rev() {
        if entry.role() != Some("user") {
            continue;
        }
        let text = entry.text_content();
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let text = if text_tokens(text) > MAX_RECENT_USER_MESSAGE_TOKENS {
            truncate_to_tokens(text, MAX_RECENT_USER_MESSAGE_TOKENS)
        } else {
            text.to_owned()
        };
        let tokens = text_tokens(&text);
        if total.saturating_add(tokens) > MAX_RECENT_USER_TOTAL_TOKENS {
            break;
        }
        total = total.saturating_add(tokens);
        selected.push(text);
    }
    selected.reverse();
    selected
        .iter()
        .map(|text| {
            text.lines()
                .map(|line| format!("> {line}"))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub(crate) fn final_summary(
    model_summary: &str,
    files: &FileChanges,
    recent_user_messages: &str,
) -> String {
    let mut summary = model_summary.trim().to_owned();
    if let Some(files) = files.render() {
        summary.push_str("\n\n## Files\n");
        summary.push_str(&files);
    }
    if !recent_user_messages.trim().is_empty() {
        summary.push_str("\n\n## Recent User Messages (verbatim, from compacted history)\n");
        summary.push_str(recent_user_messages.trim());
    }
    summary
}

pub(crate) fn chunk_capacity(input_cap: u64, previous_summary: &str, summary_out: u64) -> u64 {
    input_cap.saturating_sub(text_tokens(previous_summary).max(summary_out))
}

pub(crate) fn pack_chunks(lines: &[String], capacity: u64) -> Vec<String> {
    let mut chunks = pack_all(lines, capacity);
    if chunks.len() > MAX_SUMMARY_CHUNKS {
        let dropped: usize = chunks
            .drain(..chunks.len() - MAX_SUMMARY_CHUNKS)
            .map(|(_, count)| count)
            .sum();
        if let Some((text, _)) = chunks.first_mut() {
            text.insert_str(0, &format!("[{dropped} earlier entries omitted]\n"));
        }
    }
    chunks.into_iter().map(|(text, _)| text).collect()
}

fn pack_all(lines: &[String], capacity: u64) -> Vec<(String, usize)> {
    if capacity == 0 {
        return Vec::new();
    }
    let mut chunks: Vec<(String, usize)> = Vec::new();
    let mut current = String::new();
    let mut current_tokens = 0u64;
    let mut current_lines = 0usize;
    for line in lines {
        let line = line.trim_end();
        if line.is_empty() {
            continue;
        }
        let line = if text_tokens(line) > capacity {
            truncate_to_tokens(line, capacity)
        } else {
            line.to_owned()
        };
        if line.is_empty() {
            continue;
        }
        let tokens = text_tokens(&line);
        if current_lines > 0 && current_tokens.saturating_add(tokens) > capacity {
            chunks.push((current, current_lines));
            current = String::new();
            current_tokens = 0;
            current_lines = 0;
        }
        if current_lines > 0 {
            current.push('\n');
        }
        current.push_str(&line);
        current_tokens = current_tokens.saturating_add(tokens);
        current_lines += 1;
    }
    if current_lines > 0 {
        chunks.push((current, current_lines));
    }
    chunks
}

pub(crate) fn serialize_provider_messages(messages: &[providers::Message]) -> Vec<String> {
    let mut names: HashMap<&str, &str> = HashMap::new();
    for message in messages {
        for block in &message.blocks {
            if let providers::MessageBlock::ToolCall { id, name, .. } = block {
                names.insert(id.as_str(), name.as_str());
            }
        }
    }
    let mut lines = Vec::new();
    for message in messages {
        for block in &message.blocks {
            match block {
                providers::MessageBlock::Text(text) => {
                    push_entry(&mut lines, provider_role(message.role), text);
                }
                providers::MessageBlock::Thinking { .. } => {}
                providers::MessageBlock::ToolCall {
                    name, arguments, ..
                } => {
                    let arguments = omit_tail(&arguments.to_string(), MAX_TOOL_ARGUMENT_CHARS);
                    lines.push(format!("[Assistant tool call] {name}({arguments})"));
                }
                providers::MessageBlock::ToolResult {
                    id, text, failed, ..
                } => {
                    let text = omit_tail(text.trim(), MAX_TOOL_RESULT_CHARS);
                    if text.is_empty() {
                        continue;
                    }
                    let name = names.get(id.as_str()).copied().unwrap_or("tool");
                    if *failed {
                        lines.push(format!("[Tool result {name}, failed]: {text}"));
                    } else {
                        lines.push(format!("[Tool result {name}]: {text}"));
                    }
                }
                providers::MessageBlock::Image { .. } => {
                    lines.push(format!("[{}]: [image]", provider_role(message.role)));
                }
                providers::MessageBlock::Video { .. } => {
                    lines.push(format!("[{}]: [video]", provider_role(message.role)));
                }
                providers::MessageBlock::Document { .. } => {
                    lines.push(format!("[{}]: [document]", provider_role(message.role)));
                }
                _ => {}
            }
        }
    }
    lines
}

fn provider_role(role: providers::MessageRole) -> &'static str {
    match role {
        providers::MessageRole::User => "User",
        providers::MessageRole::Assistant => "Assistant",
        providers::MessageRole::Tool => "Tool",
        _ => "Message",
    }
}

fn omit_tail(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_owned();
    }
    let head = text.chars().take(max_chars).collect::<String>();
    format!("{head}[... {} characters omitted]", count - max_chars)
}

fn truncate_to_tokens(text: &str, max_tokens: u64) -> String {
    let characters = text.chars().collect::<Vec<_>>();
    let mut reserved = 0u64;
    let mut kept = characters.len();
    for _ in 0..4 {
        let max_units = max_tokens.saturating_mul(4).saturating_sub(reserved);
        let mut low = 0usize;
        let mut high = characters.len();
        while low < high {
            let middle = low + (high - low).div_ceil(2);
            let candidate = characters[..middle].iter().collect::<String>();
            if text_units(&candidate) <= max_units {
                low = middle;
            } else {
                high = middle.saturating_sub(1);
            }
        }
        kept = low;
        let marker = format!("[... {} characters omitted]", characters.len() - kept);
        reserved = text_units(&marker);
    }
    if kept == characters.len() {
        return text.to_owned();
    }
    let omitted = characters.len() - kept;
    let kept = characters[..kept].iter().collect::<String>();
    format!("{kept}[... {omitted} characters omitted]")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::session::new_session_document;

    const TIMESTAMP: &str = "2026-01-01T00:00:00.000Z";

    fn document() -> crate::session::SessionDocument {
        new_session_document(
            "session".to_owned(),
            "/tmp/workspace".to_owned(),
            TIMESTAMP.to_owned(),
        )
    }

    fn append_map(document: &mut crate::session::SessionDocument, value: Value) {
        document
            .append_message_map(value.as_object().expect("message").clone(), TIMESTAMP)
            .expect("message");
    }

    fn append_call(
        document: &mut crate::session::SessionDocument,
        id: &str,
        name: &str,
        arguments: Value,
    ) {
        append_map(
            document,
            json!({
                "role": "assistant",
                "content": [{"type": "toolCall", "id": id, "name": name, "arguments": arguments}],
            }),
        );
    }

    fn append_result(
        document: &mut crate::session::SessionDocument,
        id: &str,
        name: &str,
        content: &str,
        failed: bool,
        details: Option<Value>,
    ) {
        let mut message = json!({
            "role": "toolResult",
            "toolCallId": id,
            "toolName": name,
            "isError": failed,
            "content": [{"type": "text", "text": content}],
        });
        if let Some(details) = details {
            message["details"] = details;
        }
        append_map(document, message);
    }

    #[test]
    fn serialization_drops_thinking_and_bounds_tool_payloads() {
        let mut document = document();
        append_map(
            &mut document,
            json!({
                "role": "assistant",
                "content": [
                    {"type": "thinking", "thinking": "SECRET THINKING"},
                    {"type": "text", "text": "visible answer"},
                    {
                        "type": "toolCall",
                        "id": "call-1",
                        "name": "exec_command",
                        "arguments": {"cmd": "x".repeat(1_000)},
                    },
                ],
            }),
        );
        append_result(
            &mut document,
            "call-1",
            "exec_command",
            &"y".repeat(5_000),
            true,
            None,
        );
        append_map(
            &mut document,
            json!({
                "role": "user",
                "content": [
                    {"type": "text", "text": "look at this"},
                    {"type": "text", "text": "", "openflowImage": {"id": "image-1"}},
                ],
            }),
        );
        document
            .append_custom_message(
                "agentMessage",
                "hidden context".to_owned(),
                false,
                None,
                TIMESTAMP,
            )
            .expect("hidden");
        document
            .append_custom_message(
                "agentMessage",
                "shown context".to_owned(),
                true,
                None,
                TIMESTAMP,
            )
            .expect("shown");

        let branch = document.branch();
        let lines = serialize_entries(&branch, &HashSet::new());
        let joined = lines.join("\n");
        assert!(!joined.contains("SECRET THINKING"), "{joined}");
        assert!(lines.contains(&"[Assistant]: visible answer".to_owned()));
        assert!(
            joined.contains("[Assistant tool call] exec_command("),
            "{joined}"
        );
        assert!(joined.contains("[... "), "{joined}");
        assert!(
            joined.contains("[Tool result exec_command, failed]:"),
            "{joined}"
        );
        assert!(joined.contains(" characters omitted]"), "{joined}");
        assert!(lines.contains(&"[User]: look at this".to_owned()));
        assert!(lines.contains(&"[User]: [image]".to_owned()));
        assert!(!joined.contains("hidden context"), "{joined}");
        assert!(lines.contains(&"[Context]: shown context".to_owned()));

        let call_line = lines
            .iter()
            .find(|line| line.starts_with("[Assistant tool call]"))
            .expect("tool call");
        assert!(
            call_line.ends_with("[... 510 characters omitted])"),
            "{call_line}"
        );
        assert!(call_line.contains("[... "), "{call_line}");
        let result_line = lines
            .iter()
            .find(|line| line.starts_with("[Tool result"))
            .expect("tool result");
        assert!(
            result_line.contains("[... 3000 characters omitted]"),
            "{result_line}"
        );
    }

    #[test]
    fn serialization_uses_pruned_tool_result_text() {
        let mut document = document();
        append_map(
            &mut document,
            json!({
                "role": "toolResult",
                "toolCallId": "call-1",
                "toolName": "exec_command",
                "content": [{"type": "text", "text": "first line\nrest"}],
            }),
        );
        let branch = document.branch();
        let pruned = HashSet::from([branch[0].id.clone()]);
        let lines = serialize_entries(&branch, &pruned);
        assert!(
            lines[0].contains("original output was 15 characters"),
            "{lines:?}"
        );
        assert!(lines[0].contains("first line"), "{lines:?}");
        assert!(!lines[0].contains("rest"), "{lines:?}");
    }

    #[test]
    fn chunk_capacity_reserves_at_least_the_summary_output_budget() {
        assert_eq!(chunk_capacity(10_000, "", 2_000), 8_000);
        assert_eq!(chunk_capacity(10_000, "short", 2_000), 8_000);
        let longer_than_budget = "x".repeat(12_000);
        assert_eq!(chunk_capacity(10_000, &longer_than_budget, 2_000), 7_000);
        assert_eq!(chunk_capacity(1_000, "", 2_000), 0);
    }

    #[test]
    fn pack_chunks_fills_in_order_and_truncates_oversized_lines() {
        let lines = vec![
            "a".repeat(20),
            "b".repeat(20),
            "c".repeat(20),
            "abcdefghij".repeat(20),
        ];
        let chunks = pack_chunks(&lines, 10);
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0], format!("{}\n{}", "a".repeat(20), "b".repeat(20)));
        assert_eq!(chunks[1].lines().next(), Some("c".repeat(20).as_str()));
        assert!(chunks[2].contains("[... "), "{}", chunks[2]);
    }

    #[test]
    fn pack_chunks_keeps_only_the_six_latest_chunks() {
        let lines = (0..9)
            .map(|index| format!("entry{index} {}", "x".repeat(40)))
            .collect::<Vec<_>>();
        let chunks = pack_chunks(&lines, 11);
        assert_eq!(chunks.len(), MAX_SUMMARY_CHUNKS);
        assert!(
            chunks[0].starts_with("[3 earlier entries omitted]\n"),
            "{}",
            chunks[0]
        );
        assert!(chunks[0].contains("entry3"), "{}", chunks[0]);
        assert!(!chunks.join("\n").contains("entry2 "));
    }

    #[test]
    fn file_changes_merge_previous_reads_move_modified_and_ignore_failures() {
        let mut document = document();
        append_call(&mut document, "call-1", "apply_patch", json!({}));
        append_result(
            &mut document,
            "call-1",
            "apply_patch",
            "applied",
            false,
            Some(json!({"files": [{"path": "src/a.rs", "additions": 1, "deletions": 0}]})),
        );
        append_call(&mut document, "call-2", "read", json!({"path": "src/b.rs"}));
        append_result(&mut document, "call-2", "read", "content", false, None);
        append_call(&mut document, "call-3", "read", json!({"path": "src/a.rs"}));
        append_result(&mut document, "call-3", "read", "content", false, None);
        append_call(
            &mut document,
            "call-4",
            "write",
            json!({"path": "src/c.rs"}),
        );
        append_result(
            &mut document,
            "call-4",
            "write",
            "written",
            false,
            Some(json!({"published": [{"path": "src/c.rs"}]})),
        );
        append_call(&mut document, "call-5", "apply_patch", json!({}));
        append_result(&mut document, "call-5", "apply_patch", "failed", true, None);
        append_call(
            &mut document,
            "call-6",
            "exec_command",
            json!({"cmd": "ls"}),
        );
        append_result(&mut document, "call-6", "exec_command", "ok", false, None);
        append_call(
            &mut document,
            "call-7",
            "view_image",
            json!({"path": "img/one.png"}),
        );
        append_result(&mut document, "call-7", "view_image", "image", false, None);
        append_call(
            &mut document,
            "call-8",
            "teamResources",
            json!({"action": "list"}),
        );
        append_result(
            &mut document,
            "call-8",
            "teamResources",
            "list",
            false,
            None,
        );
        append_call(
            &mut document,
            "call-9",
            "teamResources",
            json!({"action": "write", "path": "team/x.md"}),
        );
        append_result(
            &mut document,
            "call-9",
            "teamResources",
            "written",
            false,
            None,
        );

        let branch = document.branch();
        let previous = json!({
            "readFiles": ["old.txt", "src/b.rs"],
            "modifiedFiles": ["old-mod.txt"],
        });
        let changes = file_changes(&branch, Some(&previous));
        assert_eq!(
            changes.read,
            vec![
                "old.txt".to_owned(),
                "src/b.rs".to_owned(),
                "img/one.png".to_owned()
            ]
        );
        assert_eq!(
            changes.modified,
            vec![
                "old-mod.txt".to_owned(),
                "src/a.rs".to_owned(),
                "src/c.rs".to_owned(),
                "team/x.md".to_owned()
            ]
        );
        assert_eq!(
            changes.render().as_deref(),
            Some(
                "Read: old.txt, src/b.rs, img/one.png\nModified: old-mod.txt, src/a.rs, src/c.rs, team/x.md"
            )
        );
    }

    #[test]
    fn recent_user_messages_keep_newest_within_the_token_budget() {
        let mut document = document();
        for index in 0..10 {
            document
                .append_message(
                    "user",
                    Value::String(format!("U{index} {}", "x".repeat(30_000))),
                    TIMESTAMP,
                )
                .expect("user");
        }
        let branch = document.branch();
        let recent = recent_user_messages(&branch);
        assert!(recent.contains("> U9 "), "{recent}");
        assert!(recent.contains("> U8 "), "{recent}");
        assert!(recent.contains("> U7 "), "{recent}");
        assert!(recent.contains("> U6 "), "{recent}");
        assert!(!recent.contains("> U5 "), "{recent}");
        assert!(!recent.contains("> U0 "), "{recent}");
        assert!(recent.contains("[... "), "{recent}");
        let positions =
            ["U7", "U8", "U9"].map(|marker| recent.find(&format!("> {marker} ")).expect("marker"));
        assert!(positions[0] < positions[1] && positions[1] < positions[2]);

        let total = branch
            .iter()
            .filter(|entry| entry.role() == Some("user"))
            .map(|entry| text_tokens(&entry.text_content()))
            .sum::<u64>();
        assert!(total > MAX_RECENT_USER_TOTAL_TOKENS);
        assert!(text_tokens(&recent) <= MAX_RECENT_USER_TOTAL_TOKENS + 64);
    }

    #[test]
    fn summary_prompt_includes_previous_and_appends_manual_focus() {
        let without = summary_prompt(None, "USER: hello", None);
        assert!(!without.contains("<previous-summary>"));
        assert!(without.contains("<conversation>\nUSER: hello\n</conversation>"));
        assert!(without.contains("## Critical Context"));
        assert!(!without.contains("Additional focus"));
        assert!(without.is_ascii());

        let with = summary_prompt(Some("old summary"), "USER: hello", Some("focus on tests"));
        assert_eq!(with.matches("<previous-summary>").count(), 1);
        assert!(with.contains("<previous-summary>\nold summary\n</previous-summary>"));
        assert!(with.ends_with("Additional focus from the user: focus on tests"));
        assert!(DEFAULT_INSTRUCTIONS.is_ascii());
        assert!(DEFAULT_INSTRUCTIONS.contains("user's language"));
        assert!(SYSTEM_PROMPT.is_ascii());
        assert!(SYSTEM_PROMPT.contains("user's language"));
    }

    #[test]
    fn provider_serialization_drops_thinking_and_bounds_payloads() {
        let messages = vec![
            providers::Message::new(
                providers::MessageRole::Assistant,
                vec![
                    providers::MessageBlock::thinking("SECRET THINKING".to_owned(), None),
                    providers::MessageBlock::text("visible answer"),
                    providers::MessageBlock::tool_call(
                        "call-1",
                        "exec_command",
                        json!({"cmd": "x".repeat(1_000)}),
                    ),
                ],
            ),
            providers::Message::new(
                providers::MessageRole::Tool,
                vec![providers::MessageBlock::tool_result(
                    "call-1",
                    "y".repeat(5_000),
                    Vec::new(),
                    false,
                )],
            ),
        ];
        let lines = serialize_provider_messages(&messages);
        let joined = lines.join("\n");
        assert!(!joined.contains("SECRET THINKING"), "{joined}");
        assert!(lines.contains(&"[Assistant]: visible answer".to_owned()));
        assert!(
            joined.contains("[Assistant tool call] exec_command("),
            "{joined}"
        );
        assert!(joined.contains("[Tool result exec_command]: "), "{joined}");
        assert!(joined.contains(" characters omitted]"), "{joined}");
    }
}
