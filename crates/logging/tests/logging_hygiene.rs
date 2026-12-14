use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const BUILTIN_NUMERIC_FIELDS: &[&str] = &[
    "attempt",
    "bytes",
    "code",
    "count",
    "duration_ms",
    "duration_us",
    "elapsed_ms",
    "elapsed_us",
    "retry_count",
    "size",
    "size_bytes",
    "status_code",
];

const BUILTIN_TEXT_FIELDS: &[&str] = &[
    "task_id",
    "session_id",
    "source_session_id",
    "project_id",
    "agent_run_id",
    "parent_run_id",
    "child_run_id",
    "temporary_id",
    "memory_id",
    "plugin_id",
    "server_id",
    "bundle_id",
    "document_id",
    "palette_id",
    "approval",
    "state",
    "status",
    "decision",
    "scope",
    "operation",
    "stage",
    "phase",
    "action",
    "backend",
    "media_type",
    "kind",
    "fallback",
    "encoding",
    "target",
    "binding",
    "error.code",
    "error.id",
    "error.causes",
    "error.message",
    "provider_id",
    "model_id",
    "stream_type",
    "reason",
];

const BUILTIN_BOOL_FIELDS: &[&str] = &[
    "from_cache",
    "truncated",
    "cancelled",
    "has_workspace_arg",
    "retryable",
    "exists",
];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn collect_rust_sources(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() {
            if matches!(
                name.as_ref(),
                "target" | "tests" | "examples" | "benches" | ".git"
            ) {
                continue;
            }
            collect_rust_sources(&path, out);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs")
            && name != "test_support.rs"
        {
            out.push(path);
        }
    }
}

fn extract_balanced_parens(source: &str, open_paren: usize) -> Option<&str> {
    let bytes = source.as_bytes();
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut index = open_paren;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
        } else {
            match byte {
                b'"' => in_string = true,
                b'(' => depth += 1,
                b')' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some(&source[open_paren + 1..index]);
                    }
                }
                _ => {}
            }
        }
        index += 1;
    }
    None
}

fn split_top_level_args(body: &str) -> Vec<&str> {
    let mut args = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (index, ch) in body.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                let slice = body[start..index].trim();
                if !slice.is_empty() {
                    args.push(slice);
                }
                start = index + 1;
            }
            _ => {}
        }
    }
    let tail = body[start..].trim();
    if !tail.is_empty() {
        args.push(tail);
    }
    args
}

fn collect_string_literals(slice: &str) -> Vec<String> {
    let mut results = Vec::new();
    let mut chars = slice.char_indices().peekable();
    while let Some((_, ch)) = chars.next() {
        if ch != '"' {
            continue;
        }
        let mut value = String::new();
        let mut escaped = false;
        for (_, inner) in chars.by_ref() {
            if escaped {
                value.push(inner);
                escaped = false;
            } else if inner == '\\' {
                escaped = true;
            } else if inner == '"' {
                results.push(value);
                break;
            } else {
                value.push(inner);
            }
        }
    }
    results
}

fn collect_workspace_vocabulary(root: &Path) -> (BTreeSet<String>, BTreeSet<String>, Vec<String>) {
    let mut files = Vec::new();
    collect_rust_sources(&root.join("crates"), &mut files);
    collect_rust_sources(&root.join("library"), &mut files);
    files.sort();
    let mut events = BTreeSet::new();
    let mut numeric_fields = BTreeSet::new();
    let mut event_sources = Vec::new();
    for path in files {
        let Ok(source) = fs::read_to_string(&path) else {
            continue;
        };
        let scan = match source.find("#[cfg(test)]") {
            Some(index) => &source[..index],
            None => source.as_str(),
        };
        if scan.contains("pub const LOG_EVENTS") {
            event_sources.push(
                path.strip_prefix(root)
                    .unwrap_or(&path)
                    .display()
                    .to_string(),
            );
        }
        let mut offset = 0usize;
        while let Some(pos) = scan[offset..].find("LogEvents::new(") {
            let open = offset + pos + "LogEvents::new".len();
            if let Some(body) = extract_balanced_parens(scan, open) {
                for literal in collect_string_literals(body) {
                    events.insert(literal);
                }
            }
            offset = open + 1;
        }
        let mut num_offset = 0usize;
        while let Some(pos) = scan[num_offset..].find(".with_numeric_fields(") {
            let open = num_offset + pos + ".with_numeric_fields".len();
            if let Some(body) = extract_balanced_parens(scan, open) {
                for literal in collect_string_literals(body) {
                    numeric_fields.insert(literal);
                }
            }
            num_offset = open + 1;
        }
    }
    (events, numeric_fields, event_sources)
}

fn is_valid_field_ident(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.'))
}

fn valid_segment(segment: &str) -> bool {
    segment
        .bytes()
        .next()
        .is_some_and(|byte| byte.is_ascii_lowercase())
        && segment
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

#[test]
fn workspace_log_events_are_valid_and_registered() {
    let root = workspace_root();
    let (events, numeric_fields, event_sources) = collect_workspace_vocabulary(&root);
    assert!(!events.is_empty(), "workspace LOG_EVENTS must not be empty");
    for event in &events {
        let Some((module, name)) = event.split_once('.') else {
            panic!("invalid event name without dot: {event}");
        };
        assert!(
            !name.contains('.')
                && valid_segment(module)
                && valid_segment(name)
                && event.len() <= 96,
            "invalid LOG_EVENTS event name: {event}"
        );
    }
    for field in &numeric_fields {
        assert!(
            field.len() <= 48 && valid_segment(field),
            "invalid LOG_EVENTS numeric field name: {field}"
        );
    }

    let startup =
        fs::read_to_string(root.join("crates/app/src/startup.rs")).expect("read startup.rs");
    let ui_root = fs::read_to_string(root.join("crates/ui/src/ui.rs")).expect("read ui.rs");
    let registrations = format!("{startup}\n{ui_root}");
    for expected in [
        "agent::LOG_EVENTS",
        "providers::LOG_EVENTS",
        "connectors::LOG_EVENTS",
        "workspace::LOG_EVENTS",
        "canvas::LOG_EVENTS",
        "plugins::LOG_EVENTS",
        "media::LOG_EVENTS",
        "crate::LOG_EVENTS",
        "canvas::perf::LOG_EVENTS",
        ".with_events(LOG_EVENTS)",
    ] {
        assert!(
            registrations.contains(expected),
            "missing LOG_EVENTS registration `{expected}` in startup.rs or ui.rs"
        );
    }
    assert!(
        event_sources.len() >= 10,
        "expected at least 10 LOG_EVENTS definitions, found {}: {:?}",
        event_sources.len(),
        event_sources
    );
}

#[test]
fn workspace_info_warn_error_logs_use_allowed_field_names() {
    let root = workspace_root();
    let (_, registered_numeric, _) = collect_workspace_vocabulary(&root);
    let mut allowed: BTreeSet<&str> = BTreeSet::new();
    allowed.extend(BUILTIN_NUMERIC_FIELDS.iter().copied());
    allowed.extend(BUILTIN_TEXT_FIELDS.iter().copied());
    allowed.extend(BUILTIN_BOOL_FIELDS.iter().copied());

    let mut files = Vec::new();
    collect_rust_sources(&root.join("crates"), &mut files);
    collect_rust_sources(&root.join("library"), &mut files);
    files.sort();

    let mut violations = Vec::new();
    for path in files {
        let Ok(source) = fs::read_to_string(&path) else {
            continue;
        };
        let scan = match source.find("#[cfg(test)]") {
            Some(index) => &source[..index],
            None => source.as_str(),
        };
        let rel = path
            .strip_prefix(&root)
            .unwrap_or(&path)
            .display()
            .to_string();
        for needle in [
            "logging::error!(",
            "logging::warn!(",
            "logging::info!(",
            "tracing::error!(",
            "tracing::warn!(",
            "tracing::info!(",
            "logging::log_app_error!(",
        ] {
            let mut offset = 0usize;
            while let Some(pos) = scan[offset..].find(needle) {
                let call_start = offset + pos;
                let open_paren = call_start + needle.len() - 1;
                let line = scan[..call_start].bytes().filter(|b| *b == b'\n').count() + 1;
                if let Some(body) = extract_balanced_parens(scan, open_paren) {
                    let args = split_top_level_args(body);
                    let start_index = if needle == "logging::log_app_error!(" {
                        2
                    } else {
                        0
                    };
                    for arg in args.into_iter().skip(start_index) {
                        if arg.starts_with("target:") || arg.starts_with('"') {
                            continue;
                        }
                        if let Some(shorthand) =
                            arg.strip_prefix('?').or_else(|| arg.strip_prefix('%'))
                        {
                            let name = shorthand.trim();
                            if !allowed.contains(name) && !registered_numeric.contains(name) {
                                violations
                                    .push(format!("{rel}:{line}: disallowed shorthand {arg}"));
                            }
                            continue;
                        }
                        if let Some((left, right)) = arg.split_once('=') {
                            let name = left.trim();
                            let value = right.trim();
                            if !is_valid_field_ident(name) {
                                continue;
                            }
                            if name == "code"
                                && (value.starts_with('"')
                                    || value.starts_with('%')
                                    || value.starts_with('?')
                                    || value.contains("code()"))
                            {
                                violations.push(format!(
                                    "{rel}:{line}: string/code expression passed to numeric-only `code =` (use `error.code =`)"
                                ));
                            } else if !allowed.contains(name) && !registered_numeric.contains(name)
                            {
                                violations
                                    .push(format!("{rel}:{line}: silently dropped field `{name}`"));
                            }
                        }
                    }
                }
                offset = open_paren + 1;
            }
        }
    }

    assert!(
        violations.is_empty(),
        "logging field hygiene violations:\n{}",
        violations.join("\n")
    );
}

#[test]
fn workspace_error_logs_use_registered_event_names() {
    let root = workspace_root();
    let (registered_events, _, _) = collect_workspace_vocabulary(&root);

    let mut files = Vec::new();
    collect_rust_sources(&root.join("crates"), &mut files);
    collect_rust_sources(&root.join("library"), &mut files);
    files.sort();

    let mut violations = Vec::new();
    for path in files {
        let Ok(source) = fs::read_to_string(&path) else {
            continue;
        };
        let scan = match source.find("#[cfg(test)]") {
            Some(index) => &source[..index],
            None => source.as_str(),
        };
        let rel = path
            .strip_prefix(&root)
            .unwrap_or(&path)
            .display()
            .to_string();
        for needle in [
            "logging::error!(",
            "tracing::error!(",
            "logging::log_app_error!(error,",
        ] {
            let mut offset = 0usize;
            while let Some(pos) = scan[offset..].find(needle) {
                let call_start = offset + pos;
                let open_paren = scan[call_start..]
                    .find('(')
                    .map(|idx| call_start + idx)
                    .unwrap_or(call_start);
                let line = scan[..call_start].bytes().filter(|b| *b == b'\n').count() + 1;
                if let Some(body) = extract_balanced_parens(scan, open_paren) {
                    let args = split_top_level_args(body);
                    let event_literal = args.iter().rev().find(|arg| arg.starts_with('"'));
                    match event_literal
                        .and_then(|arg| collect_string_literals(arg).into_iter().next())
                    {
                        Some(event) if registered_events.contains(&event) => {}
                        Some(event) => violations
                            .push(format!("{rel}:{line}: unregistered error! event `{event}`")),
                        None => violations.push(format!(
                            "{rel}:{line}: error! call missing registered event literal"
                        )),
                    }
                }
                offset = open_paren + 1;
            }
        }
    }

    assert!(
        violations.is_empty(),
        "unregistered error! event violations:\n{}",
        violations.join("\n")
    );
}
