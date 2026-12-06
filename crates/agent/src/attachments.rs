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
        let timestamp = now_iso(self.dependencies.clock.as_ref());
        let call_id = call.id.clone();
        let call_name = call.name.clone();
        self.commit(state, |document| {
            let mut message = Map::new();
            message.insert("role".to_owned(), Value::String("toolResult".to_owned()));
            message.insert("toolCallId".to_owned(), Value::String(call_id));
            message.insert("toolName".to_owned(), Value::String(call_name));
            message.insert("content".to_owned(), Value::Array(content));
            message.insert("isError".to_owned(), Value::Bool(failed));
            if failed {
                message.insert("errorMessage".to_owned(), Value::String(text));
            }
            if interrupted {
                message.insert("details".to_owned(), json!({"openflowInterrupted": true}));
            }
            document.append_message_map(message, &timestamp)?;
            Ok(())
        })
        .await
    }
}
