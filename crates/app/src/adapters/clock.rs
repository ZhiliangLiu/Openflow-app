use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agent::Clock;
use types::CancellationToken;

use crate::PortFuture;

pub(crate) struct SystemClock;

impl SystemClock {
    pub(crate) fn new() -> Self {
        Self
    }
}

impl Clock for SystemClock {
    fn wall_time_ms(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
            .unwrap_or(0)
    }

    fn sleep(&self, duration: Duration, cancel: CancellationToken) -> PortFuture<'_, ()> {
        Box::pin(async move {
            tokio::select! {
                _ = cancel.cancelled() => {}
                _ = tokio::time::sleep(duration) => {}
            }
        })
    }
}
