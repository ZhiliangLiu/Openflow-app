use std::time::Duration;

use futures::future::BoxFuture;
use tokio::time::{Instant, sleep, timeout_at};
use types::CancellationToken;

use crate::contracts::ProviderError;

pub(crate) const DEFAULT_MODELS_DEADLINE: Duration = Duration::from_secs(30);
pub(crate) const DEFAULT_PRICE_DEADLINE: Duration = Duration::from_secs(8);
pub(crate) const DEFAULT_BALANCE_DEADLINE: Duration = Duration::from_secs(20);

const RETRY_LIMIT: usize = 2;
const INITIAL_BACKOFF: Duration = Duration::from_millis(500);

pub(crate) async fn retry<'a, T>(
    deadline: Duration,
    cancel: &CancellationToken,
    mut operation: impl FnMut() -> BoxFuture<'a, Result<T, ProviderError>>,
) -> Result<T, ProviderError> {
    let expires_at = Instant::now() + deadline;
    let mut backoff = INITIAL_BACKOFF;
    let mut retries = 0;
    let mut last_error: Option<ProviderError> = None;
    loop {
        if cancel.is_cancelled() {
            return Err(ProviderError::Cancelled);
        }
        if Instant::now() >= expires_at {
            return Err(last_error.unwrap_or_else(deadline_timeout));
        }
        let result = tokio::select! {
            _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
            result = timeout_at(expires_at, operation()) => match result {
                Ok(result) => result,
                Err(_) => return Err(last_error.unwrap_or_else(deadline_timeout)),
            },
        };
        let error = match result {
            Ok(value) => return Ok(value),
            Err(error) => error,
        };
        if retries >= RETRY_LIMIT || !retryable(&error) {
            return Err(error);
        }
        let wait = if let ProviderError::RateLimited {
            retry_after_seconds: Some(seconds),
        } = &error
        {
            backoff.max(Duration::from_secs(*seconds))
        } else {
            backoff
        };
        let remaining = expires_at.saturating_duration_since(Instant::now());
        if wait > remaining {
            return Err(error);
        }
        retries += 1;
        logging::debug!(
            attempt = retries,
            wait_ms = wait.as_millis() as u64,
            error.code = error.code(),
            "providers.read_only_request_retry"
        );
        last_error = Some(error);
        tokio::select! {
            _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
            _ = sleep(wait) => {}
        }
        backoff *= 2;
    }
}

fn deadline_timeout() -> ProviderError {
    ProviderError::Network {
        message: "read-only request timed out".to_owned(),
    }
}

fn retryable(error: &ProviderError) -> bool {
    matches!(
        error,
        ProviderError::Network { .. }
            | ProviderError::RateLimited { .. }
            | ProviderError::Server { .. }
    )
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn transient() -> ProviderError {
        ProviderError::Network {
            message: "temporary".to_owned(),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn first_attempt_succeeds() {
        let attempts = AtomicUsize::new(0);
        let result = retry(DEFAULT_MODELS_DEADLINE, &CancellationToken::new(), || {
            attempts.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(7_u8) })
        })
        .await;
        assert_eq!(result, Ok(7));
        assert_eq!(attempts.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn succeeds_after_two_retries() {
        let attempts = AtomicUsize::new(0);
        let result = retry(DEFAULT_MODELS_DEADLINE, &CancellationToken::new(), || {
            let attempt = attempts.fetch_add(1, Ordering::SeqCst) + 1;
            Box::pin(async move {
                if attempt < 3 {
                    Err(transient())
                } else {
                    Ok(attempt)
                }
            })
        })
        .await;
        assert_eq!(result, Ok(3));
        assert_eq!(attempts.load(Ordering::SeqCst), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn exhausted_deadline_returns_last_error() {
        let attempts = AtomicUsize::new(0);
        let result = retry(
            Duration::from_millis(600),
            &CancellationToken::new(),
            || {
                attempts.fetch_add(1, Ordering::SeqCst);
                Box::pin(async { Err::<(), ProviderError>(ProviderError::Server { status: 503 }) })
            },
        )
        .await;
        assert!(matches!(result, Err(ProviderError::Server { status: 503 })));
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn cancellation_stops_the_wait() {
        let cancel = CancellationToken::new();
        let attempts = AtomicUsize::new(0);
        let token = cancel.clone();
        let result = retry(DEFAULT_MODELS_DEADLINE, &cancel, || {
            attempts.fetch_add(1, Ordering::SeqCst);
            token.cancel();
            Box::pin(async { Err::<(), ProviderError>(transient()) })
        })
        .await;
        assert!(matches!(result, Err(ProviderError::Cancelled)));
        assert_eq!(attempts.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn default_deadlines_match_the_read_only_operations() {
        assert_eq!(DEFAULT_MODELS_DEADLINE, Duration::from_secs(30));
        assert_eq!(DEFAULT_PRICE_DEADLINE, Duration::from_secs(8));
        assert_eq!(DEFAULT_BALANCE_DEADLINE, Duration::from_secs(20));
    }

    #[tokio::test(start_paused = true)]
    async fn retry_after_beyond_deadline_is_not_awaited() {
        let attempts = AtomicUsize::new(0);
        let result = retry(Duration::from_secs(2), &CancellationToken::new(), || {
            attempts.fetch_add(1, Ordering::SeqCst);
            Box::pin(async {
                Err::<(), ProviderError>(ProviderError::RateLimited {
                    retry_after_seconds: Some(u64::MAX),
                })
            })
        })
        .await;
        assert!(matches!(
            result,
            Err(ProviderError::RateLimited {
                retry_after_seconds: Some(u64::MAX)
            })
        ));
        assert_eq!(attempts.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn slow_first_attempt_times_out_at_deadline() {
        let attempts = AtomicUsize::new(0);
        let result = retry(Duration::from_secs(2), &CancellationToken::new(), || {
            attempts.fetch_add(1, Ordering::SeqCst);
            Box::pin(async {
                sleep(Duration::from_secs(10)).await;
                Ok::<(), ProviderError>(())
            })
        })
        .await;
        assert!(matches!(result, Err(ProviderError::Network { .. })));
        assert_eq!(attempts.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn slow_retry_attempt_returns_last_error_at_deadline() {
        let attempts = AtomicUsize::new(0);
        let result = retry(Duration::from_secs(2), &CancellationToken::new(), || {
            let attempt = attempts.fetch_add(1, Ordering::SeqCst) + 1;
            Box::pin(async move {
                if attempt == 1 {
                    Err(ProviderError::Server { status: 503 })
                } else {
                    sleep(Duration::from_secs(10)).await;
                    Ok(())
                }
            })
        })
        .await;
        assert!(matches!(result, Err(ProviderError::Server { status: 503 })));
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
    }
}
