use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Map, Value, json};

use crate::contracts::{
    AgentError, Attachment, ImageInput, ImageReference, MAX_TEXT_ATTACHMENT_BYTES,
    MAX_TEXT_ATTACHMENT_CHARS, ToolContent, ToolOutput, ToolTiming, WorkspaceId,
};
use crate::runtime::{RuntimeInner, SessionState};
use crate::session::now_iso;
use crate::turn::TurnCall;

const MAX_TOOL_DETAILS_TEXT_BYTES: usize = 16_384;
const MAX_IMAGE_SEND_BYTES: u64 = 4 * 1024 * 1024;

pub(crate) fn is_plain_text_mime(mime_type: &str) -> bool {
    let base = mime_type.split(';').next().unwrap_or(mime_type).trim();
    base.eq_ignore_ascii_case("text/plain")
}

pub(crate) fn is_image_mime(mime_type: &str) -> bool {
    let base = mime_type.split(';').next().unwrap_or(mime_type).trim();
    base.to_ascii_lowercase().starts_with("image/")
}

pub(crate) fn is_video_mime(mime_type: &str) -> bool {
    let base = mime_type.split(';').next().unwrap_or(mime_type).trim();
    base.to_ascii_lowercase().starts_with("video/")
}

pub(crate) fn decode_text_attachment(bytes: &[u8]) -> Result<String, AgentError> {
    if bytes.is_empty() || bytes.len() > MAX_TEXT_ATTACHMENT_BYTES {
        return Err(AgentError::AttachmentInvalid);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| AgentError::AttachmentInvalid)?;
    let stripped = text.strip_prefix('\u{feff}').unwrap_or(text);
    if stripped.chars().count() > MAX_TEXT_ATTACHMENT_CHARS {
        return Err(AgentError::AttachmentInvalid);
    }
    Ok(stripped.to_owned())
}

impl RuntimeInner {
    pub(crate) async fn read_attachment_bytes(
        &self,
        workspace: &WorkspaceId,
        path: &str,
        mime_type: &str,
        cancel: &types::CancellationToken,
    ) -> Result<Vec<u8>, AgentError> {
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        if is_plain_text_mime(mime_type)
            && let Some(host) = self.dependencies.execution_host()
        {
            let files = host
                .files(workspace.clone(), cancel.clone())
                .await
                .map_err(|error| match error {
                    AgentError::Cancelled | AgentError::AttachmentInvalid => error,
                    _ => AgentError::AttachmentReadFailed,
                })?;
            return files
                .read(PathBuf::from(path))
                .await
                .map_err(|error| match error {
                    AgentError::Cancelled | AgentError::AttachmentInvalid => error,
                    _ => AgentError::AttachmentReadFailed,
                });
        }
        let reference = ImageReference {
            id: format!("attachment:{path}"),
            path: path.to_owned(),
            source_path: path.to_owned(),
            mime_type: mime_type.to_owned(),
            bytes: 0,
            note: None,
        };
        match self
            .dependencies
            .attachments
            .read(workspace.clone(), reference, cancel.clone())
            .await
        {
            Ok(bytes) => Ok(bytes),
            Err(AgentError::Cancelled) => Err(AgentError::Cancelled),
            Err(AgentError::AttachmentInvalid) => Err(AgentError::AttachmentInvalid),
            Err(_) => {
                let Some(host) = self.dependencies.execution_host() else {
                    return Err(AgentError::AttachmentReadFailed);
                };
                let files = host
                    .files(workspace.clone(), cancel.clone())
                    .await
                    .map_err(|error| match error {
                        AgentError::Cancelled | AgentError::AttachmentInvalid => error,
                        _ => AgentError::AttachmentReadFailed,
                    })?;
                files
                    .read(PathBuf::from(path))
                    .await
                    .map_err(|error| match error {
                        AgentError::Cancelled | AgentError::AttachmentInvalid => error,
                        _ => AgentError::AttachmentReadFailed,
                    })
            }
        }
    }

    pub(crate) async fn inline_text_attachments(
        &self,
        workspace: &WorkspaceId,
        attachments: &[Attachment],
        cancel: &types::CancellationToken,
    ) -> Result<BTreeMap<String, String>, AgentError> {
        let mut inlined = BTreeMap::new();
        for attachment in attachments {
            if !is_plain_text_mime(attachment.mime_type()) {
                continue;
            }
            let bytes = self
                .read_attachment_bytes(workspace, attachment.path(), attachment.mime_type(), cancel)
                .await?;
            let decoded = decode_text_attachment(&bytes)?;
            inlined.insert(attachment.path().to_owned(), decoded);
        }
        Ok(inlined)
    }

    pub(crate) async fn publish_user_images(
        &self,
        workspace: &WorkspaceId,
        attachments: &[Attachment],
        cancel: &types::CancellationToken,
    ) -> Result<Vec<(Attachment, ImageReference)>, AgentError> {
        let mut references = Vec::new();
        for (index, attachment) in attachments.iter().enumerate() {
            if !is_image_mime(attachment.mime_type()) {
                continue;
            }
            let bytes = self
                .read_attachment_bytes(workspace, attachment.path(), attachment.mime_type(), cancel)
                .await?;
            let image_id = format!("user:{}:{index}", uuid::Uuid::new_v4());
            let mut reference = self
                .dependencies
                .attachments
                .publish(
                    workspace.clone(),
                    ImageInput {
                        id: image_id,
                        bytes,
                        mime_type: attachment.mime_type().to_owned(),
                        max_send_bytes: Some(MAX_IMAGE_SEND_BYTES),
                    },
                    cancel.clone(),
                )
                .await?;
            if reference.source_path.is_empty() {
                reference.source_path = attachment.path().to_owned();
            }
            references.push((attachment.clone(), reference));
        }
        Ok(references)
    }

    pub(crate) async fn persist_tool_result(
        &self,
        state: &Arc<SessionState>,
        call: &TurnCall,
        output: &ToolOutput,
        timing: Option<ToolTiming>,
        failed: bool,
        interrupted: bool,
        cancel: &types::CancellationToken,
    ) -> Result<(), AgentError> {
        let mut content = Vec::new();
        let mut published_images = Vec::new();
        for part in &output.content {
            match part {
                ToolContent::Text(text) => {
                    content.push(json!({"type": "text", "text": text}));
                }
                ToolContent::Image { mime_type, bytes } => {
                    let reference = self
                        .dependencies
                        .attachments
                        .publish(
                            state.handle.workspace().clone(),
                            ImageInput {
                                id: format!("tool:{}:{}", call.id, content.len()),
                                bytes: bytes.clone(),
                                mime_type: mime_type.clone(),
                                max_send_bytes: Some(MAX_IMAGE_SEND_BYTES),
                            },
                            cancel.clone(),
                        )
                        .await?;
                    published_images.push(reference.clone());
                    content.push(json!({
                        "type": "text",
                        "text": format!("[图片附件：{}]", reference.source_path),
                        "openflowImage": reference,
                    }));
                }
            }
        }
        let text = output.text_content();
        if let Some(details) = &output.details
            && let Some(details_text) = tool_details_text(&call.name, details, &text)
        {
            content.push(json!({"type": "text", "text": details_text}));
        }
        let details = merge_interrupted(output.details.clone(), interrupted);
        let timestamp = now_iso(self.dependencies.clock.as_ref());
        let call_id = call.id.clone();
        let call_name = call.name.clone();
        self.commit(state, |document| {
            let mut message = Map::new();
            message.insert("role".to_owned(), Value::String("toolResult".to_owned()));
            message.insert("toolCallId".to_owned(), Value::String(call_id));
            message.insert("toolName".to_owned(), Value::String(call_name));
            message.insert("content".to_owned(), Value::Array(content));
            message.insert("isError".to_owned(), Value::Bool(failed || output.failed));
            if failed || output.failed {
                message.insert("errorMessage".to_owned(), Value::String(text));
            }
            if let Some(details) = details {
                message.insert("details".to_owned(), details);
            }
            insert_tool_timing(&mut message, timing);
            document.append_message_map(message, &timestamp)?;
            for reference in &published_images {
                let data =
                    serde_json::to_value(reference).map_err(|_| AgentError::SessionInvalid)?;
                document.append_custom("openflowImageAttachment", data, &timestamp)?;
            }
            Ok(())
        })
        .await
    }
}

fn insert_tool_timing(message: &mut Map<String, Value>, timing: Option<ToolTiming>) {
    let Some(timing) = timing else {
        return;
    };
    message.insert(
        "toolElapsedMs".to_owned(),
        Value::from(timing.elapsed_ms()),
    );
    if let Some(approval_wait_ms) = timing.approval_wait_ms() {
        message.insert("approvalWaitMs".to_owned(), Value::from(approval_wait_ms));
    }
}

fn merge_interrupted(details: Option<Value>, interrupted: bool) -> Option<Value> {
    if !interrupted {
        return details;
    }
    let mut object = details
        .and_then(|details| details.as_object().cloned())
        .unwrap_or_default();
    object.insert("openflowInterrupted".to_owned(), Value::Bool(true));
    Some(Value::Object(object))
}

fn tool_details_text(tool_name: &str, details: &Value, existing_text: &str) -> Option<String> {
    let object = details.as_object()?;
    if object.is_empty() || object.keys().all(|key| key == "openflowInterrupted") {
        return None;
    }
    if tool_name == "read" && read_details_are_in_body(details, existing_text) {
        return None;
    }
    let serialized = serde_json::to_string(details).ok()?;
    if existing_text.contains(&serialized) {
        return None;
    }
    let mut end = serialized.len().min(MAX_TOOL_DETAILS_TEXT_BYTES);
    while end > 0 && !serialized.is_char_boundary(end) {
        end -= 1;
    }
    let mut text = format!("详情：{}", &serialized[..end]);
    if end < serialized.len() {
        text.push('…');
    }
    Some(text)
}

fn read_details_are_in_body(details: &Value, existing_text: &str) -> bool {
    let Some(path) = details.get("path").and_then(Value::as_str) else {
        return false;
    };
    let Some(revision) = details.get("revision").and_then(Value::as_str) else {
        return false;
    };
    let Some(text) = details.get("text").and_then(Value::as_str) else {
        return false;
    };
    let path_marker = format!("path: {path}");
    let revision_marker = format!("revision: {revision}");
    existing_text.lines().any(|line| line == path_marker)
        && existing_text.lines().any(|line| line == revision_marker)
        && existing_text.contains(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_marker_is_merged_into_existing_details() {
        let details =
            merge_interrupted(Some(json!({"diagnostics": ["x"]})), true).expect("details");
        assert_eq!(details.get("diagnostics"), Some(&json!(["x"])));
        assert_eq!(details.get("openflowInterrupted"), Some(&json!(true)));
        let details =
            merge_interrupted(Some(json!({"diagnostics": ["x"]})), false).expect("details");
        assert_eq!(details.get("openflowInterrupted"), None);
    }

    #[test]
    fn marker_only_details_do_not_repeat_in_text() {
        assert_eq!(
            tool_details_text("other", &json!({"openflowInterrupted": true}), ""),
            None
        );
        assert!(
            tool_details_text(
                "other",
                &json!({"diagnostics": [{"code": "project_model.broken_ref"}]}),
                ""
            )
            .unwrap_or_default()
            .contains("project_model.broken_ref")
        );
    }

    #[test]
    fn read_details_do_not_repeat_a_body_already_in_the_tool_text() {
        let details = json!({
            "path": "docs/x.md",
            "revision": "rev-1",
            "text": "BODY_ONCE",
            "range": {"startLine": 1, "endLine": 1}
        });
        let body = "path: docs/x.md\nrevision: rev-1\nlines: 1-1 of 1\n\nBODY_ONCE";
        assert_eq!(tool_details_text("read", &details, body), None);
        let unconfirmed = tool_details_text("read", &details, "BODY_ONCE");
        assert!(
            unconfirmed
                .unwrap_or_default()
                .contains("\"text\":\"BODY_ONCE\"")
        );
        let empty_body = json!({
            "path": "docs/empty.md",
            "revision": "rev-2",
            "text": ""
        });
        assert_eq!(
            tool_details_text(
                "read",
                &empty_body,
                "path: docs/empty.md\nrevision: rev-2\nlines: 0 of 0\n\n"
            ),
            None
        );
    }

    #[test]
    fn semantic_query_json_details_are_not_repeated() {
        let value = json!({
            "project": "project-1",
            "snapshotVersion": 7,
            "total": 1,
            "items": [{"id": "hero", "file": "entities/hero.xml"}],
            "nextCursor": null
        });
        let text = value.to_string();
        assert_eq!(
            tool_details_text("semantic_query", &value, &text),
            None
        );
    }

    #[test]
    fn other_tool_details_keep_fields_whose_values_also_appear_in_text() {
        let details = json!({
            "path": "a",
            "status": "applied",
            "text": "BODY"
        });
        let text = tool_details_text("write", &details, "applied BODY a")
            .expect("details are still appended");
        assert!(text.contains("\"path\":\"a\""));
        assert!(text.contains("\"status\":\"applied\""));
        assert!(text.contains("\"text\":\"BODY\""));
    }

    #[test]
    fn tool_timing_is_written_only_at_message_top_level() {
        let mut message = Map::new();
        message.insert(
            "content".to_owned(),
            json!([{"type": "text", "text": "body"}]),
        );
        message.insert("details".to_owned(), json!({"status": "committed"}));
        insert_tool_timing(&mut message, Some(ToolTiming::new(42, Some(0))));
        assert_eq!(message.get("toolElapsedMs"), Some(&json!(42)));
        assert_eq!(message.get("approvalWaitMs"), Some(&json!(0)));
        assert_eq!(
            message.get("content"),
            Some(&json!([{"type": "text", "text": "body"}]))
        );
        assert_eq!(
            message.get("details"),
            Some(&json!({"status": "committed"}))
        );
        let mut without_wait = Map::new();
        insert_tool_timing(&mut without_wait, Some(ToolTiming::new(42, None)));
        assert_eq!(without_wait.get("toolElapsedMs"), Some(&json!(42)));
        assert_eq!(without_wait.get("approvalWaitMs"), None);
        let mut unobserved = Map::new();
        insert_tool_timing(&mut unobserved, None);
        assert!(unobserved.is_empty());
    }

    #[test]
    fn text_attachment_decoder_strips_bom_and_enforces_limits() {
        let with_bom = "\u{feff}hello world".to_owned();
        assert_eq!(
            decode_text_attachment(with_bom.as_bytes()).expect("bom decoded"),
            "hello world"
        );
        assert_eq!(
            decode_text_attachment(&[]),
            Err(AgentError::AttachmentInvalid)
        );
        assert_eq!(
            decode_text_attachment(&[0xff, 0xfe]),
            Err(AgentError::AttachmentInvalid)
        );
        let too_many_chars = "a".repeat(MAX_TEXT_ATTACHMENT_CHARS + 1);
        assert_eq!(
            decode_text_attachment(too_many_chars.as_bytes()),
            Err(AgentError::AttachmentInvalid)
        );
        let too_many_bytes = "中".repeat((MAX_TEXT_ATTACHMENT_BYTES / 3) + 2);
        assert_eq!(
            decode_text_attachment(too_many_bytes.as_bytes()),
            Err(AgentError::AttachmentInvalid)
        );
    }
}
