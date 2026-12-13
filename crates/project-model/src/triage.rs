use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::contracts::{Diagnostic, DiagnosticCode, Severity, SymbolId};

pub const MAX_MATRIX_CELLS: usize = 24;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum MatrixAxis {
    Model {
        label: String,
        candidates: Vec<MatrixModelOption>,
    },
    PromptSuffix {
        label: String,
        variants: Vec<String>,
    },
    Seed {
        label: String,
        seeds: Vec<u64>,
    },
    Parameter {
        name: String,
        values: Vec<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatrixModelOption {
    pub provider: String,
    pub model: String,
    pub estimated_cost_cents: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatrixShootSpec {
    pub target_node: String,
    pub base_prompt: String,
    pub default_cost_cents: u64,
    pub axes: Vec<MatrixAxis>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatrixCell {
    pub index: usize,
    pub label: String,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub prompt: String,
    pub seed: Option<u64>,
    pub parameters: BTreeMap<String, String>,
    pub estimated_cost_cents: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatrixShootPlan {
    pub target_node: String,
    pub cells: Vec<MatrixCell>,
    pub total_estimated_cost_cents: u64,
}

impl MatrixCell {
    pub fn prompt_suffix(&self, spec: &MatrixShootSpec) -> String {
        let mut index = self.index;
        let mut suffixes = Vec::new();
        for axis in spec.axes.iter().rev() {
            let count = match axis {
                MatrixAxis::Model { candidates, .. } => candidates.len(),
                MatrixAxis::PromptSuffix { variants, .. } => {
                    if let Some(slot) = index.checked_rem(variants.len()) {
                        let suffix = variants[slot].trim();
                        if !suffix.is_empty() {
                            suffixes.push(suffix);
                        }
                    }
                    variants.len()
                }
                MatrixAxis::Seed { seeds, .. } => seeds.len(),
                MatrixAxis::Parameter { values, .. } => values.len(),
            };
            let Some(parent) = index.checked_div(count) else {
                return String::new();
            };
            index = parent;
        }
        suffixes.reverse();
        suffixes.join(" · ")
    }
}

impl MatrixShootSpec {
    pub fn expand(&self) -> Result<MatrixShootPlan, Diagnostic> {
        SymbolId::parse(&self.target_node)?;

        if self.axes.is_empty() {
            return Err(Diagnostic::new(
                DiagnosticCode::new("project_model.matrix.empty_axes"),
                Severity::Error,
                0..0,
                String::new(),
            )
            .with_field("axes")
            .with_expected("at least one matrix axis"));
        }

        let mut cells = vec![MatrixCell {
            index: 0,
            label: String::new(),
            provider: None,
            model: None,
            prompt: self.base_prompt.clone(),
            seed: None,
            parameters: BTreeMap::new(),
            estimated_cost_cents: self.default_cost_cents,
        }];

        for axis in &self.axes {
            let axis_len = match axis {
                MatrixAxis::Model { candidates, .. } => {
                    if candidates.is_empty() {
                        return Err(empty_axis_diagnostic("model"));
                    }
                    candidates.len()
                }
                MatrixAxis::PromptSuffix { variants, .. } => {
                    if variants.is_empty() {
                        return Err(empty_axis_diagnostic("prompt_suffix"));
                    }
                    variants.len()
                }
                MatrixAxis::Seed { seeds, .. } => {
                    if seeds.is_empty() {
                        return Err(empty_axis_diagnostic("seed"));
                    }
                    seeds.len()
                }
                MatrixAxis::Parameter { name, values } => {
                    if values.is_empty() {
                        return Err(empty_axis_diagnostic(name));
                    }
                    values.len()
                }
            };
            if cells.len().saturating_mul(axis_len) > MAX_MATRIX_CELLS {
                return Err(Diagnostic::new(
                    DiagnosticCode::new("project_model.matrix.too_many_cells"),
                    Severity::Error,
                    0..0,
                    String::new(),
                )
                .with_field("axes")
                .with_expected(format!("at most {MAX_MATRIX_CELLS} expanded cells")));
            }
            let mut next = Vec::with_capacity(cells.len() * axis_len);
            match axis {
                MatrixAxis::Model { candidates, .. } => {
                    for base in &cells {
                        for opt in candidates {
                            let mut cell = base.clone();
                            cell.provider = Some(opt.provider.clone());
                            cell.model = Some(opt.model.clone());
                            cell.estimated_cost_cents = opt.estimated_cost_cents;
                            append_label(
                                &mut cell.label,
                                &format!("{}/{}", opt.provider, opt.model),
                            );
                            next.push(cell);
                        }
                    }
                }
                MatrixAxis::PromptSuffix { variants, .. } => {
                    for base in &cells {
                        for (idx, suffix) in variants.iter().enumerate() {
                            let mut cell = base.clone();
                            let trimmed = suffix.trim();
                            if !trimmed.is_empty() {
                                if !cell.prompt.is_empty() {
                                    cell.prompt.push('\n');
                                }
                                cell.prompt.push_str(trimmed);
                            }
                            append_label(&mut cell.label, &format!("P{}", idx + 1));
                            next.push(cell);
                        }
                    }
                }
                MatrixAxis::Seed { seeds, .. } => {
                    for base in &cells {
                        for &seed in seeds {
                            let mut cell = base.clone();
                            cell.seed = Some(seed);
                            cell.parameters.insert("seed".to_string(), seed.to_string());
                            append_label(&mut cell.label, &format!("seed:{seed}"));
                            next.push(cell);
                        }
                    }
                }
                MatrixAxis::Parameter { name, values } => {
                    for base in &cells {
                        for val in values {
                            let mut cell = base.clone();
                            cell.parameters.insert(name.clone(), val.clone());
                            append_label(&mut cell.label, &format!("{name}={val}"));
                            next.push(cell);
                        }
                    }
                }
            }

            cells = next;
        }

        for (i, cell) in cells.iter_mut().enumerate() {
            cell.index = i;
        }

        let total_estimated_cost_cents = cells
            .iter()
            .map(|c| c.estimated_cost_cents)
            .fold(0u64, u64::saturating_add);

        Ok(MatrixShootPlan {
            target_node: self.target_node.clone(),
            cells,
            total_estimated_cost_cents,
        })
    }
}

fn empty_axis_diagnostic(field: &str) -> Diagnostic {
    Diagnostic::new(
        DiagnosticCode::new("project_model.matrix.empty_axis_values"),
        Severity::Error,
        0..0,
        String::new(),
    )
    .with_field(field)
    .with_expected("at least one candidate value")
}

fn append_label(target: &mut String, part: &str) {
    if !target.is_empty() {
        target.push_str(" · ");
    }
    target.push_str(part);
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct NormalizedRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl NormalizedRect {
    pub fn clamped(x: f32, y: f32, width: f32, height: f32) -> Self {
        let x = if x.is_nan() { 0.0 } else { x.clamp(0.0, 1.0) };
        let y = if y.is_nan() { 0.0 } else { y.clamp(0.0, 1.0) };
        let max_w = (1.0 - x).max(0.0);
        let max_h = (1.0 - y).max(0.0);
        let width = if width.is_nan() {
            0.0
        } else {
            width.clamp(0.0, max_w)
        };
        let height = if height.is_nan() {
            0.0
        } else {
            height.clamp(0.0, max_h)
        };
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum AnnotationCategory {
    Anatomy,
    Wardrobe,
    FaceDrift,
    Lighting,
    Composition,
    Motion,
    Artifact,
    Other,
}

impl AnnotationCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Anatomy => "anatomy",
            Self::Wardrobe => "wardrobe",
            Self::FaceDrift => "face_drift",
            Self::Lighting => "lighting",
            Self::Composition => "composition",
            Self::Motion => "motion",
            Self::Artifact => "artifact",
            Self::Other => "other",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TakeAnnotation {
    pub id: String,
    pub take_id: String,
    pub timestamp_ms: Option<u64>,
    pub region: Option<NormalizedRect>,
    pub category: AnnotationCategory,
    pub note: String,
}

pub fn build_patch_prompt_hint(annotations: &[TakeAnnotation]) -> String {
    if annotations.is_empty() {
        return String::new();
    }
    let mut lines = Vec::with_capacity(annotations.len() + 1);
    lines.push("Fix the following observed defects from the previous take:".to_string());
    for (idx, ann) in annotations.iter().enumerate() {
        let mut prefix = format!("{}. [{}]", idx + 1, ann.category.as_str());
        if let Some(ts) = ann.timestamp_ms {
            let secs = (ts as f64) / 1000.0;
            prefix.push_str(&format!(" @{secs:.2}s"));
        }
        if let Some(rect) = ann.region {
            prefix.push_str(&format!(
                " region({:.0}%,{:.0}%,{:.0}%x{:.0}%)",
                rect.x * 100.0,
                rect.y * 100.0,
                rect.width * 100.0,
                rect.height * 100.0
            ));
        }
        lines.push(format!("{prefix}: {}", ann.note.trim()));
    }
    lines.join("\n")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TakeDecision {
    Pending,
    Shortlisted,
    Rejected,
    Adopted,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LightboxTake {
    pub take_id: String,
    pub label: String,
    pub media_path: String,
    pub duration_ms: Option<u64>,
    pub decision: TakeDecision,
    pub annotations: Vec<TakeAnnotation>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TriageCommand {
    FocusSlot(usize),
    ToggleShortlistActive,
    RejectActive,
    AdoptActive,
    ToggleSyncedPlayback,
    SeekAllMs(u64),
    StepFrames { delta: i32, fps: u32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TakeLightboxSession {
    pub node_id: String,
    pub takes: Vec<LightboxTake>,
    pub active_index: usize,
    pub synced_playing: bool,
    pub playhead_ms: u64,
    pub loop_playback: bool,
}

impl TakeLightboxSession {
    pub fn new(node_id: impl Into<String>, takes: Vec<LightboxTake>) -> Self {
        Self {
            node_id: node_id.into(),
            takes,
            active_index: 0,
            synced_playing: false,
            playhead_ms: 0,
            loop_playback: true,
        }
    }

    pub fn active_take(&self) -> Option<&LightboxTake> {
        self.takes.get(self.active_index)
    }

    pub fn max_duration_ms(&self) -> u64 {
        self.takes
            .iter()
            .filter_map(|t| t.duration_ms)
            .max()
            .unwrap_or(0)
    }

    pub fn add_annotation(&mut self, annotation: TakeAnnotation) -> bool {
        if let Some(take) = self
            .takes
            .iter_mut()
            .find(|t| t.take_id == annotation.take_id)
        {
            take.annotations.push(annotation);
            true
        } else {
            false
        }
    }

    pub fn apply(&mut self, command: TriageCommand) -> Option<String> {
        match command {
            TriageCommand::FocusSlot(slot) => {
                if slot < self.takes.len() {
                    self.active_index = slot;
                }
                None
            }
            TriageCommand::ToggleShortlistActive => {
                let take = self.takes.get_mut(self.active_index)?;
                take.decision = match take.decision {
                    TakeDecision::Shortlisted => TakeDecision::Pending,
                    TakeDecision::Adopted => TakeDecision::Adopted,
                    TakeDecision::Pending | TakeDecision::Rejected => TakeDecision::Shortlisted,
                };
                Some(take.take_id.clone())
            }
            TriageCommand::RejectActive => {
                let take_id = {
                    let take = self.takes.get_mut(self.active_index)?;
                    if take.decision == TakeDecision::Adopted {
                        return None;
                    }
                    take.decision = TakeDecision::Rejected;
                    take.take_id.clone()
                };
                self.advance_to_next_non_rejected();
                Some(take_id)
            }
            TriageCommand::AdoptActive => {
                let take = self.takes.get(self.active_index)?;
                if take.decision == TakeDecision::Adopted {
                    return None;
                }
                for (i, take) in self.takes.iter_mut().enumerate() {
                    if i == self.active_index {
                        take.decision = TakeDecision::Adopted;
                    } else if take.decision == TakeDecision::Adopted {
                        take.decision = TakeDecision::Shortlisted;
                    }
                }
                self.takes.get(self.active_index).map(|t| t.take_id.clone())
            }
            TriageCommand::ToggleSyncedPlayback => {
                self.synced_playing = !self.synced_playing;
                None
            }
            TriageCommand::SeekAllMs(ms) => {
                let cap = self.max_duration_ms();
                self.playhead_ms = if cap > 0 { ms.min(cap) } else { ms };
                None
            }
            TriageCommand::StepFrames { delta, fps } => {
                let fps = u64::from(fps.max(1));
                let frame_ms = (1000u64 / fps).max(1) as i128;
                let step = (delta as i128).saturating_mul(frame_ms);
                let target = (self.playhead_ms as i128).saturating_add(step);
                let cap = self.max_duration_ms();
                let upper = if cap > 0 {
                    cap as i128
                } else {
                    u64::MAX as i128
                };
                self.playhead_ms = target.clamp(0, upper) as u64;
                None
            }
        }
    }

    fn advance_to_next_non_rejected(&mut self) {
        let len = self.takes.len();
        if len == 0 {
            return;
        }
        for offset in 1..=len {
            let idx = (self.active_index + offset) % len;
            if self.takes[idx].decision != TakeDecision::Rejected {
                self.active_index = idx;
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix_expand_computes_cartesian_product_and_cost() {
        let spec = MatrixShootSpec {
            target_node: "shot_01".to_string(),
            base_prompt: "Hero walks in rain".to_string(),
            default_cost_cents: 20,
            axes: vec![
                MatrixAxis::Model {
                    label: "Model".to_string(),
                    candidates: vec![
                        MatrixModelOption {
                            provider: "seedance".to_string(),
                            model: "v1".to_string(),
                            estimated_cost_cents: 30,
                        },
                        MatrixModelOption {
                            provider: "minimax".to_string(),
                            model: "h3".to_string(),
                            estimated_cost_cents: 50,
                        },
                    ],
                },
                MatrixAxis::PromptSuffix {
                    label: "Camera".to_string(),
                    variants: vec!["slow push-in".to_string(), "low-angle tracking".to_string()],
                },
            ],
        };

        let plan = spec.expand().expect("valid matrix");
        assert_eq!(plan.cells.len(), 4);
        assert_eq!(plan.total_estimated_cost_cents, 30 * 2 + 50 * 2);
        assert!(plan.cells[0].prompt.contains("slow push-in"));
        assert_eq!(plan.cells[0].prompt_suffix(&spec), "slow push-in");
        assert_eq!(plan.cells[3].prompt_suffix(&spec), "low-angle tracking");
        assert_eq!(plan.cells[3].model.as_deref(), Some("h3"));

        let mut layered = spec;
        layered.axes.push(MatrixAxis::Seed {
            label: "Seed".into(),
            seeds: vec![1, 2],
        });
        layered.axes.push(MatrixAxis::PromptSuffix {
            label: "Light".into(),
            variants: vec!["  ".into(), " side light ".into()],
        });
        let plan = layered.expand().expect("layered matrix");
        assert_eq!(plan.cells[4].prompt_suffix(&layered), "low-angle tracking");
        assert_eq!(
            plan.cells[7].prompt_suffix(&layered),
            "low-angle tracking · side light"
        );
    }

    #[test]
    fn matrix_expand_enforces_cell_cap() {
        let spec = MatrixShootSpec {
            target_node: "shot_01".to_string(),
            base_prompt: "test".to_string(),
            default_cost_cents: 10,
            axes: vec![
                MatrixAxis::Seed {
                    label: "Seeds".to_string(),
                    seeds: (1..=6).collect(),
                },
                MatrixAxis::PromptSuffix {
                    label: "Prompts".to_string(),
                    variants: vec!["a".into(), "b".into(), "c".into(), "d".into(), "e".into()],
                },
            ],
        };

        let err = spec.expand().expect_err("30 cells exceeds cap");
        assert_eq!(err.code().as_str(), "project_model.matrix.too_many_cells");
    }

    #[test]
    fn lightbox_keyboard_triage_and_pin_to_fix() {
        let mut session = TakeLightboxSession::new(
            "shot_01",
            vec![
                LightboxTake {
                    take_id: "t1".into(),
                    label: "Take 1".into(),
                    media_path: "results/t1.mp4".into(),
                    duration_ms: Some(4000),
                    decision: TakeDecision::Pending,
                    annotations: Vec::new(),
                },
                LightboxTake {
                    take_id: "t2".into(),
                    label: "Take 2".into(),
                    media_path: "results/t2.mp4".into(),
                    duration_ms: Some(5000),
                    decision: TakeDecision::Pending,
                    annotations: Vec::new(),
                },
            ],
        );

        session.apply(TriageCommand::RejectActive);
        assert_eq!(session.takes[0].decision, TakeDecision::Rejected);
        assert_eq!(session.active_index, 1);

        session.apply(TriageCommand::AdoptActive);
        assert_eq!(session.takes[1].decision, TakeDecision::Adopted);
        assert_eq!(session.apply(TriageCommand::AdoptActive), None);
        assert_eq!(session.apply(TriageCommand::RejectActive), None);
        assert_eq!(session.takes[1].decision, TakeDecision::Adopted);

        session.apply(TriageCommand::StepFrames { delta: 12, fps: 24 });
        assert_eq!(session.playhead_ms, 492);

        let hint = build_patch_prompt_hint(&[TakeAnnotation {
            id: "a1".into(),
            take_id: "t1".into(),
            timestamp_ms: Some(2300),
            region: Some(NormalizedRect::clamped(0.2, 0.3, 0.4, 0.5)),
            category: AnnotationCategory::Wardrobe,
            note: "jacket color changed from black to blue".into(),
        }]);
        assert!(hint.contains("[wardrobe] @2.30s"));
        assert!(hint.contains("jacket color changed"));
    }
}
