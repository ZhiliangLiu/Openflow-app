use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use media::probe::{ConcatSegment, FfmpegQualityProber, encode_silence_wav};
use project_model::{
    AdoptedDigestRecord, BudgetStatus, CanvasSelectionPrompt, CascadeImpactSummary,
    ContinuityProbeMetrics, ContinuityReport, ContinuityThresholds, Diagnostic, DialogueLine,
    EntityContactSheet, GenerationKind, InstantiatedSubgraph, MatrixShootPlan, MatrixShootSpec,
    ProjectBudgetLedger, RoughCutTimeline, RunLayers, ScriptCanvasLinkIndex, SemanticSnapshot,
    ShotDurationEstimate, ShotMediaOverlay, ShotSourceKind, SpendCategory, SpendEntry,
    StalenessExplanation, SubgraphRecipe, SymbolCategory, SymbolId, TakeAnnotation, TimedCaption,
    VoiceBinding, build_entity_contact_sheet, build_patch_prompt_hint, content_digest_hex,
    escape_xml_attribute, escape_xml_text, estimate_line_speech_ms, estimate_shot_durations,
    evaluate_continuity, explain_staleness, export_capcut_draft_json, export_fcpxml,
    export_otio_json, extract_dialogue_lines, format_srt, is_generation_parameter_name,
    parse_entity, summarize_cascade_impact,
};
use serde::{Deserialize, Serialize};
use types::CancellationToken;
use workspace::{WorkspacePath, WriteMode, WriteOptions};

use crate::project_transaction::{ProjectPatch, ProjectTransaction, TransactionReceipt};
use crate::{
    AdoptSemanticTake, AppError, AppHandle, CascadeMode, RunDisposition, SaveTarget, app_error,
};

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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CascadeRerunDispatch {
    pub launched_nodes: Vec<String>,
    pub skipped_locked_nodes: Vec<String>,
    pub estimated_cost_cents: u64,
    pub budget_status: BudgetStatus,
}

#[derive(Clone, Debug)]
pub struct MatrixShootDispatchResult {
    pub created_nodes: Vec<String>,
    pub total_estimated_cost_cents: u64,
    pub receipt: TransactionReceipt,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScratchAudioTrack {
    pub line_index: usize,
    pub speaker_id: String,
    pub relative_path: String,
    pub duration_ms: u64,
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
        self.probe_and_check_continuity_with_reference(
            node_id,
            take_id,
            media_path,
            None,
            expected_aspect_ratio,
            reference_entity,
            thresholds,
        )
        .await
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "continuity needs the media, an optional reference, aspect ratio, entity, and thresholds"
    )]
    pub async fn probe_and_check_continuity_with_reference(
        &self,
        node_id: impl Into<String>,
        take_id: impl Into<String>,
        media_path: &Path,
        reference_media_path: Option<&Path>,
        expected_aspect_ratio: Option<(u32, u32)>,
        reference_entity: Option<String>,
        thresholds: ContinuityThresholds,
    ) -> Result<ContinuityReport, AppError> {
        let node_id = node_id.into();
        let take_id = take_id.into();
        let (_, root) = self.current_project()?;
        let root_path = root.path().to_path_buf();
        let media_path = media_path.to_path_buf();
        let reference_media_path = reference_media_path.map(Path::to_path_buf);
        self.on_runtime(async move {
            let (probe, visual) = tokio::task::spawn_blocking(move || {
                let media_path = resolve_project_media_path(&root_path, &media_path)
                    .map_err(|_| app_error("media.probe_failed"))?;
                let reference_media_path = match reference_media_path.as_deref() {
                    Some(reference) => Some(
                        resolve_project_media_path(&root_path, reference)
                            .map_err(|_| app_error("media.probe_failed"))?,
                    ),
                    None => None,
                };
                let prober = FfmpegQualityProber::from_system_path()
                    .map_err(|_| app_error("media.capability_unavailable"))?;
                let probe = prober
                    .probe_media_quality(&media_path)
                    .map_err(|_| app_error("media.probe_failed"))?;
                let visual = match reference_media_path.as_deref() {
                    Some(reference) if reference.is_file() => prober
                        .compare_visual_similarity(reference, &media_path)
                        .ok(),
                    _ => None,
                };
                Ok::<_, AppError>((probe, visual))
            })
            .await
            .map_err(|_| app_error("media.probe_failed"))??;
            let metrics = ContinuityProbeMetrics {
                reference_entity,
                upper_region_color_similarity: visual.map(|v| v.upper_region_color_similarity),
                lower_region_color_similarity: visual.map(|v| v.lower_region_color_similarity),
                lighting_delta: visual.map(|v| v.lighting_delta),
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

    pub async fn render_rough_cut_preview(
        &self,
        timeline: &RoughCutTimeline,
    ) -> Result<PathBuf, AppError> {
        let (workspace, root) = self.current_project()?;
        let root_path = root.path().to_path_buf();
        let mut segments = Vec::new();
        for shot in &timeline.shots {
            let Some(visual_raw) = shot.visual_path.as_deref() else {
                continue;
            };
            let Some(visual_path) =
                resolve_optional_project_media_path(&root_path, Path::new(visual_raw))?
            else {
                continue;
            };
            let audio_path = match shot.scratch_audio_path.as_deref() {
                Some(raw) => resolve_optional_project_media_path(&root_path, Path::new(raw))?,
                None => None,
            };
            segments.push(ConcatSegment {
                visual_path,
                is_still_image: shot.source_kind == ShotSourceKind::AnimaticKeyframe,
                duration_ms: shot.duration_ms.max(100),
                audio_path,
            });
        }
        if segments.is_empty() {
            return Err(app_error("creative.rough_cut.no_renderable_media"));
        }

        let keep_path = WorkspacePath::parse(".openflow/previews/.keep")?;
        workspace
            .create_directory(&WorkspacePath::parse(".openflow/previews")?)
            .await?;
        workspace
            .write_with_options(
                &keep_path,
                b"",
                WriteMode::Overwrite { expected: None },
                WriteOptions::default().with_cancel(CancellationToken::new()),
            )
            .await?;

        let width = timeline.width;
        let height = timeline.height;
        let fps = timeline.fps;
        self.on_runtime(async move {
            tokio::task::spawn_blocking(move || {
                let output_path = validate_project_output_path(
                    &root_path,
                    Path::new(".openflow/previews/rough-cut-preview.mp4"),
                )?;
                let prober = FfmpegQualityProber::from_system_path()
                    .map_err(|_| app_error("media.capability_unavailable"))?;
                prober
                    .render_rough_cut(&segments, width, height, fps, &output_path)
                    .map_err(|_| app_error("media.render_failed"))
            })
            .await
            .map_err(|_| app_error("media.render_failed"))?
        })
        .await
    }

    pub async fn rerun_stale_unlocked_nodes(
        &self,
        targets: Vec<SymbolId>,
        default_cost_cents: u64,
        enforce_budget_cap: bool,
    ) -> Result<CascadeRerunDispatch, AppError> {
        let snapshot = self.semantic_snapshot()?;
        let ledger = self.load_budget_ledger()?;
        let digests = self.load_adopted_digests()?;
        let mut per_node_cost = BTreeMap::new();
        for row in snapshot.core().symbols() {
            if row.category() == SymbolCategory::GenerationNode {
                per_node_cost.insert(row.root().as_str().to_owned(), default_cost_cents);
            }
        }
        let (_layers, summary, budget_status) = CreativeWorkflowService::plan_cascade_with_budget(
            snapshot.core(),
            &targets,
            &per_node_cost,
            &digests,
            &ledger,
        )
        .map_err(|_| app_error("project_model.invalid_schema"))?;

        if enforce_budget_cap && is_budget_exceeded(&budget_status) {
            return Err(app_error("creative.budget_exceeded"));
        }

        let mut launched_nodes = Vec::new();
        let mut actual_cost_cents = 0u64;
        if !summary.will_run.is_empty() {
            let mut run_ids = Vec::with_capacity(summary.will_run.len());
            for id in &summary.will_run {
                run_ids.push(
                    SymbolId::parse(id).map_err(|_| app_error("project_model.invalid_schema"))?,
                );
            }
            let quote = self.plan_semantic_run(run_ids)?.result().await?;
            let run_summary = self
                .run_semantic_plan(quote, CascadeMode::Automatic)?
                .result()
                .await?;
            for outcome in run_summary.outcomes() {
                let disposition = outcome.disposition();
                if matches!(
                    disposition,
                    RunDisposition::Reused | RunDisposition::Locked | RunDisposition::Blocked
                ) {
                    continue;
                }
                let node_id = outcome.node().as_str().to_owned();
                let category = snapshot
                    .core()
                    .row(&node_id)
                    .and_then(|row| row.generation_kind())
                    .map(spend_category)
                    .unwrap_or(SpendCategory::Image);
                let take_id = outcome
                    .adopted()
                    .or_else(|| outcome.candidates().first())
                    .map(ToString::to_string)
                    .unwrap_or_else(|| "cascade-rerun".into());
                self.record_budget_spend(SpendEntry {
                    node_id: node_id.clone(),
                    take_id,
                    category,
                    cost_cents: default_cost_cents,
                    adopted: disposition == RunDisposition::Adopted,
                })
                .await?;
                launched_nodes.push(node_id);
                actual_cost_cents = actual_cost_cents.saturating_add(default_cost_cents);
            }
        }

        Ok(CascadeRerunDispatch {
            launched_nodes,
            skipped_locked_nodes: summary.protected_locked,
            estimated_cost_cents: actual_cost_cents,
            budget_status,
        })
    }

    pub async fn dispatch_matrix_shoot(
        &self,
        spec: &MatrixShootSpec,
        enforce_budget_cap: bool,
    ) -> Result<MatrixShootDispatchResult, AppError> {
        let ledger = self.load_budget_ledger()?;
        let budgeted = CreativeWorkflowService::plan_matrix_shoot(spec, &ledger)
            .map_err(|_| app_error("project_model.matrix.invalid"))?;
        if enforce_budget_cap && is_budget_exceeded(&budgeted.budget_status) {
            return Err(app_error("creative.budget_exceeded"));
        }

        let epoch = self.project_epoch()?;
        let snapshot = self.semantic_snapshot()?;
        let target_row = snapshot
            .core()
            .row(&spec.target_node)
            .filter(|row| row.category() == SymbolCategory::GenerationNode)
            .ok_or_else(|| app_error("project_model.matrix.invalid"))?;
        let default_provider = target_row
            .generation_params()
            .and_then(|params| params.provider())
            .map(str::to_owned);
        let default_model = target_row
            .generation_params()
            .and_then(|params| params.model())
            .map(str::to_owned);
        let target_kind = target_row
            .generation_kind()
            .unwrap_or(GenerationKind::Image);
        let mut transaction = ProjectTransaction::new(epoch);
        let mut created_nodes = Vec::with_capacity(budgeted.plan.cells.len());
        let mut paths = BTreeSet::new();

        for cell in &budgeted.plan.cells {
            let node_id = format!("{}_m{}", budgeted.plan.target_node, cell.index + 1);
            SymbolId::parse(&node_id).map_err(|_| app_error("project_model.matrix.invalid"))?;
            let rel_path = format!("nodes/{node_id}.xml");
            let ws_path = WorkspacePath::parse(&rel_path)?;
            if !paths.insert(ws_path.as_str().to_owned()) {
                return Err(app_error("project_model.matrix.duplicate_cell"));
            }

            let mut xml = String::new();
            let kind = target_kind.tag_name();
            xml.push_str(&format!(
                "<{} id=\"{}\" name=\"{}\">\n",
                kind,
                escape_xml_attribute(&node_id),
                escape_xml_attribute(&cell.label)
            ));
            xml.push_str("  <params");
            let mut attributes = BTreeMap::new();
            if let Some(provider) = cell.provider.as_deref().or(default_provider.as_deref()) {
                attributes.insert("provider", provider.to_owned());
            }
            if let Some(model) = cell.model.as_deref().or(default_model.as_deref()) {
                attributes.insert("model", model.to_owned());
            }
            if let Some(seed) = cell.seed {
                attributes.insert("seed", seed.to_string());
            }
            for (key, value) in &cell.parameters {
                if key == "seed" || !is_generation_parameter_name(key) {
                    continue;
                }
                attributes.insert(key.as_str(), value.clone());
            }
            for (key, value) in attributes {
                xml.push_str(&format!(" {}=\"{}\"", key, escape_xml_attribute(&value)));
            }
            xml.push_str(" />\n");
            xml.push_str(&format!(
                "  <prompt>{}</prompt>\n",
                escape_xml_text(&cell.prompt)
            ));
            xml.push_str(&format!("</{}>\n", kind));

            transaction =
                transaction.with_patch(ProjectPatch::write(ws_path, xml.into_bytes(), None));
            created_nodes.push(node_id);
        }

        let receipt = self
            .commit_project_edit(transaction, CancellationToken::new())
            .await?;

        for (cell, node_id) in budgeted.plan.cells.iter().zip(created_nodes.iter()) {
            self.record_budget_spend(SpendEntry {
                node_id: node_id.clone(),
                take_id: format!("matrix-cell-{}", cell.index + 1),
                category: spend_category(target_kind),
                cost_cents: cell.estimated_cost_cents,
                adopted: false,
            })
            .await?;
        }

        Ok(MatrixShootDispatchResult {
            created_nodes,
            total_estimated_cost_cents: budgeted.plan.total_estimated_cost_cents,
            receipt,
        })
    }

    pub async fn export_dialogue_srt_to_path(
        &self,
        lines: &[DialogueLine],
        output_path: &Path,
    ) -> Result<usize, AppError> {
        let mut cursor_ms = 0u64;
        let mut captions = Vec::with_capacity(lines.len());
        for line in lines {
            let duration_ms = estimate_line_speech_ms(&line.text);
            captions.push(TimedCaption {
                start_ms: cursor_ms,
                end_ms: cursor_ms + duration_ms,
                speaker_id: Some(line.speaker_id.clone()),
                text: line.text.clone(),
            });
            cursor_ms += duration_ms;
        }
        let srt = format_srt(&captions);
        let len = srt.len();
        let target = SaveTarget::new(output_path.to_path_buf());
        crate::adapters::project_export::save_bytes_as(
            srt.as_bytes(),
            &target,
            CancellationToken::new(),
        )
        .await?;
        Ok(len)
    }

    pub async fn bind_entity_voice(
        &self,
        entity_id: &SymbolId,
        voice: VoiceBinding,
    ) -> Result<TransactionReceipt, AppError> {
        let snapshot = self.semantic_snapshot()?;
        let row = snapshot
            .core()
            .row(entity_id.as_str())
            .ok_or_else(|| app_error("project_model.ref.root_missing"))?;
        let rel_path = WorkspacePath::parse(row.file())?;
        let (workspace, _root) = self.current_project()?;
        let content = workspace
            .read_limited(&rel_path, 4 * 1024 * 1024, &CancellationToken::new())
            .await?;
        let (bytes, revision) = content.into_parts();
        let source =
            String::from_utf8(bytes).map_err(|_| app_error("project_model.invalid_schema"))?;
        let parsed = parse_entity(&source, row.revision());
        let entity = parsed
            .into_parts()
            .0
            .ok_or_else(|| app_error("project_model.invalid_schema"))?
            .with_voice(voice);
        let updated_xml = entity.to_xml();
        let epoch = self.project_epoch()?;
        let transaction = ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
            rel_path,
            updated_xml.into_bytes(),
            Some(revision),
        ));
        self.commit_project_edit(transaction, CancellationToken::new())
            .await
    }

    pub async fn synthesize_scratch_audio_tracks(
        &self,
        lines: &[DialogueLine],
        measured_audio_ms: &BTreeMap<usize, u64>,
    ) -> Result<Vec<ScratchAudioTrack>, AppError> {
        let (workspace, _root) = self.current_project()?;
        let audio_directory = WorkspacePath::parse(".openflow/audio-scratch")?;
        workspace.create_directory(&audio_directory).await?;
        let mut tracks = Vec::with_capacity(lines.len());
        for (index, line) in lines.iter().enumerate() {
            let duration_ms = measured_audio_ms
                .get(&index)
                .copied()
                .unwrap_or_else(|| estimate_line_speech_ms(&line.text));
            let wav_bytes = encode_silence_wav(duration_ms, 16_000);
            let rel_str = format!(".openflow/audio-scratch/line_{:03}.wav", index + 1);
            let ws_path = WorkspacePath::parse(&rel_str)?;
            workspace
                .write_with_options(
                    &ws_path,
                    &wav_bytes,
                    WriteMode::Overwrite { expected: None },
                    WriteOptions::default().with_cancel(CancellationToken::new()),
                )
                .await?;
            tracks.push(ScratchAudioTrack {
                line_index: index,
                speaker_id: line.speaker_id.clone(),
                relative_path: rel_str,
                duration_ms,
            });
        }
        Ok(tracks)
    }
}

fn is_budget_exceeded(status: &BudgetStatus) -> bool {
    matches!(
        status,
        BudgetStatus::ExceedsPerRunCap { .. } | BudgetStatus::ExceedsProjectCap { .. }
    )
}

fn spend_category(kind: GenerationKind) -> SpendCategory {
    match kind {
        GenerationKind::Text => SpendCategory::Text,
        GenerationKind::Image => SpendCategory::Image,
        GenerationKind::Video => SpendCategory::Video,
        GenerationKind::Audio => SpendCategory::Audio,
        _ => SpendCategory::Image,
    }
}

fn resolve_project_media_path(root: &Path, candidate: &Path) -> Result<PathBuf, AppError> {
    let canonical_root =
        std::fs::canonicalize(root).map_err(|_| app_error("media.render_failed"))?;
    let relative = project_relative_path(root, &canonical_root, candidate)?;
    let mut current = canonical_root.clone();
    let mut has_segment = false;
    for component in relative.components() {
        match component {
            Component::Normal(segment) => {
                has_segment = true;
                current.push(segment);
                let metadata = std::fs::symlink_metadata(&current)
                    .map_err(|_| app_error("media.render_failed"))?;
                if metadata.file_type().is_symlink() {
                    return Err(app_error("media.render_failed"));
                }
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(app_error("media.render_failed"));
            }
        }
    }
    if !has_segment {
        return Err(app_error("media.render_failed"));
    }
    let canonical_target =
        std::fs::canonicalize(&current).map_err(|_| app_error("media.render_failed"))?;
    if !canonical_target.starts_with(&canonical_root) || canonical_target == canonical_root {
        return Err(app_error("media.render_failed"));
    }
    let metadata = std::fs::symlink_metadata(&canonical_target)
        .map_err(|_| app_error("media.render_failed"))?;
    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
        return Err(app_error("media.render_failed"));
    }
    Ok(canonical_target)
}

fn resolve_optional_project_media_path(
    root: &Path,
    candidate: &Path,
) -> Result<Option<PathBuf>, AppError> {
    let canonical_root =
        std::fs::canonicalize(root).map_err(|_| app_error("media.render_failed"))?;
    let relative = project_relative_path(root, &canonical_root, candidate)?;
    let mut current = canonical_root.clone();
    let mut has_segment = false;
    for component in relative.components() {
        match component {
            Component::Normal(segment) => {
                has_segment = true;
                current.push(segment);
                match std::fs::symlink_metadata(&current) {
                    Ok(metadata) if metadata.file_type().is_symlink() => {
                        return Err(app_error("media.render_failed"));
                    }
                    Ok(_) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        return Ok(None);
                    }
                    Err(_) => return Err(app_error("media.render_failed")),
                }
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(app_error("media.render_failed"));
            }
        }
    }
    if !has_segment {
        return Err(app_error("media.render_failed"));
    }
    let canonical_target =
        std::fs::canonicalize(&current).map_err(|_| app_error("media.render_failed"))?;
    if !canonical_target.starts_with(&canonical_root) || canonical_target == canonical_root {
        return Err(app_error("media.render_failed"));
    }
    let metadata = std::fs::symlink_metadata(&canonical_target)
        .map_err(|_| app_error("media.render_failed"))?;
    if metadata.file_type().is_symlink() {
        return Err(app_error("media.render_failed"));
    }
    if !metadata.file_type().is_file() {
        return Ok(None);
    }
    Ok(Some(canonical_target))
}

fn validate_project_output_path(root: &Path, relative: &Path) -> Result<PathBuf, AppError> {
    if relative.is_absolute() {
        return Err(app_error("media.render_failed"));
    }
    let canonical_root =
        std::fs::canonicalize(root).map_err(|_| app_error("media.render_failed"))?;
    let Some(file_name) = relative.file_name() else {
        return Err(app_error("media.render_failed"));
    };
    let parent = relative.parent().unwrap_or_else(|| Path::new(""));
    let mut current = canonical_root.clone();
    for component in parent.components() {
        match component {
            Component::Normal(segment) => {
                current.push(segment);
                let metadata = std::fs::symlink_metadata(&current)
                    .map_err(|_| app_error("media.render_failed"))?;
                if metadata.file_type().is_symlink() || !metadata.file_type().is_dir() {
                    return Err(app_error("media.render_failed"));
                }
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(app_error("media.render_failed"));
            }
        }
    }
    let canonical_parent =
        std::fs::canonicalize(&current).map_err(|_| app_error("media.render_failed"))?;
    if !canonical_parent.starts_with(&canonical_root) {
        return Err(app_error("media.render_failed"));
    }
    let target = canonical_parent.join(file_name);
    match std::fs::symlink_metadata(&target) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
                return Err(app_error("media.render_failed"));
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err(app_error("media.render_failed")),
    }
    Ok(target)
}

fn project_relative_path<'a>(
    root: &Path,
    canonical_root: &Path,
    candidate: &'a Path,
) -> Result<&'a Path, AppError> {
    if candidate
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(app_error("media.render_failed"));
    }
    if candidate.is_absolute() {
        candidate
            .strip_prefix(canonical_root)
            .or_else(|_| candidate.strip_prefix(root))
            .map_err(|_| app_error("media.render_failed"))
    } else {
        Ok(candidate)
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

    #[test]
    fn project_media_and_output_paths_reject_traversal_and_symlinks() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("project");
        let outside = dir.path().join("outside.mp4");
        std::fs::create_dir_all(root.join(".openflow/previews")).expect("previews");
        std::fs::write(&outside, b"outside").expect("write outside");
        let inside = root.join("shot.mp4");
        std::fs::write(&inside, b"inside").expect("write inside");

        assert!(resolve_project_media_path(&root, Path::new("shot.mp4")).is_ok());
        assert!(resolve_project_media_path(&root, Path::new("../outside.mp4")).is_err());
        assert!(resolve_project_media_path(&root, &outside).is_err());
        assert!(
            validate_project_output_path(
                &root,
                Path::new(".openflow/previews/rough-cut-preview.mp4")
            )
            .is_ok()
        );
        assert!(validate_project_output_path(&root, Path::new("../outside.mp4")).is_err());

        #[cfg(unix)]
        {
            let link_in = root.join("link.mp4");
            std::os::unix::fs::symlink(&outside, &link_in).expect("symlink in");
            assert!(resolve_project_media_path(&root, Path::new("link.mp4")).is_err());
            assert!(resolve_optional_project_media_path(&root, Path::new("link.mp4")).is_err());

            let link_out = root.join(".openflow/previews/rough-cut-preview.mp4");
            std::os::unix::fs::symlink(&outside, &link_out).expect("symlink out");
            assert!(
                validate_project_output_path(
                    &root,
                    Path::new(".openflow/previews/rough-cut-preview.mp4")
                )
                .is_err()
            );
        }
    }
}
