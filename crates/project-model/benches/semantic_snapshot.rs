use project_model::{
    CompletionQuery, CreativeDefaults, FileDelta, InputRole, MarkdownSourceView, MediaFacts,
    ModelSchema, ParameterRule, ParameterValueType, SourceFile, SymbolId, Target, compile,
    complete, hover, parse_source, scan_references, update_snapshot,
};
use std::io::Write;
use std::sync::Arc;
use std::time::{Duration, Instant};

const ENTITY_COUNT: usize = 1000;
const NODE_COUNT: usize = 1000;
const QUERY_COUNT: usize = 1000;
const REFERENCE_COUNT: usize = 50;

fn entity_xml(index: usize) -> String {
    format!(
        r#"<entity id="hero{index:04}" kind="character" name="角色{index}">
  <alias>Hero {index}</alias>
  <summary>角色{index}的摘要</summary>
  <variant id="default" name="默认">
    <desc>角色{index}的外观描述，穿深色长衣。</desc>
    <media id="front" src="media/imports/hero{index:04}.png" name="正面" />
  </variant>
</entity>
"#
    )
}

fn node_xml(index: usize) -> String {
    format!(
        r#"<video-gen id="shot{index:04}" name="镜头{index}">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>镜头{index}：@{{hero{:04}}} 出现在场景中。</prompt>
  <markers>
    <marker id="end" name="结束" t="3.8s" />
  </markers>
</video-gen>
"#,
        index % ENTITY_COUNT
    )
}

fn source(path: String, text: &str) -> FileDelta {
    parse_source(
        SourceFile::new(path, "rev-1".to_owned(), Arc::from(text.as_bytes())),
        None::<MarkdownSourceView>,
    )
}

fn project_files() -> Vec<FileDelta> {
    let mut files = Vec::with_capacity(ENTITY_COUNT + NODE_COUNT);
    for index in 0..ENTITY_COUNT {
        files.push(source(
            format!("entities/hero{index:04}.xml"),
            &entity_xml(index),
        ));
    }
    for index in 0..NODE_COUNT {
        files.push(source(
            format!("canvases/main/nodes/shot{index:04}.xml"),
            &node_xml(index),
        ));
    }
    files
}

fn update_with(files: &[FileDelta]) -> project_model::SemanticUpdate {
    let mut update =
        project_model::SemanticUpdate::new().with_defaults(CreativeDefaults::default());
    for file in files {
        update = update.with_file(file.clone());
    }
    update
}

fn percentile(durations: &mut [Duration], percentile: f64) -> Duration {
    if durations.is_empty() {
        return Duration::ZERO;
    }
    durations.sort();
    let index = ((durations.len() as f64 - 1.0) * percentile).round() as usize;
    durations[index.min(durations.len() - 1)]
}

fn milliseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

fn verdict(measured: f64, budget: f64) -> &'static str {
    if measured <= budget { "pass" } else { "over" }
}

fn symbol(value: &str) -> std::io::Result<SymbolId> {
    SymbolId::parse(value).map_err(|diagnostic| std::io::Error::other(format!("{diagnostic:?}")))
}

fn schema() -> ModelSchema {
    ModelSchema::new("studio", "video-preview")
        .with_capacity(16, 2, 1)
        .with_vision(true)
        .with_role(InputRole::ReferenceImage)
        .with_role(InputRole::FirstFrame)
        .with_role(InputRole::LastFrame)
        .with_role(InputRole::ReferenceVideo)
        .with_parameter(
            "duration",
            ParameterRule::new(ParameterValueType::Integer).with_required(true),
        )
}

fn compile_node_xml() -> String {
    let references = (0..REFERENCE_COUNT)
        .map(|index| format!("@{{hero{:04}/default}}", index % ENTITY_COUNT))
        .collect::<Vec<_>>()
        .join("，");
    let inputs = (0..4)
        .map(|index| {
            format!(
                r#"    <ref role="reference-image" target="hero{:04}/default" />
"#,
                index
            )
        })
        .collect::<String>();
    format!(
        r#"<video-gen id="bench" name="基准">
  <params provider="studio" model="video-preview" duration="5" />
  <inputs>
{inputs}  </inputs>
  <prompt>{references}</prompt>
</video-gen>
"#
    )
}

fn main() -> std::io::Result<()> {
    let stdout = std::io::stdout();
    let mut output = stdout.lock();
    let files = project_files();
    let update = update_with(&files);
    let started = Instant::now();
    let snapshot = update_snapshot(None, update.clone());
    let cold = started.elapsed();
    writeln!(
        output,
        "cold snapshot: files={} symbols={} {:.1} ms budget=1500 ms {}",
        snapshot.symbols().count(),
        snapshot.symbols().count(),
        milliseconds(cold),
        verdict(milliseconds(cold), 1500.0)
    )?;
    let started = Instant::now();
    let _warm = update_snapshot(Some(&snapshot), update);
    let warm = started.elapsed();
    writeln!(
        output,
        "warm snapshot: {:.1} ms budget=600 ms {}",
        milliseconds(warm),
        verdict(milliseconds(warm), 600.0)
    )?;

    let queries = (0..QUERY_COUNT)
        .map(|index| match index % 4 {
            0 => format!("@{{角色{}", index % ENTITY_COUNT),
            1 => format!("@{{juese{}", index % ENTITY_COUNT),
            2 => format!("@{{js{}", index % ENTITY_COUNT),
            _ => format!("@{{hero{:04}/", index % ENTITY_COUNT),
        })
        .collect::<Vec<_>>();
    let mut completion_durations = Vec::with_capacity(QUERY_COUNT);
    let mut results = 0usize;
    for query in &queries {
        let started = Instant::now();
        results += complete(&snapshot, CompletionQuery::new(query, query.len(), 50)).len();
        completion_durations.push(started.elapsed());
    }
    let completion_p95 = percentile(&mut completion_durations, 0.95);
    let completion_p50 = percentile(&mut completion_durations.clone(), 0.5);
    writeln!(
        output,
        "completion: queries={} results={} p50={:.3} ms p95={:.3} ms budget=2 ms {}",
        QUERY_COUNT,
        results,
        milliseconds(completion_p50),
        milliseconds(completion_p95),
        verdict(milliseconds(completion_p95), 2.0)
    )?;

    let targets = (0..100)
        .map(|index| Target::parse(&format!("hero{:04}", index)).ok())
        .collect::<Vec<_>>();
    let mut hover_durations = Vec::with_capacity(100);
    for target in targets.iter().flatten() {
        let started = Instant::now();
        let _hovered = hover(&snapshot, target);
        hover_durations.push(started.elapsed());
    }
    let hover_p95 = percentile(&mut hover_durations, 0.95);
    writeln!(
        output,
        "hover: p95={:.3} ms budget=1 ms {}",
        milliseconds(hover_p95),
        verdict(milliseconds(hover_p95), 1.0)
    )?;

    let changed_text = node_xml(0).replace("镜头0：", "镜头0：一个更长的更新文本，");
    let changed = source("canvases/main/nodes/shot0000.xml".to_owned(), &changed_text);
    let incremental_update = project_model::SemanticUpdate::new().with_file(changed);
    let mut incremental_durations = Vec::new();
    let mut current = snapshot.clone();
    for _ in 0..20 {
        let started = Instant::now();
        current = update_snapshot(Some(&current), incremental_update.clone());
        incremental_durations.push(started.elapsed());
    }
    let incremental_p95 = percentile(&mut incremental_durations, 0.95);
    let incremental_p50 = percentile(&mut incremental_durations.clone(), 0.5);
    writeln!(
        output,
        "single-file update: p50={:.2} ms p95={:.2} ms budget=20 ms {}",
        milliseconds(incremental_p50),
        milliseconds(incremental_p95),
        verdict(milliseconds(incremental_p95), 20.0)
    )?;

    let bench_input = project_model::SemanticUpdate::new()
        .with_defaults(CreativeDefaults::default())
        .with_file(source("canvases/main/nodes/bench.xml".to_owned(), &compile_node_xml()));
    let compile_snapshot = update_snapshot(Some(&snapshot), bench_input);
    let node = symbol("bench")?;
    let facts = MediaFacts::new();
    let mut compile_durations = Vec::new();
    for _ in 0..20 {
        let started = Instant::now();
        let _plan = compile(&compile_snapshot, &node, &schema(), &facts);
        compile_durations.push(started.elapsed());
    }
    let compile_p95 = percentile(&mut compile_durations, 0.95);
    let compile_p50 = percentile(&mut compile_durations.clone(), 0.5);
    writeln!(
        output,
        "single-node compile: references={} p50={:.3} ms p95={:.3} ms budget=5 ms {}",
        REFERENCE_COUNT,
        milliseconds(compile_p50),
        milliseconds(compile_p95),
        verdict(milliseconds(compile_p95), 5.0)
    )?;

    let mut text = String::with_capacity(1024 * 1024);
    while text.len() < 1024 * 1024 {
        text.push_str("a plain sentence without any reference marker; ");
    }
    text.push_str("@{hero0001}");
    let ranges: Vec<_> = std::iter::once(0..text.len()).collect();
    let started = Instant::now();
    let mut found = 0usize;
    for _ in 0..10 {
        found = scan_references(&text, &ranges).count();
    }
    let scan = started.elapsed() / 10;
    writeln!(
        output,
        "sparse dsl scan: bytes={} references={} {:.3} ms budget=0.8 ms {}",
        text.len(),
        found,
        milliseconds(scan),
        verdict(milliseconds(scan), 0.8)
    )?;
    Ok(())
}
