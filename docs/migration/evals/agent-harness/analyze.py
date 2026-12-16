#!/usr/bin/env python3
from __future__ import annotations

import argparse
import hashlib
import json
import math
import re
import statistics
from collections import Counter
from datetime import datetime, timezone
from pathlib import Path


MUTATION_TOOLS = {
    "edit", "write", "semantic_rename", "apply_patch",
    "addCanvasNode", "updateCanvasNode", "deleteCanvasNodes",
    "moveCanvasNodes", "setCanvasViewport",
}
READ_TOOLS = {"read"}
SHELL_TOOLS = {"exec_command", "write_stdin"}
FAILED_STATUSES = {"failed", "aborted", "error", "conflict"}
TOKEN_FIELDS = ("input", "output", "reasoning", "cacheRead", "cacheWrite")
CODE_RE = re.compile(r"^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+$")
SHELL_WRITE = (
    re.compile(r"(?<![0-9&])>{1,2}\s*(?!/dev/null\b|&\d)"),
    re.compile(r"\bsed\b[^|;&]*\s-i(?:\b|\.)"),
    re.compile(r"\bperl\b[^|;&]*\s-[a-z]*i\b"),
    re.compile(r"\b(?:tee|truncate|dd)\b"),
    re.compile(r"\b(?:cp|mv|rm|install|touch|chmod|chown|ln)\b"),
    re.compile(r"\b(?:write_text|write_bytes)\s*\("),
    re.compile(r"\bopen\s*\([^)]*['\"][wax+]"),
)


def parse_time(value):
    if isinstance(value, bool):
        return None
    if isinstance(value, (int, float)):
        return int(round(value)) if math.isfinite(value) else None
    if not isinstance(value, str) or not value.strip():
        return None
    text = value.strip()
    if text.endswith(("Z", "z")):
        text = text[:-1] + "+00:00"
    try:
        moment = datetime.fromisoformat(text)
    except ValueError:
        return None
    if moment.tzinfo is None:
        moment = moment.replace(tzinfo=timezone.utc)
    return int(round(moment.timestamp() * 1000))


def nonneg(value):
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return None
    return int(value) if math.isfinite(value) and value >= 0 and int(value) == value else None


def first_nonneg(*values):
    return next((number for value in values if (number := nonneg(value)) is not None), None)


def first_str(*values):
    return next((value for value in values if isinstance(value, str) and value), None)


def as_dict(value):
    return value if isinstance(value, dict) else {}


def parse_args(value):
    if isinstance(value, dict):
        return value
    if isinstance(value, str):
        try:
            value = json.loads(value)
        except json.JSONDecodeError:
            return None
        return value if isinstance(value, dict) else None
    return None


def token_values(value):
    if not isinstance(value, dict):
        return None
    if not any(key in value for key in ("input", "output", "reasoning", "cache", "cacheRead", "cacheWrite")):
        return None
    cache = as_dict(value.get("cache"))
    read = nonneg(value.get("cacheRead"))
    write = nonneg(value.get("cacheWrite"))
    return {
        "input": nonneg(value.get("input")) or 0,
        "output": nonneg(value.get("output")) or 0,
        "reasoning": nonneg(value.get("reasoning")) or 0,
        "cacheRead": read if read is not None else (nonneg(cache.get("read")) or 0),
        "cacheWrite": write if write is not None else (nonneg(cache.get("write")) or 0),
    }


def safe_details(raw):
    if not isinstance(raw, dict):
        return None
    safe = {}
    for key in ("status", "transaction", "revision", "path", "code"):
        if isinstance(raw.get(key), str) and raw[key]:
            safe[key] = raw[key]
    for key, target in (("files", "filesCount"), ("published", "publishedCount")):
        if isinstance(raw.get(key), list):
            safe[target] = len(raw[key])
    return safe


def file_key(path):
    if not path:
        return None
    normalized = path.replace("\\", "/")
    while normalized.startswith("./"):
        normalized = normalized[2:]
    while "//" in normalized:
        normalized = normalized.replace("//", "/")
    if normalized.endswith("/") and len(normalized) > 1:
        normalized = normalized[:-1]
    return hashlib.sha256(normalized.encode("utf-8")).hexdigest()[:12]


def normalize_scope(args):
    if args is None:
        return None
    offset = args.get("offset")
    if offset is None:
        offset = 1
    if isinstance(offset, bool) or not isinstance(offset, int) or offset < 1:
        return None
    limit = args.get("limit")
    if limit is not None and (isinstance(limit, bool) or not isinstance(limit, int) or limit < 1):
        return None
    return offset, limit


def shell_command(args):
    if not args:
        return None
    for key in ("cmd", "command", "chars", "input"):
        value = args.get(key)
        if isinstance(value, str):
            return value
        if isinstance(value, list) and all(isinstance(part, str) for part in value):
            return " ".join(value)
    return None


def task_label(*parts):
    digest = hashlib.sha256("|".join(str(part) for part in parts).encode()).hexdigest()
    return "task-" + digest[:8]


def parse_native(path, file_id):
    parsed = {
        "file_id": file_id, "native": False, "session": None, "parent": None,
        "invalid": 0, "users": [], "calls": [], "assistants": [],
    }
    try:
        lines = path.read_text(encoding="utf-8", errors="replace").splitlines()
    except OSError:
        parsed["invalid"] += 1
        return parsed
    objects = []
    for line in lines:
        if not line.strip():
            continue
        try:
            value = json.loads(line)
        except json.JSONDecodeError:
            parsed["invalid"] += 1
            continue
        if isinstance(value, dict):
            objects.append(value)
        else:
            parsed["invalid"] += 1
    if not any(obj.get("format") == "openflow-session" for obj in objects):
        return parsed
    parsed["native"] = True
    calls, order, results, users = {}, [], [], set()
    current_user = None

    def add_user(message_id, moment):
        nonlocal current_user
        if not message_id:
            return
        current_user = message_id
        if message_id not in users:
            users.add(message_id)
            parsed["users"].append((message_id, moment))

    for index, obj in enumerate(objects):
        if obj.get("format") == "openflow-session":
            parsed["session"] = first_str(obj.get("id"))
            parsed["parent"] = first_str(obj.get("parentSession"), obj.get("parent_session"), obj.get("forkedFrom"))
            continue
        moment = parse_time(obj.get("timestamp"))
        custom = obj.get("customType")
        if custom == "forked_from":
            data = as_dict(obj.get("data"))
            parsed["parent"] = first_str(data.get("session"), data.get("parentSession")) or parsed["parent"]
        elif custom == "openflowUserMessage":
            add_user(first_str(as_dict(obj.get("data")).get("messageId"), obj.get("id")), moment)
        item = obj.get("item")
        if not isinstance(item, dict):
            continue
        role = item.get("role")
        if role == "user":
            add_user(first_str(obj.get("id"), item.get("id")), moment)
        elif role == "assistant":
            entry_id = first_str(obj.get("id"), item.get("id")) or f"{file_id}-a-{index}"
            parsed["assistants"].append((entry_id, moment, token_values(item.get("usage")), current_user, index))
            content = item.get("content")
            for part in content if isinstance(content, list) else []:
                if not isinstance(part, dict) or part.get("type") != "toolCall":
                    continue
                call_id = first_str(part.get("id")) or f"{file_id}-c-{index}-{len(order)}"
                if call_id in calls:
                    continue
                call = {
                    "id": call_id, "name": first_str(part.get("name")) or "unknown",
                    "args": parse_args(part.get("arguments")), "start": moment, "user": current_user,
                    "seq": len(order), "file_order": 0, "result_ms": None, "result_ok": False,
                    "error": False, "details": None, "revision": None, "elapsed": None, "approval": None,
                }
                calls[call_id] = call
                order.append(call)
        elif role == "toolResult":
            call_id = first_str(item.get("toolCallId"), item.get("tool_call_id"), item.get("toolCallID"))
            if not call_id:
                continue
            details = safe_details(item.get("details"))
            status = details.get("status") if details else None
            results.append((call_id, {
                "name": first_str(item.get("toolName")), "ts": moment,
                "error": item.get("isError") is True or status in ("failed", "conflict"),
                "details": details,
                "revision": first_str(details.get("revision") if details else None, item.get("revision")),
                "elapsed": first_nonneg(item.get("toolElapsedMs"), obj.get("toolElapsedMs")),
                "approval": first_nonneg(item.get("approvalWaitMs"), obj.get("approvalWaitMs")),
                "user": current_user, "seq": index,
            }))
    for call_id, result in results:
        call = calls.get(call_id)
        if call is None:
            call = {
                "id": call_id, "name": result["name"] or "unknown", "args": None, "start": None,
                "user": result["user"], "seq": len(order), "file_order": 0, "result_ms": None,
                "result_ok": False, "error": False, "details": None, "revision": None,
                "elapsed": None, "approval": None,
            }
            calls[call_id] = call
            order.append(call)
        if call["name"] == "unknown" and result["name"]:
            call["name"] = result["name"]
        if call["result_ok"]:
            old = call["details"] or {}
            new = result["details"] or {}
            old_rank = (
                len(old),
                first_nonneg(old.get("filesCount"), old.get("publishedCount")) is not None,
                int(call["elapsed"] is not None) + int(call["approval"] is not None),
                int(call["result_ms"] is not None),
            )
            new_rank = (
                len(new),
                first_nonneg(new.get("filesCount"), new.get("publishedCount")) is not None,
                int(result["elapsed"] is not None) + int(result["approval"] is not None),
                int(result["ts"] is not None),
            )
            if (new_rank, -(result["ts"] or 0)) <= (old_rank, -(call["result_ms"] or 0)):
                continue
        call.update({
            "result_ms": result["ts"], "result_ok": True, "error": result["error"],
            "details": result["details"], "revision": result["revision"],
            "elapsed": result["elapsed"], "approval": result["approval"],
        })
    parsed["calls"] = order
    return parsed


def parse_sessions(paths):
    files = []
    for index, path in enumerate(sorted(paths, key=lambda item: item.as_posix())):
        parsed = parse_native(path, file_key(path.as_posix()) or f"file-{index}")
        if parsed["native"]:
            files.append(parsed)
    return files


def conversation_groups(files):
    by_session = {pf["session"]: pf for pf in files if pf["session"]}
    roots = {}
    cache = {}

    def root_of(pf):
        key = pf["session"] or pf["file_id"]
        if key in cache:
            return cache[key]
        seen, current = {key}, pf
        while current["parent"] and current["parent"] in by_session and current["parent"] not in seen:
            seen.add(current["parent"])
            current = by_session[current["parent"]]
        root = current["session"] or current["file_id"]
        cache.update({item: root for item in seen})
        return root

    for pf in files:
        roots.setdefault(root_of(pf), []).append(pf)
    return roots


def merge_files(files):
    occurrences, assistant_occ, users = {}, {}, {}
    for file_order, pf in enumerate(sorted(files, key=lambda item: (item["session"] or item["file_id"], item["file_id"]))):
        for call in pf["calls"]:
            call["file_order"] = file_order
            occurrences.setdefault(call["id"], []).append(call)
        for assistant in pf["assistants"]:
            assistant_occ.setdefault(assistant[0], []).append((*assistant, file_order))
        for message_id, moment in pf["users"]:
            if moment is not None and (users.get(message_id) is None or moment < users[message_id]):
                users[message_id] = moment
            else:
                users.setdefault(message_id, moment)

    def call_rank(call):
        details = call["details"] or {}
        richness = len(details)
        moment = call["result_ms"] if call["result_ms"] is not None else -1
        return (int(call["result_ok"]), richness, int(call["result_ms"] is not None), -moment, -call["file_order"], -call["seq"])

    calls, duplicates = [], {}
    for call_id, items in occurrences.items():
        calls.append(max(items, key=call_rank))
        duplicates[call_id] = len(items) - 1
    assistants = []
    for entry_id, items in assistant_occ.items():
        chosen = max(items, key=lambda item: (int(item[2] is not None), int(item[1] is not None), -item[5], -item[4]))
        assistants.append((entry_id, chosen[1], chosen[2], chosen[3]))
    calls.sort(key=lambda call: (call["start"] is None, call["start"] or 0, call["file_order"], call["seq"]))
    assistants.sort(key=lambda item: (item[1] is None, item[1] or 0, item[0]))
    return {"calls": calls, "assistants": assistants, "users": users, "duplicates": duplicates}


def write_kind(call):
    if call["name"] not in MUTATION_TOOLS:
        return None
    if not call["result_ok"]:
        return "missing_result"
    details = call["details"]
    status = details.get("status") if details else None
    if status == "conflict":
        return "conflict"
    if call["error"] or status in FAILED_STATUSES:
        return "failed"
    if status == "unchanged":
        return "unchanged"
    transaction = details.get("transaction") if details else None
    files, published = (details.get("filesCount"), details.get("publishedCount")) if details else (None, None)
    changes = (isinstance(files, int) and files > 0) or (isinstance(published, int) and published > 0)
    empty = (files == 0 and published in (None, 0)) or (published == 0 and files in (None, 0))
    if status == "committed":
        return "committed" if transaction and changes else ("unchanged" if empty else "unknown")
    if status is None:
        if call["name"] == "apply_patch" and isinstance(files, int):
            return "unmanaged" if files > 0 else "unchanged"
        return "unknown"
    return "unknown"


def build_task(**kw):
    calls, assistants = kw["calls"], kw["assistants"]
    unobservable = list(kw.get("extra_unobservable") or [])
    kinds = {call["id"]: write_kind(call) for call in calls}
    commits = [call for call in calls if kinds.get(call["id"]) == "committed"]
    timed = [call for call in commits if call["result_ms"] is not None]
    first_commit = min(timed, key=lambda c: (c["result_ms"], c["file_order"], c["seq"]), default=None)
    start = kw["start"]
    observable = None
    if first_commit and start is not None and first_commit["result_ms"] >= start:
        observable = first_commit["result_ms"] - start
    before = None
    if first_commit:
        completed = sorted(
            [c for c in calls if c["result_ms"] is not None],
            key=lambda c: (c["result_ms"], c["file_order"], c["seq"]),
        )
        before = next(i for i, c in enumerate(completed) if c is first_commit)

    ttfm, state, reason = None, "unverified", None
    status, changed, modifies = kw["status"], kw["changed"], kw["modifies"]
    if not kw["official"]:
        reason = "no_scorer" if commits else "no_commit"
    elif status in ("failed", "aborted", "error"):
        state, reason = "excluded", "failed"
    elif modifies is False:
        state, reason = "excluded", "non_modification"
    elif status == "unchanged" or changed is False:
        state, reason = "excluded", "unchanged"
    elif status != "completed":
        reason = "unknown_status"
    elif changed is not True:
        reason = "unknown_changed"
    elif not commits:
        state, reason = "excluded", "no_transactional_commit"
    elif start is None:
        reason = "start_time_unobservable"
    elif first_commit is None:
        reason = "first_commit_time_unobservable"
    elif first_commit["result_ms"] < start:
        reason = "clock_skew"
    else:
        ttfm, state = first_commit["result_ms"] - start, "measured"

    codes = Counter()
    failed_patch_calls = 0
    for call in calls:
        code = call["details"].get("code") if call["details"] else None
        if isinstance(code, str) and code:
            codes[code if CODE_RE.match(code) else "unclassified"] += 1
        if call["name"] == "apply_patch":
            receipt_status = call["details"].get("status") if call["details"] else None
            if call["error"] or receipt_status in ("failed", "conflict"):
                failed_patch_calls += 1

    known_reads, unknown_reads = set(), set()
    duplicate_reads = rereads_unknown = 0
    read_unknown = reads_no_path = reads_no_scope = False
    for call in calls:
        if call["name"] not in READ_TOOLS or not call["result_ok"] or call["error"]:
            continue
        args = call["args"]
        if args is None:
            reads_no_scope = True
            continue
        path = first_str(args.get("path"), (call["details"] or {}).get("path"))
        fingerprint = file_key(path)
        if fingerprint is None:
            reads_no_path = True
            continue
        scope = normalize_scope(args)
        if scope is None:
            reads_no_scope = True
            continue
        if call["revision"] is None:
            read_unknown = True
            key = (fingerprint, scope)
            if key in unknown_reads:
                rereads_unknown += 1
            else:
                unknown_reads.add(key)
        else:
            key = (fingerprint, call["revision"], scope)
            if key in known_reads:
                duplicate_reads += 1
            else:
                known_reads.add(key)

    shell_calls = shell_risk = shell_unknown = 0
    for call in calls:
        if call["name"] not in SHELL_TOOLS:
            continue
        shell_calls += 1
        command = shell_command(call["args"])
        if command is None:
            shell_unknown += 1
        elif any(pattern.search(command) for pattern in SHELL_WRITE):
            shell_risk += 1

    approval = [c["approval"] for c in calls if c["approval"] is not None]
    elapsed = [c["elapsed"] for c in calls if c["elapsed"] is not None]
    actual = [
        c["elapsed"] - c["approval"] for c in calls
        if c["elapsed"] is not None and c["approval"] is not None and c["elapsed"] >= c["approval"]
    ]
    token_totals = {"input": 0, "output": 0, "reasoning": 0, "cacheRead": 0, "cacheWrite": 0}
    token_records = 0
    for _, _, usage, _ in assistants:
        if usage is not None:
            token_records += 1
            for key in token_totals:
                token_totals[key] += usage[key]
    tokens = token_totals if token_records else None
    activity = [
        moment for call in calls for moment in (call["start"], call["result_ms"]) if moment is not None
    ] + [moment for _, moment, _, _ in assistants if moment is not None]
    end = kw["end"] if kw["end"] is not None else (max(activity) if activity else None)
    total = end - start if end is not None and start is not None and end >= start else None

    if not approval:
        unobservable.append("approval_wait")
    if not elapsed:
        unobservable.append("tool_elapsed")
    if not actual:
        unobservable.append("actual_tool_time")
    if read_unknown:
        unobservable.append("read_revision")
    if any(not c["result_ok"] for c in calls):
        unobservable.append("missing_result")
    if commits and first_commit is None:
        unobservable.append("first_commit_time")
    if total is None:
        unobservable.append("total_time")
    if start is None:
        unobservable.append("start_time")
    if tokens is None:
        unobservable.append("tokens")
    if kw["correct"] is None:
        unobservable.append("correctness")
    if shell_unknown:
        unobservable.append("shell_command")
    if any(kind == "unknown" for kind in kinds.values()):
        unobservable.append("commit_evidence")
    if reads_no_path:
        unobservable.append("read_path")
    if reads_no_scope:
        unobservable.append("read_scope")
    if kw["invalid"]:
        unobservable.append("invalid_log_lines")
    if state == "unverified":
        unobservable.append("official_ttfm")

    def timing(values):
        return {"measured_calls": len(values), "total_ms": sum(values) if values else None}

    return {
        "task": kw["task"], "variant": kw["variant"], "model": kw["model"],
        "permissions": kw["permissions"], "history": kw["history"],
        "status": status, "changed": changed, "correct": kw["correct"],
        "ttfm_ms": ttfm, "ttfm_state": state, "ttfm_reason": reason,
        "observable_ttfm_ms": observable, "calls_before_first_commit": before,
        "calls_total": len(calls), "calls_without_result": sum(not c["result_ok"] for c in calls),
        "model_rounds": len(assistants), "total_time_ms": total,
        "failure_codes": dict(sorted(codes.items())),
        "read_required": sum(n for code, n in codes.items() if code.endswith(".read_required")),
        "invalid_command": sum(n for code, n in codes.items() if code.endswith(".invalid_command")),
        "failed_apply_patch": failed_patch_calls,
        "duplicate_reads": duplicate_reads, "rereads_unknown_revision": rereads_unknown,
        "duplicate_copies": kw["duplicates"], "tokens": tokens, "token_records": token_records,
        "transactional_commits": len(commits),
        "non_transactional_writes": sum(kind == "unmanaged" for kind in kinds.values()),
        "unknown_write_evidence": sum(kind == "unknown" for kind in kinds.values()),
        "failed_writes": sum(kind in ("failed", "conflict") for kind in kinds.values()),
        "unchanged_writes": sum(kind == "unchanged" for kind in kinds.values()),
        "missing_write_results": sum(kind == "missing_result" for kind in kinds.values()),
        "shell_calls": shell_calls, "shell_write_risk_calls": shell_risk,
        "approval_wait_ms": timing(approval), "tool_elapsed_ms": timing(elapsed),
        "actual_tool_ms": timing(actual), "invalid_lines": kw["invalid"],
        "unobservable": sorted(set(unobservable)),
    }


def manifest_bool(manifest, key):
    value = manifest.get(key)
    return value if isinstance(value, bool) else None


def manifest_time(manifest, camel, snake):
    value = manifest.get(camel)
    return parse_time(manifest.get(snake) if value is None else value)


def load_manifest(directory):
    path = directory / "run.json"
    if not path.exists():
        return {}
    try:
        value = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return {}
    return value if isinstance(value, dict) else {}


def split_tasks(root, merged, manifest=None, invalid=0):
    users = sorted(merged["users"].items(), key=lambda item: (item[1] is None, item[1] or 0, item[0]))
    metadata = manifest or {}
    variant = first_str(metadata.get("variant")) or "unknown"
    base = {
        "variant": variant, "model": first_str(metadata.get("model")) or "unknown",
        "permissions": first_str(metadata.get("permissions")) or "unknown",
        "history": first_str(metadata.get("history")) or "unknown", "invalid": invalid,
    }
    tasks = []
    if not users:
        if not merged["calls"] and not merged["assistants"]:
            return []
        starts = [c["start"] for c in merged["calls"] if c["start"] is not None]
        starts += [a[1] for a in merged["assistants"] if a[1] is not None]
        tasks.append(build_task(
            **base, task=first_str(metadata.get("task")) or task_label(root, "unassigned"),
            status="unknown", changed=None, correct=None, modifies=None, official=False,
            start=min(starts) if starts else None, end=None, calls=merged["calls"],
            assistants=merged["assistants"],
            duplicates=sum(merged["duplicates"].values()), extra_unobservable=["user_boundary"],
        ))
        return tasks
    for uid, start in users:
        calls = [c for c in merged["calls"] if c["user"] == uid]
        assistants = [a for a in merged["assistants"] if a[3] == uid]
        single = manifest is not None and len(users) == 1
        label = (first_str(metadata.get("task")) or task_label(root, uid)) if single else task_label(root, uid)
        tasks.append(build_task(
            **base, task=label,
            status=(first_str(metadata.get("status")) or "unknown") if single else "unknown",
            changed=manifest_bool(metadata, "changed") if single else None,
            correct=manifest_bool(metadata, "correct") if single else None,
            modifies=manifest_bool(metadata, "modifies") if single else None,
            official=single, start=start,
            end=manifest_time(metadata, "finishedAt", "finished_at") if single else None,
            calls=calls, assistants=assistants,
            duplicates=sum(merged["duplicates"].get(c["id"], 0) for c in calls),
            extra_unobservable=[] if calls or assistants else ["empty_task"],
        ))
    unassigned_calls = [c for c in merged["calls"] if c["user"] not in merged["users"]]
    unassigned_assistants = [a for a in merged["assistants"] if a[3] not in merged["users"]]
    if unassigned_calls or unassigned_assistants:
        starts = [c["start"] for c in unassigned_calls if c["start"] is not None]
        starts += [a[1] for a in unassigned_assistants if a[1] is not None]
        tasks.append(build_task(
            **base, task=task_label(root, "unassigned"), status="unknown",
            changed=None, correct=None, modifies=None, official=False,
            start=min(starts) if starts else None, end=None,
            calls=unassigned_calls, assistants=unassigned_assistants,
            duplicates=sum(merged["duplicates"].get(c["id"], 0) for c in unassigned_calls),
            extra_unobservable=["user_boundary"],
        ))
    return tasks


def analyze_run_dir(paths, manifest):
    files = parse_sessions(paths)
    if not files:
        return []
    start = manifest_time(manifest, "startedAt", "started_at")
    end = manifest_time(manifest, "finishedAt", "finished_at")
    if start is None:
        tasks = []
        for root, group in sorted(conversation_groups(files).items()):
            merged = merge_files(group)
            invalid = sum(pf["invalid"] for pf in group)
            tasks.extend(split_tasks(root, merged, manifest, invalid))
        return tasks
    merged = merge_files(files)
    invalid = sum(pf["invalid"] for pf in files)
    calls = []
    for call in merged["calls"]:
        moment = call["start"] if call["start"] is not None else call["result_ms"]
        if moment is None or moment < start or (end is not None and moment > end):
            continue
        if end is not None and call["result_ms"] is not None and call["result_ms"] > end:
            continue
        calls.append(call)
    assistants = [
        a for a in merged["assistants"]
        if a[1] is not None and a[1] >= start and (end is None or a[1] <= end)
    ]
    root = first_str(*(pf["session"] for pf in files)) or files[0]["file_id"]
    return [build_task(
        task=first_str(manifest.get("task")) or task_label(root, start),
        variant=first_str(manifest.get("variant")) or "unknown",
        model=first_str(manifest.get("model")) or "unknown",
        permissions=first_str(manifest.get("permissions")) or "unknown",
        history=first_str(manifest.get("history")) or "unknown",
        status=first_str(manifest.get("status")) or "unknown",
        changed=manifest_bool(manifest, "changed"),
        correct=manifest_bool(manifest, "correct"),
        modifies=manifest_bool(manifest, "modifies"),
        official=True, start=start, end=end, calls=calls, assistants=assistants,
        duplicates=sum(merged["duplicates"].get(call["id"], 0) for call in calls),
        invalid=invalid,
    )]


def analyze(root):
    if root.is_file():
        session_files, run_dirs = [root], []
    else:
        session_files = sorted(root.rglob("*.jsonl"))
        run_dirs = sorted(
            {path.parent for path in root.rglob("run.json")},
            key=lambda path: len(path.parts), reverse=True,
        )
    run_files, loose = {}, []
    for path in session_files:
        owner = next((directory for directory in run_dirs if path.is_relative_to(directory)), None)
        if owner is None:
            loose.append(path)
        else:
            run_files.setdefault(owner, []).append(path)
    tasks = []
    for directory, paths in sorted(run_files.items()):
        tasks.extend(analyze_run_dir(paths, load_manifest(directory)))
    if loose:
        files = parse_sessions(loose)
        for root, group in sorted(conversation_groups(files).items()):
            tasks.extend(split_tasks(
                root, merge_files(group), None, sum(pf["invalid"] for pf in group),
            ))

    tasks.sort(key=lambda task: (task["variant"], task["task"], task["status"]))
    comparisons, mismatches = compare_tasks(tasks)
    return {"tasks": tasks, "comparisons": comparisons, "configuration_mismatches": mismatches}


def compare_tasks(tasks):
    comparisons, mismatches = [], []
    by_task = {}
    for task in tasks:
        by_task.setdefault(task["task"], []).append(task)
    for name in sorted(by_task):
        group = by_task[name]
        configs, variant_configs = {}, {}
        for task in group:
            config = (task["model"], task["permissions"], task["history"])
            configs.setdefault(config, []).append(task)
            variant_configs.setdefault(task["variant"], set()).add(config)
        if len(variant_configs) > 1 and len({tuple(sorted(keys)) for keys in variant_configs.values()}) > 1:
            mismatches.append({
                "task": name,
                "variants": {
                    variant: [list(config) for config in sorted(keys)]
                    for variant, keys in sorted(variant_configs.items())
                },
            })
        for config, items in sorted(configs.items()):
            if any(part == "unknown" for part in config):
                continue
            variants = {}
            for task in items:
                variants.setdefault(task["variant"], []).append(task)
            if len(variants) < 2:
                continue
            baseline = "baseline" if "baseline" in variants else sorted(variants)[0]
            for other in sorted(variants):
                if other == baseline:
                    continue
                left, right = variants[baseline], variants[other]
                comparisons.append({
                    "task": name, "model": config[0], "permissions": config[1], "history": config[2],
                    "baseline": baseline, "variant": other,
                    "baseline_ttfm_ms": median_tasks(left, "ttfm_ms"),
                    "variant_ttfm_ms": median_tasks(right, "ttfm_ms"),
                    "baseline_observable_ttfm_ms": median_tasks(left, "observable_ttfm_ms"),
                    "variant_observable_ttfm_ms": median_tasks(right, "observable_ttfm_ms"),
                    "baseline_calls": median_measured_calls(left),
                    "variant_calls": median_measured_calls(right),
                    "baseline_tokens": token_medians(left), "variant_tokens": token_medians(right),
                    "baseline_accuracy": accuracy(left), "variant_accuracy": accuracy(right),
                })
    return comparisons, mismatches


def median_tasks(tasks, key):
    values = [task[key] for task in tasks if task[key] is not None]
    return float(statistics.median(values)) if values else None


def median_measured_calls(tasks):
    values = [
        task["calls_before_first_commit"]
        for task in tasks
        if task["ttfm_state"] == "measured" and task["calls_before_first_commit"] is not None
    ]
    return float(statistics.median(values)) if values else None


def token_medians(tasks):
    records = [task["tokens"] for task in tasks if task["tokens"] is not None]
    result = {"samples": len(records)}
    for key in TOKEN_FIELDS:
        values = [record[key] for record in records]
        result[key] = float(statistics.median(values)) if values else None
    return result


def accuracy(tasks):
    known = [task for task in tasks if task["correct"] is not None]
    return {
        "correct": sum(task["correct"] is True for task in known),
        "known": len(known), "unknown": len(tasks) - len(known),
    }


def fmt(value):
    if value is None:
        return "n/a"
    return f"{value:.1f}" if isinstance(value, float) else str(value)


def fmt_tokens(tokens):
    if tokens is None:
        return "n/a"
    return "/".join(str(tokens[key]) for key in TOKEN_FIELDS)


def fmt_token_medians(tokens):
    if not tokens or tokens["samples"] == 0:
        return "n/a (n=0)"
    return "/".join(fmt(tokens[key]) for key in TOKEN_FIELDS) + f" (n={tokens['samples']})"


def fmt_accuracy(value):
    if value["known"] == 0:
        return f"n/a ({value['unknown']} unknown)"
    return f"{value['correct']}/{value['known']}" + (
        f" ({value['unknown']} unknown)" if value["unknown"] else ""
    )


def render(report):
    lines = [
        "# Agent harness evaluation analysis", "",
        "Reports omit prompts, commands, file bodies, error messages, raw paths, session IDs and directory names.", "",
        "## Tasks", "",
        "| Variant | Task | Status | TTFM ms | Observable first commit ms | Calls before | Rounds | Total ms | read_required | invalid_command | failed apply_patch | Duplicate reads | Tokens in/out/reason/cacheR/cacheW | Correct | Commits | Unmanaged writes | Shell write risk | Unknown writes | Approval ms (n) | Actual tool ms (n) |",
        "|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---|---|---:|---:|---:|---:|---|---|",
    ]
    for task in report["tasks"]:
        duplicate = str(task["duplicate_reads"])
        if task["rereads_unknown_revision"]:
            duplicate += f" (+{task['rereads_unknown_revision']} unknown revision)"
        ttfm = str(task["ttfm_ms"]) if task["ttfm_ms"] is not None else (
            f"n/a ({task['ttfm_reason'] or task['ttfm_state']})"
        )
        lines.append("| " + " | ".join([
            task["variant"], task["task"], task["status"], ttfm,
            fmt(task["observable_ttfm_ms"]), fmt(task["calls_before_first_commit"]),
            str(task["model_rounds"]), fmt(task["total_time_ms"]),
            str(task["read_required"]), str(task["invalid_command"]),
            str(task["failed_apply_patch"]), duplicate,
            fmt_tokens(task["tokens"]),
            "n/a" if task["correct"] is None else str(task["correct"]).lower(),
            str(task["transactional_commits"]), str(task["non_transactional_writes"]),
            str(task["shell_write_risk_calls"]), str(task["unknown_write_evidence"]),
            f"{fmt(task['approval_wait_ms']['total_ms'])} ({task['approval_wait_ms']['measured_calls']})",
            f"{fmt(task['actual_tool_ms']['total_ms'])} ({task['actual_tool_ms']['measured_calls']})",
        ]) + " |")
    lines += [
        "", "## Comparisons", "",
        "Only tasks with the same task label, model, permissions and history are compared.", "",
        "| Task | Baseline | Variant | TTFM baseline -> variant | Observable ms baseline -> variant | First-commit calls (measured) baseline -> variant | Token medians baseline -> variant (n) | Accuracy baseline -> variant |",
        "|---|---|---|---|---|---|---|---|",
    ]
    if not report["comparisons"]:
        lines.append("| n/a | n/a | n/a | n/a | n/a | n/a | n/a | n/a |")
    for row in report["comparisons"]:
        lines.append("| " + " | ".join([
            row["task"], row["baseline"], row["variant"],
            f"{fmt(row['baseline_ttfm_ms'])} -> {fmt(row['variant_ttfm_ms'])}",
            f"{fmt(row['baseline_observable_ttfm_ms'])} -> {fmt(row['variant_observable_ttfm_ms'])}",
            f"{fmt(row['baseline_calls'])} -> {fmt(row['variant_calls'])}",
            f"{fmt_token_medians(row['baseline_tokens'])} -> {fmt_token_medians(row['variant_tokens'])}",
            f"{fmt_accuracy(row['baseline_accuracy'])} -> {fmt_accuracy(row['variant_accuracy'])}",
        ]) + " |")
    if report["configuration_mismatches"]:
        lines += ["", "## Not compared: configuration differs", "", "| Task | Variants and configurations |", "|---|---|"]
        for mismatch in report["configuration_mismatches"]:
            details = "; ".join(
                f"{variant}: " + ", ".join("(" + ", ".join(config) + ")" for config in configs)
                for variant, configs in mismatch["variants"].items()
            )
            lines.append(f"| {mismatch['task']} | {details} |")
    lines += ["", "## Failure codes", "", "| Variant | Task | Codes |", "|---|---|---|"]
    rows = [
        f"| {t['variant']} | {t['task']} | " + ", ".join(f"`{code}`: {n}" for code, n in t["failure_codes"].items()) + " |"
        for t in report["tasks"] if t["failure_codes"]
    ]
    lines += rows or ["| n/a | n/a | none |"]
    lines += ["", "## Unobservable items", "", "| Item | Tasks |", "|---|---:|"]
    counts = Counter(item for task in report["tasks"] for item in task["unobservable"])
    lines += [f"| {item} | {count} |" for item, count in sorted(counts.items())] or ["| none | 0 |"]
    lines.append("")
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description="Analyze privacy-preserving Openflow native agent harness logs.")
    parser.add_argument("path", help="Run directory tree or native session folder")
    parser.add_argument("--json", action="store_true", help="Print JSON")
    args = parser.parse_args()
    root = Path(args.path)
    if not root.exists():
        raise SystemExit("input path does not exist")
    report = analyze(root)
    print(json.dumps(report, ensure_ascii=False, indent=2, sort_keys=True) if args.json else render(report))


if __name__ == "__main__":
    main()
