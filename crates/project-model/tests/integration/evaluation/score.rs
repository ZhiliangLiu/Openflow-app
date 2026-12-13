#[path = "parse.rs"]
mod parse;

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt::Write;
use std::fs::{read_dir, read_to_string};
use std::ops::RangeInclusive;
use std::path::Path;

use parse::{Issue, parse};
use serde::Deserialize;
use serde_json::{Value, json};
use similar::{ChangeTag, TextDiff};

const FORMATS: [&str; 3] = ["xml", "md", "toml"];
const TRIALS: usize = 3;
type EvaluationResult<T> = Result<T, Box<dyn Error>>;
type Files = BTreeMap<String, Value>;

#[derive(Deserialize)]
pub struct Case {
    id: String,
    changes: Option<Value>,
    answer: Option<Value>,
}

#[derive(Deserialize)]
struct Config {
    model: String,
    opencode: String,
    plugin: String,
    date: String,
    trials: usize,
    retries: usize,
    fixtures_sha256: String,
}

#[derive(Deserialize)]
struct Decision {
    format: String,
    reviewed_trials: usize,
}

#[derive(Deserialize)]
struct Record {
    status: Status,
    first: String,
    repair: Option<String>,
    reason: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Completed,
    Excluded,
    Allowance,
}

#[derive(Deserialize)]
struct Turn {
    answer: String,
    output_tokens: usize,
}

#[derive(Default)]
struct Scores {
    edits: usize,
    reads: usize,
    parse_failures: usize,
    semantic_errors: usize,
    edits_correct: usize,
    reads_correct: usize,
    excluded: usize,
    allowance: usize,
    pending: usize,
    patch_lines: usize,
    output_tokens: usize,
    completed_cases: BTreeSet<usize>,
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> EvaluationResult<T> {
    Ok(serde_json::from_str(&read_to_string(path)?)?)
}

fn fixture_files(directory: &Path, prefix: &str, files: &mut Files) -> EvaluationResult<()> {
    for entry in read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_str().ok_or("夹具路径不是 UTF-8")?;
        let path = format!("{prefix}{name}");
        if entry.file_type()?.is_dir() {
            fixture_files(&entry.path(), &format!("{path}/"), files)?;
        } else {
            files.insert(path, json!(read_to_string(entry.path())?));
        }
    }
    Ok(())
}

fn fixtures(root: &Path, format: &str) -> EvaluationResult<Files> {
    let mut files = Files::new();
    fixture_files(&root.join("fixtures").join("common"), "", &mut files)?;
    fixture_files(&root.join("fixtures").join(format), "", &mut files)?;
    Ok(files)
}

fn merge(target: &mut Value, patch: &Value) {
    if let Some(fields) = patch.as_object() {
        if !target.is_object() {
            *target = json!({});
        }
        if let Some(target) = target.as_object_mut() {
            for (key, value) in fields {
                if value.is_null() {
                    target.remove(key);
                } else {
                    merge(target.entry(key).or_insert(Value::Null), value);
                }
            }
        }
    } else {
        *target = patch.clone();
    }
}

fn semantic_location(source: &str, field: &str) -> Option<(usize, usize)> {
    let field = field
        .rsplit('/')
        .find(|part| part.parse::<usize>().is_err())?;
    for (line, text) in source.lines().enumerate() {
        let indent = text.chars().count() - text.trim_start().chars().count();
        let text = text.trim_start();
        if text
            .strip_prefix(field)
            .is_some_and(|rest| rest.starts_with(['=', ':', ' ']))
            || text
                .strip_prefix('<')
                .and_then(|rest| rest.strip_prefix(field))
                .is_some_and(|rest| rest.starts_with([' ', '>', '/']))
        {
            return Some((line + 1, indent + 1));
        }
        if let Some(offset) = text.find(&format!(" {field}=")) {
            return Some((line + 1, indent + text.get(..offset)?.chars().count() + 2));
        }
    }
    None
}

fn difference(expected: &Value, actual: &Value, path: &mut String) -> Option<String> {
    if expected == actual {
        return None;
    }
    if let (Some(expected), Some(actual)) = (expected.as_object(), actual.as_object()) {
        for key in expected.keys().chain(actual.keys()) {
            let previous = path.len();
            path.push('/');
            path.push_str(key);
            match (expected.get(key), actual.get(key)) {
                (Some(expected), Some(actual)) => {
                    if let Some(message) = difference(expected, actual, path) {
                        return Some(message);
                    }
                }
                (Some(value), None) => return Some(format!("missing field, expected {value}")),
                (None, Some(value)) => return Some(format!("unexpected field {value}")),
                (None, None) => {}
            }
            path.truncate(previous);
        }
    } else if let (Some(expected), Some(actual)) = (expected.as_array(), actual.as_array()) {
        if expected.len() != actual.len() {
            return Some(format!(
                "expected {} items, got {}",
                expected.len(),
                actual.len()
            ));
        }
        for (index, (expected, actual)) in expected.iter().zip(actual).enumerate() {
            let previous = path.len();
            path.push('/');
            path.push_str(&index.to_string());
            if let Some(message) = difference(expected, actual, path) {
                return Some(message);
            }
            path.truncate(previous);
        }
    }
    Some(format!("expected {expected}, got {actual}"))
}

fn diagnose(format: &str, expected: &Value, fixture: &Files, files: &Files) -> Option<Issue> {
    let mut first_issue = None;
    let mut semantic_files = BTreeSet::new();
    for (file, data) in files {
        let category = file.split('/').next().unwrap_or_default();
        let extension = if category == "docs" { "md" } else { format };
        let Some(key) = file
            .strip_suffix(&format!(".{extension}"))
            .filter(|_| matches!(category, "docs" | "entities" | "nodes"))
        else {
            if fixture.get(file) != Some(data) {
                first_issue.get_or_insert_with(|| {
                    Issue::new(file, "semantic.file", "unexpected non-semantic file change")
                });
            }
            continue;
        };
        semantic_files.insert(key);
        let Some(source) = data.as_str() else {
            first_issue.get_or_insert_with(|| {
                Issue::new(file, "parse.text", "file must be plain UTF-8 text")
            });
            continue;
        };
        match parse(file, source, category, format) {
            Err(issue) if issue.is_parse_error() => return Some(issue),
            Err(issue) => {
                first_issue.get_or_insert(issue);
            }
            Ok(actual) => {
                let issue = match expected.get(key) {
                    None => Some(Issue::new(
                        file,
                        "semantic.file",
                        "unexpected semantic file",
                    )),
                    Some(expected) => {
                        let mut path = String::new();
                        difference(expected, &actual, &mut path).map(|message| {
                            let (line, column) = semantic_location(source, &path).unwrap_or((1, 1));
                            Issue::new(file, "semantic.ast", format!("{path} {message}"))
                                .at(line, column)
                        })
                    }
                };
                first_issue = first_issue.or(issue);
            }
        }
    }
    if let Some(missing) = expected
        .as_object()
        .into_iter()
        .flat_map(|object| object.keys())
        .find(|key| !semantic_files.contains(key.as_str()))
    {
        let extension = if missing.starts_with("docs/") {
            "md"
        } else {
            format
        };
        first_issue.get_or_insert_with(|| {
            Issue::new(
                &format!("{missing}.{extension}"),
                "semantic.file",
                "missing semantic file",
            )
        });
    }
    if let Some(file) = fixture.keys().find(|file| {
        !files.contains_key(*file)
            && !file.starts_with("docs/")
            && !file.starts_with("entities/")
            && !file.starts_with("nodes/")
    }) {
        first_issue
            .get_or_insert_with(|| Issue::new(file, "semantic.file", "missing non-semantic file"));
    }
    first_issue
}

fn patch_size(before: &Files, after: &Files) -> usize {
    let paths: BTreeSet<_> = before.keys().chain(after.keys()).collect();
    paths
        .into_iter()
        .map(|path| {
            let before = before.get(path);
            let after = after.get(path);
            if before == after {
                return 0;
            }
            let source = before.and_then(Value::as_str).unwrap_or_default();
            let output = after.and_then(Value::as_str).unwrap_or_default();
            let binary = usize::from(before.is_some_and(|value| !value.is_string()))
                + usize::from(after.is_some_and(|value| !value.is_string()));
            binary
                + TextDiff::from_lines(source, output)
                    .iter_all_changes()
                    .filter(|change| change.tag() != ChangeTag::Equal)
                    .count()
        })
        .sum()
}

fn read_answer(text: &str) -> Option<Value> {
    let text = text.trim();
    let text = text
        .strip_prefix("```json")
        .or_else(|| text.strip_prefix("```"))
        .and_then(|inside| inside.strip_suffix("```"))
        .map_or(text, str::trim);
    serde_json::from_str(text).ok()
}

pub fn verify_fixtures(root: &Path) -> EvaluationResult<()> {
    let baseline: Value = read_json(&root.join("fixtures/baseline.json"))?;
    let cases: Vec<Case> = read_json(&root.join("cases.json"))?;
    if cases.iter().filter(|case| case.changes.is_some()).count() != 24
        || cases.iter().filter(|case| case.answer.is_some()).count() != 4
        || cases
            .iter()
            .any(|case| case.changes.is_some() == case.answer.is_some())
        || cases
            .iter()
            .map(|case| &case.id)
            .collect::<BTreeSet<_>>()
            .len()
            != cases.len()
    {
        return Err("题库需要 24 道编辑题和 4 道互不重复的阅读题".into());
    }
    for format in FORMATS {
        let files = fixtures(root, format)?;
        if let Some(issue) = diagnose(format, &baseline, &files, &files) {
            return Err(issue.to_string().into());
        }
    }
    Ok(())
}

pub fn diagnostic(
    root: &Path,
    format: &str,
    id: &str,
    snapshot: &Path,
) -> EvaluationResult<String> {
    let cases: Vec<Case> = read_json(&root.join("cases.json"))?;
    let case = cases.iter().find(|case| case.id == id).ok_or("未知题目")?;
    let mut expected: Value = read_json(&root.join("fixtures/baseline.json"))?;
    merge(
        &mut expected,
        case.changes.as_ref().ok_or("只对编辑题生成修复诊断")?,
    );
    let fixture = fixtures(root, format)?;
    let files = read_json(snapshot)?;
    Ok(diagnose(format, &expected, &fixture, &files)
        .map_or_else(String::new, |issue| issue.to_string()))
}

fn rate(count: usize, total: usize) -> String {
    if total == 0 {
        "—".into()
    } else {
        format!(
            "{count}/{total} ({:.1}%)",
            100.0 * count as f64 / total as f64
        )
    }
}

fn average(value: usize, count: usize) -> String {
    if count == 0 {
        "—".into()
    } else {
        format!("{:.1}", value as f64 / count as f64)
    }
}

fn append_scores(
    root: &Path,
    cases: &[Case],
    baseline: &Value,
    trials: RangeInclusive<usize>,
    report: &mut String,
) -> EvaluationResult<Vec<(&'static str, Scores)>> {
    report.push_str("| Format | Scored | Excluded | Quota aborted | Unfinished | First-turn parse failures | First-turn semantic errors | Succeeded after at most one repair | Reads correct | First-turn patch lines/edit task | Output tokens/scored task |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n");
    let mut totals = Vec::new();
    let mut details = String::new();
    let runs = root.join("runs");
    for format in FORMATS {
        let mut scores = Scores::default();
        let fixture = fixtures(root, format)?;
        for (case_index, case) in cases.iter().enumerate() {
            let mut expected = baseline.clone();
            if let Some(patch) = &case.changes {
                merge(&mut expected, patch);
            }
            for trial in trials.clone() {
                let name = format!("{trial}-{}-{format}", case.id);
                let run = runs.join(&name);
                let record_path = run.join("record.json");
                if !record_path.exists() {
                    scores.pending += 1;
                    continue;
                }
                let record: Record = read_json(&record_path)?;
                let unscored = match record.status {
                    Status::Completed => None,
                    Status::Excluded => Some(&mut scores.excluded),
                    Status::Allowance => Some(&mut scores.allowance),
                };
                if let Some(counter) = unscored {
                    *counter += 1;
                    writeln!(
                        details,
                        "- `{name}` · runner: {}",
                        record.reason.as_deref().unwrap_or("reason not recorded")
                    )?;
                    continue;
                }
                scores.completed_cases.insert(case_index);
                let directory = run.join(record.first);
                let turn: Turn = read_json(&directory.join("turn.json"))?;
                let files: Files = read_json(&directory.join("files.json"))?;
                scores.output_tokens += turn.output_tokens;
                if let Some(answer) = &case.answer {
                    scores.reads += 1;
                    if read_answer(&turn.answer).as_ref() == Some(answer) && files == fixture {
                        scores.reads_correct += 1;
                    } else {
                        writeln!(
                            details,
                            "- `{name}` · read failed, expected {answer}, got {}{}.",
                            json!(turn.answer),
                            if files == fixture {
                                ""
                            } else {
                                ", and the files also changed"
                            }
                        )?;
                    }
                    continue;
                }
                scores.edits += 1;
                scores.patch_lines += patch_size(&fixture, &files);
                let first = diagnose(format, &expected, &fixture, &files);
                if let Some(issue) = &first {
                    if issue.is_parse_error() {
                        scores.parse_failures += 1;
                    } else {
                        scores.semantic_errors += 1;
                    }
                    writeln!(details, "- `{name}` · first turn: `{issue}`")?;
                }
                let last = if let Some(repair) = record.repair {
                    let directory = run.join(repair);
                    let turn: Turn = read_json(&directory.join("turn.json"))?;
                    let files: Files = read_json(&directory.join("files.json"))?;
                    scores.output_tokens += turn.output_tokens;
                    let issue = diagnose(format, &expected, &fixture, &files);
                    if let Some(issue) = &issue {
                        writeln!(details, "  - after repair: `{issue}`")?;
                    }
                    issue
                } else {
                    first
                };
                if last.is_none() {
                    scores.edits_correct += 1;
                }
            }
        }
        let completed = scores.edits + scores.reads;
        writeln!(
            report,
            "| {format} | {completed} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            scores.excluded,
            scores.allowance,
            scores.pending,
            rate(scores.parse_failures, scores.edits),
            rate(scores.semantic_errors, scores.edits),
            rate(scores.edits_correct, scores.edits),
            rate(scores.reads_correct, scores.reads),
            average(scores.patch_lines, scores.edits),
            average(scores.output_tokens, completed)
        )?;
        totals.push((format, scores));
    }
    report.push_str("\nPer-task anomaly records\n\n");
    if details.is_empty() {
        report.push_str("No failures, exclusions or quota aborts are recorded.\n");
    } else {
        report.push_str(&details);
    }
    Ok(totals)
}

pub fn report(root: &Path) -> EvaluationResult<String> {
    verify_fixtures(root)?;
    let cases: Vec<Case> = read_json(&root.join("cases.json"))?;
    let baseline: Value = read_json(&root.join("fixtures/baseline.json"))?;
    let runs = root.join("runs");
    let config_file = runs.join("config.json");
    let mut report = String::new();
    if config_file.exists() {
        let config: Config = read_json(&config_file)?;
        if config.trials != TRIALS {
            return Err("记录的轮数与题库不一致".into());
        }
        writeln!(
            report,
            "Configuration: `{}`, OpenCode `{}`, plugin `{}`, started {}, {} rounds, at most {} retries per trial; task set SHA-256 `{}`.\n",
            config.model,
            config.opencode,
            config.plugin,
            config.date,
            config.trials,
            config.retries,
            config.fixtures_sha256
        )?;
    }
    let decision_path = runs.join("decision.json");
    let decision: Option<Decision> = decision_path
        .exists()
        .then(|| read_json(&decision_path))
        .transpose()?;
    let reviewed = decision
        .as_ref()
        .map_or(TRIALS, |decision| decision.reviewed_trials);
    if !(1..=TRIALS).contains(&reviewed) {
        return Err("签字采用的轮数不在原计划范围内".into());
    }
    if decision.is_some() {
        report.push_str("### Complete rounds used for sign-off\n\n");
    }
    let totals = append_scores(root, &cases, &baseline, 1..=reviewed, &mut report)?;
    report.push_str("\n### Rule calculation\n\n");
    let complete = totals.iter().all(|(_, scores)| {
        scores.pending == 0 && scores.allowance == 0 && scores.completed_cases.len() == cases.len()
    });
    if complete {
        let ranking = |scores: &Scores| {
            let edits = scores.edits as f64;
            [
                scores.semantic_errors as f64 / edits,
                scores.parse_failures as f64 / edits,
                -(scores.edits_correct as f64 / edits),
            ]
        };
        let best = totals
            .iter()
            .min_by(|(_, left), (_, right)| {
                ranking(left)
                    .into_iter()
                    .zip(ranking(right))
                    .map(|(left, right)| left.total_cmp(&right))
                    .find(|ordering| !ordering.is_eq())
                    .unwrap_or(Ordering::Equal)
            })
            .ok_or("缺少候选格式")?;
        let xml = totals.first().ok_or("缺少 XML 结果")?;
        let failure_rate = |scores: &Scores| {
            (scores.semantic_errors + scores.parse_failures) as f64 / scores.edits as f64
        };
        let edit_cases = cases.iter().filter(|case| case.changes.is_some()).count();
        let difference =
            (failure_rate(&xml.1) - failure_rate(&best.1)).max(0.0) * edit_cases as f64;
        let recommendation = if difference <= 2.0 + f64::EPSILON * edit_cases as f64 {
            xml.0
        } else {
            best.0
        };
        if totals
            .iter()
            .all(|(_, scores)| ranking(scores) == ranking(&best.1))
        {
            writeln!(
                report,
                "All three formats tie on the ranking metrics; the recommendation keeps XML."
            )?;
        } else {
            writeln!(
                report,
                "{} ranks first. The difference in the XML first-turn failure rate converts to {difference:.2} tasks; recommend {}.",
                best.0, recommendation
            )?;
        }
    } else {
        report.push_str("The plan is not fully attempted, or some task lacks a scorable sample; defer the Q1 sign-off.\n");
    }
    if let Some(decision) = decision {
        if !complete || !FORMATS.contains(&decision.format.as_str()) {
            return Err("签字采用的样本有缺项，或格式名称无效".into());
        }
        let scored: usize = totals
            .iter()
            .map(|(_, scores)| scores.edits + scores.reads)
            .sum();
        writeln!(
            report,
            "\nThe owner chose `{}` after completing {reviewed} of {TRIALS} rounds ({scored} trials) and stopped the remaining plan.",
            decision.format
        )?;
        if reviewed < TRIALS {
            report.push_str("\n### Extra records kept before the stop\n\n");
            report.push_str("The incomplete rounds below do not take part in sign-off; their files, diagnostics and retry records are kept.\n\n");
            append_scores(root, &cases, &baseline, reviewed + 1..=TRIALS, &mut report)?;
        }
    }
    Ok(report)
}
