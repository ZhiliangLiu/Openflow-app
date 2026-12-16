use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use media::probe::{
    ConcatAudio, ConcatSegment, FfmpegQualityProber, MediaProbeError, encode_silence_wav,
};
use project_model::{
    AdoptedDigestRecord, BudgetStatus, CanvasSelectionPrompt, CascadeImpactSummary,
    ContinuityProbeMetrics, ContinuityReport, ContinuityThresholds, Diagnostic, DialogueLine,
    EntityContactSheet, GenerationKind, IncrementalScriptCanvasIndex, InstantiatedSubgraph,
    MatrixCell, MatrixShootPlan, MatrixShootSpec, ProjectBudgetLedger, RoughCutTimeline, RunLayers,
    ScriptCanvasLinkIndex, SemanticSnapshot, ShotDurationEstimate, ShotMediaOverlay,
    ShotSourceKind, SpendCategory, SpendEntry, StalenessExplanation, SubgraphRecipe,
    SymbolCategory, SymbolId, TakeAnnotation, TimedCaption, VoiceBinding,
    build_entity_contact_sheet, build_patch_prompt_hint, content_digest_hex, escape_xml_attribute,
    escape_xml_text, estimate_line_speech_ms, estimate_shot_durations, evaluate_continuity,
    explain_staleness, export_capcut_draft_json, export_fcpxml, export_otio_json,
    extract_dialogue_lines, format_srt, is_generation_parameter_name, parse_entity,
    summarize_cascade_impact,
};
use serde::{Deserialize, Serialize};
use types::CancellationToken;
use uuid::Uuid;
use workspace::{Workspace, WorkspacePath, WriteMode, WriteOptions};

use crate::project_transaction::{ProjectPatch, ProjectTransaction, TransactionReceipt};
use crate::{
    AdoptSemanticTake, AppError, AppHandle, CascadeMode, ProjectLocalState, ProviderPrice,
    RunDisposition, RunQuoteReason, SaveTarget, SkipReason, app_error,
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
    pub batch_id: String,
    pub total_estimated_cost_cents: u64,
    pub generation_error: Option<AppError>,
    pub receipt: TransactionReceipt,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScratchAudioTrack {
    pub line_index: usize,
    pub speaker_id: String,
    pub relative_path: String,
    pub duration_ms: u64,
    pub is_placeholder: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct BudgetReservation {
    batch_id: String,
    node_id: String,
    take_id: String,
    category: SpendCategory,
    cost_cents: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    runtime_nonce: Option<String>,
}

const BUDGET_RESERVATIONS_KEY: &str = "budget_reservations";

fn current_runtime_nonce() -> &'static str {
    static NONCE: OnceLock<String> = OnceLock::new();
    NONCE.get_or_init(|| Uuid::new_v4().to_string()).as_str()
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

    pub fn build_incremental_script_canvas_index(
        documents: &BTreeMap<String, String>,
        known_nodes: &BTreeSet<String>,
    ) -> IncrementalScriptCanvasIndex {
        IncrementalScriptCanvasIndex::from_documents(documents, known_nodes)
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

    pub fn apply_scratch_audio_placeholders(
        timeline: &RoughCutTimeline,
        lines: &[DialogueLine],
        tracks: &[ScratchAudioTrack],
    ) -> RoughCutTimeline {
        let mut updated = timeline.clone();
        let mut track_by_text = BTreeMap::new();
        for track in tracks {
            if let Some(line) = lines.iter().find(|line| line.index == track.line_index) {
                track_by_text.insert(line.text.as_str(), track);
            }
        }
        for shot in &mut updated.shots {
            let matched = shot
                .subtitle_text
                .as_deref()
                .and_then(|text| track_by_text.get(text).copied())
                .or_else(|| tracks.get(shot.order));
            let Some(track) = matched else {
                continue;
            };
            shot.scratch_audio_path = Some(track.relative_path.clone());
            let duration_ms = track.duration_ms.max(100);
            shot.duration_ms = duration_ms;
            shot.out_point_ms = shot.in_point_ms.saturating_add(duration_ms);
        }
        let mut cursor_ms = 0u64;
        for shot in &mut updated.shots {
            shot.start_on_timeline_ms = cursor_ms;
            cursor_ms = cursor_ms.saturating_add(shot.duration_ms);
        }
        updated.total_duration_ms = cursor_ms;
        for (index, cut_point) in updated.cut_points.iter_mut().enumerate() {
            if let Some(shot) = updated.shots.get(index + 1) {
                cut_point.cut_time_ms = shot.start_on_timeline_ms;
            }
        }
        updated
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
        node: &project_model::NodeKey,
    ) -> Option<AdoptedDigestRecord> {
        let row = snapshot.row_in_scope(node.scope(), node.id().as_str())?;
        if row.category() != SymbolCategory::GenerationNode {
            return None;
        }
        let prompt_digest = row.generation_prompt().map(content_digest_hex);
        let params_digest = row
            .generation_params()
            .map(|params| content_digest_hex(&format!("{params:?}")));
        let mut upstream_revisions = BTreeMap::new();
        let mut media_digests = BTreeMap::new();
        for dependency in snapshot.dependencies_in(node) {
            if let Some(dependency_row) = snapshot.row_in_scope(dependency.scope(), dependency.id().as_str()) {
                upstream_revisions.insert(
                    dependency.to_string(),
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
            consumed_references: Vec::new(),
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
        self.update_local_project_state(move |local| {
            let mut ledger = local.budget_ledger();
            ledger.record(entry);
            local.set_budget_ledger(&ledger);
            Ok(ledger)
        })
        .await
    }

    async fn reserve_budget_batch(
        &self,
        mut entries: Vec<BudgetReservation>,
        enforce_budget_cap: bool,
    ) -> Result<(ProjectBudgetLedger, BudgetStatus), AppError> {
        let nonce = current_runtime_nonce().to_owned();
        for entry in &mut entries {
            if entry.runtime_nonce.is_none() {
                entry.runtime_nonce = Some(nonce.clone());
            }
        }
        self.update_local_project_state(move |local| {
            let ledger = local.budget_ledger();
            let mut reservations = budget_reservations(local);
            let already_reserved = reservations
                .iter()
                .map(|reservation| reservation.cost_cents)
                .fold(0u64, u64::saturating_add);
            let requested = entries
                .iter()
                .map(|reservation| reservation.cost_cents)
                .fold(0u64, u64::saturating_add);
            let status = ledger.evaluate_planned_run(already_reserved.saturating_add(requested));
            if enforce_budget_cap && is_budget_exceeded(&status) {
                return Err(app_error("creative.budget_exceeded"));
            }
            reservations.extend(entries);
            store_budget_reservations(local, &reservations)?;
            Ok((ledger, status))
        })
        .await
    }

    async fn settle_budget_batch(
        &self,
        batch_id: String,
        settled: Vec<SpendEntry>,
    ) -> Result<(ProjectBudgetLedger, BudgetStatus), AppError> {
        self.update_local_project_state(move |local| {
            let mut ledger = local.budget_ledger();
            let mut reservations = budget_reservations(local);
            reservations.retain(|reservation| reservation.batch_id != batch_id);
            for entry in settled {
                ledger.record(entry);
            }
            local.set_budget_ledger(&ledger);
            store_budget_reservations(local, &reservations)?;
            let remaining_reserved = reservations
                .iter()
                .map(|reservation| reservation.cost_cents)
                .fold(0u64, u64::saturating_add);
            let status = ledger.evaluate_planned_run(remaining_reserved);
            Ok((ledger, status))
        })
        .await
    }

    async fn release_budget_batch(&self, batch_id: String) -> Result<(), AppError> {
        self.update_local_project_state(move |local| {
            let mut reservations = budget_reservations(local);
            reservations.retain(|reservation| reservation.batch_id != batch_id);
            store_budget_reservations(local, &reservations)
        })
        .await
    }

    pub fn load_adopted_digests(
        &self,
    ) -> Result<BTreeMap<project_model::NodeKey, AdoptedDigestRecord>, AppError> {
        Ok(self.local_project_state()?.adopted_digests())
    }

    pub async fn save_adopted_digest(
        &self,
        node_id: project_model::NodeKey,
        record: AdoptedDigestRecord,
    ) -> Result<(), AppError> {
        self.update_local_project_state(move |local| {
            let mut digests = local.adopted_digests();
            digests.insert(node_id, record);
            local.set_adopted_digests(&digests);
            Ok(())
        })
        .await
    }

    pub async fn save_adopted_digest_for_node(
        &self,
        node: &project_model::NodeKey,
    ) -> Result<(), AppError> {
        let (workspace, semantic) = self.semantic_workspace()?;
        let project_id = semantic.manifest().id().clone();
        let binding = crate::adoption_binding::read_adoption_binding(
            &workspace,
            &project_id,
            node,
            &CancellationToken::new(),
        )
        .await?;
        let record = match binding.and_then(|(active, _)| active.consumed_summary) {
            Some(summary) => summary,
            None => {
                let snapshot = self.semantic_snapshot()?;
                CreativeWorkflowService::adopted_digest_record(snapshot.core(), node)
                    .ok_or_else(|| app_error("project_model.ref.root_missing"))?
            }
        };
        self.save_adopted_digest(node.clone(), record)
            .await
    }

    pub async fn adopt_semantic_take_by_id(
        &self,
        node_id: &str,
        take_id: &str,
    ) -> Result<TransactionReceipt, AppError> {
        let node = crate::semantic::parse_node_key_text(node_id)
            .ok_or_else(|| app_error("project_model.invalid_schema"))?;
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
        self.update_local_project_state(move |local| {
            let mut recipes = local.subgraph_recipes();
            if let Some(existing) = recipes
                .iter_mut()
                .find(|candidate| candidate.id == recipe.id)
            {
                *existing = recipe;
            } else {
                recipes.push(recipe);
            }
            local.set_subgraph_recipes(&recipes);
            Ok(())
        })
        .await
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
        let settings = self.settings().await.ok();
        let tools = crate::media_generation::resolve_ffmpeg_tools(
            settings.as_ref().map(crate::Settings::values),
        )
        .ok_or_else(|| app_error("media.capability_unavailable"))?;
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
                let prober = FfmpegQualityProber::new(tools.ffmpeg, tools.ffprobe);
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
        cancel: &CancellationToken,
    ) -> Result<PathBuf, AppError> {
        let (workspace, root) = self.current_project()?;
        let root_path = root.path().to_path_buf();
        let segments = rough_cut_concat_segments(&root_path, timeline)?;
        if segments.is_empty() {
            return Err(app_error("creative.rough_cut.no_renderable_media"));
        }
        let settings = self.settings().await.ok();
        let tools = crate::media_generation::resolve_ffmpeg_tools(
            settings.as_ref().map(crate::Settings::values),
        )
        .ok_or_else(|| app_error("media.capability_unavailable"))?;

        let previews = WorkspacePath::parse(".openflow/previews")?;
        workspace.create_directory(&previews).await?;
        let keep_path = WorkspacePath::parse(".openflow/previews/.keep")?;
        workspace
            .write_with_options(
                &keep_path,
                b"",
                WriteMode::Overwrite { expected: None },
                WriteOptions::default().with_cancel(cancel.clone()),
            )
            .await?;

        let batch = new_batch_id();
        let temp_relative = format!(".openflow/previews/rough-cut-preview-{batch}.tmp.mp4");
        let final_relative = format!(".openflow/previews/rough-cut-preview-{batch}.mp4");
        let temp_workspace_path = WorkspacePath::parse(&temp_relative)?;
        let final_workspace_path = WorkspacePath::parse(&final_relative)?;
        let temp_path = validate_project_output_path(&root_path, Path::new(&temp_relative))?;
        let final_path = validate_project_output_path(&root_path, Path::new(&final_relative))?;
        let width = timeline.width;
        let height = timeline.height;
        let fps = timeline.fps;
        let render_cancel = cancel.clone();
        let rendered = self
            .on_runtime(async move {
                tokio::task::spawn_blocking(move || {
                    let prober = FfmpegQualityProber::new(tools.ffmpeg, tools.ffprobe);
                    prober
                        .render_rough_cut(&segments, width, height, fps, &temp_path, &render_cancel)
                        .map_err(render_error)
                })
                .await
                .map_err(|_| app_error("media.render_failed"))?
            })
            .await;
        if let Err(error) = rendered {
            discard_preview_temp(&workspace, &temp_relative).await;
            return Err(error);
        }
        if let Err(error) = workspace
            .rename(&temp_workspace_path, &final_workspace_path)
            .await
        {
            discard_preview_temp(&workspace, &temp_relative).await;
            return Err(error.into());
        }
        Ok(final_path)
    }

    pub async fn rerun_stale_unlocked_nodes(
        &self,
        targets: Vec<project_model::NodeKey>,
        enforce_budget_cap: bool,
    ) -> Result<CascadeRerunDispatch, AppError> {
        let snapshot = self.semantic_snapshot()?;
        let quote = self.plan_semantic_run(targets)?.result().await?;
        let batch_id = new_batch_id();
        let mut reservations = Vec::new();
        let mut skipped_locked_nodes = Vec::new();
        for entry in quote.entries() {
            let node_id = crate::semantic::node_key_text(entry.node());
            match entry.reason() {
                RunQuoteReason::Scheduled { .. } => {
                    let category = snapshot
                        .core()
                        .row_in_scope(entry.node().scope(), entry.node().id().as_str())
                        .and_then(|row| row.generation_kind())
                        .map(spend_category)
                        .unwrap_or(SpendCategory::Image);
                    let cost_cents = entry
                        .quote()
                        .price()
                        .and_then(provider_price_cents)
                        .unwrap_or(0);
                    let take_id = format!("{batch_id}:{node_id}");
                    reservations.push(BudgetReservation {
                        batch_id: batch_id.clone(),
                        node_id,
                        take_id,
                        category,
                        cost_cents,
                        runtime_nonce: Some(current_runtime_nonce().to_owned()),
                    });
                }
                RunQuoteReason::Reused { locked: true } => skipped_locked_nodes.push(node_id),
                RunQuoteReason::Reused { locked: false } => {}
                RunQuoteReason::Skipped { reason } => {
                    if matches!(reason, SkipReason::Locked) {
                        skipped_locked_nodes.push(node_id);
                    }
                }
            }
        }
        if reservations.is_empty() {
            return Ok(CascadeRerunDispatch {
                launched_nodes: Vec::new(),
                skipped_locked_nodes,
                estimated_cost_cents: 0,
                budget_status: self.load_budget_ledger()?.evaluate_planned_run(0),
            });
        }
        self.reserve_budget_batch(reservations.clone(), enforce_budget_cap)
            .await?;
        let run_result = match self.run_semantic_plan(quote, CascadeMode::Automatic) {
            Ok(task) => task.result().await,
            Err(error) => Err(error),
        };
        let run_summary = match run_result {
            Ok(summary) => summary,
            Err(error) => {
                if let Err(release_error) = self.release_budget_batch(batch_id).await {
                    logging::warn!(
                        state = "degraded",
                        reason = ?release_error,
                        "app.cascade_rerun_budget_reservation_release_failed"
                    );
                }
                return Err(error);
            }
        };
        let mut launched_nodes = Vec::new();
        let mut settled = Vec::new();
        let mut actual_cost_cents = 0u64;
        for outcome in run_summary.outcomes() {
            let node_id = crate::semantic::node_key_text(outcome.node());
            let Some(reservation) = reservations
                .iter()
                .find(|reservation| reservation.node_id == node_id)
            else {
                continue;
            };
            let disposition = outcome.disposition();
            if !attempted_generation(disposition) {
                continue;
            }
            launched_nodes.push(node_id.clone());
            if !charges_provider(disposition) {
                continue;
            }
            let take_id = outcome
                .adopted()
                .or_else(|| outcome.candidates().first())
                .map(ToString::to_string)
                .unwrap_or_else(|| reservation.take_id.clone());
            settled.push(SpendEntry {
                node_id,
                take_id,
                category: reservation.category,
                cost_cents: reservation.cost_cents,
                adopted: disposition == RunDisposition::Adopted,
            });
            actual_cost_cents = actual_cost_cents.saturating_add(reservation.cost_cents);
        }
        let (_, budget_status) = self.settle_budget_batch(batch_id, settled).await?;
        Ok(CascadeRerunDispatch {
            launched_nodes,
            skipped_locked_nodes,
            estimated_cost_cents: actual_cost_cents,
            budget_status,
        })
    }

    pub async fn dispatch_matrix_shoot(
        &self,
        spec: &MatrixShootSpec,
        enforce_budget_cap: bool,
    ) -> Result<MatrixShootDispatchResult, AppError> {
        self.dispatch_matrix_shoot_selected(spec, &[], enforce_budget_cap)
            .await
    }

    pub async fn dispatch_matrix_shoot_selected(
        &self,
        spec: &MatrixShootSpec,
        selection: &[usize],
        enforce_budget_cap: bool,
    ) -> Result<MatrixShootDispatchResult, AppError> {
        let ledger = self.load_budget_ledger()?;
        let plan = CreativeWorkflowService::plan_matrix_shoot(spec, &ledger)
            .map_err(|_| app_error("project_model.matrix.invalid"))?
            .plan;
        let target_node = plan.target_node;
        let cells = filter_selected_matrix_cells(plan.cells, selection);
        let reserved_cents = budget_reservations(&self.local_project_state()?)
            .iter()
            .map(|reservation| reservation.cost_cents)
            .fold(0u64, u64::saturating_add);
        if matrix_budget_exceeded(&ledger, reserved_cents, &cells, enforce_budget_cap) {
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
        let batch_id = new_batch_id();
        let mut transaction = ProjectTransaction::new(epoch);
        let mut created_nodes = Vec::with_capacity(cells.len());
        let mut estimated_by_node = BTreeMap::new();
        let mut paths = BTreeSet::new();

        for cell in &cells {
            let node_id = matrix_variant_node_id(&target_node, cell.index, &batch_id);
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
            estimated_by_node.insert(node_id.clone(), cell.estimated_cost_cents);
            created_nodes.push(node_id);
        }

        let receipt = self
            .commit_project_edit(transaction, CancellationToken::new())
            .await?;
        let run_ids = created_nodes
            .iter()
            .map(|node_id| {
                SymbolId::parse(node_id)
                    .map(project_model::NodeKey::global)
                    .map_err(|_| app_error("project_model.matrix.invalid"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let quote = match self.plan_semantic_run(run_ids) {
            Ok(task) => match task.result().await {
                Ok(quote) => quote,
                Err(error) => {
                    return Ok(matrix_dispatch_without_generation(
                        created_nodes,
                        batch_id,
                        receipt,
                        error,
                    ));
                }
            },
            Err(error) => {
                return Ok(matrix_dispatch_without_generation(
                    created_nodes,
                    batch_id,
                    receipt,
                    error,
                ));
            }
        };
        let mut reservations = Vec::new();
        for entry in quote.entries() {
            if !matches!(entry.reason(), RunQuoteReason::Scheduled { .. }) {
                continue;
            }
            let node_id = crate::semantic::node_key_text(entry.node());
            let id = entry.node().id().as_str();
            let cost_cents = entry
                .quote()
                .price()
                .and_then(provider_price_cents)
                .or_else(|| estimated_by_node.get(id).copied())
                .unwrap_or(0);
            reservations.push(BudgetReservation {
                batch_id: batch_id.clone(),
                take_id: format!("{batch_id}:{node_id}"),
                node_id,
                category: spend_category(target_kind),
                cost_cents,
                runtime_nonce: Some(current_runtime_nonce().to_owned()),
            });
        }
        if !reservations.is_empty() {
            if let Err(error) = self
                .reserve_budget_batch(reservations.clone(), enforce_budget_cap)
                .await
            {
                return Ok(matrix_dispatch_without_generation(
                    created_nodes,
                    batch_id,
                    receipt,
                    error,
                ));
            }
            let run_result = match self.run_semantic_plan(quote, CascadeMode::Single) {
                Ok(task) => task.result().await,
                Err(error) => Err(error),
            };
            let run_summary = match run_result {
                Ok(summary) => summary,
                Err(error) => {
                    if let Err(release_error) = self.release_budget_batch(batch_id.clone()).await {
                        logging::warn!(
                            state = "degraded",
                            reason = ?release_error,
                            "app.matrix_shoot_budget_reservation_release_failed"
                        );
                    }
                    return Ok(matrix_dispatch_without_generation(
                        created_nodes,
                        batch_id,
                        receipt,
                        error,
                    ));
                }
            };
            let mut settled = Vec::new();
            let mut settled_cost_cents = 0u64;
            let mut produced = false;
            for outcome in run_summary.outcomes() {
                let node_id = crate::semantic::node_key_text(outcome.node());
                let Some(reservation) = reservations
                    .iter()
                    .find(|reservation| reservation.node_id == node_id)
                else {
                    continue;
                };
                let disposition = outcome.disposition();
                if matches!(disposition, RunDisposition::Adopted | RunDisposition::Ready) {
                    produced = true;
                }
                if !charges_provider(disposition) {
                    continue;
                }
                let take_id = outcome
                    .adopted()
                    .or_else(|| outcome.candidates().first())
                    .map(ToString::to_string)
                    .unwrap_or_else(|| reservation.take_id.clone());
                settled.push(SpendEntry {
                    node_id,
                    take_id,
                    category: reservation.category,
                    cost_cents: reservation.cost_cents,
                    adopted: disposition == RunDisposition::Adopted,
                });
                settled_cost_cents = settled_cost_cents.saturating_add(reservation.cost_cents);
            }
            let generation_error = (!produced && !reservations.is_empty())
                .then(|| app_error("creative.matrix.generation_failed"));
            self.settle_budget_batch(batch_id.clone(), settled).await?;
            return Ok(MatrixShootDispatchResult {
                created_nodes,
                batch_id,
                total_estimated_cost_cents: settled_cost_cents,
                generation_error,
                receipt,
            });
        }

        Ok(MatrixShootDispatchResult {
            created_nodes,
            batch_id,
            total_estimated_cost_cents: 0,
            generation_error: None,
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

    pub async fn write_scratch_audio_placeholders(
        &self,
        lines: &[DialogueLine],
        measured_audio_ms: &BTreeMap<usize, u64>,
    ) -> Result<Vec<ScratchAudioTrack>, AppError> {
        let (workspace, _root) = self.current_project()?;
        let audio_directory = WorkspacePath::parse(".openflow/audio-placeholders")?;
        workspace.create_directory(&audio_directory).await?;
        let batch = new_batch_id();
        let mut tracks = Vec::with_capacity(lines.len());
        for line in lines {
            let duration_ms = measured_audio_ms
                .get(&line.index)
                .copied()
                .unwrap_or_else(|| estimate_line_speech_ms(&line.text))
                .clamp(100, 600_000);
            let wav_bytes = encode_silence_wav(duration_ms, 16_000);
            let rel_str = format!(
                ".openflow/audio-placeholders/placeholder_line_{:03}_{batch}.wav",
                line.index + 1
            );
            let ws_path = WorkspacePath::parse(&rel_str)?;
            workspace
                .write_with_options(
                    &ws_path,
                    &wav_bytes,
                    WriteMode::CreateNew,
                    WriteOptions::default().with_cancel(CancellationToken::new()),
                )
                .await?;
            tracks.push(ScratchAudioTrack {
                line_index: line.index,
                speaker_id: line.speaker_id.clone(),
                relative_path: rel_str,
                duration_ms,
                is_placeholder: true,
            });
        }
        Ok(tracks)
    }
}

fn new_batch_id() -> String {
    Uuid::new_v4()
        .simple()
        .to_string()
        .chars()
        .take(8)
        .collect()
}

fn matrix_variant_node_id(target_node: &str, cell_index: usize, batch_id: &str) -> String {
    let suffix = format!("_m{}_{}", cell_index + 1, batch_id);
    let base_length = SymbolId::MAX_BYTES.saturating_sub(suffix.len());
    let base: String = target_node.chars().take(base_length).collect();
    format!("{base}{suffix}")
}

fn provider_price_cents(price: &ProviderPrice) -> Option<u64> {
    let total = price.total_amount?;
    if !total.is_finite() || total < 0.0 {
        return None;
    }
    Some((total * 100.0).round() as u64)
}

fn budget_reservations(local: &ProjectLocalState) -> Vec<BudgetReservation> {
    let active_nonce = current_runtime_nonce();
    local
        .creative_studio_value(BUDGET_RESERVATIONS_KEY)
        .and_then(|value| serde_json::from_value::<Vec<BudgetReservation>>(value.clone()).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|mut reservation| {
            if !reservation.node_id.contains("::")
                && let Ok(id) = SymbolId::parse(&reservation.node_id)
            {
                reservation.node_id = crate::semantic::node_key_text(&project_model::NodeKey::global(id));
            }
            reservation
        })
        .filter(|reservation| reservation.runtime_nonce.as_deref() == Some(active_nonce))
        .collect()
}

fn store_budget_reservations(
    local: &mut ProjectLocalState,
    reservations: &[BudgetReservation],
) -> Result<(), AppError> {
    if reservations.is_empty() {
        local.set_creative_studio_value(BUDGET_RESERVATIONS_KEY, None);
        return Ok(());
    }
    let value =
        serde_json::to_value(reservations).map_err(|_| app_error("app.local_state_corrupt"))?;
    local.set_creative_studio_value(BUDGET_RESERVATIONS_KEY, Some(value));
    Ok(())
}

fn charges_provider(disposition: RunDisposition) -> bool {
    matches!(
        disposition,
        RunDisposition::Adopted | RunDisposition::Ready | RunDisposition::ResultUnknown
    )
}

fn attempted_generation(disposition: RunDisposition) -> bool {
    matches!(
        disposition,
        RunDisposition::Adopted
            | RunDisposition::Ready
            | RunDisposition::Failed
            | RunDisposition::ResultUnknown
    )
}

fn filter_selected_matrix_cells(cells: Vec<MatrixCell>, selection: &[usize]) -> Vec<MatrixCell> {
    if selection.is_empty() {
        return cells;
    }
    cells
        .into_iter()
        .filter(|cell| selection.contains(&cell.index))
        .collect()
}

fn matrix_cells_cost(cells: &[MatrixCell]) -> u64 {
    cells
        .iter()
        .map(|cell| cell.estimated_cost_cents)
        .fold(0u64, u64::saturating_add)
}

fn matrix_budget_exceeded(
    ledger: &ProjectBudgetLedger,
    reserved_cents: u64,
    cells: &[MatrixCell],
    enforce_budget_cap: bool,
) -> bool {
    if !enforce_budget_cap {
        return false;
    }
    is_budget_exceeded(
        &ledger.evaluate_planned_run(reserved_cents.saturating_add(matrix_cells_cost(cells))),
    )
}

fn matrix_dispatch_without_generation(
    created_nodes: Vec<String>,
    batch_id: String,
    receipt: TransactionReceipt,
    generation_error: AppError,
) -> MatrixShootDispatchResult {
    MatrixShootDispatchResult {
        created_nodes,
        batch_id,
        total_estimated_cost_cents: 0,
        generation_error: Some(generation_error),
        receipt,
    }
}

fn rough_cut_concat_segments(
    root: &Path,
    timeline: &RoughCutTimeline,
) -> Result<Vec<ConcatSegment>, AppError> {
    let mut segments = Vec::with_capacity(timeline.shots.len());
    for shot in &timeline.shots {
        let visual_path = match shot.visual_path.as_deref() {
            Some(raw) => resolve_optional_project_media_path(root, Path::new(raw))?,
            None => None,
        };
        let source_audio = || {
            if shot.source_kind == ShotSourceKind::AdoptedVideo && visual_path.is_some() {
                ConcatAudio::Source
            } else {
                ConcatAudio::Silence
            }
        };
        let audio = match shot.scratch_audio_path.as_deref() {
            Some(raw) => match resolve_optional_project_media_path(root, Path::new(raw))? {
                Some(path) => ConcatAudio::Track(path),
                None => source_audio(),
            },
            None => source_audio(),
        };
        segments.push(ConcatSegment {
            visual_path,
            is_still_image: shot.source_kind == ShotSourceKind::AnimaticKeyframe,
            duration_ms: shot.duration_ms.max(100),
            in_point_ms: shot.in_point_ms,
            audio,
        });
    }
    Ok(segments)
}

async fn discard_preview_temp(workspace: &Workspace, relative: &str) {
    let Ok(path) = WorkspacePath::parse(relative) else {
        logging::warn!(
            state = "degraded",
            "app.rough_cut_preview_temporary_path_is_invalid"
        );
        return;
    };
    match workspace.prepare_deletion(&path, false).await {
        Ok(target) => {
            if let Err(error) = workspace.remove(target.confirmed_by_user()).await {
                logging::warn!(
                    state = "degraded",
                    reason = ?error,
                    "app.rough_cut_preview_temporary_cleanup_failed"
                );
            }
        }
        Err(workspace::WorkspaceError::NotFound) => {}
        Err(error) => {
            logging::warn!(
                state = "degraded",
                reason = ?error,
                "app.rough_cut_preview_temporary_inspection_failed"
            );
        }
    }
}

fn render_error(error: MediaProbeError) -> AppError {
    match error {
        MediaProbeError::Cancelled => app_error("app.cancelled"),
        MediaProbeError::TimedOut => app_error("media.render_failed"),
        MediaProbeError::ToolUnavailable(_) => app_error("media.capability_unavailable"),
        MediaProbeError::IoFailure(_) | MediaProbeError::CommandFailed { .. } => {
            app_error("media.render_failed")
        }
        _ => app_error("media.render_failed"),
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

    fn matrix_cell(index: usize, cost_cents: u64) -> MatrixCell {
        MatrixCell {
            index,
            label: String::new(),
            provider: None,
            model: None,
            prompt: String::new(),
            seed: None,
            parameters: BTreeMap::new(),
            estimated_cost_cents: cost_cents,
        }
    }

    #[test]
    fn matrix_selection_filters_cells_and_empty_selection_keeps_all() {
        let cells = vec![
            matrix_cell(0, 100),
            matrix_cell(1, 200),
            matrix_cell(2, 300),
        ];
        let all = filter_selected_matrix_cells(cells.clone(), &[]);
        assert_eq!(
            all.iter().map(|cell| cell.index).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        assert_eq!(matrix_cells_cost(&all), 600);

        let subset = filter_selected_matrix_cells(cells, &[0, 2]);
        assert_eq!(
            subset.iter().map(|cell| cell.index).collect::<Vec<_>>(),
            vec![0, 2]
        );
        assert_eq!(matrix_cells_cost(&subset), 400);
        assert!(filter_selected_matrix_cells(Vec::new(), &[0]).is_empty());
    }

    #[test]
    fn matrix_selection_filters_budget_cells_and_honors_the_cap() {
        let cells = vec![
            matrix_cell(0, 800),
            matrix_cell(1, 800),
            matrix_cell(2, 800),
        ];
        let ledger = ProjectBudgetLedger::new(BudgetPolicy {
            per_run_soft_cap_cents: Some(2_000),
            project_soft_cap_cents: Some(10_000),
            warn_threshold_percent: 80,
        });
        let all = filter_selected_matrix_cells(cells.clone(), &[]);
        let subset = filter_selected_matrix_cells(cells, &[0, 2]);
        assert_eq!(matrix_cells_cost(&all), 2_400);
        assert_eq!(matrix_cells_cost(&subset), 1_600);
        assert!(matrix_budget_exceeded(&ledger, 0, &all, true));
        assert!(!matrix_budget_exceeded(&ledger, 0, &subset, true));
        assert!(!matrix_budget_exceeded(&ledger, 0, &all, false));
        assert!(matrix_budget_exceeded(&ledger, 500, &subset, true));
        assert!(!matrix_budget_exceeded(&ledger, 500, &subset, false));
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
    fn scratch_audio_placeholders_backfill_timeline_audio_and_duration() {
        let shot = SymbolId::parse("shot_01").expect("valid");
        let mut overlays = BTreeMap::new();
        overlays.insert(
            "shot_01".to_string(),
            ShotMediaOverlay {
                visual_path: Some("shot_01.png".into()),
                is_video: false,
                subtitle_text: Some("Tonight we cross the bridge.".into()),
                duration_ms: Some(2000),
                ..Default::default()
            },
        );
        let timeline = RoughCutTimeline::project(
            "Audio First",
            &SemanticSnapshot::empty(),
            &[shot],
            &overlays,
            3000,
        );
        let lines = vec![DialogueLine {
            index: 0,
            shot_heading: "Shot 1".into(),
            speaker_id: "char_lin".into(),
            text: "Tonight we cross the bridge.".into(),
            byte_range: 0..28,
        }];
        let tracks = vec![ScratchAudioTrack {
            line_index: 0,
            speaker_id: "char_lin".into(),
            relative_path: ".openflow/audio-placeholders/placeholder_line_001_abcd.wav".into(),
            duration_ms: 1800,
            is_placeholder: true,
        }];
        let updated =
            CreativeWorkflowService::apply_scratch_audio_placeholders(&timeline, &lines, &tracks);
        assert_eq!(
            updated.shots[0].scratch_audio_path.as_deref(),
            Some(".openflow/audio-placeholders/placeholder_line_001_abcd.wav")
        );
        assert_eq!(updated.shots[0].duration_ms, 1800);
        assert_eq!(updated.total_duration_ms, 1800);
    }

    #[test]
    fn rough_cut_segments_keep_in_points_placeholders_and_source_audio() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path();
        std::fs::write(root.join("clip.mp4"), b"clip").expect("clip");
        let first = SymbolId::parse("shot_01").expect("valid");
        let second = SymbolId::parse("shot_02").expect("valid");
        let mut overlays = BTreeMap::new();
        overlays.insert(
            "shot_01".to_string(),
            ShotMediaOverlay {
                visual_path: Some("clip.mp4".into()),
                is_video: true,
                duration_ms: Some(4000),
                in_point_ms: Some(1500),
                out_point_ms: Some(3500),
                ..Default::default()
            },
        );
        let timeline = RoughCutTimeline::project(
            "Preview",
            &SemanticSnapshot::empty(),
            &[first, second],
            &overlays,
            2000,
        );
        let segments = rough_cut_concat_segments(root, &timeline).expect("segments");
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].in_point_ms, 1500);
        assert_eq!(segments[0].duration_ms, 2000);
        assert_eq!(segments[0].audio, ConcatAudio::Source);
        assert!(segments[1].visual_path.is_none());
        assert_eq!(segments[1].audio, ConcatAudio::Silence);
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

    #[test]
    fn budget_reservations_drop_stale_and_legacy_entries_and_preserve_active_entries() {
        let mut local = ProjectLocalState::new("project");
        let active = BudgetReservation {
            batch_id: "batch-active".to_owned(),
            node_id: "shot_01".to_owned(),
            take_id: "batch-active:shot_01".to_owned(),
            category: SpendCategory::Image,
            cost_cents: 150,
            runtime_nonce: Some(current_runtime_nonce().to_owned()),
        };
        let stale = BudgetReservation {
            batch_id: "batch-stale".to_owned(),
            node_id: "shot_02".to_owned(),
            take_id: "batch-stale:shot_02".to_owned(),
            category: SpendCategory::Image,
            cost_cents: 300,
            runtime_nonce: Some("stale-process-nonce".to_owned()),
        };
        let legacy = BudgetReservation {
            batch_id: "batch-legacy".to_owned(),
            node_id: "shot_03".to_owned(),
            take_id: "batch-legacy:shot_03".to_owned(),
            category: SpendCategory::Image,
            cost_cents: 100,
            runtime_nonce: None,
        };
        store_budget_reservations(&mut local, &[active.clone(), stale, legacy])
            .expect("store reservations");
        let loaded = budget_reservations(&local);
        assert_eq!(loaded, vec![active]);
    }
}
