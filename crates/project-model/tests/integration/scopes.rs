use project_model::{
    CompletionQuery, DiagnosticCode, FileDelta, MarkdownField, MarkdownFrontMatter,
    MarkdownSourceView, NodeKey, RenameSubject, SemanticSnapshot, SemanticUpdate, Severity,
    SourceCategory, SourceFile, SymbolCategory, SymbolId, SymbolScope, Target, classify_path,
    complete, complete_in_scope, generate_scoped_id, parse_source, plan_reference_repair_in,
    plan_rename_in, resolve, resolve_in_scope, update_snapshot,
};
use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Arc;

fn id(value: &str) -> SymbolId {
    SymbolId::parse(value).expect("the symbol id is valid")
}

fn target(value: &str) -> Target {
    Target::parse(value).expect("the target is valid")
}

fn scope_canvas(value: &str) -> SymbolScope {
    SymbolScope::Canvas(id(value))
}

fn scope_scratch(value: &str) -> SymbolScope {
    SymbolScope::Scratch(value.to_owned())
}

fn source(path: &str, text: &str) -> SourceFile {
    SourceFile::new(
        path.to_owned(),
        "rev-1".to_owned(),
        Arc::from(text.as_bytes()),
    )
}

fn file_delta(path: &str, text: &str) -> FileDelta {
    parse_source(source(path, text), None)
}

fn range_after(text: &str, prefix: &str, value: &str) -> Range<usize> {
    let start = text
        .find(&format!("{prefix}{value}"))
        .expect("the fixture contains the value")
        + prefix.len();
    start..start + value.len()
}

fn doc_delta(path: &str, doc_id: &str, body: &str) -> FileDelta {
    let text = format!("---\nid: {doc_id}\nkind: notes\nname: {doc_id}\n---\n\n{body}\n");
    let front_matter = MarkdownFrontMatter::new()
        .with_id(MarkdownField::new(
            doc_id,
            range_after(&text, "id: ", doc_id),
        ))
        .with_kind(MarkdownField::new(
            "notes",
            range_after(&text, "kind: ", "notes"),
        ))
        .with_name(MarkdownField::new(
            doc_id,
            range_after(&text, "name: ", doc_id),
        ));
    let body_start = text.find(body).expect("the fixture contains the body");
    let body_end = body_start + body.len();
    let view = MarkdownSourceView::new("rev-1")
        .with_front_matter(front_matter)
        .with_scannable_ranges(vec![body_start..body_end]);
    parse_source(source(path, &text), Some(view))
}

fn node_xml(node_id: &str, prompt: &str) -> String {
    format!(
        "<image-gen id=\"{node_id}\" name=\"{node_id}\">\n  <params provider=\"studio\" model=\"image-preview\" />\n  <prompt>{prompt}</prompt>\n</image-gen>\n"
    )
}

fn entity_xml(entity_id: &str) -> String {
    format!(
        "<entity id=\"{entity_id}\" kind=\"character\" name=\"{entity_id}\">\n  <variant id=\"default\" name=\"Base\"><desc>Base</desc></variant>\n</entity>\n"
    )
}

fn codes(snapshot: &SemanticSnapshot, path: &str) -> Vec<&'static str> {
    snapshot
        .diagnostics(path)
        .iter()
        .map(|diagnostic| diagnostic.code().as_str())
        .collect()
}

fn diagnostics_summary(snapshot: &SemanticSnapshot, paths: &[&str]) -> Vec<String> {
    let mut lines = Vec::new();
    for path in paths {
        for diagnostic in snapshot.diagnostics(path) {
            let related = diagnostic
                .related()
                .iter()
                .map(|location| {
                    format!(
                        "{}:{:?}:{}",
                        location.path().unwrap_or(""),
                        location.range(),
                        location.revision()
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            lines.push(format!(
                "{path} {} {} {:?} rev={} field={:?} expected={:?} related=[{related}]",
                diagnostic.code().as_str(),
                diagnostic.severity().as_str(),
                diagnostic.range(),
                diagnostic.revision(),
                diagnostic.field(),
                diagnostic.expected()
            ));
        }
    }
    lines
}

fn usage_summary(
    snapshot: &SemanticSnapshot,
    scopes: &[SymbolScope],
    paths: &[&str],
) -> Vec<String> {
    let mut query_targets = BTreeSet::new();
    for path in paths {
        for target in snapshot.file_reference_targets(path) {
            query_targets.insert(target.address_text());
        }
    }
    let mut lines = Vec::new();
    for scope in scopes {
        for address in &query_targets {
            let Ok(target) = Target::parse(address) else {
                continue;
            };
            for usage in snapshot.references_in(scope, &target) {
                lines.push(format!(
                    "{} {} {:?} {} scope={} target={} origin={:?} role={:?}",
                    usage.path(),
                    usage.resolved_address(),
                    usage.range(),
                    usage.revision(),
                    usage.scope(),
                    usage.target().as_str(),
                    usage.origin(),
                    usage.role()
                ));
            }
        }
    }
    lines.sort();
    lines.dedup();
    lines
}

fn assert_matches_scratch(
    incremental: &SemanticSnapshot,
    scratch: &SemanticSnapshot,
    paths: &[&str],
    scopes: &[SymbolScope],
) {
    assert_eq!(
        diagnostics_summary(incremental, paths),
        diagnostics_summary(scratch, paths)
    );
    assert_eq!(
        usage_summary(incremental, scopes, paths),
        usage_summary(scratch, scopes, paths)
    );
}

#[test]
fn path_classification_covers_all_scopes_and_legacy_paths() {
    let canvas = scope_canvas("main");
    let scratch = scope_scratch("session_1");
    assert_eq!(
        classify_path("openflow.toml"),
        (SymbolScope::Global, SourceCategory::Manifest)
    );
    assert_eq!(
        classify_path("entities/hero.xml"),
        (SymbolScope::Global, SourceCategory::Entity)
    );
    assert_eq!(
        classify_path("docs/notes.md"),
        (SymbolScope::Global, SourceCategory::Document)
    );
    assert_eq!(
        classify_path("nodes/shot01.xml"),
        (SymbolScope::Global, SourceCategory::GenerationNode)
    );
    assert_eq!(
        classify_path("results/shot01.json"),
        (SymbolScope::Global, SourceCategory::MediaOutput)
    );
    assert_eq!(
        classify_path("results/shot01.md"),
        (SymbolScope::Global, SourceCategory::TextOutput)
    );
    assert_eq!(
        classify_path("canvases/main/nodes/group/shot01.xml"),
        (canvas.clone(), SourceCategory::GenerationNode)
    );
    assert_eq!(
        classify_path("canvases/main/results/shot01.json"),
        (canvas.clone(), SourceCategory::MediaOutput)
    );
    assert_eq!(
        classify_path("canvases/main/results/shot01.md"),
        (canvas.clone(), SourceCategory::TextOutput)
    );
    assert_eq!(
        classify_path(".openflow/scratch/session_1/nodes/group/shot01.xml"),
        (scratch.clone(), SourceCategory::GenerationNode)
    );
    assert_eq!(
        classify_path(".openflow/scratch/session_1/results/shot01.json"),
        (scratch.clone(), SourceCategory::MediaOutput)
    );
    assert_eq!(
        classify_path(".openflow/scratch/session_1/results/shot01.md"),
        (scratch.clone(), SourceCategory::TextOutput)
    );
    assert_eq!(
        classify_path("canvases/main/canvas.json"),
        (SymbolScope::Global, SourceCategory::Opaque)
    );
    assert_eq!(
        classify_path("canvases/Not-An-Id/nodes/shot01.xml"),
        (SymbolScope::Global, SourceCategory::Opaque)
    );
    assert_eq!(
        classify_path(".openflow/scratch/../nodes/shot01.xml"),
        (SymbolScope::Global, SourceCategory::Opaque)
    );
    assert_eq!(SymbolScope::parse("global").expect("global"), SymbolScope::Global);
    assert_eq!(
        SymbolScope::parse(&canvas.to_string()).expect("canvas scope"),
        canvas
    );
    assert_eq!(
        SymbolScope::parse(&scratch.to_string()).expect("scratch scope"),
        scratch
    );
    assert_eq!(canvas.to_string(), "canvas:main");
    assert_eq!(scratch.to_string(), "scratch:session_1");
    assert!(SymbolScope::parse("scratch:../bad").is_err());
}

#[test]
fn canvases_keep_independent_nodes_outputs_and_references() {
    let canvas_a = scope_canvas("canvas-a");
    let canvas_b = scope_canvas("canvas-b");
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta(
                "canvases/canvas-a/nodes/shot01.xml",
                &node_xml("shot01", "canvas a shot"),
            ))
            .with_file(file_delta(
                "canvases/canvas-a/nodes/probe_a.xml",
                &node_xml("probe_a", "@{shot01}"),
            ))
            .with_file(file_delta(
                "canvases/canvas-a/results/shot01.json",
                r#"{"version":2,"node":"shot01","src":"media/outputs/a.png"}"#,
            ))
            .with_file(file_delta(
                "canvases/canvas-b/nodes/shot01.xml",
                &node_xml("shot01", "canvas b shot"),
            ))
            .with_file(file_delta(
                "canvases/canvas-b/nodes/probe_b.xml",
                &node_xml("probe_b", "@{shot01}"),
            ))
            .with_file(file_delta(
                "canvases/canvas-b/results/shot01.json",
                r#"{"version":2,"node":"shot01","src":"media/outputs/b.png"}"#,
            )),
    );
    assert!(snapshot.diagnostics("canvases/canvas-a/nodes/probe_a.xml").is_empty());
    assert!(snapshot.diagnostics("canvases/canvas-b/nodes/probe_b.xml").is_empty());
    assert_eq!(
        snapshot
            .row_in_scope(&canvas_a, "shot01")
            .expect("canvas a node")
            .file(),
        "canvases/canvas-a/nodes/shot01.xml"
    );
    assert_eq!(
        snapshot
            .row_in_scope(&canvas_b, "shot01")
            .expect("canvas b node")
            .scope(),
        &canvas_b
    );
    assert!(snapshot.row("shot01").is_none());
    assert_eq!(snapshot.rows_in_scope(&canvas_a).count(), 2);
    assert_eq!(snapshot.rows_in_scope(&canvas_b).count(), 2);
    assert_eq!(snapshot.global_rows().count(), 0);
    let resolved_a = resolve_in_scope(&snapshot, &canvas_a, &target("shot01#output"))
        .expect("canvas a output resolves");
    assert_eq!(resolved_a.scope(), &canvas_a);
    assert_eq!(resolved_a.category(), SymbolCategory::GenerationNode);
    assert_eq!(
        resolved_a.media().map(|media| media.path()),
        Some("media/outputs/a.png")
    );
    let resolved_b = resolve_in_scope(&snapshot, &canvas_b, &target("shot01#output"))
        .expect("canvas b output resolves");
    assert_eq!(
        resolved_b.media().map(|media| media.path()),
        Some("media/outputs/b.png")
    );
    assert_eq!(
        snapshot.output_media_in(&NodeKey::new(canvas_a.clone(), id("shot01"))),
        Some(("media/outputs/a.png", project_model::MediaType::Image))
    );
    assert_eq!(
        snapshot.output_media_in(&NodeKey::new(canvas_b.clone(), id("shot01"))),
        Some(("media/outputs/b.png", project_model::MediaType::Image))
    );
    assert_eq!(
        snapshot.freshness_in(&NodeKey::new(canvas_a.clone(), id("shot01"))),
        Some(project_model::Freshness::UnverifiedOutput)
    );
    assert_eq!(snapshot.freshness(&id("shot01")), None);
    let references_a = snapshot.references_in(&canvas_a, &target("shot01"));
    assert_eq!(references_a.len(), 1);
    assert_eq!(references_a[0].path(), "canvases/canvas-a/nodes/probe_a.xml");
    let references_b = snapshot.references_in(&canvas_b, &target("shot01"));
    assert_eq!(references_b.len(), 1);
    assert_eq!(references_b[0].path(), "canvases/canvas-b/nodes/probe_b.xml");
}

#[test]
fn scope_violations_replace_root_missing_and_include_other_scope_definitions() {
    let canvas_a = scope_canvas("canvas-a");
    let canvas_b = scope_canvas("canvas-b");
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta(
                "canvases/canvas-a/nodes/shot01.xml",
                &node_xml("shot01", "a"),
            ))
            .with_file(file_delta(
                "canvases/canvas-a/nodes/probe_a.xml",
                &node_xml("probe_a", "@{onlyb}"),
            ))
            .with_file(file_delta(
                "canvases/canvas-b/nodes/onlyb.xml",
                &node_xml("onlyb", "b"),
            ))
            .with_file(doc_delta("docs/notes.md", "notes", "@{shot01}")),
    );
    let doc_diagnostics = snapshot.diagnostics("docs/notes.md");
    let doc_violation = doc_diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code().as_str() == "project_model.ref.scope_violation")
        .expect("the global doc reports a scope violation");
    assert_eq!(doc_violation.severity(), Severity::Error);
    assert_eq!(
        doc_violation
            .related()
            .iter()
            .find_map(|location| location.path()),
        Some("canvases/canvas-a/nodes/shot01.xml")
    );
    assert!(!codes(&snapshot, "docs/notes.md").contains(&"project_model.ref.root_missing"));
    let canvas_diagnostics = snapshot.diagnostics("canvases/canvas-a/nodes/probe_a.xml");
    let canvas_violation = canvas_diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code().as_str() == "project_model.ref.scope_violation")
        .expect("the canvas reports a scope violation");
    assert_eq!(canvas_violation.severity(), Severity::Error);
    assert_eq!(
        canvas_violation
            .related()
            .iter()
            .find_map(|location| location.path()),
        Some("canvases/canvas-b/nodes/onlyb.xml")
    );
    assert!(!codes(&snapshot, "canvases/canvas-a/nodes/probe_a.xml")
        .contains(&"project_model.ref.root_missing"));
    let error = resolve_in_scope(&snapshot, &canvas_a, &target("onlyb"))
        .expect_err("another canvas is invisible");
    assert_eq!(error.code().as_str(), "project_model.ref.scope_violation");
    let own = resolve_in_scope(&snapshot, &canvas_b, &target("onlyb"))
        .expect("the owning canvas resolves its node");
    assert_eq!(own.scope(), &canvas_b);
    let global_error = resolve(&snapshot, &target("shot01"))
        .expect_err("global scope cannot see canvas nodes");
    assert_eq!(
        global_error.code().as_str(),
        "project_model.ref.scope_violation"
    );
}

#[test]
fn local_node_shadows_global_with_warning_only_inside_its_scope() {
    let canvas_a = scope_canvas("canvas-a");
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta(
                "entities/linxiao.xml",
                &entity_xml("linxiao"),
            ))
            .with_file(file_delta(
                "canvases/canvas-a/nodes/linxiao.xml",
                &node_xml("linxiao", "local node"),
            ))
            .with_file(file_delta(
                "canvases/canvas-a/nodes/observer.xml",
                &node_xml("observer", "@{linxiao}"),
            ))
            .with_file(doc_delta("docs/notes.md", "notes", "@{linxiao}")),
    );
    let local = resolve_in_scope(&snapshot, &canvas_a, &target("linxiao"))
        .expect("the local node resolves");
    assert_eq!(local.category(), SymbolCategory::GenerationNode);
    assert_eq!(
        local.definition().path(),
        "canvases/canvas-a/nodes/linxiao.xml"
    );
    let global = resolve(&snapshot, &target("linxiao")).expect("the global entity resolves");
    assert_eq!(global.category(), SymbolCategory::Entity);
    let observer = snapshot.diagnostics("canvases/canvas-a/nodes/observer.xml");
    let warning = observer
        .iter()
        .find(|diagnostic| diagnostic.code().as_str() == "project_model.ref.shadowed")
        .expect("the shadowing reference warns");
    assert_eq!(warning.severity(), Severity::Warning);
    assert_eq!(
        warning
            .related()
            .iter()
            .find_map(|location| location.path()),
        Some("entities/linxiao.xml")
    );
    let doc_diagnostics = snapshot.diagnostics("docs/notes.md");
    assert!(doc_diagnostics.is_empty());
    assert!(!codes(&snapshot, "docs/notes.md")
        .contains(&"project_model.ref.shadowed"));
}

#[test]
fn scoped_completion_lists_global_and_same_scope_rows_only() {
    let canvas_a = scope_canvas("canvas-a");
    let canvas_b = scope_canvas("canvas-b");
    let scratch = scope_scratch("session_1");
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/hero.xml", &entity_xml("hero")))
            .with_file(file_delta(
                "nodes/legacy.xml",
                &node_xml("legacy", "legacy"),
            ))
            .with_file(file_delta(
                "canvases/canvas-a/nodes/shot01.xml",
                &node_xml("shot01", "a"),
            ))
            .with_file(file_delta(
                "canvases/canvas-b/nodes/onlyb.xml",
                &node_xml("onlyb", "b"),
            ))
            .with_file(file_delta(
                ".openflow/scratch/session_1/nodes/scratch01.xml",
                &node_xml("scratch01", "scratch"),
            )),
    );
    let addresses = |items: Vec<project_model::CompletionItem>| {
        items
            .into_iter()
            .map(|item| item.canonical_address().to_owned())
            .collect::<Vec<_>>()
    };
    let scoped = addresses(complete_in_scope(
        &snapshot,
        &canvas_a,
        CompletionQuery::new("@{", 2, 50),
    ));
    assert!(scoped.contains(&"hero".to_owned()));
    assert!(scoped.contains(&"legacy".to_owned()));
    assert!(scoped.contains(&"shot01".to_owned()));
    assert!(!scoped.contains(&"onlyb".to_owned()));
    assert!(!scoped.contains(&"scratch01".to_owned()));
    let global = addresses(complete(&snapshot, CompletionQuery::new("@{", 2, 50)));
    assert!(global.contains(&"hero".to_owned()));
    assert!(global.contains(&"legacy".to_owned()));
    assert!(!global.contains(&"shot01".to_owned()));
    assert!(!global.contains(&"onlyb".to_owned()));
    assert!(!global.contains(&"scratch01".to_owned()));
    let filtered = addresses(complete(
        &snapshot,
        CompletionQuery::new("@{shot01", "@{shot01".len(), 50).with_scope(&canvas_a),
    ));
    assert!(filtered.contains(&"shot01".to_owned()));
    assert!(!filtered.contains(&"onlyb".to_owned()));
    let canvas_b_results = addresses(complete_in_scope(
        &snapshot,
        &canvas_b,
        CompletionQuery::new("@{", 2, 50),
    ));
    assert!(canvas_b_results.contains(&"onlyb".to_owned()));
    assert!(!canvas_b_results.contains(&"shot01".to_owned()));
    let scratch_results = addresses(complete_in_scope(
        &snapshot,
        &scratch,
        CompletionQuery::new("@{", 2, 50),
    ));
    assert!(scratch_results.contains(&"scratch01".to_owned()));
    assert!(!scratch_results.contains(&"shot01".to_owned()));
}

#[test]
fn scoped_id_allocation_avoids_global_and_same_scope_ids() {
    let canvas_a = scope_canvas("canvas-a");
    let canvas_b = scope_canvas("canvas-b");
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/hero.xml", &entity_xml("hero")))
            .with_file(file_delta(
                "canvases/canvas-a/nodes/shared.xml",
                &node_xml("shared", "a"),
            ))
            .with_file(file_delta(
                "canvases/canvas-b/nodes/onlyb.xml",
                &node_xml("onlyb", "b"),
            )),
    );
    let global_shared = generate_scoped_id("Shared", "image", &SymbolScope::Global, &snapshot);
    assert_eq!(global_shared.as_str(), "shared-2");
    let global_onlyb = generate_scoped_id("Onlyb", "image", &SymbolScope::Global, &snapshot);
    assert_eq!(global_onlyb.as_str(), "onlyb-2");
    let local_a_hero = generate_scoped_id("Hero", "image", &canvas_a, &snapshot);
    assert_eq!(local_a_hero.as_str(), "hero-2");
    let local_a_shared = generate_scoped_id("Shared", "image", &canvas_a, &snapshot);
    assert_eq!(local_a_shared.as_str(), "shared-2");
    let local_b_shared = generate_scoped_id("Shared", "image", &canvas_b, &snapshot);
    assert_eq!(local_b_shared.as_str(), "shared");
}

#[test]
fn scoped_rename_rewrites_only_references_in_its_scope() {
    let canvas_a = scope_canvas("canvas-a");
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta(
                "canvases/canvas-a/nodes/shot01.xml",
                &node_xml("shot01", "a"),
            ))
            .with_file(file_delta(
                "canvases/canvas-a/nodes/probe_a.xml",
                &node_xml("probe_a", "@{shot01}"),
            ))
            .with_file(file_delta(
                "canvases/canvas-b/nodes/shot01.xml",
                &node_xml("shot01", "b"),
            ))
            .with_file(file_delta(
                "canvases/canvas-b/nodes/probe_b.xml",
                &node_xml("probe_b", "@{shot01}"),
            )),
    );
    let plan = plan_rename_in(
        &snapshot,
        &canvas_a,
        &RenameSubject::Reference(target("shot01")),
        &id("shot02"),
    )
    .expect("the scoped rename is valid");
    let mut paths = plan
        .files()
        .iter()
        .map(|file| file.path().to_owned())
        .collect::<Vec<_>>();
    paths.sort();
    assert_eq!(
        paths,
        vec![
            "canvases/canvas-a/nodes/probe_a.xml".to_owned(),
            "canvases/canvas-a/nodes/shot01.xml".to_owned(),
        ]
    );
    for file in plan.files() {
        assert!(file
            .edits()
            .iter()
            .all(|edit| edit.replacement() == "shot02"));
    }
    let scoped_subject = RenameSubject::ScopedReference {
        scope: canvas_a.clone(),
        target: target("shot01"),
    };
    let scoped_plan = project_model::plan_rename(&snapshot, &scoped_subject, &id("shot02"))
        .expect("the scoped subject rename is valid");
    assert_eq!(scoped_plan.files().len(), 2);
    let renamed = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta(
                "canvases/canvas-a/nodes/shot02.xml",
                &node_xml("shot02", "a"),
            ))
            .with_file(file_delta(
                "canvases/canvas-a/nodes/probe_a.xml",
                &node_xml("probe_a", "@{shot01}"),
            ))
            .with_file(file_delta(
                "canvases/canvas-b/nodes/shot01.xml",
                &node_xml("shot01", "b"),
            ))
            .with_file(file_delta(
                "canvases/canvas-b/nodes/probe_b.xml",
                &node_xml("probe_b", "@{shot01}"),
            )),
    );
    let repair = plan_reference_repair_in(
        &renamed,
        &canvas_a,
        &id("shot01"),
        &id("shot02"),
    )
    .expect("the scoped repair is valid");
    let repair_paths = repair
        .iter()
        .map(|file| file.path().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(repair_paths, vec!["canvases/canvas-a/nodes/probe_a.xml"]);
    assert_eq!(repair[0].edits()[0].replacement(), "shot02");
}

#[test]
fn global_rename_rewrites_all_scopes_and_refuses_local_id_collisions() {
    let canvas_a = scope_canvas("canvas-a");
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta(
                "entities/linxiao.xml",
                &entity_xml("linxiao"),
            ))
            .with_file(file_delta(
                "canvases/canvas-a/nodes/probe_a.xml",
                &node_xml("probe_a", "@{linxiao}"),
            ))
            .with_file(doc_delta("docs/notes.md", "notes", "@{linxiao}")),
    );
    let plan = plan_rename_in(
        &snapshot,
        &SymbolScope::Global,
        &RenameSubject::Reference(target("linxiao")),
        &id("hero"),
    )
    .expect("the global rename is valid");
    let mut paths = plan
        .files()
        .iter()
        .map(|file| file.path().to_owned())
        .collect::<Vec<_>>();
    paths.sort();
    assert_eq!(
        paths,
        vec![
            "canvases/canvas-a/nodes/probe_a.xml".to_owned(),
            "docs/notes.md".to_owned(),
            "entities/linxiao.xml".to_owned(),
        ]
    );
    let shadowed = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta(
                "entities/linxiao.xml",
                &entity_xml("linxiao"),
            ))
            .with_file(file_delta(
                "canvases/canvas-a/nodes/linxiao.xml",
                &node_xml("linxiao", "local"),
            ))
            .with_file(file_delta(
                "canvases/canvas-a/nodes/probe_a.xml",
                &node_xml("probe_a", "@{linxiao}"),
            ))
            .with_file(doc_delta("docs/notes.md", "notes", "@{linxiao}")),
    );
    let shadowed_plan = plan_rename_in(
        &shadowed,
        &SymbolScope::Global,
        &RenameSubject::Reference(target("linxiao")),
        &id("hero"),
    )
    .expect("the global rename skips shadowed local references");
    assert!(!shadowed_plan
        .files()
        .iter()
        .any(|file| file.path() == "canvases/canvas-a/nodes/probe_a.xml"));
    assert!(shadowed_plan
        .files()
        .iter()
        .any(|file| file.path() == "docs/notes.md"));
    let collision = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta(
                "entities/linxiao.xml",
                &entity_xml("linxiao"),
            ))
            .with_file(file_delta(
                "canvases/canvas-a/nodes/hero.xml",
                &node_xml("hero", "local"),
            )),
    );
    let error = plan_rename_in(
        &collision,
        &SymbolScope::Global,
        &RenameSubject::Reference(target("linxiao")),
        &id("hero"),
    )
    .expect_err("a local id blocks a global rename");
    assert_eq!(error.code(), DiagnosticCode::DUPLICATE_ID);
    let repaired_snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/hero.xml", &entity_xml("hero")))
            .with_file(file_delta(
                "canvases/canvas-a/nodes/hero.xml",
                &node_xml("hero", "local"),
            )),
    );
    let repair_error = plan_reference_repair_in(
        &repaired_snapshot,
        &SymbolScope::Global,
        &id("linxiao"),
        &id("hero"),
    )
    .expect_err("a local id blocks global reference repair");
    assert_eq!(repair_error.code(), DiagnosticCode::DUPLICATE_ID);
    let _ = canvas_a;
}

#[test]
fn incremental_shadowing_tracks_local_definition_add_and_remove() {
    let main = scope_canvas("main");
    let entity = entity_xml("linxiao");
    let probe = node_xml("probe", "@{linxiao}");
    let local = node_xml("linxiao", "local node");
    let paths = [
        "entities/linxiao.xml",
        "canvases/main/nodes/probe.xml",
        "canvases/main/nodes/linxiao.xml",
    ];
    let scopes = [SymbolScope::Global, main.clone()];
    let initial = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/linxiao.xml", &entity))
            .with_file(file_delta("canvases/main/nodes/probe.xml", &probe)),
    );
    assert!(initial.diagnostics("canvases/main/nodes/probe.xml").is_empty());
    assert_eq!(
        resolve_in_scope(&initial, &main, &target("linxiao"))
            .expect("the global entity resolves")
            .category(),
        SymbolCategory::Entity
    );
    let added = update_snapshot(
        Some(&initial),
        SemanticUpdate::new().with_file(file_delta(
            "canvases/main/nodes/linxiao.xml",
            &local,
        )),
    );
    let added_scratch = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/linxiao.xml", &entity))
            .with_file(file_delta("canvases/main/nodes/probe.xml", &probe))
            .with_file(file_delta("canvases/main/nodes/linxiao.xml", &local)),
    );
    assert_matches_scratch(&added, &added_scratch, &paths, &scopes);
    let local_resolved = resolve_in_scope(&added, &main, &target("linxiao"))
        .expect("the local node shadows the entity");
    assert_eq!(local_resolved.category(), SymbolCategory::GenerationNode);
    let warning = added
        .diagnostics("canvases/main/nodes/probe.xml")
        .iter()
        .find(|diagnostic| diagnostic.code().as_str() == "project_model.ref.shadowed")
        .expect("the shadowing reference warns");
    assert_eq!(warning.severity(), Severity::Warning);
    assert_eq!(
        warning
            .related()
            .iter()
            .find_map(|location| location.path()),
        Some("entities/linxiao.xml")
    );
    let removed = update_snapshot(
        Some(&added),
        SemanticUpdate::new().remove_file("canvases/main/nodes/linxiao.xml"),
    );
    let removed_scratch = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/linxiao.xml", &entity))
            .with_file(file_delta("canvases/main/nodes/probe.xml", &probe)),
    );
    assert_matches_scratch(&removed, &removed_scratch, &paths, &scopes);
    assert!(removed
        .diagnostics("canvases/main/nodes/probe.xml")
        .is_empty());
    assert_eq!(
        resolve_in_scope(&removed, &main, &target("linxiao"))
            .expect("the entity resolves again")
            .category(),
        SymbolCategory::Entity
    );
    let global_references = removed.references_in(&SymbolScope::Global, &target("linxiao"));
    assert_eq!(global_references.len(), 1);
    assert_eq!(
        global_references[0].path(),
        "canvases/main/nodes/probe.xml"
    );
}

#[test]
fn incremental_scope_violation_tracks_other_scope_definition_add_and_remove() {
    let paths = ["docs/notes.md", "canvases/a/nodes/shot01.xml"];
    let scopes = [scope_canvas("a")];
    let initial = update_snapshot(
        None,
        SemanticUpdate::new().with_file(doc_delta(
            "docs/notes.md",
            "notes",
            "@{shot01}",
        )),
    );
    assert!(codes(&initial, "docs/notes.md").contains(&"project_model.ref.root_missing"));
    let added = update_snapshot(
        Some(&initial),
        SemanticUpdate::new().with_file(file_delta(
            "canvases/a/nodes/shot01.xml",
            &node_xml("shot01", "a"),
        )),
    );
    let added_scratch = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(doc_delta("docs/notes.md", "notes", "@{shot01}"))
            .with_file(file_delta(
                "canvases/a/nodes/shot01.xml",
                &node_xml("shot01", "a"),
            )),
    );
    assert_matches_scratch(&added, &added_scratch, &paths, &scopes);
    let violation = added
        .diagnostics("docs/notes.md")
        .iter()
        .find(|diagnostic| diagnostic.code().as_str() == "project_model.ref.scope_violation")
        .expect("the doc reports a scope violation");
    assert_eq!(
        violation
            .related()
            .iter()
            .find_map(|location| location.path()),
        Some("canvases/a/nodes/shot01.xml")
    );
    let removed = update_snapshot(
        Some(&added),
        SemanticUpdate::new().remove_file("canvases/a/nodes/shot01.xml"),
    );
    let removed_scratch = update_snapshot(
        None,
        SemanticUpdate::new().with_file(doc_delta(
            "docs/notes.md",
            "notes",
            "@{shot01}",
        )),
    );
    assert_matches_scratch(&removed, &removed_scratch, &paths, &scopes);
    assert!(codes(&removed, "docs/notes.md").contains(&"project_model.ref.root_missing"));
    assert!(!codes(&removed, "docs/notes.md")
        .contains(&"project_model.ref.scope_violation"));
}

#[test]
fn incremental_outputs_attach_only_to_their_canvas_scope() {
    let scope_a = scope_canvas("a");
    let scope_b = scope_canvas("b");
    let paths = [
        "canvases/a/nodes/shot02.xml",
        "canvases/a/nodes/consumer.xml",
        "canvases/a/results/shot02.json",
        "canvases/b/results/shot02.json",
    ];
    let scopes = [scope_a.clone(), scope_b.clone()];
    let node = node_xml("shot02", "a shot");
    let consumer = node_xml("consumer", "@{shot02#output}");
    let output_a = r#"{"version":2,"node":"shot02","src":"media/outputs/a.png"}"#;
    let output_b = r#"{"version":2,"node":"shot02","src":"media/outputs/b.png"}"#;
    let initial = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("canvases/a/nodes/shot02.xml", &node))
            .with_file(file_delta("canvases/a/nodes/consumer.xml", &consumer)),
    );
    assert!(initial
        .output_media_in(&NodeKey::new(scope_a.clone(), id("shot02")))
        .is_none());
    let attached = update_snapshot(
        Some(&initial),
        SemanticUpdate::new().with_file(file_delta(
            "canvases/a/results/shot02.json",
            output_a,
        )),
    );
    let attached_scratch = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("canvases/a/nodes/shot02.xml", &node))
            .with_file(file_delta("canvases/a/nodes/consumer.xml", &consumer))
            .with_file(file_delta(
                "canvases/a/results/shot02.json",
                output_a,
            )),
    );
    assert_matches_scratch(&attached, &attached_scratch, &paths, &scopes);
    assert_eq!(
        attached
            .output_media_in(&NodeKey::new(scope_a.clone(), id("shot02")))
            .map(|(path, _)| path),
        Some("media/outputs/a.png")
    );
    let resolved_a = resolve_in_scope(&attached, &scope_a, &target("shot02#output"))
        .expect("the canvas a output resolves");
    assert_eq!(
        resolved_a.media().map(|media| media.path()),
        Some("media/outputs/a.png")
    );
    let isolated = update_snapshot(
        Some(&attached),
        SemanticUpdate::new().with_file(file_delta(
            "canvases/b/results/shot02.json",
            output_b,
        )),
    );
    let isolated_scratch = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("canvases/a/nodes/shot02.xml", &node))
            .with_file(file_delta("canvases/a/nodes/consumer.xml", &consumer))
            .with_file(file_delta(
                "canvases/a/results/shot02.json",
                output_a,
            ))
            .with_file(file_delta(
                "canvases/b/results/shot02.json",
                output_b,
            )),
    );
    assert_matches_scratch(&isolated, &isolated_scratch, &paths, &scopes);
    assert_eq!(
        isolated
            .output_media_in(&NodeKey::new(scope_a.clone(), id("shot02")))
            .map(|(path, _)| path),
        Some("media/outputs/a.png")
    );
    let resolved_a = resolve_in_scope(&isolated, &scope_a, &target("shot02#output"))
        .expect("canvas a keeps its output");
    assert_eq!(
        resolved_a.media().map(|media| media.path()),
        Some("media/outputs/a.png")
    );
    assert_eq!(
        isolated
            .output_media_in(&NodeKey::new(scope_b, id("shot02")))
            .map(|(path, _)| path),
        Some("media/outputs/b.png")
    );
}
