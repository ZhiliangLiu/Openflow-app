use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::contracts::{Diagnostic, SemanticSnapshot, SymbolCategory, SymbolId};
use crate::graph::{Freshness, RunLayers, SkipReason, plan_run};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum StalenessCause {
    UpstreamSymbolChanged {
        symbol: String,
        display_name: String,
        previous_revision: Option<String>,
        current_revision: String,
    },
    UpstreamMediaChanged {
        media_path: String,
        previous_digest: Option<String>,
        current_digest: String,
    },
    PromptChanged {
        previous_digest: String,
        current_digest: String,
    },
    ParametersChanged {
        previous_digest: String,
        current_digest: String,
    },
    MissingOutput,
    UnverifiedOutput,
    PendingMediaFacts,
    InvalidNode,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdoptedDigestRecord {
    pub prompt_digest: Option<String>,
    pub params_digest: Option<String>,
    pub upstream_revisions: BTreeMap<String, String>,
    pub media_digests: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StalenessExplanation {
    pub node: String,
    pub display_name: String,
    pub freshness: String,
    pub locked: bool,
    pub causes: Vec<StalenessCause>,
    pub affected_downstream_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CascadeImpactSummary {
    pub will_run: Vec<String>,
    pub reused_fresh: Vec<String>,
    pub protected_locked: Vec<String>,
    pub layer_count: usize,
    pub estimated_run_cost_cents: u64,
    pub estimated_saved_by_locks_cents: u64,
    pub explanations: Vec<StalenessExplanation>,
}

pub fn content_digest_hex(content: &str) -> String {
    blake3::hash(content.as_bytes()).to_hex().to_string()
}

pub fn explain_staleness(
    snapshot: &SemanticSnapshot,
    node: &SymbolId,
    previous: Option<&AdoptedDigestRecord>,
) -> Option<StalenessExplanation> {
    let row = snapshot.row(node.as_str())?;
    if row.category() != SymbolCategory::GenerationNode {
        return None;
    }

    let freshness = snapshot.freshness(node).unwrap_or(Freshness::MissingOutput);
    let locked = row.generation_locked();
    let mut causes = Vec::new();

    match freshness {
        Freshness::MissingOutput => causes.push(StalenessCause::MissingOutput),
        Freshness::UnverifiedOutput => causes.push(StalenessCause::UnverifiedOutput),
        Freshness::PendingFacts => causes.push(StalenessCause::PendingMediaFacts),
        Freshness::Invalid => causes.push(StalenessCause::InvalidNode),
        Freshness::Fresh => {}
        Freshness::Stale => {}
    }

    if freshness != Freshness::Fresh {
        if let Some(record) = previous {
            if let (Some(prev_prompt), Some(curr_prompt)) =
                (record.prompt_digest.as_deref(), row.generation_prompt())
            {
                let current_digest = content_digest_hex(curr_prompt);
                if prev_prompt != current_digest {
                    causes.push(StalenessCause::PromptChanged {
                        previous_digest: prev_prompt.to_string(),
                        current_digest,
                    });
                }
            }

            if let (Some(prev_params), Some(curr_params)) =
                (record.params_digest.as_deref(), row.generation_params())
            {
                let serialized = format!("{curr_params:?}");
                let current_digest = content_digest_hex(&serialized);
                if prev_params != current_digest {
                    causes.push(StalenessCause::ParametersChanged {
                        previous_digest: prev_params.to_string(),
                        current_digest,
                    });
                }
            }

            for dep in snapshot.dependencies(node) {
                if let Some(dep_row) = snapshot.row(dep.as_str()) {
                    let prev_rev = record.upstream_revisions.get(dep.as_str());
                    let rev_changed = prev_rev.map(String::as_str) != Some(dep_row.revision());
                    let dep_blocks_reuse = dep_row.category() == SymbolCategory::GenerationNode
                        && !dep_row.generation_locked()
                        && snapshot.freshness(dep) != Some(Freshness::Fresh);
                    if rev_changed || dep_blocks_reuse {
                        causes.push(StalenessCause::UpstreamSymbolChanged {
                            symbol: dep.as_str().to_string(),
                            display_name: dep_row.display_name().to_string(),
                            previous_revision: prev_rev.cloned(),
                            current_revision: dep_row.revision().to_string(),
                        });
                    }
                    let media_path = dep_row
                        .media_source()
                        .or_else(|| snapshot.output_media(dep).map(|(path, _)| path));
                    if let Some(media_path) = media_path {
                        let current_digest = snapshot
                            .facts()
                            .get(media_path)
                            .and_then(|entry| entry.source_digest())
                            .map(str::to_owned)
                            .unwrap_or_else(|| content_digest_hex(dep_row.revision()));
                        let prev_digest = record.media_digests.get(media_path);
                        if prev_digest.is_some()
                            && prev_digest.map(String::as_str) != Some(current_digest.as_str())
                        {
                            causes.push(StalenessCause::UpstreamMediaChanged {
                                media_path: media_path.to_string(),
                                previous_digest: prev_digest.cloned(),
                                current_digest,
                            });
                        }
                    }
                }
            }
        } else if freshness == Freshness::Stale {
            let deps = snapshot.dependencies(node);
            for dep in &deps {
                if let Some(dep_row) = snapshot.row(dep.as_str()) {
                    if dep_row.category() == SymbolCategory::GenerationNode
                        && dep_row.generation_locked()
                    {
                        continue;
                    }
                    causes.push(StalenessCause::UpstreamSymbolChanged {
                        symbol: dep.as_str().to_string(),
                        display_name: dep_row.display_name().to_string(),
                        previous_revision: None,
                        current_revision: dep_row.revision().to_string(),
                    });
                }
            }
            if causes.is_empty() {
                for dep in deps {
                    if let Some(dep_row) = snapshot.row(dep.as_str()) {
                        causes.push(StalenessCause::UpstreamSymbolChanged {
                            symbol: dep.as_str().to_string(),
                            display_name: dep_row.display_name().to_string(),
                            previous_revision: None,
                            current_revision: dep_row.revision().to_string(),
                        });
                    }
                }
            }
        }
    }

    let affected_downstream_count = count_transitive_dependents(snapshot, node);

    Some(StalenessExplanation {
        node: node.as_str().to_string(),
        display_name: row.display_name().to_string(),
        freshness: freshness.as_str().to_string(),
        locked,
        causes,
        affected_downstream_count,
    })
}

pub fn summarize_cascade_impact(
    snapshot: &SemanticSnapshot,
    targets: &[SymbolId],
    per_node_cost_cents: &BTreeMap<String, u64>,
    previous_records: &BTreeMap<String, AdoptedDigestRecord>,
) -> Result<(RunLayers, CascadeImpactSummary), Diagnostic> {
    let plan = plan_run(snapshot, targets)?;

    let will_run: Vec<String> = plan
        .layers()
        .iter()
        .flat_map(|layer| layer.iter().map(|id| id.as_str().to_string()))
        .collect();

    let reused_fresh: Vec<String> = plan
        .reused()
        .iter()
        .map(|id| id.as_str().to_string())
        .collect();

    let mut protected_locked = Vec::new();
    for skipped in plan.skipped() {
        if skipped.reason() == SkipReason::Locked {
            protected_locked.push(skipped.node().as_str().to_string());
        }
    }
    protected_locked.sort();
    protected_locked.dedup();

    let estimated_run_cost_cents = will_run
        .iter()
        .map(|id| per_node_cost_cents.get(id).copied().unwrap_or(0))
        .fold(0u64, u64::saturating_add);

    let estimated_saved_by_locks_cents = protected_locked
        .iter()
        .map(|id| per_node_cost_cents.get(id).copied().unwrap_or(0))
        .fold(0u64, u64::saturating_add);

    let mut explained_ids = BTreeSet::new();
    for id in will_run
        .iter()
        .chain(reused_fresh.iter())
        .chain(protected_locked.iter())
    {
        explained_ids.insert(id.clone());
    }

    let mut explanations = Vec::new();
    for id_str in explained_ids {
        if let Ok(sym_id) = SymbolId::parse(&id_str)
            && let Some(exp) = explain_staleness(snapshot, &sym_id, previous_records.get(&id_str))
        {
            explanations.push(exp);
        }
    }

    let summary = CascadeImpactSummary {
        will_run,
        reused_fresh,
        protected_locked,
        layer_count: plan.layers().len(),
        estimated_run_cost_cents,
        estimated_saved_by_locks_cents,
        explanations,
    };

    Ok((plan, summary))
}

fn count_transitive_dependents(snapshot: &SemanticSnapshot, root: &SymbolId) -> usize {
    let mut visited = BTreeSet::new();
    visited.insert(root.clone());
    let mut stack = vec![root.clone()];
    while let Some(current) = stack.pop() {
        for dep in snapshot.dependents(&current) {
            if visited.insert(dep.clone()) {
                stack.push(dep.clone());
            }
        }
    }
    visited.len().saturating_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_digest_is_deterministic_and_sensitive() {
        let a = content_digest_hex("rainy neon street");
        let b = content_digest_hex("rainy neon street");
        let c = content_digest_hex("sunny beach street");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(a.len(), 64);
    }

    #[test]
    fn explain_staleness_returns_none_for_missing_node() {
        let snapshot = SemanticSnapshot::empty();
        let node = SymbolId::parse("shot_01").expect("valid id");
        assert!(explain_staleness(&snapshot, &node, None).is_none());
    }

    #[test]
    fn summarize_cascade_impact_reports_missing_target() {
        let snapshot = SemanticSnapshot::empty();
        let target = SymbolId::parse("shot_01").expect("valid id");
        let err =
            summarize_cascade_impact(&snapshot, &[target], &BTreeMap::new(), &BTreeMap::new())
                .expect_err("missing target must error");
        assert_eq!(err.code().as_str(), "project_model.ref.root_missing");
    }
}
