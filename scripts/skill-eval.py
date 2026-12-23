#!/usr/bin/env python3
"""Run the skill regression requests with an old and the current version of the built-in skills.

docs/skill-evals/cases.toml lists the requests and docs/skill-evals/fixture is the project they run on. Every
run is a fresh opencode session with the app's own system prompt and skill files. Its output goes to
target/skill-eval/<case>-<version>-<number>/result.md, and the table at the end shows what can be measured.

    python3 scripts/skill-eval.py                              # skills at HEAD against the edited ones
    python3 scripts/skill-eval.py --before origin/rust         # after the change is committed
    python3 scripts/skill-eval.py --only pair,next --samples 1 --after-only

Needs the opencode CLI, signed in to the provider of the chosen model. Every run spends tokens there.
"""

import argparse
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import xml.etree.ElementTree as ET
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path
from xml.sax.saxutils import escape

if sys.version_info < (3, 11):
    sys.exit("scripts/skill-eval.py needs Python 3.11 or newer (tomllib)")

import tomllib

REPO = Path(__file__).resolve().parent.parent
FIXTURE = REPO / "docs" / "skill-evals" / "fixture"
CASES = REPO / "docs" / "skill-evals" / "cases.toml"
OUTPUT = REPO / "target" / "skill-eval"
CONTEXT = "crates/agent/src/context.rs"
ASSETS = "crates/app/src/builtin_assets.rs"
TIME_LIMIT_SECONDS = 420
HOSTED_H3_LIMIT = 4000

DENIED_TOOLS = ["shell", "bash", "webfetch", "websearch", "skill", "task", "subagent", "question", "todowrite", "execute", "external_directory"]
ENVIRONMENT = '{"date":"2026-12-22","platform":"macos","timeZone":"Asia/Shanghai"}'
FILE_TOOLS = """- read: Read a project file by its relative path.
- grep, glob: Search the project files.
- read_skill: not a separate tool in this session. A skill's body is the project file `skills/<name>/SKILL.md`, and a reference owned by a skill is `skills/<owning skill>/<reference path>`, for example `skills/workflow/references/preferences.md`. Read them with read, several at once when they are independent.
- read_template: not a separate tool in this session. A template is the project file `templates/<template id>.md`; read it with read.
- requestInput, view_reference, semantic_query, canvas and generation tools are not available in this session. Decide open points yourself, say so in one sentence, and finish the requested files."""
WRITE_TOOLS = """
- write: Create or replace a project file.
- edit: Replace one unique fragment in a project file."""
PROPOSE_TOOL = """
- propose_prompt: not a separate tool in this session. Call write exactly once with the path `proposal.md` and the complete proposed prompt as plain text, nothing else in the file."""

THREE_KEYS = ["integrated_multimodal_description", "overall_soundscape", "non_diegetic_music"]
SIX_KEYS = ["subject_definitions", "summary", "retention_analysis", "detailed_description", "overall_soundscape", "non_diegetic_music"]
FRAME_LINE = re.compile(r"(For|How the reference pictures align with) the target video.*\n\n")
CLOCK = re.compile(r"\d+(?:\.\d+)?\s?(?:seconds|秒)|(?<!\] )\b[Aa]t \d\d:\d\d\.\d+")
HELD_ENDING = re.compile(r"through the end of the video|last second|final frame|last frame|to the end|保持|定格")


def rust_string(source: str, name: str) -> str:
    raw = re.search(rf'const {name}: &str = r##"(.*?)"##;', source, re.S)
    if raw:
        return raw.group(1)
    plain = re.search(rf'const {name}: &str = "((?:[^"\\]|\\.)*)";', source, re.S)
    if not plain:
        sys.exit(f"{CONTEXT} has no string constant {name}")
    return plain.group(1).replace('\\"', '"').replace("\\n", "\n")


def skill_catalog(assets: str) -> str:
    table = assets[assets.index("const BUILTIN_SKILLS") : assets.index("const BUILTIN_TEMPLATES")]
    entries = re.findall(r'name: "([^"]+)",\s+display_name: "([^"]+)",\s+description: "((?:[^"\\]|\\.)*)"', table)
    if not entries:
        sys.exit(f"{ASSETS} has no readable skill catalog")
    skills = "\n".join(
        f"  <skill>\n    <name>{escape(name)}</name>\n    <display_name>{escape(display)}</display_name>\n"
        f"    <description>{escape(description.replace(chr(92) + chr(34), chr(34)))}</description>\n"
        f"    <location>builtin://skills/{name}/SKILL.md</location>\n  </skill>"
        for name, display, description in entries
    )
    return f"<available_skills>\n{skills}\n</available_skills>"


def system_prompt(tree: Path, prompt_help: bool) -> str:
    context = (tree / CONTEXT).read_text()
    text = rust_string(context, "DEFAULT_SYSTEM_PROMPT")
    text = re.sub(r"\{\{\^tools\}\}.*?\{\{/tools\}\}|\{\{#guidelines\}\}.*?\{\{/guidelines\}\}", "", text, flags=re.S)
    text = text.replace("{{#skills}}", "").replace("{{/skills}}", "").replace("{{environment}}", ENVIRONMENT)
    text = text.replace("{{tools}}", FILE_TOOLS + (PROPOSE_TOOL if prompt_help else WRITE_TOOLS))
    if "{{" in text:
        sys.exit(f"unknown placeholder in the system prompt: {text[text.index('{{') :][:60]}")
    parts = [text, rust_string(context, "REPLY_LANGUAGE_INSTRUCTION")]
    if prompt_help:
        parts.append(rust_string(context, "PROMPT_HELP_INSTRUCTIONS"))
    parts.append(skill_catalog((tree / ASSETS).read_text()))
    return "\n\n".join(parts)


def prepare(target: Path, tree: Path) -> None:
    shutil.copytree(tree / "resources/skills", target / "skills", ignore=shutil.ignore_patterns("AGENTS.md"))
    shutil.copytree(tree / "resources/templates", target / "templates")
    (target / "system.md").write_text(system_prompt(tree, prompt_help=False))
    (target / "system-help.md").write_text(system_prompt(tree, prompt_help=True))


def prepare_commit(target: Path, commit: str) -> None:
    archive = subprocess.run(
        ["git", "archive", commit, "resources/skills", "resources/templates", CONTEXT, ASSETS],
        cwd=REPO, stdout=subprocess.PIPE,
    )
    if archive.returncode:
        sys.exit(f"cannot read the old skills from {commit}")
    with tempfile.TemporaryDirectory() as folder:
        subprocess.run(["tar", "x", "-C", folder], input=archive.stdout, check=True)
        prepare(target, Path(folder))


def run(case: dict, version: str, number: int, model: str, scratch: Path) -> tuple[str, bool]:
    name = f"{case['id']}-{version}-{number}"
    project = scratch / name
    shutil.copytree(FIXTURE, project)
    for path, content in case.get("files", {}).items():
        (project / path).write_text(content)
    given = {path: path.read_text() for path in project.rglob("*") if path.is_file()}
    source = scratch / version
    for folder in ("skills", "templates"):
        shutil.copytree(source / folder, project / folder)
    prompt_help = case.get("prompt_help", False)
    skill = (source / "skills/video-prompting/SKILL.md").read_text().split("---", 2)[2].strip()
    agent = {
        "description": "Openflow",
        "mode": "primary",
        "system": (source / ("system-help.md" if prompt_help else "system.md")).read_text(),
        "permissions": [{"action": tool, "resource": "*", "effect": "deny"} for tool in DENIED_TOOLS],
    }
    # MCP servers from your own opencode settings change what the model sees and outlive the run; disable them here.
    config = {
        "agents": {"openflow": agent},
        "mcp": {"servers": {"figma-console": {"type": "local", "command": ["true"], "disabled": True}}},
    }
    environment = os.environ | {
        "OPENCODE_DB": str(scratch / f"{name}.db"),
        "OPENCODE_CONFIG_CONTENT": json.dumps(config),
        "OPENCODE_DISABLE_CLAUDE_CODE": "1",
        "OPENCODE_DISABLE_PROJECT_CONFIG": "1",
        "OPENCODE_DISABLE_AUTOUPDATE": "1",
        "PONYTAIL_DEFAULT_MODE": "off",
    }
    command = ["opencode", "run", "--standalone", "--archived", "--auto", "--format", "json", "--agent", "openflow", "-m", model, "--"]
    output = OUTPUT / name
    shutil.rmtree(output, ignore_errors=True)
    output.mkdir(parents=True)
    started = time.monotonic()
    with open(output / "events.jsonl", "wb") as events, open(output / "stderr.txt", "wb") as errors:
        process = subprocess.Popen(
            [*command, case["request"].replace("{{skill}}", escape(skill))],
            cwd=project, env=environment, stdin=subprocess.DEVNULL, stdout=events, stderr=errors, start_new_session=True,
        )
        try:
            ended = f"exit {process.wait(TIME_LIMIT_SECONDS)}"
        except subprocess.TimeoutExpired:
            os.killpg(process.pid, signal.SIGKILL)
            ended = "timeout"
    seconds = round(time.monotonic() - started)
    for folder in ("skills", "templates"):
        shutil.rmtree(project / folder, ignore_errors=True)
    changed = {
        path.relative_to(project).as_posix(): path.read_text(errors="replace")
        for path in sorted(project.rglob("*"))
        if path.is_file() and given.get(path) != path.read_text(errors="replace")
    }
    reply, leaks = read_events(output / "events.jsonl", project)
    files = "\n\n".join(f"## {path}\n\n{content.strip()}" for path, content in changed.items())
    (output / "result.md").write_text(f"# {name}, {seconds} s, {ended}\n\n{files}\n\n## Reply\n\n{reply}\n")
    invalid = f"INVALID, READ {leaks[0]} | " if leaks else ""
    return f"{name:22} {seconds:4} s  {ended:8} {invalid}{measure(case, project)}", ended == "exit 0" and not leaks


def read_events(path: Path, project: Path) -> tuple[str, list[str]]:
    reply, leaks = "(none)", []
    for line in path.read_text(errors="replace").splitlines():
        try:
            event = json.loads(line)
        except json.JSONDecodeError:
            continue
        if event.get("type") == "text":
            reply = event["part"].get("text", "").strip()
        elif event.get("type") == "tool_use":
            state = event["part"].get("state") or {}
            given = state.get("input") or {}
            target = (project / (given.get("path") or given.get("filePath") or ".")).resolve()
            if state.get("status") == "completed" and not target.is_relative_to(project.resolve()):
                leaks.append(str(target))
    return reply, leaks


def measure(case: dict, project: Path) -> str:
    if case.get("prompt_help"):
        proposal = project / "proposal.md"
        return measure_prompt(proposal.read_text(), "minimax-h3", set()) if proposal.exists() else "NO PROPOSAL"
    facts = []
    for node in case.get("check", []):
        path = project / f"canvases/ep01/nodes/{node}.xml"
        try:
            root = ET.fromstring(path.read_text())
        except (OSError, ET.ParseError) as problem:
            facts.append(f"{node}: UNREADABLE {type(problem).__name__}")
            continue
        parameters = root.find("params")
        model = parameters.get("model", "") if parameters is not None else ""
        roles = {reference.get("role") for reference in root.iter("ref")}
        facts.append(f"{node}: " + measure_prompt(root.findtext("prompt") or "", model, roles))
    return " | ".join(facts)


def measure_prompt(prompt: str, model: str, roles: set) -> str:
    unquoted = re.sub(r'<d>.*?</d>|“[^”]*”|「[^」]*」|"[^"]*"', "", prompt, flags=re.S)
    prose = re.sub(r"@\{[^}]*\}|\s", "", unquoted).lower()
    chinese = len(re.findall(r"[\u4e00-\u9fff]", prose)) / max(1, len(prose))
    facts = [f"{len(prompt)} characters", f"{chinese:.0%} Chinese"]
    if names := [name for name in character_names() if name in prose]:
        facts.append(f"NAMES OUTSIDE DIALOGUE {names}")
    if model == "minimax-h3":
        framed = not roles.isdisjoint({"first-frame", "last-frame"})
        referenced = not framed and ("@{" in prompt or "reference-image" in roles)
        keys = re.findall(r"^([a-z_]+):", prompt, re.M)
        frame_line = FRAME_LINE.match(prompt)
        facts.append("keys ok" if keys == (SIX_KEYS if referenced else THREE_KEYS) else f"WRONG KEYS {keys}")
        if framed and "@{" in prompt:
            facts.append("REFERENCES NEXT TO A FRAME")
        if framed != bool(frame_line):
            facts.append("NO FRAME LINE" if framed else "FRAME LINE WITHOUT A FRAME")
        shots = prompt[frame_line.end() if frame_line else 0 :].split("overall_soundscape:")[0]
        if clock := CLOCK.findall(shots):
            facts.append(f"TIMES INSIDE A SHOT {len(clock)}")
        if len(prompt) > HOSTED_H3_LIMIT:
            facts.append(f"OVER {HOSTED_H3_LIMIT}")
    if model == "gemini-omni" and "single continuous shot" not in prompt.lower():
        facts.append("NO ONE-TAKE LINE")
    if "seedance" in model:
        facts.append(f"{len(re.findall(r'^【', prompt, re.M))} blocks")
    facts.append("held ending" if HELD_ENDING.search(prompt) else "NO HELD ENDING")
    return ", ".join(facts)


def check_measurements() -> None:
    rules = REPO / "resources/skills/workflow/references/methods/formatRules"
    for name, model in (("minimaxH3.md", "minimax-h3"), ("geminiOmni.md", "gemini-omni")):
        blocks = (rules / name).read_text().split("```")
        example = next(block for block in blocks if "@{linxiao#image}" in block).split("\n", 1)[1]
        facts = measure_prompt(example, model, set())
        assert not re.search(r"[A-Z]{4}", facts), f"the example in {name} fails its own checks: {facts}"
        assert "NO HELD ENDING" in measure_prompt("She waves.", model, set())
    assert "TIMES INSIDE A SHOT" in measure_prompt("[Shot 1] She waves at 2.5 seconds.", "minimax-h3", set())


def character_names() -> list[str]:
    names = []
    for path in (FIXTURE / "entities").glob("*.xml"):
        entity = ET.parse(path).getroot()
        if entity.get("kind") == "character":
            names += [entity.get("id"), entity.get("name"), *(alias.text for alias in entity.iter("alias"))]
    return names


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--before", default="HEAD", metavar="COMMIT", help="commit with the old skills (default: HEAD)")
    parser.add_argument("--after-only", action="store_true", help="skip the old skills")
    parser.add_argument("--only", metavar="ID[,ID...]", help="run these cases only")
    parser.add_argument("--samples", type=int, default=3, help="runs per case and version (default: 3)")
    parser.add_argument("--jobs", type=int, default=8, help="runs at the same time (default: 8)")
    parser.add_argument("--model", default="deepseek/deepseek-flash", help="opencode model ID (default: %(default)s)")
    arguments = parser.parse_args()

    check_measurements()
    if not shutil.which("opencode"):
        sys.exit("the opencode CLI is not installed")
    cases = tomllib.loads(CASES.read_text())["case"]
    if arguments.only:
        wanted = arguments.only.split(",")
        if unknown := set(wanted) - {case["id"] for case in cases}:
            sys.exit(f"unknown case: {', '.join(sorted(unknown))}")
        cases = [case for case in cases if case["id"] in wanted]

    versions = ["after"] if arguments.after_only else ["before", "after"]
    rows, valid = [], True
    # opencode opens the whole git repository around a folder, so a run inside this checkout reads both versions.
    with tempfile.TemporaryDirectory(prefix="openflow-skill-eval-") as folder:
        scratch = Path(folder)
        prepare(scratch / "after", REPO)
        if not arguments.after_only:
            prepare_commit(scratch / "before", arguments.before)
        with ThreadPoolExecutor(arguments.jobs) as pool:
            runs = [
                pool.submit(run, case, version, number, arguments.model, scratch)
                for number in range(1, arguments.samples + 1)
                for case in cases
                for version in versions
            ]
            for future in as_completed(runs):
                row, ok = future.result()
                print(f"finished {len(rows) + 1} of {len(runs)}: {row.split()[0]}", file=sys.stderr, flush=True)
                rows.append(row)
                valid &= ok
    print("\n".join(sorted(rows)))
    print(f"\nRead the prompts and replies in {OUTPUT.relative_to(REPO)}/*/result.md before judging a change.")
    return 0 if valid else 1


if __name__ == "__main__":
    sys.exit(main())
