use std::error::Error;
use std::fs::File;
use std::future::Future;
use std::io;
use std::io::Write;
use std::path::Path;
use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;

use types::CancellationToken;
use workspace::DirectoryCursor;
use workspace::DirectoryPageRequest;
use workspace::Workspace;
use workspace::WorkspacePath;
use workspace::WorkspaceRoot;

#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::process::Command;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::sync::Mutex;

type TestResult = Result<(), Box<dyn Error>>;

const ENTRY_COUNT: usize = 100_000;
const STALE_COUNT: usize = 1_000;
const LARGE_BYTES: u64 = 1 << 30;
const RANGE_BYTES: u64 = 4 * 1024;
const RUNS: usize = 5;
const PAGE_LIMIT: usize = 50;
const PAGE_SAMPLE: usize = 20;
const PAGE_TOTAL: usize = ENTRY_COUNT / PAGE_LIMIT;
const QUERY: &str = "f09999";
const QUERY_MATCHES: usize = 10;

#[cfg(any(target_os = "macos", target_os = "linux"))]
const CHILD_ENV: &str = "OPENFLOW_WORKSPACE_PERF_CHILD";
#[cfg(any(target_os = "macos", target_os = "linux"))]
static MEASUREMENT_LOCK: Mutex<()> = Mutex::new(());

#[tokio::test]
#[ignore = "performance measurement; run in release with --ignored"]
async fn measure_directory_listing() -> TestResult {
    run_measurement(
        "measure_directory_listing",
        measure_directory_listing_inner(),
    )
    .await
}

#[tokio::test]
#[ignore = "performance measurement; run in release with --ignored"]
async fn measure_range_read_in_large_file() -> TestResult {
    run_measurement(
        "measure_range_read_in_large_file",
        measure_range_read_in_large_file_inner(),
    )
    .await
}

#[tokio::test]
#[ignore = "performance measurement; run in release with --ignored"]
async fn measure_alias_lookup() -> TestResult {
    run_measurement("measure_alias_lookup", measure_alias_lookup_inner()).await
}

#[tokio::test]
#[ignore = "performance measurement; run in release with --ignored"]
async fn measure_paged_search() -> TestResult {
    run_measurement("measure_paged_search", measure_paged_search_inner()).await
}

#[tokio::test]
#[ignore = "performance measurement; run in release with --ignored"]
async fn measure_stale_cleanup() -> TestResult {
    run_measurement("measure_stale_cleanup", measure_stale_cleanup_inner()).await
}

async fn run_measurement(
    test_name: &str,
    measurement: impl Future<Output = TestResult>,
) -> TestResult {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        if !in_child() {
            return run_isolated(test_name);
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let _ = test_name;
    let result = measurement.await;
    #[cfg(target_os = "linux")]
    if result.is_ok() {
        eprintln!("peak_rss_kb={}", current_peak_rss_kb()?);
    }
    result
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn in_child() -> bool {
    std::env::var_os(CHILD_ENV).is_some()
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn run_isolated(test_name: &str) -> TestResult {
    let test_name = format!("performance::{test_name}");
    let _guard = MEASUREMENT_LOCK
        .lock()
        .map_err(|_| io::Error::other("measurement lock poisoned"))?;
    let executable = std::env::current_exe()?;
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = Command::new("/usr/bin/time");
        command.arg("-l").arg(executable);
        command
    };
    #[cfg(target_os = "linux")]
    let mut command = Command::new(executable);
    let output = command
        .args([
            "--exact",
            test_name.as_str(),
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD_ENV, "1")
        .output()?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        return Err(io::Error::other(format!("measurement child failed: {stderr}")).into());
    }
    let peak_kb = peak_rss_kb(&stderr)?;
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        if let Some(index) = line.find("name=") {
            println!("{} peak_rss_kb={peak_kb}", &line[index..]);
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn peak_rss_kb(stderr: &str) -> Result<u64, Box<dyn Error>> {
    let bytes = stderr
        .lines()
        .find(|line| line.contains("maximum resident set size"))
        .and_then(|line| line.split_whitespace().next())
        .and_then(|value| value.parse::<u64>().ok())
        .ok_or_else(|| io::Error::other("missing maximum resident set size"))?;
    Ok(bytes / 1024)
}

#[cfg(target_os = "linux")]
fn peak_rss_kb(stderr: &str) -> Result<u64, Box<dyn Error>> {
    stderr
        .lines()
        .find_map(|line| line.strip_prefix("peak_rss_kb="))
        .and_then(|value| value.trim().parse::<u64>().ok())
        .ok_or_else(|| io::Error::other("missing peak_rss_kb").into())
}

#[cfg(target_os = "linux")]
fn current_peak_rss_kb() -> Result<u64, Box<dyn Error>> {
    let status = std::fs::read_to_string("/proc/self/status")?;
    status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .and_then(|value| value.split_whitespace().next())
        .and_then(|value| value.parse::<u64>().ok())
        .ok_or_else(|| io::Error::other("missing VmHWM in /proc/self/status").into())
}

async fn measure_directory_listing_inner() -> TestResult {
    let directory = tempfile::tempdir()?;
    create_entry_files(directory.path(), ENTRY_COUNT)?;
    let workspace = open_workspace(directory.path()).await?;
    let entries = workspace_path("entries")?;

    let mut list_samples = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let started = Instant::now();
        let listed = workspace.list(&entries).await?;
        list_samples.push(started.elapsed().as_secs_f64() * 1000.0);
        std::hint::black_box(listed);
    }
    report("list", &mut list_samples)?;

    let target = workspace_path(&format!("entries/f{:06}", ENTRY_COUNT / 2))?;
    let cancel = CancellationToken::new();
    let mut read_samples = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let started = Instant::now();
        let content = workspace.read(&target, &cancel).await?;
        read_samples.push(started.elapsed().as_secs_f64() * 1000.0);
        std::hint::black_box(content);
    }
    report("exact_name_read", &mut read_samples)
}

async fn measure_range_read_in_large_file_inner() -> TestResult {
    let directory = tempfile::tempdir()?;
    let large = directory.path().join("large");
    std::fs::create_dir(&large)?;
    let file = File::create(large.join("sparse.bin"))?;
    file.set_len(LARGE_BYTES)?;
    drop(file);
    let workspace = open_workspace(directory.path()).await?;
    let target = workspace_path("large/sparse.bin")?;
    let cancel = CancellationToken::new();
    let start = LARGE_BYTES / 2;

    let mut samples = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let started = Instant::now();
        let bytes = workspace
            .read_range(&target, start..start + RANGE_BYTES, &cancel)
            .await?;
        samples.push(started.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(bytes.len(), usize::try_from(RANGE_BYTES)?);
    }
    report("read_range_4k", &mut samples)
}

async fn measure_alias_lookup_inner() -> TestResult {
    let directory = tempfile::tempdir()?;
    let probe = directory.path().join("CaseProbe");
    std::fs::write(&probe, b"x")?;
    if !directory.path().join("caseprobe").exists() {
        std::fs::remove_file(&probe)?;
        println!("name=alias_read skipped=case_sensitive_volume");
        return Ok(());
    }
    std::fs::remove_file(&probe)?;
    create_entry_files(directory.path(), ENTRY_COUNT)?;
    std::fs::write(directory.path().join("entries/AliasTarget.bin"), b"x")?;
    let workspace = open_workspace(directory.path()).await?;
    let target = workspace_path("entries/aliastarget.bin")?;
    let cancel = CancellationToken::new();

    let mut samples = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let started = Instant::now();
        let content = workspace.read(&target, &cancel).await?;
        samples.push(started.elapsed().as_secs_f64() * 1000.0);
        std::hint::black_box(content);
    }
    report("alias_read", &mut samples)
}

async fn measure_paged_search_inner() -> TestResult {
    let directory = tempfile::tempdir()?;
    create_entry_files(directory.path(), ENTRY_COUNT)?;
    let workspace = open_workspace(directory.path()).await?;
    let entries = workspace_path("entries")?;
    let cancel = CancellationToken::new();

    let mut page_samples = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let started = Instant::now();
        let count = walk_pages(&workspace, &entries, &cancel, None, PAGE_SAMPLE).await?;
        page_samples.push(started.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(count, PAGE_SAMPLE * PAGE_LIMIT);
    }
    report("list_page_20_pages", &mut page_samples)?;
    let sampled = median(&mut page_samples)?;
    let extrapolated = sampled * PAGE_TOTAL as f64 / PAGE_SAMPLE as f64;
    println!("name=list_page_100k_extrapolated median_ms={extrapolated:.3}");

    let mut query_samples = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let started = Instant::now();
        let count = walk_pages(&workspace, &entries, &cancel, Some(QUERY), PAGE_TOTAL).await?;
        query_samples.push(started.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(count, QUERY_MATCHES);
    }
    report("list_page_query", &mut query_samples)
}

async fn walk_pages(
    workspace: &Workspace,
    entries: &WorkspacePath,
    cancel: &CancellationToken,
    query: Option<&str>,
    pages: usize,
) -> Result<usize, Box<dyn Error>> {
    let mut cursor: Option<DirectoryCursor> = None;
    let mut count = 0_usize;
    for _ in 0..pages {
        let mut request = DirectoryPageRequest::new(PAGE_LIMIT);
        if let Some(query) = query {
            request = request.with_query(query);
        }
        if let Some(cursor) = &cursor {
            request = request.with_cursor(cursor.clone());
        }
        let page = workspace.list_page(entries, &request, cancel).await?;
        count += page.entries().len();
        match page.next() {
            Some(next) => cursor = Some(next.clone()),
            None => break,
        }
    }
    Ok(count)
}

async fn measure_stale_cleanup_inner() -> TestResult {
    let directory = tempfile::tempdir()?;
    let workspace = open_workspace(directory.path()).await?;
    let cancel = CancellationToken::new();

    let mut samples = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        create_stale_files(directory.path(), STALE_COUNT)?;
        let started = Instant::now();
        let removed = workspace
            .remove_stale_temporaries(Duration::from_secs(3_600), &cancel)
            .await?;
        samples.push(started.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(removed, u64::try_from(STALE_COUNT)?);
    }
    report("remove_stale_temporaries", &mut samples)
}

fn create_entry_files(directory: &Path, count: usize) -> TestResult {
    let entries = directory.join("entries");
    std::fs::create_dir(&entries)?;
    for index in 0..count {
        let mut file = File::create(entries.join(format!("f{index:06}")))?;
        file.write_all(b"x")?;
    }
    Ok(())
}

fn create_stale_files(directory: &Path, count: usize) -> TestResult {
    let stale = directory.join("stale");
    if !stale.is_dir() {
        std::fs::create_dir(&stale)?;
    }
    let old = SystemTime::now()
        .checked_sub(Duration::from_secs(172_800))
        .ok_or_else(|| io::Error::other("clock before unix epoch"))?;
    for index in 0..count {
        let name = format!(
            ".openflow-{:08x}-0000-4000-8000-{:012x}.tmp",
            index >> 20,
            index
        );
        let file = File::create(stale.join(name))?;
        file.set_times(std::fs::FileTimes::new().set_modified(old))?;
    }
    Ok(())
}

async fn open_workspace(directory: &Path) -> Result<Workspace, Box<dyn Error>> {
    Ok(Workspace::new(WorkspaceRoot::open(directory).await?))
}

fn workspace_path(text: &str) -> Result<WorkspacePath, Box<dyn Error>> {
    Ok(WorkspacePath::parse(text)?)
}

fn report(name: &str, samples: &mut [f64]) -> TestResult {
    let median = median(samples)?;
    println!("name={name} median_ms={median:.3}");
    Ok(())
}

fn median(samples: &mut [f64]) -> Result<f64, Box<dyn Error>> {
    samples.sort_by(f64::total_cmp);
    samples
        .get(samples.len() / 2)
        .copied()
        .ok_or_else(|| io::Error::other("no samples").into())
}
