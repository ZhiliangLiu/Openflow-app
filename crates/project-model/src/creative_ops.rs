use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::contracts::{
    Diagnostic, DiagnosticCode, NodeKey, SemanticSnapshot, Severity, SymbolId,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ContinuityIssueKind {
    UpperRegionColorDrift,
    LowerRegionColorMismatch,
    LightingJump,
    AspectRatioMismatch,
    BlackFrameDetected,
    AudioClipping,
}

impl ContinuityIssueKind {
    pub fn diagnostic_code(self) -> DiagnosticCode {
        match self {
            Self::UpperRegionColorDrift => {
                DiagnosticCode::new("project_model.continuity.upper_region_color_drift")
            }
            Self::LowerRegionColorMismatch => {
                DiagnosticCode::new("project_model.continuity.lower_region_color_mismatch")
            }
            Self::LightingJump => DiagnosticCode::new("project_model.continuity.lighting_jump"),
            Self::AspectRatioMismatch => {
                DiagnosticCode::new("project_model.continuity.aspect_ratio_mismatch")
            }
            Self::BlackFrameDetected => DiagnosticCode::new("project_model.continuity.black_frame"),
            Self::AudioClipping => DiagnosticCode::new("project_model.continuity.audio_clipping"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ContinuityCheck {
    VisualReference,
    AspectRatio,
    BlackFrames,
    AudioLevel,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContinuityIssue {
    pub kind: ContinuityIssueKind,
    pub severity: String,
    pub reference_entity: Option<String>,
    pub score: f32,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContinuityReport {
    pub node_id: String,
    pub take_id: String,
    pub passed: bool,
    #[serde(default)]
    pub unchecked: Vec<ContinuityCheck>,
    pub issues: Vec<ContinuityIssue>,
}

impl ContinuityReport {
    pub fn is_complete(&self) -> bool {
        self.unchecked.is_empty()
    }

    pub fn to_diagnostics(&self, revision: &str) -> Vec<Diagnostic> {
        self.issues
            .iter()
            .map(|issue| {
                let severity = if issue.severity == "error" {
                    Severity::Error
                } else {
                    Severity::Warning
                };
                let mut diag = Diagnostic::new(
                    issue.kind.diagnostic_code(),
                    severity,
                    0..0,
                    revision.to_string(),
                )
                .with_field(self.node_id.clone())
                .with_expected(issue.message.clone());
                if let Some(entity) = issue.reference_entity.as_deref() {
                    diag = diag.with_field(format!("{}:{entity}", self.node_id));
                }
                diag
            })
            .collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ContinuityProbeMetrics {
    pub reference_entity: Option<String>,
    pub upper_region_color_similarity: Option<f32>,
    pub lower_region_color_similarity: Option<f32>,
    pub lighting_delta: Option<f32>,
    pub expected_aspect_ratio: Option<(u32, u32)>,
    pub actual_dimensions: Option<(u32, u32)>,
    pub black_frame_ratio: Option<f32>,
    pub peak_audio_dbfs: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContinuityThresholds {
    pub min_upper_region_color_similarity: f32,
    pub min_lower_region_color_similarity: f32,
    pub max_lighting_delta: f32,
    pub max_aspect_ratio_error: f32,
    pub max_black_frame_ratio: f32,
    pub max_peak_audio_dbfs: f32,
}

impl Default for ContinuityThresholds {
    fn default() -> Self {
        Self {
            min_upper_region_color_similarity: 0.72,
            min_lower_region_color_similarity: 0.68,
            max_lighting_delta: 0.35,
            max_aspect_ratio_error: 0.03,
            max_black_frame_ratio: 0.08,
            max_peak_audio_dbfs: -0.5,
        }
    }
}

pub fn evaluate_continuity(
    node_id: impl Into<String>,
    take_id: impl Into<String>,
    metrics: &ContinuityProbeMetrics,
    thresholds: ContinuityThresholds,
) -> ContinuityReport {
    let mut issues = Vec::new();

    if let Some(sim) = metrics.upper_region_color_similarity
        && (sim.is_nan() || sim < thresholds.min_upper_region_color_similarity)
    {
        issues.push(ContinuityIssue {
            kind: ContinuityIssueKind::UpperRegionColorDrift,
            severity: "warning".into(),
            reference_entity: metrics.reference_entity.clone(),
            score: sim,
            message: format!(
                "Upper-region color similarity {:.2} is below threshold {:.2}",
                sim, thresholds.min_upper_region_color_similarity
            ),
        });
    }

    if let Some(sim) = metrics.lower_region_color_similarity
        && (sim.is_nan() || sim < thresholds.min_lower_region_color_similarity)
    {
        issues.push(ContinuityIssue {
            kind: ContinuityIssueKind::LowerRegionColorMismatch,
            severity: "warning".into(),
            reference_entity: metrics.reference_entity.clone(),
            score: sim,
            message: format!(
                "Lower-region color similarity {:.2} is below threshold {:.2}",
                sim, thresholds.min_lower_region_color_similarity
            ),
        });
    }

    if let Some(delta) = metrics.lighting_delta
        && (delta.is_nan() || delta > thresholds.max_lighting_delta)
    {
        issues.push(ContinuityIssue {
            kind: ContinuityIssueKind::LightingJump,
            severity: "warning".into(),
            reference_entity: metrics.reference_entity.clone(),
            score: delta,
            message: format!(
                "Lighting jump {:.2} exceeds threshold {:.2}",
                delta, thresholds.max_lighting_delta
            ),
        });
    }

    let mut aspect_ratio_checked = false;
    if let (Some((ew, eh)), Some((aw, ah))) =
        (metrics.expected_aspect_ratio, metrics.actual_dimensions)
        && ew > 0
        && eh > 0
        && aw > 0
        && ah > 0
    {
        aspect_ratio_checked = true;
        let expected = (ew as f32) / (eh as f32);
        let actual = (aw as f32) / (ah as f32);
        let rel_err = (actual - expected).abs() / expected;
        if rel_err > thresholds.max_aspect_ratio_error {
            issues.push(ContinuityIssue {
                kind: ContinuityIssueKind::AspectRatioMismatch,
                severity: "error".into(),
                reference_entity: None,
                score: rel_err,
                message: format!(
                    "Actual {aw}x{ah} deviates {:.1}% from expected {ew}:{eh}",
                    rel_err * 100.0
                ),
            });
        }
    }

    if let Some(ratio) = metrics.black_frame_ratio
        && (ratio.is_nan() || ratio > thresholds.max_black_frame_ratio)
    {
        issues.push(ContinuityIssue {
            kind: ContinuityIssueKind::BlackFrameDetected,
            severity: "error".into(),
            reference_entity: None,
            score: ratio,
            message: format!(
                "Black frames cover {:.1}% of clip (limit {:.1}%)",
                ratio * 100.0,
                thresholds.max_black_frame_ratio * 100.0
            ),
        });
    }

    if let Some(peak) = metrics.peak_audio_dbfs
        && (peak.is_nan() || peak > thresholds.max_peak_audio_dbfs)
    {
        issues.push(ContinuityIssue {
            kind: ContinuityIssueKind::AudioClipping,
            severity: "warning".into(),
            reference_entity: None,
            score: peak,
            message: format!(
                "Audio peak {:.1} dBFS exceeds safe ceiling {:.1} dBFS",
                peak, thresholds.max_peak_audio_dbfs
            ),
        });
    }

    let mut unchecked = Vec::new();
    let visual_reference_checked = metrics.upper_region_color_similarity.is_some()
        || metrics.lower_region_color_similarity.is_some()
        || metrics.lighting_delta.is_some();
    if !visual_reference_checked {
        unchecked.push(ContinuityCheck::VisualReference);
    }
    if !aspect_ratio_checked {
        unchecked.push(ContinuityCheck::AspectRatio);
    }
    if metrics.black_frame_ratio.is_none() {
        unchecked.push(ContinuityCheck::BlackFrames);
    }
    if metrics.peak_audio_dbfs.is_none() {
        unchecked.push(ContinuityCheck::AudioLevel);
    }

    let passed = issues.is_empty() && unchecked.is_empty();
    ContinuityReport {
        node_id: node_id.into(),
        take_id: take_id.into(),
        passed,
        unchecked,
        issues,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactSheetEntry {
    pub node_id: String,
    pub display_name: String,
    pub file: String,
    pub adopted_media_path: Option<String>,
    pub locked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityContactSheet {
    pub entity_id: String,
    pub entity_name: String,
    pub entries: Vec<ContactSheetEntry>,
}

pub fn build_entity_contact_sheet(
    snapshot: &SemanticSnapshot,
    entity_id: &SymbolId,
    adopted_media_by_node: &BTreeMap<String, String>,
) -> EntityContactSheet {
    let entity_name = snapshot
        .row(entity_id.as_str())
        .map(|r| r.display_name().to_string())
        .unwrap_or_else(|| entity_id.as_str().to_string());

    let mut entries = Vec::new();
    for node_row in snapshot.generation_nodes() {
        if !references_entity(snapshot, &node_row.node_key(), entity_id) {
            continue;
        }
        let node_id = node_row.root().as_str().to_string();
        entries.push(ContactSheetEntry {
            adopted_media_path: adopted_media_by_node.get(&node_id).cloned(),
            node_id,
            display_name: node_row.display_name().to_string(),
            file: node_row.file().to_string(),
            locked: node_row.generation_locked(),
        });
    }
    entries.sort_by(|a, b| a.node_id.cmp(&b.node_id));

    EntityContactSheet {
        entity_id: entity_id.as_str().to_string(),
        entity_name,
        entries,
    }
}

fn references_entity(snapshot: &SemanticSnapshot, node: &NodeKey, entity_id: &SymbolId) -> bool {
    let mut visited = BTreeSet::new();
    let mut stack = vec![node.clone()];
    while let Some(current) = stack.pop() {
        for dependency in snapshot.dependencies_in(&current) {
            if dependency.id().as_str() == entity_id.as_str() {
                return true;
            }
            if visited.insert(dependency.clone()) {
                stack.push(dependency.clone());
            }
        }
    }
    false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[non_exhaustive]
pub enum SpendCategory {
    Text,
    Image,
    Video,
    Audio,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpendEntry {
    pub node_id: String,
    pub take_id: String,
    pub category: SpendCategory,
    pub cost_cents: u64,
    pub adopted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetPolicy {
    pub per_run_soft_cap_cents: Option<u64>,
    pub project_soft_cap_cents: Option<u64>,
    pub warn_threshold_percent: u8,
}

impl Default for BudgetPolicy {
    fn default() -> Self {
        Self {
            per_run_soft_cap_cents: Some(2_000),
            project_soft_cap_cents: Some(20_000),
            warn_threshold_percent: 80,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum BudgetStatus {
    WithinBudget,
    ApproachingCap {
        projected_total_cents: u64,
        cap_cents: u64,
    },
    ExceedsPerRunCap {
        run_cost_cents: u64,
        cap_cents: u64,
    },
    ExceedsProjectCap {
        projected_total_cents: u64,
        cap_cents: u64,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectBudgetLedger {
    pub policy: BudgetPolicy,
    pub entries: Vec<SpendEntry>,
}

impl ProjectBudgetLedger {
    pub fn new(policy: BudgetPolicy) -> Self {
        Self {
            policy,
            entries: Vec::new(),
        }
    }

    pub fn record(&mut self, entry: SpendEntry) {
        self.entries.push(entry);
    }

    pub fn total_spend_cents(&self) -> u64 {
        self.entries
            .iter()
            .map(|e| e.cost_cents)
            .fold(0u64, u64::saturating_add)
    }

    pub fn spend_by_category(&self) -> BTreeMap<SpendCategory, u64> {
        let mut map = BTreeMap::new();
        for e in &self.entries {
            let slot = map.entry(e.category).or_insert(0u64);
            *slot = slot.saturating_add(e.cost_cents);
        }
        map
    }

    pub fn waste_rate(&self) -> f32 {
        let total = self.total_spend_cents();
        if total == 0 {
            return 0.0;
        }
        let discarded: u64 = self
            .entries
            .iter()
            .filter(|e| !e.adopted)
            .map(|e| e.cost_cents)
            .fold(0u64, u64::saturating_add);
        (discarded as f32) / (total as f32)
    }

    pub fn evaluate_planned_run(&self, run_cost_cents: u64) -> BudgetStatus {
        if let Some(cap) = self.policy.per_run_soft_cap_cents
            && run_cost_cents > cap
        {
            return BudgetStatus::ExceedsPerRunCap {
                run_cost_cents,
                cap_cents: cap,
            };
        }

        let projected_u128 = (self.total_spend_cents() as u128) + (run_cost_cents as u128);
        let projected = u64::try_from(projected_u128).unwrap_or(u64::MAX);
        if let Some(cap) = self.policy.project_soft_cap_cents {
            if projected_u128 > cap as u128 {
                return BudgetStatus::ExceedsProjectCap {
                    projected_total_cents: projected,
                    cap_cents: cap,
                };
            }
            let warn_pct = self.policy.warn_threshold_percent.min(100) as u128;
            if cap > 0
                && projected_u128 > 0
                && projected_u128.saturating_mul(100) >= (cap as u128).saturating_mul(warn_pct)
            {
                return BudgetStatus::ApproachingCap {
                    projected_total_cents: projected,
                    cap_cents: cap,
                };
            }
        }

        BudgetStatus::WithinBudget
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanvasSelectionPrompt {
    pub selected_nodes: Vec<String>,
    pub instruction: String,
    pub respect_locked_nodes: bool,
}

impl CanvasSelectionPrompt {
    pub fn compile_agent_prompt(&self, snapshot: &SemanticSnapshot) -> Result<String, Diagnostic> {
        if self.selected_nodes.is_empty() {
            return Err(Diagnostic::new(
                DiagnosticCode::new("project_model.canvas_prompt.empty_selection"),
                Severity::Error,
                0..0,
                String::new(),
            )
            .with_field("selected_nodes")
            .with_expected("at least one selected canvas node"));
        }
        let instruction = self.instruction.trim();
        if instruction.is_empty() {
            return Err(Diagnostic::new(
                DiagnosticCode::new("project_model.canvas_prompt.empty_instruction"),
                Severity::Error,
                0..0,
                String::new(),
            )
            .with_field("instruction")
            .with_expected("a non-empty editing instruction"));
        }

        let mut unique = BTreeSet::new();
        let mut targets = Vec::new();
        let mut protected = Vec::new();
        for raw_id in &self.selected_nodes {
            let id = raw_id.trim();
            if id.is_empty() || !unique.insert(id.to_string()) {
                continue;
            }
            if let Some(row) = snapshot.row(id) {
                let line = format!("- @{{{id}}} ({}, file: {})", row.display_name(), row.file());
                if self.respect_locked_nodes && row.generation_locked() {
                    protected.push(line);
                } else {
                    targets.push(line);
                }
            } else {
                targets.push(format!("- @{{{id}}}"));
            }
        }
        if targets.is_empty() {
            if protected.is_empty() {
                return Err(Diagnostic::new(
                    DiagnosticCode::new("project_model.canvas_prompt.empty_selection"),
                    Severity::Error,
                    0..0,
                    String::new(),
                )
                .with_field("selected_nodes")
                .with_expected("at least one selected canvas node"));
            }
            return Err(Diagnostic::new(
                DiagnosticCode::new("project_model.canvas_prompt.all_locked"),
                Severity::Error,
                0..0,
                String::new(),
            )
            .with_field("selected_nodes")
            .with_expected("at least one unlocked selected canvas node"));
        }

        let mut lines = Vec::new();
        lines.push("Scoped Canvas Selection Edit:".to_string());
        lines.push(format!("Instruction: {instruction}"));
        if self.respect_locked_nodes {
            lines.push("Constraint: Do NOT modify locked (pinned) nodes.".to_string());
        }
        lines.push("Target nodes:".to_string());
        lines.extend(targets);
        if !protected.is_empty() {
            lines.push("Protected locked nodes (do NOT modify):".to_string());
            lines.extend(protected);
        }

        Ok(lines.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continuity_linter_flags_drift_and_clipping() {
        let report = evaluate_continuity(
            "shot_05",
            "take_2",
            &ContinuityProbeMetrics {
                reference_entity: Some("char_lin".into()),
                upper_region_color_similarity: Some(0.55),
                lower_region_color_similarity: Some(0.85),
                lighting_delta: Some(0.20),
                expected_aspect_ratio: Some((16, 9)),
                actual_dimensions: Some((1920, 1080)),
                black_frame_ratio: Some(0.0),
                peak_audio_dbfs: Some(-0.1),
            },
            ContinuityThresholds::default(),
        );
        assert!(!report.passed);
        assert!(report.is_complete());
        assert_eq!(report.issues.len(), 2);
        assert_eq!(
            report.issues[0].kind,
            ContinuityIssueKind::UpperRegionColorDrift
        );
        assert_eq!(report.issues[1].kind, ContinuityIssueKind::AudioClipping);
    }

    #[test]
    fn continuity_with_missing_probe_data_is_not_reported_as_passed() {
        let report = evaluate_continuity(
            "shot_05",
            "take_2",
            &ContinuityProbeMetrics {
                expected_aspect_ratio: Some((16, 9)),
                actual_dimensions: Some((1920, 1080)),
                ..Default::default()
            },
            ContinuityThresholds::default(),
        );
        assert!(report.issues.is_empty());
        assert!(!report.passed);
        assert!(!report.is_complete());
        assert_eq!(
            report.unchecked,
            vec![
                ContinuityCheck::VisualReference,
                ContinuityCheck::BlackFrames,
                ContinuityCheck::AudioLevel,
            ]
        );
    }

    #[test]
    fn continuity_with_every_check_and_no_issues_passes() {
        let report = evaluate_continuity(
            "shot_05",
            "take_2",
            &ContinuityProbeMetrics {
                upper_region_color_similarity: Some(0.90),
                lower_region_color_similarity: Some(0.90),
                lighting_delta: Some(0.05),
                expected_aspect_ratio: Some((16, 9)),
                actual_dimensions: Some((1920, 1080)),
                black_frame_ratio: Some(0.0),
                peak_audio_dbfs: Some(-6.0),
                ..Default::default()
            },
            ContinuityThresholds::default(),
        );
        assert!(report.issues.is_empty());
        assert!(report.is_complete());
        assert!(report.passed);
    }

    #[test]
    fn continuity_marks_aspect_ratio_unchecked_when_dimension_is_zero() {
        let report = evaluate_continuity(
            "shot_01",
            "take_01",
            &ContinuityProbeMetrics {
                upper_region_color_similarity: Some(0.9),
                expected_aspect_ratio: Some((16, 0)),
                actual_dimensions: Some((1920, 1080)),
                black_frame_ratio: Some(0.0),
                peak_audio_dbfs: Some(-6.0),
                ..Default::default()
            },
            ContinuityThresholds::default(),
        );
        assert!(report.unchecked.contains(&ContinuityCheck::AspectRatio));
        assert!(!report.passed);
    }

    #[test]
    fn budget_ledger_computes_waste_rate_and_enforces_caps() {
        let mut ledger = ProjectBudgetLedger::new(BudgetPolicy {
            per_run_soft_cap_cents: Some(500),
            project_soft_cap_cents: Some(1000),
            warn_threshold_percent: 80,
        });
        ledger.record(SpendEntry {
            node_id: "shot_01".into(),
            take_id: "t1".into(),
            category: SpendCategory::Video,
            cost_cents: 200,
            adopted: false,
        });
        ledger.record(SpendEntry {
            node_id: "shot_01".into(),
            take_id: "t2".into(),
            category: SpendCategory::Video,
            cost_cents: 200,
            adopted: true,
        });

        assert_eq!(ledger.total_spend_cents(), 400);
        assert!((ledger.waste_rate() - 0.5).abs() < 0.01);
        assert!(matches!(
            ledger.evaluate_planned_run(450),
            BudgetStatus::ApproachingCap { .. }
        ));
        assert!(matches!(
            ledger.evaluate_planned_run(600),
            BudgetStatus::ExceedsPerRunCap { .. }
        ));
    }

    #[test]
    fn canvas_selection_prompt_compiles_bounded_context() {
        let prompt = CanvasSelectionPrompt {
            selected_nodes: vec!["shot_01".into(), "shot_02".into()],
            instruction: "Unify lighting to rainy neon night".into(),
            respect_locked_nodes: true,
        };
        let compiled = prompt
            .compile_agent_prompt(&SemanticSnapshot::empty())
            .expect("valid prompt");
        assert!(compiled.contains("@{shot_01}"));
        assert!(compiled.contains("Do NOT modify locked"));
    }
}
