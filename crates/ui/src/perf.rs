use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorkloadSnapshot {
    pub node_view_models_rebuilt: u64,
    pub graph_data_replaces: u64,
    pub reference_index_rebuilds: u64,
    pub projection_runs: u64,
    pub transcript_rows_remeasured: u64,
    pub transcript_flushes: u64,
    pub composer_notifies: u64,
    pub file_tree_full_flattens: u64,
    pub file_tree_global_sorts: u64,
    pub file_tree_path_index_rebuilds: u64,
    pub script_index_full_rebuilds: u64,
}

#[derive(Default)]
pub struct WorkloadCounters {
    node_view_models_rebuilt: AtomicU64,
    graph_data_replaces: AtomicU64,
    reference_index_rebuilds: AtomicU64,
    projection_runs: AtomicU64,
    transcript_rows_remeasured: AtomicU64,
    transcript_flushes: AtomicU64,
    composer_notifies: AtomicU64,
    file_tree_full_flattens: AtomicU64,
    file_tree_global_sorts: AtomicU64,
    file_tree_path_index_rebuilds: AtomicU64,
    script_index_full_rebuilds: AtomicU64,
}

impl WorkloadCounters {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn snapshot(&self) -> WorkloadSnapshot {
        WorkloadSnapshot {
            node_view_models_rebuilt: self.node_view_models_rebuilt.load(Ordering::Relaxed),
            graph_data_replaces: self.graph_data_replaces.load(Ordering::Relaxed),
            reference_index_rebuilds: self.reference_index_rebuilds.load(Ordering::Relaxed),
            projection_runs: self.projection_runs.load(Ordering::Relaxed),
            transcript_rows_remeasured: self.transcript_rows_remeasured.load(Ordering::Relaxed),
            transcript_flushes: self.transcript_flushes.load(Ordering::Relaxed),
            composer_notifies: self.composer_notifies.load(Ordering::Relaxed),
            file_tree_full_flattens: self.file_tree_full_flattens.load(Ordering::Relaxed),
            file_tree_global_sorts: self.file_tree_global_sorts.load(Ordering::Relaxed),
            file_tree_path_index_rebuilds: self
                .file_tree_path_index_rebuilds
                .load(Ordering::Relaxed),
            script_index_full_rebuilds: self.script_index_full_rebuilds.load(Ordering::Relaxed),
        }
    }

    pub fn reset(&self) {
        self.node_view_models_rebuilt.store(0, Ordering::Relaxed);
        self.graph_data_replaces.store(0, Ordering::Relaxed);
        self.reference_index_rebuilds.store(0, Ordering::Relaxed);
        self.projection_runs.store(0, Ordering::Relaxed);
        self.transcript_rows_remeasured.store(0, Ordering::Relaxed);
        self.transcript_flushes.store(0, Ordering::Relaxed);
        self.composer_notifies.store(0, Ordering::Relaxed);
        self.file_tree_full_flattens.store(0, Ordering::Relaxed);
        self.file_tree_global_sorts.store(0, Ordering::Relaxed);
        self.file_tree_path_index_rebuilds
            .store(0, Ordering::Relaxed);
        self.script_index_full_rebuilds.store(0, Ordering::Relaxed);
    }

    pub fn diff(&self, since: WorkloadSnapshot) -> WorkloadSnapshot {
        let current = self.snapshot();
        WorkloadSnapshot {
            node_view_models_rebuilt: current
                .node_view_models_rebuilt
                .saturating_sub(since.node_view_models_rebuilt),
            graph_data_replaces: current
                .graph_data_replaces
                .saturating_sub(since.graph_data_replaces),
            reference_index_rebuilds: current
                .reference_index_rebuilds
                .saturating_sub(since.reference_index_rebuilds),
            projection_runs: current
                .projection_runs
                .saturating_sub(since.projection_runs),
            transcript_rows_remeasured: current
                .transcript_rows_remeasured
                .saturating_sub(since.transcript_rows_remeasured),
            transcript_flushes: current
                .transcript_flushes
                .saturating_sub(since.transcript_flushes),
            composer_notifies: current
                .composer_notifies
                .saturating_sub(since.composer_notifies),
            file_tree_full_flattens: current
                .file_tree_full_flattens
                .saturating_sub(since.file_tree_full_flattens),
            file_tree_global_sorts: current
                .file_tree_global_sorts
                .saturating_sub(since.file_tree_global_sorts),
            file_tree_path_index_rebuilds: current
                .file_tree_path_index_rebuilds
                .saturating_sub(since.file_tree_path_index_rebuilds),
            script_index_full_rebuilds: current
                .script_index_full_rebuilds
                .saturating_sub(since.script_index_full_rebuilds),
        }
    }

    pub fn node_view_model_rebuilt(&self) {
        self.node_view_models_rebuilt
            .fetch_add(1, Ordering::Relaxed);
    }

    pub fn graph_data_replaced(&self) {
        self.graph_data_replaces.fetch_add(1, Ordering::Relaxed);
    }

    pub fn reference_index_rebuilt(&self) {
        self.reference_index_rebuilds
            .fetch_add(1, Ordering::Relaxed);
    }

    pub fn projection_run(&self) {
        self.projection_runs.fetch_add(1, Ordering::Relaxed);
    }

    pub fn transcript_row_remeasured(&self) {
        self.transcript_rows_remeasured
            .fetch_add(1, Ordering::Relaxed);
    }

    pub fn transcript_flushed(&self) {
        self.transcript_flushes.fetch_add(1, Ordering::Relaxed);
    }

    pub fn composer_notified(&self) {
        self.composer_notifies.fetch_add(1, Ordering::Relaxed);
    }

    pub fn file_tree_full_flattened(&self) {
        self.file_tree_full_flattens.fetch_add(1, Ordering::Relaxed);
    }

    pub fn file_tree_global_sorted(&self) {
        self.file_tree_global_sorts.fetch_add(1, Ordering::Relaxed);
    }

    pub fn file_tree_path_index_rebuilt(&self) {
        self.file_tree_path_index_rebuilds
            .fetch_add(1, Ordering::Relaxed);
    }

    pub fn script_index_full_rebuilt(&self) {
        self.script_index_full_rebuilds
            .fetch_add(1, Ordering::Relaxed);
    }

    pub fn file_tree_full_flattens(&self) -> u64 {
        self.file_tree_full_flattens.load(Ordering::Relaxed)
    }

    pub fn file_tree_global_sorts(&self) -> u64 {
        self.file_tree_global_sorts.load(Ordering::Relaxed)
    }

    pub fn file_tree_path_index_rebuilds(&self) -> u64 {
        self.file_tree_path_index_rebuilds.load(Ordering::Relaxed)
    }

    pub fn script_index_full_rebuilds(&self) -> u64 {
        self.script_index_full_rebuilds.load(Ordering::Relaxed)
    }
}

pub fn global_counters() -> &'static WorkloadCounters {
    static GLOBAL_WORKLOAD_COUNTERS: OnceLock<WorkloadCounters> = OnceLock::new();
    GLOBAL_WORKLOAD_COUNTERS.get_or_init(WorkloadCounters::new)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FramePercentiles {
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
}

pub struct FrameTimer {
    samples: Vec<f64>,
    capacity: usize,
    over_budget: u32,
}

impl FrameTimer {
    pub fn new(capacity: usize) -> Self {
        Self {
            samples: Vec::with_capacity(capacity.max(1)),
            capacity: capacity.max(1),
            over_budget: 0,
        }
    }

    pub fn record(&mut self, millis: f64) {
        if !millis.is_finite() || millis < 0.0 {
            return;
        }
        if self.samples.len() >= self.capacity {
            self.samples.remove(0);
        }
        self.samples.push(millis);
        if millis > 16.7 {
            self.over_budget = self.over_budget.saturating_add(1);
            if self.over_budget >= 30 {
                let percentiles = self.percentiles();
                logging::warn!(
                    p95_ms = percentiles.p95_ms,
                    p99_ms = percentiles.p99_ms,
                    max_ms = percentiles.max_ms,
                    "ui.perf_frame_budget_exceeded"
                );
                self.over_budget = 0;
            }
        } else {
            self.over_budget = 0;
        }
    }

    pub fn percentiles(&self) -> FramePercentiles {
        let mut values = self.samples.clone();
        values.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
        FramePercentiles {
            p50_ms: percentile(&values, 0.50),
            p95_ms: percentile(&values, 0.95),
            p99_ms: percentile(&values, 0.99),
            max_ms: values.last().copied().unwrap_or(0.0),
        }
    }

    pub fn samples(&self) -> &[f64] {
        &self.samples
    }
}

fn percentile(values: &[f64], fraction: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let position = ((values.len() as f64 - 1.0) * fraction).ceil() as usize;
    values.get(position).copied().unwrap_or(0.0)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BudgetResult {
    pub passed: bool,
    pub percentiles: FramePercentiles,
}

impl BudgetResult {
    pub fn check(percentiles: FramePercentiles, p95: f64, p99: f64) -> Self {
        Self {
            passed: percentiles.p95_ms <= p95 && percentiles.p99_ms <= p99,
            percentiles,
        }
    }
}

pub fn counters() -> Arc<WorkloadCounters> {
    Arc::new(WorkloadCounters::new())
}

#[cfg(test)]
mod tests {
    use super::{BudgetResult, FrameTimer, WorkloadCounters};

    #[test]
    fn frame_percentiles_and_budget() {
        let mut timer = FrameTimer::new(100);
        for value in 1..=100 {
            timer.record(f64::from(value));
        }
        let percentiles = timer.percentiles();
        assert_eq!(percentiles.max_ms, 100.0);
        assert!(percentiles.p95_ms >= 95.0);
        assert!(!BudgetResult::check(percentiles, 16.7, 33.0).passed);
    }

    #[test]
    fn workload_diff_and_snapshot() {
        let counters = WorkloadCounters::new();
        let base = counters.snapshot();
        counters.node_view_model_rebuilt();
        counters.projection_run();
        counters.file_tree_full_flattened();
        counters.file_tree_global_sorted();
        counters.file_tree_path_index_rebuilt();
        counters.script_index_full_rebuilt();
        let diff = counters.diff(base);
        assert_eq!(diff.node_view_models_rebuilt, 1);
        assert_eq!(diff.projection_runs, 1);
        assert_eq!(diff.graph_data_replaces, 0);
        assert_eq!(diff.file_tree_full_flattens, 1);
        assert_eq!(diff.file_tree_global_sorts, 1);
        assert_eq!(diff.file_tree_path_index_rebuilds, 1);
        assert_eq!(diff.script_index_full_rebuilds, 1);
        counters.reset();
        assert_eq!(counters.file_tree_full_flattens(), 0);
        assert_eq!(counters.file_tree_global_sorts(), 0);
        assert_eq!(counters.file_tree_path_index_rebuilds(), 0);
        assert_eq!(counters.script_index_full_rebuilds(), 0);
    }
}
