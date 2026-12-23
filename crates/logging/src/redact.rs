use std::collections::HashSet;
use std::fmt;

use crate::contracts::{LogError, LogEvents};

const REDACTED: &str = "[redacted]";
pub(crate) const MAX_TEXT_BYTES: usize = 1024;
pub(crate) const MODULES: &[&str] = &[
    "agent",
    "app",
    "canvas",
    "connectors",
    "document",
    "integration",
    "local_models",
    "logging",
    "media",
    "node_graph",
    "plugins",
    "previz",
    "project_model",
    "providers",
    "rich_text",
    "scene",
    "text",
    "theme",
    "types",
    "ui",
    "workspace",
];

pub struct Secret<T>(T);

impl<T> Secret<T> {
    pub fn new(value: T) -> Self {
        Self(value)
    }

    pub fn expose(&self) -> &T {
        &self.0
    }

    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T> fmt::Debug for Secret<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(REDACTED)
    }
}

impl<T> fmt::Display for Secret<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(REDACTED)
    }
}

pub(crate) fn safe_module(target: &str) -> Option<&'static str> {
    MODULES.iter().copied().find(|module| {
        target == *module
            || target
                .strip_prefix(*module)
                .is_some_and(|suffix| suffix.starts_with("::"))
    })
}

fn decimal_identifier(value: &str) -> bool {
    (1..=20).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_digit())
}

fn uuid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

fn safe_identifier(value: &str, prefix: &str) -> bool {
    decimal_identifier(value)
        || value.strip_prefix(prefix).is_some_and(decimal_identifier)
        || uuid(value)
}

fn error_code_segment(value: &str) -> bool {
    value
        .bytes()
        .next()
        .is_some_and(|byte| byte.is_ascii_lowercase())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

fn error_code(value: &str) -> bool {
    if value.len() > 96 {
        return false;
    }
    let mut segments = value.split('.');
    let Some(module) = segments.next() else {
        return false;
    };
    let Some(name) = segments.next() else {
        return false;
    };
    segments.next().is_none() && error_code_segment(module) && error_code_segment(name)
}

#[derive(Debug, Default)]
pub(crate) struct Vocabulary {
    events: HashSet<String>,
    numeric_fields: HashSet<String>,
}

impl Vocabulary {
    pub(crate) fn build(events: &[LogEvents]) -> Result<Self, LogError> {
        let mut vocabulary = Self::default();
        for entry in events {
            for event in entry.events() {
                if !valid_event_name(event) {
                    return Err(LogError::InvalidEvents);
                }
                vocabulary.events.insert((*event).to_owned());
            }
            for field in entry.numeric_fields() {
                if !valid_numeric_field(field) {
                    return Err(LogError::InvalidEvents);
                }
                vocabulary.numeric_fields.insert((*field).to_owned());
            }
        }
        Ok(vocabulary)
    }

    pub(crate) fn message<'a>(&self, value: &'a str, module: &str) -> Option<&'a str> {
        let normalized = module.replace('-', "_");
        let (module_name, _) = value.split_once('.')?;
        (module_name == normalized && self.events.contains(value)).then_some(value)
    }

    pub(crate) fn numeric_field(&self, name: &str) -> bool {
        matches!(
            name,
            "attempt"
                | "bytes"
                | "count"
                | "duration_ms"
                | "duration_us"
                | "elapsed_ms"
                | "elapsed_us"
                | "retry_count"
                | "size"
                | "size_bytes"
                | "status_code"
        ) || self.numeric_fields.contains(name)
    }
}

fn valid_event_name(value: &str) -> bool {
    if value.len() > 96 {
        return false;
    }
    let Some((module, event)) = value.split_once('.') else {
        return false;
    };
    !event.contains('.') && error_code_segment(module) && error_code_segment(event)
}

fn valid_numeric_field(value: &str) -> bool {
    if value.len() > 48 || !error_code_segment(value) {
        return false;
    }
    !matches!(
        value,
        "task_id"
            | "session_id"
            | "project_id"
            | "agent_run_id"
            | "state"
            | "status"
            | "error.code"
            | "error.id"
            | "error.causes"
            | "message"
            | "run_id"
    )
}

fn error_causes(value: &str) -> bool {
    if value.is_empty() {
        return true;
    }
    let mut count = 0;
    for code in value.split(',') {
        count += 1;
        if count > 8 || !error_code(code) {
            return false;
        }
    }
    true
}

pub(crate) fn identifier_field(name: &str) -> bool {
    matches!(name, "task_id" | "session_id" | "project_id")
}

fn safe_id_token(value: &str, max_len: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_len
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b':'))
        && !value.contains("..")
}

fn safe_enum_token(value: &str, max_len: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_len
        && value
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_lowercase())
        && value.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-' | b'.')
        })
        && !value.contains("..")
}

pub(crate) fn bool_field_name(name: &str) -> bool {
    matches!(
        name,
        "from_cache" | "truncated" | "cancelled" | "has_workspace_arg" | "retryable" | "exists"
    )
}

pub(crate) fn text_field_name(name: &str) -> bool {
    matches!(
        name,
        "task_id"
            | "session_id"
            | "project_id"
            | "agent_run_id"
            | "source_session_id"
            | "parent_run_id"
            | "child_run_id"
            | "temporary_id"
            | "memory_id"
            | "plugin_id"
            | "server_id"
            | "bundle_id"
            | "document_id"
            | "palette_id"
            | "approval"
            | "state"
            | "status"
            | "decision"
            | "scope"
            | "operation"
            | "stage"
            | "phase"
            | "action"
            | "backend"
            | "media_type"
            | "kind"
            | "fallback"
            | "encoding"
            | "target"
            | "binding"
            | "error.code"
            | "error.id"
            | "error.causes"
            | "error.message"
            | "provider_id"
            | "model_id"
            | "stream_type"
            | "reason"
    )
}

pub(crate) fn safe_text_field(name: &str, value: &str) -> bool {
    match name {
        "task_id" => safe_identifier(value, "task-"),
        "session_id" | "source_session_id" => safe_identifier(value, "session-"),
        "project_id" => safe_identifier(value, "project-"),
        "agent_run_id" | "parent_run_id" | "child_run_id" => uuid(value),
        "temporary_id" | "memory_id" | "plugin_id" | "server_id" | "bundle_id" | "document_id"
        | "palette_id" | "approval" => safe_id_token(value, 128),
        "error.code" => error_code(value),
        "error.id" => uuid(value),
        "error.causes" => error_causes(value),
        "error.message" => safe_error_message(value),
        "provider_id" => {
            !value.is_empty()
                && value.len() <= 64
                && value.bytes().all(|byte| byte.is_ascii_graphic())
        }
        "model_id" => {
            !value.is_empty()
                && value.len() <= 128
                && value.bytes().all(|byte| byte.is_ascii_graphic())
        }
        "stream_type" => !value.is_empty() && value.len() <= 64 && error_code_segment(value),
        "reason" => safe_enum_token(value, 64),
        "operation" | "stage" | "phase" | "action" | "backend" | "media_type" | "kind"
        | "scope" | "fallback" | "encoding" | "target" | "binding" => safe_enum_token(value, 64),
        "decision" => matches!(value, "approve" | "deny" | "cancel"),
        "state" | "status" => matches!(
            value,
            "starting"
                | "running"
                | "queued"
                | "waiting"
                | "completed"
                | "success"
                | "failed"
                | "error"
                | "cancelled"
                | "stopped"
                | "degraded"
                | "retrying"
                | "conflict"
        ),
        _ => false,
    }
}

fn contains_url_with_auth(value: &str) -> bool {
    let mut remaining = value;
    while let Some(index) = remaining.find("://") {
        let after_scheme = &remaining[index + 3..];
        let authority_end = after_scheme
            .find(|character: char| {
                matches!(
                    character,
                    '/' | '?' | '#' | ' ' | '\t' | '\r' | '\n' | '"' | '\''
                )
            })
            .unwrap_or(after_scheme.len());
        if after_scheme[..authority_end].contains('@') {
            return true;
        }
        remaining = after_scheme;
    }
    false
}

fn safe_error_message(value: &str) -> bool {
    if value.is_empty() || value.len() > MAX_TEXT_BYTES {
        return false;
    }
    if value
        .chars()
        .any(|character| character.is_control() && !matches!(character, '\n' | '\r' | '\t'))
    {
        return false;
    }
    if contains_url_with_auth(value) {
        return false;
    }
    if value.contains("AKIA") || value.contains("AIza") || value.contains("eyJ") {
        return false;
    }
    let lower = value.to_ascii_lowercase();
    const BLOCKED_SUBSTRINGS: &[&str] = &[
        "bearer ",
        "basic ",
        "authorization:",
        "x-api-key:",
        "api_key=",
        "api_key:",
        "apikey=",
        "apikey:",
        "access_token=",
        "access_token:",
        "auth_token=",
        "auth_token:",
        "refresh_token=",
        "refresh_token:",
        "client_secret=",
        "client_secret:",
        "password=",
        "password:",
        "passwd=",
        "secret=",
        "secret:",
        "token=",
        "key=",
        "sk-",
        "sk_live_",
        "sk_test_",
        "pk_live_",
        "rk_live_",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "ghr_",
        "github_pat_",
        "glpat-",
        "xoxb-",
        "xoxp-",
        "xoxa-",
        "xoxr-",
        "xoxs-",
        "-----begin ",
    ];
    !BLOCKED_SUBSTRINGS
        .iter()
        .any(|pattern| lower.contains(pattern))
}

pub(crate) fn sanitize_panic_message(value: &str) -> String {
    let mut end = value.len().min(MAX_TEXT_BYTES);
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    let truncated = match value.get(..end) {
        Some(slice) => slice,
        None => return REDACTED.to_owned(),
    };
    if safe_error_message(truncated) {
        truncated.to_owned()
    } else {
        REDACTED.to_owned()
    }
}

pub(crate) fn sanitize_panic_location(location: &str) -> Option<String> {
    let mut parts = location.rsplitn(3, ':');
    let column = parts.next()?;
    let line = parts.next()?;
    let file = parts.next()?;
    if !line.bytes().all(|byte| byte.is_ascii_digit())
        || !column.bytes().all(|byte| byte.is_ascii_digit())
        || line.is_empty()
        || column.is_empty()
    {
        return None;
    }
    let normalized = file.replace('\\', "/");
    let relative = normalized
        .rsplit_once("/crates/")
        .map(|(_, tail)| format!("crates/{tail}"))
        .or_else(|| {
            normalized
                .strip_prefix("crates/")
                .map(|tail| format!("crates/{tail}"))
        })
        .or_else(|| {
            normalized
                .rsplit('/')
                .next()
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
        })?;
    let candidate = format!("{relative}:{line}:{column}");
    if safe_error_message(&candidate) {
        Some(candidate)
    } else {
        None
    }
}

pub(crate) fn safe_span_name(value: &str) -> &str {
    match value {
        "task" | "session" | "run" | "query" | "request" | "export" | "project" | "turn"
        | "generate" | "plugin" | "connector" | "transaction" | "media" | "scene" | "perf" => value,
        _ => "span",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::{LogEvents, safe_version};

    #[test]
    fn secret_formatting_does_not_require_formatting_the_inner_value() {
        struct NoFormatting;

        let secret = Secret::new(NoFormatting);
        assert_eq!(format!("{secret:?} {secret}"), "[redacted] [redacted]");
        let _: &NoFormatting = secret.expose();
        let NoFormatting = secret.into_inner();
    }

    #[test]
    fn text_and_identifier_allowlists_reject_sensitive_shapes() {
        assert!(safe_text_field("task_id", "task-1"));
        assert!(safe_text_field(
            "session_id",
            "423a8e7c-fe86-4fa2-afe6-350d64aff801"
        ));
        assert!(safe_text_field("state", "running"));
        for marker in [
            "SYNTHETIC_MARKER",
            "/home/test/project",
            "https://example.test/?key=synthetic",
            "sk-synthetic",
            "ghp_synthetic",
            "task-secret",
            "Bearer synthetic",
            "a".repeat(65).as_str(),
        ] {
            assert!(!safe_text_field("task_id", marker), "{marker}");
        }
        assert!(safe_text_field("error.code", "workspace.path_outside_root"));
        assert!(safe_text_field(
            "error.code",
            "local_models.model_unavailable"
        ));
        assert!(safe_text_field(
            "error.id",
            "423a8e7c-fe86-4fa2-afe6-350d64aff801"
        ));
        assert!(safe_text_field(
            "error.causes",
            "agent.provider_error,providers.timeout"
        ));
        assert!(safe_text_field("error.causes", ""));
        for marker in [
            "PRIVATE_MARKER",
            "/private/path",
            "https://example.test/?key=synthetic",
            "a.b.c",
            "Agent.provider_error",
            "agent.provider error",
            "agent.",
            ".agent",
            "agent.provider_error,",
        ] {
            assert!(!safe_text_field("error.code", marker), "{marker}");
        }
        assert!(!safe_text_field("error.id", "PRIVATE_MARKER"));
        assert!(!safe_text_field(
            "error.causes",
            "agent.a,agent.b,agent.c,agent.d,agent.e,agent.f,agent.g,agent.h,agent.i"
        ));
        assert!(!safe_text_field("body", "running"));
        assert!(safe_text_field(
            "agent_run_id",
            "423a8e7c-fe86-4fa2-afe6-350d64aff801"
        ));
        for marker in ["run-1", "/private/path", "task-1"] {
            assert!(!safe_text_field("agent_run_id", marker), "{marker}");
        }
        assert!(text_field_name("agent_run_id"));
        assert!(text_field_name("error.code"));
        assert!(text_field_name("reason"));
        assert!(safe_text_field("reason", "invalid_color"));
        assert!(!safe_text_field("reason", "Invalid Color"));
        assert!(!safe_text_field("reason", "/private/path"));
        assert!(!text_field_name("error.source"));
    }

    #[test]
    fn vocabulary_rejects_invalid_names() {
        let invalid = [
            LogEvents::new(&["Bad.name"]),
            LogEvents::new(&["agent."]),
            LogEvents::new(&["a.b.c"]),
            LogEvents::new(&[concat!(
                "agent.",
                "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            )]),
            LogEvents::new(&["agent.task"]).with_numeric_fields(&["task_id"]),
        ];
        for events in invalid {
            assert!(matches!(
                Vocabulary::build(&[events]),
                Err(LogError::InvalidEvents)
            ));
        }
    }

    #[test]
    fn vocabulary_keeps_registered_values() {
        let vocabulary = Vocabulary::build(&[
            LogEvents::new(&["agent.task_started"]).with_numeric_fields(&["models"])
        ])
        .unwrap();
        assert_eq!(
            vocabulary.message("agent.task_started", "agent"),
            Some("agent.task_started")
        );
        assert_eq!(vocabulary.message("agent.task_started", "connectors"), None);
        assert!(vocabulary.numeric_field("models"));
        assert!(vocabulary.numeric_field("count"));
        assert!(!vocabulary.numeric_field("phase_count"));
    }

    #[test]
    fn metadata_uses_fixed_names_and_the_numeric_version_core() {
        assert_eq!(safe_version("1.2.3+SYNTHETIC_MARKER"), "1.2.3");
        assert_eq!(safe_version("PRIVATE_MARKER"), "unknown");
        assert_eq!(safe_module("agent::handler"), Some("agent"));
        assert_eq!(safe_module("/private/path"), None);
        assert_eq!(safe_span_name("PRIVATE_MARKER"), "span");
    }

    #[test]
    fn extended_diagnostic_fields_validate_strictly() {
        assert!(text_field_name("plugin_id"));
        assert!(text_field_name("server_id"));
        assert!(text_field_name("source_session_id"));
        assert!(text_field_name("operation"));
        assert!(text_field_name("target"));
        assert!(text_field_name("binding"));
        assert!(bool_field_name("retryable"));
        assert!(bool_field_name("from_cache"));
        assert!(bool_field_name("exists"));
        assert!(!bool_field_name("is_secret"));

        assert!(safe_text_field("plugin_id", "com.example.plugin-1"));
        assert!(!safe_text_field("plugin_id", "../etc/passwd"));
        assert!(!safe_text_field("plugin_id", "secret with spaces"));
        assert!(safe_text_field("source_session_id", "session-42"));
        assert!(!safe_text_field("source_session_id", "not-a-session"));
        assert!(safe_text_field("operation", "logs.export"));
        assert!(!safe_text_field("operation", "UpperCase"));
        assert!(!safe_text_field("operation", "has spaces"));
        assert!(safe_text_field("decision", "approve"));
        assert!(!safe_text_field("decision", "arbitrary"));
        assert!(safe_text_field("state", "conflict"));

        assert_eq!(safe_span_name("project"), "project");
        assert_eq!(safe_span_name("generate"), "generate");
        assert_eq!(safe_span_name("perf"), "perf");
        assert_eq!(safe_span_name("secret_span"), "span");
    }

    #[test]
    fn panic_message_and_location_sanitization_redacts_secrets_and_paths() {
        assert_eq!(
            sanitize_panic_message("index out of bounds"),
            "index out of bounds"
        );
        assert_eq!(
            sanitize_panic_message("failed with sk-live-secret"),
            "[redacted]"
        );
        assert_eq!(
            sanitize_panic_message("https://user:pass@example.com/api"),
            "[redacted]"
        );
        assert_eq!(sanitize_panic_message("bad\0control"), "[redacted]");
        let oversized = "a".repeat(MAX_TEXT_BYTES + 128);
        assert_eq!(sanitize_panic_message(&oversized).len(), MAX_TEXT_BYTES);

        assert_eq!(
            sanitize_panic_location(
                "/Users/alice/dev/openflow-app/crates/logging/src/writer.rs:42:7"
            ),
            Some("crates/logging/src/writer.rs:42:7".to_owned())
        );
        assert_eq!(
            sanitize_panic_location(
                "C:\\Users\\alice\\openflow\\crates\\text\\src\\markdown.rs:10:2"
            ),
            Some("crates/text/src/markdown.rs:10:2".to_owned())
        );
        assert_eq!(
            sanitize_panic_location("/Users/alice/private/main.rs:9:1"),
            Some("main.rs:9:1".to_owned())
        );
        assert_eq!(sanitize_panic_location("invalid"), None);
    }
}
