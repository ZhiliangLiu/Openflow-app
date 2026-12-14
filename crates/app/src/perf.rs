use std::sync::OnceLock;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

pub(crate) const SLOW_THRESHOLD_MS: f64 = 250.0;
pub(crate) const WARN_NEVER: u64 = u64::MAX;

const WARN_INTERVAL_MILLIS: u64 = 1_000;

pub(crate) fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

pub(crate) fn micros(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

pub(crate) fn block_cpu_work<T>(work: impl FnOnce() -> T) -> T {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
            tokio::task::block_in_place(work)
        }
        Ok(_) | Err(_) => work(),
    }
}

pub(crate) fn allow_slow_operation(last_warn_millis: &AtomicU64) -> bool {
    let now = elapsed_millis();
    let last = last_warn_millis.load(Ordering::Relaxed);
    if last != WARN_NEVER && now.saturating_sub(last) < WARN_INTERVAL_MILLIS {
        return false;
    }
    last_warn_millis.store(now, Ordering::Relaxed);
    true
}

fn elapsed_millis() -> u64 {
    static STARTED: OnceLock<Instant> = OnceLock::new();
    let started = STARTED.get_or_init(Instant::now);
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_operation_warnings_are_throttled_per_operation() {
        let last_warn_millis = AtomicU64::new(WARN_NEVER);
        assert!(allow_slow_operation(&last_warn_millis));
        assert!(!allow_slow_operation(&last_warn_millis));
    }

    #[test]
    fn durations_use_microsecond_and_millisecond_units() {
        assert_eq!(micros(Duration::from_micros(1_500)), 1_500);
        assert!((millis(Duration::from_millis(2)) - 2.0).abs() < 1e-9);
    }

    #[test]
    fn cpu_work_runs_inline_without_a_runtime() {
        assert_eq!(block_cpu_work(|| 7), 7);
    }

    #[tokio::test]
    async fn cpu_work_supports_a_current_thread_runtime() {
        assert_eq!(block_cpu_work(|| 11), 11);
    }
}
