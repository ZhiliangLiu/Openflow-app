use std::sync::OnceLock;

use crate::*;

const MAX_FILE_NAME_CHARS: usize = 240;
const FORBIDDEN_FILE_NAME_CHARS: [char; 9] = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];

static SAVE_DIALOG: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

pub(crate) async fn select_save_file(
    port: Option<&Arc<dyn Dialogs>>,
    file_name: String,
) -> Result<Option<SaveTarget>, AppError> {
    validate_file_name(&file_name)?;
    let port = port.ok_or_else(|| app_error("app.port_unavailable"))?;
    let lock = SAVE_DIALOG.get_or_init(|| tokio::sync::Mutex::new(()));
    let _guard = lock.lock().await;
    Ok(port.select_save_file(file_name).await)
}

pub(crate) fn validate_file_name(file_name: &str) -> Result<(), AppError> {
    if file_name.is_empty()
        || file_name.chars().count() > MAX_FILE_NAME_CHARS
        || file_name == "."
        || file_name == ".."
        || file_name.ends_with('.')
        || file_name.ends_with(' ')
        || file_name.chars().any(|character| {
            character.is_control() || FORBIDDEN_FILE_NAME_CHARS.contains(&character)
        })
    {
        return Err(app_error("app.invalid_file_name"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Mutex;

    use super::*;

    #[tokio::test]
    async fn validates_the_name_before_asking_the_dialog() {
        let error = select_save_file(None, "bad:name.zip".to_owned())
            .await
            .expect_err("invalid name");
        assert_eq!(error.code().as_str(), "app.invalid_file_name");
        let error = select_save_file(None, "report.zip".to_owned())
            .await
            .expect_err("missing dialog");
        assert_eq!(error.code().as_str(), "app.port_unavailable");
    }

    #[tokio::test]
    async fn delegates_the_save_file_name() {
        struct FakeDialogs {
            names: Mutex<Vec<String>>,
        }

        impl Dialogs for FakeDialogs {
            fn select_directory(&self) -> PortFuture<'_, Option<PathBuf>> {
                Box::pin(async { None })
            }

            fn select_file(&self) -> PortFuture<'_, Option<PathBuf>> {
                Box::pin(async { None })
            }

            fn select_save_file(&self, file_name: String) -> PortFuture<'_, Option<SaveTarget>> {
                Box::pin(async move {
                    self.names
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .push(file_name);
                    None
                })
            }

            fn confirm(&self, _request: ConfirmationRequest) -> PortFuture<'_, bool> {
                Box::pin(async { false })
            }
        }

        let dialogs = Arc::new(FakeDialogs {
            names: Mutex::new(Vec::new()),
        });
        let port: Arc<dyn Dialogs> = dialogs.clone();
        assert!(
            select_save_file(Some(&port), "report.zip".to_owned())
                .await
                .expect("save dialog")
                .is_none()
        );
        assert_eq!(
            dialogs
                .names
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .as_slice(),
            ["report.zip"]
        );
    }

    #[test]
    fn accepts_ordinary_file_names() {
        validate_file_name("project.zip").expect("plain name");
        validate_file_name("画布 1.json").expect("unicode name");
        validate_file_name("name.with.dots.txt").expect("dotted name");
    }

    #[test]
    fn rejects_empty_and_overlong_file_names() {
        assert_eq!(
            validate_file_name("").expect_err("empty").code().as_str(),
            "app.invalid_file_name"
        );
        assert_eq!(
            validate_file_name(&"a".repeat(MAX_FILE_NAME_CHARS + 1))
                .expect_err("overlong")
                .code()
                .as_str(),
            "app.invalid_file_name"
        );
        validate_file_name(&"a".repeat(MAX_FILE_NAME_CHARS)).expect("maximum length");
    }

    #[test]
    fn rejects_path_control_and_edge_file_names() {
        for name in [
            ".",
            "..",
            "trailing.",
            "trailing ",
            "a/b",
            "a\\b",
            "a:b",
            "a*b",
            "a?b",
            "a\"b",
            "a<b",
            "a>b",
            "a|b",
            "line\nbreak",
            "nul\0char",
        ] {
            assert_eq!(
                validate_file_name(name).expect_err(name).code().as_str(),
                "app.invalid_file_name"
            );
        }
    }
}
