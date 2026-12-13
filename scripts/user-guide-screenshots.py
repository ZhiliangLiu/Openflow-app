#!/usr/bin/env python3
"""Regenerate and verify the Product User Guide screenshots.

docs/user-guide/screenshots.toml lists every screenshot. This script renders
them with the `ui_snapshot` example, copies each one to
docs/user-guide/assets/screenshots/<locale>/<id>.png (only when the bytes
changed), and checks that the manifest, the chapters and the PNG files agree.

    python3 scripts/user-guide-screenshots.py                  # regenerate all, then check
    python3 scripts/user-guide-screenshots.py --only a,b       # regenerate a subset, then check
    python3 scripts/user-guide-screenshots.py --check          # check only, no build
"""

import argparse
import filecmp
import re
import shutil
import subprocess
import sys
from collections import defaultdict
from collections.abc import Sequence
from dataclasses import dataclass
from pathlib import Path

if sys.version_info < (3, 11):
    sys.exit("scripts/user-guide-screenshots.py needs Python 3.11 or newer (tomllib)")

import tomllib

REPO = Path(__file__).resolve().parent.parent
GUIDE = REPO / "docs" / "user-guide"
MANIFEST = GUIDE / "screenshots.toml"
SHOTS = GUIDE / "assets" / "screenshots"
STAGING = REPO / "target" / "user-guide-snapshots"

VALID_ID = re.compile(r"[a-z0-9-]+")
IMAGE_LINK = re.compile(r"!\[[^\]]*\]\(\.\./assets/screenshots/([^/)]+)/([^/)]+)\.png\)")
PLACEHOLDER = re.compile(r"\[Screenshot Placeholder: `([^`]+)`\]")
# The placeholder template quotes its future image link; that is not a real link.
PLACEHOLDER_REPLACE_LINE = "**Replace this block with:**"


@dataclass(frozen=True)
class CaptureConfig:
    locales: tuple[str, ...]
    mode: str
    size: str


@dataclass(frozen=True)
class Shot:
    id: str
    kind: str  # "route" or "overlay"
    slug: str
    chapter: str


def _parse_capture(raw: object) -> CaptureConfig:
    if not isinstance(raw, dict):
        sys.exit(f"{MANIFEST.relative_to(REPO)} is invalid:\n  missing [capture] table")
    locales = raw.get("locales")
    mode = raw.get("mode")
    size = raw.get("size")
    errors: list[str] = []
    if not isinstance(locales, list) or not locales or not all(isinstance(loc, str) and loc for loc in locales):
        errors.append("[capture].locales must be a non-empty list of strings")
    if not isinstance(mode, str) or not mode:
        errors.append("[capture].mode must be a non-empty string")
    if not isinstance(size, str) or not size:
        errors.append("[capture].size must be a non-empty string")
    if errors:
        sys.exit(f"{MANIFEST.relative_to(REPO)} is invalid:\n  " + "\n  ".join(errors))
    return CaptureConfig(locales=tuple(locales), mode=mode, size=size)


def load_manifest() -> tuple[CaptureConfig, list[Shot]]:
    with MANIFEST.open("rb") as file:
        data = tomllib.load(file)
    capture = _parse_capture(data.get("capture"))
    raw_entries = data.get("screenshot", [])
    if not isinstance(raw_entries, list) or not raw_entries:
        sys.exit(f"{MANIFEST.relative_to(REPO)} is invalid:\n  no [[screenshot]] entries found")

    shots: list[Shot] = []
    errors: list[str] = []
    seen: set[str] = set()
    for index, entry in enumerate(raw_entries, 1):
        if not isinstance(entry, dict):
            errors.append(f"entry #{index}: must be a table")
            continue
        shot_id = entry.get("id")
        if not isinstance(shot_id, str) or not VALID_ID.fullmatch(shot_id):
            errors.append(f"entry #{index}: `id` must match [a-z0-9-]+")
            continue
        if shot_id in seen:
            errors.append(f"{shot_id}: duplicate id")
        seen.add(shot_id)

        kinds = [kind for kind in ("route", "overlay") if kind in entry]
        if len(kinds) != 1:
            errors.append(f"{shot_id}: set exactly one of `route` or `overlay`")
            continue
        kind = kinds[0]
        slug = entry[kind]
        if not isinstance(slug, str) or not slug.strip():
            errors.append(f"{shot_id}: `{kind}` must be a non-empty string")
            continue

        chapter = entry.get("chapter")
        if not isinstance(chapter, str) or not chapter or "/" in chapter or "\\" in chapter:
            errors.append(f"{shot_id}: `chapter` must be a plain filename")
            continue
        for locale in capture.locales:
            if not (GUIDE / locale / chapter).is_file():
                errors.append(f"{shot_id}: chapter {locale}/{chapter} does not exist")
        shots.append(Shot(shot_id, kind, slug.strip(), chapter))

    if errors:
        sys.exit(f"{MANIFEST.relative_to(REPO)} is invalid:\n  " + "\n  ".join(errors))
    return capture, shots


def check(capture: CaptureConfig, shots: Sequence[Shot]) -> list[str]:
    """Return every disagreement between the manifest, the chapters and the PNG files."""
    errors: list[str] = []
    by_id = {shot.id: shot for shot in shots}
    for locale in capture.locales:
        linked: dict[str, set[str]] = defaultdict(set)
        placeholders: dict[str, set[str]] = defaultdict(set)
        for chapter in sorted((GUIDE / locale).glob("*.md")):
            for number, line in enumerate(chapter.read_text(encoding="utf-8").splitlines(), 1):
                where = f"{locale}/{chapter.name}:{number}"
                for shot_id in PLACEHOLDER.findall(line):
                    placeholders[shot_id].add(chapter.name)
                if PLACEHOLDER_REPLACE_LINE in line:
                    continue
                for link_locale, shot_id in IMAGE_LINK.findall(line):
                    if link_locale != locale:
                        errors.append(f"{where}: links the {link_locale} image {shot_id}.png")
                    linked[shot_id].add(chapter.name)
        on_disk = {path.stem for path in (SHOTS / locale).glob("*.png")}

        for shot in shots:
            png = f"{locale}/{shot.id}.png"
            in_chapter = f"{locale}/{shot.chapter}"
            if shot.chapter not in linked.get(shot.id, set()) | placeholders.get(shot.id, set()):
                errors.append(f"{shot.id}: neither linked nor a placeholder in {in_chapter}")
            if shot.id in linked and shot.id not in on_disk:
                errors.append(f"{shot.id}: {png} is linked but missing; regenerate it")
            if shot.id in placeholders and shot.id in on_disk:
                errors.append(
                    f"{shot.id}: {png} exists; replace the placeholder in {in_chapter} with the image link"
                )
        for shot_id in sorted((linked.keys() | placeholders.keys()) - by_id.keys()):
            errors.append(f"{shot_id}: used in {locale}/ chapters but missing from screenshots.toml")
        for shot_id in sorted(on_disk - by_id.keys()):
            errors.append(f"{shot_id}: {locale}/{shot_id}.png is not in screenshots.toml; delete it or add it")
    return errors


def staged_path(locale: str, mode: str, shot: Shot) -> Path:
    name = shot.slug if shot.kind == "route" else f"overlay-{shot.slug}"
    return STAGING / locale / mode / f"{name}.png"


def generate(capture: CaptureConfig, shots: Sequence[Shot], binary: str | None = None) -> None:
    routes = list(dict.fromkeys(shot.slug for shot in shots if shot.kind == "route"))
    overlays = list(dict.fromkeys(shot.slug for shot in shots if shot.kind == "overlay"))
    if STAGING.exists():
        shutil.rmtree(STAGING)
    for index, locale in enumerate(capture.locales):
        launcher = [binary] if binary else ["cargo", "run", "--quiet", "-p", "ui", "--example", "ui_snapshot", "--"]
        command = [
            *launcher,
            "--out", str(STAGING),
            "--routes", ",".join(routes) or "none",
            "--overlays", ",".join(overlays) or "none",
            "--modes", capture.mode,
            "--locale", locale,
            "--size", capture.size,
        ]
        note = " (the first run also builds ui_snapshot)" if index == 0 and not binary else ""
        print(f"Rendering {len(shots)} screenshot(s) for {locale}{note}…", flush=True)
        if subprocess.run(command, cwd=REPO, stdout=subprocess.DEVNULL).returncode != 0:
            sys.exit(f"ui_snapshot failed for {locale}")

    counts = {"added": 0, "updated": 0, "unchanged": 0}
    for locale in capture.locales:
        (SHOTS / locale).mkdir(parents=True, exist_ok=True)
        for shot in shots:
            source = staged_path(locale, capture.mode, shot)
            if not source.is_file():
                sys.exit(f"{shot.id}: ui_snapshot did not produce {source.relative_to(REPO)}")
            target = SHOTS / locale / f"{shot.id}.png"
            if not target.exists():
                status = "added"
            elif not filecmp.cmp(source, target, shallow=False):
                status = "updated"
            else:
                counts["unchanged"] += 1
                continue
            shutil.copyfile(source, target)
            counts[status] += 1
            print(f"  {status:8} {target.relative_to(REPO)}")
    print(", ".join(f"{count} {status}" for status, count in counts.items()))


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--check", action="store_true", help="only verify manifest, chapters and PNG files")
    group.add_argument("--only", metavar="IDS", help="comma-separated screenshot ids to regenerate")
    parser.add_argument("--bin", metavar="PATH", help="run a prebuilt ui_snapshot binary instead of cargo run")
    args = parser.parse_args()

    capture, shots = load_manifest()
    if not args.check:
        selected: Sequence[Shot] = shots
        if args.only:
            wanted = {shot_id.strip() for shot_id in args.only.split(",") if shot_id.strip()}
            if not wanted:
                sys.exit("--only needs at least one screenshot id")
            unknown = sorted(wanted - {shot.id for shot in shots})
            if unknown:
                sys.exit(f"unknown screenshot id(s): {', '.join(unknown)}")
            selected = [shot for shot in shots if shot.id in wanted]
        generate(capture, selected, binary=args.bin)

    errors = check(capture, shots)
    if errors:
        print(f"\n{len(errors)} screenshot problem(s):", file=sys.stderr)
        for error in errors:
            print(f"  - {error}", file=sys.stderr)
        return 1
    print(f"Screenshots OK: {len(shots)} ids × {len(capture.locales)} locales.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
