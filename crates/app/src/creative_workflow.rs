use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use media::probe::FfmpegQualityProber;
use project_model::{
    AdoptedDigestRecord, BudgetStatus, CanvasSelectionPrompt, CascadeImpactSummary,
    ContinuityProbeMetrics, ContinuityReport, ContinuityThresholds, Diagnostic, DialogueLine,
    EntityContactSheet, InstantiatedSubgraph, MatrixShootPlan, MatrixShootSpec,
    ProjectBudgetLedger, RoughCutTimeline, RunLayers, ScriptCanvasLinkIndex, SemanticSnapshot,
    ShotDurationEstimate, ShotMediaOverlay, SpendEntry, StalenessExplanation, SubgraphRecipe,
    SymbolCategory, SymbolId, TakeAnnotation, TimedCaption, build_entity_contact_sheet,
    build_patch_prompt_hint, content_digest_hex, estimate_line_speech_ms, estimate_shot_durations,
    evaluate_continuity, explain_staleness, export_capcut_draft_json, export_fcpxml,
    export_otio_json, extract_dialogue_lines, format_srt, summarize_cascade_impact,
};
use serde::{Deserialize, Serialize};
use types::CancellationToken;
use workspace::WorkspacePath;

use crate::project_transaction::{ProjectPatch, ProjectTransaction, TransactionReceipt};
use crate::{AdoptSemanticTake, AppError, AppHandle, SaveTarget, app_error};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum NleExportFormat {
    Otio,
    Fcpxml,
    CapCutDraft,
}

impl NleExportFormat {
    pub fn file_extension(self) -> &'static str {
        match self {
            Self::Otio => "otio",
            Self::Fcpxml => "fcpxml",
            Self::CapCutDraft => "json",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetedMatrixPlan {
    pub plan: MatrixShootPlan,
    pub budget_status: BudgetStatus,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioFirstPlan {
    pub dialogue_lines: Vec<DialogueLine>,
    pub shot_estimates: Vec<ShotDurationEstimate>,
    pub srt_preview: String,
}

#[derive(Clone, Debug, Default)]
pub struct CreativeWorkflowService;

impl CreativeWorkflowService {
    pub fn explain_node_staleness(
        snapshot: &SemanticSnapshot,
        node: &SymbolId,
        previous: Option<&AdoptedDigestRecord>,
    ) -> Option<StalenessExplanation> {
        explain_staleness(snapshot, node, previous)
    }

    pub fn plan_cascade_with_budget(
        snapshot: &SemanticSnapshot,
        targets: &[SymbolId],
        per_node_cost_cents: &BTreeMap<String, u64>,
        previous_records: &BTreeMap<String, AdoptedDigestRecord>,
        ledger: &ProjectBudgetLedger,
    ) -> Result<(RunLayers, CascadeImpactSummary, BudgetStatus), Diagnostic> {
        let (layers, summary) =
            summarize_cascade_impact(snapshot, targets, per_node_cost_cents, previous_records)?;
        let budget = ledger.evaluate_planned_run(summary.estimated_run_cost_cents);
        Ok((layers, summary, budget))
    }

    pub fn plan_matrix_shoot(
        spec: &MatrixShootSpec,
        ledger: &ProjectBudgetLedger,
    ) -> Result<BudgetedMatrixPlan, Diagnostic> {
        let plan = spec.expand()?;
        let budget_status = ledger.evaluate_planned_run(plan.total_estimated_cost_cents);
        Ok(BudgetedMatrixPlan {
            plan,
            budget_status,
        })
    }

    pub fn compile_pin_to_fix_hint(annotations: &[TakeAnnotation]) -> String {
        build_patch_prompt_hint(annotations)
    }

    pub fn project_rough_cut(
        title: impl Into<String>,
        snapshot: &SemanticSnapshot,
        ordered_shots: &[SymbolId],
        overlays: &BTreeMap<String, ShotMediaOverlay>,
        default_shot_duration_ms: u64,
    ) -> RoughCutTimeline {
        RoughCutTimeline::project(
            title,
            snapshot,
            ordered_shots,
            overlays,
            default_shot_duration_ms,
        )
    }

    pub fn export_rough_cut(timeline: &RoughCutTimeline, format: NleExportFormat) -> String {
        match format {
            NleExportFormat::Otio => export_otio_json(timeline),
            NleExportFormat::Fcpxml => export_fcpxml(timeline),
            NleExportFormat::CapCutDraft => export_capcut_draft_json(timeline),
        }
    }

    pub fn instantiate_recipe(
        recipe: &SubgraphRecipe,
        instance_prefix: &str,
        provided_params: &BTreeMap<String, String>,
        origin_x: f32,
        origin_y: f32,
    ) -> Result<InstantiatedSubgraph, Vec<Diagnostic>> {
        recipe.instantiate(instance_prefix, provided_params, origin_x, origin_y)
    }

    pub fn build_script_canvas_index(
        documents: &BTreeMap<String, String>,
        known_nodes: &BTreeSet<String>,
    ) -> ScriptCanvasLinkIndex {
        ScriptCanvasLinkIndex::build(documents, known_nodes)
    }

    pub fn plan_audio_first(
        script_markdown: &str,
        measured_audio_ms: &BTreeMap<usize, u64>,
        padding_ms: u64,
        min_shot_ms: u64,
        max_shot_ms: u64,
    ) -> AudioFirstPlan {
        let dialogue_lines = extract_dialogue_lines(script_markdown);
        let shot_estimates = estimate_shot_durations(
            &dialogue_lines,
            measured_audio_ms,
            padding_ms,
            min_shot_ms,
            max_shot_ms,
        );

        let mut captions = Vec::with_capacity(dialogue_lines.len());
        let mut cursor_ms = 0u64;
        for line in &dialogue_lines {
            let dur = measured_audio_ms
                .get(&line.index)
                .copied()
                .unwrap_or_else(|| estimate_line_speech_ms(&line.text))
                .max(300);
            captions.push(TimedCaption {
                start_ms: cursor_ms,
                end_ms: cursor_ms.saturating_add(dur),
                speaker_id: Some(line.speaker_id.clone()),
                text: line.text.clone(),
            });
            cursor_ms = cursor_ms.saturating_add(dur);
        }
        let srt_preview = format_srt(&captions);

        AudioFirstPlan {
            dialogue_lines,
            shot_estimates,
            srt_preview,
        }
    }

    pub fn check_take_continuity(
        node_id: impl Into<String>,
        take_id: impl Into<String>,
        metrics: &ContinuityProbeMetrics,
        thresholds: ContinuityThresholds,
    ) -> ContinuityReport {
        evaluate_continuity(node_id, take_id, metrics, thresholds)
    }

    pub fn entity_contact_sheet(
        snapshot: &SemanticSnapshot,
        entity_id: &SymbolId,
        adopted_media_by_node: &BTreeMap<String, String>,
    ) -> EntityContactSheet {
        build_entity_contact_sheet(snapshot, entity_id, adopted_media_by_node)
    }

    pub fn compile_canvas_inline_prompt(
        prompt: &CanvasSelectionPrompt,
        snapshot: &SemanticSnapshot,
    ) -> Result<String, Diagnostic> {
        prompt.compile_agent_prompt(snapshot)
    }

    pub fn adopted_digest_record(
        snapshot: &SemanticSnapshot,
        node: &SymbolId,
    ) -> Option<AdoptedDigestRecord> {
        let row = snapshot.row(node.as_str())?;
        if row.category() != SymbolCategory::GenerationNode {
            return None;
        }
        let prompt_digest = row.generation_prompt().map(content_digest_hex);
        let params_digest = row
            .generation_params()
            .map(|params| content_digest_hex(&format!("{params:?}")));
        let mut upstream_revisions = BTreeMap::new();
        let mut media_digests = BTreeMap::new();
        for dependency in snapshot.dependencies(node) {
            if let Some(dependency_row) = snapshot.row(dependency.as_str()) {
                upstream_revisions.insert(
                    dependency.as_str().to_owned(),
                    dependency_row.revision().to_owned(),
                );
                if let Some(media_path) = dependency_row.media_source() {
                    let digest = snapshot
                        .facts()
                        .get(media_path)
                        .and_then(|entry| entry.source_digest())
                        .map(str::to_owned)
                        .unwrap_or_else(|| content_digest_hex(dependency_row.revision()));
                    media_digests.insert(media_path.to_owned(), digest);
                }
            }
        }
        Some(AdoptedDigestRecord {
            prompt_digest,
            params_digest,
            upstream_revisions,
            media_digests,
        })
    }
}

impl AppHandle {
    pub fn load_budget_ledger(&self) -> Result<ProjectBudgetLedger, AppError> {
        Ok(self.local_project_state()?.budget_ledger())
    }

    pub async fn record_budget_spend(
        &self,
        entry: SpendEntry,
    ) -> Result<ProjectBudgetLedger, AppError> {
        let mut local = self.local_project_state()?;
        let mut ledger = local.budget_ledger();
        ledger.record(entry);
        local.set_budget_ledger(&ledger);
        self.save_local_project_state(local).await?;
        Ok(ledger)
    }

    pub fn load_adopted_digests(&self) -> Result<BTreeMap<String, AdoptedDigestRecord>, AppError> {
        Ok(self.local_project_state()?.adopted_digests())
    }

    pub async fn save_adopted_digest(
        &self,
        node_id: String,
        record: AdoptedDigestRecord,
    ) -> Result<(), AppError> {
        let mut local = self.local_project_state()?;
        let mut digests = local.adopted_digests();
        digests.insert(node_id, record);
        local.set_adopted_digests(&digests);
        self.save_local_project_state(local).await
    }

    pub async fn save_adopted_digest_for_node(&self, node: &SymbolId) -> Result<(), AppError> {
        let snapshot = self.semantic_snapshot()?;
        let record = CreativeWorkflowService::adopted_digest_record(snapshot.core(), node)
            .ok_or_else(|| app_error("project_model.ref.root_missing"))?;
        self.save_adopted_digest(node.as_str().to_owned(), record)
            .await
    }

    pub async fn adopt_semantic_take_by_id(
        &self,
        node_id: &str,
        take_id: &str,
    ) -> Result<TransactionReceipt, AppError> {
        let node =
            SymbolId::parse(node_id).map_err(|_| app_error("project_model.invalid_schema"))?;
        let epoch = self.project_epoch()?;
        let takes = self
            .semantic_candidate_takes(node.clone())?
            .result()
            .await?;
        let candidate = takes
            .into_iter()
            .find(|take| take.id().to_string() == take_id)
            .ok_or_else(|| app_error("app.task_not_resumable"))?;
        let snapshot = self.semantic_snapshot()?;
        let request =
            AdoptSemanticTake::new(epoch, node, candidate.id().clone(), snapshot.version());
        self.adopt_semantic_take(request, CancellationToken::new())
            .await
    }

    pub fn load_subgraph_recipes(&self) -> Result<Vec<SubgraphRecipe>, AppError> {
        Ok(self.local_project_state()?.subgraph_recipes())
    }

    pub async fn save_subgraph_recipe(&self, recipe: SubgraphRecipe) -> Result<(), AppError> {
        if recipe.validate().is_err() {
            return Err(app_error("project_model.recipe.invalid"));
        }
        let mut local = self.local_project_state()?;
        let mut recipes = local.subgraph_recipes();
        if let Some(existing) = recipes.iter_mut().find(|r| r.id == recipe.id) {
            *existing = recipe;
        } else {
            recipes.push(recipe);
        }
        local.set_subgraph_recipes(&recipes);
        self.save_local_project_state(local).await
    }

    pub async fn commit_instantiated_recipe(
        &self,
        instantiated: &InstantiatedSubgraph,
    ) -> Result<TransactionReceipt, AppError> {
        if instantiated.nodes.is_empty() {
            return Err(app_error("project_model.recipe.empty_nodes"));
        }
        let epoch = self.project_epoch()?;
        let mut transaction = ProjectTransaction::new(epoch);
        let mut paths = BTreeSet::new();
        for draft in &instantiated.nodes {
            let path = WorkspacePath::parse(&draft.relative_path)?;
            if !paths.insert(path.as_str().to_owned()) {
                return Err(app_error("project_model.recipe.duplicate_node"));
            }
            transaction = transaction.with_patch(ProjectPatch::write(
                path,
                draft.xml_content.clone().into_bytes(),
                None,
            ));
        }
        self.commit_project_edit(transaction, CancellationToken::new())
            .await
    }

    pub async fn probe_and_check_continuity(
        &self,
        node_id: impl Into<String>,
        take_id: impl Into<String>,
        media_path: &Path,
        expected_aspect_ratio: Option<(u32, u32)>,
        reference_entity: Option<String>,
        thresholds: ContinuityThresholds,
    ) -> Result<ContinuityReport, AppError> {
        let node_id = node_id.into();
        let take_id = take_id.into();
        let media_path = media_path.to_path_buf();
        self.on_runtime(async move {
            let probe = tokio::task::spawn_blocking(move || {
                let prober = FfmpegQualityProber::from_system_path()
                    .map_err(|_| app_error("media.capability_unavailable"))?;
                prober
                    .probe_media_quality(&media_path)
                    .map_err(|_| app_error("media.probe_failed"))
            })
            .await
            .map_err(|_| app_error("media.probe_failed"))??;
            let metrics = ContinuityProbeMetrics {
                reference_entity,
                face_similarity: None,
                wardrobe_similarity: None,
                lighting_delta: None,
                expected_aspect_ratio,
                actual_dimensions: probe.width.zip(probe.height),
                black_frame_ratio: probe.black_frame_ratio,
                peak_audio_dbfs: probe.peak_audio_dbfs,
            };
            Ok(CreativeWorkflowService::check_take_continuity(
                node_id, take_id, &metrics, thresholds,
            ))
        })
        .await
    }

    pub async fn export_rough_cut_to_path(
        &self,
        timeline: &RoughCutTimeline,
        format: NleExportFormat,
        output_path: &Path,
    ) -> Result<usize, AppError> {
        let payload = CreativeWorkflowService::export_rough_cut(timeline, format);
        let len = payload.len();
        let target = SaveTarget::new(output_path.to_path_buf());
        crate::adapters::project_export::save_bytes_as(
            payload.as_bytes(),
            &target,
            CancellationToken::new(),
        )
        .await?;
        Ok(len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use project_model::{BudgetPolicy, MatrixAxis, MatrixModelOption};

    #[test]
    fn audio_first_and_nle_export_work_end_to_end() {
        let plan = CreativeWorkflowService::plan_audio_first(
            "# Shot 1\n@{char_a}：今晚行动。\n",
            &BTreeMap::from([(0, 1800)]),
            500,
            2000,
            8000,
        );
        assert_eq!(plan.dialogue_lines.len(), 1);
        assert_eq!(plan.shot_estimates[0].recommended_video_duration_ms, 2300);
        assert!(plan.srt_preview.contains("00:00:00,000 --> 00:00:01,800"));

        let s1 = SymbolId::parse("shot_01").expect("valid");
        let tl = CreativeWorkflowService::project_rough_cut(
            "Test Cut",
            &SemanticSnapshot::empty(),
            &[s1],
            &BTreeMap::new(),
            3000,
        );
        let fcpxml = CreativeWorkflowService::export_rough_cut(&tl, NleExportFormat::Fcpxml);
        assert!(fcpxml.contains("Test Cut"));
        assert_eq!(NleExportFormat::Otio.file_extension(), "otio");
    }

    #[test]
    fn matrix_plan_respects_budget_cap() {
        let spec = MatrixShootSpec {
            target_node: "shot_01".into(),
            base_prompt: "Rainy alley".into(),
            default_cost_cents: 100,
            axes: vec![MatrixAxis::Model {
                label: "Models".into(),
                candidates: vec![
                    MatrixModelOption {
                        provider: "p1".into(),
                        model: "m1".into(),
                        estimated_cost_cents: 300,
                    },
                    MatrixModelOption {
                        provider: "p2".into(),
                        model: "m2".into(),
                        estimated_cost_cents: 400,
                    },
                ],
            }],
        };
        let ledger = ProjectBudgetLedger::new(BudgetPolicy {
            per_run_soft_cap_cents: Some(500),
            project_soft_cap_cents: Some(2000),
            warn_threshold_percent: 80,
        });
        let planned = CreativeWorkflowService::plan_matrix_shoot(&spec, &ledger).expect("ok");
        assert!(matches!(
            planned.budget_status,
            BudgetStatus::ExceedsPerRunCap {
                run_cost_cents: 700,
                cap_cents: 500
            }
        ));
    }
}
