use std::cell::RefCell;
use std::future::Future;

use app::AppError;
use app::ErrorCode;
use app::TaskHandle;
use tokio::runtime::Handle;
use tokio::sync::oneshot;

thread_local! {
    static RUNTIME: RefCell<Option<Handle>> = const { RefCell::new(None) };
}

pub fn install(handle: Handle) {
    RUNTIME.with(|slot| {
        *slot.borrow_mut() = Some(handle);
    });
}

fn handle() -> Option<Handle> {
    RUNTIME
        .with(|slot| slot.borrow().clone())
        .or_else(|| Handle::try_current().ok())
}

pub(crate) fn runtime_unavailable() -> AppError {
    AppError::new(ErrorCode::from_static("app.runtime_unavailable"))
}

pub(crate) fn spawn<T: Send + 'static>(
    future: impl Future<Output = T> + Send + 'static,
) -> oneshot::Receiver<T> {
    let (sender, receiver) = oneshot::channel();
    match handle() {
        Some(handle) => {
            handle.spawn(async move {
                if sender.send(future.await).is_err() {
                    logging::debug!("ui runtime task result was dropped");
                }
            });
        }
        None => {
            logging::warn!("ui runtime handle is unavailable");
            drop(sender);
        }
    }
    receiver
}

pub(crate) fn run_task<T: Send + 'static>(
    start: Result<TaskHandle<T>, AppError>,
) -> oneshot::Receiver<Result<T, AppError>> {
    match start {
        Ok(task) => spawn(task.result()),
        Err(error) => {
            let (sender, receiver) = oneshot::channel();
            if sender.send(Err(error)).is_err() {
                logging::debug!("ui runtime task error was dropped");
            }
            receiver
        }
    }
}
