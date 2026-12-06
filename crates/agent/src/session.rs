use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};

use crate::contracts::AgentError;

pub(crate) const SESSION_VERSION: u32 = 3;

#[derive(Clone, Debug)]
pub(crate) struct SessionEntry {
    pub raw: Map<String, Value>,
    pub id: String,
    pub parent_id: Option<String>,
    pub timestamp: String,
    pub entry_type: String,
}

impl SessionEntry {
    pub(crate) fn custom_type(&self) -> Option<&str> {
        self.raw.get("customType").and_then(Value::as_str)
    }

    pub(crate) fn data(&self) -> Option<&Value> {
        self.raw.get("data")
    }

    pub(crate) fn details(&self) -> Option<&Value> {
        self.raw.get("details")
    }

    pub(crate) fn message(&self) -> Option<&Map<String, Value>> {
        self.raw.get("message").and_then(Value::as_object)
    }

    pub(crate) fn role(&self) -> Option<&str> {
        self.message()?.get("role").and_then(Value::as_str)
    }

    pub(crate) fn content(&self) -> Option<&Value> {
        self.message()?.get("content")
    }

    pub(crate) fn text_content(&self) -> String {
        let Some(content) = self.content() else {
            return String::new();
        };
        match content {
            Value::String(text) => text.clone(),
            Value::Array(parts) => parts
                .iter()
                .filter_map(|part| {
                    let object = part.as_object()?;
                    if object.get("type").and_then(Value::as_str) == Some("text") {
                        object
                            .get("text")
                            .and_then(Value::as_str)
                            .map(str::to_owned)
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
                .join(""),
            _ => String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConfirmedError {
    pub(crate) line: usize,
    pub(crate) offset: usize,
}

#[derive(Clone, Debug)]
struct ConfirmedParts {
    header: Option<Map<String, Value>>,
    entries: Vec<SessionEntry>,
    version: u32,
    error: Option<ConfirmedError>,
}

impl ConfirmedParts {
    fn into_document(self, readonly: bool) -> SessionDocument {
        let index = self
            .entries
            .iter()
            .enumerate()
            .map(|(position, entry)| (entry.id.clone(), position))
            .collect();
        let leaf = self.entries.last().map(|entry| entry.id.clone());
        SessionDocument {
            header: self.header.unwrap_or_default(),
            entries: self.entries,
            index,
            leaf,
            version: self.version,
            readonly,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ConfirmedSession {
    bytes: Vec<u8>,
    parts: ConfirmedParts,
}

impl ConfirmedSession {
    pub(crate) fn document(&self) -> SessionDocument {
        self.parts.clone().into_document(true)
    }

    pub(crate) fn readonly(&self) -> bool {
        self.parts.error.is_some()
            || self.parts.header.is_none()
            || self.parts.version > SESSION_VERSION
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub(crate) fn error(&self) -> Option<&ConfirmedError> {
        self.parts.error.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn entries(&self) -> &[SessionEntry] {
        &self.parts.entries
    }
}

pub(crate) struct SessionDocument {
    header: Map<String, Value>,
    entries: Vec<SessionEntry>,
    index: HashMap<String, usize>,
    leaf: Option<String>,
    version: u32,
    readonly: bool,
}

impl SessionDocument {
    pub(crate) fn new(session_id: String, timestamp: String, cwd: String) -> Self {
        let mut header = Map::new();
        header.insert("type".to_owned(), Value::String("session".to_owned()));
        header.insert("id".to_owned(), Value::String(session_id));
        header.insert("timestamp".to_owned(), Value::String(timestamp));
        header.insert("cwd".to_owned(), Value::String(cwd));
        header.insert("version".to_owned(), Value::from(SESSION_VERSION));
        Self {
            header,
            entries: Vec::new(),
            index: HashMap::new(),
            leaf: None,
            version: SESSION_VERSION,
            readonly: false,
        }
    }

    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, AgentError> {
        let parts = parse_confirmed_parts(bytes);
        if parts.header.is_none() || parts.error.is_some() {
            return Err(AgentError::SessionInvalid);
        }
        let mut document = parts.into_document(false);
        if document.version == 1 {
            document.upgrade_v1();
        }
        if document.version == 2 {
            document.upgrade_v2();
        }
        document.validate_structure()?;
        if let Some(last) = document.entries.last() {
            document.leaf = Some(last.id.clone());
        }
        document.readonly = document.version > SESSION_VERSION;
        Ok(document)
    }

    pub(crate) fn parse_confirmed_prefix(bytes: &[u8]) -> ConfirmedSession {
        ConfirmedSession {
            bytes: bytes.to_vec(),
            parts: parse_confirmed_parts(bytes),
        }
    }

    fn push_raw(&mut self, mut raw: Map<String, Value>) -> Result<(), AgentError> {
        let entry_type = raw
            .get("type")
            .and_then(Value::as_str)
            .ok_or(AgentError::SessionInvalid)?
            .to_owned();
        let timestamp = raw
            .get("timestamp")
            .and_then(Value::as_str)
            .unwrap_or("1970-01-01T00:00:00.000Z")
            .to_owned();
        if raw.get("timestamp").is_none() {
            raw.insert("timestamp".to_owned(), Value::String(timestamp.clone()));
        }
        let id = match raw.get("id").and_then(Value::as_str) {
            Some(id) if !id.is_empty() => id.to_owned(),
            _ => {
                if self.version == 1 {
                    let id = uuid::Uuid::new_v4().to_string();
                    raw.insert("id".to_owned(), Value::String(id.clone()));
                    id
                } else {
                    return Err(AgentError::SessionInvalid);
                }
            }
        };
        let parent_id = match raw.get("parentId") {
            Some(Value::String(parent)) if !parent.is_empty() => Some(parent.clone()),
            Some(Value::Null) => None,
            Some(_) => return Err(AgentError::SessionInvalid),
            None => {
                if self.version == 1 {
                    let parent = self.leaf.clone();
                    raw.insert(
                        "parentId".to_owned(),
                        parent
                            .as_ref()
                            .map(|id| Value::String(id.clone()))
                            .unwrap_or(Value::Null),
                    );
                    parent
                } else {
                    return Err(AgentError::SessionInvalid);
                }
            }
        };
        if let Some(parent) = &parent_id
            && !self.index.contains_key(parent)
        {
            return Err(AgentError::SessionInvalid);
        }
        if self.index.contains_key(&id) {
            return Err(AgentError::SessionInvalid);
        }
        let position = self.entries.len();
        self.index.insert(id.clone(), position);
        self.leaf = Some(id.clone());
        self.entries.push(SessionEntry {
            raw,
            id,
            parent_id,
            timestamp,
            entry_type,
        });
        Ok(())
    }

    fn upgrade_v1(&mut self) {
        let mut first_kept = Vec::new();
        for (position, entry) in self.entries.iter().enumerate() {
            if entry.entry_type == "compaction"
                && let Some(index) = entry.raw.get("firstKeptEntryIndex").and_then(Value::as_u64)
            {
                first_kept.push((position, index as usize));
            }
        }
        for (position, index) in first_kept {
            if let Some(target) = self.entries.get(index).map(|entry| entry.id.clone())
                && let Some(entry) = self.entries.get_mut(position)
            {
                entry.raw.remove("firstKeptEntryIndex");
                entry
                    .raw
                    .insert("firstKeptEntryId".to_owned(), Value::String(target));
            }
        }
    }

    fn upgrade_v2(&mut self) {
        for entry in &mut self.entries {
            let is_hook = entry
                .message()
                .and_then(|message| message.get("role"))
                .and_then(Value::as_str)
                == Some("hookMessage");
            if !is_hook {
                continue;
            }
            let message = entry.message().cloned().unwrap_or_default();
            let custom_type = message
                .get("customType")
                .and_then(Value::as_str)
                .unwrap_or("hookMessage")
                .to_owned();
            let data = message
                .get("content")
                .cloned()
                .or_else(|| message.get("data").cloned())
                .unwrap_or(Value::Null);
            entry
                .raw
                .insert("type".to_owned(), Value::String("custom".to_owned()));
            entry
                .raw
                .insert("customType".to_owned(), Value::String(custom_type));
            entry.raw.insert("data".to_owned(), data);
            entry.raw.remove("message");
            entry.entry_type = "custom".to_owned();
        }
    }

    fn validate_structure(&mut self) -> Result<(), AgentError> {
        let mut seen = HashSet::new();
        for entry in &self.entries {
            if !seen.insert(entry.id.clone()) {
                return Err(AgentError::SessionInvalid);
            }
            if let Some(parent) = &entry.parent_id
                && !seen.contains(parent)
            {
                return Err(AgentError::SessionInvalid);
            }
            if entry.raw.get("timestamp").is_none() {
                return Err(AgentError::SessionInvalid);
            }
        }
        Ok(())
    }

    pub(crate) fn encode(&self) -> Result<Vec<u8>, AgentError> {
        if self.readonly {
            return Err(AgentError::SessionInvalid);
        }
        let mut header = self.header.clone();
        header.insert("version".to_owned(), Value::from(SESSION_VERSION));
        let mut output = String::new();
        output.push_str(
            &serde_json::to_string(&Value::Object(header))
                .map_err(|_| AgentError::SessionInvalid)?,
        );
        output.push('\n');
        for entry in &self.entries {
            output.push_str(
                &serde_json::to_string(&Value::Object(entry.raw.clone()))
                    .map_err(|_| AgentError::SessionInvalid)?,
            );
            output.push('\n');
        }
        Ok(output.into_bytes())
    }

    pub(crate) fn header_id(&self) -> String {
        self.header
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    }

    pub(crate) fn parent_session(&self) -> Option<String> {
        self.header
            .get("parentSession")
            .and_then(Value::as_str)
            .map(str::to_owned)
    }

    pub(crate) fn set_parent_session(&mut self, parent: &str) {
        self.header
            .insert("parentSession".to_owned(), Value::String(parent.to_owned()));
    }

    pub(crate) fn cwd(&self) -> String {
        self.header
            .get("cwd")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    }

    #[cfg(test)]
    pub(crate) fn version(&self) -> u32 {
        self.version
    }

    pub(crate) fn readonly(&self) -> bool {
        self.readonly
    }

    #[cfg(test)]
    pub(crate) fn entries(&self) -> &[SessionEntry] {
        &self.entries
    }

    pub(crate) fn entry(&self, id: &str) -> Option<&SessionEntry> {
        self.index
            .get(id)
            .and_then(|position| self.entries.get(*position))
    }

    pub(crate) fn branch(&self) -> Vec<&SessionEntry> {
        let mut branch = Vec::new();
        let mut current = self.leaf.clone();
        while let Some(id) = current {
            let Some(entry) = self.entry(&id) else {
                break;
            };
            branch.push(entry);
            current = entry.parent_id.clone();
        }
        branch.reverse();
        branch
    }

    pub(crate) fn set_leaf(&mut self, entry_id: Option<String>) -> Result<(), AgentError> {
        if let Some(id) = &entry_id
            && !self.index.contains_key(id)
        {
            return Err(AgentError::SessionInvalid);
        }
        self.leaf = entry_id;
        Ok(())
    }

    pub(crate) fn append_entry(
        &mut self,
        mut raw: Map<String, Value>,
    ) -> Result<String, AgentError> {
        if self.readonly {
            return Err(AgentError::SessionInvalid);
        }
        let id = uuid::Uuid::new_v4().to_string();
        raw.insert("id".to_owned(), Value::String(id.clone()));
        raw.insert(
            "parentId".to_owned(),
            self.leaf
                .as_ref()
                .map(|parent| Value::String(parent.clone()))
                .unwrap_or(Value::Null),
        );
        self.push_raw(raw)?;
        Ok(id)
    }

    pub(crate) fn append_message(
        &mut self,
        role: &str,
        content: Value,
        timestamp: &str,
    ) -> Result<String, AgentError> {
        let mut message = Map::new();
        message.insert("role".to_owned(), Value::String(role.to_owned()));
        message.insert("content".to_owned(), content);
        let mut raw = Map::new();
        raw.insert("type".to_owned(), Value::String("message".to_owned()));
        raw.insert("timestamp".to_owned(), Value::String(timestamp.to_owned()));
        raw.insert("message".to_owned(), Value::Object(message));
        self.append_entry(raw)
    }

    pub(crate) fn append_message_map(
        &mut self,
        message: Map<String, Value>,
        timestamp: &str,
    ) -> Result<String, AgentError> {
        let mut raw = Map::new();
        raw.insert("type".to_owned(), Value::String("message".to_owned()));
        raw.insert("timestamp".to_owned(), Value::String(timestamp.to_owned()));
        raw.insert("message".to_owned(), Value::Object(message));
        self.append_entry(raw)
    }

    pub(crate) fn append_custom(
        &mut self,
        custom_type: &str,
        data: Value,
        timestamp: &str,
    ) -> Result<String, AgentError> {
        let mut raw = Map::new();
        raw.insert("type".to_owned(), Value::String("custom".to_owned()));
        raw.insert("timestamp".to_owned(), Value::String(timestamp.to_owned()));
        raw.insert(
            "customType".to_owned(),
            Value::String(custom_type.to_owned()),
        );
        raw.insert("data".to_owned(), data);
        self.append_entry(raw)
    }

    pub(crate) fn append_custom_message(
        &mut self,
        custom_type: &str,
        content: String,
        display: bool,
        details: Option<Value>,
        timestamp: &str,
    ) -> Result<String, AgentError> {
        let mut raw = Map::new();
        raw.insert(
            "type".to_owned(),
            Value::String("custom_message".to_owned()),
        );
        raw.insert("timestamp".to_owned(), Value::String(timestamp.to_owned()));
        raw.insert(
            "customType".to_owned(),
            Value::String(custom_type.to_owned()),
        );
        raw.insert("content".to_owned(), Value::String(content));
        raw.insert("display".to_owned(), Value::Bool(display));
        if let Some(details) = details {
            raw.insert("details".to_owned(), details);
        }
        self.append_entry(raw)
    }

    pub(crate) fn append_session_info(
        &mut self,
        name: &str,
        timestamp: &str,
    ) -> Result<String, AgentError> {
        let mut data = Map::new();
        data.insert("name".to_owned(), Value::String(name.to_owned()));
        self.append_custom("session_info", Value::Object(data), timestamp)
    }

    pub(crate) fn append_model_change(
        &mut self,
        provider: &str,
        model: &str,
        timestamp: &str,
    ) -> Result<String, AgentError> {
        let mut data = Map::new();
        data.insert("provider".to_owned(), Value::String(provider.to_owned()));
        data.insert("modelId".to_owned(), Value::String(model.to_owned()));
        self.append_custom("model_change", Value::Object(data), timestamp)
    }

    pub(crate) fn append_thinking_level_change(
        &mut self,
        level: providers::ThinkingLevel,
        timestamp: &str,
    ) -> Result<String, AgentError> {
        let mut data = Map::new();
        data.insert(
            "thinkingLevel".to_owned(),
            serde_json::to_value(level).map_err(|_| AgentError::SessionInvalid)?,
        );
        self.append_custom("thinking_level_change", Value::Object(data), timestamp)
    }

    pub(crate) fn append_reasoning(
        &mut self,
        level: Option<providers::ThinkingLevel>,
        timestamp: &str,
    ) -> Result<String, AgentError> {
        let mut data = Map::new();
        data.insert(
            "thinkingLevel".to_owned(),
            level
                .map(serde_json::to_value)
                .transpose()
                .map_err(|_| AgentError::SessionInvalid)?
                .unwrap_or(Value::Null),
        );
        self.append_custom("openflowReasoning", Value::Object(data), timestamp)
    }

    pub(crate) fn append_compaction(
        &mut self,
        summary: &str,
        first_kept_entry_id: &str,
        tokens_before: u64,
        usage: Option<providers::TokenUsage>,
        timestamp: &str,
    ) -> Result<String, AgentError> {
        let mut raw = Map::new();
        raw.insert("type".to_owned(), Value::String("compaction".to_owned()));
        raw.insert("timestamp".to_owned(), Value::String(timestamp.to_owned()));
        raw.insert("summary".to_owned(), Value::String(summary.to_owned()));
        raw.insert(
            "firstKeptEntryId".to_owned(),
            Value::String(first_kept_entry_id.to_owned()),
        );
        raw.insert("tokensBefore".to_owned(), Value::from(tokens_before));
        if let Some(usage) = usage {
            raw.insert("usage".to_owned(), crate::contracts::usage_to_value(&usage));
        }
        self.append_entry(raw)
    }

    pub(crate) fn name(&self) -> Option<String> {
        self.branch().into_iter().rev().find_map(|entry| {
            if entry.custom_type()? != "session_info" {
                return None;
            }
            entry.data()?.get("name")?.as_str().map(str::to_owned)
        })
    }

    pub(crate) fn first_user_text(&self) -> Option<String> {
        self.branch()
            .into_iter()
            .find(|entry| entry.role() == Some("user"))
            .map(|entry| entry.text_content())
            .filter(|text| !text.trim().is_empty())
    }

    pub(crate) fn message_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| {
                matches!(
                    entry.role(),
                    Some("user") | Some("assistant") | Some("toolResult")
                )
            })
            .count()
    }

    pub(crate) fn modified_ms(&self) -> i64 {
        self.entries
            .last()
            .map(|entry| parse_timestamp_ms(&entry.timestamp))
            .unwrap_or_else(|| parse_timestamp_ms(&self.header_timestamp()))
    }

    fn header_timestamp(&self) -> String {
        self.header
            .get("timestamp")
            .and_then(Value::as_str)
            .unwrap_or("1970-01-01T00:00:00.000Z")
            .to_owned()
    }

    pub(crate) fn provider_model(&self) -> Option<(String, String)> {
        for entry in self.branch().into_iter().rev() {
            if entry.role() == Some("assistant")
                && let Some(message) = entry.message()
                && let Some(provider) = message.get("provider").and_then(Value::as_str)
                && let Some(model) = message.get("model").and_then(Value::as_str)
            {
                return Some((provider.to_owned(), model.to_owned()));
            }
            if entry.entry_type == "model_change"
                && let Some(data) = entry.data()
                && let Some(provider) = data.get("provider").and_then(Value::as_str)
                && let Some(model) = data.get("modelId").and_then(Value::as_str)
            {
                return Some((provider.to_owned(), model.to_owned()));
            }
        }
        None
    }

    pub(crate) fn thinking_level(&self) -> Option<providers::ThinkingLevel> {
        for entry in self.branch().into_iter().rev() {
            if entry.custom_type() == Some("openflowReasoning")
                && let Some(value) = entry
                    .data()
                    .and_then(|data| data.get("thinkingLevel"))
                    .and_then(Value::as_str)
            {
                return providers::ThinkingLevel::parse(value);
            }
            if entry.entry_type == "thinking_level_change"
                && let Some(value) = entry
                    .data()
                    .and_then(|data| data.get("thinkingLevel"))
                    .and_then(Value::as_str)
            {
                return providers::ThinkingLevel::parse(value);
            }
        }
        None
    }

    pub(crate) fn plan_active(&self) -> bool {
        self.branch()
            .into_iter()
            .rev()
            .find(|entry| entry.custom_type() == Some("openflowPlanMode"))
            .and_then(|entry| entry.data())
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    pub(crate) fn set_plan(&mut self, active: bool, timestamp: &str) -> Result<(), AgentError> {
        if self.plan_active() != active {
            self.append_custom("openflowPlanMode", Value::Bool(active), timestamp)?;
        }
        Ok(())
    }

    pub(crate) fn goal_value(&self) -> Option<Value> {
        self.branch()
            .into_iter()
            .rev()
            .find(|entry| entry.custom_type() == Some("openflowGoal"))
            .and_then(|entry| entry.data())
            .and_then(|value| {
                if value.is_null() {
                    None
                } else {
                    Some(value.clone())
                }
            })
    }

    pub(crate) fn set_goal(
        &mut self,
        goal: Option<&Value>,
        timestamp: &str,
    ) -> Result<(), AgentError> {
        self.append_custom(
            "openflowGoal",
            goal.cloned().unwrap_or(Value::Null),
            timestamp,
        )?;
        Ok(())
    }

    pub(crate) fn subagent_entries(&self) -> Vec<Value> {
        self.entries
            .iter()
            .filter(|entry| entry.custom_type() == Some("openflowSubAgent"))
            .filter_map(|entry| entry.data().cloned())
            .collect()
    }

    pub(crate) fn subagent_info(&self) -> Option<Value> {
        self.branch()
            .into_iter()
            .rev()
            .find(|entry| entry.custom_type() == Some("openflowSubAgentInfo"))
            .and_then(|entry| entry.data().cloned())
    }

    pub(crate) fn append_subagent(
        &mut self,
        agent: &SubAgentRecord,
        timestamp: &str,
    ) -> Result<String, AgentError> {
        self.append_custom(
            "openflowSubAgent",
            serde_json::to_value(agent).map_err(|_| AgentError::SessionInvalid)?,
            timestamp,
        )
    }

    pub(crate) fn append_subagent_info(
        &mut self,
        agent: &SubAgentRecord,
        timestamp: &str,
    ) -> Result<String, AgentError> {
        self.append_custom(
            "openflowSubAgentInfo",
            serde_json::to_value(agent).map_err(|_| AgentError::SessionInvalid)?,
            timestamp,
        )
    }

    pub(crate) fn append_timing(
        &mut self,
        output_tokens: u64,
        decode_ms: u64,
        timestamp: &str,
    ) -> Result<String, AgentError> {
        let mut data = Map::new();
        data.insert("outputTokens".to_owned(), Value::from(output_tokens));
        data.insert("decodeMs".to_owned(), Value::from(decode_ms));
        self.append_custom("openflowTiming", Value::Object(data), timestamp)
    }

    pub(crate) fn offloaded_images(&self) -> (HashSet<String>, HashSet<String>) {
        let mut images = HashSet::new();
        let mut thinking = HashSet::new();
        for entry in self.branch() {
            if entry.custom_type() != Some("openflowImageOffload") {
                continue;
            }
            let Some(data) = entry.data() else {
                continue;
            };
            if let Some(items) = data.get("images").and_then(Value::as_array) {
                for item in items {
                    if let Some(id) = item.as_str() {
                        images.insert(id.to_owned());
                    }
                }
            }
            if let Some(items) = data.get("thinking").and_then(Value::as_array) {
                for item in items {
                    if let Some(key) = item.as_str() {
                        thinking.insert(key.to_owned());
                    }
                }
            }
        }
        (images, thinking)
    }

    pub(crate) fn branch_document(
        &self,
        entry_id: Option<&str>,
        reply_to: Option<&str>,
        session_id: String,
        timestamp: String,
    ) -> Result<Self, AgentError> {
        if entry_id.is_some() == reply_to.is_some() {
            return Err(AgentError::InvalidCommand("branch".to_owned()));
        }
        let branch = self.branch();
        let index = if let Some(reply_to) = reply_to {
            branch
                .iter()
                .position(|entry| entry.id == reply_to)
                .ok_or(AgentError::InvalidCommand("branch".to_owned()))?
        } else {
            branch
                .iter()
                .position(|entry| Some(entry.id.as_str()) == entry_id)
                .ok_or(AgentError::InvalidCommand("branch".to_owned()))?
        };
        let selected = branch
            .get(index)
            .ok_or(AgentError::InvalidCommand("branch".to_owned()))?;
        if reply_to.is_some() && !is_task_boundary(selected) {
            return Err(AgentError::InvalidCommand("branch".to_owned()));
        }
        if entry_id.is_some() && !matches!(selected.role(), Some("user") | Some("assistant")) {
            return Err(AgentError::InvalidCommand("branch".to_owned()));
        }
        let end = if reply_to.is_some() {
            let next = branch
                .iter()
                .enumerate()
                .skip(index + 1)
                .find(|(_, entry)| is_task_boundary(entry))
                .map(|(position, _)| position)
                .unwrap_or(branch.len());
            if !branch[index + 1..next]
                .iter()
                .any(|entry| entry.role() == Some("assistant"))
            {
                return Err(AgentError::InvalidCommand("branch".to_owned()));
            }
            next
        } else if selected.role() == Some("user") {
            index + 1
        } else {
            branch
                .iter()
                .enumerate()
                .skip(index + 1)
                .find(|(_, entry)| is_task_boundary(entry))
                .map(|(position, _)| position)
                .unwrap_or(branch.len())
        };
        let retained = &branch[..end];
        let source_name = self
            .name()
            .or_else(|| self.first_user_text())
            .unwrap_or_else(|| "新对话".to_owned());
        let mut target = Self::new(session_id, timestamp.clone(), self.cwd());
        let mut previous: Option<String> = None;
        let mut copied_ids = HashSet::new();
        for entry in retained {
            if matches!(
                entry.custom_type(),
                Some("openflowSubAgentInfo") | Some("openflowSubAgent")
            ) {
                continue;
            }
            let mut raw = entry.raw.clone();
            raw.insert(
                "parentId".to_owned(),
                previous
                    .as_ref()
                    .map(|id| Value::String(id.clone()))
                    .unwrap_or(Value::Null),
            );
            if entry.entry_type == "compaction"
                && let Some(first) = raw.get("firstKeptEntryId").and_then(Value::as_str)
                && !copied_ids.contains(first)
                && let Some(previous) = &previous
            {
                raw.insert(
                    "firstKeptEntryId".to_owned(),
                    Value::String(previous.clone()),
                );
            }
            let id = raw
                .get("id")
                .and_then(Value::as_str)
                .ok_or(AgentError::SessionInvalid)?
                .to_owned();
            target.push_raw(raw)?;
            copied_ids.insert(id.clone());
            previous = Some(id);
        }
        let name = format!(
            "{} · 分支",
            source_name.chars().take(75).collect::<String>()
        );
        target.append_session_info(&name, &timestamp)?;
        Ok(target)
    }

    pub(crate) fn apply_delete(
        &mut self,
        entry_ids: &[String],
        reply_to: Option<&str>,
        timestamp: &str,
    ) -> Result<(), AgentError> {
        let branch: Vec<String> = self.branch().iter().map(|entry| entry.id.clone()).collect();
        let mut targets = Vec::new();
        if let Some(reply_to) = reply_to {
            let Some(index) = branch
                .iter()
                .position(|id| self.entry(id).is_some_and(|entry| entry.id == reply_to))
            else {
                return Err(AgentError::InvalidCommand("message".to_owned()));
            };
            if !self.entry(&branch[index]).is_some_and(is_task_boundary) {
                return Err(AgentError::InvalidCommand("message".to_owned()));
            }
            let next = branch
                .iter()
                .enumerate()
                .skip(index + 1)
                .find(|(_, id)| self.entry(id).is_some_and(is_task_boundary))
                .map(|(position, _)| position)
                .unwrap_or(branch.len());
            for id in &branch[index + 1..next] {
                if self
                    .entry(id)
                    .is_some_and(|entry| entry.role() == Some("assistant"))
                {
                    targets.push(id.clone());
                }
            }
        } else {
            for id in entry_ids {
                let Some(entry) = self.entry(id) else {
                    return Err(AgentError::InvalidCommand("message".to_owned()));
                };
                if !matches!(entry.role(), Some("user") | Some("assistant")) {
                    return Err(AgentError::InvalidCommand("message".to_owned()));
                }
                targets.push(id.clone());
            }
        }
        if targets.is_empty() {
            return Ok(());
        }
        let target_set: HashSet<String> = targets.iter().cloned().collect();
        let mut removed = target_set.clone();
        let mut tool_call_ids = HashSet::new();
        for target in &targets {
            if let Some(entry) = self.entry(target)
                && entry.role() == Some("assistant")
            {
                collect_tool_calls(entry, &mut tool_call_ids);
            }
        }
        for entry in &self.entries {
            if entry
                .parent_id
                .as_ref()
                .is_some_and(|parent| removed.contains(parent))
            {
                removed.insert(entry.id.clone());
            }
            if entry.role() == Some("toolResult")
                && entry
                    .message()
                    .and_then(|message| message.get("toolCallId"))
                    .and_then(Value::as_str)
                    .is_some_and(|id| tool_call_ids.contains(id))
            {
                removed.insert(entry.id.clone());
            }
            if (entry.custom_type() == Some("openflowUserMessage")
                || entry.custom_type() == Some("openflowAttachments"))
                && entry
                    .data()
                    .and_then(|data| data.get("messageId"))
                    .and_then(Value::as_str)
                    .is_some_and(|id| target_set.contains(id))
            {
                removed.insert(entry.id.clone());
            }
            if entry.entry_type == "label"
                && entry
                    .raw
                    .get("targetId")
                    .and_then(Value::as_str)
                    .is_some_and(|id| removed.contains(id))
            {
                removed.insert(entry.id.clone());
            }
            if entry.entry_type == "compaction"
                && entry
                    .raw
                    .get("firstKeptEntryId")
                    .and_then(Value::as_str)
                    .is_some_and(|id| removed.contains(id))
            {
                removed.insert(entry.id.clone());
            }
            if entry.entry_type == "branch_summary"
                && entry
                    .raw
                    .get("fromId")
                    .and_then(Value::as_str)
                    .is_some_and(|id| removed.contains(id))
            {
                removed.insert(entry.id.clone());
            }
        }
        for entry in &mut self.entries {
            if !removed.contains(&entry.id) {
                continue;
            }
            let is_user = matches!(entry.role(), Some("user"))
                || entry.custom_type() == Some("openflowDeletedUser");
            let delivery = entry.data().and_then(|data| data.get("delivery")).cloned();
            let mut raw = Map::new();
            raw.insert("type".to_owned(), Value::String("custom".to_owned()));
            raw.insert("id".to_owned(), Value::String(entry.id.clone()));
            raw.insert(
                "parentId".to_owned(),
                entry
                    .parent_id
                    .as_ref()
                    .map(|parent| Value::String(parent.clone()))
                    .unwrap_or(Value::Null),
            );
            raw.insert("timestamp".to_owned(), Value::String(timestamp.to_owned()));
            raw.insert(
                "customType".to_owned(),
                Value::String(if is_user {
                    "openflowDeletedUser".to_owned()
                } else {
                    "openflowDeletedEntry".to_owned()
                }),
            );
            if let Some(delivery) = delivery {
                let mut data = Map::new();
                data.insert("delivery".to_owned(), delivery);
                raw.insert("data".to_owned(), Value::Object(data));
            }
            entry.raw = raw;
            entry.entry_type = "custom".to_owned();
            entry.timestamp = timestamp.to_owned();
        }
        self.leaf = self.entries.last().map(|entry| entry.id.clone());
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SubAgentRecord {
    pub file: String,
    pub run_id: Option<String>,
    pub parent_file: String,
    pub name: String,
    pub task: String,
    pub status: String,
    pub result: Option<String>,
    pub provider_id: Option<String>,
    pub model_id: Option<String>,
    pub thinking_level: Option<String>,
}

fn parse_confirmed_parts(bytes: &[u8]) -> ConfirmedParts {
    let mut parts = ConfirmedParts {
        header: None,
        entries: Vec::new(),
        version: 1,
        error: None,
    };
    let mut document = SessionDocument {
        header: Map::new(),
        entries: Vec::new(),
        index: HashMap::new(),
        leaf: None,
        version: 1,
        readonly: true,
    };
    let mut offset = 0usize;
    let mut saw_content = false;
    for (index, segment) in bytes.split(|byte| *byte == b'\n').enumerate() {
        let line_offset = offset;
        offset += segment.len() + 1;
        let line_number = index + 1;
        let line = segment.trim_ascii();
        if line.is_empty() {
            continue;
        }
        saw_content = true;
        if parts.header.is_none() {
            match parse_header(line) {
                Ok((header, version)) => {
                    document.header = header.clone();
                    document.version = version;
                    parts.header = Some(header);
                    parts.version = version;
                }
                Err(_) => {
                    parts.error = Some(ConfirmedError {
                        line: line_number,
                        offset: line_offset,
                    });
                    break;
                }
            }
            continue;
        }
        let Some(raw) = serde_json::from_slice::<Value>(line)
            .ok()
            .and_then(|value| value.as_object().cloned())
        else {
            parts.error = Some(ConfirmedError {
                line: line_number,
                offset: line_offset,
            });
            break;
        };
        if raw.get("type").and_then(Value::as_str) == Some("session") {
            parts.error = Some(ConfirmedError {
                line: line_number,
                offset: line_offset,
            });
            break;
        }
        if document.push_raw(raw).is_err() {
            parts.error = Some(ConfirmedError {
                line: line_number,
                offset: line_offset,
            });
            break;
        }
    }
    if !saw_content {
        parts.error = Some(ConfirmedError { line: 1, offset: 0 });
    }
    parts.entries = document.entries;
    parts
}

fn parse_header(line: &[u8]) -> Result<(Map<String, Value>, u32), AgentError> {
    let value: Value = serde_json::from_slice(line).map_err(|_| AgentError::SessionInvalid)?;
    let mut header = value
        .as_object()
        .cloned()
        .ok_or(AgentError::SessionInvalid)?;
    if header.get("type").and_then(Value::as_str) != Some("session") {
        return Err(AgentError::SessionInvalid);
    }
    if !header.get("id").is_some_and(|value| value.is_string()) {
        return Err(AgentError::SessionInvalid);
    }
    let version = header
        .get("version")
        .and_then(Value::as_u64)
        .map(|value| value as u32)
        .unwrap_or(1);
    if header.get("timestamp").is_none() {
        header.insert(
            "timestamp".to_owned(),
            Value::String("1970-01-01T00:00:00.000Z".to_owned()),
        );
    }
    Ok((header, version))
}

fn is_task_boundary(entry: &SessionEntry) -> bool {
    if entry.entry_type == "custom_message" && entry.custom_type() == Some("openflowGoalRound") {
        return true;
    }
    if entry.role() == Some("user") || entry.custom_type() == Some("openflowDeletedUser") {
        return true;
    }
    entry.custom_type() == Some("agentMessage")
        && entry
            .details()
            .and_then(|details| details.get("startsTurn"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
}

fn collect_tool_calls(entry: &SessionEntry, calls: &mut HashSet<String>) {
    let Some(content) = entry.content() else {
        return;
    };
    if let Some(parts) = content.as_array() {
        for part in parts {
            if part.get("type").and_then(Value::as_str) == Some("toolCall")
                && let Some(id) = part.get("id").and_then(Value::as_str)
            {
                calls.insert(id.to_owned());
            }
        }
    }
}

pub(crate) fn parse_timestamp_ms(text: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(text)
        .map(|value| value.timestamp_millis())
        .unwrap_or(0)
}

pub(crate) fn now_iso(clock: &dyn crate::contracts::Clock) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(clock.wall_time_ms())
        .or_else(|| chrono::DateTime::<chrono::Utc>::from_timestamp_millis(0))
        .map(|time| time.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap_or_else(|| "1970-01-01T00:00:00.000Z".to_owned())
}

pub(crate) fn new_session_document(
    session_id: String,
    cwd: String,
    timestamp: String,
) -> SessionDocument {
    SessionDocument::new(session_id, timestamp, cwd)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(id: &str, version: u32) -> String {
        format!(
            "{{\"type\":\"session\",\"id\":\"{id}\",\"timestamp\":\"2026-01-01T00:00:00.000Z\",\"cwd\":\"/tmp/project\",\"version\":{version}}}\n"
        )
    }

    #[test]
    fn v1_entries_are_chained_and_compaction_index_maps_to_id() {
        let mut bytes = header("s1", 1);
        bytes.push_str(
            "{\"type\":\"message\",\"timestamp\":\"2026-01-01T00:00:01.000Z\",\"message\":{\"role\":\"user\",\"content\":\"hi\"}}\n",
        );
        bytes.push_str(
            "{\"type\":\"compaction\",\"timestamp\":\"2026-01-01T00:00:02.000Z\",\"summary\":\"sum\",\"firstKeptEntryIndex\":0,\"tokensBefore\":10}\n",
        );
        let document = SessionDocument::parse(bytes.as_bytes()).unwrap();
        assert_eq!(document.version(), 1);
        assert_eq!(document.entries().len(), 2);
        assert!(document.entries()[0].raw.get("id").unwrap().is_string());
        assert_eq!(
            document.entries()[1].raw.get("firstKeptEntryId").unwrap(),
            document.entries()[0].raw.get("id").unwrap()
        );
        assert!(
            document.entries()[1]
                .raw
                .get("firstKeptEntryIndex")
                .is_none()
        );
        let encoded = document.encode().unwrap();
        let parsed = SessionDocument::parse(&encoded).unwrap();
        assert_eq!(parsed.version(), 3);
    }

    #[test]
    fn future_versions_are_read_only() {
        let bytes = header("s2", 99);
        let document = SessionDocument::parse(bytes.as_bytes()).unwrap();
        assert!(document.readonly());
        assert!(document.encode().is_err());
    }

    #[test]
    fn duplicate_ids_are_rejected() {
        let mut bytes = header("s3", 3);
        bytes.push_str("{\"type\":\"message\",\"id\":\"a\",\"parentId\":null,\"timestamp\":\"2026-01-01T00:00:01.000Z\",\"message\":{\"role\":\"user\",\"content\":\"hi\"}}\n");
        bytes.push_str("{\"type\":\"message\",\"id\":\"a\",\"parentId\":null,\"timestamp\":\"2026-01-01T00:00:02.000Z\",\"message\":{\"role\":\"user\",\"content\":\"again\"}}\n");
        assert!(SessionDocument::parse(bytes.as_bytes()).is_err());
    }

    #[test]
    fn confirmed_prefix_stops_at_first_unconfirmed_line() {
        let first = header("s4", 3);
        let second = "{\"type\":\"message\",\"id\":\"a\",\"parentId\":null,\"timestamp\":\"2026-01-01T00:00:01.000Z\",\"message\":{\"role\":\"user\",\"content\":\"kept\"}}\n";
        let third = "{\"type\":\"message\",\"id\":\"b\",\"parentId\":null,\"timestamp\":";
        let bytes = format!("{first}{second}{third}\n");
        let confirmed = SessionDocument::parse_confirmed_prefix(bytes.as_bytes());
        assert_eq!(confirmed.entries().len(), 1);
        assert_eq!(confirmed.entries()[0].id, "a");
        let error = confirmed.error().unwrap();
        assert_eq!(error.line, 3);
        assert_eq!(error.offset, first.len() + second.len());
        assert!(SessionDocument::parse(bytes.as_bytes()).is_err());
        let mut document = confirmed.document();
        assert!(document.readonly());
        assert!(document.encode().is_err());
        assert!(
            document
                .append_message(
                    "user",
                    Value::String("blocked".to_owned()),
                    "2026-01-01T00:00:02.000Z"
                )
                .is_err()
        );
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;
    use serde_json::json;

    fn document() -> SessionDocument {
        SessionDocument::new(
            "session-id".to_owned(),
            "2026-01-01T00:00:00.000Z".to_owned(),
            "/tmp/project".to_owned(),
        )
    }

    #[test]
    fn branch_keeps_retained_entries_and_adds_branch_name() {
        let mut source = document();
        let user = source
            .append_message(
                "user",
                Value::String("hello".to_owned()),
                "2026-01-01T00:00:01.000Z",
            )
            .unwrap();
        let assistant = source
            .append_message_map(
                json!({"role": "assistant", "content": [{"type": "text", "text": "hi"}]})
                    .as_object()
                    .unwrap()
                    .clone(),
                "2026-01-01T00:00:02.000Z",
            )
            .unwrap();
        source
            .append_subagent_info(
                &SubAgentRecord {
                    file: "child.jsonl".to_owned(),
                    run_id: None,
                    parent_file: "parent.jsonl".to_owned(),
                    name: "child".to_owned(),
                    task: "task".to_owned(),
                    status: "running".to_owned(),
                    result: None,
                    provider_id: None,
                    model_id: None,
                    thinking_level: None,
                },
                "2026-01-01T00:00:03.000Z",
            )
            .unwrap();
        let branch = source
            .branch_document(
                None,
                Some(&user),
                "branch-id".to_owned(),
                "2026-01-01T00:00:04.000Z".to_owned(),
            )
            .unwrap();
        assert_eq!(branch.name().as_deref(), Some("hello · 分支"));
        let ids: Vec<&str> = branch
            .branch()
            .iter()
            .map(|entry| entry.id.as_str())
            .collect();
        assert_eq!(
            ids,
            vec![
                user.as_str(),
                assistant.as_str(),
                branch.entries()[2].id.as_str()
            ]
        );
        assert!(
            branch
                .entries()
                .iter()
                .all(|entry| entry.custom_type() != Some("openflowSubAgentInfo"))
        );
    }

    #[test]
    fn delete_keeps_nodes_as_placeholders_and_removes_tool_results() {
        let mut source = document();
        let user = source
            .append_message(
                "user",
                Value::String("hello".to_owned()),
                "2026-01-01T00:00:01.000Z",
            )
            .unwrap();
        let assistant = source
            .append_message_map(
                json!({
                    "role": "assistant",
                    "content": [{"type": "toolCall", "id": "call-1", "name": "echo", "arguments": {}}]
                })
                .as_object()
                .unwrap()
                .clone(),
                "2026-01-01T00:00:02.000Z",
            )
            .unwrap();
        let tool = source
            .append_message_map(
                json!({
                    "role": "toolResult",
                    "toolCallId": "call-1",
                    "content": [{"type": "text", "text": "result"}]
                })
                .as_object()
                .unwrap()
                .clone(),
                "2026-01-01T00:00:03.000Z",
            )
            .unwrap();
        source
            .apply_delete(
                std::slice::from_ref(&assistant),
                None,
                "2026-01-01T00:00:04.000Z",
            )
            .unwrap();
        let deleted = source.entry(&assistant).unwrap();
        assert_eq!(deleted.custom_type(), Some("openflowDeletedEntry"));
        assert_eq!(
            source.entry(&tool).unwrap().custom_type(),
            Some("openflowDeletedEntry")
        );
        assert!(source.entry(&user).is_some());
    }
}

#[cfg(test)]
mod fixture_tests {
    use super::*;

    #[test]
    fn documented_fixtures_parse_and_round_trip() {
        for (name, bytes) in [
            (
                "v1",
                include_bytes!("../tests/fixtures/session-v1.jsonl").as_slice(),
            ),
            (
                "v2",
                include_bytes!("../tests/fixtures/session-v2.jsonl").as_slice(),
            ),
            (
                "v3",
                include_bytes!("../tests/fixtures/session-v3.jsonl").as_slice(),
            ),
        ] {
            let document = SessionDocument::parse(bytes).unwrap_or_else(|_| panic!("{name}"));
            let encoded = document.encode().unwrap_or_else(|_| panic!("{name}"));
            let reopened = SessionDocument::parse(&encoded).unwrap_or_else(|_| panic!("{name}"));
            assert_eq!(reopened.version(), 3);
        }
    }
}
