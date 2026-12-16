use std::collections::{BTreeMap, BTreeSet};

use app::{
    AssetType, AudioFirstPlan, BudgetedMatrixPlan, CandidateTake, CandidateTakePreview,
    CreativeWorkflowService, MediaType, NleExportFormat, ScratchAudioTrack,
};
use project_model::{
    AdoptedDigestRecord, AnnotationCategory, BudgetStatus, CanvasSelectionPrompt, ContinuityReport,
    EntityContactSheet, LightboxTake, MatrixAxis, MatrixModelOption, MatrixShootSpec, NodeKey,
    NormalizedRect, ProjectBudgetLedger, RoughCutTimeline, ScriptCanvasLinkIndex, SemanticSnapshot,
    ShotMediaOverlay, StalenessExplanation, SubgraphRecipe, SymbolCategory, SymbolId,
    TakeAnnotation, TakeDecision, TakeLightboxSession, TriageCommand,
};
use rust_i18n::t;

const DEFAULT_SHOT_DURATION_MS: u64 = 3_000;
const DEFAULT_MATRIX_CELL_COST_CENTS: u64 = 100;
pub const AUDIO_FIRST_PADDING_MS: u64 = 300;
pub const AUDIO_FIRST_MIN_SHOT_MS: u64 = 1_000;
pub const AUDIO_FIRST_MAX_SHOT_MS: u64 = 8_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CreativeStudioDrawer {
    #[default]
    Closed,
    RoughCutStrip,
    LightboxTriage,
    MatrixShoot,
    EntityContactSheet,
    AudioFirstPlanner,
    StalenessInspector,
    RecipeLibrary,
    ScriptCanvasSync,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CanvasInlinePromptState {
    pub open: bool,
    pub selected_nodes: Vec<String>,
    pub draft_instruction: String,
    pub respect_locked_nodes: bool,
    pub error: Option<String>,
}

impl CanvasInlinePromptState {
    pub fn open_for_selection(&mut self, selected_nodes: Vec<String>) {
        self.open = !selected_nodes.is_empty();
        self.selected_nodes = selected_nodes;
        self.respect_locked_nodes = true;
        self.error = None;
        if !self.open {
            self.draft_instruction.clear();
        }
    }

    pub fn close(&mut self) {
        self.open = false;
        self.draft_instruction.clear();
        self.error = None;
    }

    pub fn compile_checked(
        &self,
        snapshot: &SemanticSnapshot,
    ) -> Result<String, project_model::Diagnostic> {
        let prompt = CanvasSelectionPrompt {
            selected_nodes: self.selected_nodes.clone(),
            instruction: self.draft_instruction.clone(),
            respect_locked_nodes: self.respect_locked_nodes,
        };
        CreativeWorkflowService::compile_canvas_inline_prompt(&prompt, snapshot)
    }

    pub fn compile(&self, snapshot: &SemanticSnapshot) -> Option<String> {
        self.compile_checked(snapshot).ok()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ContinuityContext {
    pub reference_media_path: Option<String>,
    pub expected_aspect_ratio: Option<(u32, u32)>,
    pub reference_entity: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct RecipeValidationIssue {
    pub param: Option<String>,
    pub code: String,
}

#[derive(Clone, Debug, Default)]
pub struct CreativeStudioState {
    pub active_drawer: CreativeStudioDrawer,
    pub inline_prompt: CanvasInlinePromptState,
    pub rough_cut: Option<RoughCutTimeline>,
    pub selected_cut_index: Option<usize>,
    pub lightbox: Option<TakeLightboxSession>,
    pub lightbox_loading: bool,
    pub matrix_plan: Option<BudgetedMatrixPlan>,
    pub matrix_selected_cells: BTreeSet<usize>,
    pub pin_to_fix_category: Option<AnnotationCategory>,
    pub contact_sheet: Option<EntityContactSheet>,
    pub audio_first: Option<AudioFirstPlan>,
    pub script_canvas_index: ScriptCanvasLinkIndex,
    pub highlighted_canvas_nodes: Vec<String>,
    pub staleness_by_node: BTreeMap<String, StalenessExplanation>,
    pub continuity_by_take: BTreeMap<String, ContinuityReport>,
    pub continuity_context: ContinuityContext,
    pub adoption_in_flight: Option<String>,
    pub adoption_error: Option<(String, String)>,
    pub budget_ledger: ProjectBudgetLedger,
    pub subgraph_recipes: Vec<SubgraphRecipe>,
    pub active_recipe: Option<String>,
    pub recipe_param_values: BTreeMap<String, String>,
    pub recipe_issues: Vec<RecipeValidationIssue>,
    pub active_matrix_spec: Option<MatrixShootSpec>,
    pub pin_to_fix_zone: (u8, u8),
    pub pin_to_fix_note: String,
    pub last_preview_path: Option<String>,
    pub scratch_audio_tracks: Vec<ScratchAudioTrack>,
    pub status_message: Option<String>,
}

impl CreativeStudioState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn open_lightbox(&mut self, node_id: impl Into<String>, mut takes: Vec<LightboxTake>) {
        let node_id = node_id.into();
        let same_node = self
            .lightbox
            .as_ref()
            .is_some_and(|session| session.node_id == node_id);
        let previous_active_take = if let Some(previous) = self
            .lightbox
            .as_ref()
            .filter(|session| session.node_id == node_id)
        {
            for take in &mut takes {
                if let Some(previous_take) = previous
                    .takes
                    .iter()
                    .find(|candidate| candidate.take_id == take.take_id)
                {
                    take.decision = previous_take.decision;
                    take.annotations = previous_take.annotations.clone();
                }
            }
            previous.active_take().map(|take| take.take_id.clone())
        } else {
            None
        };
        if !same_node {
            self.adoption_in_flight = None;
            self.adoption_error = None;
        }
        let mut session = TakeLightboxSession::new(node_id, takes);
        if let Some(take_id) = previous_active_take
            && let Some(index) = session
                .takes
                .iter()
                .position(|take| take.take_id == take_id)
        {
            session.active_index = index;
        }
        self.lightbox = Some(session);
        self.lightbox_loading = false;
        self.active_drawer = CreativeStudioDrawer::LightboxTriage;
    }

    pub fn set_continuity_context(&mut self, context: ContinuityContext) {
        self.continuity_context = context;
    }

    pub fn begin_take_adoption(&mut self, take_id: &str) {
        self.adoption_in_flight = Some(take_id.to_owned());
        self.adoption_error = None;
    }

    pub fn mark_take_adopted(&mut self, take_id: &str) {
        self.adoption_in_flight = None;
        self.adoption_error = None;
        let Some(session) = self.lightbox.as_mut() else {
            return;
        };
        for take in &mut session.takes {
            if take.take_id == take_id {
                take.decision = TakeDecision::Adopted;
            } else if take.decision == TakeDecision::Adopted {
                take.decision = TakeDecision::Shortlisted;
            }
        }
        if let Some(index) = session
            .takes
            .iter()
            .position(|take| take.take_id == take_id)
        {
            session.active_index = index;
        }
    }

    pub fn mark_take_adoption_failed(&mut self, take_id: &str, message: String) {
        self.adoption_in_flight = None;
        self.adoption_error = Some((take_id.to_owned(), message));
    }

    pub fn handle_lightbox_key(&mut self, key: &str, fps: u32) -> Option<String> {
        let session = self.lightbox.as_mut()?;
        let cmd = match key {
            "1" => TriageCommand::FocusSlot(0),
            "2" => TriageCommand::FocusSlot(1),
            "3" => TriageCommand::FocusSlot(2),
            "4" => TriageCommand::FocusSlot(3),
            "s" | "S" => TriageCommand::ToggleShortlistActive,
            "x" | "X" => TriageCommand::RejectActive,
            "enter" | "Enter" => TriageCommand::AdoptActive,
            "space" | " " => TriageCommand::ToggleSyncedPlayback,
            "," => TriageCommand::StepFrames { delta: -1, fps },
            "." => TriageCommand::StepFrames { delta: 1, fps },
            _ => return None,
        };
        session.apply(cmd)
    }

    pub fn refresh_rough_cut(
        &mut self,
        title: impl Into<String>,
        snapshot: &SemanticSnapshot,
        ordered_shots: &[SymbolId],
        overlays: &BTreeMap<String, ShotMediaOverlay>,
        default_shot_duration_ms: u64,
    ) {
        let tl = CreativeWorkflowService::project_rough_cut(
            title,
            snapshot,
            ordered_shots,
            overlays,
            default_shot_duration_ms,
        );
        self.selected_cut_index = tl.cut_points.first().map(|c| c.cut_index);
        self.rough_cut = Some(tl);
        self.active_drawer = CreativeStudioDrawer::RoughCutStrip;
    }

    pub fn refresh_rough_cut_from_snapshot(
        &mut self,
        title: impl Into<String>,
        snapshot: &SemanticSnapshot,
        ordered_shots: &[SymbolId],
    ) {
        self.refresh_rough_cut(
            title,
            snapshot,
            ordered_shots,
            &BTreeMap::new(),
            DEFAULT_SHOT_DURATION_MS,
        );
    }

    pub fn select_recipe(&mut self, recipe: &SubgraphRecipe) {
        self.active_recipe = Some(recipe.id.clone());
        self.recipe_param_values = recipe
            .params
            .iter()
            .filter_map(|spec| {
                spec.default_value
                    .as_ref()
                    .map(|value| (spec.key.clone(), value.clone()))
            })
            .collect();
        self.recipe_issues.clear();
    }

    pub fn recipe_params(&self) -> BTreeMap<String, String> {
        self.recipe_param_values.clone()
    }

    pub fn apply_recipe_issues(&mut self, diagnostics: &[project_model::Diagnostic]) {
        self.recipe_issues = diagnostics
            .iter()
            .map(|diagnostic| RecipeValidationIssue {
                param: diagnostic.field().map(str::to_owned),
                code: diagnostic.code().as_str().to_owned(),
            })
            .collect();
    }

    pub fn export_active_rough_cut(&self, format: NleExportFormat) -> Option<String> {
        let tl = self.rough_cut.as_ref()?;
        Some(CreativeWorkflowService::export_rough_cut(tl, format))
    }

    pub fn prepare_matrix_shoot(
        &mut self,
        spec: &MatrixShootSpec,
    ) -> Result<&BudgetedMatrixPlan, String> {
        let planned = CreativeWorkflowService::plan_matrix_shoot(spec, &self.budget_ledger)
            .map_err(|diag| diag.code().as_str().to_string())?;
        self.matrix_selected_cells = planned.plan.cells.iter().map(|cell| cell.index).collect();
        self.active_matrix_spec = Some(spec.clone());
        self.matrix_plan = Some(planned);
        self.active_drawer = CreativeStudioDrawer::MatrixShoot;
        self.matrix_plan
            .as_ref()
            .ok_or_else(|| "project_model.matrix.plan_missing".to_string())
    }

    pub fn selected_matrix_indices(&self) -> Vec<usize> {
        let Some(planned) = self.matrix_plan.as_ref() else {
            return Vec::new();
        };
        planned
            .plan
            .cells
            .iter()
            .filter(|cell| self.matrix_selected_cells.contains(&cell.index))
            .map(|cell| cell.index)
            .collect()
    }

    pub fn selected_matrix_total_cents(&self) -> u64 {
        let Some(planned) = self.matrix_plan.as_ref() else {
            return 0;
        };
        planned
            .plan
            .cells
            .iter()
            .filter(|cell| self.matrix_selected_cells.contains(&cell.index))
            .map(|cell| cell.estimated_cost_cents)
            .fold(0u64, u64::saturating_add)
    }

    pub fn matrix_selection_is_empty(&self) -> bool {
        self.selected_matrix_indices().is_empty()
    }

    pub fn set_matrix_cell_selected(&mut self, index: usize, selected: bool) {
        if !self
            .matrix_plan
            .as_ref()
            .is_some_and(|planned| planned.plan.cells.iter().any(|cell| cell.index == index))
        {
            return;
        }
        if selected {
            self.matrix_selected_cells.insert(index);
        } else {
            self.matrix_selected_cells.remove(&index);
        }
    }

    pub fn toggle_matrix_cell(&mut self, index: usize) {
        let selected = self.matrix_selected_cells.contains(&index);
        self.set_matrix_cell_selected(index, !selected);
    }

    pub fn set_all_matrix_cells(&mut self, selected: bool) {
        self.matrix_selected_cells.clear();
        if !selected {
            return;
        }
        if let Some(planned) = self.matrix_plan.as_ref() {
            self.matrix_selected_cells
                .extend(planned.plan.cells.iter().map(|cell| cell.index));
        }
    }

    pub fn effective_cut_index(&self) -> Option<usize> {
        let timeline = self.rough_cut.as_ref()?;
        let selected = self.selected_cut_index.filter(|index| {
            timeline
                .cut_points
                .iter()
                .any(|cut| cut.cut_index == *index)
        });
        selected.or_else(|| timeline.cut_points.first().map(|cut| cut.cut_index))
    }

    pub fn sync_from_script_cursor(&mut self, doc_path: &str, byte_offset: usize) {
        self.highlighted_canvas_nodes = self
            .script_canvas_index
            .nodes_for_cursor(doc_path, byte_offset)
            .into_iter()
            .map(|node| node.id().as_str().to_owned())
            .collect();
    }

    pub fn open_contact_sheet(
        &mut self,
        snapshot: &SemanticSnapshot,
        entity_id: &SymbolId,
        adopted_media_by_node: &BTreeMap<String, String>,
    ) {
        self.contact_sheet = Some(CreativeWorkflowService::entity_contact_sheet(
            snapshot,
            entity_id,
            adopted_media_by_node,
        ));
        self.active_drawer = CreativeStudioDrawer::EntityContactSheet;
    }

    pub fn run_audio_first_planner(
        &mut self,
        script_markdown: &str,
        measured_audio_ms: &BTreeMap<usize, u64>,
        padding_ms: u64,
        min_shot_ms: u64,
        max_shot_ms: u64,
    ) {
        self.audio_first = Some(CreativeWorkflowService::plan_audio_first(
            script_markdown,
            measured_audio_ms,
            padding_ms,
            min_shot_ms,
            max_shot_ms,
        ));
        self.active_drawer = CreativeStudioDrawer::AudioFirstPlanner;
    }

    pub fn check_budget(&self, run_cost_cents: u64) -> BudgetStatus {
        self.budget_ledger.evaluate_planned_run(run_cost_cents)
    }

    pub fn add_pin_to_fix_annotation_on_active_take(
        &mut self,
        category: AnnotationCategory,
    ) -> Option<String> {
        let note = self.pin_to_fix_note.trim().to_string();
        if note.is_empty() {
            return None;
        }
        let (col, row) = self.pin_to_fix_zone;
        let rect = NormalizedRect::clamped(
            f32::from(col.min(2)) / 3.0,
            f32::from(row.min(2)) / 3.0,
            1.0 / 3.0,
            1.0 / 3.0,
        );
        let session = self.lightbox.as_mut()?;
        let playhead = session.playhead_ms;
        let active_take_id = session.active_take()?.take_id.clone();
        let next_index = session
            .takes
            .iter()
            .find(|take| take.take_id == active_take_id)
            .map(|take| take.annotations.len() + 1)
            .unwrap_or(1);
        let annotation = TakeAnnotation {
            id: format!("pin_{next_index}"),
            take_id: active_take_id.clone(),
            timestamp_ms: Some(playhead),
            region: Some(rect),
            category,
            note,
        };
        if let Some(take) = session
            .takes
            .iter_mut()
            .find(|take| take.take_id == active_take_id)
        {
            take.annotations.push(annotation);
        }
        self.pin_to_fix_note.clear();
        self.compile_active_take_pin_to_fix_prompt()
    }

    pub fn compile_active_take_pin_to_fix_prompt(&self) -> Option<String> {
        let session = self.lightbox.as_ref()?;
        let take = session.active_take()?;
        if take.annotations.is_empty() {
            return None;
        }
        let hint = CreativeWorkflowService::compile_pin_to_fix_hint(&take.annotations);
        Some(format!(
            "Apply targeted regional fixes to @{{{}}} (take {}):
{}",
            session.node_id, take.take_id, hint
        ))
    }

    pub fn stale_node_ids(&self) -> Vec<String> {
        self.staleness_by_node
            .iter()
            .filter(|(_, explanation)| !explanation.causes.is_empty())
            .map(|(node_id, _)| node_id.clone())
            .collect()
    }

    pub fn refresh_staleness_from_snapshot(
        &mut self,
        snapshot: &SemanticSnapshot,
        adopted_digests: &BTreeMap<app::NodeKey, AdoptedDigestRecord>,
    ) {
        self.staleness_by_node.clear();
        for row in snapshot.symbols() {
            if row.category() != SymbolCategory::GenerationNode {
                continue;
            }
            let node_id = row.root();
            let node_key = app::NodeKey::new(row.scope().clone(), node_id.clone());
            let previous = adopted_digests.get(&node_key);
            if let Some(explanation) =
                CreativeWorkflowService::explain_node_staleness(snapshot, node_id, previous)
                && !explanation.causes.is_empty()
            {
                self.staleness_by_node
                    .insert(node_id.as_str().to_owned(), explanation);
            }
        }
    }
}

pub fn parse_aspect_ratio(value: &str) -> Option<(u32, u32)> {
    let (width, height) = value.trim().split_once(':')?;
    let width = width.trim().parse::<u32>().ok()?;
    let height = height.trim().parse::<u32>().ok()?;
    (width > 0 && height > 0).then_some((width, height))
}

pub fn media_asset_type(path: &str) -> AssetType {
    let extension = path
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "avif" => AssetType::Image,
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v" => AssetType::Video,
        "wav" | "mp3" | "flac" | "aac" | "ogg" | "m4a" | "weba" => AssetType::Audio,
        "md" | "markdown" | "txt" => AssetType::Document,
        _ => AssetType::Other,
    }
}

pub fn lightbox_take_from_candidate(take: &CandidateTake) -> LightboxTake {
    let (label, media_path, duration_ms) = match take.preview() {
        CandidateTakePreview::Media {
            media_type,
            mime_type,
            duration_milliseconds,
            ..
        } => {
            let kind = match media_type {
                MediaType::Image => t!("studio.lightbox.media.image").to_string(),
                MediaType::Video => t!("studio.lightbox.media.video").to_string(),
                MediaType::Audio => t!("studio.lightbox.media.audio").to_string(),
                _ => mime_type.clone(),
            };
            (
                kind,
                take.media_path().unwrap_or_default().to_owned(),
                *duration_milliseconds,
            )
        }
        CandidateTakePreview::Text { excerpt, .. } => (excerpt.clone(), String::new(), None),
        _ => (
            t!("studio.lightbox.media.other").to_string(),
            String::new(),
            None,
        ),
    };
    LightboxTake {
        take_id: take.id().to_string(),
        label,
        media_path,
        duration_ms,
        decision: TakeDecision::Pending,
        annotations: Vec::new(),
    }
}

pub fn continuity_context_for_node(
    snapshot: &SemanticSnapshot,
    node: &SymbolId,
) -> ContinuityContext {
    let row = snapshot.resolve_row(node.as_str());
    let key = row.map(|row| NodeKey::new(row.scope().clone(), row.root().clone()));
    let reference_media_path =
        key.as_ref().and_then(|key| snapshot.output_media_in(key)).map(|(path, _)| path.to_owned());
    let expected_aspect_ratio = row
        .and_then(|row| row.generation_params())
        .and_then(|params| params.get("aspect-ratio"))
        .and_then(parse_aspect_ratio)
        .or_else(|| parse_aspect_ratio(snapshot.creative_defaults().aspect_ratio()));
    let reference_entity = key
        .as_ref()
        .map(|key| snapshot.dependencies_in(key))
        .unwrap_or_default()
        .into_iter()
        .find(|dependency| {
            snapshot
                .resolve_row(dependency.id().as_str())
                .is_some_and(|row| row.category() == SymbolCategory::Entity)
        })
        .map(|dependency| dependency.id().as_str().to_owned());
    ContinuityContext {
        reference_media_path,
        expected_aspect_ratio,
        reference_entity,
    }
}

pub fn default_matrix_spec(
    snapshot: &SemanticSnapshot,
    node: &SymbolId,
) -> Option<MatrixShootSpec> {
    let row = snapshot.resolve_row(node.as_str())?;
    if row.category() != SymbolCategory::GenerationNode {
        return None;
    }
    let base_prompt = row
        .generation_prompt()
        .map(str::to_owned)
        .unwrap_or_else(|| row.display_name().to_owned());
    let mut axes = Vec::new();
    if let Some(params) = row.generation_params()
        && let (Some(provider), Some(model)) = (params.provider(), params.model())
    {
        axes.push(MatrixAxis::Model {
            label: t!("studio.matrix.axis.models").to_string(),
            candidates: vec![MatrixModelOption {
                provider: provider.to_owned(),
                model: model.to_owned(),
                estimated_cost_cents: DEFAULT_MATRIX_CELL_COST_CENTS,
            }],
        });
    }
    axes.push(MatrixAxis::Seed {
        label: t!("studio.matrix.axis.seeds").to_string(),
        seeds: vec![1, 2],
    });
    Some(MatrixShootSpec {
        target_node: node.as_str().to_owned(),
        base_prompt,
        default_cost_cents: DEFAULT_MATRIX_CELL_COST_CENTS,
        axes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use project_model::{DocumentShotAnchor, NodeKey, SymbolId};

    fn lightbox_takes() -> Vec<LightboxTake> {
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
                duration_ms: Some(4000),
                decision: TakeDecision::Pending,
                annotations: Vec::new(),
            },
        ]
    }

    #[test]
    fn lightbox_key_handler_drives_triage_workflow() {
        let mut studio = CreativeStudioState::new();
        studio.open_lightbox(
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
                    duration_ms: Some(4000),
                    decision: TakeDecision::Pending,
                    annotations: Vec::new(),
                },
            ],
        );

        assert_eq!(studio.active_drawer, CreativeStudioDrawer::LightboxTriage);
        assert_eq!(studio.handle_lightbox_key("x", 24).as_deref(), Some("t1"));
        assert_eq!(
            studio.handle_lightbox_key("enter", 24).as_deref(),
            Some("t2")
        );
        let session = studio.lightbox.as_ref().expect("session");
        assert_eq!(session.takes[0].decision, TakeDecision::Rejected);
        assert_eq!(session.takes[1].decision, TakeDecision::Adopted);
    }

    #[test]
    fn inline_prompt_opens_for_selection_and_compiles() {
        let mut studio = CreativeStudioState::new();
        studio
            .inline_prompt
            .open_for_selection(vec!["shot_01".into(), "shot_02".into()]);
        studio.inline_prompt.draft_instruction = "Add warm sunset rim light".into();
        let compiled = studio
            .inline_prompt
            .compile(&SemanticSnapshot::empty())
            .expect("compiled prompt");
        assert!(compiled.contains("@{shot_01}"));
        assert!(compiled.contains("warm sunset rim light"));
    }

    #[test]
    fn pin_to_fix_annotation_attaches_normalized_region_and_compiles_prompt() {
        let mut studio = CreativeStudioState::new();
        studio.open_lightbox(
            "shot_02",
            vec![LightboxTake {
                take_id: "take_a".into(),
                label: "Take A".into(),
                media_path: "results/take_a.png".into(),
                duration_ms: None,
                decision: TakeDecision::Pending,
                annotations: Vec::new(),
            }],
        );
        studio.pin_to_fix_zone = (2, 0);
        studio.pin_to_fix_note = "Fix extra finger on right hand".into();
        let compiled = studio
            .add_pin_to_fix_annotation_on_active_take(AnnotationCategory::Anatomy)
            .expect("compiled pin-to-fix prompt");
        assert!(compiled.contains("@{shot_02}"));
        assert!(compiled.contains("Fix extra finger on right hand"));
        assert!(studio.pin_to_fix_note.is_empty());
        assert_eq!(
            studio.lightbox.as_ref().expect("lightbox").takes[0]
                .annotations
                .len(),
            1
        );
    }

    #[test]
    fn adoption_waits_for_confirmation_and_failure_keeps_take_pending() {
        let mut studio = CreativeStudioState::new();
        studio.open_lightbox("shot_01", lightbox_takes());
        studio.begin_take_adoption("t1");
        assert_eq!(studio.adoption_in_flight.as_deref(), Some("t1"));
        assert_eq!(
            studio.lightbox.as_ref().expect("lightbox").takes[0].decision,
            TakeDecision::Pending
        );

        studio.mark_take_adoption_failed("t1", "adoption failed".into());
        let session = studio.lightbox.as_ref().expect("lightbox");
        assert_eq!(session.takes[0].decision, TakeDecision::Pending);
        assert!(studio.adoption_in_flight.is_none());
        assert_eq!(
            studio
                .adoption_error
                .as_ref()
                .map(|(take, _)| take.as_str()),
            Some("t1")
        );

        studio.begin_take_adoption("t1");
        studio.mark_take_adopted("t1");
        let session = studio.lightbox.as_ref().expect("lightbox");
        assert_eq!(session.takes[0].decision, TakeDecision::Adopted);
        assert!(studio.adoption_in_flight.is_none());
        assert!(studio.adoption_error.is_none());
    }

    #[test]
    fn reopening_the_same_lightbox_keeps_decisions_and_annotations() {
        let mut studio = CreativeStudioState::new();
        let mut takes = lightbox_takes();
        takes[1].annotations.push(TakeAnnotation {
            id: "pin_1".into(),
            take_id: "t2".into(),
            timestamp_ms: None,
            region: None,
            category: AnnotationCategory::Artifact,
            note: "hand".into(),
        });
        studio.open_lightbox("shot_01", takes);
        studio.mark_take_adopted("t2");
        studio.open_lightbox("shot_01", lightbox_takes());
        let session = studio.lightbox.as_ref().expect("lightbox");
        assert_eq!(session.takes[1].decision, TakeDecision::Adopted);
        assert_eq!(session.takes[1].annotations.len(), 1);

        studio.open_lightbox("shot_02", lightbox_takes());
        let session = studio.lightbox.as_ref().expect("lightbox");
        assert_eq!(session.takes[1].decision, TakeDecision::Pending);
    }

    #[test]
    fn aspect_ratio_parsing_rejects_incomplete_values() {
        assert_eq!(parse_aspect_ratio("16:9"), Some((16, 9)));
        assert_eq!(parse_aspect_ratio(" 4 : 3 "), Some((4, 3)));
        assert_eq!(parse_aspect_ratio("1080p"), None);
        assert_eq!(parse_aspect_ratio("0:9"), None);
        assert_eq!(parse_aspect_ratio("16"), None);
    }

    #[test]
    fn script_cursor_sync_highlights_linked_nodes() {
        let node = |id: &str| NodeKey::global(SymbolId::parse(id).expect("node id"));
        let mut studio = CreativeStudioState::new();
        studio.script_canvas_index = ScriptCanvasLinkIndex::from_anchors(vec![
            DocumentShotAnchor {
                doc_path: "docs/ep01.md".to_owned(),
                heading: "Shot 1".to_owned(),
                byte_range: 0..30,
                linked_nodes: vec![node("shot_01")],
            },
            DocumentShotAnchor {
                doc_path: "docs/ep01.md".to_owned(),
                heading: "Shot 2".to_owned(),
                byte_range: 30..59,
                linked_nodes: vec![node("shot_02")],
            },
        ]);
        studio.sync_from_script_cursor("docs/ep01.md", 2);
        assert_eq!(studio.highlighted_canvas_nodes, vec!["shot_01"]);
        studio.sync_from_script_cursor("docs/ep01.md", 30);
        assert_eq!(studio.highlighted_canvas_nodes, vec!["shot_02"]);
    }

    #[test]
    fn candidate_paths_map_to_media_asset_types() {
        assert_eq!(media_asset_type("results/take.mp4"), AssetType::Video);
        assert_eq!(media_asset_type("results/take.PNG"), AssetType::Image);
        assert_eq!(media_asset_type("audio/line.wav"), AssetType::Audio);
        assert_eq!(media_asset_type("notes/brief.md"), AssetType::Document);
        assert_eq!(media_asset_type("results/unknown"), AssetType::Other);
    }

    fn matrix_spec(cost_cents: u64, seeds: Vec<u64>) -> MatrixShootSpec {
        MatrixShootSpec {
            target_node: "shot_01".into(),
            base_prompt: "rainy doorway".into(),
            default_cost_cents: cost_cents,
            axes: vec![MatrixAxis::Seed {
                label: "Seeds".into(),
                seeds,
            }],
        }
    }

    #[test]
    fn preparing_a_matrix_plan_selects_every_cell_and_a_new_plan_resets_selection() {
        let mut studio = CreativeStudioState::new();
        studio
            .prepare_matrix_shoot(&matrix_spec(100, vec![1, 2, 3]))
            .expect("matrix plan");
        assert_eq!(studio.selected_matrix_indices(), vec![0, 1, 2]);
        assert_eq!(studio.selected_matrix_total_cents(), 300);
        assert!(!studio.matrix_selection_is_empty());

        studio.set_matrix_cell_selected(1, false);
        assert_eq!(studio.selected_matrix_indices(), vec![0, 2]);
        assert_eq!(studio.selected_matrix_total_cents(), 200);

        studio
            .prepare_matrix_shoot(&matrix_spec(200, vec![4, 5]))
            .expect("replacement matrix plan");
        assert_eq!(studio.selected_matrix_indices(), vec![0, 1]);
        assert_eq!(studio.selected_matrix_total_cents(), 400);
    }

    #[test]
    fn matrix_selection_ignores_indices_missing_from_the_current_plan() {
        let mut studio = CreativeStudioState::new();
        studio
            .prepare_matrix_shoot(&matrix_spec(100, vec![1, 2]))
            .expect("matrix plan");
        studio.matrix_selected_cells.insert(99);
        studio.set_matrix_cell_selected(98, true);

        assert_eq!(studio.selected_matrix_indices(), vec![0, 1]);
        assert_eq!(studio.selected_matrix_total_cents(), 200);
    }

    #[test]
    fn setting_all_matrix_cells_clears_and_restores_the_selection() {
        let mut studio = CreativeStudioState::new();
        studio
            .prepare_matrix_shoot(&matrix_spec(100, vec![1, 2]))
            .expect("matrix plan");
        studio.set_all_matrix_cells(false);
        assert!(studio.matrix_selection_is_empty());
        assert_eq!(studio.selected_matrix_total_cents(), 0);

        studio.set_all_matrix_cells(true);
        assert_eq!(studio.selected_matrix_indices(), vec![0, 1]);
        assert_eq!(studio.selected_matrix_total_cents(), 200);
    }

    #[test]
    fn selected_matrix_total_uses_saturating_sum() {
        let mut studio = CreativeStudioState::new();
        studio
            .prepare_matrix_shoot(&matrix_spec(u64::MAX, vec![1, 2]))
            .expect("matrix plan");
        assert_eq!(studio.selected_matrix_total_cents(), u64::MAX);
    }

    #[test]
    fn refresh_rough_cut_selects_the_first_cut() {
        let snapshot = SemanticSnapshot::empty();
        let ordered = vec![
            SymbolId::parse("shot_a").expect("shot a"),
            SymbolId::parse("shot_b").expect("shot b"),
        ];
        let mut studio = CreativeStudioState::new();
        studio.refresh_rough_cut(
            "cut",
            &snapshot,
            &ordered,
            &BTreeMap::new(),
            DEFAULT_SHOT_DURATION_MS,
        );
        assert_eq!(studio.selected_cut_index, Some(0));
        assert_eq!(studio.effective_cut_index(), Some(0));
    }
}
