use crate::*;

const MAX_OPEN_URL_BYTES: usize = 8192;

pub(crate) fn validate_http_url_limited(value: &str, max_bytes: usize) -> Result<(), AppError> {
    let invalid = || app_error("app.invalid_url");
    if value.is_empty()
        || value.len() > max_bytes
        || value.chars().any(|character| {
            character.is_control() || character.is_whitespace() || character == '\\'
        })
    {
        return Err(invalid());
    }
    let lower = value.to_ascii_lowercase();
    let authority = if let Some(rest) = lower.strip_prefix("https://") {
        rest
    } else if let Some(rest) = lower.strip_prefix("http://") {
        rest
    } else {
        return Err(invalid());
    };
    let host_port = authority.split(['/', '?', '#']).next().unwrap_or_default();
    if host_port.is_empty() || host_port.starts_with(':') || host_port.contains('@') {
        return Err(invalid());
    }
    Ok(())
}

pub(crate) fn validate_http_url(value: &str) -> Result<(), AppError> {
    validate_http_url_limited(value, MAX_OPEN_URL_BYTES)
}

pub(crate) async fn open(port: Option<&Arc<dyn UrlOpener>>, url: &str) -> Result<(), AppError> {
    validate_http_url(url)?;
    let port = port.ok_or_else(|| app_error("app.port_unavailable"))?;
    port.open(url.to_owned()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_plain_https_and_http_urls() {
        validate_http_url("https://example.com/path?query=1#fragment").expect("https");
        validate_http_url("HTTP://example.com:8080/a").expect("http");
    }

    #[test]
    fn rejects_unsafe_urls() {
        for url in [
            "",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://user:secret@example.com/",
            "https://",
            "https://:443/",
            "https://example.com/a b",
            "https://example.com/\\path",
            "https://example.com/\nheader",
        ] {
            assert_eq!(
                validate_http_url(url).expect_err(url).code().as_str(),
                "app.invalid_url"
            );
        }
        assert_eq!(
            validate_http_url_limited("https://example.com", 4)
                .expect_err("limit")
                .code()
                .as_str(),
            "app.invalid_url"
        );
    }

    #[tokio::test]
    async fn missing_port_returns_a_typed_error() {
        let error = open(None, "https://example.com")
            .await
            .expect_err("no opener");
        assert_eq!(error.code().as_str(), "app.port_unavailable");
    }

    #[tokio::test]
    async fn delegates_the_url() {
        struct FakeUrlOpener {
            opened: std::sync::Mutex<Vec<String>>,
        }

        impl UrlOpener for FakeUrlOpener {
            fn open(&self, url: String) -> PortFuture<'_, Result<(), AppError>> {
                Box::pin(async move {
                    self.opened
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .push(url);
                    Ok(())
                })
            }
        }

        let opener = Arc::new(FakeUrlOpener {
            opened: std::sync::Mutex::new(Vec::new()),
        });
        let port: Arc<dyn UrlOpener> = opener.clone();
        open(Some(&port), "https://example.com/page")
            .await
            .expect("opened");
        assert_eq!(
            opener
                .opened
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .as_slice(),
            ["https://example.com/page"]
        );
    }
}
