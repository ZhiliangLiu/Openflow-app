use std::path::PathBuf;

use crate::*;

pub(crate) async fn reveal(
    port: Option<&Arc<dyn FileManager>>,
    path: PathBuf,
) -> Result<(), AppError> {
    let port = port.ok_or_else(|| app_error("app.port_unavailable"))?;
    port.reveal(path).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn missing_port_returns_a_typed_error() {
        let error = reveal(None, PathBuf::from("file.txt"))
            .await
            .expect_err("no file manager");
        assert_eq!(error.code().as_str(), "app.port_unavailable");
    }

    #[tokio::test]
    async fn delegates_the_selected_path() {
        struct FakeFileManager {
            revealed: std::sync::Mutex<Vec<PathBuf>>,
        }

        impl FileManager for FakeFileManager {
            fn reveal(&self, path: PathBuf) -> PortFuture<'_, Result<(), AppError>> {
                Box::pin(async move {
                    self.revealed
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .push(path);
                    Ok(())
                })
            }
        }

        let manager = Arc::new(FakeFileManager {
            revealed: std::sync::Mutex::new(Vec::new()),
        });
        let port: Arc<dyn FileManager> = manager.clone();
        reveal(Some(&port), PathBuf::from("/tmp/file.txt"))
            .await
            .expect("revealed");
        assert_eq!(
            manager
                .revealed
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .as_slice(),
            [PathBuf::from("/tmp/file.txt")]
        );
    }
}
