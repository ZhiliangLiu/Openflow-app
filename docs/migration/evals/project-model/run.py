import argparse
import base64
import datetime
import contextlib
import fcntl
import hashlib
import itertools
import json
import os
from pathlib import Path
import selectors
import shutil
import signal
import subprocess
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor, as_completed
from threading import Event

ROOT = Path(__file__).resolve().parent
REPO = ROOT.parents[3]
MODEL = "vibe-agent/deepseek-v4-1-flash-1017"
FORMATS = ("xml", "md", "toml")
PLUGIN = "opencode-vibe-agent@0.4.2"
TRIALS = 3
RETRIES = 3
TIMEOUT = 240
ALLOWANCE_NOTICES = (
    b"you're out of vibe allowance",
    b"your vibe allowance is used up",
    b"the vibe allowance on this account is used up",
)
ALLOWANCE_OVERLAP = max(map(len, ALLOWANCE_NOTICES)) - 1
RESULT_START = "<!-- format-eval:begin -->\n"
RESULT_END = "<!-- format-eval:end -->"


def write_json(path, value):
    temporary = path.with_suffix(".tmp")
    temporary.write_text(json.dumps(value, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    temporary.replace(path)


def capture(directory):
    files = {}
    for path in sorted(directory.rglob("*")):
        relative = path.relative_to(directory).as_posix()
        if path.is_symlink():
            files[relative] = {"symlink": os.readlink(path)}
        elif path.is_file():
            data = path.read_bytes()
            try:
                files[relative] = data.decode("utf-8")
            except UnicodeDecodeError:
                files[relative] = {"base64": base64.b64encode(data).decode("ascii")}
    return files


def harness(command, directory, attempt, stopped):
    config = directory.parent / "config"
    environment = dict(os.environ, XDG_CONFIG_HOME=str(config),
                       OPENCODE_CONFIG_DIR=str(config / "opencode"), OPENCODE_DISABLE_CLAUDE_CODE="1",
                       OPENCODE_DISABLE_PROJECT_CONFIG="1", OPENCODE_DISABLE_AUTOUPDATE="1")
    for name in ("OPENCODE_CONFIG", "OPENCODE_CONFIG_CONTENT", "OPENCODE_CLI_CONFIG_CONTENT"):
        environment.pop(name, None)
    answer = ""
    session = None
    output_tokens = 0
    transcripts = {"stdout": bytearray(), "stderr": bytearray()}
    problem = None
    with contextlib.ExitStack() as stack:
        logs = {
            "stdout": stack.enter_context((attempt / "events.jsonl").open("wb")),
            "stderr": stack.enter_context((attempt / "stderr.txt").open("wb")),
        }
        process = stack.enter_context(subprocess.Popen(
            command, cwd=directory, env=environment, stdout=subprocess.PIPE,
            stderr=subprocess.PIPE, start_new_session=True
        ))
        selector = stack.enter_context(selectors.DefaultSelector())
        selector.register(process.stdout, selectors.EVENT_READ, "stdout")
        selector.register(process.stderr, selectors.EVENT_READ, "stderr")
        deadline = time.monotonic() + TIMEOUT
        while selector.get_map() and problem is None:
            if stopped.is_set():
                problem = "interrupted"
                break
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                problem = "timeout"
                break
            ready = selector.select(min(remaining, 0.5))
            for key, _ in ready:
                chunk = os.read(key.fileobj.fileno(), 65536)
                if not chunk:
                    selector.unregister(key.fileobj)
                    continue
                logs[key.data].write(chunk)
                logs[key.data].flush()
                transcript = transcripts[key.data]
                offset = max(0, len(transcript) - ALLOWANCE_OVERLAP)
                transcript.extend(chunk)
                if any(notice in transcript[offset:].lower() for notice in ALLOWANCE_NOTICES):
                    problem = "allowance"
                    stopped.set()
                    break
        if problem:
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        try:
            return_code = process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            os.killpg(process.pid, signal.SIGKILL)
            return_code = process.wait()
            problem = problem or "timeout after closing streams"
    finished = False
    for line in transcripts["stdout"].splitlines():
        try:
            event = json.loads(line)
        except (UnicodeDecodeError, json.JSONDecodeError):
            problem = problem or "invalid JSON event"
            continue
        session = event.get("sessionID", session)
        part = event.get("part", {})
        if event.get("type") == "text":
            answer += part.get("text", "")
        elif event.get("type") == "tool_use":
            answer = ""
        elif event.get("type") == "step_finish":
            output_tokens += part.get("tokens", {}).get("output", 0)
            finished = part.get("reason") in ("stop", "end_turn")
        elif event.get("type") == "error":
            problem = problem or event.get("error", {}).get("message") or "OpenCode error"
    if not problem and (return_code or not finished or not session or not answer.strip()):
        problem = f"incomplete turn (exit {return_code})"
    return {"problem": problem, "session": session, "answer": answer, "output_tokens": output_tokens}


def attempt_turn(run, directory, stage, prompt, stopped, session=None):
    backup = run / f".{stage}-input"
    if not backup.exists():
        shutil.copytree(directory, backup, symlinks=True)
    for retry in range(RETRIES + 1):
        attempt = run / f"{stage}-{retry + 1}"
        result_path = attempt / "turn.json"
        if attempt.exists() and not result_path.exists():
            archived = next(run / f"{attempt.name}-interrupted-{index}" for index in itertools.count(1)
                            if not (run / f"{attempt.name}-interrupted-{index}").exists())
            attempt.rename(archived)
        if result_path.exists():
            turn = json.loads(result_path.read_text())
        else:
            if stopped.wait(retry * 2):
                return attempt, {"problem": "interrupted"}
            if directory.exists():
                shutil.rmtree(directory)
            shutil.copytree(backup, directory, symlinks=True)
            attempt.mkdir(exist_ok=True)
            command = ["opencode", "run", "-m", MODEL, "--auto", "--archived", "--format", "json", "--standalone"]
            if session:
                command.extend(("--session", session))
            turn = harness(command + ["--", prompt], directory, attempt, stopped)
            if turn["problem"] == "interrupted":
                return attempt, turn
            if session and not turn["problem"] and turn["session"] != session:
                turn["problem"] = "OpenCode did not resume the requested session"
            write_json(attempt / "files.json", capture(directory))
            write_json(result_path, turn)
        if turn["problem"] == "allowance" or not turn["problem"]:
            return attempt, turn
    return attempt, turn


def evaluate(run, directory, case, format_name, scorer, stopped):
    if not (run / ".first-input").exists():
        if directory.exists():
            shutil.rmtree(directory)
        shutil.copytree(ROOT / "fixtures" / "common", directory)
        shutil.copytree(ROOT / "fixtures" / format_name, directory, dirs_exist_ok=True)
    sheet = (ROOT / "sheets" / f"{format_name}.txt").read_text()
    instruction = "只回复 JSON 答案，不修改文件。" if "answer" in case else "直接编辑项目文件，只完成题目要求。"
    first, turn = attempt_turn(run, directory, "first", f"{sheet}\n{instruction}\n\n{case['task']}", stopped)
    record = {"status": "completed", "first": first.name}
    if not turn["problem"] and "changes" in case:
        diagnostic = subprocess.check_output(
            [scorer, str(ROOT), format_name, case["id"], str(first / "files.json")], text=True
        ).strip()
        if diagnostic:
            print(f"  {diagnostic}", flush=True)
            if not (run / ".repair-input").exists():
                if directory.exists():
                    shutil.rmtree(directory)
                restore(directory, first / "files.json")
            repair, turn = attempt_turn(
                run, directory, "repair", f"第一次编辑后诊断如下，请修复后保留其余内容。\n{diagnostic}", stopped, turn["session"]
            )
            record["repair"] = repair.name
    if turn["problem"] == "interrupted":
        return {"status": "pending"}
    if turn["problem"]:
        record.update(status="allowance" if turn["problem"] == "allowance" else "excluded", reason=turn["problem"])
    write_json(run / "record.json", record)
    for stage in ("first", "repair"):
        backup = run / f".{stage}-input"
        if backup.exists():
            shutil.rmtree(backup)
    if directory.exists():
        shutil.rmtree(directory)
    return record


def restore(directory, snapshot):
    directory.mkdir()
    directory = directory.resolve()
    for name, content in json.loads(snapshot.read_text()).items():
        relative = Path(name)
        if relative.is_absolute() or ".." in relative.parts:
            raise ValueError(f"unsafe snapshot path: {name}")
        path = directory / relative
        if not path.parent.resolve().is_relative_to(directory):
            raise ValueError(f"unsafe snapshot parent: {name}")
        path.parent.mkdir(exist_ok=True, parents=True)
        if isinstance(content, str):
            path.write_text(content, encoding="utf-8")
        elif "symlink" in content:
            path.symlink_to(content["symlink"])
        else:
            path.write_bytes(base64.b64decode(content["base64"], validate=True))


def scorer_binary():
    build = subprocess.check_output(
        ["cargo", "build", "-p", "project-model", "--example", "format_diagnostics", "--message-format=json"],
        cwd=REPO, text=True
    )
    return next(event["executable"] for line in build.splitlines() if
                (event := json.loads(line)).get("target", {}).get("name") == "format_diagnostics"
                and event.get("executable"))


def freeze():
    paths = sorted([ROOT / "cases.json", *ROOT.joinpath("fixtures").rglob("*"), *ROOT.joinpath("sheets").glob("*.txt")])
    digest = hashlib.sha256()
    for path in paths:
        if path.is_file() and not path.name.startswith("."):
            digest.update(path.relative_to(ROOT).as_posix().encode() + b"\0" + path.read_bytes() + b"\0")
    return dict(model=MODEL, opencode=subprocess.check_output(["opencode", "--version"], text=True).strip(),
                date=str(datetime.date.today()), trials=TRIALS, retries=RETRIES, plugin=PLUGIN, fixtures_sha256=digest.hexdigest())


def installed_vibe_plugin():
    cache = Path(os.environ.get("XDG_CACHE_HOME", Path.home() / ".cache"))
    package, version = PLUGIN.rsplit("@", 1)
    paths = sorted((cache / "opencode" / "npm").glob(f"{package}@*/*/node_modules/{package}/package.json"))
    for manifest in reversed(paths):
        metadata = json.loads(manifest.read_text())
        if metadata["version"] == version:
            return manifest.parent.as_uri()
    return PLUGIN


def run_cases(scorer, case_filter, jobs, retry_unscored):
    if (ROOT / "runs" / "decision.json").exists():
        raise SystemExit("负责人已停止本次评测并确定格式；可用 --report 重建报告。")
    configuration_path = ROOT / "runs" / "config.json"
    configuration = freeze()
    if configuration_path.exists():
        previous = json.loads(configuration_path.read_text())
        if configuration | {"date": previous["date"]} != previous:
            raise SystemExit("模型、OpenCode 或题库已变更。请归档原 runs/ 后再开始另一轮评测。")
    else:
        write_json(configuration_path, configuration)
    cases = json.loads((ROOT / "cases.json").read_text())
    cases.sort(key=lambda case: "answer" not in case)
    if case_filter:
        cases = [case for case in cases if case["id"] == case_filter]
        if not cases:
            raise SystemExit(f"未知题目：{case_filter}")
    temporary_root = Path(tempfile.gettempdir()).resolve() / (
        "openflow-format-eval-" + hashlib.sha256(str(ROOT).encode()).hexdigest()[:16]
    )
    temporary_root.mkdir(mode=0o700, exist_ok=True)
    config = temporary_root / "config" / "opencode"
    config.mkdir(parents=True, exist_ok=True)
    write_json(config / "vibe-agent.json", {"allowPayg": False})
    write_json(config / "opencode.json", {
        "plugins": [installed_vibe_plugin()],
        "permissions": [
            {"action": "skill", "resource": "*", "effect": "deny"},
            {"action": "external_directory", "resource": "*", "effect": "deny"},
        ],
    })
    if not retry_unscored:
        for path in ROOT.glob("runs/*/record.json"):
            if json.loads(path.read_text())["status"] == "allowance":
                raise SystemExit("Vibe 额度已耗尽。已有记录已保存。")

    stopped = Event()
    queue = []
    for trial, case, format_name in itertools.product(range(1, TRIALS + 1), cases, FORMATS):
        name = f"{trial}-{case['id']}-{format_name}"
        run = ROOT / "runs" / name
        record_path = run / "record.json"
        if record_path.exists():
            record = json.loads(record_path.read_text())
            if record["status"] == "completed" or not retry_unscored:
                continue
            archive = ROOT / "runs" / "previous"
            archive.mkdir(exist_ok=True)
            attempt = next(archive / f"{name}-{index}" for index in itertools.count(1)
                           if not (archive / f"{name}-{index}").exists())
            run.rename(attempt)
        queue.append((name, run, case, format_name))

    def execute(item):
        name, run, case, format_name = item
        if stopped.is_set():
            return {"status": "pending"}
        print(name, flush=True)
        run.mkdir(exist_ok=True)
        return evaluate(run, temporary_root / name, case, format_name, scorer, stopped)

    with ThreadPoolExecutor(max_workers=jobs) as pool:
        futures = [pool.submit(execute, item) for item in queue]
        unavailable = 0
        try:
            for future in as_completed(futures):
                record = future.result()
                if stopped.is_set():
                    raise SystemExit("Vibe 额度已耗尽。已有记录已保存。")
                if record.get("reason", "").startswith("Model unavailable:"):
                    unavailable += 1
                    if unavailable >= jobs:
                        raise SystemExit("OpenCode 未加载指定模型，已重试并保存记录。修复运行环境后可续跑。")
                else:
                    unavailable = 0
        finally:
            stopped.set()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--case", help="只运行指定题目的三个格式与三轮")
    parser.add_argument("--report", action="store_true", help="仅从记录更新 results.md")
    parser.add_argument("--jobs", type=int, choices=(1, 2), default=1)
    parser.add_argument("--retry-unscored", action="store_true", help="账号恢复后重新尝试被排除或因配额中止的试验")
    args = parser.parse_args()
    with (ROOT / "runs" / ".lock").open("w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        scorer = scorer_binary()
        if args.report:
            generated = subprocess.check_output([scorer, str(ROOT), "--report"], text=True)
            path = ROOT / "results.md"
            existing = path.read_text()
            before, marked = existing.split(RESULT_START, 1)
            _, after = marked.split(RESULT_END, 1)
            path.write_text(before + RESULT_START + generated + RESULT_END + after)
        else:
            run_cases(scorer, args.case, args.jobs, args.retry_unscored)


if __name__ == "__main__":
    main()
