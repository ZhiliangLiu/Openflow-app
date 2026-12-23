use std::collections::VecDeque;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, TryLockError};
use std::thread::{self, Thread};
use std::time::{Duration, Instant, SystemTime};

use tracing::Level;

use crate::contracts::{
    FileSizes, FilterSource, FlushOutcome, GpuBackend, LogError, LogRecord, LogStatus,
    MaintenanceOutcome, MaintenanceReport, MaintenanceTrigger, RunInfo, StorageFailure,
    level_number, now_micros,
};
use crate::{crash, database, fallback, redact};

const BATCH_LIMIT: usize = 500;
const BATCH_INTERVAL: Duration = Duration::from_millis(50);
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(30);
const MAINTENANCE_INTERVAL: Duration = Duration::from_secs(3600);
const CAPACITY_RETRY_INTERVAL: Duration = Duration::from_secs(60);
const REOPEN_INTERVAL: Duration = Duration::from_secs(1);
const POLL_INTERVAL: Duration = Duration::from_millis(1);

struct Barrier {
    accepted: u64,
    dropped: bool,
}

struct QueuedRecord {
    sequence: u64,
    record: Arc<LogRecord>,
}

#[derive(Default)]
struct Queues {
    accepted: u64,
    urgent: VecDeque<QueuedRecord>,
    normal: VecDeque<QueuedRecord>,
}

impl Queues {
    fn next(&mut self) -> Option<QueuedRecord> {
        match (self.urgent.front(), self.normal.front()) {
            (Some(urgent), Some(normal)) if urgent.sequence < normal.sequence => {
                self.urgent.pop_front()
            }
            (Some(_), None) => self.urgent.pop_front(),
            (None | Some(_), Some(_)) => self.normal.pop_front(),
            (None, None) => None,
        }
    }
}

#[derive(Default)]
struct Status {
    storage_failure: Option<StorageFailure>,
    read_failure: Option<StorageFailure>,
    fallback_failed: bool,
    latest_maintenance: Option<MaintenanceReport>,
    file_sizes: Option<FileSizes>,
}

type MaintenanceReply = SyncSender<MaintenanceReport>;

struct GpuBackendRequest {
    backend: GpuBackend,
    reply: SyncSender<Result<(), StorageFailure>>,
}

const CONTROL_TIMEOUT: Duration = Duration::from_secs(2);

pub(crate) struct Shared {
    queues: Mutex<Queues>,
    urgent_capacity: usize,
    normal_capacity: usize,
    completed: AtomicU64,
    first_storage_failure: AtomicU64,
    dropped: [AtomicU64; 5],
    write_failures: [AtomicU64; 5],
    retention_days: AtomicU32,
    status: Mutex<Status>,
    bridge_degraded: AtomicBool,
    filter_source: Mutex<FilterSource>,
    maintenance_sender: SyncSender<MaintenanceReply>,
    maintenance_receiver: Mutex<Option<Receiver<MaintenanceReply>>>,
    gpu_sender: SyncSender<GpuBackendRequest>,
    gpu_receiver: Mutex<Option<Receiver<GpuBackendRequest>>>,
    stop: AtomicBool,
    stopped: AtomicBool,
    worker: OnceLock<Thread>,
}

impl Shared {
    pub(crate) fn new(retention_days: u32, urgent_capacity: usize, normal_capacity: usize) -> Self {
        let (maintenance_sender, maintenance_receiver) = mpsc::sync_channel(1);
        let (gpu_sender, gpu_receiver) = mpsc::sync_channel(1);
        Self {
            queues: Mutex::new(Queues::default()),
            urgent_capacity,
            normal_capacity,
            completed: AtomicU64::new(0),
            first_storage_failure: AtomicU64::new(0),
            dropped: std::array::from_fn(|_| AtomicU64::new(0)),
            write_failures: std::array::from_fn(|_| AtomicU64::new(0)),
            retention_days: AtomicU32::new(retention_days),
            status: Mutex::new(Status::default()),
            bridge_degraded: AtomicBool::new(false),
            filter_source: Mutex::new(FilterSource::Configuration),
            maintenance_sender,
            maintenance_receiver: Mutex::new(Some(maintenance_receiver)),
            gpu_sender,
            gpu_receiver: Mutex::new(Some(gpu_receiver)),
            stop: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            worker: OnceLock::new(),
        }
    }

    pub(crate) fn enqueue(&self, record: Arc<LogRecord>) {
        let level = level_number(record.level) - 1;
        let mut queues = lock(&self.queues);
        if !self.stop.load(Ordering::Acquire) {
            let urgent = level <= 1;
            let available = if urgent {
                queues.urgent.len() < self.urgent_capacity
            } else {
                queues.normal.len() < self.normal_capacity
            };
            if available {
                queues.accepted += 1;
                let sequence = queues.accepted;
                let queue = if urgent {
                    &mut queues.urgent
                } else {
                    &mut queues.normal
                };
                queue.push_back(QueuedRecord { sequence, record });
                drop(queues);
                self.wake();
                return;
            }
        }
        drop(queues);
        self.dropped[level].fetch_add(1, Ordering::SeqCst);
    }

    pub(crate) fn flush(&self, timeout: Duration) -> FlushOutcome {
        let started = Instant::now();
        let barrier = match self.establish_barrier(started, timeout) {
            Ok(barrier) => barrier,
            Err(outcome) => return outcome,
        };
        self.wake();
        if !timeout.is_zero() && started.elapsed() >= timeout {
            return FlushOutcome::TimedOut;
        }
        self.await_barrier(barrier, started, timeout)
    }

    fn establish_barrier(
        &self,
        started: Instant,
        timeout: Duration,
    ) -> Result<Barrier, FlushOutcome> {
        loop {
            if self.stopped.load(Ordering::Acquire) {
                return Err(FlushOutcome::Degraded);
            }
            if let Some(queues) = try_lock(&self.queues) {
                return Ok(Barrier {
                    accepted: queues.accepted,
                    dropped: self
                        .dropped
                        .iter()
                        .any(|count| count.load(Ordering::SeqCst) != 0),
                });
            }
            if !wait_tick(started, timeout) || started.elapsed() >= timeout {
                return Err(FlushOutcome::TimedOut);
            }
        }
    }

    fn await_barrier(&self, barrier: Barrier, started: Instant, timeout: Duration) -> FlushOutcome {
        loop {
            let stopped = self.stopped.load(Ordering::Acquire);
            if self.completed.load(Ordering::Acquire) >= barrier.accepted {
                let failure = self.first_storage_failure.load(Ordering::Relaxed);
                return if barrier.dropped || (failure != 0 && failure <= barrier.accepted) {
                    FlushOutcome::Degraded
                } else {
                    FlushOutcome::Written
                };
            }
            if stopped {
                return FlushOutcome::Degraded;
            }
            if !wait_tick(started, timeout) || started.elapsed() >= timeout {
                return FlushOutcome::TimedOut;
            }
        }
    }

    pub(crate) fn shutdown(&self, timeout: Duration) {
        let started = Instant::now();
        self.stop.store(true, Ordering::Release);
        self.wake();
        loop {
            if self.stopped.load(Ordering::Acquire) || !wait_tick(started, timeout) {
                break;
            }
        }
    }

    pub(crate) fn set_retention_days(&self, days: u32) {
        self.retention_days.store(days, Ordering::Relaxed);
    }

    pub(crate) fn set_gpu_backend(&self, backend: GpuBackend) -> Result<(), LogError> {
        if self.stopped.load(Ordering::Acquire) || self.stop.load(Ordering::Acquire) {
            return Err(LogError::Worker);
        }
        let (reply, receive) = mpsc::sync_channel(1);
        self.gpu_sender
            .try_send(GpuBackendRequest { backend, reply })
            .map_err(|_| LogError::Worker)?;
        self.wake();
        match receive.recv_timeout(CONTROL_TIMEOUT) {
            Ok(Ok(())) => Ok(()),
            Ok(Err(failure)) => Err(LogError::from(failure)),
            Err(_) => Err(LogError::Worker),
        }
    }

    pub(crate) fn maintenance(&self) -> Result<MaintenanceReport, LogError> {
        if self.stopped.load(Ordering::Acquire) || self.stop.load(Ordering::Acquire) {
            return Err(LogError::Worker);
        }
        let (reply, receive) = mpsc::sync_channel(1);
        self.maintenance_sender
            .try_send(reply)
            .map_err(|_| LogError::Worker)?;
        self.wake();
        receive
            .recv_timeout(CONTROL_TIMEOUT)
            .map_err(|_| LogError::Worker)
    }

    pub(crate) fn status(&self, run_id: &str) -> LogStatus {
        let status = lock(&self.status);
        LogStatus {
            run_id: run_id.to_owned(),
            dropped: counts(&self.dropped),
            write_failures: counts(&self.write_failures).into_iter().sum(),
            storage_failure: status.storage_failure.or(status.read_failure),
            bridge_degraded: self.bridge_degraded.load(Ordering::Relaxed),
            fallback_failed: status.fallback_failed,
            filter_source: *lock(&self.filter_source),
            latest_maintenance: status.latest_maintenance.clone(),
            file_sizes: status.file_sizes,
        }
    }

    pub(crate) fn set_bridge_degraded(&self) {
        self.bridge_degraded.store(true, Ordering::Relaxed);
    }

    pub(crate) fn filter_source(&self) -> FilterSource {
        *lock(&self.filter_source)
    }

    pub(crate) fn set_filter_source(&self, source: FilterSource) {
        *lock(&self.filter_source) = source;
    }

    pub(crate) fn set_read_failure(&self, failure: StorageFailure) {
        lock(&self.status).read_failure = Some(failure);
    }

    pub(crate) fn clear_read_failure(&self) {
        lock(&self.status).read_failure = None;
    }

    fn wake(&self) {
        if let Some(worker) = self.worker.get() {
            worker.unpark();
        }
    }

    fn take_batch(&self, batch: &mut Vec<QueuedRecord>) -> bool {
        let mut queues = lock(&self.queues);
        for _ in 0..BATCH_LIMIT {
            match queues.next() {
                Some(record) => batch.push(record),
                None => break,
            }
        }
        !queues.urgent.is_empty() || !queues.normal.is_empty()
    }

    fn complete(&self, batch: &[QueuedRecord], committed: bool) {
        if !committed && let Some(first) = batch.first() {
            if self.first_storage_failure.load(Ordering::Relaxed) == 0 {
                self.first_storage_failure
                    .store(first.sequence, Ordering::Relaxed);
            }
            for queued in batch {
                self.write_failures[level_number(queued.record.level) - 1]
                    .fetch_add(1, Ordering::Relaxed);
            }
        }
        if let Some(last) = batch.last() {
            self.completed.store(last.sequence, Ordering::Release);
        }
    }
}

fn wait_tick(started: Instant, timeout: Duration) -> bool {
    let remaining = timeout.saturating_sub(started.elapsed());
    if remaining.is_zero() {
        return false;
    }
    thread::sleep(remaining.min(POLL_INTERVAL));
    true
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn try_lock<T>(mutex: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    match mutex.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

pub(crate) struct WriterSettings {
    pub(crate) database_path: PathBuf,
    pub(crate) fallback_path: PathBuf,
    pub(crate) max_bytes: u64,
    pub(crate) fallback_bytes: u64,
    pub(crate) stderr: bool,
    pub(crate) run: RunInfo,
}

struct Worker<'a> {
    settings: WriterSettings,
    shared: &'a Shared,
    database: Option<database::Database>,
    next_reopen: Instant,
    next_capacity_check: Instant,
    pending_panic: Option<i64>,
    recorded_panic: bool,
    summarized_drops: [u64; 5],
    summarized_failures: [u64; 5],
}

struct MarkStopped<'a>(&'a Shared);

impl Drop for MarkStopped<'_> {
    fn drop(&mut self) {
        self.0.stop.store(true, Ordering::Release);
        self.0.stopped.store(true, Ordering::Release);
    }
}

pub(crate) fn spawn(shared: Arc<Shared>, settings: WriterSettings) -> Result<(), LogError> {
    let maintenance = lock(&shared.maintenance_receiver)
        .take()
        .ok_or(LogError::Worker)?;
    let gpu = lock(&shared.gpu_receiver).take().ok_or(LogError::Worker)?;
    let (ready, receive) = mpsc::sync_channel(0);
    thread::Builder::new()
        .name("logging-writer".to_owned())
        .spawn(move || {
            let _stopped = MarkStopped(&shared);
            if shared.worker.set(thread::current()).is_err() {
                return;
            }
            match Worker::new(&shared, settings) {
                Ok(mut worker) => {
                    if ready.send(Ok(())).is_ok() {
                        worker.run(&maintenance, &gpu);
                    }
                }
                Err(error) => {
                    if ready.send(Err(error)).is_err() {
                        shared.stop.store(true, Ordering::Release);
                    }
                }
            }
        })
        .map_err(|_| LogError::Worker)?;
    receive.recv().map_err(|_| LogError::Worker)?
}

impl<'a> Worker<'a> {
    fn new(shared: &'a Shared, settings: WriterSettings) -> Result<Self, LogError> {
        let now = Instant::now();
        let mut worker = Self {
            shared,
            settings,
            database: None,
            next_reopen: now,
            next_capacity_check: now,
            pending_panic: None,
            recorded_panic: false,
            summarized_drops: [0; 5],
            summarized_failures: [0; 5],
        };
        worker.reopen(now);
        if worker.database.is_none()
            && fallback::append(
                &worker.settings.fallback_path,
                &[],
                worker.settings.fallback_bytes,
            )
            .is_err()
        {
            let failure = lock(&worker.shared.status).storage_failure;
            return Err(failure.map_or(LogError::Directory, LogError::from));
        }
        worker.maintain(MaintenanceTrigger::Startup);
        Ok(worker)
    }

    fn run(&mut self, maintenance: &Receiver<MaintenanceReply>, gpu: &Receiver<GpuBackendRequest>) {
        let mut batch = Vec::with_capacity(BATCH_LIMIT);
        let mut next_heartbeat = Instant::now() + HEARTBEAT_INTERVAL;
        let mut next_maintenance = Instant::now() + MAINTENANCE_INTERVAL;
        loop {
            let now = Instant::now();
            let stop = self.shared.stop.load(Ordering::Acquire);
            self.reopen(now);
            let has_more = self.shared.take_batch(&mut batch);
            if !batch.is_empty() {
                let records: Vec<_> = batch.iter().map(|queued| queued.record.clone()).collect();
                let committed = self.write(&records);
                self.shared.complete(&batch, committed);
                batch.clear();
                if !self.shared.stop.load(Ordering::Acquire) {
                    self.check_capacity(now);
                }
            } else if stop {
                self.observe_panic(Some(now_micros()));
                self.summarize();
                break;
            }
            if self.shared.stop.load(Ordering::Acquire) {
                continue;
            }
            self.observe_panic(None);
            self.summarize();
            if now >= next_heartbeat {
                self.update_run(None);
                next_heartbeat = now + HEARTBEAT_INTERVAL;
            }
            if let Ok(reply) = maintenance.try_recv() {
                let report = self.maintain(MaintenanceTrigger::Manual);
                if reply.send(report).is_err() {
                    self.shared.wake();
                }
            }
            if let Ok(request) = gpu.try_recv() {
                let result = match &mut self.database {
                    Some(database) => {
                        let result = database.update_gpu_backend(
                            &self.settings.run.run_id,
                            request.backend.as_str(),
                        );
                        if result.is_ok() {
                            self.settings.run.gpu_backend =
                                Some(request.backend.as_str().to_owned());
                        }
                        result
                    }
                    None => Err(StorageFailure::Database),
                };
                if request.reply.send(result).is_err() {
                    self.shared.wake();
                }
            }
            if now >= next_maintenance {
                self.maintain(MaintenanceTrigger::Periodic);
                next_maintenance = now + MAINTENANCE_INTERVAL;
            }
            if !has_more {
                thread::park_timeout(BATCH_INTERVAL);
            }
        }
    }

    fn reopen(&mut self, now: Instant) {
        if self.database.is_some() || now < self.next_reopen {
            return;
        }
        self.next_reopen = now + REOPEN_INTERVAL;
        match database::open_writer(&self.settings.database_path).and_then(|mut database| {
            database.insert_run(&self.settings.run)?;
            Ok(database)
        }) {
            Ok(database) => {
                self.database = Some(database);
                let mut status = lock(&self.shared.status);
                status.storage_failure = None;
                status.fallback_failed = false;
                status.read_failure = None;
            }
            Err(failure) => self.mark_storage_failure(failure),
        }
    }

    fn mark_storage_failure(&mut self, failure: StorageFailure) {
        self.database = None;
        lock(&self.shared.status).storage_failure = Some(failure);
    }

    fn write(&mut self, records: &[Arc<LogRecord>]) -> bool {
        if self.settings.stderr && emit_stderr(records).is_err() {
            self.settings.stderr = false;
        }
        if let Some(database) = &mut self.database {
            match database.write_batch(records) {
                Ok(()) => return true,
                Err(failure) => self.mark_storage_failure(failure),
            }
        }
        let failed = fallback::append(
            &self.settings.fallback_path,
            records,
            self.settings.fallback_bytes,
        )
        .is_err();
        lock(&self.shared.status).fallback_failed = failed;
        if failed && writeln!(io::stderr().lock(), "logging: fallback write failed").is_err() {
            self.settings.stderr = false;
        }
        false
    }

    fn summarize(&mut self) {
        let dropped = counts(&self.shared.dropped);
        let failed = counts(&self.shared.write_failures);
        if (dropped == self.summarized_drops && failed == self.summarized_failures)
            || self.database.is_none()
        {
            return;
        }
        let record = Arc::new(LogRecord {
            id: None,
            time: SystemTime::now(),
            level: Level::WARN,
            target: "logging".to_owned(),
            message: "logging.delivery_losses".to_owned(),
            fields: ["error", "warn", "info", "debug", "trace"]
                .into_iter()
                .zip(dropped.into_iter().zip(failed))
                .zip(
                    self.summarized_drops
                        .into_iter()
                        .zip(self.summarized_failures),
                )
                .flat_map(
                    |((level, (dropped, failed)), (previous_drops, previous_failures))| {
                        [
                            (
                                format!("dropped_{level}"),
                                (dropped - previous_drops).to_string(),
                            ),
                            (
                                format!("write_failed_{level}"),
                                (failed - previous_failures).to_string(),
                            ),
                        ]
                    },
                )
                .collect(),
            spans: Vec::new(),
            run_id: self.settings.run.run_id.clone(),
            task_id: None,
            session_id: None,
            project_id: None,
        });
        if self.write(&[record]) {
            self.summarized_drops = dropped;
            self.summarized_failures = failed;
        }
    }

    fn observe_panic(&mut self, ended_at: Option<i64>) {
        let observation = match crash::take_observation() {
            Some(observation) if !self.recorded_panic => {
                self.recorded_panic = true;
                let observed = now_micros();
                self.pending_panic = Some(observed);
                Some((observed, observation))
            }
            _ => None,
        };
        if self.pending_panic.is_some() || ended_at.is_some() {
            self.update_run(ended_at);
        }
        if let Some((observed, observation)) = observation {
            self.record_panic(&observation);
            let directory = self
                .settings
                .database_path
                .parent()
                .unwrap_or_else(|| Path::new("."));
            if crash::write_report(directory, &self.settings.run, observed).is_err()
                && writeln!(io::stderr().lock(), "logging: panic report write failed").is_err()
            {
                self.settings.stderr = false;
            }
        }
    }

    fn record_panic(&mut self, observation: &crash::Observation) {
        let mut fields = vec![(
            "error.message".to_owned(),
            redact::sanitize_panic_message(&observation.message),
        )];
        if let Some(location) = observation
            .location
            .as_deref()
            .and_then(redact::sanitize_panic_location)
        {
            fields.push(("error.location".to_owned(), location));
        }
        let record = Arc::new(LogRecord {
            id: None,
            time: SystemTime::now(),
            level: Level::ERROR,
            target: "logging".to_owned(),
            message: "logging.panic_observed".to_owned(),
            fields,
            spans: Vec::new(),
            run_id: self.settings.run.run_id.clone(),
            task_id: None,
            session_id: None,
            project_id: None,
        });
        let failure = match &mut self.database {
            Some(database) => database.write_batch(std::slice::from_ref(&record)).err(),
            None => None,
        };
        if let Some(failure) = failure {
            self.mark_storage_failure(failure);
        }
    }

    fn update_run(&mut self, ended_at: Option<i64>) {
        if let Some(database) = &mut self.database {
            match database.update_run(
                &self.settings.run.run_id,
                now_micros(),
                ended_at,
                self.pending_panic,
            ) {
                Ok(()) => self.pending_panic = None,
                Err(failure) => self.mark_storage_failure(failure),
            }
        }
    }

    fn check_capacity(&mut self, now: Instant) {
        if self.database.is_none() || now < self.next_capacity_check {
            return;
        }
        match database::file_sizes(&self.settings.database_path) {
            Ok(sizes) => {
                lock(&self.shared.status).file_sizes = Some(sizes);
                if sizes.total() > self.settings.max_bytes {
                    self.maintain(MaintenanceTrigger::Capacity);
                    self.next_capacity_check = now + CAPACITY_RETRY_INTERVAL;
                }
            }
            Err(failure) => {
                lock(&self.shared.status).read_failure = Some(failure);
                self.maintain(MaintenanceTrigger::Capacity);
                self.next_capacity_check = now + CAPACITY_RETRY_INTERVAL;
            }
        }
    }

    fn maintain(&mut self, trigger: MaintenanceTrigger) -> MaintenanceReport {
        let report = if let Some(database) = &mut self.database {
            database.maintain(
                now_micros(),
                self.shared.retention_days.load(Ordering::Relaxed),
                self.settings.max_bytes,
                trigger,
                &self.settings.run.run_id,
            )
        } else {
            let sizes = database::file_sizes(&self.settings.database_path).ok();
            MaintenanceReport {
                trigger,
                elapsed: Duration::ZERO,
                expired_rows: 0,
                capacity_rows: 0,
                before: sizes,
                after: sizes,
                outcome: MaintenanceOutcome::Failed(
                    lock(&self.shared.status)
                        .storage_failure
                        .unwrap_or(StorageFailure::Database),
                ),
                still_over_threshold: sizes.map(|sizes| sizes.total() > self.settings.max_bytes),
                checkpoint_blocked: None,
                reclaimed_pages: 0,
            }
        };
        let mut status = lock(&self.shared.status);
        if let Some(sizes) = report.after {
            status.file_sizes = Some(sizes);
        }
        status.latest_maintenance = Some(report.clone());
        report
    }
}

fn counts(counters: &[AtomicU64; 5]) -> [u64; 5] {
    std::array::from_fn(|index| counters[index].load(Ordering::Relaxed))
}

fn emit_stderr(records: &[Arc<LogRecord>]) -> io::Result<()> {
    let mut output = io::stderr().lock();
    for record in records {
        writeln!(
            output,
            "{} {} {} {:?}",
            record.level, record.target, record.message, record.fields
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{MarkStopped, REOPEN_INTERVAL, Shared, Worker, WriterSettings, lock};
    use crate::contracts::{
        FlushOutcome, GpuBackend, LogError, LogQuery, LogRecord, RunInfo, now_micros,
    };
    use crate::crash;
    use crate::live::LiveBuffer;
    use std::error::Error;
    use std::process::{self, Command, Stdio};
    use std::sync::Arc;
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant, SystemTime};
    use std::{env, fs, io, panic};
    use tracing::Level;

    fn event(level: Level) -> Arc<LogRecord> {
        Arc::new(LogRecord {
            id: None,
            time: SystemTime::UNIX_EPOCH,
            level,
            target: "logging".to_owned(),
            message: "test event".to_owned(),
            fields: Vec::new(),
            spans: Vec::new(),
            run_id: "0123456789abcdef-fedcb98765432101".to_owned(),
            task_id: None,
            session_id: None,
            project_id: None,
        })
    }

    fn run(started_at: i64) -> RunInfo {
        RunInfo {
            run_id: "0123456789abcdef-fedcb98765432101".to_owned(),
            started_at,
            ended_at: None,
            heartbeat: Some(started_at),
            panic_observed_at: None,
            version: "1.0.0".to_owned(),
            os: env::consts::OS.to_owned(),
            arch: env::consts::ARCH.to_owned(),
            gpu_backend: None,
        }
    }

    #[test]
    fn each_queue_reserves_capacity_and_dequeue_preserves_acceptance_order() {
        let shared = Shared::new(7, 1, 1);
        shared.enqueue(event(Level::INFO));
        shared.enqueue(event(Level::DEBUG));
        shared.enqueue(event(Level::WARN));
        shared.enqueue(event(Level::ERROR));
        let mut batch = Vec::new();
        shared.take_batch(&mut batch);
        assert_eq!(
            batch
                .iter()
                .map(|queued| queued.record.level)
                .collect::<Vec<_>>(),
            [Level::INFO, Level::WARN],
        );
        assert_eq!(shared.status("test").dropped, [1, 0, 0, 1, 0]);
        shared.complete(&batch, true);
        assert_eq!(shared.flush(Duration::ZERO), FlushOutcome::Degraded);
        assert_eq!(shared.flush(Duration::ZERO), FlushOutcome::Degraded);
    }

    #[test]
    fn enqueue_keeps_records_during_brief_lock_contention() -> Result<(), Box<dyn Error>> {
        let shared = Shared::new(7, 1, 1);
        let (ready, held) = mpsc::sync_channel(0);
        thread::scope(|scope| {
            let queues = &shared.queues;
            scope.spawn(move || {
                let _held_queues = lock(queues);
                if ready.send(()).is_ok() {
                    thread::sleep(Duration::from_millis(20));
                }
            });
            held.recv()?;
            shared.enqueue(event(Level::DEBUG));
            shared.enqueue(event(Level::WARN));
            Ok::<(), mpsc::RecvError>(())
        })?;
        let mut batch = Vec::new();
        shared.take_batch(&mut batch);
        assert_eq!(
            batch
                .iter()
                .map(|queued| queued.record.level)
                .collect::<Vec<_>>(),
            [Level::DEBUG, Level::WARN],
        );
        assert_eq!(shared.status("test").dropped, [0; 5]);
        Ok(())
    }

    #[test]
    fn timed_out_controls_leave_records_eligible_for_commit() {
        let shared = Shared::new(7, 1, 1);
        shared.enqueue(event(Level::INFO));
        let held = lock(&shared.queues);
        let budget = Duration::from_millis(2);
        let started = Instant::now();
        assert_eq!(shared.flush(budget), FlushOutcome::TimedOut);
        assert!(started.elapsed() >= budget);
        drop(held);
        let mut batch = Vec::new();
        shared.take_batch(&mut batch);
        assert_eq!(shared.flush(Duration::ZERO), FlushOutcome::TimedOut);
        shared.complete(&batch, true);
        assert_eq!(shared.flush(Duration::ZERO), FlushOutcome::Written);
    }

    #[test]
    fn accepted_later_events_and_losses_do_not_delay_existing_barrier() -> Result<(), FlushOutcome>
    {
        let shared = Shared::new(7, 1, 1);
        let mut batch = Vec::new();
        shared.enqueue(event(Level::INFO));
        shared.take_batch(&mut batch);
        let started = Instant::now();
        let barrier = shared.establish_barrier(started, Duration::ZERO)?;
        shared.enqueue(event(Level::WARN));
        shared.enqueue(event(Level::ERROR));
        shared.complete(&batch, true);
        assert_eq!(
            shared.await_barrier(barrier, started, Duration::ZERO),
            FlushOutcome::Written
        );
        assert_eq!(shared.flush(Duration::ZERO), FlushOutcome::TimedOut);
        batch.clear();
        shared.take_batch(&mut batch);
        shared.complete(&batch, false);
        assert_eq!(shared.flush(Duration::ZERO), FlushOutcome::Degraded);
        assert_eq!(shared.status("test").write_failures, 1);
        Ok(())
    }

    #[test]
    fn unavailable_worker_cannot_acknowledge_flush_or_maintenance() {
        let shared = Shared::new(7, 1, 1);
        drop(MarkStopped(&shared));
        shared.enqueue(event(Level::INFO));
        let mut pending = Vec::new();
        shared.take_batch(&mut pending);
        assert!(pending.is_empty());
        assert_eq!(shared.status("test").dropped, [0, 0, 1, 0, 0]);
        assert_eq!(shared.flush(Duration::ZERO), FlushOutcome::Degraded);
        assert!(matches!(shared.maintenance(), Err(LogError::Worker)));
        assert!(matches!(
            shared.set_gpu_backend(GpuBackend::Metal),
            Err(LogError::Worker)
        ));
    }

    #[test]
    fn settled_barrier_keeps_its_outcome_when_worker_stops() -> Result<(), FlushOutcome> {
        let shared = Shared::new(7, 1, 1);
        shared.enqueue(event(Level::INFO));
        let started = Instant::now();
        let barrier = shared.establish_barrier(started, Duration::ZERO)?;
        let mut pending = Vec::new();
        shared.take_batch(&mut pending);
        shared.complete(&pending, true);
        drop(MarkStopped(&shared));
        assert_eq!(
            shared.await_barrier(barrier, started, Duration::ZERO),
            FlushOutcome::Written
        );
        Ok(())
    }

    #[test]
    fn shutdown_after_database_recovery_writes_final_loss_summary() -> Result<(), Box<dyn Error>> {
        let started_at = now_micros();
        let directory = env::temp_dir().canonicalize()?.join(format!(
            "openflow-logging-writer-{}-{started_at}",
            process::id()
        ));
        fs::create_dir(&directory)?;
        let path = directory.join("logs.db");
        fs::create_dir(&path)?;
        let fallback_path = directory.join("fallback.log");
        let shared = Shared::new(7, 1, 1);
        let mut worker = Worker::new(
            &shared,
            WriterSettings {
                database_path: path.clone(),
                fallback_path: fallback_path.clone(),
                max_bytes: 500_000_000,
                fallback_bytes: 8192,
                stderr: false,
                run: run(started_at),
            },
        )?;
        assert!(shared.status("test").storage_failure.is_some());
        shared.enqueue(event(Level::INFO));
        let mut pending = Vec::new();
        shared.take_batch(&mut pending);
        let record = &pending.first().ok_or("event was not queued")?.record;
        let committed = worker.write(std::slice::from_ref(record));
        assert!(!committed);
        shared.complete(&pending, committed);
        assert_eq!(shared.flush(Duration::ZERO), FlushOutcome::Degraded);
        assert!(fs::metadata(fallback_path)?.len() > 0);
        worker.pending_panic = Some(started_at);
        fs::remove_dir(path)?;

        worker.reopen(Instant::now() + REOPEN_INTERVAL);
        assert!(shared.status("test").storage_failure.is_none());
        shared.shutdown(Duration::ZERO);
        let (_maintenance, requests) = mpsc::sync_channel(1);
        let (_gpu, gpu_requests) = mpsc::sync_channel(1);
        worker.run(&requests, &gpu_requests);
        let database = worker.database.as_ref().ok_or("storage did not reopen")?;
        let run = database
            .previous_run("another-run")
            .map_err(LogError::from)?
            .ok_or("run was not recorded")?;
        assert!(run.ended_at.is_some());
        assert_eq!(run.panic_observed_at, Some(started_at));
        let page = database.query(&LogQuery::new()).map_err(LogError::from)?;
        let [summary] = page.records.as_slice() else {
            return Err("missing single loss summary".into());
        };
        assert_eq!(summary.message, "logging.delivery_losses");
        assert!(
            summary
                .fields
                .iter()
                .any(|(key, value)| key == "write_failed_info" && value == "1")
        );
        assert_eq!(shared.flush(Duration::ZERO), FlushOutcome::Degraded);
        drop(worker);
        fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    fn fallback_failure_marks_degraded_status_and_counts_write_loss() -> Result<(), Box<dyn Error>>
    {
        let started_at = now_micros();
        let directory = env::temp_dir().canonicalize()?.join(format!(
            "openflow-logging-fallback-failure-{}-{started_at}",
            process::id()
        ));
        fs::create_dir(&directory)?;
        let fallback_path = directory.join("fallback.log");
        let shared = Shared::new(7, 1, 1);
        let mut worker = Worker::new(
            &shared,
            WriterSettings {
                database_path: directory.join("logs.db"),
                fallback_path: fallback_path.clone(),
                max_bytes: 500_000_000,
                fallback_bytes: 8192,
                stderr: false,
                run: run(started_at),
            },
        )?;
        worker.database = None;
        if fallback_path.exists() {
            fs::remove_file(&fallback_path)?;
        }
        fs::create_dir(&fallback_path)?;
        shared.enqueue(event(Level::INFO));
        let mut batch = Vec::new();
        shared.take_batch(&mut batch);
        let record = &batch.first().ok_or("event was not queued")?.record;
        let committed = worker.write(std::slice::from_ref(record));
        assert!(!committed);
        shared.complete(&batch, committed);
        let status = shared.status("test");
        assert!(status.fallback_failed);
        assert_eq!(status.write_failures, 1);
        assert_eq!(shared.flush(Duration::ZERO), FlushOutcome::Degraded);
        fs::remove_dir(&fallback_path)?;
        drop(worker);
        fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    fn panic_observation_is_written_to_the_database() -> Result<(), Box<dyn Error>> {
        let started_at = now_micros();
        let directory = env::temp_dir().canonicalize()?.join(format!(
            "openflow-logging-panic-record-{}-{started_at}",
            process::id()
        ));
        fs::create_dir(&directory)?;
        let shared = Shared::new(7, 1, 1);
        let mut worker = Worker::new(
            &shared,
            WriterSettings {
                database_path: directory.join("logs.db"),
                fallback_path: directory.join("fallback.log"),
                max_bytes: 500_000_000,
                fallback_bytes: 8192,
                stderr: false,
                run: run(started_at),
            },
        )?;
        worker.record_panic(&crash::Observation {
            message: "assertion failed".to_owned(),
            location: Some("crates/ui/src/main.rs:12:9".to_owned()),
        });
        let database = worker.database.as_ref().ok_or("database missing")?;
        let page = database.query(&LogQuery::new()).map_err(LogError::from)?;
        let record = page.records().first().ok_or("panic record missing")?;
        assert_eq!(record.level(), Level::ERROR);
        assert_eq!(record.target(), "logging");
        assert_eq!(record.message(), "logging.panic_observed");
        assert!(
            record
                .fields()
                .iter()
                .any(|(key, value)| key == "error.message" && value == "assertion failed")
        );
        assert!(
            record.fields().iter().any(
                |(key, value)| key == "error.location" && value == "crates/ui/src/main.rs:12:9"
            )
        );
        drop(worker);
        fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    fn process_hook_observes_panics_while_log_locks_are_held() -> Result<(), Box<dyn Error>> {
        const CHILD: &str = "OPENFLOW_WRITER_PANIC_CHILD";
        const PAYLOAD: &str = "OPENFLOW_PRIVATE_PANIC_PAYLOAD";
        if std::env::var_os(CHILD).is_some() {
            crash::install_panic_hook();

            let writer = Shared::new(7, 1, 1);
            {
                let _queue = lock(&writer.queues);
                assert!(panic::catch_unwind(|| panic!("{PAYLOAD}")).is_err());
                let observation = crash::take_observation().ok_or("panic was not observed")?;
                assert_eq!(observation.message, PAYLOAD);
                assert!(
                    observation
                        .location
                        .as_deref()
                        .is_some_and(|location| location.contains("writer.rs:")),
                    "panic location was not recorded"
                );
            }

            let live = LiveBuffer::new(1);
            live.with_locked_ring(|| {
                assert!(panic::catch_unwind(|| panic!("{PAYLOAD}")).is_err());
                assert!(crash::take_observation().is_some());
            });

            let (ready, held) = mpsc::sync_channel(0);
            let (release, wait) = mpsc::sync_channel(0);
            let lock_owner = thread::spawn(move || {
                let _stderr = io::stderr().lock();
                if ready.send(()).is_ok() {
                    assert!(wait.recv().is_ok());
                }
            });
            held.recv()?;
            let panicked = panic::catch_unwind(|| panic!("{PAYLOAD}")).is_err();
            release.send(())?;
            assert!(lock_owner.join().is_ok());
            assert!(panicked);
            assert!(crash::take_observation().is_some());
        } else {
            let mut child = Command::new(std::env::current_exe()?)
                .args([
                    "--exact",
                    "writer::tests::process_hook_observes_panics_while_log_locks_are_held",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()?;
            let started = Instant::now();
            while child.try_wait()?.is_none() {
                if started.elapsed() >= Duration::from_secs(5) {
                    child.kill()?;
                    child.wait()?;
                    return Err("panic hook subprocess exceeded deadline".into());
                }
                thread::sleep(Duration::from_millis(5));
            }
            let output = child.wait_with_output()?;
            assert!(output.status.success());
            assert!(!String::from_utf8_lossy(&output.stderr).contains(PAYLOAD));
            assert!(!String::from_utf8_lossy(&output.stdout).contains(PAYLOAD));
        }
        Ok(())
    }
}
