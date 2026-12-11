use std::collections::BTreeMap;

use app::{AudioFirstPlan, BudgetedMatrixPlan, CreativeWorkflowService, NleExportFormat};
use project_model::{
    BudgetStatus, CanvasSelectionPrompt, ContinuityReport, EntityContactSheet, LightboxTake,
    MatrixShootSpec, ProjectBudgetLedger, RoughCutTimeline, ScriptCanvasLinkIndex,
    SemanticSnapshot, ShotMediaOverlay, StalenessExplanation, SymbolId, TakeLightboxSession,
    TriageCommand,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CreativeStudioDrawer {
    #[default]
    Closed,
    RoughCutStrip,
    LightboxTriage,
    MatrixShoot,
    EntityContactSheet,
    AudioFirstPlanner,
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

#[derive(Clone, Debug, Default)]
pub struct CreativeStudioState {
    pub active_drawer: CreativeStudioDrawer,
    pub inline_prompt: CanvasInlinePromptState,
    pub rough_cut: Option<RoughCutTimeline>,
    pub selected_cut_index: Option<usize>,
    pub lightbox: Option<TakeLightboxSession>,
    pub matrix_plan: Option<BudgetedMatrixPlan>,
    pub contact_sheet: Option<EntityContactSheet>,
    pub audio_first: Option<AudioFirstPlan>,
    pub script_canvas_index: ScriptCanvasLinkIndex,
    pub highlighted_canvas_nodes: Vec<String>,
    pub staleness_by_node: BTreeMap<String, StalenessExplanation>,
    pub continuity_by_take: BTreeMap<String, ContinuityReport>,
    pub budget_ledger: ProjectBudgetLedger,
    pub subgraph_recipes: Vec<project_model::SubgraphRecipe>,
}

impl CreativeStudioState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn open_lightbox(&mut self, node_id: impl Into<String>, takes: Vec<LightboxTake>) {
        self.lightbox = Some(TakeLightboxSession::new(node_id, takes));
        self.active_drawer = CreativeStudioDrawer::LightboxTriage;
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
        self.matrix_plan = Some(planned);
        self.active_drawer = CreativeStudioDrawer::MatrixShoot;
        self.matrix_plan
            .as_ref()
            .ok_or_else(|| "project_model.matrix.plan_missing".to_string())
    }

    pub fn sync_from_script_cursor(&mut self, doc_path: &str, byte_offset: usize) {
        self.highlighted_canvas_nodes = self
            .script_canvas_index
            .nodes_for_cursor(doc_path, byte_offset)
            .into_iter()
            .map(str::to_string)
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use project_model::TakeDecision;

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
}
