use crate::contracts::{
    Diagnostic, DiagnosticCode, NodeKey, Severity, SymbolCategory, SymbolId, SymbolScope,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Freshness {
    MissingOutput,
    PendingFacts,
    Invalid,
    UnverifiedOutput,
    Fresh,
    Stale,
}

impl Freshness {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MissingOutput => "missing_output",
            Self::PendingFacts => "pending_facts",
            Self::Invalid => "invalid",
            Self::UnverifiedOutput => "unverified_output",
            Self::Fresh => "fresh",
            Self::Stale => "stale",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DependencyGraph {
    forward: BTreeMap<NodeKey, BTreeSet<NodeKey>>,
    reverse: BTreeMap<NodeKey, BTreeSet<NodeKey>>,
    file_forward: BTreeMap<String, BTreeSet<String>>,
    file_reverse: BTreeMap<String, BTreeSet<String>>,
}

impl DependencyGraph {
    pub fn add_edge(&mut self, from: SymbolId, to: SymbolId) {
        self.add_edge_in(NodeKey::global(from), NodeKey::global(to));
    }

    pub fn add_edge_in(&mut self, from: NodeKey, to: NodeKey) {
        self.forward
            .entry(from.clone())
            .or_default()
            .insert(to.clone());
        self.reverse.entry(to).or_default().insert(from);
    }

    pub fn add_file_edge(&mut self, from: impl Into<String>, to: impl Into<String>) {
        let from = from.into();
        let to = to.into();
        if from == to {
            return;
        }
        self.file_forward
            .entry(from.clone())
            .or_default()
            .insert(to.clone());
        self.file_reverse.entry(to).or_default().insert(from);
    }

    pub fn is_empty(&self) -> bool {
        self.forward.is_empty() && self.file_forward.is_empty()
    }

    pub fn dependencies(&self, node: &SymbolId) -> Vec<&SymbolId> {
        self.dependencies_in(&NodeKey::global(node.clone()))
            .into_iter()
            .map(NodeKey::id)
            .collect()
    }

    pub fn dependencies_in(&self, node: &NodeKey) -> Vec<&NodeKey> {
        self.forward
            .get(node)
            .map(|set| set.iter().collect())
            .unwrap_or_default()
    }

    pub fn dependents(&self, node: &SymbolId) -> Vec<&SymbolId> {
        self.dependents_in(&NodeKey::global(node.clone()))
            .into_iter()
            .map(NodeKey::id)
            .collect()
    }

    pub fn dependents_in(&self, node: &NodeKey) -> Vec<&NodeKey> {
        self.reverse
            .get(node)
            .map(|set| set.iter().collect())
            .unwrap_or_default()
    }

    pub fn file_dependencies(&self, path: &str) -> Vec<&str> {
        self.file_forward
            .get(path)
            .map(|set| set.iter().map(String::as_str).collect())
            .unwrap_or_default()
    }

    pub fn file_dependents(&self, path: &str) -> Vec<&str> {
        self.file_reverse
            .get(path)
            .map(|set| set.iter().map(String::as_str).collect())
            .unwrap_or_default()
    }

    pub fn affected_files(&self, changed: &[String]) -> BTreeSet<String> {
        let mut affected = BTreeSet::new();
        let mut queue = changed.to_vec();
        while let Some(path) = queue.pop() {
            if !affected.insert(path.clone()) {
                continue;
            }
            if let Some(dependents) = self.file_reverse.get(&path) {
                queue.extend(dependents.iter().cloned());
            }
        }
        affected
    }

    pub fn strongly_connected(&self) -> Vec<Vec<SymbolId>> {
        self.strongly_connected_in()
            .into_iter()
            .map(|component| {
                component
                    .into_iter()
                    .map(|node| node.id().clone())
                    .collect()
            })
            .collect()
    }

    pub fn strongly_connected_in(&self) -> Vec<Vec<NodeKey>> {
        let nodes = self
            .forward
            .keys()
            .chain(self.reverse.keys())
            .cloned()
            .collect::<BTreeSet<_>>();
        let mut state = TarjanState::new();
        for node in nodes {
            if !state.indices.contains_key(&node) {
                state.strong_connect(&node, self);
            }
        }
        state.components
    }

    pub fn topological_layers(
        &self,
        targets: &[SymbolId],
        eligible: &BTreeSet<SymbolId>,
    ) -> Result<Vec<Vec<SymbolId>>, Vec<SymbolId>> {
        let target_keys = targets
            .iter()
            .cloned()
            .map(NodeKey::global)
            .collect::<Vec<_>>();
        let eligible_keys = eligible
            .iter()
            .cloned()
            .map(NodeKey::global)
            .collect::<BTreeSet<_>>();
        self.topological_layers_in(&target_keys, &eligible_keys)
            .map(|layers| {
                layers
                    .into_iter()
                    .map(|layer| layer.into_iter().map(|node| node.id().clone()).collect())
                    .collect()
            })
            .map_err(|cycle| cycle.into_iter().map(|node| node.id().clone()).collect())
    }

    pub fn topological_layers_in(
        &self,
        targets: &[NodeKey],
        eligible: &BTreeSet<NodeKey>,
    ) -> Result<Vec<Vec<NodeKey>>, Vec<NodeKey>> {
        let mut reachable = BTreeSet::new();
        let mut queue = targets.to_vec();
        while let Some(node) = queue.pop() {
            if !eligible.contains(&node) || !reachable.insert(node.clone()) {
                continue;
            }
            if let Some(dependencies) = self.forward.get(&node) {
                queue.extend(dependencies.iter().cloned());
            }
        }
        let mut pending = BTreeMap::<NodeKey, BTreeSet<NodeKey>>::new();
        let mut dependents = BTreeMap::<NodeKey, BTreeSet<NodeKey>>::new();
        for node in &reachable {
            let dependencies = self
                .forward
                .get(node)
                .map(|set| {
                    set.iter()
                        .filter(|dependency| reachable.contains(*dependency))
                        .cloned()
                        .collect::<BTreeSet<_>>()
                })
                .unwrap_or_default();
            for dependency in &dependencies {
                dependents
                    .entry(dependency.clone())
                    .or_default()
                    .insert(node.clone());
            }
            pending.insert(node.clone(), dependencies);
        }
        let mut layers = Vec::new();
        let mut ready = pending
            .iter()
            .filter(|(_, dependencies)| dependencies.is_empty())
            .map(|(node, _)| node.clone())
            .collect::<Vec<_>>();
        while !ready.is_empty() {
            ready.sort();
            let layer = ready.clone();
            layers.push(layer.clone());
            let mut next = Vec::new();
            for node in &layer {
                pending.remove(node);
                if let Some(children) = dependents.get(node) {
                    for child in children {
                        if let Some(dependencies) = pending.get_mut(child) {
                            dependencies.remove(node);
                            if dependencies.is_empty() {
                                next.push(child.clone());
                            }
                        }
                    }
                }
            }
            ready = next;
        }
        if pending.is_empty() {
            Ok(layers)
        } else {
            Err(pending.into_keys().collect())
        }
    }
}

struct TarjanState {
    index: usize,
    indices: BTreeMap<NodeKey, usize>,
    low_links: BTreeMap<NodeKey, usize>,
    stack: Vec<NodeKey>,
    on_stack: BTreeSet<NodeKey>,
    components: Vec<Vec<NodeKey>>,
}

impl TarjanState {
    fn new() -> Self {
        Self {
            index: 0,
            indices: BTreeMap::new(),
            low_links: BTreeMap::new(),
            stack: Vec::new(),
            on_stack: BTreeSet::new(),
            components: Vec::new(),
        }
    }

    fn strong_connect(&mut self, root: &NodeKey, graph: &DependencyGraph) {
        let mut call_stack: Vec<(NodeKey, Vec<NodeKey>, usize)> = Vec::new();
        let mut entry = self.enter(root, graph);
        entry.2 = 0;
        call_stack.push(entry);
        while let Some((node, neighbours, cursor)) = call_stack.last_mut() {
            let node = node.clone();
            if *cursor < neighbours.len() {
                let child = neighbours[*cursor].clone();
                *cursor += 1;
                if !self.indices.contains_key(&child) {
                    let entry = self.enter(&child, graph);
                    call_stack.push(entry);
                } else if self.on_stack.contains(&child) {
                    let child_index = self.indices.get(&child).copied().unwrap_or(0);
                    if let Some(low) = self.low_links.get_mut(&node) {
                        *low = (*low).min(child_index);
                    }
                }
                continue;
            }
            let current_index = self.indices.get(&node).copied().unwrap_or(0);
            let current_low = self.low_links.get(&node).copied().unwrap_or(0);
            if current_low == current_index {
                let mut component = Vec::new();
                while let Some(top) = self.stack.pop() {
                    self.on_stack.remove(&top);
                    let is_current = top == node;
                    component.push(top);
                    if is_current {
                        break;
                    }
                }
                if component.len() > 1
                    || component.first().is_some_and(|member| {
                        graph
                            .forward
                            .get(member)
                            .is_some_and(|targets| targets.contains(member))
                    })
                {
                    self.components.push(component);
                }
            }
            call_stack.pop();
            if let Some((parent, _, _)) = call_stack.last() {
                let parent_low = self.low_links.get(parent).copied().unwrap_or(0);
                self.low_links
                    .insert(parent.clone(), parent_low.min(current_low));
            }
        }
    }

    fn enter(
        &mut self,
        node: &NodeKey,
        graph: &DependencyGraph,
    ) -> (NodeKey, Vec<NodeKey>, usize) {
        let index = self.index;
        self.index += 1;
        self.indices.insert(node.clone(), index);
        self.low_links.insert(node.clone(), index);
        self.stack.push(node.clone());
        self.on_stack.insert(node.clone());
        let neighbours = graph
            .forward
            .get(node)
            .map(|set| set.iter().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        (node.clone(), neighbours, 0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SkipReason {
    Locked,
    FreshOutput,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SkippedNode {
    pub(crate) node: SymbolId,
    pub(crate) reason: SkipReason,
}

impl SkippedNode {
    pub fn new(node: SymbolId, reason: SkipReason) -> Self {
        Self { node, reason }
    }

    pub fn node(&self) -> &SymbolId {
        &self.node
    }

    pub fn reason(&self) -> SkipReason {
        self.reason
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct RunLayers {
    pub(crate) layers: Vec<Vec<SymbolId>>,
    pub(crate) reused: Vec<SymbolId>,
    pub(crate) skipped: Vec<SkippedNode>,
}

impl RunLayers {
    pub fn layers(&self) -> &[Vec<SymbolId>] {
        &self.layers
    }

    pub fn reused(&self) -> &[SymbolId] {
        &self.reused
    }

    pub fn skipped(&self) -> &[SkippedNode] {
        &self.skipped
    }

    pub fn node_count(&self) -> usize {
        self.layers.iter().map(Vec::len).sum()
    }
}

pub fn plan_run(
    snapshot: &crate::contracts::SemanticSnapshot,
    targets: &[SymbolId],
) -> Result<RunLayers, Diagnostic> {
    plan_run_in(snapshot, &SymbolScope::Global, targets)
}

pub fn plan_run_in(
    snapshot: &crate::contracts::SemanticSnapshot,
    scope: &SymbolScope,
    targets: &[SymbolId],
) -> Result<RunLayers, Diagnostic> {
    for target in targets {
        if snapshot.row_in_scope(scope, target.as_str()).is_none() {
            return Err(Diagnostic::new(
                DiagnosticCode::new("project_model.ref.root_missing"),
                Severity::Error,
                0..0,
                String::new(),
            )
            .with_field("target")
            .with_expected("an existing generation node"));
        }
    }
    let mut skipped = Vec::new();
    let mut reused = Vec::new();
    let mut eligible = BTreeSet::new();
    let mut queue = targets
        .iter()
        .cloned()
        .map(|id| NodeKey::new(scope.clone(), id))
        .collect::<Vec<_>>();
    let mut visited = BTreeSet::new();
    while let Some(node) = queue.pop() {
        if !visited.insert(node.clone()) {
            continue;
        }
        let Some(row) = snapshot.row_by_key(&node) else {
            continue;
        };
        if row.category != SymbolCategory::GenerationNode {
            continue;
        }
        if let Some(diagnostic) = snapshot.runnable_conflict(&node) {
            return Err(diagnostic);
        }
        if row.generation_locked() {
            skipped.push(SkippedNode::new(node.id().clone(), SkipReason::Locked));
            continue;
        }
        if snapshot.freshness_in(&node) == Some(Freshness::Fresh) {
            reused.push(node.id().clone());
            continue;
        }
        eligible.insert(node.clone());
        for dependency in snapshot.dependencies_in(&node) {
            queue.push(dependency.clone());
        }
    }
    let target_keys = targets
        .iter()
        .cloned()
        .map(|id| NodeKey::new(scope.clone(), id))
        .collect::<Vec<_>>();
    let layers = snapshot
        .graph_layers(&target_keys, &eligible)
        .map_err(|cycle| dependency_cycle_diagnostic(snapshot, &cycle))?
        .into_iter()
        .map(|layer| layer.into_iter().map(|node| node.id().clone()).collect())
        .collect();
    reused.sort();
    reused.dedup();
    Ok(RunLayers {
        layers,
        reused,
        skipped,
    })
}

fn dependency_cycle_diagnostic(
    snapshot: &crate::contracts::SemanticSnapshot,
    nodes: &[NodeKey],
) -> Diagnostic {
    let first = nodes.first();
    let (definition, revision) = first
        .and_then(|node| snapshot.row_by_key(node))
        .map(|row| (row.definition.clone(), row.revision.clone()))
        .unwrap_or((0..0, String::new()));
    let mut diagnostic = Diagnostic::new(
        DiagnosticCode::DEPENDENCY_CYCLE,
        Severity::Error,
        definition,
        revision,
    )
    .with_expected("an acyclic dependency graph");
    for node in nodes {
        if let Some(row) = snapshot.row_by_key(node) {
            diagnostic = diagnostic.with_related(crate::contracts::RelatedLocation::in_file(
                row.file.clone(),
                row.definition.clone(),
                row.revision.clone(),
            ));
        }
    }
    diagnostic
}
