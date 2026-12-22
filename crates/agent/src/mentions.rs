use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;
use types::CancellationToken;

use crate::contracts::{
    AgentError, AgentMention, AttachmentStore, ExecutionHost, MentionMedia, MentionSource,
    WorkspaceId,
};

pub(crate) const MAX_MENTIONS: usize = 20;
const MAX_MENTION_LABEL_CHARS: usize = 500;
const MAX_MENTION_PATH_BYTES: usize = 4096;
const MAX_MENTION_VALUE_DEPTH: usize = 32;
const MAX_MENTION_VALUE_ELEMENTS: usize = 10_000;
const MAX_MENTION_VALUE_BYTES: usize = 100_000;
const MAX_MENTIONS_TOTAL_BYTES: usize = 500_000;
const MENTION_PREFIX: &str = "{{mention:";
const MENTION_SUFFIX: &str = "}}";

pub(crate) fn validate_mentions(
    content: &str,
    mentions: &[AgentMention],
) -> Result<(), AgentError> {
    if mentions.len() > MAX_MENTIONS {
        return Err(AgentError::MentionInvalid);
    }
    let mut mention_ids = HashSet::with_capacity(mentions.len());
    let mut total_bytes: usize = 0;
    for mention in mentions {
        if uuid::Uuid::parse_str(&mention.id).is_err() {
            return Err(AgentError::MentionInvalid);
        }
        if !mention_ids.insert(mention.id.as_str()) {
            return Err(AgentError::MentionInvalid);
        }
        let label_trimmed = mention.label.trim();
        if label_trimmed.is_empty() || mention.label.chars().count() > MAX_MENTION_LABEL_CHARS {
            return Err(AgentError::MentionInvalid);
        }
        validate_source(&mention.source, &mention.data_type)?;
        validate_data_type_and_value(&mention.data_type, &mention.value)?;
        let mut element_count = 0usize;
        validate_value_shape(&mention.value, 0, &mut element_count)?;
        let value_bytes = serde_json::to_vec(&mention.value)
            .map_err(|_| AgentError::MentionInvalid)?
            .len();
        if value_bytes > MAX_MENTION_VALUE_BYTES {
            return Err(AgentError::MentionInvalid);
        }
        total_bytes = total_bytes.saturating_add(value_bytes);
        if total_bytes > MAX_MENTIONS_TOTAL_BYTES {
            return Err(AgentError::MentionInvalid);
        }
    }
    for marker_id in extract_marker_ids(content)? {
        if !mention_ids.contains(marker_id.as_str()) {
            return Err(AgentError::MentionInvalid);
        }
    }
    Ok(())
}

pub(crate) async fn prepare_mentions(
    workspace: &WorkspaceId,
    content: &str,
    mentions: &[AgentMention],
    attachments: &dyn AttachmentStore,
    execution_host: Option<&Arc<dyn ExecutionHost>>,
    cancel: &CancellationToken,
) -> Result<Vec<AgentMention>, AgentError> {
    validate_mentions(content, mentions)?;
    if mentions.is_empty() {
        return Ok(Vec::new());
    }
    let mut prepared = Vec::with_capacity(mentions.len());
    let mut cached: HashMap<(String, String), MentionMedia> = HashMap::new();
    let mut created_paths: Vec<String> = Vec::new();
    for mention in mentions {
        let mut updated = mention.clone();
        if should_snapshot_mention(&updated)
            && let Some(source_media) = extract_mention_media(&updated)
        {
            let key = (source_media.path.clone(), source_media.mime_type.clone());
            let snapshotted = if let Some(existing) = cached.get(&key) {
                existing.clone()
            } else {
                match attachments
                    .snapshot_media(workspace.clone(), source_media.clone(), cancel.clone())
                    .await
                {
                    Ok(snapshot) => {
                        if snapshot.path != source_media.path
                            && !created_paths.contains(&snapshot.path)
                        {
                            created_paths.push(snapshot.path.clone());
                        }
                        cached.insert(key, snapshot.clone());
                        snapshot
                    }
                    Err(error) => {
                        cleanup_snapshots(workspace, &created_paths, execution_host).await;
                        return Err(error);
                    }
                }
            };
            if let Some(object) = updated.value.as_object_mut() {
                object.insert("url".to_owned(), Value::String(snapshotted.path));
                object.insert("mimeType".to_owned(), Value::String(snapshotted.mime_type));
            }
        }
        prepared.push(updated);
    }
    Ok(prepared)
}

pub(crate) fn extract_mention_media(mention: &AgentMention) -> Option<MentionMedia> {
    let object = mention.value.as_object()?;
    let url = object.get("url").and_then(Value::as_str)?.trim();
    let mime_type = object.get("mimeType").and_then(Value::as_str)?.trim();
    if url.is_empty() || mime_type.is_empty() {
        return None;
    }
    Some(MentionMedia::new(url.to_owned(), mime_type.to_owned()))
}

fn should_snapshot_mention(mention: &AgentMention) -> bool {
    let is_media_type = matches!(mention.data_type.as_str(), "IMAGE" | "VIDEO" | "AUDIO");
    let is_asset_media = matches!(mention.source, MentionSource::Asset { .. })
        && extract_mention_media(mention).is_some();
    is_media_type || is_asset_media
}

async fn cleanup_snapshots(
    workspace: &WorkspaceId,
    created_paths: &[String],
    execution_host: Option<&Arc<dyn ExecutionHost>>,
) {
    if created_paths.is_empty() {
        return;
    }
    let Some(host) = execution_host else {
        return;
    };
    let cleanup_cancel = CancellationToken::new();
    let files = match host.files(workspace.clone(), cleanup_cancel).await {
        Ok(files) => files,
        Err(error) => {
            logging::warn!(
                error.code = error.code(),
                "agent.mention_snapshot_cleanup_could_not_open_workspace_files"
            );
            return;
        }
    };
    for path in created_paths {
        if let Err(error) = files.remove_file(PathBuf::from(path)).await {
            logging::warn!(
                error.code = error.code(),
                "agent.mention_snapshot_cleanup_failed_to_remove_file"
            );
        }
    }
}

fn validate_source(source: &MentionSource, data_type: &str) -> Result<(), AgentError> {
    match source {
        MentionSource::Canvas {
            canvas_id,
            canvas_name,
            node_id,
            node_name,
            output_id,
            output_name,
        } => {
            if canvas_id.trim().is_empty()
                || canvas_name.trim().is_empty()
                || node_id.trim().is_empty()
                || node_name.trim().is_empty()
            {
                return Err(AgentError::MentionInvalid);
            }
            match (output_id, output_name) {
                (Some(id), Some(name)) => {
                    if data_type == "NODE" || id.trim().is_empty() || name.trim().is_empty() {
                        return Err(AgentError::MentionInvalid);
                    }
                }
                (None, None) => {}
                (Some(_), None) | (None, Some(_)) => {
                    return Err(AgentError::MentionInvalid);
                }
            }
            Ok(())
        }
        MentionSource::Asset { path } => {
            if path.trim().is_empty() || path.len() > MAX_MENTION_PATH_BYTES {
                return Err(AgentError::MentionInvalid);
            }
            Ok(())
        }
        MentionSource::Template { id, template_kind } => {
            if id.trim().is_empty() || template_kind.trim().is_empty() {
                return Err(AgentError::MentionInvalid);
            }
            Ok(())
        }
    }
}

fn validate_data_type_and_value(data_type: &str, value: &Value) -> Result<(), AgentError> {
    let valid = match data_type {
        "NODE" => match value {
            Value::Null => true,
            Value::String(text) => text.is_empty(),
            Value::Object(map) => map.is_empty(),
            _ => false,
        },
        "STRING" => value.is_string(),
        "INT" => value.is_i64() || value.is_u64(),
        "FLOAT" => value.is_number(),
        "BOOLEAN" => value.is_boolean(),
        "IMAGE" => media_object_matches_prefix(value, "image/"),
        "VIDEO" => media_object_matches_prefix(value, "video/"),
        "AUDIO" => media_object_matches_prefix(value, "audio/"),
        "FILE" | "DOCUMENT" => media_object_has_fields(value),
        "REFERENCE" => reference_address(value),
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err(AgentError::MentionInvalid)
    }
}

fn reference_address(value: &Value) -> bool {
    let Value::String(address) = value else {
        return false;
    };
    let trimmed = address.trim();
    !trimmed.is_empty()
        && trimmed == address
        && !address.chars().any(char::is_control)
}

fn media_object_has_fields(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    let Some(url) = object.get("url").and_then(Value::as_str) else {
        return false;
    };
    let Some(mime_type) = object.get("mimeType").and_then(Value::as_str) else {
        return false;
    };
    !url.trim().is_empty() && !mime_type.trim().is_empty()
}

fn media_object_matches_prefix(value: &Value, prefix: &str) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    let Some(url) = object.get("url").and_then(Value::as_str) else {
        return false;
    };
    let Some(mime_type) = object.get("mimeType").and_then(Value::as_str) else {
        return false;
    };
    !url.trim().is_empty() && mime_type.trim().to_ascii_lowercase().starts_with(prefix)
}

fn validate_value_shape(
    value: &Value,
    depth: usize,
    element_count: &mut usize,
) -> Result<(), AgentError> {
    if depth > MAX_MENTION_VALUE_DEPTH {
        return Err(AgentError::MentionInvalid);
    }
    *element_count = element_count.saturating_add(1);
    if *element_count > MAX_MENTION_VALUE_ELEMENTS {
        return Err(AgentError::MentionInvalid);
    }
    match value {
        Value::Array(items) => {
            for item in items {
                validate_value_shape(item, depth + 1, element_count)?;
            }
        }
        Value::Object(map) => {
            for child in map.values() {
                validate_value_shape(child, depth + 1, element_count)?;
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
    Ok(())
}

pub(crate) fn extract_marker_ids(content: &str) -> Result<Vec<String>, AgentError> {
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    let mut rest = content;
    while let Some(start) = rest.find(MENTION_PREFIX) {
        let after_prefix = &rest[start + MENTION_PREFIX.len()..];
        let Some(end) = after_prefix.find(MENTION_SUFFIX) else {
            return Err(AgentError::MentionInvalid);
        };
        let id = &after_prefix[..end];
        if id.is_empty() || uuid::Uuid::parse_str(id).is_err() {
            return Err(AgentError::MentionInvalid);
        }
        if !seen.insert(id.to_owned()) {
            return Err(AgentError::MentionInvalid);
        }
        ids.push(id.to_owned());
        rest = &after_prefix[end + MENTION_SUFFIX.len()..];
    }
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::validate_mentions;
    use crate::contracts::{AgentError, AgentMention, MentionSource};

    fn mention(data_type: &str, value: Value) -> AgentMention {
        AgentMention {
            id: uuid::Uuid::new_v4().to_string(),
            label: "Linxiao".to_owned(),
            source: MentionSource::Canvas {
                canvas_id: "canvases/main.json".to_owned(),
                canvas_name: "main".to_owned(),
                node_id: "n1".to_owned(),
                node_name: "Linxiao".to_owned(),
                output_id: None,
                output_name: None,
            },
            data_type: data_type.to_owned(),
            value,
        }
    }

    #[test]
    fn reference_mentions_accept_canonical_addresses() {
        for address in ["linxiao", "linxiao/young", "extras/style/outline"] {
            validate_mentions("", &[mention("REFERENCE", json!(address))])
                .unwrap_or_else(|error| panic!("{address} was rejected: {error:?}"));
        }
    }

    #[test]
    fn reference_mentions_reject_values_that_are_not_canonical_addresses() {
        for value in [
            json!(""),
            json!("   "),
            json!(" linxiao"),
            json!("linxiao "),
            json!("linxiao\n"),
            json!("linxiao\u{0}"),
            json!(42),
            Value::Null,
            json!({ "address": "linxiao" }),
        ] {
            assert_eq!(
                validate_mentions("", &[mention("REFERENCE", value.clone())]),
                Err(AgentError::MentionInvalid),
                "{value} was accepted"
            );
        }
        assert_eq!(
            validate_mentions("", &[mention("entity", json!("linxiao"))]),
            Err(AgentError::MentionInvalid)
        );
    }
}
