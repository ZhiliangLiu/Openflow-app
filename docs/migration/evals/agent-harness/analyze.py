#!/usr/bin/env python3
from __future__ import annotations

import argparse
import hashlib
import json
import math
import posixpath
import re
import statistics
from collections import Counter
from dataclasses import dataclass, field
from datetime import datetime, timezone
from pathlib import Path
from typing import Any


MUTATION_TOOLS = frozenset({
    "edit",
    "write",
    "apply_patch",
    "semantic_rename",
    "canvas_add_node",
    "canvas_update_node",
    "canvas_delete_nodes",
    "canvas_move_nodes",
    "canvas_set_viewport",
})
NON_TRANSACTIONAL_MUTATIONS = frozenset({"apply_patch"})
READ_TOOLS = frozenset({"read", "read_file"})
SHELL_TOOLS = frozenset({"bash", "sh", "shell", "exec_command", "write_stdin", "run_command"})
FAILED_STATUSES = frozenset({"failed", "aborted", "error"})
UNCHANGED_STATUSES = frozenset({"unchanged"})
CODE_RE = re.compile(
    r"\b((?:agent|app|canvas|project_model|semantic_edit|workspace|providers)\.[a-z][a-z0-9_]*)\b"
)
SHELL_WRITE_PATTERNS = (
    re.compile(r"(?<![0-9&])>{1,2}\s*(?!/dev/null\b|&\d)"),
    re.compile(r"\bsed\b[^|;&]*\s-i(?:\b|\.)"),
    re.compile(r"\bperl\b[^|;&]*\s-[a-z]*i\b"),
    re.compile(r"\b(?:tee|truncate|dd)\b"),
    re.compile(r"\b(?:cp|mv|rm|install|touch|chmod|chown|ln)\b"),
    re.compile(r"\b(?:write_text|write_bytes)\s*\("),
    re.compile(r"\bopen\s*\([^)]*['\"][wax+]"),
)


@dataclass
class Call:
    call_id: str
    name: str
    args: dict[str, Any] | None
    order: int
    start_ms: int | None = None
    result_ms: int | None = None
    result_present: bool = False
    is_error: bool = False
    details: dict[str, Any] = field(default_factory=dict)
    error_code: str | None = None
    revision: str | None = None
    tool_elapsed_ms: int | None = None
    approval_wait_ms: int | None = None
    branch_index: int = 0


@dataclass
class ParsedLog:
    source_key: str
    session_id: str | None = None
    parent_session_id: str | None = None
    first_ms: int | None = None
    last_ms: int | None = None
    calls: list[Call] = field(default_factory=list)
    assistant_messages: list[tuple[str, int | None, dict[str, int] | None]] = field(default_factory=list)
    tokens: list[tuple[str, dict[str, int]]] = field(default_factory=list)
    user_messages: list[tuple[str, int | None]] = field(default_factory=list)
    invalid_lines: int = 0


def parse_time(value: Any) -> int | None:
    if isinstance(value, bool):
        return None
    if isinstance(value, (int, float)):
        if not math.isfinite(value):
            return None
        return int(round(value))
    if not isinstance(value, str) or not value.strip():
        return None
    text = value.strip()
    if text.endswith("Z"):
        text = text[:-1] + "+00:00"
    try:
        moment = datetime.fromisoformat(text)
    except ValueError:
        return None
    if moment.tzinfo is None:
        moment = moment.replace(tzinfo=timezone.utc)
    return int(round(moment.timestamp() * 1000))


def nonneg_int(value: Any) -> int | None:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return None
    if not math.isfinite(value) or value < 0 or int(value) != value:
        return None
    return int(value)


def first_nonneg_int(*values: Any) -> int | None:
    for value in values:
        number = nonneg_int(value)
        if number is not None:
            return number
    return None


def first_str(*values: Any) -> str | None:
    for value in values:
        if isinstance(value, str) and value:
            return value
    return None


def as_dict(value: Any) -> dict[str, Any]:
    return value if isinstance(value, dict) else {}


def parse_args(value: Any) -> dict[str, Any] | None:
    if isinstance(value, dict):
        return value
    if isinstance(value, str):
        try:
            parsed = json.loads(value)
        except json.JSONDecodeError:
            return None
        return parsed if isinstance(parsed, dict) else None
    return None


def token_values(value: Any) -> dict[str, int] | None:
    if not isinstance(value, dict):
        return None
    if not any(key in value for key in ("input", "output", "reasoning", "cache", "cacheRead", "cacheWrite")):
        return None
    cache = as_dict(value.get("cache"))

    def number(*keys: str) -> int:
        for key in keys:
            number = nonneg_int(value.get(key))
            if number is not None:
                return number
        return 0

    cache_read = nonneg_int(value.get("cacheRead"))
    if cache_read is None:
        cache_read = nonneg_int(cache.get("read")) or 0
    cache_write = nonneg_int(value.get("cacheWrite"))
    if cache_write is None:
        cache_write = nonneg_int(cache.get("write")) or 0
    return {
        "input": number("input"),
        "output": number("output"),
        "reasoning": number("reasoning"),
        "cacheRead": cache_read,
        "cacheWrite": cache_write,
    }


def extract_code(details: dict[str, Any], texts: list[Any]) -> str | None:
    code = details.get("code")
    if isinstance(code, str):
        match = CODE_RE.search(code)
        if match:
            return match.group(1)
    for text in texts:
        if isinstance(text, str):
            match = CODE_RE.search(text)
            if match:
                return match.group(1)
    return None


def content_texts(content: Any) -> list[str]:
    if isinstance(content, str):
        return [content]
    if not isinstance(content, list):
        return []
    texts = []
    for part in content:
        if isinstance(part, dict):
            text = part.get("text")
            if isinstance(text, str):
                texts.append(text)
    return texts


def file_key(path: str | None) -> str | None:
    if not path:
        return None
    normalized = path.replace("\\", "/")
    while normalized.startswith("./"):
        normalized = normalized[2:]
    normalized = posixpath.normpath(normalized)
    return hashlib.sha256(normalized.encode("utf-8")).hexdigest()[:12]


def get_path(args: dict[str, Any] | None) -> str | None:
    if not args:
        return None
    for key in ("path", "filePath", "file_path", "file"):
        value = args.get(key)
        if isinstance(value, str) and value:
            return value
    return None


def read_scope(args: dict[str, Any] | None) -> tuple[int | None, int | None] | None:
    if args is None:
        return None

    def value(key: str) -> int | None:
        number = args.get(key)
        if isinstance(number, bool) or not isinstance(number, int):
            return None
        return number

    return value("offset"), value("limit")


def shell_command(args: dict[str, Any] | None) -> str | None:
    if not args:
        return None
    for key in ("command", "cmd", "input", "chars", "stdin", "data", "script"):
        value = args.get(key)
        if isinstance(value, str):
            return value
        if isinstance(value, list) and all(isinstance(part, str) for part in value):
            return " ".join(value)
    return None


def touch(log: ParsedLog, moment: int | None) -> None:
    if moment is None:
        return
    if log.first_ms is None or moment < log.first_ms:
        log.first_ms = moment
    if log.last_ms is None or moment > log.last_ms:
        log.last_ms = moment


def add_user(log: ParsedLog, message_id: str | None, moment: int | None) -> None:
    if not message_id or any(existing == message_id for existing, _ in log.user_messages):
        return
    log.user_messages.append((message_id, moment))


def apply_result(call: Call, result: dict[str, Any]) -> None:
    if call.name == "unknown" and isinstance(result.get("name"), str) and result["name"]:
        call.name = result["name"]
    call.result_present = True
    call.result_ms = result.get("ts")
    call.is_error = bool(result.get("is_error"))
    call.details = result.get("details") or {}
    call.error_code = result.get("code")
    call.revision = result.get("revision")
    call.tool_elapsed_ms = result.get("elapsed")
    call.approval_wait_ms = result.get("approval")
    if call.start_ms is None and call.result_ms is not None and call.tool_elapsed_ms is not None:
        call.start_ms = call.result_ms - call.tool_elapsed_ms


def parse_native(objects: list[dict[str, Any]], source_key: str, log: ParsedLog) -> ParsedLog:
    calls: dict[str, Call] = {}
    order: list[Call] = []
    results: dict[str, dict[str, Any]] = {}
    for index, obj in enumerate(objects):
        if obj.get("format") == "openflow-session":
            session_id = obj.get("id")
            if isinstance(session_id, str):
                log.session_id = session_id
            parent = first_str(
                obj.get("parentSession"),
                obj.get("parent_session"),
                obj.get("forkedFrom"),
            )
            if parent:
                log.parent_session_id = parent
            continue
        moment = parse_time(obj.get("timestamp"))
        touch(log, moment)
        custom = obj.get("customType")
        if custom == "forked_from":
            data = as_dict(obj.get("data"))
            parent = first_str(data.get("session"), data.get("parentSession"))
            if parent:
                log.parent_session_id = parent
        elif custom == "openflowUserMessage":
            data = as_dict(obj.get("data"))
            add_user(log, first_str(data.get("messageId"), obj.get("id")), moment)
        item = obj.get("item")
        if not isinstance(item, dict):
            continue
        role = item.get("role")
        if role == "user":
            add_user(log, first_str(item.get("id"), obj.get("id")), moment)
        elif role == "assistant":
            message_id = first_str(obj.get("id"), item.get("id")) or f"{source_key}-assistant-{index}"
            log.assistant_messages.append((message_id, moment, token_values(item.get("usage"))))
            content = item.get("content")
            if isinstance(content, list):
                for part in content:
                    if not isinstance(part, dict) or part.get("type") != "toolCall":
                        continue
                    call_id = first_str(part.get("id")) or f"{source_key}-call-{index}-{len(order)}"
                    name = first_str(part.get("name")) or "unknown"
                    if call_id in calls:
                        continue
                    call = Call(
                        call_id=call_id,
                        name=name,
                        args=parse_args(part.get("arguments")),
                        order=len(order),
                        start_ms=moment,
                    )
                    calls[call_id] = call
                    order.append(call)
        elif role == "toolResult":
            call_id = first_str(
                item.get("toolCallId"),
                item.get("tool_call_id"),
                item.get("toolCallID"),
            )
            if not call_id:
                continue
            details = as_dict(item.get("details"))
            is_error = item.get("isError") is True or details.get("openflowInterrupted") is True
            if isinstance(details.get("status"), str) and details["status"] in ("failed", "conflict"):
                is_error = True
            texts = [item.get("errorMessage"), *content_texts(item.get("content"))]
            code = extract_code(details, texts if is_error else [])
            revision = first_str(details.get("revision"), item.get("revision"))
            results[call_id] = {
                "name": first_str(item.get("toolName")),
                "ts": moment,
                "is_error": is_error,
                "details": details,
                "code": code,
                "revision": revision,
                "elapsed": first_nonneg_int(
                    item.get("toolElapsedMs"),
                    obj.get("toolElapsedMs"),
                    details.get("toolElapsedMs"),
                ),
                "approval": first_nonneg_int(
                    item.get("approvalWaitMs"),
                    obj.get("approvalWaitMs"),
                    details.get("approvalWaitMs"),
                ),
            }
    for call_id, result in results.items():
        call = calls.get(call_id)
        if call is None:
            call = Call(
                call_id=call_id,
                name=result.get("name") or "unknown",
                args=None,
                order=len(order),
                start_ms=None,
            )
            calls[call_id] = call
            order.append(call)
        apply_result(call, result)
    log.calls = order
    return log


def add_round(log: ParsedLog, message_id: str, moment: int | None, seen: set[str]) -> None:
    if message_id not in seen:
        seen.add(message_id)
        log.assistant_messages.append((message_id, moment, None))


def parse_opencode(objects: list[dict[str, Any]], source_key: str, log: ParsedLog) -> ParsedLog:
    rounds: set[str] = set()
    for index, obj in enumerate(objects):
        moment = parse_time(obj.get("timestamp"))
        touch(log, moment)
        event_type = obj.get("type")
        part = as_dict(obj.get("part"))
        if event_type in ("text", "step_start", "reasoning", "step_finish"):
            message_id = first_str(part.get("messageID"), part.get("messageId"), obj.get("messageID"))
            if message_id:
                add_round(log, message_id, moment, rounds)
            elif event_type == "step_finish":
                add_round(log, f"{source_key}-step-round-{index}", moment, rounds)
            if event_type == "step_finish":
                usage = token_values(part.get("tokens"))
                if usage is not None:
                    token_key = first_str(
                        part.get("id"),
                        message_id,
                    ) or f"{source_key}-step-{index}"
                    log.tokens.append((token_key, usage))
        elif event_type == "tool_use":
            message_id = first_str(part.get("messageID"), part.get("messageId"), obj.get("messageID"))
            if message_id:
                add_round(log, message_id, moment, rounds)
            else:
                add_round(log, f"{source_key}-tool-round-{index}", moment, rounds)
            state = as_dict(part.get("state"))
            input_value = state.get("input") if "input" in state else part.get("input")
            args = parse_args(input_value)
            time_value = as_dict(state.get("time"))
            start = parse_time(time_value.get("start"))
            end = parse_time(time_value.get("end"))
            touch(log, start)
            touch(log, end)
            status = state.get("status")
            is_error = status in ("error", "failed") or state.get("isError") is True
            has_result = status in ("completed", "error", "failed") or end is not None or "output" in state
            result_moment = end if end is not None else (moment if has_result else None)
            if start is None and "time" not in state and has_result:
                start = moment
            metadata = as_dict(state.get("metadata"))
            details = {**metadata, **as_dict(state.get("details"))}
            texts = [state.get("error"), state.get("output"), *content_texts(metadata.get("content"))]
            code = extract_code(details, texts if is_error else [])
            elapsed = first_nonneg_int(
                state.get("toolElapsedMs"),
                part.get("toolElapsedMs"),
                obj.get("toolElapsedMs"),
            )
            if elapsed is None and start is not None and end is not None and end >= start:
                elapsed = end - start
            approval = first_nonneg_int(
                state.get("approvalWaitMs"),
                part.get("approvalWaitMs"),
                obj.get("approvalWaitMs"),
                metadata.get("approvalWaitMs"),
            )
            call = Call(
                call_id=first_str(part.get("id"), part.get("callID"), part.get("toolCallId"))
                or f"{source_key}-call-{index}",
                name=first_str(part.get("tool"), part.get("name")) or "unknown",
                args=args,
                order=index,
                start_ms=start,
                result_ms=result_moment,
                result_present=has_result,
                is_error=is_error,
                details=details,
                error_code=code,
                revision=first_str(details.get("revision"), state.get("revision"), metadata.get("revision")),
                tool_elapsed_ms=elapsed,
                approval_wait_ms=approval,
            )
            log.calls.append(call)
    return log


def parse_log(path: Path, source_key: str) -> ParsedLog:
    log = ParsedLog(source_key=source_key)
    try:
        lines = path.read_text(encoding="utf-8", errors="replace").splitlines()
    except OSError:
        log.invalid_lines += 1
        return log
    objects: list[dict[str, Any]] = []
    for line in lines:
        if not line.strip():
            continue
        try:
            value = json.loads(line)
        except json.JSONDecodeError:
            log.invalid_lines += 1
            continue
        if isinstance(value, dict):
            objects.append(value)
        else:
            log.invalid_lines += 1
    native = any(obj.get("format") == "openflow-session" for obj in objects)
    if native:
        return parse_native(objects, source_key, log)
    return parse_opencode(objects, source_key, log)


def load_manifest(directory: Path) -> dict[str, Any]:
    path = directory / "run.json"
    if not path.exists():
        return {}
    try:
        value = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return {}
    return value if isinstance(value, dict) else {}


def order_branches(logs: list[ParsedLog]) -> list[ParsedLog]:
    keys = {}
    for index, log in enumerate(logs):
        keys[id(log)] = log.session_id or log.source_key or f"branch-{index}"
    parent_key = {}
    for log in logs:
        parent_key[id(log)] = log.parent_session_id if log.parent_session_id in keys.values() else None
    ordered: list[ParsedLog] = []
    remaining = sorted(
        logs,
        key=lambda log: (
            log.first_ms is None,
            log.first_ms or 0,
            log.source_key,
        ),
    )
    placed: set[str] = set()
    while remaining:
        progressed = False
        for log in list(remaining):
            parent = parent_key[id(log)]
            if parent is None or parent in placed:
                ordered.append(log)
                placed.add(keys[id(log)])
                remaining.remove(log)
                progressed = True
        if not progressed:
            ordered.extend(remaining)
            break
    return ordered


def is_commit(call: Call) -> bool:
    if call.name not in MUTATION_TOOLS:
        return False
    if not call.result_present or call.is_error:
        return False
    status = call.details.get("status")
    if isinstance(status, str) and status not in ("committed", "ok", "success"):
        return False
    if isinstance(call.details.get("published"), list) and not call.details["published"]:
        return False
    return True


def commit_time(call: Call) -> int | None:
    if call.result_ms is not None:
        return call.result_ms
    if call.start_ms is not None and call.tool_elapsed_ms is not None:
        return call.start_ms + call.tool_elapsed_ms
    return None


def empty_tokens() -> dict[str, int]:
    return {"input": 0, "output": 0, "reasoning": 0, "cacheRead": 0, "cacheWrite": 0}


def earliest_commit(calls: list[Call]) -> tuple[Call | None, int | None]:
    best = None
    best_ms = None
    for call in calls:
        if not is_commit(call):
            continue
        moment = commit_time(call)
        if moment is None:
            continue
        if best is None or (moment, call.branch_index, call.order) < (
            best_ms,
            best.branch_index,
            best.order,
        ):
            best = call
            best_ms = moment
    return best, best_ms


def ttfm_decision(
    calls: list[Call],
    status: str,
    modifies: bool | None,
    changed: bool | None,
    start_ms: int | None,
) -> tuple[int | None, str | None, Call | None, bool]:
    commits = [call for call in calls if is_commit(call)]
    best, best_ms = earliest_commit(commits)
    if status in FAILED_STATUSES:
        return None, "failed", best, bool(commits)
    if modifies is False:
        return None, "non_modification", best, bool(commits)
    if status in UNCHANGED_STATUSES or changed is False:
        return None, "unchanged", best, bool(commits)
    if status != "completed":
        return None, "run_status_unobservable", best, bool(commits)
    if not commits:
        return None, "no_transactional_commit", best, False
    if start_ms is None:
        return None, "start_time_unobservable", best, True
    if best_ms is None:
        return None, "first_commit_time_unobservable", best, True
    if best_ms < start_ms:
        return None, "clock_skew", best, True
    return best_ms - start_ms, None, best, True


def analyze_run(directory: Path) -> dict[str, Any]:
    manifest = load_manifest(directory)
    files = sorted(directory.rglob("*.jsonl"))
    logs = [parse_log(path, file_key(path.as_posix()) or path.name) for path in files]
    ordered = order_branches(logs)

    task = first_str(manifest.get("task")) or directory.name
    variant = first_str(manifest.get("variant")) or directory.parent.name
    model = first_str(manifest.get("model")) or "unknown"
    permissions = first_str(manifest.get("permissions")) or "unknown"
    history = first_str(manifest.get("history")) or "unknown"
    status = first_str(manifest.get("status")) or "unreported"
    changed = manifest.get("changed") if isinstance(manifest.get("changed"), bool) else None
    correct = manifest.get("correct") if isinstance(manifest.get("correct"), bool) else None
    modifies = manifest.get("modifies") if isinstance(manifest.get("modifies"), bool) else None
    started_value = manifest.get("startedAt")
    if started_value is None:
        started_value = manifest.get("started_at")
    finished_value = manifest.get("finishedAt")
    if finished_value is None:
        finished_value = manifest.get("finished_at")
    manifest_start = parse_time(started_value)
    manifest_end = parse_time(finished_value)

    seen_calls: dict[str, Call] = {}
    calls: list[Call] = []
    duplicate_copies = 0
    earlier_users: set[str] = set()
    branches = []
    seen_rounds: set[str] = set()
    seen_tokens: set[str] = set()
    rounds: list[str] = []
    token_totals = empty_tokens()
    token_records = 0
    branch_new_rounds: dict[int, int] = {}
    branch_assigned_calls: dict[int, list[Call]] = {}

    for index, log in enumerate(ordered):
        label = f"b{index + 1}"
        for call in log.calls:
            if call.call_id in seen_calls:
                duplicate_copies += 1
                continue
            call.branch_index = index
            seen_calls[call.call_id] = call
            calls.append(call)
            branch_assigned_calls.setdefault(index, []).append(call)
        for message_id, _, usage in log.assistant_messages:
            if message_id in seen_rounds:
                continue
            seen_rounds.add(message_id)
            rounds.append(message_id)
            branch_new_rounds[index] = branch_new_rounds.get(index, 0) + 1
            if usage is not None:
                log.tokens.append((message_id, usage))
        for token_key, usage in log.tokens:
            if token_key in seen_tokens:
                continue
            seen_tokens.add(token_key)
            token_records += 1
            for key in token_totals:
                token_totals[key] += usage.get(key, 0)
        branch_users = []
        new_users = []
        for message_id, moment in log.user_messages:
            branch_users.append((message_id, moment))
            if message_id not in earlier_users:
                new_users.append((message_id, moment))
        parent_label = None
        if log.parent_session_id:
            for other_index, other in enumerate(ordered[:index]):
                if other.session_id == log.parent_session_id:
                    parent_label = f"b{other_index + 1}"
                    break
        follow_up_ts = min(
            (moment for _, moment in new_users if moment is not None),
            default=None,
        )
        assigned = branch_assigned_calls.get(index, [])
        follow_up_calls = None
        if index > 0:
            if new_users:
                follow_up_calls = sum(
                    1
                    for call in assigned
                    if follow_up_ts is not None
                    and call.start_ms is not None
                    and call.start_ms >= follow_up_ts
                )
            else:
                follow_up_calls = 0
        branch_start = min(
            (moment for _, moment in new_users if moment is not None),
            default=None,
        )
        if branch_start is None and index == 0:
            branch_start = manifest_start
        branch_ttfm, branch_exclusion, branch_commit, _ = ttfm_decision(
            assigned, status, modifies, changed, branch_start
        )
        assigned_sorted = sorted(
            assigned,
            key=lambda call: (call.start_ms is None, call.start_ms or 0, call.order),
        )
        branch_calls_before = None
        if branch_commit is not None:
            branch_calls_before = next(
                position for position, call in enumerate(assigned_sorted) if call is branch_commit
            )
        branches.append({
            "branch": label,
            "fork_of": parent_label,
            "calls": len(assigned),
            "model_rounds": branch_new_rounds.get(index, 0),
            "user_messages": len(branch_users),
            "new_user_messages": len(new_users),
            "follow_up_calls": follow_up_calls,
            "ttfm_ms": branch_ttfm,
            "ttfm_excluded": branch_exclusion,
            "calls_before_first_commit": branch_calls_before,
        })
        earlier_users.update(message_id for message_id, _ in new_users)

    calls.sort(key=lambda call: (
        call.start_ms is None,
        call.start_ms or 0,
        call.branch_index,
        call.order,
    ))
    all_timestamps = []
    for log in ordered:
        all_timestamps.extend(moment for moment in (log.first_ms, log.last_ms) if moment is not None)

    user_times = [
        moment
        for log in ordered
        for _, moment in log.user_messages
        if moment is not None
    ]
    start_ms = min(user_times) if user_times else manifest_start
    if start_ms is None and all_timestamps:
        start_ms = min(all_timestamps)
    end_ms = manifest_end if manifest_end is not None else (max(all_timestamps) if all_timestamps else None)
    total_time_ms = end_ms - start_ms if end_ms is not None and start_ms is not None and end_ms >= start_ms else None

    failure_codes = Counter(call.error_code for call in calls if call.error_code)
    missing_results = sum(1 for call in calls if not call.result_present)

    ttfm_ms, ttfm_excluded, first_commit, has_commit = ttfm_decision(
        calls, status, modifies, changed, start_ms
    )
    first_commit_time_unobservable = has_commit and first_commit is None
    calls_before_first_commit = None
    if first_commit is not None:
        calls_before_first_commit = next(
            index for index, call in enumerate(calls) if call is first_commit
        )

    seen_known_reads: set[tuple[str, str, tuple[int | None, int | None]]] = set()
    seen_unknown_reads: set[tuple[str, tuple[int | None, int | None]]] = set()
    duplicate_reads = 0
    rereads_unknown_revision = 0
    read_revision_unknown = False
    reads_without_path = 0
    reads_without_scope = 0
    for call in calls:
        if call.name not in READ_TOOLS:
            continue
        if not call.result_present or call.is_error:
            continue
        if call.args is None:
            reads_without_scope += 1
            continue
        path = get_path(call.args) or first_str(call.details.get("path"))
        if not path:
            reads_without_path += 1
            continue
        fingerprint = file_key(path)
        if fingerprint is None:
            reads_without_path += 1
            continue
        scope = read_scope(call.args)
        if scope is None:
            reads_without_scope += 1
            continue
        revision = call.revision
        if revision is None:
            read_revision_unknown = True
            unknown_key = (fingerprint, scope)
            if unknown_key in seen_unknown_reads:
                rereads_unknown_revision += 1
            else:
                seen_unknown_reads.add(unknown_key)
        else:
            known_key = (fingerprint, revision, scope)
            if known_key in seen_known_reads:
                duplicate_reads += 1
            else:
                seen_known_reads.add(known_key)

    shell_calls = 0
    shell_write_calls = 0
    shell_command_unobservable = 0
    for call in calls:
        if call.name not in SHELL_TOOLS:
            continue
        shell_calls += 1
        command = shell_command(call.args)
        if command is None:
            shell_command_unobservable += 1
            continue
        if any(pattern.search(command) for pattern in SHELL_WRITE_PATTERNS):
            shell_write_calls += 1
    non_transactional_writes = shell_write_calls + sum(
        1 for call in calls if call.name in NON_TRANSACTIONAL_MUTATIONS
    )

    measured_approval = [call.approval_wait_ms for call in calls if call.approval_wait_ms is not None]
    measured_elapsed = [call.tool_elapsed_ms for call in calls if call.tool_elapsed_ms is not None]
    actual_tool = [
        call.tool_elapsed_ms - call.approval_wait_ms
        for call in calls
        if call.tool_elapsed_ms is not None
        and call.approval_wait_ms is not None
        and call.tool_elapsed_ms >= call.approval_wait_ms
    ]

    unobservable = []
    if measured_approval:
        approval_summary = {
            "measured_calls": len(measured_approval),
            "total_ms": sum(measured_approval),
            "max_ms": max(measured_approval),
        }
    else:
        approval_summary = {"measured_calls": 0, "total_ms": None, "max_ms": None}
        unobservable.append("approval_wait")
    if measured_elapsed:
        elapsed_summary = {
            "measured_calls": len(measured_elapsed),
            "total_ms": sum(measured_elapsed),
            "max_ms": max(measured_elapsed),
        }
    else:
        elapsed_summary = {"measured_calls": 0, "total_ms": None, "max_ms": None}
        unobservable.append("tool_elapsed")
    if actual_tool:
        actual_summary = {
            "measured_calls": len(actual_tool),
            "total_ms": sum(actual_tool),
            "max_ms": max(actual_tool),
        }
    else:
        actual_summary = {"measured_calls": 0, "total_ms": None, "max_ms": None}
        unobservable.append("actual_tool_time")
    if read_revision_unknown:
        unobservable.append("read_revision")
    if missing_results:
        unobservable.append("missing_tool_result")
    if first_commit_time_unobservable:
        unobservable.append("first_commit_time")
    if total_time_ms is None:
        unobservable.append("total_time")
    if token_records == 0:
        unobservable.append("tokens")
    if correct is None:
        unobservable.append("correctness")
    if shell_command_unobservable:
        unobservable.append("shell_command")
    if status == "unreported":
        unobservable.append("run_status")
    if reads_without_path:
        unobservable.append("read_path")
    if reads_without_scope:
        unobservable.append("read_scope")
    invalid_line_count = sum(log.invalid_lines for log in logs)
    if invalid_line_count:
        unobservable.append("invalid_log_lines")

    return {
        "task": task,
        "variant": variant,
        "model": model,
        "permissions": permissions,
        "history": history,
        "status": status,
        "changed": changed,
        "correct": correct,
        "metrics": {
            "ttfm_ms": ttfm_ms,
            "ttfm_excluded": ttfm_excluded,
            "calls_before_first_commit": calls_before_first_commit,
            "calls_total": len(calls),
            "model_rounds": len(rounds),
            "total_time_ms": total_time_ms,
            "failure_codes": dict(sorted(failure_codes.items())),
            "read_required": sum(
                count for code, count in failure_codes.items()
                if code.endswith(".read_required")
            ),
            "invalid_command": sum(
                count for code, count in failure_codes.items()
                if code.endswith(".invalid_command")
            ),
            "duplicate_reads": duplicate_reads,
            "rereads_unknown_revision": rereads_unknown_revision,
            "tokens": token_totals if token_records else None,
            "token_records": token_records,
            "correct": correct,
            "non_transactional_writes": non_transactional_writes,
            "shell_calls": shell_calls,
            "shell_write_calls": shell_write_calls,
            "missing_results": missing_results,
            "duplicate_copies": duplicate_copies,
            "approval_wait_ms": approval_summary,
            "tool_elapsed_ms": elapsed_summary,
            "actual_tool_ms": actual_summary,
            "invalid_lines": invalid_line_count,
            "branches": branches,
            "unobservable": sorted(set(unobservable)),
        },
    }


def median_or_none(values: list[int | float]) -> float | None:
    return float(statistics.median(values)) if values else None


def summarize_variant(runs: list[dict[str, Any]]) -> dict[str, Any]:
    eligible = [run for run in runs if run["metrics"]["ttfm_ms"] is not None]
    correct_known = [run for run in runs if run["correct"] is not None]
    token_runs = [run for run in runs if run["metrics"]["tokens"] is not None]
    tokens = empty_tokens()
    for run in token_runs:
        for key in tokens:
            tokens[key] += run["metrics"]["tokens"][key]
    return {
        "runs": len(runs),
        "tasks": sorted({run["task"] for run in runs}),
        "ttfm_ms": median_or_none([run["metrics"]["ttfm_ms"] for run in eligible]),
        "ttfm_eligible": len(eligible),
        "calls_before_first_commit": median_or_none([
            run["metrics"]["calls_before_first_commit"]
            for run in runs
            if run["metrics"]["calls_before_first_commit"] is not None
        ]),
        "model_rounds": median_or_none([run["metrics"]["model_rounds"] for run in runs]),
        "total_time_ms": median_or_none([
            run["metrics"]["total_time_ms"]
            for run in runs
            if run["metrics"]["total_time_ms"] is not None
        ]),
        "tokens": tokens if token_runs else None,
        "accuracy": {
            "correct": sum(1 for run in correct_known if run["correct"] is True),
            "known": len(correct_known),
            "unknown": len(runs) - len(correct_known),
        },
        "ttfm_excluded": dict(sorted(Counter(
            run["metrics"]["ttfm_excluded"]
            for run in runs
            if run["metrics"]["ttfm_excluded"]
        ).items())),
        "failure_codes": dict(sorted(sum(
            (Counter(run["metrics"]["failure_codes"]) for run in runs),
            Counter(),
        ).items())),
        "duplicate_reads": sum(run["metrics"]["duplicate_reads"] for run in runs),
        "rereads_unknown_revision": sum(run["metrics"]["rereads_unknown_revision"] for run in runs),
        "missing_results": sum(run["metrics"]["missing_results"] for run in runs),
        "duplicate_copies": sum(run["metrics"]["duplicate_copies"] for run in runs),
        "non_transactional_writes": sum(run["metrics"]["non_transactional_writes"] for run in runs),
        "shell_write_calls": sum(run["metrics"]["shell_write_calls"] for run in runs),
        "approval_measured_calls": sum(run["metrics"]["approval_wait_ms"]["measured_calls"] for run in runs),
        "actual_tool_measured_calls": sum(run["metrics"]["actual_tool_ms"]["measured_calls"] for run in runs),
        "unobservable": dict(sorted(Counter(
            item for run in runs for item in run["metrics"]["unobservable"]
        ).items())),
    }


def format_number(value: float | int | None) -> str:
    if value is None:
        return "n/a"
    if isinstance(value, float):
        return f"{value:.1f}"
    return str(value)


def format_tokens(tokens: dict[str, int] | None) -> str:
    if tokens is None:
        return "n/a"
    return (
        f"{tokens['input']}/{tokens['output']}/{tokens['reasoning']}/"
        f"{tokens['cacheRead']}/{tokens['cacheWrite']}"
    )


def format_accuracy(accuracy: dict[str, int]) -> str:
    if accuracy["known"] == 0:
        return f"n/a ({accuracy['unknown']} unknown)"
    text = f"{accuracy['correct']}/{accuracy['known']}"
    if accuracy["unknown"]:
        text += f" ({accuracy['unknown']} unknown)"
    return text


def build_comparisons(runs: list[dict[str, Any]]) -> tuple[list[dict[str, Any]], list[dict[str, Any]]]:
    comparisons = []
    mismatches = []
    tasks: dict[str, list[dict[str, Any]]] = {}
    for run in runs:
        tasks.setdefault(run["task"], []).append(run)
    for task in sorted(tasks):
        task_runs = tasks[task]
        configs: dict[tuple[str, str, str], list[dict[str, Any]]] = {}
        variant_configs: dict[str, set[tuple[str, str, str]]] = {}
        for run in task_runs:
            config = (run["model"], run["permissions"], run["history"])
            configs.setdefault(config, []).append(run)
            variant_configs.setdefault(run["variant"], set()).add(config)
        if len(variant_configs) > 1 and len({tuple(sorted(value)) for value in variant_configs.values()}) > 1:
            mismatches.append({
                "task": task,
                "variants": {
                    variant: [list(config) for config in sorted(values)]
                    for variant, values in sorted(variant_configs.items())
                },
            })
        for config, group in sorted(configs.items()):
            variants: dict[str, list[dict[str, Any]]] = {}
            for run in group:
                variants.setdefault(run["variant"], []).append(run)
            if len(variants) < 2:
                continue
            baseline_name = "baseline" if "baseline" in variants else sorted(variants)[0]
            baseline = summarize_variant(variants[baseline_name])
            for other_name in sorted(variants):
                if other_name == baseline_name:
                    continue
                other = summarize_variant(variants[other_name])
                comparisons.append({
                    "task": task,
                    "model": config[0],
                    "permissions": config[1],
                    "history": config[2],
                    "baseline": baseline_name,
                    "variant": other_name,
                    "baseline_ttfm_ms": baseline["ttfm_ms"],
                    "variant_ttfm_ms": other["ttfm_ms"],
                    "baseline_calls": baseline["calls_before_first_commit"],
                    "variant_calls": other["calls_before_first_commit"],
                    "baseline_tokens": baseline["tokens"],
                    "variant_tokens": other["tokens"],
                    "baseline_accuracy": baseline["accuracy"],
                    "variant_accuracy": other["accuracy"],
                })
    return comparisons, mismatches


def analyze(root: Path) -> dict[str, Any]:
    task_dirs = sorted({path.parent for path in root.rglob("run.json")})
    if not task_dirs:
        task_dirs = sorted({path.parent for path in root.rglob("*.jsonl")})
    runs = [analyze_run(directory) for directory in task_dirs]
    runs.sort(key=lambda run: (run["variant"], run["task"], run["status"]))
    variants: dict[str, list[dict[str, Any]]] = {}
    for run in runs:
        variants.setdefault(run["variant"], []).append(run)
    comparisons, mismatches = build_comparisons(runs)
    return {
        "runs": runs,
        "variants": {
            name: summarize_variant(group)
            for name, group in sorted(variants.items())
        },
        "comparisons": comparisons,
        "configuration_mismatches": mismatches,
    }


def render_markdown(report: dict[str, Any]) -> str:
    lines = [
        "# Agent harness evaluation analysis",
        "",
        "Raw commands, file bodies, error messages and paths are not reported. "
        "File paths are compared only through SHA-256 fingerprints.",
        "",
        "## Runs",
        "",
        "| Variant | Task | Status | TTFM ms | Calls before first commit | Rounds | Total ms | read_required | invalid_command | Duplicate reads | Missing results | Tokens in/out/reason/cacheR/cacheW | Correct | Non-transactional writes | Approval ms (n) | Actual tool ms (n) |",
        "|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---|---|",
    ]
    for run in report["runs"]:
        metrics = run["metrics"]
        approval = metrics["approval_wait_ms"]
        actual = metrics["actual_tool_ms"]
        ttfm = metrics["ttfm_ms"]
        ttfm_text = format_number(ttfm)
        if ttfm is None and metrics["ttfm_excluded"]:
            ttfm_text = f"n/a ({metrics['ttfm_excluded']})"
        lines.append(
            "| "
            + " | ".join([
                run["variant"],
                run["task"],
                run["status"],
                ttfm_text,
                format_number(metrics["calls_before_first_commit"]),
                format_number(metrics["model_rounds"]),
                format_number(metrics["total_time_ms"]),
                str(metrics["read_required"]),
                str(metrics["invalid_command"]),
                str(metrics["duplicate_reads"])
                + (
                    f" (+{metrics['rereads_unknown_revision']} unknown revision)"
                    if metrics["rereads_unknown_revision"]
                    else ""
                ),
                str(metrics["missing_results"]),
                format_tokens(metrics["tokens"]),
                "n/a" if run["correct"] is None else str(run["correct"]).lower(),
                str(metrics["non_transactional_writes"]),
                f"{format_number(approval['total_ms'])} ({approval['measured_calls']})",
                f"{format_number(actual['total_ms'])} ({actual['measured_calls']})",
            ])
            + " |"
        )
    lines.extend([
        "",
        "## Fork branches",
        "",
        "| Variant | Task | Branch | Fork of | Calls | Model rounds | TTFM ms | Calls before first commit | User messages | New user messages | Follow-up calls |",
        "|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|",
    ])
    for run in report["runs"]:
        for branch in run["metrics"]["branches"]:
            branch_ttfm = branch["ttfm_ms"]
            branch_ttfm_text = format_number(branch_ttfm)
            if branch_ttfm is None and branch["ttfm_excluded"]:
                branch_ttfm_text = f"n/a ({branch['ttfm_excluded']})"
            lines.append(
                "| "
                + " | ".join([
                    run["variant"],
                    run["task"],
                    branch["branch"],
                    branch["fork_of"] or "none",
                    str(branch["calls"]),
                    str(branch["model_rounds"]),
                    branch_ttfm_text,
                    format_number(branch["calls_before_first_commit"]),
                    str(branch["user_messages"]),
                    str(branch["new_user_messages"]),
                    "n/a" if branch["follow_up_calls"] is None else str(branch["follow_up_calls"]),
                ])
                + " |"
            )
    lines.extend([
        "",
        "## Variant summaries",
        "",
        "| Variant | Runs | Tasks | TTFM ms | TTFM eligible | Calls before | Rounds | Total ms | Tokens in/out/reason/cacheR/cacheW | Accuracy | Duplicate reads | Non-transactional writes |",
        "|---|---:|---|---:|---:|---:|---:|---:|---|---|---:|---:|",
    ])
    for name, summary in report["variants"].items():
        lines.append(
            "| "
            + " | ".join([
                name,
                str(summary["runs"]),
                ", ".join(summary["tasks"]),
                format_number(summary["ttfm_ms"]),
                str(summary["ttfm_eligible"]),
                format_number(summary["calls_before_first_commit"]),
                format_number(summary["model_rounds"]),
                format_number(summary["total_time_ms"]),
                format_tokens(summary["tokens"]),
                format_accuracy(summary["accuracy"]),
                str(summary["duplicate_reads"]),
                str(summary["non_transactional_writes"]),
            ])
            + " |"
        )
    lines.extend([
        "",
        "## Comparisons",
        "",
        "Only runs with the same task, model, permissions and history are compared.",
        "",
        "| Task | Baseline | Variant | Model | Permissions | History | TTFM ms baseline -> variant | Calls baseline -> variant | Tokens baseline -> variant | Accuracy baseline -> variant |",
        "|---|---|---|---|---|---|---|---|---|---|",
    ])
    if not report["comparisons"]:
        lines.append("| n/a | n/a | n/a | n/a | n/a | n/a | n/a | n/a | n/a | n/a |")
    for row in report["comparisons"]:
        lines.append(
            "| "
            + " | ".join([
                row["task"],
                row["baseline"],
                row["variant"],
                row["model"],
                row["permissions"],
                row["history"],
                f"{format_number(row['baseline_ttfm_ms'])} -> {format_number(row['variant_ttfm_ms'])}",
                f"{format_number(row['baseline_calls'])} -> {format_number(row['variant_calls'])}",
                f"{format_tokens(row['baseline_tokens'])} -> {format_tokens(row['variant_tokens'])}",
                f"{format_accuracy(row['baseline_accuracy'])} -> {format_accuracy(row['variant_accuracy'])}",
            ])
            + " |"
        )
    if report["configuration_mismatches"]:
        lines.extend([
            "",
            "## Not compared: configuration differs",
            "",
            "| Task | Variants and configurations (model, permissions, history) |",
            "|---|---|",
        ])
        for mismatch in report["configuration_mismatches"]:
            details = "; ".join(
                f"{variant}: " + ", ".join(
                    "(" + ", ".join(config) + ")" for config in configs
                )
                for variant, configs in mismatch["variants"].items()
            )
            lines.append(f"| {mismatch['task']} | {details} |")
    lines.extend([
        "",
        "## Failure codes",
        "",
        "| Variant | Codes |",
        "|---|---|",
    ])
    for name, summary in report["variants"].items():
        codes = ", ".join(f"`{code}`: {count}" for code, count in summary["failure_codes"].items()) or "none"
        lines.append(f"| {name} | {codes} |")
    lines.extend([
        "",
        "## Unobservable items",
        "",
        "| Variant | Item | Runs |",
        "|---|---|---:|",
    ])
    for name, summary in report["variants"].items():
        if not summary["unobservable"]:
            lines.append(f"| {name} | none | 0 |")
        for item, count in summary["unobservable"].items():
            lines.append(f"| {name} | {item} | {count} |")
    lines.append("")
    return "\n".join(lines)


def main() -> None:
    parser = argparse.ArgumentParser(
        description="Analyze privacy-preserving agent harness evaluation logs."
    )
    parser.add_argument("runs", help="Directory containing per-task run.json and JSONL logs")
    parser.add_argument("--json", action="store_true", help="Print the analysis as JSON")
    args = parser.parse_args()
    root = Path(args.runs)
    if not root.is_dir():
        raise SystemExit("runs path is not a directory")
    report = analyze(root)
    if args.json:
        print(json.dumps(report, ensure_ascii=False, indent=2, sort_keys=True))
    else:
        print(render_markdown(report))


if __name__ == "__main__":
    main()
