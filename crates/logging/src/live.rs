use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use crate::contracts::LogRecord;

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn try_lock<T>(mutex: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    match mutex.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(error)) => Some(error.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

#[derive(Default)]
struct Ring {
    end: u64,
    records: VecDeque<Arc<LogRecord>>,
}

#[derive(Default)]
struct Cursor {
    next: u64,
    dropped: u64,
}

impl Cursor {
    fn reconcile(&mut self, ring: &Ring) -> usize {
        let available = ring.end.wrapping_sub(self.next);
        let stored = ring.records.len() as u64;
        let overwritten = available.saturating_sub(stored);
        self.dropped = self.dropped.saturating_add(overwritten);
        self.next = self.next.wrapping_add(overwritten);
        ring.records.len() - available.min(stored) as usize
    }

    fn read(&mut self, ring: &Ring) -> Option<Arc<LogRecord>> {
        let record = ring.records.get(self.reconcile(ring))?.clone();
        self.next = self.next.wrapping_add(1);
        Some(record)
    }
}

pub(crate) struct LiveBuffer {
    capacity: usize,
    ring: Mutex<Ring>,
    changed: Condvar,
    skipped: AtomicU64,
}

impl LiveBuffer {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            ring: Mutex::new(Ring::default()),
            changed: Condvar::new(),
            skipped: AtomicU64::new(0),
        }
    }

    pub(crate) fn subscribe(self: &Arc<Self>) -> LogStream {
        let ring = lock(&self.ring);
        LogStream {
            buffer: self.clone(),
            cursor: Mutex::new(Cursor {
                next: ring.end,
                dropped: 0,
            }),
            skipped_at_subscription: self.skipped.load(Ordering::Relaxed),
        }
    }

    pub(crate) fn publish(&self, record: Arc<LogRecord>) {
        let Some(mut ring) = try_lock(&self.ring) else {
            self.skipped.fetch_add(1, Ordering::Relaxed);
            return;
        };
        let evicted = if ring.records.len() == self.capacity {
            ring.records.pop_front()
        } else {
            None
        };
        ring.records.push_back(record);
        ring.end = ring.end.wrapping_add(1);
        drop(ring);
        self.changed.notify_all();
        drop(evicted);
    }

    #[cfg(test)]
    pub(crate) fn with_locked_ring(&self, run: impl FnOnce()) {
        let _ring = lock(&self.ring);
        run();
    }
}

pub struct LogStream {
    buffer: Arc<LiveBuffer>,
    cursor: Mutex<Cursor>,
    skipped_at_subscription: u64,
}

impl LogStream {
    pub fn try_next(&self) -> Option<LogRecord> {
        let ring = try_lock(&self.buffer.ring)?;
        let record = try_lock(&self.cursor)?.read(&ring)?;
        drop(ring);
        Some((*record).clone())
    }

    pub fn next_timeout(&self, timeout: Duration) -> Option<LogRecord> {
        if timeout.is_zero() {
            return self.try_next();
        }
        let started = Instant::now();
        let mut ring = lock(&self.buffer.ring);
        loop {
            let record = lock(&self.cursor).read(&ring);
            if let Some(record) = record {
                drop(ring);
                return Some((*record).clone());
            }
            let remaining = timeout.saturating_sub(started.elapsed());
            if remaining.is_zero() {
                return None;
            }
            (ring, _) = self
                .buffer
                .changed
                .wait_timeout(ring, remaining)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    pub fn dropped(&self) -> u64 {
        let ring = lock(&self.buffer.ring);
        let mut cursor = lock(&self.cursor);
        cursor.reconcile(&ring);
        let skipped = self
            .buffer
            .skipped
            .load(Ordering::Relaxed)
            .wrapping_sub(self.skipped_at_subscription);
        cursor.dropped.saturating_add(skipped)
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use tracing::Level;

    use super::*;

    fn record(message: &str) -> Arc<LogRecord> {
        Arc::new(LogRecord {
            id: None,
            time: SystemTime::UNIX_EPOCH,
            level: Level::INFO,
            target: String::from("logging"),
            message: message.to_owned(),
            fields: Vec::new(),
            spans: Vec::new(),
            run_id: String::from("run-1"),
            task_id: None,
            session_id: None,
            project_id: None,
        })
    }

    #[test]
    fn subscriptions_keep_independent_loss_counts() {
        let buffer = Arc::new(LiveBuffer::new(2));
        let slow = buffer.subscribe();
        let fast = buffer.subscribe();
        for value in ["first", "second", "third"] {
            buffer.publish(record(value));
            assert_eq!(
                fast.try_next().map(|entry| (entry.message, entry.id)),
                Some((value.to_owned(), None))
            );
        }
        let late = buffer.subscribe();
        assert_eq!(slow.dropped(), 1);
        assert_eq!(fast.dropped(), 0);
        assert_eq!(late.dropped(), 0);
        assert!(late.try_next().is_none());
        assert_eq!(
            slow.try_next().map(|entry| entry.message).as_deref(),
            Some("second")
        );
        assert_eq!(
            slow.try_next().map(|entry| entry.message).as_deref(),
            Some("third")
        );
        assert!(slow.try_next().is_none());
    }

    #[test]
    fn next_timeout_wakes_for_publication_and_expires_with_no_record() {
        let buffer = Arc::new(LiveBuffer::new(2));
        let stream = buffer.subscribe();
        std::thread::scope(|scope| {
            scope.spawn(|| buffer.publish(record("queued")));
            assert_eq!(
                stream
                    .next_timeout(Duration::from_secs(2))
                    .map(|entry| entry.message)
                    .as_deref(),
                Some("queued")
            );
        });
        assert!(stream.next_timeout(Duration::from_millis(1)).is_none());
    }

    #[test]
    fn contention_skips_live_record_without_waiting_or_charging_later_subscribers() {
        let buffer = Arc::new(LiveBuffer::new(1));
        let existing = buffer.subscribe();
        let (finished, received) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let held_ring = lock(&buffer.ring);
            scope.spawn(|| {
                buffer.publish(record("skipped"));
                finished
                    .send(existing.try_next().is_none())
                    .expect("report");
            });
            let result = received.recv_timeout(Duration::from_secs(2));
            drop(held_ring);
            assert!(result.expect("publish and try_next did not wait"));
        });

        let later = buffer.subscribe();
        buffer.publish(record("evicted"));
        buffer.publish(record("kept"));
        assert_eq!(existing.dropped(), 2);
        assert_eq!(later.dropped(), 1);
        assert_eq!(
            later.try_next().map(|entry| entry.message).as_deref(),
            Some("kept")
        );
    }
}
