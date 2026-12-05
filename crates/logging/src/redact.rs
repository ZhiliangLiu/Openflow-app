use std::fmt;

const REDACTED: &str = "[redacted]";
const MODULES: &[&str] = &[
    "agent",
    "app",
    "canvas",
    "connectors",
    "local_models",
    "logging",
    "media",
    "node_graph",
    "plugins",
    "providers",
    "rich_text",
    "scene",
    "text",
    "trumanmap",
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

pub(crate) fn text_field_name(name: &str) -> bool {
    matches!(
        name,
        "task_id"
            | "session_id"
            | "project_id"
            | "state"
            | "status"
            | "error.code"
            | "error.id"
            | "error.causes"
    )
}

pub(crate) fn safe_text_field(name: &str, value: &str) -> bool {
    match name {
        "task_id" => safe_identifier(value, "task-"),
        "session_id" => safe_identifier(value, "session-"),
        "project_id" => safe_identifier(value, "project-"),
        "error.code" => error_code(value),
        "error.id" => uuid(value),
        "error.causes" => error_causes(value),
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
        ),
        _ => false,
    }
}

pub(crate) fn safe_number_field(name: &str) -> bool {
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
    )
}

pub(crate) fn safe_message(value: &str) -> Option<&str> {
    match value {
        "app started" | "app stopped" | "project opened" | "project saved" | "task started"
        | "task finished" | "task cancelled" | "request finished" | "export finished" => {
            Some(value)
        }
        _ => None,
    }
}

pub(crate) fn safe_span_name(value: &str) -> &str {
    match value {
        "task" | "session" | "run" | "query" | "request" | "export" => value,
        _ => "span",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::safe_version;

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
        assert!(!safe_number_field("api_key"));
        assert_eq!(safe_message("private prompt"), None);
        assert!(text_field_name("error.code"));
        assert!(!text_field_name("error.source"));
    }

    #[test]
    fn metadata_uses_fixed_names_and_the_numeric_version_core() {
        assert_eq!(safe_version("1.2.3+SYNTHETIC_MARKER"), "1.2.3");
        assert_eq!(safe_version("PRIVATE_MARKER"), "unknown");
        assert_eq!(safe_module("agent::handler"), Some("agent"));
        assert_eq!(safe_module("/private/path"), None);
        assert_eq!(safe_span_name("PRIVATE_MARKER"), "span");
    }
}
