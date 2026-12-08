#!/usr/bin/env python3
from __future__ import annotations

import json
import pathlib
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
PAGE = ROOT / "release-notes" / "changelog.html"
LIMIT = 500


def entries(page: str) -> list[dict]:
    with tempfile.NamedTemporaryFile("w", suffix=".html", encoding="utf-8") as held:
        held.write(page)
        held.flush()
        done = subprocess.run(
            ["sh", str(ROOT / "scripts" / "xtask.sh"), "build-changelog-feed", "--entries", held.name],
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            check=False,
        )
    if done.returncode != 0:
        raise SystemExit(done.stdout + done.stderr)
    return json.loads(done.stdout)


def entry_for(page: str, version: str) -> dict | None:
    wanted = version if version.startswith("v") else f"v{version}"
    for entry in entries(page):
        if entry["version"] == wanted:
            return entry
    return None


def newest_entry(page: str) -> dict | None:
    found = entries(page)
    return found[0] if found else None


def items(detail: str) -> list[str]:
    return [line for line in detail.splitlines() if line.startswith("- ")]


def notes(entry: dict, limit: int = LIMIT) -> str:
    text = entry["summary"].strip()
    for item in items(entry.get("detail", "")):
        candidate = f"{text}\n{item}" if text else item
        if len(candidate) > limit:
            break
        text = candidate
    return text[:limit]


FIXTURE = """
<!-- changelog:entry v2026.10.0 -->
<section id="v2026-10-0">
  <p class="plate-no">v2026.10.0</p>
  <h2>6 October 2026</h2>
  <p>History follows you between your own devices.</p>
  <h3>Sync</h3>
  <ol class="steps">
    <li><span>Turn on sync.</span></li>
    <li><span>The server cannot read it.</span></li>
  </ol>
</section>
<!-- /changelog:entry -->
<!-- changelog:entry v2026.9.0-stable.20260901 -->
<section id="v2026-9-0-stable-20260901">
  <p class="plate-no">v2026.9.0-stable.20260901</p>
  <h2>1 September 2026</h2>
  <p>The older one.</p>
</section>
<!-- /changelog:entry -->
"""


def self_test() -> int:
    failures = 0

    def expect(condition: bool, label: str) -> None:
        nonlocal failures
        print(f"  {'ok' if condition else 'WRONG'}: {label}")
        failures += 0 if condition else 1

    entry = entry_for(FIXTURE, "2026.10.0")
    expect(entry is not None, "a version without the v prefix finds its entry")
    expect(entry_for(FIXTURE, "v2026.10.0") is not None, "and so does one with it")
    expect(entry_for(FIXTURE, "2026.11.0") is None, "a version with no entry finds nothing")
    expect(newest_entry(FIXTURE)["version"] == "v2026.10.0", "the newest entry is the top one")
    expect(newest_entry("") is None, "an empty page has no newest entry")
    text = notes(entry)
    expect(text.startswith("History follows you"), "the notes open with the lede")
    expect("- Turn on sync." in text, "the items follow the lede")
    expect("Sync" not in text.splitlines()[1:2], "a group heading is not an item")
    long_entry = dict(entry, detail="\n".join(f"- Item {n} " + "word " * 20 for n in range(40)))
    long_text = notes(long_entry)
    expect(len(long_text) <= LIMIT, "the notes fit what Play accepts")
    expect(long_text.splitlines()[-1].startswith("- Item"), "the cut falls between items, not inside one")
    expect(len(notes(dict(entry, summary="word " * 200))) <= LIMIT, "an over-long lede is still cut to fit")
    expect(len(notes(long_entry, 4000)) > LIMIT, "a larger limit keeps more items")
    return 1 if failures else 0


def main() -> int:
    if "--self-test" in sys.argv:
        print("==> play-release-notes self-test")
        return self_test()
    entry = newest_entry(PAGE.read_text(encoding="utf-8"))
    if entry is None:
        print(
            "play-release-notes: release-notes/changelog.html has no entry. "
            "Write it with scripts/changelog-entry.py before a beta or live promotion.",
            file=sys.stderr,
        )
        return 1
    print(notes(entry))
    return 0


if __name__ == "__main__":
    sys.exit(main())
