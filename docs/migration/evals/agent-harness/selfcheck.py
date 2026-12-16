#!/usr/bin/env python3
from __future__ import annotations

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT))

import analyze  # noqa: E402


def find(runs, variant, task, status=None, model=None):
    matching = [
        run for run in runs
        if run["variant"] == variant
        and run["task"] == task
        and (status is None or run["status"] == status)
        and (model is None or run["model"] == model)
    ]
    assert len(matching) == 1, (variant, task, status, model, len(matching))
    return matching[0]


def main() -> None:
    report = analyze.analyze(ROOT / "fixtures")
    runs = report["runs"]
    assert len(runs) == 12, len(runs)

    cases = json.loads((ROOT / "cases.json").read_text(encoding="utf-8"))
    assert {case["id"] for case in cases} <= {run["task"] for run in runs}
    targets = {case["id"]: case["mutationTargets"] for case in cases}
    assert targets["insert-prefix-13"] == 13
    assert targets["rename-22"] == 22

    baseline = find(runs, "baseline", "known-file")
    metrics = baseline["metrics"]
    assert metrics["ttfm_ms"] == 900
    assert metrics["calls_before_first_commit"] == 3
    assert metrics["model_rounds"] == 5
    assert metrics["total_time_ms"] == 1000
    assert metrics["duplicate_reads"] == 1
    assert metrics["tokens"] == {
        "input": 500,
        "output": 125,
        "reasoning": 0,
        "cacheRead": 250,
        "cacheWrite": 0,
    }
    assert baseline["correct"] is True
    assert metrics["approval_wait_ms"] == {"measured_calls": 1, "total_ms": 120, "max_ms": 120}
    assert metrics["actual_tool_ms"] == {"measured_calls": 1, "total_ms": 280, "max_ms": 280}
    assert metrics["unobservable"] == []

    routing = find(runs, "routing", "known-file")
    assert routing["metrics"]["ttfm_ms"] == 600
    assert routing["metrics"]["calls_before_first_commit"] == 1
    assert routing["metrics"]["approval_wait_ms"]["total_ms"] == 50
    assert routing["metrics"]["actual_tool_ms"]["total_ms"] == 250

    optimized = find(runs, "baseline-optimized", "known-file")
    assert optimized["metrics"]["ttfm_ms"] == 400
    assert optimized["metrics"]["calls_before_first_commit"] == 0
    assert optimized["metrics"]["approval_wait_ms"] == {
        "measured_calls": 1,
        "total_ms": 0,
        "max_ms": 0,
    }
    assert optimized["metrics"]["actual_tool_ms"]["total_ms"] == 300

    combined = find(runs, "combined", "known-file", "completed", "fixture-model")
    assert combined["metrics"]["ttfm_ms"] == 500
    mismatched = find(runs, "combined", "known-file", "completed", "fixture-model-b")
    assert mismatched["metrics"]["ttfm_ms"] == 500
    unchanged = find(runs, "combined", "known-file", "unchanged")
    assert unchanged["metrics"]["ttfm_ms"] is None
    assert unchanged["metrics"]["ttfm_excluded"] == "unchanged"
    read_only = find(runs, "combined", "read-only", "completed")
    assert read_only["metrics"]["ttfm_ms"] is None
    assert read_only["metrics"]["ttfm_excluded"] == "non_modification"
    assert read_only["correct"] is True

    ambiguous = find(runs, "baseline", "ambiguous")
    assert ambiguous["metrics"]["ttfm_ms"] is None
    assert ambiguous["metrics"]["ttfm_excluded"] == "failed"
    assert ambiguous["metrics"]["read_required"] == 1
    assert ambiguous["metrics"]["missing_results"] == 1
    assert ambiguous["correct"] is False

    single = find(runs, "baseline", "single-target")
    assert single["metrics"]["ttfm_ms"] == 700
    assert single["metrics"]["calls_before_first_commit"] == 1

    insert = find(runs, "routing", "insert-prefix-13")
    assert insert["metrics"]["ttfm_ms"] == 400
    assert insert["metrics"]["calls_before_first_commit"] == 3
    assert insert["metrics"]["read_required"] == 1
    assert insert["metrics"]["calls_total"] == 16
    assert insert["metrics"]["model_rounds"] == 5
    assert insert["metrics"]["shell_write_calls"] == 1
    assert insert["metrics"]["non_transactional_writes"] == 1
    assert {"approval_wait", "tool_elapsed", "actual_tool_time"} <= set(
        insert["metrics"]["unobservable"]
    )

    rename = find(runs, "baseline-optimized", "rename-22")
    metrics = rename["metrics"]
    assert metrics["ttfm_ms"] == 200
    assert metrics["calls_total"] == 25
    assert metrics["duplicate_copies"] == 1
    assert metrics["duplicate_reads"] == 1
    assert metrics["model_rounds"] == 6
    assert metrics["tokens"] == {
        "input": 450,
        "output": 45,
        "reasoning": 0,
        "cacheRead": 0,
        "cacheWrite": 0,
    }
    assert metrics["approval_wait_ms"] == {"measured_calls": 2, "total_ms": 70, "max_ms": 50}
    assert metrics["actual_tool_ms"] == {"measured_calls": 2, "total_ms": 130, "max_ms": 80}
    assert len(metrics["branches"]) == 2
    root_branch = metrics["branches"][0]
    assert root_branch["calls"] == 23
    assert root_branch["ttfm_ms"] == 200
    assert root_branch["calls_before_first_commit"] == 1
    fork = metrics["branches"][1]
    assert fork["fork_of"] == "b1"
    assert fork["calls"] == 2
    assert fork["model_rounds"] == 3
    assert fork["ttfm_ms"] == 200
    assert fork["calls_before_first_commit"] == 1
    assert fork["new_user_messages"] == 1
    assert fork["follow_up_calls"] == 2

    concurrent = find(runs, "combined", "concurrent")
    metrics = concurrent["metrics"]
    assert metrics["ttfm_ms"] == 500
    assert metrics["model_rounds"] == 1
    assert metrics["invalid_command"] == 1
    assert metrics["failure_codes"]["project_model.revision_conflict"] == 1
    assert metrics["non_transactional_writes"] == 1
    assert metrics["rereads_unknown_revision"] == 1
    assert metrics["duplicate_reads"] == 0
    assert metrics["tool_elapsed_ms"]["measured_calls"] == 5
    assert metrics["actual_tool_ms"]["measured_calls"] == 0
    assert "approval_wait" in metrics["unobservable"]
    assert "read_revision" in metrics["unobservable"]
    assert concurrent["correct"] is False

    assert set(report["variants"]) == {
        "baseline",
        "routing",
        "baseline-optimized",
        "combined",
    }
    comparisons = [
        row for row in report["comparisons"]
        if row["task"] == "known-file"
    ]
    assert {row["variant"] for row in comparisons} == {
        "routing",
        "baseline-optimized",
        "combined",
    }
    assert all(row["model"] == "fixture-model" for row in comparisons)
    assert all(row["baseline"] == "baseline" for row in comparisons)
    mismatch = report["configuration_mismatches"]
    assert any(
        item["task"] == "known-file" and "combined" in item["variants"]
        for item in mismatch
    )

    markdown = analyze.render_markdown(report)
    serialized = json.dumps(report, ensure_ascii=False)
    forbidden = [
        "fixture/",
        "/fixture/",
        "sess_",
        "sess-",
        "sed -i",
        "echo x",
        "fixture old",
        "fixture new",
        "fixture prompt",
        "fixture follow-up",
        "fixture line",
        "fixture output",
        "fixture done",
        "oldString",
        "newString",
    ]
    for needle in forbidden:
        assert needle not in markdown, needle
        assert needle not in serialized, needle
    assert markdown == analyze.render_markdown(analyze.analyze(ROOT / "fixtures"))
    assert serialized == json.dumps(analyze.analyze(ROOT / "fixtures"), ensure_ascii=False)
    print("agent-harness selfcheck passed")


if __name__ == "__main__":
    main()
