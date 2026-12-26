use std::collections::BTreeSet;
use std::sync::Arc;

use canvas::{CanvasDocument, NodeId, NodeLayout, Point, ViewPatch};
use media::playback::PixelSize;
use project_model::{
    GenerationKind, GenerationNode, InputRole, NodeKey, SelectorValue, SymbolCategory, SymbolRow,
    SymbolScope, Target, states_match,
};
use providers::{ExclusiveRolePair, InputRoleSpec, ReferenceRole};
use types::CancellationToken;
use workspace::{FileRevision, WorkspaceError, WorkspacePath};

use crate::platform_entry::{SemanticModelSchema, probe_reference_video_facts};
use crate::project_transaction::{
    ProjectEpoch, ProjectPatch, ProjectTransaction, TransactionReceipt,
};
use crate::semantic::derive_continuity;
use crate::semantic_canvas::{
    MOUNT_ROW_STEP, bound_media, canvas_id, canvas_path_for_id, encode_canvas_patches,
    excluded_roles, film_ordered_shots, generation_card_positions, inputs_patch,
    keyframe_references, occupied_ids, parse_semantic_canvas, still_card, updated_inputs,
    with_replaced_frame_sequence,
};
use crate::{
    AppError, AppHandle, ContinuityIssue, ContinuityShot, SeamInput, SeamShot, SemanticSnapshot,
    StoryboardJoin, app_error,
};

const RATIO_TOLERANCE: f64 = 0.03;
const STILL_OFFSET: f64 = 480.0;
const STILL_WIDTH: f64 = 320.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeamRepairRoute {
    ContinueFrame,
    ReferenceTail,
    BridgeFrame,
    GuideFrame,
}

impl SeamRepairRoute {
    pub const ALL: [Self; 4] = [
        Self::ContinueFrame,
        Self::ReferenceTail,
        Self::BridgeFrame,
        Self::GuideFrame,
    ];

    pub fn role(self) -> InputRole {
        match self {
            Self::ContinueFrame | Self::BridgeFrame => InputRole::FirstFrame,
            Self::ReferenceTail | Self::GuideFrame => InputRole::ReferenceImage,
        }
    }

    pub fn creates_still(self) -> bool {
        match self {
            Self::ContinueFrame | Self::ReferenceTail => false,
            Self::BridgeFrame | Self::GuideFrame => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SeamRepairBlock {
    ClipMissing,
    Locked,
    Loop,
    AlreadyApplied,
    StoryCut,
    StateConflict,
    FramingDiffers { clip: (u32, u32), shot: String },
    Unsupported,
    Excluded(Vec<SeamInput>),
    Full { maximum: usize },
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SeamRepairOption {
    route: SeamRepairRoute,
    blocked: Option<SeamRepairBlock>,
    replaces: Vec<SeamInput>,
}

impl SeamRepairOption {
    pub fn route(&self) -> SeamRepairRoute {
        self.route
    }

    pub fn blocked(&self) -> Option<&SeamRepairBlock> {
        self.blocked.as_ref()
    }

    pub fn replaces(&self) -> &[SeamInput] {
        &self.replaces
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SeamRepairPlan {
    epoch: ProjectEpoch,
    outgoing: NodeKey,
    incoming: NodeKey,
    clip_digest: Option<String>,
    incoming_revision: FileRevision,
    tail: Target,
    planned_ending: Option<String>,
    planned_opening: Option<String>,
    looks: Vec<String>,
    missing_looks: Vec<String>,
    issues: Vec<ContinuityIssue>,
    options: Vec<SeamRepairOption>,
}

impl SeamRepairPlan {
    pub fn epoch(&self) -> &ProjectEpoch {
        &self.epoch
    }

    pub fn outgoing(&self) -> &NodeKey {
        &self.outgoing
    }

    pub fn incoming(&self) -> &NodeKey {
        &self.incoming
    }

    pub fn planned_ending(&self) -> Option<&str> {
        self.planned_ending.as_deref()
    }

    pub fn planned_opening(&self) -> Option<&str> {
        self.planned_opening.as_deref()
    }

    pub fn looks(&self) -> &[String] {
        &self.looks
    }

    pub fn missing_looks(&self) -> &[String] {
        &self.missing_looks
    }

    pub fn issues(&self) -> &[ContinuityIssue] {
        &self.issues
    }

    pub fn options(&self) -> &[SeamRepairOption] {
        &self.options
    }

    pub fn option(&self, route: SeamRepairRoute) -> Option<&SeamRepairOption> {
        self.options.iter().find(|option| option.route == route)
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SeamRepairRequest {
    plan: SeamRepairPlan,
    route: SeamRepairRoute,
    still_name: String,
    still_prompt: String,
}

impl SeamRepairRequest {
    pub fn new(plan: SeamRepairPlan, route: SeamRepairRoute) -> Self {
        Self {
            plan,
            route,
            still_name: String::new(),
            still_prompt: String::new(),
        }
    }

    pub fn with_still(mut self, name: impl Into<String>, prompt: impl Into<String>) -> Self {
        self.still_name = name.into();
        self.still_prompt = prompt.into();
        self
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SeamRepairReceipt {
    transaction: TransactionReceipt,
    still: Option<NodeKey>,
    epoch: ProjectEpoch,
    path: WorkspacePath,
    revision: Option<FileRevision>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeamRepairStatus {
    Undoable,
    Applied,
    Replaced,
}

impl SeamRepairReceipt {
    pub fn transaction(&self) -> &TransactionReceipt {
        &self.transaction
    }

    pub fn still(&self) -> Option<&NodeKey> {
        self.still.as_ref()
    }
}

struct SeamRepairDraft {
    plan: SeamRepairPlan,
    snapshot: Arc<SemanticSnapshot>,
    path: WorkspacePath,
    source: String,
    video: GenerationNode,
}

struct RoleLimits {
    specs: Vec<InputRoleSpec>,
    exclusive: Vec<ExclusiveRolePair>,
}

impl RoleLimits {
    fn new(schema: Option<&SemanticModelSchema>) -> Self {
        match schema {
            Some(schema) => Self {
                specs: schema.input_roles().to_vec(),
                exclusive: schema.exclusive_role_groups().to_vec(),
            },
            None => Self {
                specs: vec![
                    InputRoleSpec::single(ReferenceRole::FirstFrame),
                    InputRoleSpec::new(ReferenceRole::ReferenceImage, u16::MAX),
                ],
                exclusive: vec![ExclusiveRolePair::frames_against_all_media()],
            },
        }
    }

    fn maximum(&self, role: InputRole) -> usize {
        self.specs
            .iter()
            .find(|spec| spec.role.as_str() == role.as_str())
            .map_or(0, |spec| usize::from(spec.maximum))
    }
}

struct SeamState<'a> {
    has_clip: bool,
    locked: bool,
    loops: bool,
    join: Option<StoryboardJoin>,
    state_conflict: bool,
    framing: Option<((u32, u32), String)>,
    tail: &'a Target,
    bound: &'a [SeamInput],
    limits: &'a RoleLimits,
}

impl SeamState<'_> {
    fn option(&self, route: SeamRepairRoute) -> SeamRepairOption {
        let role = route.role();
        let excluded = excluded_roles(role, &self.limits.exclusive);
        let replaces = self
            .bound
            .iter()
            .filter(|input| {
                input.role() == InputRole::FirstFrame
                    && (role == InputRole::FirstFrame
                        || excluded.contains(&input.role())
                        || input.target() == self.tail.as_str())
            })
            .cloned()
            .collect::<Vec<_>>();
        SeamRepairOption {
            route,
            blocked: self.block(route, &excluded, &replaces),
            replaces,
        }
    }

    fn block(
        &self,
        route: SeamRepairRoute,
        excluded: &[InputRole],
        replaces: &[SeamInput],
    ) -> Option<SeamRepairBlock> {
        let role = route.role();
        if !self.has_clip {
            return Some(SeamRepairBlock::ClipMissing);
        }
        if self.locked {
            return Some(SeamRepairBlock::Locked);
        }
        if self.loops {
            return Some(SeamRepairBlock::Loop);
        }
        if !route.creates_still()
            && self
                .bound
                .iter()
                .any(|input| input.role() == role && input.target() == self.tail.as_str())
        {
            return Some(SeamRepairBlock::AlreadyApplied);
        }
        if route == SeamRepairRoute::ContinueFrame {
            if self
                .join
                .is_some_and(|join| join != StoryboardJoin::Continue)
            {
                return Some(SeamRepairBlock::StoryCut);
            }
            if self.state_conflict {
                return Some(SeamRepairBlock::StateConflict);
            }
            if let Some((clip, shot)) = &self.framing {
                return Some(SeamRepairBlock::FramingDiffers {
                    clip: *clip,
                    shot: shot.clone(),
                });
            }
        }
        let maximum = self.limits.maximum(role);
        if maximum == 0 {
            return Some(SeamRepairBlock::Unsupported);
        }
        let conflicts = self
            .bound
            .iter()
            .filter(|input| excluded.contains(&input.role()) && !replaces.contains(input))
            .cloned()
            .collect::<Vec<_>>();
        if !conflicts.is_empty() {
            return Some(SeamRepairBlock::Excluded(conflicts));
        }
        let used = self
            .bound
            .iter()
            .filter(|input| input.role() == role && !replaces.contains(input))
            .map(SeamInput::target)
            .collect::<BTreeSet<_>>()
            .len();
        (used >= maximum).then_some(SeamRepairBlock::Full { maximum })
    }
}

fn framing_differs(clip: PixelSize, ratio: &str) -> bool {
    let Some((width, height)) = ratio.split_once(':') else {
        return false;
    };
    let (Ok(width), Ok(height)) = (width.trim().parse::<f64>(), height.trim().parse::<f64>())
    else {
        return false;
    };
    let actual = f64::from(clip.0) / f64::from(clip.1);
    let planned = width / height;
    actual.is_finite()
        && planned.is_finite()
        && planned > 0.0
        && (actual - planned).abs() / planned > RATIO_TOLERANCE
}

fn depends_on(core: &project_model::SemanticSnapshot, node: &NodeKey, source: &NodeKey) -> bool {
    let mut seen = BTreeSet::new();
    let mut queue = vec![node];
    while let Some(next) = queue.pop() {
        for dependency in core.dependencies_in(next) {
            if dependency == source {
                return true;
            }
            if seen.insert(dependency) {
                queue.push(dependency);
            }
        }
    }
    false
}

fn planned_state_conflict(
    outgoing: &ContinuityShot,
    incoming: &ContinuityShot,
) -> Option<ContinuityIssue> {
    let (ending, opening) = (outgoing.ending()?, incoming.opening()?);
    (incoming.join().is_none_or(StoryboardJoin::keeps_time) && !states_match(ending, opening))
        .then(|| ContinuityIssue::StateMismatch {
            nodes: vec![outgoing.node().clone(), incoming.node().clone()],
            outgoing: outgoing.title().to_owned(),
            incoming: incoming.title().to_owned(),
            ending: ending.to_owned(),
            opening: opening.to_owned(),
        })
}

fn still_ratio<'a>(
    core: &'a project_model::SemanticSnapshot,
    outgoing: &NodeKey,
    incoming: &'a GenerationNode,
) -> Result<Option<&'a str>, AppError> {
    let ratio = incoming.params().get("aspect-ratio");
    if ratio.is_none_or(|ratio| ratio.contains(':')) {
        return Ok(ratio);
    }
    Ok(video_row(core, outgoing)?
        .generation_params()
        .and_then(|params| params.get("aspect-ratio")))
}

fn video_row<'a>(
    core: &'a project_model::SemanticSnapshot,
    node: &NodeKey,
) -> Result<&'a SymbolRow, AppError> {
    let row = core
        .row_in_scope(node.scope(), node.id().as_str())
        .ok_or_else(|| app_error("project_model.ref.root_missing"))?;
    if row.generation_kind() != Some(GenerationKind::Video) || !row.members().is_empty() {
        return Err(app_error("project_model.ref.selector_forbidden"));
    }
    Ok(row)
}

fn still_layouts(
    document: &CanvasDocument,
    core: &project_model::SemanticSnapshot,
    scope: &SymbolScope,
    incoming: &str,
    still: &str,
) -> Result<Vec<ViewPatch>, AppError> {
    let ids = core
        .rows_in_scope(scope)
        .filter(|row| {
            row.category() == SymbolCategory::GenerationNode && row.members().is_empty()
        })
        .filter_map(|row| NodeId::parse(row.root().as_str()).ok());
    let cards = generation_card_positions(document, ids);
    let anchor = cards
        .iter()
        .find(|(id, _)| id.as_str() == incoming)
        .map(|(_, position)| *position)
        .ok_or_else(|| app_error("app.invalid_path"))?;
    let taken = cards
        .iter()
        .map(|(_, position)| *position)
        .chain(document.nodes().iter().map(|node| node.position()))
        .collect::<Vec<_>>();
    let x = anchor.x() - STILL_OFFSET;
    let mut y = anchor.y();
    while taken.iter().any(|card| {
        (card.x() - x).abs() < STILL_WIDTH && (card.y() - y).abs() < MOUNT_ROW_STEP
    }) {
        y += MOUNT_ROW_STEP;
    }
    let mut layouts = cards
        .into_iter()
        .filter(|(id, _)| document.layout(id).is_none())
        .map(|(id, position)| ViewPatch::SetLayout {
            layout: NodeLayout::new(id, position),
        })
        .collect::<Vec<_>>();
    layouts.push(ViewPatch::SetLayout {
        layout: NodeLayout::new(NodeId::parse(still)?, Point::new(x, y)?),
    });
    Ok(layouts)
}

impl AppHandle {
    pub async fn seam_repair_plan(
        &self,
        outgoing: NodeKey,
        incoming: NodeKey,
        cancel: CancellationToken,
    ) -> Result<SeamRepairPlan, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle
                .draft_seam_repair(&outgoing, &incoming, &cancel)
                .await
                .map(|draft| draft.plan)
        })
        .await
    }

    pub async fn apply_seam_repair(
        &self,
        request: SeamRepairRequest,
        cancel: CancellationToken,
    ) -> Result<SeamRepairReceipt, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.apply_seam_repair_inner(request, cancel).await })
            .await
    }

    pub fn seam_repair_status(&self, receipt: &SeamRepairReceipt) -> SeamRepairStatus {
        let Ok(semantic) = self.semantic_project() else {
            return SeamRepairStatus::Replaced;
        };
        let snapshot = semantic.snapshot();
        let still_exists = receipt.still.as_ref().is_none_or(|still| {
            snapshot
                .core()
                .row_in_scope(still.scope(), still.id().as_str())
                .is_some()
        });
        if semantic.epoch() != &receipt.epoch
            || semantic.source_revision(&receipt.path) != receipt.revision
            || !still_exists
        {
            return SeamRepairStatus::Replaced;
        }
        if semantic
            .undo_step()
            .is_some_and(|step| step.id() == receipt.transaction.transaction().as_str())
        {
            SeamRepairStatus::Undoable
        } else {
            SeamRepairStatus::Applied
        }
    }

    async fn draft_seam_repair(
        &self,
        outgoing: &NodeKey,
        incoming: &NodeKey,
        cancel: &CancellationToken,
    ) -> Result<SeamRepairDraft, AppError> {
        let scope = incoming.scope();
        if outgoing.scope() != scope || outgoing.id() == incoming.id() {
            return Err(app_error("app.semantic_transaction_invalid"));
        }
        let epoch = self.project_epoch()?;
        let (workspace, root) = self.current_project()?;
        let snapshot = self.semantic_project()?.snapshot();
        let core = snapshot.core();
        let outgoing_row = video_row(core, outgoing)?;
        let incoming_row = video_row(core, incoming)?;
        let path = WorkspacePath::parse(incoming_row.file())?;
        let (bytes, revision) = workspace.read(&path, cancel).await?.into_parts();
        let source = String::from_utf8(bytes)
            .map_err(|_| app_error("project_model.invalid_schema"))?;
        let video = project_model::parse_generation_node(&source, revision.as_str())
            .value()
            .cloned()
            .ok_or_else(|| app_error("project_model.invalid_schema"))?;

        let mut clip_digest = None;
        let mut dimensions = None;
        if let Some(clip) = SeamShot::from_row(core, outgoing_row).clip() {
            match workspace.digest_file(clip, cancel).await {
                Ok(digest) => {
                    dimensions =
                        probe_reference_video_facts(self, &root, clip, digest.blake3(), cancel)
                            .await
                            .ok()
                            .and_then(|facts| facts.dimensions());
                    clip_digest = Some(digest.blake3().to_owned());
                }
                Err(WorkspaceError::NotFound) => {}
                Err(error) => return Err(error.into()),
            }
        }
        let schema = self.semantic_node_schema_in_runtime(incoming).await;
        let limits = RoleLimits::new(schema.as_ref());
        let bound = bound_media(core, scope, &video);
        let references = keyframe_references(core, scope, &video);
        let media = self.media_snapshot().await.ok();
        let continuity =
            derive_continuity(&snapshot, &[outgoing_row, incoming_row], media.as_deref());
        let mut issues = continuity
            .issues()
            .iter()
            .filter(|issue| {
                issue.involves(incoming.id())
                    && (issue.involves(outgoing.id())
                        || matches!(issue, ContinuityIssue::AnchorMissing { .. }))
            })
            .cloned()
            .collect::<Vec<_>>();
        let planned = continuity.shot(incoming.id());
        let state_reported = issues.iter().any(|issue| {
            matches!(issue, ContinuityIssue::StateMismatch { .. }) && issue.involves(outgoing.id())
        });
        if !state_reported {
            issues.extend(
                continuity
                    .shot(outgoing.id())
                    .zip(planned)
                    .and_then(|(outgoing, incoming)| planned_state_conflict(outgoing, incoming)),
            );
        }
        let ratio = video
            .params()
            .get("aspect-ratio")
            .unwrap_or_else(|| core.creative_defaults().aspect_ratio());
        let tail = Target::symbol(outgoing.id().clone(), Vec::new())
            .with_selector(SelectorValue::Last);
        let state = SeamState {
            has_clip: clip_digest.is_some(),
            locked: video.locked(),
            loops: depends_on(core, outgoing, incoming),
            join: planned.and_then(|shot| shot.join()),
            state_conflict: issues.iter().any(|issue| issue.involves(outgoing.id())),
            framing: dimensions
                .filter(|clip| framing_differs(*clip, ratio))
                .map(|clip| ((clip.0, clip.1), ratio.to_owned())),
            tail: &tail,
            bound: &bound,
            limits: &limits,
        };
        let options = SeamRepairRoute::ALL
            .into_iter()
            .map(|route| state.option(route))
            .collect();
        let plan = SeamRepairPlan {
            epoch,
            outgoing: outgoing.clone(),
            incoming: incoming.clone(),
            clip_digest,
            incoming_revision: revision,
            planned_ending: continuity
                .shot(outgoing.id())
                .and_then(|shot| shot.ending())
                .map(str::to_owned),
            planned_opening: planned.and_then(|shot| shot.opening()).map(str::to_owned),
            looks: references.looks,
            missing_looks: references.missing,
            issues,
            options,
            tail,
        };
        Ok(SeamRepairDraft {
            plan,
            snapshot,
            path,
            source,
            video,
        })
    }

    async fn apply_seam_repair_inner(
        &self,
        request: SeamRepairRequest,
        cancel: CancellationToken,
    ) -> Result<SeamRepairReceipt, AppError> {
        self.state().available()?;
        let SeamRepairRequest {
            plan,
            route,
            still_name,
            still_prompt,
        } = request;
        let draft = self
            .draft_seam_repair(&plan.outgoing, &plan.incoming, &cancel)
            .await?;
        if draft.plan != plan {
            return Err(app_error("app.seam_repair_stale"));
        }
        let option = plan
            .option(route)
            .filter(|option| option.blocked.is_none())
            .ok_or_else(|| app_error("app.seam_repair_blocked"))?;
        if route.creates_still() && still_name.trim().is_empty() {
            return Err(app_error("app.semantic_transaction_invalid"));
        }
        let (_, workspace, semantic) = self.transaction_target(Some(&plan.epoch))?;
        let lane = semantic.lane.lock().await;
        self.validate_epoch(&semantic, Some(&plan.epoch))?;
        let snapshot = semantic.snapshot();
        if snapshot.version() != draft.snapshot.version() {
            return Err(app_error("app.seam_repair_stale"));
        }
        let core = snapshot.core();
        let scope = plan.incoming.scope();
        let mut patches = Vec::new();
        let mut still = None;
        let target = if route.creates_still() {
            let references = std::iter::once(plan.tail.as_braced())
                .chain(plan.looks.iter().cloned())
                .collect::<Vec<_>>();
            let (id, patch) = still_card(
                scope,
                still_ratio(core, &plan.outgoing, &draft.video)?,
                &still_name,
                &still_prompt,
                &references,
                &occupied_ids(core, scope),
            )?;
            patches.push(patch);
            let canvas_path = canvas_path_for_id(
                canvas_id(scope).ok_or_else(|| app_error("app.invalid_path"))?,
            )?;
            let (bytes, revision) = workspace.read(&canvas_path, &cancel).await?.into_parts();
            let document = parse_semantic_canvas(&bytes)?;
            let layouts = still_layouts(
                &document,
                core,
                scope,
                plan.incoming.id().as_str(),
                id.as_str(),
            )?;
            let (bytes, _) = encode_canvas_patches(&document, &layouts, &snapshot, scope)?;
            patches.push(ProjectPatch::write(canvas_path, bytes, Some(revision)));
            let target = id.as_str().to_owned();
            still = Some(NodeKey::new(scope.clone(), id));
            target
        } else {
            plan.tail.as_str().to_owned()
        };
        let mut inputs = draft.video.inputs().to_vec();
        if route != SeamRepairRoute::ContinueFrame && !option.replaces.is_empty() {
            let shots = film_ordered_shots(&workspace, core, scope).await?;
            let previous = shots
                .iter()
                .take_while(|shot| shot.root() != plan.incoming.id())
                .last();
            let follows_replaced = previous.is_some_and(|previous| {
                option.replaces.iter().any(|input| {
                    Target::parse(input.target())
                        .is_ok_and(|target| target.root() == Some(previous.root()))
                })
            });
            if follows_replaced {
                inputs = with_replaced_frame_sequence(core, scope, inputs);
            }
        }
        inputs.retain(|binding| {
            !option.replaces.iter().any(|input| {
                input.role().as_str() == binding.role() && input.target() == binding.target()
            })
        });
        let inputs = updated_inputs(&inputs, route.role(), &target);
        patches.push(inputs_patch(
            draft.path.clone(),
            plan.incoming_revision.clone(),
            &draft.source,
            &inputs,
        )?);
        let transaction = ProjectTransaction::new(plan.epoch.clone()).with_patches(patches);
        let transaction = self.commit_locked(transaction, cancel).await?;
        let revision = semantic.source_revision(&draft.path);
        drop(lane);
        Ok(SeamRepairReceipt {
            transaction,
            still,
            epoch: plan.epoch,
            path: draft.path,
            revision,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use providers::{
        MediaType, ModelParameterSchema, PromptLanguage, PromptPolicy, ReferenceExpansion,
        ServerRewrite, VideoPromptFormat,
    };

    fn limits(maximum: u16) -> RoleLimits {
        RoleLimits {
            specs: vec![
                InputRoleSpec::single(ReferenceRole::FirstFrame),
                InputRoleSpec::new(ReferenceRole::ReferenceImage, maximum),
            ],
            exclusive: Vec::new(),
        }
    }

    #[test]
    fn a_locked_opening_needs_one_continuous_moment() {
        let limits = limits(1);
        let tail = Target::parse("opening#last").expect("tail");
        let blocked = |change: fn(&mut SeamState<'_>), route: SeamRepairRoute| {
            let mut state = SeamState {
                has_clip: true,
                locked: false,
                loops: false,
                join: Some(StoryboardJoin::Continue),
                state_conflict: false,
                framing: None,
                tail: &tail,
                bound: &[],
                limits: &limits,
            };
            change(&mut state);
            state.option(route).blocked
        };
        let continues = SeamRepairRoute::ContinueFrame;
        assert_eq!(blocked(|_| {}, continues), None);
        assert_eq!(blocked(|state| state.join = None, continues), None);
        assert_eq!(
            blocked(|state| state.join = Some(StoryboardJoin::Cut), continues),
            Some(SeamRepairBlock::StoryCut)
        );
        assert_eq!(
            blocked(|state| state.join = Some(StoryboardJoin::Skip), continues),
            Some(SeamRepairBlock::StoryCut)
        );
        assert_eq!(
            blocked(|state| state.state_conflict = true, continues),
            Some(SeamRepairBlock::StateConflict)
        );
        assert_eq!(
            blocked(
                |state| state.framing = Some(((720, 1280), "16:9".to_owned())),
                continues
            ),
            Some(SeamRepairBlock::FramingDiffers {
                clip: (720, 1280),
                shot: "16:9".to_owned(),
            })
        );
        for route in SeamRepairRoute::ALL {
            assert_eq!(
                blocked(|state| state.locked = true, route),
                Some(SeamRepairBlock::Locked)
            );
            assert_eq!(
                blocked(|state| state.has_clip = false, route),
                Some(SeamRepairBlock::ClipMissing)
            );
            assert_eq!(
                blocked(|state| state.loops = true, route),
                Some(SeamRepairBlock::Loop)
            );
            if route != continues {
                assert_eq!(blocked(|state| state.state_conflict = true, route), None);
            }
        }
    }

    #[test]
    fn a_declared_policy_decides_frame_exclusions_under_any_model_name() {
        let excludes_audio = |model: &str, format: VideoPromptFormat| {
            let schema = ModelParameterSchema::new("studio", model, "", MediaType::Video)
                .with_prompt_policy(PromptPolicy::new(
                    format,
                    PromptLanguage::English,
                    ReferenceExpansion::EnglishAnchor,
                    ServerRewrite::None,
                ));
            let schema = SemanticModelSchema::from_provider(&schema);
            excluded_roles(InputRole::FirstFrame, schema.exclusive_role_groups())
                .contains(&InputRole::AudioReference)
        };
        assert!(excludes_audio("night-shift", VideoPromptFormat::MinimaxH3));
        assert!(!excludes_audio("minimax-h3", VideoPromptFormat::Generic));
    }

    #[test]
    fn framing_allows_encoder_rounding_and_ignores_open_ratios() {
        assert!(!framing_differs(PixelSize(864, 496), "16:9"));
        assert!(framing_differs(PixelSize(720, 1280), "16:9"));
        assert!(!framing_differs(PixelSize(720, 1280), "adaptive"));
        assert!(!framing_differs(PixelSize(0, 0), "16:9"));
    }
}

#[cfg(all(test, feature = "test-support"))]
mod transaction_tests {
    use super::*;
    use crate::NewSemanticProject;
    use crate::test_support::{ScriptedMediaProvider, TestAppHarness};
    use project_model::SymbolId;
    use providers::{
        MediaType, ModelParameterSchema, ProviderDescriptor, ProviderModel, ProviderModelType,
    };

    const WALKER: &str = "<entity id=\"walker\" kind=\"character\" name=\"Walker\">\n  <variant id=\"default\" name=\"Coat\">\n    <desc>Grey coat</desc>\n    <media id=\"front\" src=\"media/imports/walker.png\" name=\"Front\" />\n    <media id=\"line\" src=\"media/imports/walker.wav\" name=\"Line\" />\n  </variant>\n  <variant id=\"rain\" name=\"Raincoat\">\n    <desc>Raincoat</desc>\n    <anchor lang=\"en\">a woman in a yellow raincoat</anchor>\n  </variant>\n</entity>\n";

    fn node(id: &str, attributes: &str, inputs: &str, prompt: &str) -> String {
        let inputs = if inputs.is_empty() {
            String::new()
        } else {
            format!("\n  <inputs>\n    {inputs}\n  </inputs>")
        };
        format!(
            "<video-gen id=\"{id}\" name=\"{id}\"{attributes}>\n  <params model=\"minimax-h3\" provider=\"studio\" />{inputs}\n  <prompt>{prompt}</prompt>\n</video-gen>\n"
        )
    }

    fn schema() -> ModelParameterSchema {
        [
            InputRoleSpec::single(ReferenceRole::FirstFrame),
            InputRoleSpec::single(ReferenceRole::LastFrame),
            InputRoleSpec::new(ReferenceRole::ReferenceImage, 9),
            InputRoleSpec::new(ReferenceRole::AudioReference, 3),
        ]
        .into_iter()
        .fold(
            ModelParameterSchema::new("studio", "minimax-h3", "minimax-h3", MediaType::Video)
                .allow_unknown_parameters(true),
            ModelParameterSchema::with_input_role,
        )
    }

    fn key(id: &str) -> NodeKey {
        NodeKey::new(
            SymbolScope::Canvas(SymbolId::parse("main").expect("main")),
            SymbolId::parse(id).expect("node"),
        )
    }

    async fn write(handle: &AppHandle, path: &str, text: &str) {
        let path = WorkspacePath::parse(path).expect("path");
        let revision = handle
            .project_file_revision(&path)
            .await
            .expect("file revision");
        handle
            .write_project_file(&path, text, revision)
            .await
            .expect("write project file");
    }

    async fn read(handle: &AppHandle, path: &str) -> String {
        let path = WorkspacePath::parse(path).expect("path");
        String::from_utf8(handle.read_project_file(&path).await.expect("read file"))
            .expect("utf8 file")
    }

    async fn start(
        schema: ModelParameterSchema,
        opening: &str,
        next: &str,
    ) -> (TestAppHarness, AppHandle, Arc<ScriptedMediaProvider>) {
        let harness = TestAppHarness::start().await.expect("harness");
        let mut descriptor = ProviderDescriptor::new("studio", "Studio", "1");
        descriptor.models = vec![ProviderModel::new(
            "minimax-h3",
            "Video",
            ProviderModelType::Video,
        )];
        descriptor.requires_secret = false;
        let provider = Arc::new(ScriptedMediaProvider::new(descriptor).with_schema(schema));
        harness.install_media_provider(provider.clone());
        let handle = harness.handle();
        let directory = harness.data_directory().join("project");
        std::fs::create_dir_all(directory.join("media/outputs")).expect("media directory");
        handle
            .create_semantic_project(NewSemanticProject::new(directory.clone(), "Seams"))
            .await
            .expect("create project");
        std::fs::write(directory.join("media/outputs/opening.mp4"), "clip").expect("write clip");
        write(&handle, "entities/walker.xml", WALKER).await;
        write(&handle, "canvases/main/nodes/opening.xml", opening).await;
        write(&handle, "canvases/main/nodes/next.xml", next).await;
        write(
            &handle,
            "canvases/main/results/opening.json",
            r#"{"version":2,"node":"opening","src":"media/outputs/opening.mp4"}"#,
        )
        .await;
        write(
            &handle,
            "canvases/main/canvas.json",
            r#"{"openflowCanvas":true,"version":3,"id":"main","name":"Seams","layout":{"opening":{"position":{"x":0,"y":0}},"next":{"position":{"x":480,"y":0}}},"nodes":[]}"#,
        )
        .await;
        handle
            .refresh_semantic_snapshot()
            .await
            .expect("refresh snapshot");
        (harness, handle, provider)
    }

    async fn plan(handle: &AppHandle) -> SeamRepairPlan {
        handle
            .seam_repair_plan(key("opening"), key("next"), CancellationToken::new())
            .await
            .expect("seam repair plan")
    }

    async fn apply(
        handle: &AppHandle,
        plan: SeamRepairPlan,
        route: SeamRepairRoute,
    ) -> Result<SeamRepairReceipt, AppError> {
        handle
            .apply_seam_repair(
                SeamRepairRequest::new(plan, route).with_still("Bridge", "One still."),
                CancellationToken::new(),
            )
            .await
    }

    #[tokio::test]
    async fn h3_frames_refuse_inline_and_audio_references_and_a_guide_keeps_them() {
        let audio = "<ref role=\"audio-reference\" target=\"media/imports/line.wav\" />";
        let next = node("next", "", audio, "@{walker#image} walks.");
        let (_harness, handle, provider) =
            start(schema(), &node("opening", "", "", "Rain."), &next).await;
        let canvas = read(&handle, "canvases/main/canvas.json").await;
        let before = plan(&handle).await;
        for route in [SeamRepairRoute::ContinueFrame, SeamRepairRoute::BridgeFrame] {
            let Some(SeamRepairBlock::Excluded(inputs)) =
                before.option(route).and_then(SeamRepairOption::blocked)
            else {
                panic!("{route:?} must be refused");
            };
            assert_eq!(
                inputs
                    .iter()
                    .map(|input| (input.role(), input.inline()))
                    .collect::<Vec<_>>(),
                [
                    (InputRole::AudioReference, false),
                    (InputRole::ReferenceImage, true),
                ]
            );
            let error = apply(&handle, before.clone(), route)
                .await
                .expect_err("blocked route");
            assert_eq!(error.code().as_str(), "app.seam_repair_blocked");
        }
        let receipt = apply(&handle, before, SeamRepairRoute::GuideFrame)
            .await
            .expect("guide");
        let still = receipt.still().expect("still card");
        let wired = read(&handle, "canvases/main/nodes/next.xml").await;
        assert!(wired.contains(audio));
        assert!(wired.contains(&format!(
            "role=\"reference-image\" target=\"{}\"",
            still.id()
        )));
        assert!(wired.contains("@{walker#image} walks."));
        assert!(!wired.contains("first-frame"));
        let card = read(&handle, &format!("canvases/main/nodes/{}.xml", still.id())).await;
        assert!(card.contains("One still.\n\n@{opening#last} @{walker#image}"));
        assert_eq!(
            handle.seam_repair_status(&receipt),
            SeamRepairStatus::Undoable
        );
        handle
            .undo_project()
            .await
            .expect("undo")
            .expect("one undo step");
        assert_eq!(
            handle.seam_repair_status(&receipt),
            SeamRepairStatus::Replaced
        );
        assert_eq!(read(&handle, "canvases/main/nodes/next.xml").await, next);
        assert_eq!(read(&handle, "canvases/main/canvas.json").await, canvas);
        assert!(provider.recorded_requests().is_empty());
    }

    #[tokio::test]
    async fn a_schema_that_declares_its_exclusions_decides() {
        let next = node("next", "", "", "@{walker#image} walks.");
        let (_harness, handle, _provider) = start(
            schema().allow_mixed_frame_and_reference(),
            &node("opening", "", "", "Rain."),
            &next,
        )
        .await;
        let plan = plan(&handle).await;
        assert!(plan.options().iter().all(|option| option.blocked().is_none()));
        let receipt = apply(&handle, plan, SeamRepairRoute::ContinueFrame)
            .await
            .expect("continue");
        let wired = read(&handle, "canvases/main/nodes/next.xml").await;
        assert!(wired.contains("role=\"first-frame\" target=\"opening#last\""));
        for (path, text, is_replaced) in [
            ("entities/walker.xml", WALKER.replace("Grey", "Red"), false),
            ("canvases/main/nodes/next.xml", next, true),
        ] {
            write(&handle, path, &text).await;
            handle
                .refresh_semantic_snapshot()
                .await
                .expect("refresh snapshot");
            assert_eq!(
                handle.seam_repair_status(&receipt) == SeamRepairStatus::Replaced,
                is_replaced,
                "{path}"
            );
        }
    }

    #[tokio::test]
    async fn replacing_a_frame_is_announced_keeps_the_order_and_rejects_stale_plans() {
        let first = "<ref role=\"first-frame\" target=\"opening#last\" />";
        let (_harness, handle, _provider) = start(
            schema(),
            &node("opening", "", "", "Rain."),
            &node("next", "", first, "Rain."),
        )
        .await;
        let stale = plan(&handle).await;
        assert_eq!(
            stale
                .option(SeamRepairRoute::ContinueFrame)
                .and_then(SeamRepairOption::blocked),
            Some(&SeamRepairBlock::AlreadyApplied)
        );
        let changed = node("next", "", first, "Heavy rain.");
        write(&handle, "canvases/main/nodes/next.xml", &changed).await;
        handle
            .refresh_semantic_snapshot()
            .await
            .expect("refresh snapshot");
        let error = apply(&handle, stale, SeamRepairRoute::ReferenceTail)
            .await
            .expect_err("stale plan");
        assert_eq!(error.code().as_str(), "app.seam_repair_stale");
        assert_eq!(read(&handle, "canvases/main/nodes/next.xml").await, changed);

        let fresh = plan(&handle).await;
        let replaced = fresh
            .option(SeamRepairRoute::ReferenceTail)
            .expect("reference route")
            .replaces();
        assert_eq!(replaced.len(), 1);
        assert_eq!(replaced[0].target(), "opening#last");
        apply(&handle, fresh, SeamRepairRoute::ReferenceTail)
            .await
            .expect("reference tail");
        let wired = read(&handle, "canvases/main/nodes/next.xml").await;
        assert!(!wired.contains("first-frame"));
        assert!(wired.contains("role=\"reference-image\" target=\"opening#last\""));
        assert!(wired.contains("role=\"sequence\" target=\"opening\""));
        let seams = handle.video_seams(key("next")).await.expect("seams");
        assert_eq!(seams.len(), 1);
        assert_eq!(seams[0].outgoing().node(), &key("opening"));
    }

    #[tokio::test]
    async fn conflicting_looks_and_locked_shots_never_continue_a_frame() {
        let (_harness, handle, _provider) = start(
            schema(),
            &node("opening", "", "", "@{walker} waits."),
            &node("next", "", "", "@{walker/rain} walks."),
        )
        .await;
        let conflict = plan(&handle).await;
        assert_eq!(
            conflict
                .option(SeamRepairRoute::ContinueFrame)
                .and_then(SeamRepairOption::blocked),
            Some(&SeamRepairBlock::StateConflict)
        );
        assert_eq!(conflict.looks(), ["@{walker/rain#anchor}"]);
        assert_eq!(conflict.missing_looks().len(), 1);

        write(
            &handle,
            "canvases/main/nodes/next.xml",
            &node("next", " locked=\"true\"", "", "Rain."),
        )
        .await;
        handle
            .refresh_semantic_snapshot()
            .await
            .expect("refresh snapshot");
        let locked = plan(&handle).await;
        assert!(
            locked
                .options()
                .iter()
                .all(|option| option.blocked() == Some(&SeamRepairBlock::Locked))
        );
        let error = apply(&handle, locked, SeamRepairRoute::BridgeFrame)
            .await
            .expect_err("locked shot");
        assert_eq!(error.code().as_str(), "app.seam_repair_blocked");
    }

    #[tokio::test]
    async fn an_outgoing_shot_that_uses_the_incoming_one_never_forms_a_loop() {
        let opening = node(
            "opening",
            "",
            "<ref role=\"last-frame\" target=\"next#first\" />",
            "Rain.",
        );
        let next = node("next", "", "", "Rain.");
        let (_harness, handle, _provider) = start(schema(), &opening, &next).await;
        let looped = plan(&handle).await;
        assert!(
            looped
                .options()
                .iter()
                .all(|option| option.blocked() == Some(&SeamRepairBlock::Loop))
        );
        let error = apply(&handle, looped, SeamRepairRoute::BridgeFrame)
            .await
            .expect_err("looped shot");
        assert_eq!(error.code().as_str(), "app.seam_repair_blocked");
        assert_eq!(read(&handle, "canvases/main/nodes/next.xml").await, next);
    }

    #[tokio::test]
    async fn a_guide_for_an_adaptive_shot_keeps_the_filmed_ratio_and_skips_voice_media() {
        let with_ratio = |node: String, ratio: &str| {
            node.replace(
                "provider=\"studio\"",
                &format!("provider=\"studio\" aspect-ratio=\"{ratio}\""),
            )
        };
        let (_harness, handle, _provider) = start(
            schema(),
            &with_ratio(node("opening", "", "", "Rain."), "9:16"),
            &with_ratio(
                node("next", "", "", "@{walker/default/line} @{walker#image} walks."),
                "adaptive",
            ),
        )
        .await;
        let plan = plan(&handle).await;
        assert_eq!(plan.looks(), ["@{walker#image}"]);
        assert!(plan.missing_looks().is_empty());
        let receipt = apply(&handle, plan, SeamRepairRoute::GuideFrame)
            .await
            .expect("guide");
        let still = receipt.still().expect("still card");
        let card = read(&handle, &format!("canvases/main/nodes/{}.xml", still.id())).await;
        assert!(card.contains("aspect-ratio=\"9:16\""));
        assert!(card.contains("@{opening#last} @{walker#image}"));
        assert!(!card.contains("walker/default/line"));
    }

    #[tokio::test]
    async fn states_that_disagree_across_nonadjacent_rows_block_a_locked_opening() {
        let (_harness, handle, _provider) = start(
            schema(),
            &node("opening", "", "", "Rain."),
            &node("next", "", "", "Rain."),
        )
        .await;
        write(
            &handle,
            "docs/board.md",
            "---\nid: board\nkind: storyboard\nname: Board\n---\n\n| 镜号 | 片段/生成方式 | 时长 | 接上一镜 | 画面任务 | 镜头 | 开始状态 | 画面与动作 | 结束状态 | 台词/声音 | 关联资产 |\n| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n| S01 | opening | 4s | 开场 | 等 | 中景 | 林晓站在窗边 | 等 | 林晓站在窗边 | 无 | 无 |\n| S02 | insert | 2s | 切镜头 | 雨 | 特写 | 窗外下雨 | 雨 | 窗外下雨 | 无 | 无 |\n| S03 | next | 4s | 接着演 | 坐 | 中景 | 林晓坐在窗边 | 看 | 林晓坐在窗边 | 无 | 无 |\n",
        )
        .await;
        handle
            .refresh_semantic_snapshot()
            .await
            .expect("refresh snapshot");
        let plan = plan(&handle).await;
        assert!(plan.issues().iter().any(|issue| {
            matches!(issue, ContinuityIssue::StateMismatch { .. })
                && issue.involves(key("opening").id())
                && issue.involves(key("next").id())
        }));
        assert_eq!(
            plan.option(SeamRepairRoute::ContinueFrame)
                .and_then(SeamRepairOption::blocked),
            Some(&SeamRepairBlock::StateConflict)
        );
        assert_eq!(
            plan.option(SeamRepairRoute::BridgeFrame)
                .and_then(SeamRepairOption::blocked),
            None
        );
    }
}
