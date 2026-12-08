#!/usr/bin/env python3
from __future__ import annotations

import importlib.util
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
PAGE = ROOT / "release-notes" / "changelog.html"
MANIFEST = ROOT / "whelk-release.toml"
PACKAGE = "app.whelk.Whelk"
PRODUCTION_ACCESS = False
NOT_PROVISIONED = 78
VERSION_CODE = re.compile(r"[1-9]\d*")


def _module(name: str, file: str):
    spec = importlib.util.spec_from_file_location(name, ROOT / "scripts" / file)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def no_access(step: str, code: str) -> str:
    return (
        f"play-production: Google Play has not granted production access to {PACKAGE}, so the production {step} "
        f"of versionCode {code} cannot run. Closed testing is not affected. When Play grants production access, "
        f"set PRODUCTION_ACCESS = True in scripts/play-production.py."
    )


def held(code: str) -> str:
    return (
        f"play-production: review-android sent versionCode {code} to production review under managed publishing. "
        f"The Play Developer API has no call that publishes a held change. "
        f"In Play Console, open Publishing overview and press Publish changes."
    )


def review(code: str, page: str, version: str, access: bool, run, report=print) -> int:
    if not access:
        print(no_access("review", code))
        return NOT_PROVISIONED
    notes = _module("play_release_notes", "play-release-notes.py")
    entry = notes.entry_for(page, version)
    if entry is None:
        report(f"::error::play-production: release-notes/changelog.html has no entry for {version}. Write it with scripts/changelog-entry.py.")
        return 1
    return run([str(ROOT / "scripts" / "play-upload.sh"), "--assign", code, PACKAGE, "production", notes.notes(entry)])


def live(code: str, access: bool) -> int:
    print(held(code) if access else no_access("publish", code))
    return NOT_PROVISIONED


def self_test() -> int:
    failures = 0

    def expect(condition: bool, label: str) -> None:
        nonlocal failures
        print(f"  {'ok' if condition else 'WRONG'}: {label}")
        failures += 0 if condition else 1

    fixture = _module("play_release_notes", "play-release-notes.py").FIXTURE
    commands = []

    def run(command):
        commands.append(command)
        return 0

    expect(review("1359", fixture, "2026.10.0", False, run) == NOT_PROVISIONED, "review without production access exits 78")
    expect(not commands, "review without production access sends nothing to Play")
    expect("production access" in no_access("review", "1359") and "PRODUCTION_ACCESS" in no_access("review", "1359"), "the 78 names the cause and the repair")
    expect(review("1359", fixture, "2026.10.0", True, run) == 0, "review with production access runs the assign")
    command = commands[-1] if commands else []
    expect(command[1:5] == ["--assign", "1359", PACKAGE, "production"], "review assigns versionCode N to production")
    expect(command[-1].startswith("History follows you"), "review carries the changelog notes")
    reports = []
    expect(review("1359", fixture, "2026.11.0", True, run, reports.append) == 1 and len(commands) == 1, "review with no changelog entry sends nothing")
    expect("2026.11.0" in "".join(reports), "review names the version with no entry")
    expect(live("1359", False) == NOT_PROVISIONED, "live without production access exits 78")
    expect(live("1359", True) == NOT_PROVISIONED and "Publish changes" in held("1359"), "live says how to publish the held change")
    expect(VERSION_CODE.fullmatch("1359") is not None and VERSION_CODE.fullmatch("0") is None, "a versionCode is digits without a leading zero")
    expect(PRODUCTION_ACCESS is False, "production access stays off until Play grants it")
    print("play-production self-test " + ("failed" if failures else "clean (no network)"))
    return 1 if failures else 0


def main() -> int:
    if "--self-test" in sys.argv:
        print("==> play-production self-test")
        return self_test()
    if len(sys.argv) != 3 or sys.argv[1] not in ("review", "live") or VERSION_CODE.fullmatch(sys.argv[2]) is None:
        print("usage: play-production.py review|live <versionCode>", file=sys.stderr)
        return 2
    step, code = sys.argv[1], sys.argv[2]
    if step == "live":
        return live(code, PRODUCTION_ACCESS)
    version = _module("require_changelog_entry", "require-changelog-entry.py").train(MANIFEST.read_text(encoding="utf-8"))
    return review(code, PAGE.read_text(encoding="utf-8"), version, PRODUCTION_ACCESS, lambda command: subprocess.call(command), lambda line: print(line, file=sys.stderr))


if __name__ == "__main__":
    sys.exit(main())
