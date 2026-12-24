use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};

use crate::contracts::{
    AgentError, ContextLimit, ForkPoint, PluginContributionRecord, PluginPromptDropRecord,
    PluginPromptDropView, PluginPromptSnapshotRecord, PluginSessionParticipant, PluginSessionView,
    PromptDecision, PromptDecisionView,
};

pub(crate) const SESSION_VERSION: u32 = 1;
pub(crate) const SESSION_FORMAT: &str = "openflow-session";
pub(crate) const PLUGIN_PROMPT_SNAPSHOT_ENTRY: &str = "plugin_prompt_snapshot";
pub(crate) const PLUGIN_CONTRIBUTIONS_ENTRY: &str = "plugin_contributions";
pub(crate) const PLUGIN_PROMPT_DROPPED_ENTRY: &str = "plugin_prompt_dropped";
pub(crate) const PLUGIN_CONTEXT_ENTRY: &str = "plugin_context";
pub(crate) const PLUGIN_AUDIT_REF_ENTRY: &str = "openflowPluginAuditRef";

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PluginContextRecord {
    pub(crate) id: String,
    pub(crate) plugin_id: String,
    pub(crate) plugin_name: String,
    pub(crate) plugin_version: String,
    pub(crate) text: String,
    pub(crate) created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) consumed_by: Option<String>,
}

pub(crate) fn plugin_context_record(entry: &SessionEntry) -> Option<PluginContextRecord> {
    if entry.custom_type() != Some(PLUGIN_CONTEXT_ENTRY) {
        return None;
    }
    serde_json::from_value(entry.data()?.clone()).ok()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SessionNameSource {
    User,
    Auto,
}

#[derive(Clone, Debug)]
pub(crate) struct SessionEntry {
    pub raw: Map<String, Value>,
    pub id: String,
    pub parent_id: Option<String>,
    pub timestamp: String,
    pub entry_type: String,
    line: Option<String>,
}

impl SessionEntry {
    fn new(raw: Map<String, Value>, line: Option<String>) -> Result<Self, AgentError> {
        let entry_type = classify_record(&raw);
        let id = match raw.get("id").and_then(Value::as_str) {
            Some(id) if !id.is_empty() => id.to_owned(),
            _ if entry_type == "unknown" => uuid::Uuid::new_v4().to_string(),
            _ => return Err(AgentError::SessionInvalid),
        };
        let timestamp = match raw.get("timestamp").and_then(Value::as_str) {
            Some(timestamp) => timestamp.to_owned(),
            None if entry_type == "unknown" => String::new(),
            None => return Err(AgentError::SessionInvalid),
        };
        if entry_type == "compaction"
            && (!raw.get("replacement").is_some_and(Value::is_array)
                || raw.get("tokensBefore").and_then(Value::as_u64).is_none())
        {
            return Err(AgentError::SessionInvalid);
        }
        Ok(Self {
            raw,
            id,
            parent_id: None,
            timestamp,
            entry_type: entry_type.to_owned(),
            line,
        })
    }

    pub(crate) fn from_replacement_item(item: Value) -> Option<Self> {
        if let Some(custom) = item.get("openflowCustomEntry").and_then(Value::as_object) {
            let mut raw = Map::new();
            raw.insert(
                "id".to_owned(),
                Value::String(uuid::Uuid::new_v4().to_string()),
            );
            raw.insert(
                "timestamp".to_owned(),
                Value::String("1970-01-01T00:00:00.000Z".to_owned()),
            );
            raw.insert("customType".to_owned(), custom.get("customType")?.clone());
            raw.insert("data".to_owned(), custom.get("data")?.clone());
            return Self::new(raw, None).ok();
        }
        let mut raw = Map::new();
        raw.insert(
            "id".to_owned(),
            Value::String(uuid::Uuid::new_v4().to_string()),
        );
        raw.insert(
            "timestamp".to_owned(),
            Value::String("1970-01-01T00:00:00.000Z".to_owned()),
        );
        raw.insert("item".to_owned(), item);
        Self::new(raw, None).ok()
    }

    pub(crate) fn custom_type(&self) -> Option<&str> {
        self.raw.get("customType").and_then(Value::as_str)
    }

    pub(crate) fn data(&self) -> Option<&Value> {
        self.raw.get("data")
    }

    pub(crate) fn details(&self) -> Option<&Value> {
        match self.entry_type.as_str() {
            "message" => self.message()?.get("details"),
            "custom_message" => self.data()?.get("details"),
            _ => None,
        }
    }

    pub(crate) fn message(&self) -> Option<&Map<String, Value>> {
        self.raw.get("item").and_then(Value::as_object)
    }

    pub(crate) fn role(&self) -> Option<&str> {
        self.message()?.get("role").and_then(Value::as_str)
    }

    pub(crate) fn content(&self) -> Option<&Value> {
        match self.entry_type.as_str() {
            "message" => self.message()?.get("content"),
            "custom_message" => self.data()?.get("content"),
            _ => None,
        }
    }

    pub(crate) fn text_content(&self) -> String {
        self.content().map(text_from_content).unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConfirmedError {
    pub(crate) line: usize,
    pub(crate) offset: usize,
}

fn carried_custom_item(custom_type: &str, data: Value) -> Value {
    let mut custom = Map::new();
    custom.insert(
        "customType".to_owned(),
        Value::String(custom_type.to_owned()),
    );
    custom.insert("data".to_owned(), data);
    let mut item = Map::new();
    item.insert("openflowCustomEntry".to_owned(), Value::Object(custom));
    Value::Object(item)
}

pub(crate) fn project_prompt_decisions(document: &SessionDocument) -> Vec<PromptDecisionView> {
    let mut order = Vec::new();
    let mut decisions: HashMap<String, PromptDecisionView> = HashMap::new();
    for entry in document.branch() {
        if entry.custom_type() != Some("openflowPromptDecision") {
            continue;
        }
        let Some(data) = entry.data() else {
            continue;
        };
        let Some(call_id) = data.get("callId").and_then(Value::as_str) else {
            continue;
        };
        let Some(node) = data.get("node").and_then(Value::as_str) else {
            continue;
        };
        let decision = match data.get("decision").and_then(Value::as_str) {
            Some("accepted") => PromptDecision::Accepted,
            Some("discarded") => PromptDecision::Discarded,
            _ => continue,
        };
        if !decisions.contains_key(call_id) {
            order.push(call_id.to_owned());
        }
        decisions.insert(
            call_id.to_owned(),
            PromptDecisionView {
                call_id: call_id.to_owned(),
                node: node.to_owned(),
                decision,
            },
        );
    }
    order
        .into_iter()
        .filter_map(|call_id| decisions.remove(&call_id))
        .collect()
}

#[derive(Clone, Debug)]
struct ConfirmedParts {
    header: Option<Map<String, Value>>,
    header_line: Option<String>,
    entries: Vec<SessionEntry>,
    version: u32,
    error: Option<ConfirmedError>,
    foreign: bool,
    appendable: bool,
}

impl ConfirmedParts {
    fn into_document(self, readonly: bool, original: Option<Vec<u8>>) -> SessionDocument {
        let persisted_entries = if self.appendable {
            self.entries.len()
        } else {
            0
        };
        let mut document = SessionDocument {
            header: self.header.unwrap_or_default(),
            header_line: self.header_line,
            original,
            entries: self.entries,
            index: HashMap::new(),
            effective: Vec::new(),
            persisted_entries,
            readonly,
            dirty: false,
            header_dirty: false,
        };
        document.refresh();
        document
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ConfirmedSession {
    bytes: Vec<u8>,
    parts: ConfirmedParts,
}

impl ConfirmedSession {
    pub(crate) fn document(&self) -> SessionDocument {
        self.parts
            .clone()
            .into_document(true, Some(self.bytes.clone()))
    }

    pub(crate) fn readonly(&self) -> bool {
        self.parts.error.is_some()
            || self.parts.foreign
            || self.parts.header.is_none()
            || self.parts.version != SESSION_VERSION
    }

    pub(crate) fn is_foreign(&self) -> bool {
        self.parts.foreign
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CompactionAnchor {
    None,
    Start(usize),
    Legacy(usize),
}

#[derive(Clone)]
pub(crate) struct SessionDocument {
    header: Map<String, Value>,
    header_line: Option<String>,
    original: Option<Vec<u8>>,
    entries: Vec<SessionEntry>,
    index: HashMap<String, usize>,
    effective: Vec<usize>,
    persisted_entries: usize,
    readonly: bool,
    dirty: bool,
    header_dirty: bool,
}

impl SessionDocument {
    pub(crate) fn new(session_id: String, timestamp: String, cwd: String) -> Self {
        let mut header = Map::new();
        header.insert(
            "format".to_owned(),
            Value::String(SESSION_FORMAT.to_owned()),
        );
        header.insert("version".to_owned(), Value::from(SESSION_VERSION));
        header.insert("id".to_owned(), Value::String(session_id));
        header.insert("timestamp".to_owned(), Value::String(timestamp));
        header.insert("cwd".to_owned(), Value::String(cwd));
        Self {
            header,
            header_line: None,
            original: None,
            entries: Vec::new(),
            index: HashMap::new(),
            effective: Vec::new(),
            persisted_entries: 0,
            readonly: false,
            dirty: true,
            header_dirty: true,
        }
    }

    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, AgentError> {
        let parts = parse_confirmed_parts(bytes);
        if parts.header.is_none() || parts.error.is_some() || parts.version != SESSION_VERSION {
            return Err(AgentError::SessionInvalid);
        }
        Ok(parts.into_document(false, Some(bytes.to_vec())))
    }

    pub(crate) fn parse_confirmed_prefix(bytes: &[u8]) -> ConfirmedSession {
        ConfirmedSession {
            bytes: bytes.to_vec(),
            parts: parse_confirmed_parts(bytes),
        }
    }

    fn refresh(&mut self) {
        self.index.clear();
        for (position, entry) in self.entries.iter().enumerate() {
            self.index.insert(entry.id.clone(), position);
        }
        self.effective = project_entries(&self.entries, true);
        let ids: Vec<String> = self
            .effective
            .iter()
            .filter_map(|position| self.entries.get(*position))
            .map(|entry| entry.id.clone())
            .collect();
        for entry in &mut self.entries {
            entry.parent_id = None;
        }
        for (position, id) in ids.iter().enumerate() {
            let parent = position
                .checked_sub(1)
                .and_then(|previous| ids.get(previous))
                .cloned();
            if let Some(index) = self.index.get(id).copied()
                && let Some(entry) = self.entries.get_mut(index)
            {
                entry.parent_id = parent;
            }
        }
    }

    pub(crate) fn encode(&self) -> Result<Vec<u8>, AgentError> {
        if self.readonly {
            return Err(AgentError::SessionInvalid);
        }
        if !self.dirty
            && !self.header_dirty
            && let Some(original) = &self.original
        {
            return Ok(original.clone());
        }
        let mut output = String::new();
        match (&self.header_line, self.header_dirty) {
            (Some(line), false) => output.push_str(line),
            _ => output.push_str(
                &serde_json::to_string(&Value::Object(self.header.clone()))
                    .map_err(|_| AgentError::SessionInvalid)?,
            ),
        }
        output.push('\n');
        for entry in &self.entries {
            match &entry.line {
                Some(line) => output.push_str(line),
                None => output.push_str(
                    &serde_json::to_string(&Value::Object(entry.raw.clone()))
                        .map_err(|_| AgentError::SessionInvalid)?,
                ),
            }
            output.push('\n');
        }
        Ok(output.into_bytes())
    }

    pub(crate) fn encode_appended_delta(&mut self) -> Result<Option<Vec<u8>>, AgentError> {
        if self.readonly || self.header_dirty || self.persisted_entries == 0 {
            return Ok(None);
        }
        let appended = self
            .entries
            .get_mut(self.persisted_entries..)
            .unwrap_or_default();
        if appended.is_empty() {
            return Ok(None);
        }
        let mut output = String::new();
        for entry in appended {
            let line = match entry.line.take() {
                Some(line) => line,
                None => {
                    serde_json::to_string(&entry.raw).map_err(|_| AgentError::SessionInvalid)?
                }
            };
            output.push_str(&line);
            output.push('\n');
            entry.line = Some(line);
        }
        Ok(Some(output.into_bytes()))
    }

    pub(crate) fn mark_persisted(&mut self) {
        if !self.dirty && !self.header_dirty {
            return;
        }
        if self.header_dirty {
            self.header_line = None;
        }
        self.persisted_entries = self.entries.len();
        self.dirty = false;
        self.header_dirty = false;
        self.original = None;
    }

    fn mark_entry_changed(&mut self, position: usize) {
        self.dirty = true;
        if position < self.persisted_entries {
            self.persisted_entries = 0;
        }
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
        if self.parent_session().as_deref() == Some(parent) {
            return;
        }
        self.header
            .insert("parentSession".to_owned(), Value::String(parent.to_owned()));
        self.header_dirty = true;
    }

    pub(crate) fn cwd(&self) -> String {
        self.header
            .get("cwd")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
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
        self.effective
            .iter()
            .filter_map(|position| self.entries.get(*position))
            .collect()
    }

    pub(crate) fn stats_entries(&self) -> Vec<&SessionEntry> {
        project_entries(&self.entries, false)
            .iter()
            .filter_map(|position| self.entries.get(*position))
            .collect()
    }

    pub(crate) fn compaction_replacement(&self) -> Option<&[Value]> {
        self.branch()
            .into_iter()
            .rev()
            .find(|entry| entry.entry_type == "compaction")
            .and_then(|entry| entry.raw.get("replacement"))
            .and_then(Value::as_array)
            .map(Vec::as_slice)
    }

    pub(crate) fn compaction_anchor(&self) -> CompactionAnchor {
        let branch = self.branch();
        let Some(position) = branch
            .iter()
            .rposition(|entry| entry.entry_type == "compaction")
        else {
            return CompactionAnchor::None;
        };
        let Some(entry) = branch.get(position) else {
            return CompactionAnchor::None;
        };
        let Some(first_kept) = entry.raw.get("firstKeptEntryId").and_then(Value::as_str) else {
            return CompactionAnchor::Legacy(position);
        };
        if let Some(start) = branch.iter().position(|entry| entry.id == first_kept) {
            return CompactionAnchor::Start(start);
        }
        let Some(file_position) = self.index.get(first_kept).copied() else {
            return CompactionAnchor::Start(position.saturating_add(1).min(branch.len()));
        };
        let start = self
            .effective
            .iter()
            .position(|position| *position > file_position)
            .unwrap_or(branch.len());
        CompactionAnchor::Start(start)
    }

    pub(crate) fn set_leaf(&mut self, entry_id: Option<String>) -> Result<(), AgentError> {
        if let Some(id) = &entry_id
            && !self.index.contains_key(id)
        {
            return Err(AgentError::SessionInvalid);
        }
        let timestamp = self
            .entries
            .last()
            .map(|entry| entry.timestamp.clone())
            .filter(|timestamp| !timestamp.is_empty())
            .unwrap_or_else(|| self.header_timestamp());
        let mut data = Map::new();
        data.insert(
            "entryId".to_owned(),
            Value::String(entry_id.unwrap_or_default()),
        );
        self.append_custom("openflowRewind", Value::Object(data), &timestamp)?;
        Ok(())
    }

    fn append_record(&mut self, mut raw: Map<String, Value>) -> Result<String, AgentError> {
        if self.readonly {
            return Err(AgentError::SessionInvalid);
        }
        let id = uuid::Uuid::new_v4().to_string();
        raw.insert("id".to_owned(), Value::String(id.clone()));
        let entry = SessionEntry::new(raw, None)?;
        self.entries.push(entry);
        self.dirty = true;
        self.refresh();
        Ok(id)
    }

    fn push_record(&mut self, raw: Map<String, Value>) -> Result<String, AgentError> {
        if self.readonly {
            return Err(AgentError::SessionInvalid);
        }
        let entry = SessionEntry::new(raw, None)?;
        let id = entry.id.clone();
        self.entries.push(entry);
        self.dirty = true;
        self.refresh();
        Ok(id)
    }

    pub(crate) fn append_entry(
        &mut self,
        mut raw: Map<String, Value>,
    ) -> Result<String, AgentError> {
        if !raw.contains_key("timestamp") {
            let timestamp = self.header_timestamp();
            raw.insert("timestamp".to_owned(), Value::String(timestamp));
        }
        self.append_record(raw)
    }

    fn append_item(
        &mut self,
        item: Map<String, Value>,
        timestamp: &str,
    ) -> Result<String, AgentError> {
        let mut raw = Map::new();
        raw.insert("timestamp".to_owned(), Value::String(timestamp.to_owned()));
        raw.insert("item".to_owned(), Value::Object(item));
        self.append_entry(raw)
    }

    pub(crate) fn append_message(
        &mut self,
        role: &str,
        content: Value,
        timestamp: &str,
    ) -> Result<String, AgentError> {
        let mut item = Map::new();
        item.insert("role".to_owned(), Value::String(role.to_owned()));
        item.insert("content".to_owned(), content);
        self.append_item(item, timestamp)
    }

    pub(crate) fn append_message_map(
        &mut self,
        message: Map<String, Value>,
        timestamp: &str,
    ) -> Result<String, AgentError> {
        self.append_item(message, timestamp)
    }

    pub(crate) fn append_custom(
        &mut self,
        custom_type: &str,
        data: Value,
        timestamp: &str,
    ) -> Result<String, AgentError> {
        let mut raw = Map::new();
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
        let mut data = Map::new();
        data.insert("content".to_owned(), Value::String(content));
        data.insert("display".to_owned(), Value::Bool(display));
        if let Some(details) = details {
            data.insert("details".to_owned(), details);
        }
        self.append_custom(custom_type, Value::Object(data), timestamp)
    }

    pub(crate) fn append_session_info(
        &mut self,
        name: &str,
        timestamp: &str,
    ) -> Result<String, AgentError> {
        self.append_session_info_with_source(name, SessionNameSource::User, timestamp)
    }

    pub(crate) fn append_auto_session_info(
        &mut self,
        name: &str,
        timestamp: &str,
    ) -> Result<String, AgentError> {
        self.append_session_info_with_source(name, SessionNameSource::Auto, timestamp)
    }

    fn append_session_info_with_source(
        &mut self,
        name: &str,
        source: SessionNameSource,
        timestamp: &str,
    ) -> Result<String, AgentError> {
        let mut data = Map::new();
        data.insert("name".to_owned(), Value::String(name.to_owned()));
        data.insert(
            "source".to_owned(),
            Value::String(
                match source {
                    SessionNameSource::User => "user",
                    SessionNameSource::Auto => "auto",
                }
                .to_owned(),
            ),
        );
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
                .unwrap_or_else(|| Value::String("default".to_owned())),
        );
        self.append_custom("thinking_level_change", Value::Object(data), timestamp)
    }

    pub(crate) fn append_context_limit_change(
        &mut self,
        limit: ContextLimit,
        timestamp: &str,
    ) -> Result<String, AgentError> {
        let (mode, max_context_tokens) = match limit {
            ContextLimit::Auto => ("auto", Value::Null),
            ContextLimit::ModelMax => ("modelMax", Value::Null),
            ContextLimit::Custom(tokens) => ("custom", Value::from(tokens)),
        };
        let mut data = Map::new();
        data.insert("mode".to_owned(), Value::String(mode.to_owned()));
        data.insert("maxContextTokens".to_owned(), max_context_tokens);
        self.append_custom("context_limit_change", Value::Object(data), timestamp)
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
        details: Option<Value>,
        timestamp: &str,
    ) -> Result<String, AgentError> {
        let replacement = self.compaction_replacement_items(summary, first_kept_entry_id);
        let mut raw = Map::new();
        raw.insert("timestamp".to_owned(), Value::String(timestamp.to_owned()));
        raw.insert("replacement".to_owned(), Value::Array(replacement));
        raw.insert("tokensBefore".to_owned(), Value::from(tokens_before));
        raw.insert(
            "firstKeptEntryId".to_owned(),
            Value::String(first_kept_entry_id.to_owned()),
        );
        raw.insert("summary".to_owned(), Value::String(summary.to_owned()));
        if let Some(usage) = usage {
            raw.insert("usage".to_owned(), crate::contracts::usage_to_value(&usage));
        }
        if let Some(details) = details {
            raw.insert("details".to_owned(), details);
        }
        self.append_entry(raw)
    }

    fn compaction_replacement_items(&self, summary: &str, first_kept_entry_id: &str) -> Vec<Value> {
        let branch = self.branch();
        let start = branch
            .iter()
            .position(|entry| entry.id == first_kept_entry_id)
            .unwrap_or(branch.len());
        let mut items = Vec::new();
        if !summary.trim().is_empty() {
            let mut item = Map::new();
            item.insert("role".to_owned(), Value::String("user".to_owned()));
            item.insert("content".to_owned(), Value::String(summary.to_owned()));
            items.push(Value::Object(item));
        }
        for entry in branch.iter() {
            if entry.custom_type() != Some("openflowPromptDecision") {
                continue;
            }
            items.push(carried_custom_item(
                "openflowPromptDecision",
                entry.data().cloned().unwrap_or(Value::Null),
            ));
        }
        for entry in branch.iter().skip(start) {
            if entry.entry_type == "message"
                && let Some(item) = entry.raw.get("item")
            {
                items.push(item.clone());
            }
            let Some(custom_type) = entry.custom_type() else {
                continue;
            };
            if custom_type != "openflowProjectContext" {
                continue;
            }
            let Some(message_id) = entry
                .data()
                .and_then(|data| data.get("messageId"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            let carried = branch
                .iter()
                .skip(start)
                .any(|carried| carried.id == message_id);
            if !carried {
                continue;
            }
            items.push(carried_custom_item(
                custom_type,
                entry.data().cloned().unwrap_or(Value::Null),
            ));
        }
        items
    }

    pub(crate) fn prompt_decisions(&self) -> Vec<PromptDecisionView> {
        project_prompt_decisions(self)
    }

    pub(crate) fn has_plugin_prompt_snapshot(&self, sha256: &str) -> bool {
        self.entries.iter().any(|entry| {
            entry.custom_type() == Some(PLUGIN_PROMPT_SNAPSHOT_ENTRY)
                && entry
                    .data()
                    .and_then(|data| data.get("sha256"))
                    .and_then(Value::as_str)
                    == Some(sha256)
        })
    }

    pub(crate) fn append_plugin_prompt_snapshot(
        &mut self,
        sha256: &str,
        text: &str,
        timestamp: &str,
    ) -> Result<(), AgentError> {
        let record = PluginPromptSnapshotRecord {
            sha256: sha256.to_owned(),
            text: text.to_owned(),
        };
        let data = serde_json::to_value(record).map_err(|_| AgentError::SessionInvalid)?;
        self.append_custom(PLUGIN_PROMPT_SNAPSHOT_ENTRY, data, timestamp)?;
        Ok(())
    }

    pub(crate) fn plugin_prompt_snapshots(&self) -> Vec<PluginPromptSnapshotRecord> {
        self.entries
            .iter()
            .filter(|entry| entry.custom_type() == Some(PLUGIN_PROMPT_SNAPSHOT_ENTRY))
            .filter_map(|entry| serde_json::from_value(entry.data()?.clone()).ok())
            .collect()
    }

    pub(crate) fn last_plugin_contributions(&self) -> Option<Vec<PluginContributionRecord>> {
        self.entries.iter().rev().find_map(|entry| {
            if entry.custom_type() != Some(PLUGIN_CONTRIBUTIONS_ENTRY) {
                return None;
            }
            let data = entry.data()?;
            serde_json::from_value(data.clone()).ok()
        })
    }

    pub(crate) fn plugin_contributions_history(&self) -> Vec<Vec<PluginContributionRecord>> {
        self.branch()
            .into_iter()
            .filter(|entry| entry.custom_type() == Some(PLUGIN_CONTRIBUTIONS_ENTRY))
            .filter_map(|entry| serde_json::from_value(entry.data()?.clone()).ok())
            .collect()
    }

    pub(crate) fn plugin_session_view(&self) -> PluginSessionView {
        let contributions = self.plugin_contributions_history();
        let drops = self.plugin_prompt_drops();
        let contexts = self.plugin_contexts();
        let rewrites = self
            .branch()
            .into_iter()
            .flat_map(plugin_rewrite_refs)
            .collect::<Vec<_>>();
        let mut participants = Vec::new();
        let mut indices = HashMap::new();
        for group in &contributions {
            for record in group {
                push_plugin_participant(
                    &mut participants,
                    &mut indices,
                    &record.plugin_id,
                    &record.plugin_name,
                );
            }
        }
        for context in &contexts {
            push_plugin_participant(
                &mut participants,
                &mut indices,
                &context.plugin_id,
                &context.plugin_name,
            );
        }
        for drop in &drops {
            push_plugin_participant(
                &mut participants,
                &mut indices,
                &drop.plugin_id,
                &drop.plugin_name,
            );
        }
        for (plugin_id, plugin_name) in &rewrites {
            push_plugin_participant(&mut participants, &mut indices, plugin_id, plugin_name);
        }
        let replace_all = contributions
            .last()
            .and_then(|group| {
                group
                    .iter()
                    .find(|record| record.kind == "replace_all")
            })
            .map(|record| PluginSessionParticipant {
                plugin_id: record.plugin_id.clone(),
                plugin_name: resolved_plugin_name(
                    &participants,
                    &record.plugin_id,
                    &record.plugin_name,
                ),
            });
        let mut dropped = Vec::new();
        let mut seen = HashSet::new();
        for drop in drops {
            if !seen.insert((drop.plugin_id.clone(), drop.reason.clone())) {
                continue;
            }
            dropped.push(PluginPromptDropView {
                plugin_name: resolved_plugin_name(&participants, &drop.plugin_id, &drop.plugin_name),
                plugin_id: drop.plugin_id,
                reason: drop.reason,
            });
        }
        PluginSessionView {
            participants,
            replace_all,
            dropped,
        }
    }

    pub(crate) fn append_plugin_contributions(
        &mut self,
        contributions: &[PluginContributionRecord],
        timestamp: &str,
    ) -> Result<(), AgentError> {
        let data = serde_json::to_value(contributions).map_err(|_| AgentError::SessionInvalid)?;
        self.append_custom(PLUGIN_CONTRIBUTIONS_ENTRY, data, timestamp)?;
        Ok(())
    }

    pub(crate) fn append_plugin_audit_ref(
        &mut self,
        request_id: &str,
        audit_id: &str,
        timestamp: &str,
    ) -> String {
        let mut data = Map::new();
        data.insert("requestId".to_owned(), Value::String(request_id.to_owned()));
        data.insert("auditId".to_owned(), Value::String(audit_id.to_owned()));
        self.append_custom(PLUGIN_AUDIT_REF_ENTRY, Value::Object(data), timestamp)
            .unwrap_or_default()
    }

    pub(crate) fn retained_plugin_audit_request_ids(&self) -> HashSet<String> {
        self.branch()
            .into_iter()
            .filter(|entry| entry.custom_type() == Some(PLUGIN_AUDIT_REF_ENTRY))
            .filter_map(|entry| {
                entry
                    .data()?
                    .get("requestId")?
                    .as_str()
                    .map(str::to_owned)
            })
            .collect()
    }

    pub(crate) fn append_plugin_prompt_dropped(
        &mut self,
        drop: &PluginPromptDropRecord,
        timestamp: &str,
    ) -> Result<(), AgentError> {
        let data = serde_json::to_value(drop).map_err(|_| AgentError::SessionInvalid)?;
        self.append_custom(PLUGIN_PROMPT_DROPPED_ENTRY, data, timestamp)?;
        Ok(())
    }

    pub(crate) fn plugin_prompt_drops(&self) -> Vec<PluginPromptDropRecord> {
        self.branch()
            .into_iter()
            .filter(|entry| entry.custom_type() == Some(PLUGIN_PROMPT_DROPPED_ENTRY))
            .filter_map(|entry| serde_json::from_value(entry.data()?.clone()).ok())
            .collect()
    }

    pub(crate) fn name(&self) -> Option<String> {
        self.branch().into_iter().rev().find_map(|entry| {
            if entry.custom_type()? != "session_info" {
                return None;
            }
            entry.data()?.get("name")?.as_str().map(str::to_owned)
        })
    }

    pub(crate) fn has_user_defined_name(&self) -> bool {
        self.branch().into_iter().any(|entry| {
            if entry.custom_type() != Some("session_info") {
                return false;
            }
            let Some(data) = entry.data() else {
                return false;
            };
            data.get("source").and_then(Value::as_str) != Some("auto")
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
        self.branch()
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
            if entry.custom_type() == Some("model_change")
                && let Some(data) = entry.data()
                && let Some(provider) = data.get("provider").and_then(Value::as_str)
                && let Some(model) = data.get("modelId").and_then(Value::as_str)
            {
                return Some((provider.to_owned(), model.to_owned()));
            }
        }
        None
    }

    pub(crate) fn thinking_level(&self) -> Option<Option<providers::ThinkingLevel>> {
        for entry in self.branch().into_iter().rev() {
            if entry.custom_type() != Some("thinking_level_change") {
                continue;
            }
            let Some(value) = entry.data().and_then(|data| data.get("thinkingLevel")) else {
                continue;
            };
            return Some(value.as_str().and_then(providers::ThinkingLevel::parse));
        }
        for entry in self.branch().into_iter().rev() {
            if entry.custom_type() != Some("openflowReasoning") {
                continue;
            }
            let Some(value) = entry.data().and_then(|data| data.get("thinkingLevel")) else {
                continue;
            };
            return Some(value.as_str().and_then(providers::ThinkingLevel::parse));
        }
        None
    }

    pub(crate) fn context_limit(&self) -> ContextLimit {
        for entry in self.branch().into_iter().rev() {
            if entry.custom_type() != Some("context_limit_change") {
                continue;
            }
            let Some(data) = entry.data() else {
                continue;
            };
            let max_context_tokens = data.get("maxContextTokens").and_then(Value::as_u64);
            return match data.get("mode").and_then(Value::as_str) {
                Some("auto") => ContextLimit::Auto,
                Some("modelMax") => ContextLimit::ModelMax,
                Some(_) | None => max_context_tokens
                    .map(ContextLimit::Custom)
                    .unwrap_or_default(),
            };
        }
        ContextLimit::Auto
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

    pub(crate) fn latest_checklist(&self) -> Option<crate::contracts::Checklist> {
        self.branch()
            .into_iter()
            .rev()
            .find(|entry| entry.custom_type() == Some("openflowChecklist"))
            .and_then(|entry| entry.data())
            .and_then(|data| serde_json::from_value(data.clone()).ok())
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
        self.branch()
            .into_iter()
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

    pub(crate) fn plugin_contexts(&self) -> Vec<PluginContextRecord> {
        self.branch()
            .into_iter()
            .filter_map(plugin_context_record)
            .collect()
    }

    pub(crate) fn append_plugin_context(
        &mut self,
        plugin_id: &str,
        plugin_name: &str,
        plugin_version: &str,
        text: &str,
        timestamp: &str,
    ) -> Result<String, AgentError> {
        let id = uuid::Uuid::new_v4().to_string();
        let record = PluginContextRecord {
            id: id.clone(),
            plugin_id: plugin_id.to_owned(),
            plugin_name: plugin_name.to_owned(),
            plugin_version: plugin_version.to_owned(),
            text: text.to_owned(),
            created_at: timestamp.to_owned(),
            consumed_by: None,
        };
        let data = serde_json::to_value(&record).map_err(|_| AgentError::SessionInvalid)?;
        let existing = self
            .effective
            .iter()
            .filter_map(|position| self.entries.get(*position))
            .find(|entry| {
                plugin_context_record(entry).is_some_and(|record| {
                    record.plugin_id == plugin_id && record.consumed_by.is_none()
                })
            })
            .map(|entry| entry.id.clone());
        if let Some(entry_id) = existing
            && let Some(position) = self.index.get(&entry_id).copied()
            && let Some(entry) = self.entries.get_mut(position)
        {
            entry.raw.insert("data".to_owned(), data);
            entry
                .raw
                .insert("timestamp".to_owned(), Value::String(timestamp.to_owned()));
            entry.line = None;
            self.mark_entry_changed(position);
            return Ok(id);
        }
        self.append_custom(PLUGIN_CONTEXT_ENTRY, data, timestamp)?;
        Ok(id)
    }

    pub(crate) fn consume_plugin_context(
        &mut self,
        ids: &[String],
        message_id: &str,
    ) -> Result<(), AgentError> {
        let id_set: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let positions = self.effective.clone();
        for position in positions {
            let Some(entry) = self.entries.get(position) else {
                continue;
            };
            let Some(mut record) = plugin_context_record(entry) else {
                continue;
            };
            if record.consumed_by.is_some() || !id_set.contains(record.id.as_str()) {
                continue;
            }
            record.consumed_by = Some(message_id.to_owned());
            let data = serde_json::to_value(&record).map_err(|_| AgentError::SessionInvalid)?;
            if let Some(entry) = self.entries.get_mut(position) {
                entry.raw.insert("data".to_owned(), data);
                entry.line = None;
            }
            self.mark_entry_changed(position);
        }
        Ok(())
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
        let index = match (entry_id, reply_to) {
            (Some(entry_id), _) => branch.iter().position(|entry| entry.id == entry_id),
            (_, Some(reply_to)) => branch.iter().position(|entry| entry.id == reply_to),
            _ => None,
        }
        .ok_or(AgentError::InvalidCommand("branch".to_owned()))?;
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
            if !branch
                .get(index + 1..next)
                .unwrap_or_default()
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
        let retained = branch.get(..end).unwrap_or(branch.as_slice());
        let source_name = self
            .name()
            .or_else(|| self.first_user_text())
            .unwrap_or_else(|| "新对话".to_owned());
        let branch_session_id = session_id.clone();
        let mut target = Self::new(session_id, timestamp.clone(), self.cwd());
        target.set_parent_session(&self.header_id());
        for entry in retained {
            if is_branch_control(entry) {
                continue;
            }
            let mut raw = entry.raw.clone();
            if entry.custom_type() == Some("openflowProjectContext")
                && let Some(data) = raw.get_mut("data").and_then(Value::as_object_mut)
            {
                data.insert(
                    "sessionId".to_owned(),
                    Value::String(branch_session_id.clone()),
                );
            }
            target.push_record(raw)?;
        }
        let name = format!(
            "{} · 分支",
            source_name.chars().take(75).collect::<String>()
        );
        target.append_session_info(&name, &timestamp)?;
        Ok(target)
    }

    pub(crate) fn fork_document(
        &self,
        entry_id: &str,
        point: ForkPoint,
        session_id: String,
        timestamp: String,
    ) -> Result<Self, AgentError> {
        let branch = self.branch();
        let position = branch
            .iter()
            .position(|entry| entry.id == entry_id)
            .ok_or(AgentError::ForkPointInvalid)?;
        let selected = branch.get(position).ok_or(AgentError::ForkPointInvalid)?;
        let end = match point {
            ForkPoint::Before => {
                if selected.role() != Some("user") {
                    return Err(AgentError::ForkPointInvalid);
                }
                position
            }
            ForkPoint::Through => {
                if !matches!(selected.role(), Some("assistant") | Some("toolResult")) {
                    return Err(AgentError::ForkPointInvalid);
                }
                branch
                    .iter()
                    .enumerate()
                    .skip(position + 1)
                    .find(|(_, entry)| is_task_boundary(entry))
                    .map(|(index, _)| index)
                    .unwrap_or(branch.len())
            }
        };
        let retained = branch.get(..end).unwrap_or(branch.as_slice());
        let fork_session_id = session_id.clone();
        let mut target = Self::new(session_id, timestamp.clone(), self.cwd());
        for entry in retained {
            if is_branch_control(entry) {
                continue;
            }
            let mut raw = entry.raw.clone();
            if entry.custom_type() == Some("openflowProjectContext")
                && let Some(data) = raw.get_mut("data").and_then(Value::as_object_mut)
            {
                data.insert(
                    "sessionId".to_owned(),
                    Value::String(fork_session_id.clone()),
                );
            }
            target.push_record(raw)?;
        }
        let mut data = Map::new();
        data.insert("session".to_owned(), Value::String(self.header_id()));
        data.insert("entryId".to_owned(), Value::String(entry_id.to_owned()));
        data.insert(
            "point".to_owned(),
            Value::String(
                match point {
                    ForkPoint::Through => "through",
                    ForkPoint::Before => "before",
                }
                .to_owned(),
            ),
        );
        target.append_custom("forked_from", Value::Object(data), &timestamp)?;
        Ok(target)
    }

    pub(crate) fn apply_delete(
        &mut self,
        entry_ids: &[String],
        reply_to: Option<&str>,
        timestamp: &str,
    ) -> Result<(), AgentError> {
        let branch = self.branch();
        let mut targets = Vec::new();
        if let Some(reply_to) = reply_to {
            let index = branch
                .iter()
                .position(|entry| entry.id == reply_to)
                .ok_or(AgentError::InvalidCommand("message".to_owned()))?;
            let selected = branch
                .get(index)
                .ok_or(AgentError::InvalidCommand("message".to_owned()))?;
            if !is_task_boundary(selected) {
                return Err(AgentError::InvalidCommand("message".to_owned()));
            }
            let next = branch
                .iter()
                .enumerate()
                .skip(index + 1)
                .find(|(_, entry)| is_task_boundary(entry))
                .map(|(position, _)| position)
                .unwrap_or(branch.len());
            for entry in branch.get(index + 1..next).unwrap_or_default() {
                if entry.role() == Some("assistant") {
                    targets.push(entry.id.clone());
                }
            }
        } else {
            for id in entry_ids {
                let entry = self
                    .entry(id)
                    .ok_or(AgentError::InvalidCommand("message".to_owned()))?;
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
        let mut call_ids = HashSet::new();
        for target in &targets {
            if let Some(entry) = self.entry(target)
                && entry.role() == Some("assistant")
            {
                collect_tool_calls(entry, &mut call_ids);
            }
        }
        let mut removed = target_set.clone();
        let mut delivery = None;
        for entry in &self.entries {
            if entry.custom_type() == Some("openflowUserMessage")
                && let Some(data) = entry.data()
                && data
                    .get("messageId")
                    .and_then(Value::as_str)
                    .is_some_and(|id| target_set.contains(id))
            {
                removed.insert(entry.id.clone());
                if delivery.is_none() {
                    delivery = data
                        .get("delivery")
                        .cloned()
                        .filter(|value| !value.is_null());
                }
            }
            if entry.role() == Some("toolResult")
                && entry
                    .message()
                    .and_then(|message| message.get("toolCallId"))
                    .and_then(Value::as_str)
                    .is_some_and(|id| call_ids.contains(id))
            {
                removed.insert(entry.id.clone());
            }
        }
        let mut deleted = Vec::new();
        for id in targets {
            if !deleted.contains(&id) {
                deleted.push(id);
            }
        }
        for entry in &self.entries {
            if removed.contains(&entry.id) && !deleted.contains(&entry.id) {
                deleted.push(entry.id.clone());
            }
        }
        let mut data = Map::new();
        data.insert(
            "entryIds".to_owned(),
            Value::Array(deleted.into_iter().map(Value::String).collect()),
        );
        if let Some(delivery) = delivery {
            data.insert("delivery".to_owned(), delivery);
        }
        self.append_custom("openflowDeleted", Value::Object(data), timestamp)?;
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<String>,
}

enum Control {
    Rewind(String),
    Delete(HashSet<String>),
    Retry(String),
}

enum HeaderOutcome {
    Valid(Map<String, Value>, u32),
    Unsupported(Map<String, Value>, u32),
    Foreign,
    Invalid,
}

fn push_plugin_participant(
    participants: &mut Vec<PluginSessionParticipant>,
    indices: &mut HashMap<String, usize>,
    plugin_id: &str,
    plugin_name: &str,
) {
    if plugin_id.is_empty() {
        return;
    }
    let name = if plugin_name.trim().is_empty() {
        plugin_id.to_owned()
    } else {
        plugin_name.to_owned()
    };
    if let Some(index) = indices.get(plugin_id).copied() {
        if let Some(existing) = participants.get_mut(index)
            && existing.plugin_name == existing.plugin_id
            && name != existing.plugin_name
        {
            existing.plugin_name = name;
        }
        return;
    }
    let index = participants.len();
    participants.push(PluginSessionParticipant {
        plugin_id: plugin_id.to_owned(),
        plugin_name: name,
    });
    indices.insert(plugin_id.to_owned(), index);
}

fn resolved_plugin_name(
    participants: &[PluginSessionParticipant],
    plugin_id: &str,
    plugin_name: &str,
) -> String {
    if !plugin_name.trim().is_empty() {
        return plugin_name.to_owned();
    }
    participants
        .iter()
        .find(|participant| participant.plugin_id == plugin_id)
        .map(|participant| participant.plugin_name.clone())
        .unwrap_or_else(|| plugin_id.to_owned())
}

fn plugin_rewrite_refs(entry: &SessionEntry) -> Vec<(String, String)> {
    if entry.custom_type() != Some("openflowUserMessage") {
        return Vec::new();
    }
    entry
        .data()
        .and_then(|data| data.get("pluginRewrites"))
        .and_then(Value::as_array)
        .map(|rewrites| {
            rewrites
                .iter()
                .filter_map(|rewrite| {
                    let plugin = rewrite.get("plugin")?;
                    let id = plugin.get("id")?.as_str()?.to_owned();
                    let name = plugin
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    Some((id, name))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn classify_record(raw: &Map<String, Value>) -> &'static str {
    if raw.get("item").is_some_and(Value::is_object) {
        return "message";
    }
    if let Some(custom_type) = raw.get("customType").and_then(Value::as_str) {
        return if matches!(
            custom_type,
            "agentMessage"
                | "subAgentReport"
                | "openflowGoalRound"
                | "openflowPeerMessage"
                | "openflowLengthContinuation"
        ) {
            "custom_message"
        } else {
            "custom"
        };
    }
    if raw.get("replacement").is_some_and(Value::is_array) {
        return "compaction";
    }
    "unknown"
}

fn project_entries(entries: &[SessionEntry], hide_retried: bool) -> Vec<usize> {
    let mut effective: Vec<usize> = Vec::new();
    for (position, entry) in entries.iter().enumerate() {
        match control(entry) {
            Some(Control::Rewind(entry_id)) => {
                let keep = effective
                    .iter()
                    .position(|index| {
                        entries
                            .get(*index)
                            .is_some_and(|entry| entry.id == entry_id)
                    })
                    .map_or(0, |keep| keep + 1);
                let pending = effective
                    .iter()
                    .skip(keep)
                    .copied()
                    .filter(|index| {
                        entries.get(*index).is_some_and(|entry| {
                            plugin_context_record(entry).is_some_and(|record| {
                                record.consumed_by.is_none()
                                    || record.consumed_by.as_deref().is_some_and(|consumer| {
                                        entries
                                            .iter()
                                            .skip(position + 1)
                                            .any(|entry| entry.id == consumer)
                                    })
                            })
                        })
                    })
                    .collect::<Vec<_>>();
                effective.truncate(keep);
                effective.extend(pending);
            }
            Some(Control::Delete(ids)) => {
                effective.retain(|index| {
                    !entries
                        .get(*index)
                        .is_some_and(|entry| ids.contains(&entry.id))
                });
                effective.push(position);
            }
            Some(Control::Retry(message_id)) => {
                if hide_retried {
                    effective.retain(|index| {
                        !entries
                            .get(*index)
                            .is_some_and(|entry| entry.id == message_id)
                    });
                }
                effective.push(position);
            }
            None => {
                if entry.entry_type != "unknown" {
                    effective.push(position);
                }
            }
        }
    }
    effective
}

fn control(entry: &SessionEntry) -> Option<Control> {
    match entry.custom_type()? {
        "openflowRewind" => Some(Control::Rewind(
            entry
                .data()
                .and_then(|data| data.get("entryId"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        )),
        "openflowDeleted" => Some(Control::Delete(deleted_ids(entry, false))),
        "openflowDeletedUser" | "openflowDeletedEntry" => {
            Some(Control::Delete(deleted_ids(entry, true)))
        }
        "openflowRetriedMessage" => entry
            .data()
            .and_then(|data| data.get("messageId"))
            .and_then(Value::as_str)
            .map(|id| Control::Retry(id.to_owned())),
        _ => None,
    }
}

fn deleted_ids(entry: &SessionEntry, include_self: bool) -> HashSet<String> {
    let mut ids = HashSet::new();
    if include_self {
        ids.insert(entry.id.clone());
    }
    if let Some(data) = entry.data() {
        if let Some(items) = data.get("entryIds").and_then(Value::as_array) {
            for item in items {
                if let Some(id) = item.as_str() {
                    ids.insert(id.to_owned());
                }
            }
        }
        for key in ["messageId", "entryId"] {
            if let Some(id) = data.get(key).and_then(Value::as_str) {
                ids.insert(id.to_owned());
            }
        }
    }
    ids
}

fn is_branch_control(entry: &SessionEntry) -> bool {
    matches!(
        entry.custom_type(),
        Some(
            "openflowRewind"
                | "openflowDeleted"
                | "openflowDeletedUser"
                | "openflowDeletedEntry"
                | "openflowRetriedMessage"
                | "openflowSubAgent"
                | "openflowSubAgentInfo"
        )
    )
}

fn is_task_boundary(entry: &SessionEntry) -> bool {
    if entry.custom_type() == Some("openflowGoalRound") {
        return true;
    }
    if entry.role() == Some("user") || entry.custom_type() == Some("openflowDeletedUser") {
        return true;
    }
    matches!(
        entry.custom_type(),
        Some("agentMessage") | Some("openflowPeerMessage")
    ) && entry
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

fn text_from_content(content: &Value) -> String {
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

fn parse_confirmed_parts(bytes: &[u8]) -> ConfirmedParts {
    let mut parts = ConfirmedParts {
        header: None,
        header_line: None,
        entries: Vec::new(),
        version: 0,
        error: None,
        foreign: false,
        appendable: bytes.ends_with(b"\n"),
    };
    let mut ids = HashSet::new();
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
        if parts.header.is_none() && parts.error.is_none() {
            match parse_header(line) {
                HeaderOutcome::Valid(header, version) => {
                    parts.header = Some(header);
                    parts.header_line = String::from_utf8(segment.to_vec()).ok();
                    parts.version = version;
                }
                HeaderOutcome::Unsupported(header, version) => {
                    parts.header = Some(header);
                    parts.header_line = String::from_utf8(segment.to_vec()).ok();
                    parts.version = version;
                    break;
                }
                HeaderOutcome::Foreign => {
                    parts.foreign = true;
                    break;
                }
                HeaderOutcome::Invalid => {
                    parts.error = Some(ConfirmedError {
                        line: line_number,
                        offset: line_offset,
                    });
                    break;
                }
            }
            continue;
        }
        let value = serde_json::from_slice::<Value>(line).ok();
        let unterminated = offset > bytes.len();
        if value.is_none() && unterminated {
            break;
        }
        let entry = value
            .and_then(|value| value.as_object().cloned())
            .filter(|raw| raw.get("format").and_then(Value::as_str) != Some(SESSION_FORMAT))
            .and_then(|raw| SessionEntry::new(raw, String::from_utf8(segment.to_vec()).ok()).ok());
        let Some(entry) = entry else {
            parts.error = Some(ConfirmedError {
                line: line_number,
                offset: line_offset,
            });
            break;
        };
        if !ids.insert(entry.id.clone()) {
            parts.error = Some(ConfirmedError {
                line: line_number,
                offset: line_offset,
            });
            break;
        }
        parts.entries.push(entry);
    }
    if !saw_content || parts.header.is_none() {
        parts.error = Some(ConfirmedError { line: 1, offset: 0 });
    }
    parts
}

fn parse_header(line: &[u8]) -> HeaderOutcome {
    let Some(header) = serde_json::from_slice::<Value>(line)
        .ok()
        .and_then(|value| value.as_object().cloned())
    else {
        return HeaderOutcome::Invalid;
    };
    if header.get("format").and_then(Value::as_str) != Some(SESSION_FORMAT) {
        return if is_foreign_header(&header) {
            HeaderOutcome::Foreign
        } else {
            HeaderOutcome::Invalid
        };
    }
    let Some(version) = header.get("version").and_then(Value::as_u64) else {
        return HeaderOutcome::Invalid;
    };
    if !header
        .get("id")
        .and_then(Value::as_str)
        .is_some_and(|id| !id.is_empty())
        || !header.get("timestamp").is_some_and(Value::is_string)
    {
        return HeaderOutcome::Invalid;
    }
    if version > u64::from(SESSION_VERSION) {
        let Ok(version) = u32::try_from(version) else {
            return HeaderOutcome::Invalid;
        };
        HeaderOutcome::Unsupported(header, version)
    } else if version == u64::from(SESSION_VERSION) {
        HeaderOutcome::Valid(header, SESSION_VERSION)
    } else {
        HeaderOutcome::Invalid
    }
}

pub(crate) fn is_foreign_header(header: &Map<String, Value>) -> bool {
    header
        .get("format")
        .and_then(Value::as_str)
        .is_some_and(|format| !format.is_empty())
        || header.get("type").and_then(Value::as_str).is_some()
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
    use serde_json::json;

    use super::*;

    const HEADER_TS: &str = "2026-01-01T00:00:00.000Z";
    const TS1: &str = "2026-01-01T00:00:01.000Z";
    const TS2: &str = "2026-01-01T00:00:02.000Z";
    const TS3: &str = "2026-01-01T00:00:03.000Z";
    const TS4: &str = "2026-01-01T00:00:04.000Z";

    fn document() -> SessionDocument {
        SessionDocument::new(
            "session-id".to_owned(),
            HEADER_TS.to_owned(),
            "workspace".to_owned(),
        )
    }

    fn header_line(id: &str) -> String {
        json!({
            "format": SESSION_FORMAT,
            "version": SESSION_VERSION,
            "id": id,
            "timestamp": HEADER_TS,
            "cwd": "workspace",
        })
        .to_string()
    }

    fn item_line(id: &str, role: &str, content: Value) -> String {
        json!({
            "id": id,
            "timestamp": TS1,
            "item": {"role": role, "content": content},
        })
        .to_string()
    }

    fn custom_line(id: &str, custom_type: &str, data: Value) -> String {
        json!({
            "id": id,
            "timestamp": TS1,
            "customType": custom_type,
            "data": data,
        })
        .to_string()
    }

    fn lines(bytes: &[u8]) -> Vec<String> {
        String::from_utf8_lossy(bytes)
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn ids(document: &SessionDocument) -> Vec<String> {
        document
            .branch()
            .iter()
            .map(|entry| entry.id.clone())
            .collect()
    }

    fn item_ids(document: &SessionDocument) -> Vec<String> {
        document
            .branch()
            .iter()
            .filter(|entry| entry.role().is_some())
            .map(|entry| entry.id.clone())
            .collect()
    }

    #[test]
    fn header_item_custom_and_compaction_round_trip() {
        let mut document = document();
        let user = document
            .append_message("user", Value::String("hello".to_owned()), TS1)
            .unwrap();
        document
            .append_custom(
                "openflowUserMessage",
                json!({"messageId": user, "content": "hello", "attachments": [], "mentions": []}),
                TS1,
            )
            .unwrap();
        let assistant = document
            .append_message_map(
                json!({
                    "role": "assistant",
                    "content": [{"type": "text", "text": "hi"}],
                    "provider": "provider",
                    "model": "model",
                    "stopReason": "stop",
                })
                .as_object()
                .unwrap()
                .clone(),
                TS2,
            )
            .unwrap();
        let compaction = document
            .append_compaction("summary", &user, 42, None, None, TS3)
            .unwrap();
        let bytes = document.encode().unwrap();
        let parsed = SessionDocument::parse(&bytes).unwrap();
        assert_eq!(parsed.header_id(), "session-id");
        assert_eq!(parsed.cwd(), "workspace");
        assert_eq!(parsed.message_count(), 2);
        assert_eq!(
            parsed.entry(&user).and_then(SessionEntry::role),
            Some("user")
        );
        assert_eq!(
            parsed.entry(&assistant).and_then(SessionEntry::role),
            Some("assistant")
        );
        assert_eq!(
            parsed
                .entry(&compaction)
                .map(|entry| entry.entry_type.as_str()),
            Some("compaction")
        );
        let replacement = parsed.compaction_replacement().unwrap();
        assert_eq!(
            replacement.first(),
            Some(&json!({"role": "user", "content": "summary"}))
        );
        assert_eq!(replacement.len(), 3);
        assert_eq!(parsed.encode().unwrap(), bytes);
    }

    #[test]
    fn unknown_records_and_fields_are_preserved_byte_for_byte() {
        let header = json!({
            "format": SESSION_FORMAT,
            "version": SESSION_VERSION,
            "id": "session-id",
            "timestamp": HEADER_TS,
            "cwd": "workspace",
            "futureHeader": {"x": 1},
        })
        .to_string();
        let unknown = json!({
            "id": "future-1",
            "timestamp": TS1,
            "futureKind": {"nested": [1, 2]},
            "extra": true,
        })
        .to_string();
        let item = json!({
            "id": "a",
            "timestamp": TS2,
            "item": {"role": "user", "content": "hello", "futureItem": 7},
            "futureTop": "keep",
        })
        .to_string();
        let bytes = format!("{header}\n{unknown}\n{item}\n");
        let mut document = SessionDocument::parse(bytes.as_bytes()).unwrap();
        assert_eq!(document.encode().unwrap(), bytes.as_bytes());

        document.append_session_info("Renamed", TS3).unwrap();
        let encoded = document.encode().unwrap();
        let encoded_lines = lines(&encoded);
        assert_eq!(
            encoded_lines.first().map(String::as_str),
            Some(header.as_str())
        );
        assert_eq!(
            encoded_lines.get(1).map(String::as_str),
            Some(unknown.as_str())
        );
        assert_eq!(
            encoded_lines.get(2).map(String::as_str),
            Some(item.as_str())
        );
        assert_eq!(encoded_lines.len(), 4);

        document.set_parent_session("parent-session");
        let encoded = document.encode().unwrap();
        let modified_lines = lines(&encoded);
        let modified_header: Value = serde_json::from_str(modified_lines.first().unwrap()).unwrap();
        assert_eq!(modified_header["parentSession"], json!("parent-session"));
        assert_eq!(modified_header["futureHeader"], json!({"x": 1}));
        assert_eq!(
            modified_lines.get(1).map(String::as_str),
            Some(unknown.as_str())
        );
        assert_eq!(
            modified_lines.get(2).map(String::as_str),
            Some(item.as_str())
        );
    }

    #[test]
    fn no_edit_encode_is_byte_identical() {
        let mut document = document();
        document
            .append_custom(
                "openflowPlanMode",
                Value::Bool(true),
                "2026-01-01T00:00:01.000Z",
            )
            .unwrap();
        let bytes = document.encode().unwrap();
        let parsed = SessionDocument::parse(&bytes).unwrap();
        assert_eq!(parsed.encode().unwrap(), bytes);
    }

    #[test]
    fn rewinds_truncate_and_later_appends_are_effective_again() {
        let mut document = document();
        let first = document
            .append_message("user", Value::String("a".to_owned()), TS1)
            .unwrap();
        let second = document
            .append_message("user", Value::String("b".to_owned()), TS2)
            .unwrap();
        let rewind = document
            .append_custom("openflowRewind", json!({"entryId": first}), TS3)
            .unwrap();
        assert_eq!(ids(&document), vec![first.clone()]);
        assert!(document.entry(&rewind).is_some());
        assert!(document.branch().iter().all(|entry| entry.id != rewind));
        assert!(document.entry(&second).is_some());

        let third = document
            .append_message("user", Value::String("c".to_owned()), TS4)
            .unwrap();
        assert_eq!(ids(&document), vec![first, third]);
        let reopened = SessionDocument::parse(&document.encode().unwrap()).unwrap();
        assert_eq!(reopened.branch().len(), 2);
        assert_eq!(reopened.branch()[1].text_content(), "c");
    }

    #[test]
    fn deleted_and_retried_records_hide_items() {
        let mut document = document();
        let user = document
            .append_message("user", Value::String("hello".to_owned()), TS1)
            .unwrap();
        let metadata = document
            .append_custom(
                "openflowUserMessage",
                json!({"messageId": user, "delivery": "steer"}),
                TS1,
            )
            .unwrap();
        let assistant = document
            .append_message("assistant", Value::String("failed".to_owned()), TS2)
            .unwrap();
        document
            .append_custom(
                "openflowRetriedMessage",
                json!({"messageId": assistant}),
                TS2,
            )
            .unwrap();
        assert!(ids(&document).contains(&user));
        assert!(!ids(&document).contains(&assistant));

        document
            .append_custom(
                "openflowDeleted",
                json!({"entryIds": [user, metadata]}),
                TS3,
            )
            .unwrap();
        assert!(!ids(&document).contains(&user));
        assert!(!ids(&document).contains(&metadata));
        assert!(!ids(&document).contains(&assistant));
        assert!(
            document
                .branch()
                .iter()
                .any(|entry| entry.custom_type() == Some("openflowRetriedMessage"))
        );
    }

    #[test]
    fn legacy_delete_markers_hide_matching_items() {
        let header = header_line("session-id");
        let user = item_line("a", "user", Value::String("hello".to_owned()));
        let marker = custom_line("a2", "openflowDeletedUser", json!({"entryIds": ["a"]}));
        let bytes = format!("{header}\n{user}\n{marker}\n");
        let document = SessionDocument::parse(bytes.as_bytes()).unwrap();
        assert!(document.branch().iter().all(|entry| entry.id != "a"));
        assert!(
            document
                .branch()
                .iter()
                .any(|entry| entry.custom_type() == Some("openflowDeletedUser"))
        );
    }

    #[test]
    fn compaction_details_round_trip() {
        let mut document = document();
        let user = document
            .append_message("user", Value::String("hello".to_owned()), TS1)
            .unwrap();
        let details = json!({
            "modelSummary": "model summary",
            "readFiles": ["src/a.rs"],
            "modifiedFiles": ["src/b.rs"],
        });
        let compaction = document
            .append_compaction("final summary", &user, 42, None, Some(details.clone()), TS2)
            .unwrap();
        let bytes = document.encode().unwrap();
        let parsed = SessionDocument::parse(&bytes).unwrap();
        let entry = parsed.entry(&compaction).expect("compaction");
        assert_eq!(entry.raw.get("details"), Some(&details));
        assert_eq!(entry.raw.get("summary"), Some(&json!("final summary")));
    }

    #[test]
    fn compaction_does_not_remove_effective_entries() {
        let mut document = document();
        let user = document
            .append_message("user", Value::String("hello".to_owned()), TS1)
            .unwrap();
        document
            .append_compaction("summary", &user, 10, None, None, TS2)
            .unwrap();
        assert!(ids(&document).contains(&user));
        assert_eq!(
            document
                .branch()
                .iter()
                .filter(|entry| entry.entry_type == "compaction")
                .count(),
            1
        );
        let replacement = document.compaction_replacement().unwrap();
        assert_eq!(replacement.len(), 2);
        assert_eq!(replacement[0]["content"], json!("summary"));
        assert_eq!(replacement[1]["content"], json!("hello"));
    }

    #[test]
    fn compaction_anchor_prefers_the_live_branch_position() {
        let mut document = document();
        document
            .append_message("user", Value::String("hello".to_owned()), TS1)
            .unwrap();
        let kept = document
            .append_message("assistant", Value::String("hi".to_owned()), TS2)
            .unwrap();
        document
            .append_compaction("summary", &kept, 10, None, None, TS3)
            .unwrap();
        assert_eq!(document.compaction_anchor(), CompactionAnchor::Start(1));
    }

    #[test]
    fn compaction_anchor_walks_forward_when_the_anchor_is_deleted() {
        let mut document = document();
        document
            .append_message("user", Value::String("before".to_owned()), TS1)
            .unwrap();
        let kept = document
            .append_message("assistant", Value::String("kept".to_owned()), TS2)
            .unwrap();
        document
            .append_message("user", Value::String("after".to_owned()), TS3)
            .unwrap();
        document
            .append_compaction("summary", &kept, 10, None, None, TS4)
            .unwrap();
        document
            .append_custom("openflowDeleted", json!({"entryIds": [kept]}), TS4)
            .unwrap();
        assert_eq!(document.compaction_anchor(), CompactionAnchor::Start(1));
        assert_eq!(document.branch()[1].text_content(), "after");
    }

    #[test]
    fn compaction_anchor_skips_unknown_ids_to_the_entries_after_the_record() {
        let mut document = document();
        document
            .append_message("user", Value::String("before".to_owned()), TS1)
            .unwrap();
        document
            .append_entry(
                json!({
                    "timestamp": TS2,
                    "replacement": [],
                    "tokensBefore": 10,
                    "firstKeptEntryId": "missing",
                })
                .as_object()
                .unwrap()
                .clone(),
            )
            .unwrap();
        assert_eq!(document.compaction_anchor(), CompactionAnchor::Start(2));
    }

    #[test]
    fn compaction_anchor_marks_legacy_records_without_an_id() {
        let mut document = document();
        document
            .append_message("user", Value::String("hello".to_owned()), TS1)
            .unwrap();
        document
            .append_entry(
                json!({
                    "timestamp": TS2,
                    "replacement": [{"role": "user", "content": "summary"}],
                    "tokensBefore": 10,
                })
                .as_object()
                .unwrap()
                .clone(),
            )
            .unwrap();
        assert_eq!(document.compaction_anchor(), CompactionAnchor::Legacy(1));
    }

    #[test]
    fn latest_checklist_returns_the_last_record() {
        let mut document = document();
        document
            .append_custom(
                "openflowChecklist",
                json!({"items": [{"step": "old", "status": "pending"}]}),
                TS1,
            )
            .unwrap();
        document
            .append_custom(
                "openflowChecklist",
                json!({"items": [{"step": "new", "status": "in_progress"}]}),
                TS2,
            )
            .unwrap();
        let checklist = document.latest_checklist().expect("checklist");
        assert_eq!(checklist.items.len(), 1);
        assert_eq!(checklist.items[0].step, "new");
        assert_eq!(
            checklist.items[0].status,
            crate::contracts::ChecklistStatus::InProgress
        );
    }

    #[test]
    fn compaction_retains_project_context_for_carried_user_entries() {
        let mut document = document();
        let user = document
            .append_message("user", Value::String("hello".to_owned()), TS1)
            .unwrap();
        document
            .append_custom(
                "openflowProjectContext",
                json!({
                    "messageId": user,
                    "sessionId": "session-id",
                    "cheatSheet": "cheat",
                    "overview": null,
                    "cards": [],
                }),
                TS1,
            )
            .unwrap();
        document
            .append_compaction("summary", &user, 10, None, None, TS2)
            .unwrap();
        let replacement = document.compaction_replacement().unwrap();
        assert_eq!(replacement.len(), 3);
        let custom = replacement
            .iter()
            .find_map(|item| item.get("openflowCustomEntry"))
            .expect("custom context");
        assert_eq!(
            custom.get("customType").and_then(Value::as_str),
            Some("openflowProjectContext")
        );
        let entry = SessionEntry::from_replacement_item(replacement[2].clone())
            .expect("replacement custom entry");
        assert_eq!(entry.custom_type(), Some("openflowProjectContext"));
        assert_eq!(
            entry.data().and_then(|data| data.get("messageId")),
            Some(&json!(user))
        );
    }

    #[test]
    fn prompt_decisions_project_last_wins_in_first_seen_order_and_survive_compaction() {
        let mut document = document();
        document
            .append_custom(
                "openflowPromptDecision",
                json!({"callId": "call-1", "node": "shot", "decision": "accepted"}),
                TS1,
            )
            .unwrap();
        let user = document
            .append_message("user", Value::String("hello".to_owned()), TS1)
            .unwrap();
        document
            .append_custom(
                "openflowPromptDecision",
                json!({"callId": "call-2", "node": "shot", "decision": "accepted"}),
                TS1,
            )
            .unwrap();
        document
            .append_custom(
                "openflowPromptDecision",
                json!({"callId": "call-1", "node": "shot", "decision": "discarded"}),
                TS2,
            )
            .unwrap();
        let decisions = document.prompt_decisions();
        assert_eq!(decisions.len(), 2);
        assert_eq!(decisions[0].call_id, "call-1");
        assert_eq!(decisions[0].decision, crate::contracts::PromptDecision::Discarded);
        assert_eq!(decisions[1].call_id, "call-2");
        assert_eq!(decisions[1].decision, crate::contracts::PromptDecision::Accepted);

        document
            .append_compaction("summary", &user, 10, None, None, TS2)
            .unwrap();
        let carried = document
            .compaction_replacement()
            .unwrap()
            .iter()
            .filter(|item| {
                item.get("openflowCustomEntry")
                    .and_then(|custom| custom.get("customType"))
                    .and_then(Value::as_str)
                    == Some("openflowPromptDecision")
            })
            .count();
        assert!(carried >= 2);
        let projected = document.prompt_decisions();
        assert_eq!(projected.len(), 2);
        assert_eq!(projected[0].call_id, "call-1");
        assert_eq!(projected[0].decision, crate::contracts::PromptDecision::Discarded);
        assert_eq!(projected[1].call_id, "call-2");
    }

    #[test]
    fn branch_creates_a_document_with_parent_and_without_controls() {
        let mut source = document();
        let user = source
            .append_message("user", Value::String("hello".to_owned()), TS1)
            .unwrap();
        let assistant = source
            .append_message("assistant", Value::String("hi".to_owned()), TS2)
            .unwrap();
        source
            .append_custom("openflowDeleted", json!({"entryIds": ["ghost"]}), TS2)
            .unwrap();
        source
            .append_custom("openflowRetriedMessage", json!({"messageId": "ghost"}), TS2)
            .unwrap();
        source
            .append_subagent_info(
                &SubAgentRecord {
                    file: "child.jsonl".to_owned(),
                    run_id: None,
                    parent_file: "session.jsonl".to_owned(),
                    name: "child".to_owned(),
                    task: "task".to_owned(),
                    status: "running".to_owned(),
                    result: None,
                    provider_id: None,
                    model_id: None,
                    thinking_level: None,
                    team: None,
                },
                TS2,
            )
            .unwrap();
        let later = source
            .append_message("user", Value::String("next".to_owned()), TS3)
            .unwrap();
        source
            .append_message("assistant", Value::String("next reply".to_owned()), TS4)
            .unwrap();

        let branch = source
            .branch_document(Some(&later), None, "branch-id".to_owned(), TS4.to_owned())
            .unwrap();
        assert_eq!(branch.header_id(), "branch-id");
        assert_eq!(branch.parent_session().as_deref(), Some("session-id"));
        assert_eq!(branch.name().as_deref(), Some("hello · 分支"));
        assert_eq!(
            item_ids(&branch),
            vec![user.clone(), assistant.clone(), later.clone()]
        );
        let bytes = branch.encode().unwrap();
        let reopened = SessionDocument::parse(&bytes).unwrap();
        assert_eq!(item_ids(&reopened), item_ids(&branch));
        assert!(reopened.branch().iter().all(|entry| {
            !matches!(
                entry.custom_type(),
                Some(
                    "openflowDeleted"
                        | "openflowRetriedMessage"
                        | "openflowSubAgentInfo"
                        | "openflowSubAgent"
                )
            )
        }));

        let reply = source
            .branch_document(None, Some(&user), "reply-id".to_owned(), TS4.to_owned())
            .unwrap();
        assert_eq!(item_ids(&reply), vec![user, assistant]);
    }

    #[test]
    fn empty_session_has_only_the_header() {
        let document = new_session_document(
            "empty-id".to_owned(),
            "workspace".to_owned(),
            HEADER_TS.to_owned(),
        );
        let bytes = document.encode().unwrap();
        let lines = lines(&bytes);
        assert_eq!(lines.len(), 1);
        let header: Value = serde_json::from_str(&lines[0]).unwrap();
        assert_eq!(header["format"], json!(SESSION_FORMAT));
        assert_eq!(header["version"], json!(SESSION_VERSION));
        assert_eq!(header["id"], json!("empty-id"));
        assert_eq!(header["cwd"], json!("workspace"));
        assert!(header.get("type").is_none());
        let parsed = SessionDocument::parse(&bytes).unwrap();
        assert!(parsed.entries().is_empty());
        assert!(parsed.branch().is_empty());
        assert_eq!(parsed.encode().unwrap(), bytes);
    }

    #[test]
    fn pi_tree_headers_are_read_only_and_invalid() {
        let bytes = concat!(
            "{\"type\":\"session\",\"id\":\"pi\",\"timestamp\":\"2026-01-01T00:00:00.000Z\",\"cwd\":\"/tmp\",\"version\":3}\n",
            "{\"type\":\"message\",\"id\":\"a\",\"parentId\":null,\"timestamp\":\"2026-01-01T00:00:01.000Z\",\"message\":{\"role\":\"user\",\"content\":\"hi\"}}\n",
        );
        let confirmed = SessionDocument::parse_confirmed_prefix(bytes.as_bytes());
        assert!(confirmed.readonly());
        assert!(confirmed.entries().is_empty());
        assert_eq!(confirmed.bytes(), bytes.as_bytes());
        let document = confirmed.document();
        assert!(document.readonly());
        assert!(document.encode().is_err());
        assert_eq!(
            SessionDocument::parse(bytes.as_bytes()).err(),
            Some(AgentError::SessionInvalid)
        );
    }

    #[test]
    fn future_versions_are_read_only_and_invalid() {
        let bytes = format!(
            "{}\n",
            json!({
                "format": SESSION_FORMAT,
                "version": SESSION_VERSION + 1,
                "id": "future",
                "timestamp": HEADER_TS,
                "cwd": "workspace",
            })
        );
        let confirmed = SessionDocument::parse_confirmed_prefix(bytes.as_bytes());
        assert!(confirmed.readonly());
        assert_eq!(
            SessionDocument::parse(bytes.as_bytes()).err(),
            Some(AgentError::SessionInvalid)
        );
    }

    #[test]
    fn damaged_lines_stop_the_confirmed_prefix() {
        let first = header_line("session-id");
        let second = item_line("a", "user", Value::String("kept".to_owned()));
        let third = "{\"id\":\"b\",\"timestamp\":";
        let bytes = format!("{first}\n{second}\n{third}\n");
        let confirmed = SessionDocument::parse_confirmed_prefix(bytes.as_bytes());
        assert_eq!(confirmed.entries().len(), 1);
        assert_eq!(confirmed.entries()[0].id, "a");
        let error = confirmed.error().unwrap();
        assert_eq!(error.line, 3);
        assert_eq!(error.offset, first.len() + second.len() + 2);
        assert!(SessionDocument::parse(bytes.as_bytes()).is_err());
        let document = confirmed.document();
        assert!(document.readonly());
        assert!(document.encode().is_err());
    }

    #[test]
    fn torn_final_line_recovers_the_confirmed_prefix_and_forces_a_full_rewrite() {
        let intact = format!(
            "{}\n{}\n",
            header_line("session-id"),
            item_line("a", "user", Value::String("kept".to_owned())),
        );
        let lost = item_line("b", "assistant", Value::String("丢失".to_owned()));
        for end in 1..lost.len() {
            let mut torn = intact.clone().into_bytes();
            torn.extend_from_slice(&lost.as_bytes()[..end]);
            let confirmed = SessionDocument::parse_confirmed_prefix(&torn);
            assert!(!confirmed.readonly());
            assert_eq!(confirmed.entries().len(), 1);
            let mut document = SessionDocument::parse(&torn).unwrap();
            document.mark_persisted();
            document
                .append_message("assistant", Value::String("next".to_owned()), TS2)
                .unwrap();
            assert_eq!(document.encode_appended_delta().unwrap(), None);
            let rewritten = document.encode().unwrap();
            assert!(rewritten.starts_with(intact.as_bytes()));
            assert_eq!(lines(&rewritten).len(), 3);
        }
        assert!(SessionDocument::parse(&header_line("session-id").as_bytes()[..20]).is_err());
    }

    #[test]
    fn complete_final_line_without_a_newline_is_kept_and_not_appended_to() {
        let bytes = format!(
            "{}\n{}",
            header_line("session-id"),
            item_line("a", "user", Value::String("kept".to_owned())),
        );
        let mut document = SessionDocument::parse(bytes.as_bytes()).unwrap();
        assert_eq!(document.entries().len(), 1);
        document
            .append_message("assistant", Value::String("next".to_owned()), TS2)
            .unwrap();
        assert_eq!(document.encode_appended_delta().unwrap(), None);
        assert_eq!(lines(&document.encode().unwrap()).len(), 3);
    }

    #[test]
    fn appended_deltas_extend_the_persisted_bytes_to_the_full_encoding() {
        let mut document = document();
        document
            .append_message("user", Value::String("one".to_owned()), TS1)
            .unwrap();
        assert_eq!(document.encode_appended_delta().unwrap(), None);
        let mut persisted = document.encode().unwrap();
        document.mark_persisted();
        assert_eq!(document.encode_appended_delta().unwrap(), None);
        for _ in 0..2 {
            document
                .append_message("assistant", Value::String("two".to_owned()), TS2)
                .unwrap();
            document
                .append_custom("openflowPlanMode", Value::Bool(true), TS3)
                .unwrap();
            let delta = document.encode_appended_delta().unwrap().unwrap();
            assert_eq!(lines(&delta).len(), 2);
            persisted.extend(delta);
            document.mark_persisted();
            assert_eq!(document.encode().unwrap(), persisted);
        }
        let reopened = SessionDocument::parse(&persisted).unwrap();
        assert_eq!(ids(&reopened), ids(&document));
    }

    #[test]
    fn rewritten_headers_and_appended_records_survive_the_next_full_encoding() {
        let bytes = format!(
            "{}\n{}\n",
            header_line("session-id"),
            item_line("a", "user", Value::String("kept".to_owned())),
        );
        let mut document = SessionDocument::parse(bytes.as_bytes()).unwrap();
        document.set_parent_session("parent");
        let mut persisted = document.encode().unwrap();
        document.mark_persisted();
        assert_eq!(document.encode().unwrap(), persisted);
        document
            .append_message("assistant", Value::String("next".to_owned()), TS2)
            .unwrap();
        persisted.extend(document.encode_appended_delta().unwrap().unwrap());
        document.mark_persisted();
        assert_eq!(document.encode().unwrap(), persisted);
        let reopened = SessionDocument::parse(&persisted).unwrap();
        assert_eq!(reopened.parent_session().as_deref(), Some("parent"));
        assert_eq!(reopened.entries().len(), 2);
    }

    #[test]
    fn edited_records_and_headers_require_a_full_rewrite() {
        let mut document = document();
        document
            .append_message("user", Value::String("one".to_owned()), TS1)
            .unwrap();
        let context = document
            .append_plugin_context("plugin", "Plugin", "1.0.0", "text", TS1)
            .unwrap();
        document.mark_persisted();
        let message = document
            .append_message("user", Value::String("two".to_owned()), TS2)
            .unwrap();
        document
            .consume_plugin_context(&[context], &message)
            .unwrap();
        assert_eq!(document.encode_appended_delta().unwrap(), None);
        document.mark_persisted();

        document
            .append_message("assistant", Value::String("three".to_owned()), TS3)
            .unwrap();
        assert!(document.encode_appended_delta().unwrap().is_some());
        document.set_parent_session("parent");
        assert_eq!(document.encode_appended_delta().unwrap(), None);
    }

    #[test]
    fn duplicate_record_ids_are_rejected() {
        let bytes = format!(
            "{}\n{}\n{}\n",
            header_line("session-id"),
            item_line("a", "user", Value::String("first".to_owned())),
            item_line("a", "assistant", Value::String("again".to_owned())),
        );
        assert_eq!(
            SessionDocument::parse(bytes.as_bytes()).err(),
            Some(AgentError::SessionInvalid)
        );
    }

    #[test]
    fn apply_delete_appends_one_record_with_tool_results_and_metadata() {
        let mut document = document();
        let user = document
            .append_message("user", Value::String("hello".to_owned()), TS1)
            .unwrap();
        let metadata = document
            .append_custom(
                "openflowUserMessage",
                json!({"messageId": user, "delivery": "followUp"}),
                TS1,
            )
            .unwrap();
        let assistant = document
            .append_message_map(
                json!({
                    "role": "assistant",
                    "content": [{"type": "toolCall", "id": "call-1", "name": "echo", "arguments": {}}],
                })
                .as_object()
                .unwrap()
                .clone(),
                TS2,
            )
            .unwrap();
        let tool = document
            .append_message_map(
                json!({
                    "role": "toolResult",
                    "toolCallId": "call-1",
                    "content": [{"type": "text", "text": "result"}],
                })
                .as_object()
                .unwrap()
                .clone(),
                TS3,
            )
            .unwrap();
        let before = document.encode().unwrap();
        document
            .apply_delete(std::slice::from_ref(&assistant), None, TS4)
            .unwrap();
        let after = document.encode().unwrap();
        assert!(after.starts_with(&before));
        assert_eq!(lines(&after).len(), lines(&before).len() + 1);
        let record: Value = serde_json::from_str(lines(&after).last().unwrap()).unwrap();
        assert_eq!(record["customType"], json!("openflowDeleted"));
        assert_eq!(
            record["data"]["entryIds"],
            json!([assistant.clone(), tool.clone()])
        );

        document
            .apply_delete(std::slice::from_ref(&user), None, TS4)
            .unwrap();
        let record: Value =
            serde_json::from_str(lines(&document.encode().unwrap()).last().unwrap()).unwrap();
        assert_eq!(
            record["data"]["entryIds"],
            json!([user.clone(), metadata.clone()])
        );
        assert_eq!(record["data"]["delivery"], json!("followUp"));
    }

    #[test]
    fn set_leaf_appends_a_rewind_record() {
        let mut document = document();
        let first = document
            .append_message("user", Value::String("a".to_owned()), TS1)
            .unwrap();
        document
            .append_message("user", Value::String("b".to_owned()), TS2)
            .unwrap();
        document.set_leaf(Some(first.clone())).unwrap();
        assert_eq!(ids(&document), vec![first]);
        assert!(
            document
                .branch()
                .iter()
                .all(|entry| entry.custom_type() != Some("openflowRewind"))
        );
        let third = document
            .append_message("user", Value::String("c".to_owned()), TS3)
            .unwrap();
        assert_eq!(document.branch().len(), 2);
        assert_eq!(document.branch()[1].id, third);

        document.set_leaf(None).unwrap();
        assert!(document.branch().is_empty());
        let reopened = SessionDocument::parse(&document.encode().unwrap()).unwrap();
        assert!(reopened.branch().is_empty());
    }

    #[test]
    fn appended_records_use_unique_ids_and_supplied_timestamps() {
        let mut document = document();
        let mut seen = HashSet::new();
        for index in 0..16 {
            let id = document
                .append_message("user", Value::String(format!("message {index}")), TS1)
                .unwrap();
            assert!(seen.insert(id));
        }
        assert_eq!(seen.len(), 16);
        assert!(document.branch().iter().all(|entry| entry.timestamp == TS1));
    }

    #[test]
    fn documented_fixtures_parse_and_round_trip() {
        let openflow = include_bytes!("../tests/fixtures/sessions/openflow-v1.jsonl");
        let document = SessionDocument::parse(openflow).unwrap();
        assert_eq!(document.encode().unwrap(), openflow);
        assert!(document.name().is_some());
        assert_eq!(document.message_count(), 2);

        let pi = include_bytes!("../tests/fixtures/sessions/pi-tree-v3.jsonl");
        assert_eq!(
            SessionDocument::parse(pi).err(),
            Some(AgentError::SessionInvalid)
        );
        assert!(SessionDocument::parse_confirmed_prefix(pi).readonly());
    }

    #[test]
    fn thinking_duration_round_trips_and_legacy_missing_is_none() {
        let mut document = document();
        document
            .append_message(
                "assistant",
                json!([
                    {"type": "thinking", "thinking": "fast", "durationMs": 350},
                    {"type": "thinking", "thinking": "legacy"}
                ]),
                TS1,
            )
            .unwrap();
        let parsed = SessionDocument::parse(&document.encode().unwrap()).unwrap();
        let entry = parsed.branch().into_iter().next().expect("assistant entry");
        let parts = entry
            .content()
            .and_then(Value::as_array)
            .expect("content parts");
        let recorded: crate::contracts::PersistedThinking =
            serde_json::from_value(parts[0].clone()).unwrap();
        assert_eq!(recorded.thinking, "fast");
        assert_eq!(recorded.duration_ms, Some(350));
        let legacy: crate::contracts::PersistedThinking =
            serde_json::from_value(parts[1].clone()).unwrap();
        assert_eq!(legacy.thinking, "legacy");
        assert_eq!(legacy.duration_ms, None);

        let absent = serde_json::to_value(crate::contracts::PersistedThinking {
            thinking: "plain".to_owned(),
            duration_ms: None,
        })
        .unwrap();
        assert!(absent.get("durationMs").is_none());
        let present = serde_json::to_value(crate::contracts::PersistedThinking {
            thinking: "timed".to_owned(),
            duration_ms: Some(1_200),
        })
        .unwrap();
        assert_eq!(present["durationMs"], json!(1_200));
    }

    #[test]
    fn thinking_level_preserves_unset_default_and_explicit_off() {
        let unset = document();
        assert_eq!(unset.thinking_level(), None);

        let mut default = document();
        default.append_thinking_level_change(None, TS1).unwrap();
        let parsed = SessionDocument::parse(&default.encode().unwrap()).unwrap();
        assert_eq!(parsed.thinking_level(), Some(None));

        let mut off = document();
        off.append_thinking_level_change(Some(providers::ThinkingLevel::Off), TS1)
            .unwrap();
        let parsed = SessionDocument::parse(&off.encode().unwrap()).unwrap();
        assert_eq!(
            parsed.thinking_level(),
            Some(Some(providers::ThinkingLevel::Off))
        );
    }

    #[test]
    fn context_limit_round_trips_all_modes_and_reads_legacy_records() {
        let default = document();
        assert_eq!(default.context_limit(), ContextLimit::Auto);

        let mut configured = document();
        configured
            .append_context_limit_change(ContextLimit::Custom(64_000), TS1)
            .unwrap();
        let parsed = SessionDocument::parse(&configured.encode().unwrap()).unwrap();
        assert_eq!(parsed.context_limit(), ContextLimit::Custom(64_000));
        let latest: Value =
            serde_json::from_str(lines(&configured.encode().unwrap()).last().unwrap()).unwrap();
        assert_eq!(latest["customType"], json!("context_limit_change"));
        assert_eq!(latest["data"]["mode"], json!("custom"));
        assert_eq!(latest["data"]["maxContextTokens"], json!(64_000));

        configured
            .append_context_limit_change(ContextLimit::ModelMax, TS2)
            .unwrap();
        let parsed = SessionDocument::parse(&configured.encode().unwrap()).unwrap();
        assert_eq!(parsed.context_limit(), ContextLimit::ModelMax);
        let latest: Value =
            serde_json::from_str(lines(&configured.encode().unwrap()).last().unwrap()).unwrap();
        assert_eq!(latest["data"]["mode"], json!("modelMax"));
        assert_eq!(latest["data"]["maxContextTokens"], Value::Null);

        configured
            .append_context_limit_change(ContextLimit::Auto, TS3)
            .unwrap();
        let parsed = SessionDocument::parse(&configured.encode().unwrap()).unwrap();
        assert_eq!(parsed.context_limit(), ContextLimit::Auto);
        let latest: Value =
            serde_json::from_str(lines(&configured.encode().unwrap()).last().unwrap()).unwrap();
        assert_eq!(latest["data"]["mode"], json!("auto"));
        assert_eq!(latest["data"]["maxContextTokens"], Value::Null);
    }

    #[test]
    fn legacy_context_limit_records_map_to_custom_or_auto() {
        let mut numbered = document();
        numbered
            .append_custom(
                "context_limit_change",
                json!({"maxContextTokens": 32_000}),
                TS1,
            )
            .unwrap();
        let parsed = SessionDocument::parse(&numbered.encode().unwrap()).unwrap();
        assert_eq!(parsed.context_limit(), ContextLimit::Custom(32_000));

        let mut cleared = document();
        cleared
            .append_custom(
                "context_limit_change",
                json!({"maxContextTokens": null}),
                TS1,
            )
            .unwrap();
        let parsed = SessionDocument::parse(&cleared.encode().unwrap()).unwrap();
        assert_eq!(parsed.context_limit(), ContextLimit::Auto);
    }

    #[test]
    fn user_defined_name_distinguishes_manual_legacy_and_auto_titles() {
        let mut auto = document();
        assert!(!auto.has_user_defined_name());
        auto.append_auto_session_info("自动标题", TS1).unwrap();
        assert_eq!(auto.name().as_deref(), Some("自动标题"));
        assert!(!auto.has_user_defined_name());
        let parsed = SessionDocument::parse(&auto.encode().unwrap()).unwrap();
        assert_eq!(parsed.name().as_deref(), Some("自动标题"));
        assert!(!parsed.has_user_defined_name());

        let mut manual = document();
        manual.append_auto_session_info("自动标题", TS1).unwrap();
        manual.append_session_info("手动标题", TS2).unwrap();
        assert_eq!(manual.name().as_deref(), Some("手动标题"));
        assert!(manual.has_user_defined_name());
        let encoded = manual.encode().unwrap();
        let records = lines(&encoded);
        let latest: Value = serde_json::from_str(records.last().unwrap()).unwrap();
        assert_eq!(latest["data"]["source"], json!("user"));
        let parsed = SessionDocument::parse(&encoded).unwrap();
        assert_eq!(parsed.name().as_deref(), Some("手动标题"));
        assert!(parsed.has_user_defined_name());

        let mut legacy = document();
        legacy
            .append_custom("session_info", json!({"name": "旧标题"}), TS1)
            .unwrap();
        assert_eq!(legacy.name().as_deref(), Some("旧标题"));
        assert!(legacy.has_user_defined_name());

        let mut auto_only_then_parse = document();
        auto_only_then_parse
            .append_auto_session_info("自动标题", TS1)
            .unwrap();
        let parsed = SessionDocument::parse(&auto_only_then_parse.encode().unwrap()).unwrap();
        assert!(!parsed.has_user_defined_name());
    }

    #[test]
    fn length_continuation_custom_message_classifies_and_round_trips() {
        let mut document = document();
        document
            .append_custom_message(
                "openflowLengthContinuation",
                "continue task".to_owned(),
                false,
                None,
                TS1,
            )
            .unwrap();
        let entries = document.branch();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].entry_type, "custom_message");
        assert_eq!(entries[0].text_content(), "continue task");
        let reopened = SessionDocument::parse(&document.encode().unwrap()).unwrap();
        let reopened_entries = reopened.branch();
        assert_eq!(reopened_entries.len(), 1);
        assert_eq!(reopened_entries[0].entry_type, "custom_message");
        assert_eq!(reopened_entries[0].text_content(), "continue task");
    }

    #[test]
    fn plugin_session_view_lists_participants_replace_all_and_unique_drops() {
        let mut document = document();
        document
            .append_plugin_contributions(
                &[PluginContributionRecord {
                    plugin_id: "example.assistant".to_owned(),
                    plugin_name: "Prompt Kit".to_owned(),
                    plugin_version: "1.4.0".to_owned(),
                    package_digest: "digest".to_owned(),
                    kind: "replace_all".to_owned(),
                    name: "main".to_owned(),
                    sha256: "a".repeat(64),
                }],
                TS1,
            )
            .unwrap();
        document
            .append_plugin_prompt_dropped(
                &PluginPromptDropRecord {
                    plugin_id: "example.style-guard".to_owned(),
                    plugin_name: "Style Guard".to_owned(),
                    reason: "budget".to_owned(),
                },
                TS2,
            )
            .unwrap();
        document
            .append_plugin_prompt_dropped(
                &PluginPromptDropRecord {
                    plugin_id: "example.style-guard".to_owned(),
                    plugin_name: "Style Guard".to_owned(),
                    reason: "budget".to_owned(),
                },
                TS3,
            )
            .unwrap();
        document
            .append_plugin_context(
                "example.notes",
                "Scene Notes",
                "1.0.0",
                "Keep the rain motif.",
                TS4,
            )
            .unwrap();
        let view = document.plugin_session_view();
        assert_eq!(
            view.participants
                .iter()
                .map(|participant| participant.plugin_name.as_str())
                .collect::<Vec<_>>(),
            vec!["Prompt Kit", "Scene Notes", "Style Guard"]
        );
        assert_eq!(
            view.replace_all
                .as_ref()
                .map(|participant| participant.plugin_name.as_str()),
            Some("Prompt Kit")
        );
        assert_eq!(view.dropped.len(), 1);
        assert_eq!(view.dropped[0].plugin_name, "Style Guard");
        assert_eq!(view.dropped[0].reason, "budget");
    }

    #[test]
    fn plugin_session_view_loads_old_contributions_without_plugin_name() {
        let mut document = document();
        document
            .append_custom(
                PLUGIN_CONTRIBUTIONS_ENTRY,
                json!([{
                    "plugin_id": "example.old",
                    "plugin_version": "1.0.0",
                    "package_digest": "digest",
                    "kind": "prefix",
                    "name": "style",
                    "sha256": "a".repeat(64)
                }]),
                TS1,
            )
            .unwrap();
        let view = document.plugin_session_view();
        assert_eq!(view.participants.len(), 1);
        assert_eq!(view.participants[0].plugin_id, "example.old");
        assert_eq!(view.participants[0].plugin_name, "example.old");
        assert!(view.replace_all.is_none());
    }

    #[test]
    fn plugin_audit_ref_appends_round_trips_and_rewind_drops_only_branch_ref() {
        let mut document = document();
        let first = document
            .append_message("user", Value::String("hello".to_owned()), TS1)
            .unwrap();
        let audit_entry = document.append_plugin_audit_ref("request-1", "audit-1", TS2);
        assert!(!audit_entry.is_empty());
        let entry = document.entry(&audit_entry).expect("audit ref entry");
        assert_eq!(entry.custom_type(), Some(PLUGIN_AUDIT_REF_ENTRY));
        assert_eq!(
            entry.data(),
            Some(&json!({"requestId": "request-1", "auditId": "audit-1"}))
        );
        document.append_plugin_audit_ref("request-1", "audit-2", TS2);
        document.append_plugin_audit_ref("request-2", "audit-3", TS3);
        assert_eq!(
            document.retained_plugin_audit_request_ids(),
            HashSet::from(["request-1".to_owned(), "request-2".to_owned()])
        );
        let reopened = SessionDocument::parse(&document.encode().unwrap()).unwrap();
        assert_eq!(
            reopened.retained_plugin_audit_request_ids(),
            HashSet::from(["request-1".to_owned(), "request-2".to_owned()])
        );

        document.set_leaf(Some(first)).unwrap();
        assert!(document.retained_plugin_audit_request_ids().is_empty());
        assert!(
            document
                .branch()
                .iter()
                .all(|entry| entry.custom_type() != Some(PLUGIN_AUDIT_REF_ENTRY))
        );
        let reopened = SessionDocument::parse(&document.encode().unwrap()).unwrap();
        assert!(reopened.retained_plugin_audit_request_ids().is_empty());
    }

    #[test]
    fn fork_document_preserves_plugin_audit_refs_and_assistant_metadata() {
        let mut document = document();
        document
            .append_message("user", Value::String("hello".to_owned()), TS1)
            .unwrap();
        document.append_plugin_audit_ref("request-1", "audit-1", TS2);
        let estimate = json!({
            "baseEstimated": 10,
            "effectiveEstimated": 12,
            "providerPromptTokens": 8,
            "providerDeltaTokens": 2,
            "sent": true,
        });
        let replay = json!({"plugin_id": "example.assistant", "attempt": 2});
        let assistant = document
            .append_message_map(
                json!({
                    "role": "assistant",
                    "content": [{"type": "text", "text": "hi"}],
                    "stopReason": "plugin_replayed",
                    "openflowPluginViewEstimate": estimate,
                    "openflowPluginReplay": replay,
                })
                .as_object()
                .unwrap()
                .clone(),
                TS3,
            )
            .unwrap();
        document
            .append_message("user", Value::String("next".to_owned()), TS4)
            .unwrap();
        let fork = document
            .fork_document(&assistant, ForkPoint::Through, "fork-id".to_owned(), TS4.to_owned())
            .unwrap();
        assert_eq!(
            fork.retained_plugin_audit_request_ids(),
            HashSet::from(["request-1".to_owned()])
        );
        let branch = fork.branch();
        assert!(branch.iter().any(|entry| {
            entry.custom_type() == Some(PLUGIN_AUDIT_REF_ENTRY)
                && entry.data()
                    == Some(&json!({"requestId": "request-1", "auditId": "audit-1"}))
        }));
        let forked_assistant = branch
            .iter()
            .find(|entry| entry.role() == Some("assistant"))
            .expect("forked assistant");
        let item = forked_assistant.raw.get("item").expect("assistant item");
        assert_eq!(item.get("stopReason"), Some(&json!("plugin_replayed")));
        assert_eq!(item.get("openflowPluginViewEstimate"), Some(&estimate));
        assert_eq!(item.get("openflowPluginReplay"), Some(&replay));
    }
}
