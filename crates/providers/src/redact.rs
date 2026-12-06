use std::sync::LazyLock;

use regex::Regex;

static QUERY: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r#"([?&][^=&#\s]+)=[^&#\s"'<>]*"#).ok());

static BEARER: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r#"(?i)(Bearer\s+)[^\s"'<>]+"#).ok());

pub(crate) fn sanitize(text: &str, secret: &str) -> String {
    let mut text = text.to_owned();
    if !secret.is_empty() {
        text = text.replace(secret, "[redacted]");
    }
    if let Some(pattern) = QUERY.as_ref() {
        text = pattern.replace_all(&text, "$1=[redacted]").into_owned();
    }
    if let Some(pattern) = BEARER.as_ref() {
        text = pattern.replace_all(&text, "$1[redacted]").into_owned();
    }
    text.chars().take(1024).collect()
}
