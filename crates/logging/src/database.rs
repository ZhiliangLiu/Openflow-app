use std::collections::HashMap;
use std::fs::{self, DirBuilder, File, Metadata, OpenOptions, TryLockError};
use std::io::{self, ErrorKind};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
#[cfg(windows)]
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rusqlite::types::{Type, Value};
use rusqlite::{
    Connection, ErrorCode, OpenFlags, OptionalExtension, Row, params, params_from_iter,
};

use crate::contracts::{
    ExportRange, FileSizes, IssueCount, LogPage, LogQuery, LogRecord, LogSummary,
    MaintenanceOutcome, MaintenanceReport, MaintenanceTrigger, RunInfo, SlowOperationSummary,
    StorageFailure, level_number, micros_to_time, now_micros, number_level, time_to_micros,
};

const SCHEMA_VERSION: i64 = 1;
const APPLICATION_ID: i64 = 0x4f46_4c47;
const BUSY_TIMEOUT: Duration = Duration::from_millis(100);
const MAINTENANCE_TIME: Duration = Duration::from_millis(500);
const MAINTENANCE_BATCHES: u8 = 8;
const EXPIRATION_BATCH: usize = 5000;
const CAPACITY_BATCH: usize = 128;
const SUMMARY_SCAN_LIMIT: usize = 5000;
const RECOVERY_FILES: [&str; 4] = ["-wal", "-shm", "-journal", ""];
const LEASE_FILE: &str = "logs.recovery-lock";
const PENDING_FILE: &str = "logs.recovery-pending";
const MAINTENANCE_FILE: &str = "logs.maintenance-lock";
#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

const SCHEMA: &str = "
CREATE TABLE runs (
    run_id TEXT PRIMARY KEY,
    started_at INTEGER NOT NULL,
    ended_at INTEGER,
    heartbeat INTEGER,
    panic_observed_at INTEGER,
    version TEXT NOT NULL,
    os TEXT NOT NULL,
    arch TEXT NOT NULL,
    gpu_backend TEXT
);
CREATE TABLE logs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ts INTEGER NOT NULL,
    level INTEGER NOT NULL CHECK (level BETWEEN 1 AND 5),
    target TEXT NOT NULL,
    message TEXT NOT NULL,
    fields TEXT NOT NULL,
    spans TEXT NOT NULL,
    run_id TEXT NOT NULL REFERENCES runs(run_id),
    task_id TEXT,
    session_id TEXT,
    project_id TEXT
);
CREATE INDEX logs_oldest ON logs(ts, id);
CREATE INDEX logs_run_time ON logs(run_id, ts);
CREATE INDEX logs_run_id_id ON logs(run_id, id);
CREATE INDEX runs_started ON runs(started_at, run_id);
";

pub(crate) struct Database {
    connection: Connection,
    path: PathBuf,
    _lease: File,
}

fn query_conditions(query: &LogQuery) -> (Vec<String>, Vec<Value>) {
    let mut conditions = Vec::new();
    let mut values = Vec::new();
    if let Some(from) = query.from {
        conditions.push("ts >= ?".to_owned());
        values.push(Value::Integer(time_to_micros(from)));
    }
    if let Some(to) = query.to {
        conditions.push("ts <= ?".to_owned());
        values.push(Value::Integer(time_to_micros(to)));
    }
    conditions.push("level <= ?".to_owned());
    values.push(Value::Integer(level_number(query.min_level) as i64));
    if !query.targets.is_empty() {
        conditions.push(format!(
            "target IN ({})",
            vec!["?"; query.targets.len()].join(", ")
        ));
        values.extend(query.targets.iter().cloned().map(Value::Text));
    }
    for (column, value) in [
        ("task_id", &query.task_id),
        ("session_id", &query.session_id),
        ("project_id", &query.project_id),
        ("run_id", &query.run_id),
    ] {
        if let Some(value) = value {
            conditions.push(format!("{column} = ?"));
            values.push(Value::Text(value.clone()));
        }
    }
    if let Some(text) = &query.text {
        conditions.push("(message LIKE ? ESCAPE '\\' OR fields LIKE ? ESCAPE '\\')".to_owned());
        let pattern = format!("%{}%", escape_like(text));
        values.push(Value::Text(pattern.clone()));
        values.push(Value::Text(pattern));
    }
    if let Some(to_id) = query.to_id {
        conditions.push("id <= ?".to_owned());
        values.push(Value::Integer(to_id));
    }
    if let Some(cursor) = query.cursor {
        let operator = if query.newest_first { "<" } else { ">" };
        conditions.push(format!("id {operator} ?"));
        values.push(Value::Integer(cursor));
    }
    (conditions, values)
}

fn sqlite_failure(error: rusqlite::Error) -> StorageFailure {
    match error.sqlite_error_code() {
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => StorageFailure::Corrupt,
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => StorageFailure::Busy,
        Some(ErrorCode::PermissionDenied | ErrorCode::ReadOnly) => StorageFailure::Permission,
        Some(ErrorCode::DiskFull) => StorageFailure::Full,
        _ => StorageFailure::Database,
    }
}

fn io_failure(error: io::Error) -> StorageFailure {
    match error.kind() {
        ErrorKind::PermissionDenied => StorageFailure::Permission,
        ErrorKind::StorageFull => StorageFailure::Full,
        ErrorKind::WouldBlock => StorageFailure::Busy,
        _ => StorageFailure::Directory,
    }
}

fn lock_failure(error: TryLockError) -> StorageFailure {
    match error {
        TryLockError::WouldBlock => StorageFailure::Busy,
        TryLockError::Error(error) => io_failure(error),
    }
}

fn optional_metadata(path: &Path) -> Result<Option<Metadata>, StorageFailure> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {
            #[cfg(unix)]
            if metadata.nlink() != 1 {
                return Err(StorageFailure::Directory);
            }
            Ok(Some(metadata))
        }
        Ok(_) => Err(StorageFailure::Directory),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io_failure(error)),
    }
}

fn private_file_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    #[cfg(unix)]
    options.mode(0o600);
    #[cfg(windows)]
    options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    options
}

fn lock_file(path: &Path) -> Result<File, StorageFailure> {
    optional_metadata(path)?;
    let file = private_file_options()
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(io_failure)?;
    let opened = file.metadata().map_err(io_failure)?;
    let current = optional_metadata(path)?.ok_or(StorageFailure::Directory)?;
    if !opened.is_file() || !current.is_file() {
        return Err(StorageFailure::Directory);
    }
    #[cfg(unix)]
    if opened.nlink() != 1 || (opened.dev(), opened.ino()) != (current.dev(), current.ino()) {
        return Err(StorageFailure::Directory);
    }
    Ok(file)
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn check_files(path: &Path) -> Result<Option<Metadata>, StorageFailure> {
    if optional_metadata(&path.with_file_name(PENDING_FILE))
        .map_err(|_| StorageFailure::Isolation)?
        .is_some()
    {
        return Err(StorageFailure::Isolation);
    }
    for suffix in ["-wal", "-shm", "-journal"] {
        optional_metadata(&sidecar(path, suffix))?;
    }
    optional_metadata(path)
}

fn connect(path: &Path, writable: bool) -> Result<Connection, StorageFailure> {
    let mode = if writable {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let connection = Connection::open_with_flags(path, mode | OpenFlags::SQLITE_OPEN_NOFOLLOW)
        .map_err(sqlite_failure)?;
    connection
        .busy_timeout(BUSY_TIMEOUT)
        .map_err(sqlite_failure)?;
    Ok(connection)
}

fn version(connection: &Connection) -> Result<i64, StorageFailure> {
    let version = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(sqlite_failure)?;
    if version <= SCHEMA_VERSION {
        Ok(version)
    } else {
        Err(StorageFailure::FutureSchema)
    }
}

fn application_id(connection: &Connection) -> Result<i64, StorageFailure> {
    connection
        .pragma_query_value(None, "application_id", |row| row.get(0))
        .map_err(sqlite_failure)
}

fn check_application_id(connection: &Connection) -> Result<(), StorageFailure> {
    if application_id(connection)? == APPLICATION_ID {
        Ok(())
    } else {
        Err(StorageFailure::Database)
    }
}

fn connect_versioned(path: &Path, writable: bool) -> Result<Option<Connection>, StorageFailure> {
    if check_files(path)?.is_none() {
        return Ok(None);
    }
    let reader = connect(path, false)?;
    if version(&reader)? != SCHEMA_VERSION {
        return Ok(None);
    }
    check_application_id(&reader)?;
    let connection = if writable {
        drop(reader);
        let connection = connect(path, true)?;
        configure_wal(&connection)?;
        connection
            .execute_batch("PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;")
            .map_err(sqlite_failure)?;
        ensure_indexes(&connection)?;
        connection
    } else {
        reader
    };
    Ok(Some(connection))
}

fn ensure_indexes(connection: &Connection) -> Result<(), StorageFailure> {
    connection
        .execute_batch("CREATE INDEX IF NOT EXISTS logs_run_id_id ON logs(run_id, id);")
        .map_err(sqlite_failure)
}

fn open_versioned(
    path: &Path,
    lease: File,
    writable: bool,
) -> Result<Option<Database>, StorageFailure> {
    match connect_versioned(path, writable) {
        Ok(Some(connection)) => Ok(Some(Database {
            connection,
            path: path.to_owned(),
            _lease: lease,
        })),
        result => {
            lease.unlock().map_err(io_failure)?;
            result.map(|_| None)
        }
    }
}

pub(crate) fn open_reader(path: &Path) -> Result<Database, StorageFailure> {
    let lease = lock_file(&path.with_file_name(LEASE_FILE))?;
    lease.try_lock_shared().map_err(lock_failure)?;
    open_versioned(path, lease, false)?.ok_or(StorageFailure::Database)
}

pub(crate) fn open_writer(path: &Path) -> Result<Database, StorageFailure> {
    let lease = lock_file(&path.with_file_name(LEASE_FILE))?;
    lease.try_lock_shared().map_err(lock_failure)?;
    match open_versioned(path, lease, true) {
        Ok(Some(database)) => return Ok(database),
        Ok(None) | Err(StorageFailure::Corrupt) => {}
        Err(error) => return Err(error),
    }

    let exclusive = lock_file(&path.with_file_name(LEASE_FILE))?;
    exclusive.try_lock().map_err(lock_failure)?;
    let initialized = initialize_or_recover(path);
    exclusive.unlock().map_err(io_failure)?;
    initialized?;
    drop(exclusive);

    let lease = lock_file(&path.with_file_name(LEASE_FILE))?;
    lease.try_lock_shared().map_err(lock_failure)?;
    open_versioned(path, lease, true)?.ok_or(StorageFailure::Database)
}

fn initialize_or_recover(path: &Path) -> Result<(), StorageFailure> {
    if check_files(path)?.is_some() {
        match schema_needs_initialization(path) {
            Ok(false) => return Ok(()),
            Ok(true) => {}
            Err(StorageFailure::Corrupt) => quarantine(path)?,
            Err(error) => return Err(error),
        }
    }

    if optional_metadata(path)?.is_none() {
        for suffix in ["-wal", "-shm", "-journal"] {
            if optional_metadata(&sidecar(path, suffix))?.is_some() {
                return Err(StorageFailure::Isolation);
            }
        }
        private_file_options()
            .create_new(true)
            .open(path)
            .map_err(io_failure)?;
    }

    let mut connection = connect(path, true)?;
    connection
        .pragma_update(None, "auto_vacuum", "INCREMENTAL")
        .map_err(sqlite_failure)?;
    let auto_vacuum: i64 = connection
        .pragma_query_value(None, "auto_vacuum", |row| row.get(0))
        .map_err(sqlite_failure)?;
    if auto_vacuum != 2 {
        return Err(StorageFailure::Database);
    }
    configure_wal(&connection)?;
    connection
        .pragma_update(None, "synchronous", "NORMAL")
        .map_err(sqlite_failure)?;
    let transaction = connection.transaction().map_err(sqlite_failure)?;
    transaction.execute_batch(SCHEMA).map_err(sqlite_failure)?;
    transaction
        .pragma_update(None, "application_id", APPLICATION_ID)
        .map_err(sqlite_failure)?;
    transaction
        .pragma_update(None, "user_version", SCHEMA_VERSION)
        .map_err(sqlite_failure)?;
    transaction.commit().map_err(sqlite_failure)
}

fn schema_needs_initialization(path: &Path) -> Result<bool, StorageFailure> {
    let connection = connect(path, false)?;
    match version(&connection)? {
        SCHEMA_VERSION => check_application_id(&connection).map(|()| false),
        0 => {
            if application_id(&connection)? != 0 {
                return Err(StorageFailure::Database);
            }
            let empty = connection
                .query_row(
                    "SELECT NOT EXISTS (SELECT 1 FROM sqlite_schema)",
                    [],
                    |row| row.get(0),
                )
                .map_err(sqlite_failure)?;
            if empty {
                Ok(true)
            } else {
                Err(StorageFailure::Database)
            }
        }
        _ => Err(StorageFailure::Database),
    }
}

fn configure_wal(connection: &Connection) -> Result<(), StorageFailure> {
    let journal: String = connection
        .query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))
        .map_err(sqlite_failure)?;
    if journal == "wal" {
        Ok(())
    } else {
        Err(StorageFailure::Database)
    }
}

fn quarantine(path: &Path) -> Result<(), StorageFailure> {
    quarantine_with(path, |source, target| fs::rename(source, target))
}

fn quarantine_with(
    path: &Path,
    mut rename: impl FnMut(&Path, &Path) -> io::Result<()>,
) -> Result<(), StorageFailure> {
    let destination = path.with_file_name(format!(
        "logs.corrupt-{}-{}",
        now_micros(),
        std::process::id()
    ));
    let builder = DirBuilder::new();
    #[cfg(unix)]
    let builder = {
        let mut builder = builder;
        builder.mode(0o700);
        builder
    };
    builder
        .create(&destination)
        .map_err(|_| StorageFailure::Isolation)?;
    let pending = path.with_file_name(PENDING_FILE);
    private_file_options()
        .create_new(true)
        .open(&pending)
        .and_then(|file| file.sync_all())
        .map_err(|_| StorageFailure::Isolation)?;
    for suffix in RECOVERY_FILES {
        let source = sidecar(path, suffix);
        if optional_metadata(&source)
            .map_err(|_| StorageFailure::Isolation)?
            .is_some()
        {
            let name = source.file_name().ok_or(StorageFailure::Isolation)?;
            rename(&source, &destination.join(name)).map_err(|_| StorageFailure::Isolation)?;
        }
    }
    rename(&pending, &destination.join("isolation-complete")).map_err(|_| StorageFailure::Isolation)
}

pub(crate) fn file_sizes(path: &Path) -> Result<FileSizes, StorageFailure> {
    Ok(FileSizes {
        database: optional_metadata(path)?
            .ok_or(StorageFailure::Database)?
            .len(),
        wal: optional_metadata(&sidecar(path, "-wal"))?.map_or(0, |metadata| metadata.len()),
    })
}

fn json_column<T: serde::de::DeserializeOwned>(
    row: &Row<'_>,
    position: usize,
) -> rusqlite::Result<T> {
    let json: String = row.get(position)?;
    serde_json::from_str(&json).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(position, Type::Text, Box::new(error))
    })
}

fn extract_duration_ms(fields: &[(String, String)]) -> Option<u64> {
    let mut best: Option<u64> = None;
    for (key, value) in fields {
        if !matches!(
            key.as_str(),
            "duration_ms" | "elapsed_ms" | "ttft_ms" | "max_ms"
        ) {
            continue;
        }
        let parsed = value.parse::<u64>().ok().or_else(|| {
            value
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v >= 0.0)
                .map(|v| v.round() as u64)
        });
        if let Some(ms) = parsed {
            best = Some(best.map_or(ms, |current| current.max(ms)));
        }
    }
    best
}

fn row_record(row: &Row<'_>) -> rusqlite::Result<LogRecord> {
    let level = row.get::<_, i64>(2)?;
    Ok(LogRecord {
        id: Some(row.get(0)?),
        time: micros_to_time(row.get(1)?),
        level: usize::try_from(level)
            .ok()
            .and_then(number_level)
            .ok_or(rusqlite::Error::IntegralValueOutOfRange(2, level))?,
        target: row.get(3)?,
        message: row.get(4)?,
        fields: json_column(row, 5)?,
        spans: json_column(row, 6)?,
        run_id: row.get(7)?,
        task_id: row.get(8)?,
        session_id: row.get(9)?,
        project_id: row.get(10)?,
    })
}

fn row_run(row: &Row<'_>) -> rusqlite::Result<RunInfo> {
    Ok(RunInfo {
        run_id: row.get(0)?,
        started_at: row.get(1)?,
        ended_at: row.get(2)?,
        heartbeat: row.get(3)?,
        panic_observed_at: row.get(4)?,
        version: row.get(5)?,
        os: row.get(6)?,
        arch: row.get(7)?,
        gpu_backend: row.get(8)?,
    })
}

fn escape_like(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

impl Database {
    pub(crate) fn insert_run(&mut self, run: &RunInfo) -> Result<(), StorageFailure> {
        let inserted = self
            .connection
            .execute(
                "INSERT INTO runs (run_id, started_at, ended_at, heartbeat,
                    panic_observed_at, version, os, arch, gpu_backend)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(run_id) DO NOTHING",
                params![
                    run.run_id,
                    run.started_at,
                    run.ended_at,
                    run.heartbeat,
                    run.panic_observed_at,
                    run.version,
                    run.os,
                    run.arch,
                    run.gpu_backend,
                ],
            )
            .map_err(sqlite_failure)?;
        if inserted == 1 {
            return Ok(());
        }
        let same_run = self
            .connection
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM runs WHERE run_id = ?1 AND started_at = ?2
                AND version = ?3 AND os = ?4 AND arch = ?5)",
                params![run.run_id, run.started_at, run.version, run.os, run.arch],
                |row| row.get(0),
            )
            .map_err(sqlite_failure)?;
        if same_run {
            Ok(())
        } else {
            Err(StorageFailure::Database)
        }
    }

    pub(crate) fn update_run(
        &mut self,
        run_id: &str,
        heartbeat: i64,
        ended_at: Option<i64>,
        panic_observed_at: Option<i64>,
    ) -> Result<(), StorageFailure> {
        let changed = self
            .connection
            .execute(
                "UPDATE runs SET heartbeat = ?2, ended_at = COALESCE(?3, ended_at),
                    panic_observed_at = COALESCE(panic_observed_at, ?4)
                 WHERE run_id = ?1",
                params![run_id, heartbeat, ended_at, panic_observed_at],
            )
            .map_err(sqlite_failure)?;
        if changed == 1 {
            Ok(())
        } else {
            Err(StorageFailure::Database)
        }
    }

    pub(crate) fn write_batch(&mut self, records: &[Arc<LogRecord>]) -> Result<(), StorageFailure> {
        let transaction = self.connection.transaction().map_err(sqlite_failure)?;
        {
            let mut insert = transaction
                .prepare(
                    "INSERT INTO logs (ts, level, target, message, fields, spans,
                        run_id, task_id, session_id, project_id)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                )
                .map_err(sqlite_failure)?;
            for record in records {
                let fields =
                    serde_json::to_string(&record.fields).map_err(|_| StorageFailure::Database)?;
                let spans =
                    serde_json::to_string(&record.spans).map_err(|_| StorageFailure::Database)?;
                insert
                    .execute(params![
                        time_to_micros(record.time),
                        level_number(record.level) as i64,
                        record.target,
                        record.message,
                        fields,
                        spans,
                        record.run_id,
                        record.task_id,
                        record.session_id,
                        record.project_id,
                    ])
                    .map_err(sqlite_failure)?;
            }
        }
        transaction.commit().map_err(sqlite_failure)
    }

    pub(crate) fn query(&self, query: &LogQuery) -> Result<LogPage, StorageFailure> {
        let (conditions, mut values) = query_conditions(query);
        let order = if query.newest_first { "DESC" } else { "ASC" };
        let limit = query.limit.clamp(1, 1000) as usize;
        values.push(Value::Integer((limit + 1) as i64));
        let sql = format!(
            "SELECT id, ts, level, target, message, fields, spans, run_id, task_id,
                session_id, project_id FROM logs WHERE {} ORDER BY id {order} LIMIT ?",
            conditions.join(" AND ")
        );
        let mut statement = self.connection.prepare(&sql).map_err(sqlite_failure)?;
        let rows = statement
            .query_map(params_from_iter(&values), row_record)
            .map_err(sqlite_failure)?;
        let mut records = rows
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(sqlite_failure)?;
        let next_cursor = if records.len() > limit {
            records.truncate(limit);
            records.last().and_then(|record| record.id)
        } else {
            None
        };
        Ok(LogPage {
            records,
            next_cursor,
        })
    }

    pub(crate) fn count(&self, query: &LogQuery) -> Result<u64, StorageFailure> {
        let (conditions, values) = query_conditions(query);
        let sql = format!(
            "SELECT COUNT(*) FROM logs WHERE {}",
            conditions.join(" AND ")
        );
        self.connection
            .query_row(&sql, params_from_iter(&values), |row| row.get::<_, i64>(0))
            .map(|count| count as u64)
            .map_err(sqlite_failure)
    }

    pub(crate) fn summarize(
        &self,
        query: &LogQuery,
        slow_threshold_ms: u64,
    ) -> Result<LogSummary, StorageFailure> {
        let mut unpaged = query.clone();
        unpaged.to_id = None;
        unpaged.cursor = None;
        let (conditions, mut values) = query_conditions(&unpaged);
        let where_clause = conditions.join(" AND ");
        let counts_sql =
            format!("SELECT level, COUNT(*) FROM logs WHERE {where_clause} GROUP BY level");
        let mut counts_stmt = self
            .connection
            .prepare(&counts_sql)
            .map_err(sqlite_failure)?;
        let count_rows = counts_stmt
            .query_map(params_from_iter(&values), |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
            })
            .map_err(sqlite_failure)?;
        let mut summary = LogSummary::default();
        for row in count_rows {
            let (level, count) = row.map_err(sqlite_failure)?;
            let count = count.max(0) as u64;
            summary.total_records = summary.total_records.saturating_add(count);
            if level == 1 {
                summary.error_count = summary.error_count.saturating_add(count);
            } else if level == 2 {
                summary.warn_count = summary.warn_count.saturating_add(count);
            }
        }
        values.push(Value::Integer(SUMMARY_SCAN_LIMIT as i64));
        let scan_sql = format!(
            "SELECT level, target, message, fields FROM logs WHERE {where_clause} ORDER BY id DESC LIMIT ?"
        );
        let mut scan_stmt = self.connection.prepare(&scan_sql).map_err(sqlite_failure)?;
        let scan_rows = scan_stmt
            .query_map(params_from_iter(&values), |row| {
                let fields: Vec<(String, String)> = json_column(row, 3)?;
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    fields,
                ))
            })
            .map_err(sqlite_failure)?;
        let mut issue_counts: HashMap<String, u64> = HashMap::new();
        let mut slow_ops: HashMap<(String, String), (u64, u64)> = HashMap::new();
        for row in scan_rows {
            let (level, target, message, fields) = row.map_err(sqlite_failure)?;
            if level == 1 || level == 2 {
                let error_code = fields
                    .iter()
                    .find(|(key, _)| key == "error.code")
                    .map(|(_, value)| value.as_str())
                    .filter(|value| !value.is_empty());
                if let Some(code) = error_code {
                    *issue_counts.entry(code.to_owned()).or_insert(0) += 1;
                } else if level == 1 && !message.is_empty() {
                    *issue_counts.entry(message.clone()).or_insert(0) += 1;
                }
            }
            if let Some(duration_ms) = extract_duration_ms(&fields) {
                summary.max_duration_ms = Some(
                    summary
                        .max_duration_ms
                        .map_or(duration_ms, |current| current.max(duration_ms)),
                );
                if duration_ms >= slow_threshold_ms {
                    summary.slow_count = summary.slow_count.saturating_add(1);
                    let entry = slow_ops.entry((target, message)).or_insert((0, 0));
                    entry.0 = entry.0.saturating_add(1);
                    entry.1 = entry.1.max(duration_ms);
                }
            }
        }
        summary.sampled = summary.total_records > SUMMARY_SCAN_LIMIT as u64;
        let mut top_errors = issue_counts
            .into_iter()
            .map(|(key, count)| IssueCount { key, count })
            .collect::<Vec<_>>();
        top_errors.sort_by(|left, right| {
            right
                .count
                .cmp(&left.count)
                .then_with(|| left.key.cmp(&right.key))
        });
        top_errors.truncate(5);
        summary.top_errors = top_errors;

        let mut top_slow = slow_ops
            .into_iter()
            .map(
                |((target, message), (count, max_duration_ms))| SlowOperationSummary {
                    target,
                    message,
                    count,
                    max_duration_ms,
                },
            )
            .collect::<Vec<_>>();
        top_slow.sort_by(|left, right| {
            right
                .max_duration_ms
                .cmp(&left.max_duration_ms)
                .then_with(|| right.count.cmp(&left.count))
                .then_with(|| left.message.cmp(&right.message))
        });
        top_slow.truncate(5);
        summary.top_slow = top_slow;
        Ok(summary)
    }

    pub(crate) fn id_at_offset(
        &self,
        query: &LogQuery,
        offset: u64,
    ) -> Result<Option<i64>, StorageFailure> {
        let (conditions, mut values) = query_conditions(query);
        values.push(Value::Integer(offset as i64));
        let sql = format!(
            "SELECT id FROM logs WHERE {} ORDER BY id DESC LIMIT 1 OFFSET ?",
            conditions.join(" AND ")
        );
        self.connection
            .query_row(&sql, params_from_iter(&values), |row| row.get(0))
            .optional()
            .map_err(sqlite_failure)
    }

    pub(crate) fn max_record_id(&self) -> Result<Option<i64>, StorageFailure> {
        self.connection
            .query_row("SELECT MAX(id) FROM logs", [], |row| row.get(0))
            .map_err(sqlite_failure)
    }

    pub(crate) fn previous_run(
        &self,
        current_run_id: &str,
    ) -> Result<Option<RunInfo>, StorageFailure> {
        self.connection
            .query_row(
                "SELECT run_id, started_at, ended_at, heartbeat, panic_observed_at,
                    version, os, arch, gpu_backend FROM runs
                 WHERE run_id != ?1 ORDER BY started_at DESC, run_id DESC LIMIT 1",
                [current_run_id],
                row_run,
            )
            .optional()
            .map_err(sqlite_failure)
    }

    pub(crate) fn runs(
        &self,
        range: &ExportRange,
        after: Option<&str>,
        limit: usize,
        export_started: i64,
    ) -> Result<Vec<RunInfo>, StorageFailure> {
        let mut conditions = vec!["runs.started_at <= ?".to_owned()];
        let mut values = vec![Value::Integer(export_started)];
        let mut has_range = false;
        if let Some(start) = range.from() {
            has_range = true;
            let start = time_to_micros(start);
            conditions.push(
                "(runs.started_at >= ? OR runs.panic_observed_at >= ? OR EXISTS (
                    SELECT 1 FROM logs WHERE logs.run_id = runs.run_id AND logs.ts >= ?
                ))"
                .to_owned(),
            );
            values.push(Value::Integer(start));
            values.push(Value::Integer(start));
            values.push(Value::Integer(start));
        }
        if let Some(end) = range.to() {
            has_range = true;
            conditions.push("runs.started_at <= ?".to_owned());
            values.push(Value::Integer(time_to_micros(end)));
        }
        if let Some(run_id) = range.run() {
            has_range = true;
            conditions.push("runs.run_id = ?".to_owned());
            values.push(Value::Text(run_id.to_owned()));
        }
        if !has_range {
            return Ok(Vec::new());
        }
        if let Some(after) = after {
            conditions.push("runs.run_id > ?".to_owned());
            values.push(Value::Text(after.to_owned()));
        }
        values.push(Value::Integer(limit.clamp(1, 1000) as i64));
        let sql = format!(
            "SELECT run_id, started_at, ended_at, heartbeat, panic_observed_at,
                version, os, arch, gpu_backend FROM runs
             WHERE {} ORDER BY run_id LIMIT ?",
            conditions.join(" AND ")
        );
        let mut statement = self.connection.prepare(&sql).map_err(sqlite_failure)?;
        let rows = statement
            .query_map(params_from_iter(&values), row_run)
            .map_err(sqlite_failure)?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(sqlite_failure)
    }

    pub(crate) fn update_gpu_backend(
        &mut self,
        run_id: &str,
        backend: &str,
    ) -> Result<(), StorageFailure> {
        let updated = self
            .connection
            .execute(
                "UPDATE runs SET gpu_backend = ?2 WHERE run_id = ?1",
                params![run_id, backend],
            )
            .map_err(sqlite_failure)?;
        if updated == 1 {
            Ok(())
        } else {
            Err(StorageFailure::Database)
        }
    }

    pub(crate) fn maintain(
        &mut self,
        now: i64,
        retention_days: u32,
        max_bytes: u64,
        trigger: MaintenanceTrigger,
        active_run_id: &str,
    ) -> MaintenanceReport {
        let started = Instant::now();
        let mut report = MaintenanceReport {
            trigger,
            elapsed: Duration::ZERO,
            expired_rows: 0,
            capacity_rows: 0,
            before: None,
            after: None,
            outcome: MaintenanceOutcome::Complete,
            still_over_threshold: None,
            checkpoint_blocked: None,
            reclaimed_pages: 0,
        };
        let result = self.maintain_with_report(
            now,
            retention_days,
            max_bytes,
            active_run_id,
            started,
            &mut report,
        );
        let final_sizes = file_sizes(&self.path);
        if let Ok(sizes) = &final_sizes {
            report.still_over_threshold = Some(sizes.total() > max_bytes);
        }
        report.outcome = match (result, final_sizes) {
            (Ok(completed), Ok(sizes)) => {
                report.after = Some(sizes);
                if completed {
                    MaintenanceOutcome::Complete
                } else if report.expired_rows != 0
                    || report.capacity_rows != 0
                    || report
                        .before
                        .as_ref()
                        .zip(report.after.as_ref())
                        .is_some_and(|(before, after)| before.total() > after.total())
                {
                    MaintenanceOutcome::Partial
                } else {
                    MaintenanceOutcome::Unreclaimed
                }
            }
            (Err(error), sizes) => {
                report.after = sizes.ok();
                MaintenanceOutcome::Failed(error)
            }
            (Ok(_), Err(error)) => MaintenanceOutcome::Failed(error),
        };
        report.elapsed = started.elapsed();
        report
    }

    fn maintain_with_report(
        &self,
        now: i64,
        retention_days: u32,
        max_bytes: u64,
        active_run_id: &str,
        started: Instant,
        report: &mut MaintenanceReport,
    ) -> Result<bool, StorageFailure> {
        let lock = lock_file(&self.path.with_file_name(MAINTENANCE_FILE))?;
        lock.try_lock().map_err(lock_failure)?;
        let result = self.maintain_locked(
            now,
            retention_days,
            max_bytes,
            active_run_id,
            started,
            report,
        );
        lock.unlock().map_err(io_failure)?;
        result
    }

    fn maintain_locked(
        &self,
        now: i64,
        retention_days: u32,
        max_bytes: u64,
        active_run_id: &str,
        started: Instant,
        report: &mut MaintenanceReport,
    ) -> Result<bool, StorageFailure> {
        report.before = Some(file_sizes(&self.path)?);
        let cutoff = now.saturating_sub(i64::from(retention_days).saturating_mul(86_400_000_000));
        let mut batches = 0;
        let mut expired_complete = false;
        while batches < MAINTENANCE_BATCHES && started.elapsed() < MAINTENANCE_TIME {
            let removed = self
                .connection
                .execute(
                    "DELETE FROM logs WHERE id IN (
                        SELECT id FROM logs WHERE ts < ?1 ORDER BY ts, id LIMIT ?2
                    )",
                    params![cutoff, EXPIRATION_BATCH as i64],
                )
                .map_err(sqlite_failure)?;
            batches += 1;
            report.expired_rows += removed as u64;
            if removed < EXPIRATION_BATCH {
                expired_complete = true;
                break;
            }
        }

        if started.elapsed() < MAINTENANCE_TIME {
            let removed = self
                .connection
                .execute(
                    "DELETE FROM runs WHERE run_id IN (
                    SELECT run_id FROM runs
                    WHERE COALESCE(ended_at, heartbeat, started_at) < ?1
                        AND run_id != ?3
                        AND NOT EXISTS (
                            SELECT 1 FROM logs WHERE logs.run_id = runs.run_id
                        )
                    ORDER BY COALESCE(ended_at, heartbeat, started_at), run_id LIMIT ?2
                )",
                    params![cutoff, EXPIRATION_BATCH as i64, active_run_id],
                )
                .map_err(sqlite_failure)?;
            expired_complete &= removed < EXPIRATION_BATCH;
        } else {
            expired_complete = false;
        }

        let mut bytes = file_sizes(&self.path)?.total();
        let over_limit = bytes > max_bytes;
        if !over_limit && report.expired_rows == 0 {
            return Ok(expired_complete);
        }
        if started.elapsed() >= MAINTENANCE_TIME || self.reclaim(started, report)? {
            return Ok(false);
        }
        if !over_limit {
            return Ok(expired_complete);
        }

        let target = max_bytes - max_bytes.div_ceil(5);
        bytes = file_sizes(&self.path)?.total();
        let mut unchanged = 0;
        while bytes > target
            && batches < MAINTENANCE_BATCHES
            && started.elapsed() < MAINTENANCE_TIME
        {
            let removed = self
                .connection
                .execute(
                    "DELETE FROM logs WHERE id IN (
                    SELECT id FROM logs ORDER BY ts, id LIMIT ?1
                )",
                    [CAPACITY_BATCH as i64],
                )
                .map_err(sqlite_failure)?;
            if removed == 0 {
                break;
            }
            batches += 1;
            report.capacity_rows += removed as u64;
            if self.reclaim(started, report)? {
                return Ok(false);
            }
            let next = file_sizes(&self.path)?.total();
            if next >= bytes {
                unchanged += 1;
                if unchanged == 2 {
                    break;
                }
            } else {
                unchanged = 0;
            }
            bytes = next;
        }
        Ok(bytes <= target && expired_complete)
    }

    fn checkpoint(&self, report: &mut MaintenanceReport) -> Result<bool, StorageFailure> {
        let busy = self
            .connection
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
                row.get::<_, u32>(0)
            })
            .map_err(sqlite_failure)?
            != 0;
        report.checkpoint_blocked = Some(busy);
        Ok(busy)
    }

    fn reclaim(
        &self,
        started: Instant,
        report: &mut MaintenanceReport,
    ) -> Result<bool, StorageFailure> {
        if started.elapsed() >= MAINTENANCE_TIME || self.checkpoint(report)? {
            return Ok(true);
        }
        let freelist_before: u32 = self
            .connection
            .pragma_query_value(None, "freelist_count", |row| row.get(0))
            .map_err(sqlite_failure)?;
        if freelist_before == 0 {
            return Ok(false);
        }
        if started.elapsed() >= MAINTENANCE_TIME {
            return Ok(true);
        }
        self.connection
            .execute_batch("PRAGMA incremental_vacuum(256);")
            .map_err(sqlite_failure)?;
        let freelist_after: u32 = self
            .connection
            .pragma_query_value(None, "freelist_count", |row| row.get(0))
            .map_err(sqlite_failure)?;
        report.reclaimed_pages += u64::from(freelist_before.saturating_sub(freelist_after));
        if started.elapsed() >= MAINTENANCE_TIME {
            return Ok(true);
        }
        self.checkpoint(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use tracing::Level;

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let parent = std::env::temp_dir().canonicalize().expect("temporary root");
            loop {
                let number = NEXT.fetch_add(1, Ordering::Relaxed);
                let path = parent.join(format!(
                    "openflow-logging-database-{}-{number}",
                    std::process::id()
                ));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                    Err(error) => panic!("temporary directory: {}", error.kind()),
                }
            }
        }

        fn database_path(&self) -> PathBuf {
            self.0.join("logs.db")
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            if let Err(error) = fs::remove_dir_all(&self.0)
                && !std::thread::panicking()
            {
                panic!("temporary directory cleanup: {}", error.kind());
            }
        }
    }

    fn run(run_id: &str, time: i64, ended_at: Option<i64>) -> RunInfo {
        RunInfo {
            run_id: run_id.to_owned(),
            started_at: time,
            ended_at,
            heartbeat: Some(time),
            panic_observed_at: None,
            version: "0.1.0".to_owned(),
            os: "test-os".to_owned(),
            arch: "test-arch".to_owned(),
            gpu_backend: None,
        }
    }

    fn record(run_id: &str, time: i64, message: impl Into<String>) -> Arc<LogRecord> {
        Arc::new(LogRecord {
            id: None,
            time: micros_to_time(time),
            level: Level::INFO,
            target: "test".to_owned(),
            message: message.into(),
            fields: vec![("count".to_owned(), "5".to_owned())],
            spans: Vec::new(),
            run_id: run_id.to_owned(),
            task_id: Some("task-a".to_owned()),
            session_id: None,
            project_id: None,
        })
    }

    fn record_for_project(
        run_id: &str,
        time: i64,
        project_id: Option<&str>,
        message: impl Into<String>,
    ) -> Arc<LogRecord> {
        let mut record = Arc::try_unwrap(record(run_id, time, message)).expect("unique record");
        record.project_id = project_id.map(str::to_owned);
        Arc::new(record)
    }

    #[test]
    fn project_filter_selects_only_matching_records() {
        let directory = TestDirectory::new();
        let mut database = open_writer(&directory.database_path()).expect("database");
        database.insert_run(&run("run-a", 1, None)).expect("run a");
        database.insert_run(&run("run-b", 2, None)).expect("run b");
        database
            .write_batch(&[
                record_for_project("run-a", 10, Some("project-a"), "first"),
                record_for_project("run-a", 11, Some("project-a"), "second"),
                record_for_project("run-b", 12, Some("project-b"), "other"),
            ])
            .expect("records");

        let page = database
            .query(
                &LogQuery::new()
                    .with_project_id("project-a")
                    .with_limit(1)
                    .with_newest_first(false),
            )
            .expect("first page");
        assert_eq!(page.records().len(), 1);
        assert_eq!(page.records()[0].project_id(), Some("project-a"));
        let cursor = page.next_cursor().expect("next cursor");
        let next = database
            .query(
                &LogQuery::new()
                    .with_project_id("project-a")
                    .with_limit(1)
                    .with_newest_first(false)
                    .with_cursor(cursor),
            )
            .expect("second page");
        assert_eq!(next.records().len(), 1);
        assert_eq!(next.records()[0].message(), "second");
    }

    #[test]
    fn runs_respect_from_to_and_run_intersection() {
        let directory = TestDirectory::new();
        let mut database = open_writer(&directory.database_path()).expect("database");
        for (run_id, started_at) in [("a", 10), ("b", 20), ("c", 30)] {
            database
                .insert_run(&run(run_id, started_at, None))
                .expect("run");
        }
        let from = ExportRange::new().with_from(micros_to_time(15));
        let ids = |range: &ExportRange| {
            database
                .runs(range, None, 10, 100)
                .expect("runs")
                .into_iter()
                .map(|run| run.run_id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&from), ["b", "c"]);
        assert_eq!(ids(&from.clone().with_to(micros_to_time(25))), ["b"]);
        assert_eq!(ids(&ExportRange::new().with_run("c")), ["c"]);
        assert_eq!(
            ids(&ExportRange::new()
                .with_from(micros_to_time(15))
                .with_run("b")),
            ["b"]
        );
        assert!(ids(&ExportRange::new()).is_empty());
    }

    #[test]
    fn gpu_backend_update_is_visible_to_readers() {
        let directory = TestDirectory::new();
        let mut database = open_writer(&directory.database_path()).expect("database");
        database.insert_run(&run("run-a", 1, None)).expect("run");
        database
            .update_gpu_backend("run-a", "metal")
            .expect("gpu backend");
        let runs = database
            .runs(&ExportRange::new().with_run("run-a"), None, 10, 100)
            .expect("runs");
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].gpu_backend.as_deref(), Some("metal"));
        assert_eq!(
            database.update_gpu_backend("missing", "metal"),
            Err(StorageFailure::Database)
        );
    }

    #[test]
    fn bundled_sqlite_uses_fixed_wal_and_expected_pragmas() {
        let directory = TestDirectory::new();
        let database = open_writer(&directory.database_path()).expect("new database");
        let connection = &database.connection;
        let sqlite_version: String = connection
            .query_row("SELECT sqlite_version()", [], |row| row.get(0))
            .expect("SQLite version");
        assert_eq!(sqlite_version, rusqlite::version());
        assert!(rusqlite::version_number() >= 3_051_003);
        let journal: String = connection
            .pragma_query_value(None, "journal_mode", |row| row.get(0))
            .expect("journal mode");
        let synchronous: i64 = connection
            .pragma_query_value(None, "synchronous", |row| row.get(0))
            .expect("synchronous level");
        let auto_vacuum: i64 = connection
            .pragma_query_value(None, "auto_vacuum", |row| row.get(0))
            .expect("auto vacuum");
        assert_eq!((journal.as_str(), synchronous, auto_vacuum), ("wal", 1, 2));
    }

    #[test]
    fn bound_filter_and_id_cursor_survive_insert_between_pages() {
        let directory = TestDirectory::new();
        let path = directory.database_path();
        let mut writer = open_writer(&path).expect("new database");
        writer.insert_run(&run("run-a", 1, None)).expect("run");
        writer
            .write_batch(&[
                record("run-a", 2, "100%"),
                record("run-a", 3, "unrelated"),
                record("run-a", 4, "200%"),
            ])
            .expect("initial records");
        let reader = open_reader(&path).expect("reader");
        let before = reader.max_record_id().expect("upper ID");
        let mut query = LogQuery::new()
            .with_task_id("task-a")
            .with_text("%")
            .with_newest_first(false)
            .with_limit(1);
        query.to_id = before;
        let first = reader.query(&query).expect("first page");
        assert_eq!(
            first.records().first().map(LogRecord::message),
            Some("100%")
        );
        query.cursor = first.next_cursor();
        writer
            .write_batch(&[record("run-a", 5, "300%")])
            .expect("new record");
        let second = reader.query(&query).expect("second page");
        assert_eq!(
            second.records().first().map(LogRecord::message),
            Some("200%")
        );
        assert_eq!(second.next_cursor(), None);
    }

    #[test]
    fn reopening_preserves_run_evidence_and_rejects_identity_collision() {
        let directory = TestDirectory::new();
        let path = directory.database_path();
        let original = run("run-a", 1, None);
        {
            let mut writer = open_writer(&path).expect("new database");
            writer.insert_run(&original).expect("initial run");
            writer
                .update_run("run-a", 9, None, Some(7))
                .expect("run evidence");
        }
        let mut writer = open_writer(&path).expect("reopen database");
        writer.insert_run(&original).expect("resume same run");
        assert_eq!(
            writer.insert_run(&run("run-a", 2, None)),
            Err(StorageFailure::Database)
        );
        let persisted = writer
            .previous_run("new-run")
            .expect("query run")
            .expect("existing run");
        assert_eq!(persisted.heartbeat, Some(9));
        assert_eq!(persisted.panic_observed_at, Some(7));
    }

    #[test]
    fn expires_rows_strictly_before_cutoff_and_keeps_unfinished_runs() {
        let directory = TestDirectory::new();
        let mut writer = open_writer(&directory.database_path()).expect("new database");
        writer
            .insert_run(&run("ended", 1, Some(1)))
            .expect("ended run");
        writer
            .insert_run(&run("active", 1, None))
            .expect("active run");
        writer
            .write_batch(&[record("ended", 1, "old"), record("active", 2, "at cutoff")])
            .expect("records");
        let now = 2 + 7 * 86_400_000_000;
        let report = writer.maintain(now, 7, u64::MAX, MaintenanceTrigger::Manual, "active");
        assert_eq!(report.expired_rows(), 1);
        assert_eq!(report.capacity_rows(), 0);
        assert_eq!(report.outcome(), MaintenanceOutcome::Complete);
        assert_eq!(
            writer
                .query(&LogQuery::new())
                .expect("remaining records")
                .records()
                .first()
                .map(LogRecord::message),
            Some("at cutoff")
        );
        assert_eq!(
            writer
                .previous_run("active")
                .expect("previous run")
                .map(|run| run.run_id),
            None
        );
    }

    #[test]
    fn wal_pressure_with_long_reader_does_not_delete_capacity_rows() {
        let directory = TestDirectory::new();
        let path = directory.database_path();
        let mut writer = open_writer(&path).expect("new database");
        writer.insert_run(&run("run", 1, None)).expect("run");
        let reader = open_reader(&path).expect("reader");
        reader
            .connection
            .execute_batch("BEGIN")
            .expect("start read transaction");
        reader
            .connection
            .query_row("SELECT COUNT(*) FROM logs", [], |row| row.get::<_, i64>(0))
            .expect("pin read snapshot");
        let records: Vec<_> = (0..64)
            .map(|time| record("run", time, "sample".repeat(400)))
            .collect();
        writer
            .write_batch(&records)
            .expect("append behind read snapshot");
        let sizes = file_sizes(&path).expect("physical DB and WAL lengths");
        assert!(sizes.wal() > 1);
        let threshold = sizes.database() + sizes.wal() / 2;
        let blocked = writer.maintain(100, 7, threshold, MaintenanceTrigger::Capacity, "run");
        assert_eq!(blocked.checkpoint_blocked(), Some(true));
        assert_eq!(blocked.capacity_rows(), 0);
        assert_eq!(blocked.still_over_threshold(), Some(true));
        reader
            .connection
            .execute_batch("COMMIT")
            .expect("release read snapshot");
        let retried = writer.maintain(100, 7, threshold, MaintenanceTrigger::Capacity, "run");
        assert_eq!(retried.checkpoint_blocked(), Some(false));
        assert!(
            retried
                .after()
                .is_some_and(|after| after.total() < sizes.total())
        );
    }

    #[test]
    fn future_schema_keeps_original_database() {
        let directory = TestDirectory::new();
        let path = directory.database_path();
        {
            let connection = Connection::open(&path).expect("fixture database");
            connection
                .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
                .expect("future version");
        }
        let before = fs::read(&path).expect("original bytes");
        assert_eq!(open_writer(&path).err(), Some(StorageFailure::FutureSchema));
        assert_eq!(fs::read(&path).expect("preserved bytes"), before);
    }

    #[test]
    fn matching_version_does_not_identify_an_unrelated_database() {
        let directory = TestDirectory::new();
        let path = directory.database_path();
        {
            let connection = Connection::open(&path).expect("fixture database");
            connection
                .execute_batch(
                    "CREATE TABLE unrelated (value TEXT); INSERT INTO unrelated VALUES ('keep');",
                )
                .expect("unrelated data");
            connection
                .pragma_update(None, "user_version", SCHEMA_VERSION)
                .expect("matching version");
        }
        let before = fs::read(&path).expect("original bytes");
        assert_eq!(open_reader(&path).err(), Some(StorageFailure::Database));
        assert_eq!(open_writer(&path).err(), Some(StorageFailure::Database));
        assert_eq!(fs::read(&path).expect("preserved bytes"), before);
        assert!(!sidecar(&path, "-wal").exists());
    }

    #[cfg(unix)]
    #[test]
    fn hardlinked_wal_is_rejected_before_sqlite_opens_the_database() {
        let directory = TestDirectory::new();
        let path = directory.database_path();
        drop(open_writer(&path).expect("new database"));
        let target = directory.0.join("unrelated.txt");
        fs::write(&target, b"keep exactly").expect("unrelated file");
        fs::hard_link(&target, sidecar(&path, "-wal")).expect("hardlinked WAL");
        assert_eq!(open_writer(&path).err(), Some(StorageFailure::Directory));
        assert_eq!(fs::read(&target).expect("unrelated file"), b"keep exactly");
    }

    #[test]
    fn corruption_requires_exclusive_lease_and_preserves_database_group() {
        let directory = TestDirectory::new();
        let path = directory.database_path();
        fs::write(&path, b"corrupt original").expect("malformed database fixture");
        let wal = sidecar(&path, "-wal");
        fs::write(&wal, b"original WAL").expect("WAL fixture");
        let lease = lock_file(&path.with_file_name(LEASE_FILE)).expect("competing lease");
        lease.try_lock_shared().expect("hold shared lease");
        assert_eq!(open_writer(&path).err(), Some(StorageFailure::Busy));
        assert_eq!(
            fs::read(&path).expect("untouched database"),
            b"corrupt original"
        );
        assert_eq!(fs::read(&wal).expect("untouched WAL"), b"original WAL");
        lease.unlock().expect("release competing lease");

        let writer = open_writer(&path).expect("recover under exclusive lease");
        assert_eq!(writer.max_record_id().expect("empty replacement"), None);
        let isolated = fs::read_dir(&directory.0)
            .expect("temporary directory")
            .map(|entry| entry.expect("isolated directory item"))
            .find(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("logs.corrupt-")
            })
            .expect("isolated database directory")
            .path();
        assert_eq!(
            fs::read(isolated.join("logs.db")).expect("preserved database"),
            b"corrupt original"
        );
        assert_eq!(
            fs::read(isolated.join("logs.db-wal")).expect("preserved WAL"),
            b"original WAL"
        );
    }

    fn query_p95(database: &Database, query: &LogQuery) -> Duration {
        let mut samples = Vec::with_capacity(10);
        for _ in 0..10 {
            let started = Instant::now();
            database.query(query).expect("query latency sample");
            samples.push(started.elapsed());
        }
        samples.sort_unstable();
        let rank = samples
            .len()
            .saturating_mul(95)
            .div_ceil(100)
            .saturating_sub(1);
        samples.get(rank).copied().unwrap_or_default()
    }

    #[test]
    #[ignore = "seven-day query latency measurement; run with --ignored"]
    fn seven_day_query_latency() {
        const ROWS: usize = 2_000_000;
        const BATCH: usize = 500;
        let directory = TestDirectory::new();
        let mut database = open_writer(&directory.database_path()).expect("database");
        let now = now_micros();
        let span: i64 = 7 * 86_400_000_000;
        database
            .insert_run(&run("seven-day", now - span, Some(now)))
            .expect("run");
        let mut written = 0;
        while written < ROWS {
            let length = BATCH.min(ROWS - written);
            let batch: Vec<_> = (written..written + length)
                .map(|index| {
                    let offset =
                        i64::try_from(index as i128 * i128::from(span) / (ROWS as i128 - 1))
                            .expect("row time offset");
                    let message = if index % 1_000 == 0 {
                        format!("logging.seven_day RARE_KEYWORD {index}")
                    } else {
                        format!("logging.seven_day {index}")
                    };
                    Arc::new(LogRecord {
                        id: None,
                        time: micros_to_time(now - span + offset),
                        level: Level::INFO,
                        target: "logging".to_owned(),
                        message,
                        fields: vec![("count".to_owned(), (index % 100).to_string())],
                        spans: Vec::new(),
                        run_id: "seven-day".to_owned(),
                        task_id: Some(format!("task-{}", index % 1_000)),
                        session_id: Some(format!("session-{}", index % 50)),
                        project_id: Some(format!("project-{:02}", index % 20)),
                    })
                })
                .collect();
            database.write_batch(&batch).expect("row batch");
            written += length;
        }

        let text_query = LogQuery::new().with_text("RARE_KEYWORD");
        let project_query = LogQuery::new().with_project_id("project-07");
        let task_query = LogQuery::new().with_task_id("task-123");
        for query in [&text_query, &project_query, &task_query] {
            assert_eq!(
                database
                    .query(query)
                    .expect("matching page")
                    .records()
                    .len(),
                200
            );
        }
        let text = query_p95(&database, &text_query);
        let project = query_p95(&database, &project_query);
        let task = query_p95(&database, &task_query);
        println!(
            "rows={ROWS} text_p95_ms={:.3} project_p95_ms={:.3} task_p95_ms={:.3}",
            text.as_secs_f64() * 1000.0,
            project.as_secs_f64() * 1000.0,
            task.as_secs_f64() * 1000.0,
        );
    }

    #[test]
    fn partial_isolation_blocks_current_and_later_database_creation() {
        let directory = TestDirectory::new();
        let path = directory.database_path();
        let wal = sidecar(&path, "-wal");
        fs::write(&path, b"corrupt original").expect("malformed database fixture");
        fs::write(&wal, b"original WAL").expect("WAL fixture");
        let attempt = quarantine_with(&path, |source, target| {
            if source == path {
                return Err(io::Error::from(ErrorKind::PermissionDenied));
            }
            fs::rename(source, target)
        });
        assert_eq!(attempt, Err(StorageFailure::Isolation));
        assert!(!wal.exists());
        assert_eq!(open_writer(&path).err(), Some(StorageFailure::Isolation));
        assert_eq!(
            fs::read(&path).expect("unreplaced database"),
            b"corrupt original"
        );
    }

    #[test]
    fn writable_open_restores_ordered_paging_index() {
        let directory = TestDirectory::new();
        let path = directory.database_path();
        drop(open_writer(&path).expect("new database"));
        {
            let connection = Connection::open(&path).expect("fixture database");
            connection
                .execute_batch("DROP INDEX logs_run_id_id;")
                .expect("drop paging index");
        }
        let database = open_writer(&path).expect("reopen database");
        let mut statement = database
            .connection
            .prepare(
                "EXPLAIN QUERY PLAN SELECT id FROM logs
                 WHERE run_id = 'run-a' AND id > 0 AND id <= 10 ORDER BY id LIMIT 1",
            )
            .expect("query plan");
        let details = statement
            .query_map([], |row| row.get::<_, String>(3))
            .expect("plan rows")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("plan details");
        assert!(
            details
                .iter()
                .any(|detail| detail.contains("logs_run_id_id"))
        );
        assert!(!details.iter().any(|detail| detail.contains("TEMP B-TREE")));
    }

    #[test]
    fn insert_run_succeeds_after_gpu_backend_update() {
        let directory = TestDirectory::new();
        let path = directory.database_path();
        let mut database = open_writer(&path).expect("database");
        let original = run("run-gpu", 100, None);
        database.insert_run(&original).expect("initial run");
        database
            .update_gpu_backend(&original.run_id, "metal")
            .expect("gpu backend update");
        drop(database);

        let mut reopened = open_writer(&path).expect("reopened database");
        reopened
            .insert_run(&original)
            .expect("reopen with original run info");
        let mut updated = original.clone();
        updated.gpu_backend = Some("metal".to_owned());
        reopened
            .insert_run(&updated)
            .expect("reopen with updated run info");
        let stored = reopened
            .previous_run("another-run")
            .expect("stored run query")
            .expect("stored run");
        assert_eq!(stored.gpu_backend.as_deref(), Some("metal"));
    }

    #[test]
    fn summarize_aggregates_counts_errors_and_slow_operations() {
        let directory = TestDirectory::new();
        let path = directory.database_path();
        let mut database = open_writer(&path).expect("database");
        database
            .insert_run(&run("run-summary", 100, None))
            .expect("insert run");
        let records = vec![
            Arc::new(LogRecord {
                id: None,
                time: micros_to_time(1_000_000),
                level: tracing::Level::ERROR,
                target: "app".to_owned(),
                message: "app.project_open_failed".to_owned(),
                fields: vec![
                    ("error.code".to_owned(), "app.lock_unavailable".to_owned()),
                    ("duration_ms".to_owned(), "120".to_owned()),
                ],
                spans: Vec::new(),
                run_id: "run-summary".to_owned(),
                task_id: None,
                session_id: None,
                project_id: None,
            }),
            Arc::new(LogRecord {
                id: None,
                time: micros_to_time(2_000_000),
                level: tracing::Level::WARN,
                target: "plugins".to_owned(),
                message: "plugins.call_slow".to_owned(),
                fields: vec![
                    ("error.code".to_owned(), "app.lock_unavailable".to_owned()),
                    ("duration_ms".to_owned(), "1850".to_owned()),
                ],
                spans: Vec::new(),
                run_id: "run-summary".to_owned(),
                task_id: None,
                session_id: None,
                project_id: None,
            }),
            Arc::new(LogRecord {
                id: None,
                time: micros_to_time(3_000_000),
                level: tracing::Level::INFO,
                target: "providers".to_owned(),
                message: "providers.text_stream_finished".to_owned(),
                fields: vec![
                    ("duration_ms".to_owned(), "3400".to_owned()),
                    ("ttft_ms".to_owned(), "420".to_owned()),
                ],
                spans: Vec::new(),
                run_id: "run-summary".to_owned(),
                task_id: None,
                session_id: None,
                project_id: None,
            }),
            Arc::new(LogRecord {
                id: None,
                time: micros_to_time(4_000_000),
                level: tracing::Level::WARN,
                target: "ui".to_owned(),
                message: "ui.perf_frame_budget_exceeded".to_owned(),
                fields: vec![("max_ms".to_owned(), "52.4".to_owned())],
                spans: Vec::new(),
                run_id: "run-summary".to_owned(),
                task_id: None,
                session_id: None,
                project_id: None,
            }),
        ];
        database.write_batch(&records).expect("write batch");
        drop(database);

        let reader = open_reader(&path).expect("reader");
        let summary = reader
            .summarize(&LogQuery::new(), 1_000)
            .expect("summarize");
        assert_eq!(summary.total_records(), 4);
        assert_eq!(summary.error_count(), 1);
        assert_eq!(summary.warn_count(), 2);
        assert_eq!(summary.slow_count(), 2);
        assert_eq!(summary.max_duration_ms(), Some(3400));
        assert!(!summary.sampled());
        assert_eq!(summary.top_errors().len(), 1);
        assert_eq!(summary.top_errors()[0].key(), "app.lock_unavailable");
        assert_eq!(summary.top_errors()[0].count(), 2);
        assert_eq!(summary.top_slow().len(), 2);
        assert_eq!(
            summary.top_slow()[0].message(),
            "providers.text_stream_finished"
        );
        assert_eq!(summary.top_slow()[0].max_duration_ms(), 3400);
        assert_eq!(summary.top_slow()[1].message(), "plugins.call_slow");
        assert_eq!(summary.top_slow()[1].max_duration_ms(), 1850);

        let paginated = reader
            .summarize(&LogQuery::new().with_cursor(1).with_limit(1), 1_000)
            .expect("summarize paginated");
        assert_eq!(paginated.total_records(), 4);
        assert_eq!(paginated.error_count(), 1);
    }
}
