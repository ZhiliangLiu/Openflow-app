use std::error::Error;
use std::fs::{self, DirBuilder};
use std::io;
#[cfg(unix)]
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use logging::{Level, LogConfig, LogEvents};

const CHILD_MODE: &str = "OPENFLOW_LOG_LOAD_MODE";
const CHILD_DIRECTORY: &str = "OPENFLOW_LOG_LOAD_DIRECTORY";
const TIMEOUT: Duration = Duration::from_secs(300);
const EVENT: &str = "logging.load";

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let mut builder = DirBuilder::new();
        #[cfg(unix)]
        builder.mode(0o700);
        loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "openflow-logging-load-{}-{number}",
                std::process::id()
            ));
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            eprintln!("test directory cleanup failed: {}", error.kind());
        }
    }
}

fn child(mode: &str, directory: &Path) -> io::Result<Child> {
    Command::new(std::env::current_exe()?)
        .args(["--exact", "load::subprocess", "--ignored", "--nocapture"])
        .env_remove("OPENFLOW_LOG")
        .env(CHILD_MODE, mode)
        .env(CHILD_DIRECTORY, directory)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

fn await_child(mode: &str, mut child: Child) -> Result<(), Box<dyn Error>> {
    let started = Instant::now();
    loop {
        if child.try_wait()?.is_some() {
            let output = child.wait_with_output()?;
            assert!(
                output.status.success(),
                "{} load subprocess failed: {:?}: {}",
                mode,
                output.stdout,
                String::from_utf8_lossy(&output.stderr)
            );
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                stdout.contains(&format!("profile={mode}")),
                "{} load subprocess produced no measurement: {}",
                mode,
                stdout
            );
            print!("{stdout}");
            return Ok(());
        }
        if started.elapsed() >= TIMEOUT {
            child.kill()?;
            child.wait()?;
            return Err(format!("{mode} load subprocess timed out").into());
        }
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
#[ignore = "load measurement; run with --ignored --test-threads=1"]
fn off_profile() -> Result<(), Box<dyn Error>> {
    let directory = TestDirectory::new()?;
    await_child("off", child("off", &directory.0)?)
}

#[test]
#[ignore = "load measurement; run with --ignored --test-threads=1"]
fn steady_profile() -> Result<(), Box<dyn Error>> {
    let directory = TestDirectory::new()?;
    await_child("steady", child("steady", &directory.0)?)
}

#[test]
#[ignore = "load measurement; run with --ignored --test-threads=1"]
fn saturated_profile() -> Result<(), Box<dyn Error>> {
    let directory = TestDirectory::new()?;
    await_child("saturated", child("saturated", &directory.0)?)
}

#[test]
#[ignore = "load measurement; run with --ignored --test-threads=1"]
fn blocked_profile() -> Result<(), Box<dyn Error>> {
    let directory = TestDirectory::new()?;
    await_child("blocked", child("blocked", &directory.0)?)
}

fn emit(count: usize, interval: Option<Duration>, latencies: &mut Vec<Duration>) {
    for index in 0..count {
        let started = Instant::now();
        logging::info!(target: "logging", count = index as u64, message = EVENT);
        latencies.push(started.elapsed());
        if let Some(interval) = interval {
            thread::sleep(interval);
        }
    }
}

fn percentile(sorted: &[Duration], percent: usize) -> Duration {
    let rank = sorted
        .len()
        .saturating_mul(percent)
        .div_ceil(100)
        .saturating_sub(1);
    sorted.get(rank).copied().unwrap_or_default()
}

fn hold_write_lock(path: PathBuf, ready: mpsc::SyncSender<()>) -> Result<(), String> {
    let connection = rusqlite::Connection::open(&path).map_err(|error| error.to_string())?;
    connection
        .busy_timeout(Duration::ZERO)
        .map_err(|error| error.to_string())?;
    connection
        .execute_batch("BEGIN IMMEDIATE")
        .map_err(|error| error.to_string())?;
    ready.send(()).map_err(|error| error.to_string())?;
    thread::sleep(Duration::from_secs(5));
    connection
        .execute_batch("COMMIT")
        .map_err(|error| error.to_string())
}

#[test]
#[ignore = "load measurement; run with --ignored --test-threads=1"]
fn subprocess() -> Result<(), Box<dyn Error>> {
    let Ok(mode) = std::env::var(CHILD_MODE) else {
        return Ok(());
    };
    let directory =
        PathBuf::from(std::env::var_os(CHILD_DIRECTORY).ok_or("missing child directory")?);
    let mut config = LogConfig::new(&directory, "1.2.3")
        .with_stderr(false)
        .with_events(LogEvents::new(&[EVENT]));
    if mode == "off" {
        config = config.with_filter("error");
    }
    let (handle, guard) = logging::init(config)?;
    let count = match mode.as_str() {
        "off" => 1_000_000,
        "steady" | "blocked" => 200_000,
        "saturated" => 2_000_000,
        _ => return Err("unknown child mode".into()),
    };
    let mut latencies = Vec::with_capacity(count);
    if mode == "blocked" {
        let path = handle.database_path().to_path_buf();
        let (ready, held) = mpsc::sync_channel(0);
        let blocker = thread::spawn(move || hold_write_lock(path, ready));
        held.recv()?;
        emit(count, None, &mut latencies);
        blocker.join().map_err(|_| "lock holder panicked")??;
    } else {
        let interval = (mode == "steady").then(|| Duration::from_micros(50));
        emit(count, interval, &mut latencies);
    }
    let flush_started = Instant::now();
    let flush = handle.flush(Duration::from_secs(10));
    let flush_elapsed = flush_started.elapsed();
    let status = handle.status();
    let guard_started = Instant::now();
    drop(guard);
    let guard_elapsed = guard_started.elapsed();
    latencies.sort_unstable();
    println!(
        "profile={mode} calls={count} p50_us={:.3} p99_us={:.3} max_us={:.3} \
         dropped_error={} dropped_warn={} dropped_info={} dropped_debug={} dropped_trace={} \
         write_failures={} flush={flush:?} flush_ms={:.3} guard_drop_ms={:.3}",
        percentile(&latencies, 50).as_secs_f64() * 1_000_000.0,
        percentile(&latencies, 99).as_secs_f64() * 1_000_000.0,
        latencies.last().copied().unwrap_or_default().as_secs_f64() * 1_000_000.0,
        status.dropped(Level::ERROR),
        status.dropped(Level::WARN),
        status.dropped(Level::INFO),
        status.dropped(Level::DEBUG),
        status.dropped(Level::TRACE),
        status.write_failures(),
        flush_elapsed.as_secs_f64() * 1000.0,
        guard_elapsed.as_secs_f64() * 1000.0,
    );
    Ok(())
}
