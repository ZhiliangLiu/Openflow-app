use crate::compiler::{RawUsage, ResolvedMedia, ResolvedTarget, resolve_internal_in_scope};
use crate::contracts::{
    ModelDefaults, ModelSelection, ModelTask, NodeKey, SemanticSnapshot, SymbolCategory,
    SymbolScope, Target, UsageOrigin, selector_text,
};
use crate::schema::{GenerationKind, MarkerTime};
use std::collections::BTreeSet;

pub fn compute_batch_recipe_fingerprint(
    snapshot: &SemanticSnapshot,
    node: &NodeKey,
    in_batch: &BTreeSet<NodeKey>,
) -> Option<String> {
    let row = snapshot.row_by_key(node)?;
    if row.category() != SymbolCategory::GenerationNode || !snapshot.files.get(row.file())?.valid {
        return None;
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"openflow.batch-recipe.v1");
    update_node_key(&mut hasher, node);
    update_text(&mut hasher, row.generation_kind()?.tag_name());
    let attributes = row.generation_params()?.attributes();
    hasher.update(b"section:params");
    update_count(&mut hasher, attributes.len());
    for (name, value) in attributes {
        update_text(&mut hasher, name);
        update_text(&mut hasher, value);
    }
    hasher.update(b"section:prompt");
    update_text(&mut hasher, row.generation_prompt()?);
    let usages: &[RawUsage] = snapshot
        .raw_usages
        .get(row.file())
        .map_or(&[], Vec::as_slice);
    hasher.update(b"section:references");
    update_count(&mut hasher, usages.len());
    for usage in usages {
        update_reference(&mut hasher, snapshot, node.scope(), usage, in_batch);
    }
    Some(hasher.finalize().to_hex().to_string())
}

pub fn batch_recipe_media_paths(
    snapshot: &SemanticSnapshot,
    node: &NodeKey,
    in_batch: &BTreeSet<NodeKey>,
) -> BTreeSet<String> {
    let mut paths = BTreeSet::new();
    let Some(row) = snapshot.row_by_key(node) else {
        return paths;
    };
    for usage in snapshot.raw_usages.get(row.file()).into_iter().flatten() {
        if in_batch_upstream(snapshot, node.scope(), &usage.target, in_batch).is_some() {
            continue;
        }
        if let Ok(resolved) = resolve_internal_in_scope(snapshot, node.scope(), &usage.target) {
            paths.extend(
                [resolved.media(), resolved.audio_media()]
                    .into_iter()
                    .flatten()
                    .map(|media| media.path().to_owned()),
            );
        }
    }
    paths
}

pub fn inherited_generation_model<'a>(
    snapshot: &SemanticSnapshot,
    node: &NodeKey,
    defaults: &'a ModelDefaults,
) -> Option<&'a ModelSelection> {
    let row = snapshot.row_by_key(node)?;
    let parameters = row.generation_params()?;
    if parameters.provider().is_some() || parameters.model().is_some() {
        return None;
    }
    let task = match row.generation_kind()? {
        GenerationKind::Text => ModelTask::Text,
        GenerationKind::Image => ModelTask::Image,
        GenerationKind::Video => ModelTask::Video,
        GenerationKind::Audio => ModelTask::Audio,
    };
    defaults.get(task)
}

fn update_reference(
    hasher: &mut blake3::Hasher,
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
    usage: &RawUsage,
    in_batch: &BTreeSet<NodeKey>,
) {
    update_optional_text(hasher, usage.role.as_deref());
    if let Some(upstream) = in_batch_upstream(snapshot, scope, &usage.target, in_batch) {
        hasher.update(b"reference:in-batch");
        update_node_key(hasher, &upstream);
        update_text(hasher, &usage.target.address_text());
        update_optional_text(
            hasher,
            usage.target.selector().map(selector_text).as_deref(),
        );
        return;
    }
    hasher.update(b"reference:out-of-batch");
    update_text(hasher, usage.target.as_str());
    match resolve_internal_in_scope(snapshot, scope, &usage.target) {
        Ok(resolved) => {
            hasher.update(b"resolved");
            update_resolved_target(hasher, snapshot, scope, &resolved);
        }
        Err(_) => {
            hasher.update(b"unresolved");
        }
    }
}

fn in_batch_upstream(
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
    target: &Target,
    in_batch: &BTreeSet<NodeKey>,
) -> Option<NodeKey> {
    let root = target.root()?;
    let local = NodeKey::new(scope.clone(), root.clone());
    let upstream = if snapshot.row_by_key(&local).is_some() {
        local
    } else {
        NodeKey::global(root.clone())
    };
    in_batch.contains(&upstream).then_some(upstream)
}

fn update_resolved_target(
    hasher: &mut blake3::Hasher,
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
    resolved: &ResolvedTarget,
) {
    update_text(hasher, &resolved.scope().to_string());
    update_text(hasher, resolved.address());
    update_text(hasher, resolved.category().as_str());
    update_optional_text(hasher, resolved.entity_kind().map(|kind| kind.as_str()));
    update_optional_text(
        hasher,
        resolved.generation_kind().map(|kind| kind.tag_name()),
    );
    update_text(hasher, resolved.display_name());
    update_optional_text(hasher, resolved.summary());
    update_optional_text(hasher, resolved.description());
    update_optional_text(hasher, resolved.anchor_en());
    update_optional_text(hasher, resolved.output_text());
    update_media(hasher, snapshot, resolved.media());
    update_media(hasher, snapshot, resolved.audio_media());
    update_marker_time(hasher, resolved.marker_time());
    match resolved.category() {
        SymbolCategory::Document | SymbolCategory::Section => {
            update_document_body(hasher, snapshot, scope, resolved);
        }
        SymbolCategory::Project
        | SymbolCategory::Entity
        | SymbolCategory::Variant
        | SymbolCategory::Media
        | SymbolCategory::GenerationNode
        | SymbolCategory::TimeMarker => {}
    }
}

fn update_media(
    hasher: &mut blake3::Hasher,
    snapshot: &SemanticSnapshot,
    media: Option<&ResolvedMedia>,
) {
    update_optional_text(hasher, media.map(ResolvedMedia::path));
    update_optional_text(
        hasher,
        media
            .and_then(|media| snapshot.facts().get(media.path()))
            .and_then(|facts| facts.source_digest()),
    );
}

fn update_marker_time(hasher: &mut blake3::Hasher, time: Option<&MarkerTime>) {
    match time {
        None => {
            hasher.update(&[0]);
        }
        Some(MarkerTime::Point(point)) => {
            hasher.update(&[1]);
            hasher.update(&point.get().to_le_bytes());
        }
        Some(MarkerTime::Interval { start, end }) => {
            hasher.update(&[2]);
            hasher.update(&start.get().to_le_bytes());
            hasher.update(&end.get().to_le_bytes());
        }
    }
}

fn update_document_body(
    hasher: &mut blake3::Hasher,
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
    document: &ResolvedTarget,
) {
    let Some(row) = snapshot.row_in_scope(document.scope(), document.address()) else {
        return;
    };
    let text = snapshot.text(row.file()).unwrap_or_default();
    let body = row.section_body().cloned().unwrap_or(0..text.len());
    update_optional_text(hasher, text.get(body.clone()));
    let usages = snapshot
        .raw_usages
        .get(row.file())
        .into_iter()
        .flatten()
        .filter(|usage| {
            usage.origin == UsageOrigin::DocumentBody
                && usage.range.start >= body.start
                && usage.range.end <= body.end
        });
    for usage in usages {
        update_text(hasher, usage.target.as_str());
        if let Ok(nested) = resolve_internal_in_scope(snapshot, scope, &usage.target) {
            update_text(hasher, nested.display_name());
            update_optional_text(hasher, nested.description());
        }
    }
}

fn update_node_key(hasher: &mut blake3::Hasher, node: &NodeKey) {
    update_text(hasher, &node.scope().to_string());
    update_text(hasher, node.id().as_str());
}

fn update_optional_text(hasher: &mut blake3::Hasher, value: Option<&str>) {
    match value {
        Some(value) => {
            hasher.update(&[1]);
            update_text(hasher, value);
        }
        None => {
            hasher.update(&[0]);
        }
    }
}

fn update_text(hasher: &mut blake3::Hasher, value: &str) {
    update_count(hasher, value.len());
    hasher.update(value.as_bytes());
}

fn update_count(hasher: &mut blake3::Hasher, count: usize) {
    hasher.update(&(count as u64).to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::{
        batch_recipe_media_paths, compute_batch_recipe_fingerprint, inherited_generation_model,
    };
    use crate::compiler::{MediaFactEntry, MediaFactResult, parse_source, update_snapshot};
    use crate::contracts::{
        MarkdownField, MarkdownFrontMatter, MarkdownSourceView, ModelDefaults, ModelTask, NodeKey,
        SemanticSnapshot, SemanticUpdate, SourceFile, SymbolId, SymbolScope,
    };
    use std::collections::BTreeSet;
    use std::sync::Arc;

    const HERO: &str = r#"<entity id="hero" kind="character" name="Hero"><variant id="default" name="Base"><desc>brave</desc><media id="front" src="media/imports/hero.png" /></variant></entity>"#;
    const UPSTREAM: &str = r#"<image-gen id="upstream" name="Upstream"><params provider="studio" model="image-preview" /><prompt>paint</prompt></image-gen>"#;
    const DOWNSTREAM: &str = r#"<video-gen id="downstream" name="Downstream"><params provider="studio" model="video-preview" duration="5" /><inputs><ref role="first-frame" target="upstream" /></inputs><prompt>move @{upstream#image} with @{hero}</prompt></video-gen>"#;
    const DOWNSTREAM_PATH: &str = "canvases/main/nodes/downstream.xml";

    fn main_scope() -> SymbolScope {
        SymbolScope::Canvas(SymbolId::parse("main").expect("canvas id"))
    }

    fn key(node: &str) -> NodeKey {
        NodeKey::new(main_scope(), SymbolId::parse(node).expect("node id"))
    }

    fn batch(nodes: &[&str]) -> BTreeSet<NodeKey> {
        nodes.iter().map(|node| key(node)).collect()
    }

    fn source(path: &str, text: &str) -> SourceFile {
        let revision = blake3::hash(text.as_bytes()).to_hex().to_string();
        SourceFile::new(path.to_owned(), revision, Arc::from(text.as_bytes()))
    }

    fn write(snapshot: &SemanticSnapshot, path: &str, text: &str) -> SemanticSnapshot {
        update_snapshot(
            Some(snapshot),
            SemanticUpdate::new().with_file(parse_source(source(path, text), None)),
        )
    }

    fn write_result(snapshot: &SemanticSnapshot, node: &str, take: &str) -> SemanticSnapshot {
        let path = format!("media/outputs/{node}-{take}.png");
        let record = format!(r#"{{"version":2,"node":"{node}","src":"{path}"}}"#);
        let snapshot = write(
            snapshot,
            &format!("canvases/main/results/{node}.json"),
            &record,
        );
        write_digest(&snapshot, &path, take)
    }

    fn write_digest(snapshot: &SemanticSnapshot, path: &str, digest: &str) -> SemanticSnapshot {
        update_snapshot(
            Some(snapshot),
            SemanticUpdate::new().with_media_facts(MediaFactResult::new(
                path,
                digest,
                MediaFactEntry::new().with_source_digest(digest),
            )),
        )
    }

    fn project() -> SemanticSnapshot {
        let snapshot = write(&SemanticSnapshot::empty(), "entities/hero.xml", HERO);
        let snapshot = write(&snapshot, "canvases/main/nodes/upstream.xml", UPSTREAM);
        write(&snapshot, DOWNSTREAM_PATH, DOWNSTREAM)
    }

    fn fingerprint(snapshot: &SemanticSnapshot, in_batch: &[&str]) -> String {
        compute_batch_recipe_fingerprint(snapshot, &key("downstream"), &batch(in_batch))
            .expect("downstream fingerprint")
    }

    #[test]
    fn recipe_edits_change_the_fingerprint() {
        let nodes = ["upstream", "downstream"];
        let snapshot = project();
        let planned = fingerprint(&snapshot, &nodes);
        for (from, to) in [
            ("move ", "spin "),
            ("duration=\"5\"", "duration=\"8\""),
            ("video-preview", "video-final"),
            ("provider=\"studio\"", "provider=\"other\""),
            ("first-frame", "last-frame"),
            ("target=\"upstream\"", "target=\"hero\""),
            ("upstream#image", "upstream#output"),
        ] {
            let edited = DOWNSTREAM.replace(from, to);
            assert_ne!(edited, DOWNSTREAM, "{from}");
            let edited = write(&snapshot, DOWNSTREAM_PATH, &edited);
            assert_ne!(fingerprint(&edited, &nodes), planned, "{from} -> {to}");
        }
        let rewritten = write(&snapshot, DOWNSTREAM_PATH, &format!("{DOWNSTREAM}\n"));
        assert_eq!(fingerprint(&rewritten, &nodes), planned);
    }

    #[test]
    fn in_batch_upstream_output_never_changes_the_fingerprint() {
        let nodes = ["upstream", "downstream"];
        let pending = project();
        assert!(pending.output_media_in(&key("upstream")).is_none());
        let planned = fingerprint(&pending, &nodes);
        let first = write_result(&pending, "upstream", "first");
        assert!(first.output_media_in(&key("upstream")).is_some());
        assert_eq!(fingerprint(&first, &nodes), planned);
        let second = write_result(&first, "upstream", "second");
        assert_eq!(fingerprint(&second, &nodes), planned);
    }

    #[test]
    fn out_of_batch_references_change_the_fingerprint() {
        let nodes = ["downstream"];
        let snapshot = write_result(&project(), "upstream", "first");
        let planned = fingerprint(&snapshot, &nodes);
        let regenerated = write_result(&snapshot, "upstream", "second");
        assert_ne!(fingerprint(&regenerated, &nodes), planned);
        let entity = write(
            &snapshot,
            "entities/hero.xml",
            &HERO.replace("brave", "cowardly"),
        );
        assert_ne!(fingerprint(&entity, &nodes), planned);
        let asset = write_digest(&snapshot, "media/imports/hero.png", "replaced");
        assert_ne!(fingerprint(&asset, &nodes), planned);
    }

    #[test]
    fn out_of_batch_document_text_changes_the_fingerprint() {
        let document = |snapshot: &SemanticSnapshot, text: &str| {
            let front_matter = MarkdownFrontMatter::new()
                .with_id(MarkdownField::new("guide", 0..0))
                .with_kind(MarkdownField::new("lore", 0..0))
                .with_name(MarkdownField::new("Guide", 0..0));
            let view = MarkdownSourceView::new("view")
                .with_front_matter(front_matter)
                .with_scannable_ranges(vec![0..text.len()]);
            update_snapshot(
                Some(snapshot),
                SemanticUpdate::new()
                    .with_file(parse_source(source("docs/guide.md", text), Some(view))),
            )
        };
        let nodes = ["downstream"];
        let snapshot = write(
            &document(&project(), "ancient lore of @{hero}"),
            DOWNSTREAM_PATH,
            &DOWNSTREAM.replace("with @{hero}", "with @{guide}"),
        );
        let planned = fingerprint(&snapshot, &nodes);
        let edited = document(&snapshot, "modern lore of @{hero}");
        assert_ne!(fingerprint(&edited, &nodes), planned);
        let nested = write(
            &snapshot,
            "entities/hero.xml",
            &HERO.replace("brave", "cowardly"),
        );
        assert_ne!(fingerprint(&nested, &nodes), planned);
    }

    #[test]
    fn media_paths_cover_only_out_of_batch_references() {
        let snapshot = write_result(&project(), "upstream", "first");
        let hero = "media/imports/hero.png".to_owned();
        let output = "media/outputs/upstream-first.png".to_owned();
        assert_eq!(
            batch_recipe_media_paths(
                &snapshot,
                &key("downstream"),
                &batch(&["upstream", "downstream"]),
            ),
            BTreeSet::from([hero.clone()])
        );
        assert_eq!(
            batch_recipe_media_paths(&snapshot, &key("downstream"), &batch(&["downstream"])),
            BTreeSet::from([hero, output])
        );
    }

    #[test]
    fn only_nodes_without_an_explicit_model_inherit_the_project_default() {
        let mut defaults = ModelDefaults::new();
        defaults
            .insert(ModelTask::Video, "studio", "video-default")
            .expect("video default");
        let snapshot = project();
        assert!(inherited_generation_model(&snapshot, &key("downstream"), &defaults).is_none());
        let inheriting = write(
            &snapshot,
            DOWNSTREAM_PATH,
            &DOWNSTREAM.replace(r#"provider="studio" model="video-preview" "#, ""),
        );
        assert_eq!(
            inherited_generation_model(&inheriting, &key("downstream"), &defaults),
            defaults.get(ModelTask::Video)
        );
    }

    #[test]
    fn missing_or_invalid_nodes_have_no_fingerprint() {
        let snapshot = project();
        let nodes = batch(&["downstream"]);
        assert!(compute_batch_recipe_fingerprint(&snapshot, &key("absent"), &nodes).is_none());
        let invalid = write(&snapshot, DOWNSTREAM_PATH, "<video-gen");
        assert!(compute_batch_recipe_fingerprint(&invalid, &key("downstream"), &nodes).is_none());
    }
}
