use std::fmt::{self, Write};
use std::sync::Arc;
use std::time::SystemTime;

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Subscriber};
use tracing_log::NormalizeEvent;
use tracing_subscriber::Layer;
use tracing_subscriber::layer::Context;
use tracing_subscriber::registry::LookupSpan;

use crate::contracts::{LogRecord, SpanInfo};
use crate::live::LiveBuffer;
use crate::redact::{
    Vocabulary, bool_field_name, identifier_field, safe_module, safe_span_name, safe_text_field,
    text_field_name,
};
use crate::writer::Shared;

const MAX_FIELDS: usize = 12;
const MAX_SPANS: usize = 8;
const MAX_TEXT_BYTES: usize = 1024;

struct BoundedText {
    value: String,
}

impl Write for BoundedText {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        if self.value.len() + text.len() > MAX_TEXT_BYTES {
            return Err(fmt::Error);
        }
        self.value.push_str(text);
        Ok(())
    }
}

fn formatted_text(value: &dyn fmt::Debug) -> Option<String> {
    let mut text = BoundedText {
        value: String::new(),
    };
    write!(text, "{value:?}").ok()?;
    Some(text.value)
}

/// `file:line` of a first-party event, used when its message is not a
/// registered event name. Absolute paths and generated sources are rejected.
fn event_origin(metadata: &tracing::Metadata<'_>) -> Option<String> {
    let file = metadata.file()?;
    let line = metadata.line()?;
    let safe_file = !file.is_empty()
        && file.len() <= 160
        && !file.starts_with('/')
        && !file.contains("..")
        && file
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | '\\'));
    safe_file.then(|| format!("{file}:{line}"))
}

#[derive(Default)]
struct Fields(Vec<(String, String)>);

impl Fields {
    fn set(&mut self, name: &str, value: impl FnOnce() -> String) {
        if let Some((_, old_value)) = self.0.iter_mut().find(|(key, _)| key == name) {
            *old_value = value();
        } else if self.0.len() < MAX_FIELDS {
            self.0.push((name.to_owned(), value()));
        } else if identifier_field(name)
            && let Some(field) = self
                .0
                .iter_mut()
                .rev()
                .find(|(key, _)| !identifier_field(key))
        {
            *field = (name.to_owned(), value());
        }
    }

    fn get(&self, name: &str) -> Option<&str> {
        field_value(&self.0, name)
    }
}

struct FieldVisitor<'a> {
    vocabulary: &'a Vocabulary,
    module: Option<&'a str>,
    message: Option<String>,
    fields: Fields,
}

impl<'a> FieldVisitor<'a> {
    fn new(vocabulary: &'a Vocabulary, module: Option<&'a str>) -> Self {
        Self {
            vocabulary,
            module,
            message: None,
            fields: Fields::default(),
        }
    }

    fn number(&mut self, field: &Field, value: impl fmt::Display) {
        if self.vocabulary.numeric_field(field.name()) {
            self.fields.set(field.name(), || value.to_string());
        }
    }

    fn integer(&mut self, field: &Field, value: u128) {
        let name = field.name();
        if identifier_field(name) {
            if let Ok(identifier) = u64::try_from(value) {
                self.fields.set(name, || identifier.to_string());
            }
        } else {
            self.number(field, value);
        }
    }
}

impl Visit for FieldVisitor<'_> {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        let name = field.name();
        if name == "message" {
            let Some(module) = self.module else {
                return;
            };
            let Some(text) = formatted_text(value) else {
                return;
            };
            let trimmed = text
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
                .unwrap_or(&text);
            self.message = self.vocabulary.message(trimmed, module).map(str::to_owned);
            return;
        }
        if !text_field_name(name) {
            return;
        }
        let Some(text) = formatted_text(value) else {
            return;
        };
        if safe_text_field(name, &text) {
            self.fields.set(name, || text);
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        let name = field.name();
        if name == "message" {
            self.message = self
                .module
                .and_then(|module| self.vocabulary.message(value, module))
                .map(str::to_owned);
        } else if safe_text_field(name, value) {
            self.fields.set(name, || value.to_owned());
        }
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        if let Ok(value) = u128::try_from(value) {
            self.integer(field, value);
        }
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.integer(field, u128::from(value));
    }

    fn record_i128(&mut self, field: &Field, value: i128) {
        if let Ok(value) = u128::try_from(value) {
            self.integer(field, value);
        }
    }

    fn record_u128(&mut self, field: &Field, value: u128) {
        self.integer(field, value);
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        let name = field.name();
        if bool_field_name(name) {
            self.fields
                .set(name, || if value { "true" } else { "false" }.to_owned());
        }
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        if (0.0..=u64::MAX as f64).contains(&value) {
            self.number(field, format_args!("{value:.3}"));
        }
    }
}

fn field_value<'a>(fields: &'a [(String, String)], name: &str) -> Option<&'a str> {
    fields
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

#[derive(Default)]
struct SpanIdentifiers {
    task_id: Option<String>,
    session_id: Option<String>,
    project_id: Option<String>,
}

impl SpanIdentifiers {
    fn record(&mut self, fields: &[(String, String)]) {
        if self.task_id.is_none() {
            self.task_id = field_value(fields, "task_id").map(str::to_owned);
        }
        if self.session_id.is_none() {
            self.session_id = field_value(fields, "session_id").map(str::to_owned);
        }
        if self.project_id.is_none() {
            self.project_id = field_value(fields, "project_id").map(str::to_owned);
        }
    }

    fn get(&self, name: &str) -> Option<&str> {
        match name {
            "task_id" => self.task_id.as_deref(),
            "session_id" => self.session_id.as_deref(),
            "project_id" => self.project_id.as_deref(),
            _ => None,
        }
    }
}

fn identifier(fields: &Fields, spans: &SpanIdentifiers, name: &str) -> Option<String> {
    fields
        .get(name)
        .or_else(|| spans.get(name))
        .map(str::to_owned)
}

fn source_module(target: &str, module_path: Option<&str>) -> Option<&'static str> {
    safe_module(module_path?)?;
    safe_module(target)
}

pub(crate) struct StoreLayer {
    live: Arc<LiveBuffer>,
    writer: Arc<Shared>,
    run_id: Arc<str>,
    vocabulary: Arc<Vocabulary>,
}

impl StoreLayer {
    pub(crate) fn new(
        live: Arc<LiveBuffer>,
        writer: Arc<Shared>,
        run_id: Arc<str>,
        vocabulary: Arc<Vocabulary>,
    ) -> Self {
        Self {
            live,
            writer,
            run_id,
            vocabulary,
        }
    }
}

impl<S> Layer<S> for StoreLayer
where
    S: Subscriber + for<'lookup> LookupSpan<'lookup>,
{
    fn on_new_span(&self, attributes: &Attributes<'_>, id: &Id, context: Context<'_, S>) {
        if let Some(span) = context.span(id)
            && let Some(module) =
                source_module(span.metadata().target(), span.metadata().module_path())
        {
            let mut visitor = FieldVisitor::new(&self.vocabulary, Some(module));
            attributes.record(&mut visitor);
            span.extensions_mut().insert(visitor.fields);
        }
    }

    fn on_record(&self, id: &Id, values: &Record<'_>, context: Context<'_, S>) {
        if let Some(span) = context.span(id)
            && let Some(module) =
                source_module(span.metadata().target(), span.metadata().module_path())
        {
            let mut visitor = FieldVisitor::new(&self.vocabulary, Some(module));
            values.record(&mut visitor);
            if let Some(fields) = span.extensions_mut().get_mut::<Fields>() {
                for (name, value) in visitor.fields.0 {
                    fields.set(&name, || value);
                }
            }
        }
    }

    fn on_event(&self, event: &Event<'_>, context: Context<'_, S>) {
        let metadata = event.metadata();
        let module = if event.is_log() {
            None
        } else {
            source_module(metadata.target(), metadata.module_path())
        };

        let mut visitor = FieldVisitor::new(&self.vocabulary, module);
        if module.is_some() {
            event.record(&mut visitor);
        }

        let mut spans = Vec::new();
        let mut identifiers = SpanIdentifiers::default();
        if let Some(scope) = context.event_scope(event) {
            for span in scope {
                if let Some(fields) = span.extensions().get::<Fields>() {
                    identifiers.record(&fields.0);
                    if spans.len() < MAX_SPANS {
                        spans.push(SpanInfo {
                            name: safe_span_name(span.name()).to_owned(),
                            fields: fields.0.clone(),
                        });
                    }
                }
            }
            spans.reverse();
        }
        let record = Arc::new(LogRecord {
            id: None,
            time: SystemTime::now(),
            level: *metadata.level(),
            target: module.unwrap_or("third_party").to_owned(),
            message: visitor.message.unwrap_or_else(|| match module {
                // The message literal is not part of the log vocabulary, so a
                // first-party event without a registered name reports its call
                // site instead of dropping the only locator it has.
                Some(_) => event_origin(metadata).unwrap_or_else(|| "log event".to_owned()),
                None => "third-party log event".to_owned(),
            }),
            task_id: identifier(&visitor.fields, &identifiers, "task_id"),
            session_id: identifier(&visitor.fields, &identifiers, "session_id"),
            project_id: identifier(&visitor.fields, &identifiers, "project_id"),
            fields: visitor.fields.0,
            spans,
            run_id: self.run_id.to_string(),
        });
        self.live.publish(record.clone());
        self.writer.enqueue(record);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use tracing::field;
    use tracing_subscriber::{Registry, prelude::*};

    use super::*;
    use crate::contracts::LogEvents;

    fn vocabulary() -> Arc<Vocabulary> {
        Arc::new(
            Vocabulary::build(&[
                LogEvents::new(&["agent.task_started", "agent.task_finished"])
                    .with_numeric_fields(&["models"]),
            ])
            .expect("vocabulary"),
        )
    }

    struct RawValue<'a>(&'a AtomicBool);

    impl fmt::Debug for RawValue<'_> {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            self.0.store(true, Ordering::Relaxed);
            formatter.write_str("SYNTHETIC_RAW_MARKER")
        }
    }

    #[test]
    fn event_and_span_fields_are_sanitized_before_publishing() {
        let live = Arc::new(LiveBuffer::new(4));
        let stream = live.subscribe();
        let writer = Arc::new(Shared::new(7, 8, 8));
        let subscriber =
            Registry::default().with(StoreLayer::new(live, writer, "run-1".into(), vocabulary()));
        let formatted = AtomicBool::new(false);
        let message_formatted = AtomicBool::new(false);

        tracing::subscriber::with_default(subscriber, || {
            let span = tracing::info_span!(
                target: "agent::work",
                "task",
                task_id = field::Empty,
                raw = ?RawValue(&formatted),
                api_key = "SYNTHETIC_API_KEY"
            );
            span.record("task_id", "task-1");
            let _entered = span.enter();
            tracing::info!(
                target: "agent::work",
                message = "agent.task_started",
                state = "running",
                count = 4_u64,
                project_id = "/private/SYNTHETIC_PATH",
                prompt = "SYNTHETIC_PROMPT",
                raw = ?RawValue(&formatted),
                session_id = "session-1"
            );
            tracing::error!(
                target: "agent",
                message = "agent.task_finished",
                "error.code" = "agent.tool_failed",
                "error.id" = "423a8e7c-fe86-4fa2-afe6-350d64aff801",
                "error.causes" = "providers.timeout",
                project_id = %"project-7",
                "error.source" = "SYNTHETIC_SOURCE"
            );
            tracing::info!(target: "agent", "{:?}", RawValue(&message_formatted));
        });

        let entry = stream.try_next().expect("captured event");
        assert_eq!(entry.target, "agent");
        assert_eq!(entry.message, "agent.task_started");
        assert_eq!(entry.task_id.as_deref(), Some("task-1"));
        assert_eq!(entry.session_id.as_deref(), Some("session-1"));
        assert_eq!(entry.project_id, None);
        assert_eq!(
            entry.spans.first().map(|span| span.name.as_str()),
            Some("task")
        );
        assert_eq!(
            entry.fields,
            [
                ("state".into(), "running".into()),
                ("count".into(), "4".into()),
                ("session_id".into(), "session-1".into())
            ]
        );
        assert!(!format!("{entry:?}").contains("SYNTHETIC"));
        let failure = stream.try_next().expect("captured failure");
        assert_eq!(failure.message, "agent.task_finished");
        assert_eq!(failure.project_id.as_deref(), Some("project-7"));
        assert_eq!(
            failure.fields,
            [
                ("error.code".into(), "agent.tool_failed".into()),
                (
                    "error.id".into(),
                    "423a8e7c-fe86-4fa2-afe6-350d64aff801".into()
                ),
                ("error.causes".into(), "providers.timeout".into()),
                ("project_id".into(), "project-7".into())
            ]
        );
        assert!(!format!("{failure:?}").contains("SYNTHETIC"));
        let opaque = stream.try_next().expect("captured opaque message");
        assert!(opaque.message.contains(".rs:"));
        assert!(opaque.message.ends_with(|c: char| c.is_ascii_digit()));
        assert!(!formatted.load(Ordering::Relaxed));
    }

    #[test]
    fn unknown_target_and_fields_reduce_to_fixed_metadata() {
        let live = Arc::new(LiveBuffer::new(4));
        let stream = live.subscribe();
        let writer = Arc::new(Shared::new(7, 8, 8));
        let subscriber =
            Registry::default().with(StoreLayer::new(live, writer, "run-1".into(), vocabulary()));

        tracing::subscriber::with_default(subscriber, || {
            tracing::warn!(
                target: "/private/SYNTHETIC_TARGET",
                message = "SYNTHETIC_MESSAGE",
                task_id = "task-1",
                status_code = 400_u64
            );
        });

        let entry = stream.try_next().expect("captured third-party event");
        assert_eq!(entry.target, "third_party");
        assert_eq!(entry.message, "third-party log event");
        assert!(entry.fields.is_empty());
        assert_eq!(entry.task_id, None);
        assert_eq!(entry.level, tracing::Level::WARN);
        assert_eq!(source_module("agent", Some("external::library")), None);
        assert_eq!(source_module("agent", None), None);
    }

    #[test]
    fn capture_bounds_span_depth_and_field_count() {
        fn nested(remaining: usize) {
            if remaining == 0 {
                tracing::info!(
                    target: "agent",
                    attempt = 1,
                    bytes = 1,
                    count = 1,
                    duration_ms = 1,
                    duration_us = 1,
                    elapsed_ms = 1,
                    elapsed_us = 1,
                    retry_count = 1,
                    size = 1,
                    size_bytes = 1,
                    status_code = 200,
                    session_id = 2_u64,
                    project_id = 3_u128
                );
            } else {
                let span = tracing::info_span!(
                    target: "agent",
                    "task",
                    count = remaining,
                    task_id = field::Empty
                );
                if remaining == MAX_SPANS + 2 {
                    span.record("task_id", "task-1");
                }
                let _entered = span.enter();
                nested(remaining - 1);
            }
        }

        let live = Arc::new(LiveBuffer::new(4));
        let stream = live.subscribe();
        let writer = Arc::new(Shared::new(7, 8, 8));
        let subscriber =
            Registry::default().with(StoreLayer::new(live, writer, "run-1".into(), vocabulary()));
        tracing::subscriber::with_default(subscriber, || nested(MAX_SPANS + 2));

        let entry = stream.try_next().expect("captured event");
        assert_eq!(entry.fields.len(), MAX_FIELDS);
        assert_eq!(entry.spans.len(), MAX_SPANS);
        assert_eq!(entry.task_id.as_deref(), Some("task-1"));
        assert_eq!(entry.session_id.as_deref(), Some("2"));
        assert_eq!(entry.project_id.as_deref(), Some("3"));
        assert_eq!(
            entry
                .spans
                .last()
                .and_then(|span| field_value(&span.fields, "count")),
            Some("1")
        );
    }

    #[test]
    fn registered_event_and_numeric_field_are_kept() {
        let live = Arc::new(LiveBuffer::new(4));
        let stream = live.subscribe();
        let writer = Arc::new(Shared::new(7, 8, 8));
        let subscriber =
            Registry::default().with(StoreLayer::new(live, writer, "run-1".into(), vocabulary()));

        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(
                target: "agent::work",
                message = "agent.task_started",
                models = 3_u64
            );
        });

        let entry = stream.try_next().expect("captured event");
        assert_eq!(entry.message, "agent.task_started");
        assert_eq!(entry.fields, [("models".into(), "3".into())]);
    }

    #[test]
    fn event_from_other_crate_is_replaced() {
        let live = Arc::new(LiveBuffer::new(4));
        let stream = live.subscribe();
        let writer = Arc::new(Shared::new(7, 8, 8));
        let subscriber =
            Registry::default().with(StoreLayer::new(live, writer, "run-1".into(), vocabulary()));

        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(target: "connectors", message = "agent.task_started");
        });

        let entry = stream.try_next().expect("captured event");
        assert!(entry.message.contains(".rs:"));
        assert!(entry.fields.is_empty());
    }

    #[test]
    fn unregistered_message_and_field_are_dropped() {
        let live = Arc::new(LiveBuffer::new(4));
        let stream = live.subscribe();
        let writer = Arc::new(Shared::new(7, 8, 8));
        let subscriber =
            Registry::default().with(StoreLayer::new(live, writer, "run-1".into(), vocabulary()));

        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(
                target: "agent",
                message = "task started",
                phase_count = 2_u64
            );
        });

        let entry = stream.try_next().expect("captured event");
        assert!(entry.message.contains(".rs:"));
        assert!(entry.fields.is_empty());
    }

    #[test]
    fn first_party_event_reports_its_call_site() {
        let live = Arc::new(LiveBuffer::new(4));
        let stream = live.subscribe();
        let writer = Arc::new(Shared::new(7, 8, 8));
        let subscriber =
            Registry::default().with(StoreLayer::new(live, writer, "run-1".into(), vocabulary()));

        tracing::subscriber::with_default(subscriber, || {
            tracing::warn!(target: "ui", "settings unavailable");
        });

        let entry = stream.try_next().expect("captured event");
        assert!(entry.message.contains("layer.rs:"));
        assert!(entry.message.ends_with(|c: char| c.is_ascii_digit()));
        assert!(entry.fields.is_empty());
    }

    #[test]
    fn agent_run_id_accepts_only_uuid() {
        let live = Arc::new(LiveBuffer::new(4));
        let stream = live.subscribe();
        let writer = Arc::new(Shared::new(7, 8, 8));
        let subscriber =
            Registry::default().with(StoreLayer::new(live, writer, "run-1".into(), vocabulary()));

        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(
                target: "agent",
                message = "agent.task_started",
                agent_run_id = "423a8e7c-fe86-4fa2-afe6-350d64aff801",
                run_id = "run-1",
                task_id = "task-1"
            );
            tracing::info!(
                target: "agent",
                message = "agent.task_started",
                agent_run_id = "run-1"
            );
        });

        let entry = stream.try_next().expect("captured event");
        assert_eq!(
            field_value(&entry.fields, "agent_run_id"),
            Some("423a8e7c-fe86-4fa2-afe6-350d64aff801")
        );
        assert!(entry.fields.iter().all(|(name, _)| name != "run_id"));
        assert_eq!(entry.task_id.as_deref(), Some("task-1"));

        let invalid = stream.try_next().expect("captured invalid id");
        assert!(field_value(&invalid.fields, "agent_run_id").is_none());
    }

    #[test]
    fn store_layer_retains_whitelisted_bool_and_extended_fields() {
        let live = Arc::new(LiveBuffer::new(4));
        let stream = live.subscribe();
        let writer = Arc::new(Shared::new(7, 8, 8));
        let vocab = Arc::new(
            Vocabulary::build(&[LogEvents::new(&["app.extended_test"])]).expect("vocabulary"),
        );
        let subscriber =
            Registry::default().with(StoreLayer::new(live, writer, "run-1".into(), vocab));
        tracing::subscriber::with_default(subscriber, || {
            tracing::warn!(
                target: "app",
                plugin_id = "com.example.plugin",
                operation = "logs.export",
                retryable = true,
                from_cache = false,
                secret_flag = true,
                secret_text = "do-not-leak",
                "app.extended_test"
            );
        });
        let record = stream.try_next().expect("expected captured record");
        assert_eq!(record.message(), "app.extended_test");
        assert!(
            record
                .fields()
                .iter()
                .any(|(k, v)| k == "plugin_id" && v == "com.example.plugin")
        );
        assert!(
            record
                .fields()
                .iter()
                .any(|(k, v)| k == "operation" && v == "logs.export")
        );
        assert!(
            record
                .fields()
                .iter()
                .any(|(k, v)| k == "retryable" && v == "true")
        );
        assert!(
            record
                .fields()
                .iter()
                .any(|(k, v)| k == "from_cache" && v == "false")
        );
        assert!(!record.fields().iter().any(|(k, _)| k == "secret_flag"));
        assert!(!record.fields().iter().any(|(k, _)| k == "secret_text"));
    }

    #[test]
    fn log_app_error_macro_emits_structured_fields_and_omits_empty_causes() {
        struct SampleCode(&'static str);
        impl SampleCode {
            fn as_str(&self) -> &str {
                self.0
            }
        }
        impl fmt::Display for SampleCode {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(self.0)
            }
        }
        struct SampleError {
            code: SampleCode,
            id: &'static str,
            causes: Vec<SampleCode>,
            retryable: bool,
        }
        impl SampleError {
            fn code(&self) -> &SampleCode {
                &self.code
            }
            fn id(&self) -> &str {
                self.id
            }
            fn causes(&self) -> &[SampleCode] {
                &self.causes
            }
            fn retryable(&self) -> bool {
                self.retryable
            }
        }

        let live = Arc::new(LiveBuffer::new(4));
        let stream = live.subscribe();
        let writer = Arc::new(Shared::new(7, 8, 8));
        let vocab = Arc::new(
            Vocabulary::build(&[LogEvents::new(&["logging.leaf_fail", "logging.chain_fail"])])
                .expect("vocabulary"),
        );
        let subscriber =
            Registry::default().with(StoreLayer::new(live, writer, "run-1".into(), vocab));
        let leaf = SampleError {
            code: SampleCode("app.io"),
            id: "423a8e7c-fe86-4fa2-afe6-350d64aff801",
            causes: Vec::new(),
            retryable: false,
        };
        let chained = SampleError {
            code: SampleCode("app.failed"),
            id: "423a8e7c-fe86-4fa2-afe6-350d64aff802",
            causes: vec![SampleCode("providers.timeout"), SampleCode("app.io")],
            retryable: true,
        };
        tracing::subscriber::with_default(subscriber, || {
            crate::log_app_error!(error, leaf, "logging.leaf_fail");
            crate::log_app_error!(
                warn,
                chained,
                plugin_id = "demo-plugin",
                "logging.chain_fail"
            );
        });

        let first = stream.try_next().expect("leaf record");
        assert_eq!(first.message(), "logging.leaf_fail");
        assert!(
            first
                .fields()
                .iter()
                .any(|(k, v)| k == "error.code" && v == "app.io")
        );
        assert!(
            first
                .fields()
                .iter()
                .any(|(k, v)| k == "error.id" && v == leaf.id)
        );
        assert!(
            first
                .fields()
                .iter()
                .any(|(k, v)| k == "retryable" && v == "false")
        );
        assert!(!first.fields().iter().any(|(k, _)| k == "error.causes"));

        let second = stream.try_next().expect("chained record");
        assert_eq!(second.message(), "logging.chain_fail");
        assert!(
            second
                .fields()
                .iter()
                .any(|(k, v)| k == "error.causes" && v == "providers.timeout,app.io")
        );
        assert!(
            second
                .fields()
                .iter()
                .any(|(k, v)| k == "retryable" && v == "true")
        );
        assert!(
            second
                .fields()
                .iter()
                .any(|(k, v)| k == "plugin_id" && v == "demo-plugin")
        );
    }

    #[test]
    fn end_to_end_spans_latency_errors_summary_and_export() {
        let dir = std::env::temp_dir()
            .canonicalize()
            .expect("temporary root")
            .join(format!(
                "openflow-e2e-obs-{}-{}",
                std::process::id(),
                crate::contracts::now_micros()
            ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let db_path = dir.join("logs.db");
        let run_id = "0000000000000001-0000000000000002";
        let agent_run_id = "11111111-1111-4111-8111-111111111111";

        let vocab = Arc::new(
            Vocabulary::build(&[
                LogEvents::new(&["app.project_open_failed"]),
                LogEvents::new(&["agent.run_started", "agent.run_completed"]),
                LogEvents::new(&["providers.text_stream_finished"])
                    .with_numeric_fields(&["ttft_ms"]),
                LogEvents::new(&["plugins.call_slow"]).with_numeric_fields(&["generation"]),
                LogEvents::new(&["ui.perf_frame_budget_exceeded"])
                    .with_numeric_fields(&["p95_ms", "p99_ms", "max_ms"]),
            ])
            .expect("vocabulary"),
        );

        let live = Arc::new(LiveBuffer::new(32));
        let stream = live.subscribe();
        let writer = Arc::new(Shared::new(7, 8, 8));
        let subscriber =
            Registry::default().with(StoreLayer::new(live, writer, run_id.into(), vocab));

        let session_id = "session-42";
        tracing::subscriber::with_default(subscriber, || {
            let run_span =
                tracing::info_span!("run", agent_run_id = agent_run_id, session_id = session_id);
            {
                let _run_guard = run_span.enter();
                tracing::info!(
                    target: "agent",
                    agent_run_id = agent_run_id,
                    session_id = session_id,
                    "agent.run_started"
                );
                tracing::info!(
                    target: "providers",
                    provider_id = "openai",
                    duration_ms = 2450_u64,
                    ttft_ms = 380_u64,
                    "providers.text_stream_finished"
                );
                let plugin_span = tracing::info_span!(
                    "plugin",
                    plugin_id = "com.example.render",
                    operation = "node_action"
                );
                {
                    let _plugin_guard = plugin_span.enter();
                    tracing::warn!(
                        target: "plugins",
                        plugin_id = "com.example.render",
                        operation = "node_action",
                        generation = 1_u64,
                        duration_ms = 1420_u64,
                        "plugins.call_slow"
                    );
                }
                tracing::info!(
                    target: "agent",
                    agent_run_id = agent_run_id,
                    session_id = session_id,
                    duration_ms = 3900_u64,
                    "agent.run_completed"
                );
            }

            tracing::warn!(
                target: "app",
                duration_ms = 15_u64,
                error.code = "app.lock_unavailable",
                error.id = "22222222-2222-4222-8222-222222222222",
                error.causes = "workspace.locked",
                retryable = true,
                "app.project_open_failed"
            );
            tracing::warn!(
                target: "ui",
                p95_ms = 28.5_f64,
                p99_ms = 41.2_f64,
                max_ms = 55.0_f64,
                "ui.perf_frame_budget_exceeded"
            );
        });

        let mut captured = Vec::new();
        while let Some(record) = stream.try_next() {
            captured.push(Arc::new(record));
        }
        assert_eq!(captured.len(), 6);

        let mut db = crate::database::open_writer(&db_path).expect("open writer");
        db.insert_run(&crate::contracts::RunInfo {
            run_id: run_id.into(),
            started_at: crate::contracts::now_micros(),
            ended_at: None,
            heartbeat: None,
            panic_observed_at: None,
            version: "0.1.0".into(),
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            gpu_backend: None,
        })
        .expect("insert run");
        db.write_batch(&captured).expect("write batch");
        drop(db);

        let reader = crate::database::open_reader(&db_path).expect("open reader");
        let session_page = reader
            .query(&crate::contracts::LogQuery::new().with_session_id(session_id))
            .expect("query session logs");
        assert_eq!(session_page.records().len(), 4);

        let provider_record = session_page
            .records()
            .iter()
            .find(|record| record.message() == "providers.text_stream_finished")
            .expect("provider record");
        assert_eq!(provider_record.session_id(), Some(session_id));
        assert!(
            provider_record
                .spans()
                .iter()
                .any(|span| span.name() == "run")
        );
        assert!(
            provider_record
                .fields()
                .iter()
                .any(|(k, v)| k == "ttft_ms" && v == "380")
        );
        assert!(
            provider_record
                .fields()
                .iter()
                .any(|(k, v)| k == "duration_ms" && v == "2450")
        );

        let plugin_record = session_page
            .records()
            .iter()
            .find(|record| record.message() == "plugins.call_slow")
            .expect("plugin record");
        assert!(
            plugin_record
                .spans()
                .iter()
                .any(|span| span.name() == "run")
        );
        assert!(
            plugin_record
                .spans()
                .iter()
                .any(|span| span.name() == "plugin")
        );
        assert!(
            plugin_record
                .fields()
                .iter()
                .any(|(k, v)| k == "generation" && v == "1")
        );

        let summary = reader
            .summarize(
                &crate::contracts::LogQuery::new().with_min_level(tracing::Level::TRACE),
                1_000,
            )
            .expect("query summary");
        assert_eq!(summary.total_records(), 6);
        assert_eq!(summary.error_count(), 0);
        assert_eq!(summary.warn_count(), 3);
        assert_eq!(summary.slow_count(), 3);
        assert_eq!(summary.max_duration_ms(), Some(3900));
        assert_eq!(summary.top_errors().len(), 1);
        assert_eq!(summary.top_errors()[0].key(), "app.lock_unavailable");
        assert_eq!(summary.top_errors()[0].count(), 1);
        assert_eq!(summary.top_slow()[0].message(), "agent.run_completed");
        assert_eq!(summary.top_slow()[0].max_duration_ms(), 3900);

        let report = crate::diagnostics::export(
            &reader,
            &dir,
            &crate::contracts::ExportRange::new().with_run(run_id),
            &|| false,
            "0000000000000001-0000000000000002",
        )
        .expect("export diagnostics");
        assert_eq!(report.record_count(), 6);
        assert!(!report.files().is_empty());

        if let Err(error) = std::fs::remove_dir_all(&dir) { eprintln!("cleanup failed: {}", error.kind()); }
    }
}
