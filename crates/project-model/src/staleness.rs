use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::compiler::resolve;
use crate::contracts::{
    Diagnostic, NodeKey, SemanticSnapshot, SymbolCategory, SymbolId, Target,
};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ConsumedFieldKind {
    Description,
    PrimaryImage,
    ExplicitMedia,
    ImplicitMediaSlot,
    NodeOutput,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsumedReferenceDigest {
    pub root_symbol: String,
    pub canonical_address: String,
    pub field_kind: ConsumedFieldKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_path: Option<String>,
    pub content_digest: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdoptedDigestRecord {
    pub prompt_digest: Option<String>,
    pub params_digest: Option<String>,
    pub upstream_revisions: BTreeMap<String, String>,
    pub media_digests: BTreeMap<String, String>,
    #[serde(default)]
    pub consumed_references: Vec<ConsumedReferenceDigest>,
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

            let has_selector_summary = !record.consumed_references.is_empty();
            let consumed_media_paths: BTreeSet<&str> = record
                .consumed_references
                .iter()
                .filter_map(|item| item.media_path.as_deref())
                .collect();
            for dep in snapshot.dependencies(node) {
                if let Some(dep_row) = snapshot.row(dep.as_str()) {
                    let prev_rev = record.upstream_revisions.get(dep.as_str());
                    let rev_changed = prev_rev.map(String::as_str) != Some(dep_row.revision());
                    let dep_blocks_reuse = dep_row.category() == SymbolCategory::GenerationNode
                        && !dep_row.generation_locked()
                        && snapshot.freshness(dep) != Some(Freshness::Fresh);
                    let selector_changed = if has_selector_summary
                        && dep_row.category() != SymbolCategory::GenerationNode
                    {
                        let dep_consumed: Vec<&ConsumedReferenceDigest> = record
                            .consumed_references
                            .iter()
                            .filter(|item| item.root_symbol == dep.as_str())
                            .collect();
                        if dep_consumed.is_empty() {
                            rev_changed
                        } else {
                            dep_consumed
                                .iter()
                                .any(|item| consumed_reference_changed(snapshot, item))
                        }
                    } else {
                        rev_changed
                    };
                    if selector_changed || dep_blocks_reuse {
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
                        let media_was_consumed =
                            !has_selector_summary || consumed_media_paths.contains(media_path);
                        if media_was_consumed {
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

    #[test]
    fn legacy_adopted_digest_record_deserializes_without_consumed_references() {
        let legacy_json = r#"{
            "prompt_digest": "p-1",
            "params_digest": "pa-1",
            "upstream_revisions": {},
            "media_digests": {}
        }"#;
        let record: AdoptedDigestRecord =
            serde_json::from_str(legacy_json).expect("legacy record should deserialize");
        assert!(record.consumed_references.is_empty());
        assert_eq!(record.prompt_digest.as_deref(), Some("p-1"));
    }

    fn snapshot_with_entity(previous: Option<&SemanticSnapshot>, entity: &str) -> SemanticSnapshot {
        use crate::{SemanticUpdate, SourceFile, parse_source, update_snapshot};
        use std::sync::Arc;
        let delta = parse_source(
            SourceFile::new(
                "entities/hero.xml".to_owned(),
                content_digest_hex(entity),
                Arc::from(entity.as_bytes()),
            ),
            None,
        );
        update_snapshot(previous, SemanticUpdate::new().with_file(delta))
    }

    #[test]
    fn desc_only_consumed_reference_ignores_unconsumed_media_and_detects_desc_change() {
        let entity_v1 = r#"<entity id="hero" kind="character" name="林霄">
  <variant id="default" name="默认">
    <desc>银色短发，黑色风衣</desc>
    <media id="m1" src="media/imports/a.png" name="a" />
  </variant>
  <variant id="battle" name="战损">
    <desc>战损披风</desc>
  </variant>
</entity>"#;
        let snap1 = snapshot_with_entity(None, entity_v1);
        let consumed = ConsumedReferenceDigest {
            canonical_address: "hero/default".to_owned(),
            root_symbol: "hero".to_owned(),
            field_kind: ConsumedFieldKind::Description,
            media_path: None,
            content_digest: content_digest_hex("银色短发，黑色风衣"),
        };
        assert!(!consumed_reference_changed(&snap1, &consumed));

        let entity_media_only = r#"<entity id="hero" kind="character" name="林霄">
  <variant id="default" name="默认">
    <desc>银色短发，黑色风衣</desc>
    <media id="m2" src="media/imports/b.png" name="b" />
    <media id="m1" src="media/imports/a.png" name="a" />
  </variant>
  <variant id="battle" name="战损">
    <desc>修改了战损变体描述</desc>
  </variant>
</entity>"#;
        let snap2 = snapshot_with_entity(Some(&snap1), entity_media_only);
        assert!(
            !consumed_reference_changed(&snap2, &consumed),
            "unconsumed primary image or sibling variant change must not invalidate #desc"
        );

        let entity_desc_changed = r#"<entity id="hero" kind="character" name="林霄">
  <variant id="default" name="默认">
    <desc>金色长发，白色礼服</desc>
    <media id="m1" src="media/imports/a.png" name="a" />
  </variant>
  <variant id="battle" name="战损">
    <desc>战损披风</desc>
  </variant>
</entity>"#;
        let snap3 = snapshot_with_entity(Some(&snap2), entity_desc_changed);
        assert!(
            consumed_reference_changed(&snap3, &consumed),
            "consumed #desc change must invalidate"
        );
    }

    #[test]
    fn swapped_entity_media_invalidates_even_when_old_file_digest_remains() {
        use crate::compiler::{MediaFactEntry, MediaFactResult};
        use crate::{SemanticUpdate, update_snapshot};

        let entity_v1 = r#"<entity id="hero" kind="character" name="Hero">
  <variant id="default" name="Default">
    <desc>Hero</desc>
    <media id="m1" src="media/imports/a.png" name="a" />
  </variant>
</entity>"#;
        let snap1 = update_snapshot(
            Some(&snapshot_with_entity(None, entity_v1)),
            SemanticUpdate::new()
                .with_media_facts(MediaFactResult::new(
                    "media/imports/a.png",
                    "rev-a",
                    MediaFactEntry::new().with_source_digest("digest-a"),
                ))
                .with_media_facts(MediaFactResult::new(
                    "media/imports/b.png",
                    "rev-b",
                    MediaFactEntry::new().with_source_digest("digest-b"),
                )),
        );
        let consumed = ConsumedReferenceDigest {
            canonical_address: "hero/default/m1".to_owned(),
            root_symbol: "hero".to_owned(),
            field_kind: ConsumedFieldKind::ExplicitMedia,
            media_path: Some("media/imports/a.png".to_owned()),
            content_digest: "digest-a".to_owned(),
        };
        assert!(!consumed_reference_changed(&snap1, &consumed));

        let entity_swapped = r#"<entity id="hero" kind="character" name="Hero">
  <variant id="default" name="Default">
    <desc>Hero</desc>
    <media id="m1" src="media/imports/b.png" name="b" />
  </variant>
</entity>"#;
        let snap2 = snapshot_with_entity(Some(&snap1), entity_swapped);
        assert!(
            consumed_reference_changed(&snap2, &consumed),
            "swapping media target must invalidate even when old media digest is unchanged"
        );
    }
}

fn consumed_reference_changed(
    snapshot: &SemanticSnapshot,
    consumed: &ConsumedReferenceDigest,
) -> bool {
    match consumed.field_kind {
        ConsumedFieldKind::Description => {
            let Some(row) = snapshot.row(&consumed.canonical_address) else {
                return true;
            };
            let current = row.description().unwrap_or_default();
            content_digest_hex(current) != consumed.content_digest
        }
        ConsumedFieldKind::PrimaryImage
        | ConsumedFieldKind::ExplicitMedia
        | ConsumedFieldKind::ImplicitMediaSlot => {
            let Some(expected_path) = consumed.media_path.as_deref() else {
                return true;
            };
            if consumed.canonical_address != expected_path {
                let current_path = snapshot
                    .row(&consumed.canonical_address)
                    .and_then(|row| row.media_source())
                    .map(str::to_owned)
                    .or_else(|| {
                        Target::parse(&consumed.canonical_address)
                            .ok()
                            .and_then(|target| resolve(snapshot, &target).ok())
                            .and_then(|resolved| {
                                resolved.media().map(|media| media.path().to_owned())
                            })
                    });
                if current_path.as_deref() != Some(expected_path) {
                    return true;
                }
            }
            let current_digest = snapshot
                .facts()
                .get(expected_path)
                .and_then(|entry| entry.source_digest());
            match current_digest {
                Some(digest) => digest != consumed.content_digest,
                None => true,
            }
        }
        ConsumedFieldKind::NodeOutput => {
            let Ok(symbol) = SymbolId::parse(&consumed.root_symbol) else {
                return true;
            };
            if let Some(output) = snapshot.text_outputs.get(&NodeKey::global(symbol.clone())) {
                return content_digest_hex(output.body()) != consumed.content_digest;
            }
            let current_digest = snapshot
                .output_media(&symbol)
                .and_then(|(path, _)| snapshot.facts().get(path))
                .and_then(|entry| entry.source_digest());
            match current_digest {
                Some(digest) => digest != consumed.content_digest,
                None => true,
            }
        }
    }
}
