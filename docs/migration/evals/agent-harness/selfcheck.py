#!/usr/bin/env python3
from __future__ import annotations

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT))

import analyze  # noqa: E402


def find(tasks, variant, task):
    matches = [t for t in tasks if t["variant"] == variant and t["task"] == task]
    assert len(matches) == 1, (variant, task, len(matches))
    return matches[0]


def main() -> None:
    cases = json.loads((ROOT / "cases.json").read_text(encoding="utf-8"))
    assert {c["id"] for c in cases} == {
        "known-file", "single-target", "insert-prefix-13", "rename-22", "ambiguous", "concurrent",
    }
    prompts = {c["id"]: c["prompt"] for c in cases}
    assert "nodes/*.xml" in prompts["insert-prefix-13"] and "<prompt>" in prompts["insert-prefix-13"]
    assert "显示名" in prompts["rename-22"] and "保留变体 ID" in prompts["rename-22"]
    assert all(".md" not in p and "fixture/" not in p for p in prompts.values())
    assert {
        "addCanvasNode", "updateCanvasNode", "deleteCanvasNodes",
        "moveCanvasNodes", "setCanvasViewport",
    } <= analyze.MUTATION_TOOLS
    assert not any(name.startswith("canvas_") for name in analyze.MUTATION_TOOLS)

    report = analyze.analyze(ROOT / "fixtures")
    tasks = report["tasks"]
    assert len(tasks) == 11, len(tasks)

    baseline = find(tasks, "baseline", "known-file")
    assert (
        baseline["ttfm_ms"], baseline["ttfm_state"], baseline["observable_ttfm_ms"],
        baseline["calls_before_first_commit"], baseline["model_rounds"], baseline["total_time_ms"],
        baseline["duplicate_reads"], baseline["calls_total"], baseline["calls_without_result"],
    ) == (900, "measured", 900, 6, 11, 1200, 1, 11, 1)
    assert baseline["tokens"] == {
        "input": 1100, "output": 275, "reasoning": 0, "cacheRead": 550, "cacheWrite": 0,
    }
    assert (
        baseline["correct"], baseline["transactional_commits"], baseline["non_transactional_writes"],
        baseline["unknown_write_evidence"], baseline["failed_writes"], baseline["unchanged_writes"],
        baseline["missing_write_results"], baseline["shell_calls"], baseline["shell_write_risk_calls"],
    ) == (True, 1, 1, 1, 1, 1, 1, 1, 1)
    assert baseline["failed_apply_patch"] == 1
    assert baseline["failure_codes"] == {"project_model.invalid_manifest": 1}
    assert baseline["approval_wait_ms"] == {"measured_calls": 1, "total_ms": 120}
    assert baseline["tool_elapsed_ms"] == {"measured_calls": 1, "total_ms": 400}
    assert baseline["actual_tool_ms"] == {"measured_calls": 1, "total_ms": 280}
    assert {"commit_evidence", "missing_result"} <= set(baseline["unobservable"])

    routing = find(tasks, "routing", "known-file")
    assert (
        routing["ttfm_ms"], routing["calls_before_first_commit"], routing["model_rounds"],
        routing["approval_wait_ms"]["total_ms"], routing["actual_tool_ms"]["total_ms"],
    ) == (700, 1, 3, 50, 250)
    assert routing["tokens"] == {
        "input": 300, "output": 75, "reasoning": 0, "cacheRead": 150, "cacheWrite": 0,
    }

    optimized = find(tasks, "baseline-optimized", "known-file")
    assert (
        optimized["ttfm_ms"], optimized["calls_before_first_commit"], optimized["model_rounds"],
        optimized["approval_wait_ms"]["total_ms"], optimized["actual_tool_ms"]["total_ms"],
    ) == (400, 0, 2, 0, 300)
    combined = find(tasks, "combined", "known-file")
    assert (
        combined["ttfm_ms"], combined["calls_before_first_commit"], combined["transactional_commits"],
    ) == (500, 0, 1)

    unchanged = find(tasks, "combined", "unchanged")
    assert (
        unchanged["status"], unchanged["ttfm_ms"], unchanged["ttfm_state"], unchanged["ttfm_reason"],
        unchanged["transactional_commits"], unchanged["unchanged_writes"],
        unchanged["non_transactional_writes"], unchanged["shell_write_risk_calls"],
    ) == ("unchanged", None, "excluded", "unchanged", 0, 1, 0, 0)

    secret_run = [t for t in tasks if t["variant"] == "unknown" and t["status"] == "completed"]
    assert len(secret_run) == 1 and secret_run[0]["task"].startswith("task-")
    assert secret_run[0]["ttfm_ms"] == 500

    statusless = find(tasks, "unknown-status", "statusless")
    assert (
        statusless["status"], statusless["ttfm_ms"], statusless["ttfm_state"],
        statusless["ttfm_reason"], statusless["observable_ttfm_ms"], statusless["correct"],
    ) == ("unknown", None, "unverified", "unknown_status", 500, None)

    failures = find(tasks, "baseline", "failure-metrics")
    assert (
        failures["status"], failures["correct"], failures["ttfm_ms"], failures["ttfm_state"],
        failures["ttfm_reason"], failures["transactional_commits"], failures["failed_writes"],
        failures["failed_apply_patch"], failures["failure_codes"], failures["invalid_command"],
        failures["read_required"], failures["calls_total"], failures["model_rounds"],
        failures["total_time_ms"],
    ) == (
        "completed", False, None, "excluded", "no_transactional_commit", 0, 3, 3,
        {"agent.invalid_command": 1, "patch.conflict": 1}, 1, 0, 3, 4, 3000,
    )
    assert failures["tokens"] == {
        "input": 40, "output": 11, "reasoning": 0, "cacheRead": 0, "cacheWrite": 0,
    }

    u1, u2, u3 = (analyze.task_label("sess-root", uid) for uid in ("u1", "u2", "u3"))
    task1 = find(tasks, "unknown", u1)
    assert (
        task1["status"], task1["ttfm_ms"], task1["ttfm_state"], task1["ttfm_reason"],
        task1["observable_ttfm_ms"], task1["calls_before_first_commit"], task1["calls_total"],
        task1["model_rounds"], task1["duplicate_reads"], task1["duplicate_copies"],
        task1["transactional_commits"], task1["calls_without_result"], task1["correct"],
        task1["total_time_ms"], task1["approval_wait_ms"]["total_ms"], task1["actual_tool_ms"]["total_ms"],
    ) == ("unknown", None, "unverified", "no_scorer", 2000, 2, 3, 3, 1, 2, 1, 0, None, 2000, 100, 300)
    assert task1["tokens"]["input"] == 300 and task1["tokens"]["output"] == 60

    task2 = find(tasks, "unknown", u2)
    assert (
        task2["observable_ttfm_ms"], task2["calls_before_first_commit"], task2["calls_total"],
        task2["model_rounds"], task2["duplicate_reads"], task2["duplicate_copies"],
        task2["tokens"]["input"], task2["tokens"]["output"], task2["total_time_ms"],
    ) == (2000, 1, 2, 2, 0, 0, 200, 40, 2000)

    task3 = find(tasks, "unknown", u3)
    assert (
        task3["observable_ttfm_ms"], task3["calls_before_first_commit"], task3["calls_total"],
        task3["model_rounds"], task3["duplicate_reads"], task3["duplicate_copies"],
        task3["tokens"]["input"], task3["tokens"]["output"], task3["total_time_ms"],
    ) == (2000, 1, 2, 2, 0, 0, 140, 30, 2000)

    comparisons = [row for row in report["comparisons"] if row["task"] == "known-file"]
    assert {row["variant"] for row in comparisons} == {"routing", "baseline-optimized", "combined"}
    assert all(row["model"] == "fixture-model" and row["baseline"] == "baseline" for row in comparisons)
    assert all(
        row["baseline_tokens"]["samples"] == 1 and row["variant_tokens"]["samples"] == 1
        for row in comparisons
    )
    assert next(row for row in comparisons if row["variant"] == "routing")["baseline_tokens"] == {
        "samples": 1, "input": 1100.0, "output": 275.0, "reasoning": 0.0,
        "cacheRead": 550.0, "cacheWrite": 0.0,
    }
    assert report["configuration_mismatches"] == []

    def synthetic(task, variant, **overrides):
        item = {
            "task": task, "variant": variant, "model": "fixture-model",
            "permissions": "workspace-write", "history": "fresh",
            "ttfm_state": "measured", "ttfm_ms": 100.0, "observable_ttfm_ms": 100.0,
            "calls_before_first_commit": 1,
            "tokens": {"input": 100, "output": 10, "reasoning": 0, "cacheRead": 0, "cacheWrite": 0},
            "correct": True,
        }
        item.update(overrides)
        return item

    measured_calls = analyze.compare_tasks([
        synthetic("synthetic", "baseline", calls_before_first_commit=2),
        synthetic("synthetic", "baseline", calls_before_first_commit=4, tokens={
            "input": 300, "output": 30, "reasoning": 0, "cacheRead": 0, "cacheWrite": 0,
        }),
        synthetic("synthetic", "baseline", ttfm_state="unverified", calls_before_first_commit=99,
                  tokens={"input": 500, "output": 50, "reasoning": 0, "cacheRead": 0, "cacheWrite": 0}),
        synthetic("synthetic", "other", calls_before_first_commit=1, tokens={
            "input": 50, "output": 5, "reasoning": 0, "cacheRead": 0, "cacheWrite": 0,
        }),
    ])[0]
    assert len(measured_calls) == 1
    assert measured_calls[0]["baseline_calls"] == 3.0
    assert measured_calls[0]["variant_calls"] == 1.0
    assert measured_calls[0]["baseline_tokens"]["samples"] == 3
    assert measured_calls[0]["baseline_tokens"]["input"] == 300.0
    assert measured_calls[0]["variant_tokens"]["samples"] == 1
    unknown_config = analyze.compare_tasks([
        synthetic("unconfigured", "baseline", model="unknown"),
        synthetic("unconfigured", "other", model="unknown"),
    ])
    assert unknown_config == ([], [])
    unknown_permissions = analyze.compare_tasks([
        synthetic("unconfigured", "baseline", permissions="unknown"),
        synthetic("unconfigured", "other", permissions="unknown"),
    ])
    assert unknown_permissions == ([], [])
    unknown_history = analyze.compare_tasks([
        synthetic("unconfigured", "baseline", history="unknown"),
        synthetic("unconfigured", "other", history="unknown"),
    ])
    assert unknown_history == ([], [])

    markdown = analyze.render(report)
    assert "failed apply_patch" in markdown
    serialized = json.dumps(report, ensure_ascii=False)
    forbidden = [
        "fixture/", "fixtures", "USER_PROMPT_SECRET", "ERROR_BODY_SECRET", "BODY_SECRET",
        "secret patch", "secret-sessions-folder", "secret-dir-name", "sess-", "secret-user",
        "secret-asst", "fixture output", "fixture body", "fixture done", "fixture edited",
        "sed -i", "oldString", "newString",
    ]
    for needle in forbidden:
        assert needle not in markdown, needle
        assert needle not in serialized, needle
    assert markdown == analyze.render(analyze.analyze(ROOT / "fixtures"))
    assert serialized == json.dumps(analyze.analyze(ROOT / "fixtures"), ensure_ascii=False)
    print("agent-harness selfcheck passed")


if __name__ == "__main__":
    main()
