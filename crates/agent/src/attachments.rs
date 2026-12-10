use std::sync::Arc;

use serde_json::{Map, Value, json};

use crate::contracts::{AgentError, ImageInput, ToolContent, ToolOutput};
use crate::runtime::{RuntimeInner, SessionState};
use crate::session::now_iso;
use crate::turn::TurnCall;

impl RuntimeInner {
    pub(crate) async fn persist_tool_result(
        &self,
        state: &Arc<SessionState>,
        call: &TurnCall,
        output: &ToolOutput,
        failed: bool,
        interrupted: bool,
        cancel: &types::CancellationToken,
    ) -> Result<(), AgentError> {
        let mut content = Vec::new();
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
                                max_send_bytes: None,
                            },
                            cancel.clone(),
                        )
                        .await?;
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
            && let Some(details_text) = tool_details_text(details, &text)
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
            document.append_message_map(message, &timestamp)?;
            Ok(())
        })
        .await
    }
}

const MAX_TOOL_DETAILS_TEXT_BYTES: usize = 16_384;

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

fn tool_details_text(details: &Value, existing_text: &str) -> Option<String> {
    let object = details.as_object()?;
    if object.is_empty() || object.keys().all(|key| key == "openflowInterrupted") {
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
            tool_details_text(&json!({"openflowInterrupted": true}), ""),
            None
        );
        assert!(
            tool_details_text(
                &json!({"diagnostics": [{"code": "project_model.broken_ref"}]}),
                ""
            )
            .unwrap_or_default()
            .contains("project_model.broken_ref")
        );
    }
}
