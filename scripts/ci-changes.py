#!/usr/bin/env python3
from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PATHS = ROOT / "ci" / "paths.toml"
NO_BASE = re.compile(r"^0*$")
MOST_PATHS = 500


def load(path: Path = PATHS) -> dict[str, list[str]]:
    table = tomllib.loads(path.read_text(encoding="utf-8"))
    return {job: list(entry["paths"]) for job, entry in table.items()}


def glob_regex(glob: str) -> re.Pattern[str]:
    out = []
    index = 0
    while index < len(glob):
        if glob.startswith("**", index):
            out.append(".*")
            index += 2
        elif glob[index] == "*":
            out.append("[^/]*")
            index += 1
        elif glob[index] == "?":
            out.append("[^/]")
            index += 1
        else:
            out.append(re.escape(glob[index]))
            index += 1
    return re.compile("".join(out) + r"\Z")


def selected(globs: list[str], changed: list[str]) -> bool:
    patterns = [glob_regex(glob) for glob in globs]
    return any(pattern.match(path) for path in changed for pattern in patterns)


def diff(base: str, head: str) -> list[str] | None:
    if not base or NO_BASE.match(base):
        return None
    merge_base = subprocess.run(
        ["git", "-C", str(ROOT), "merge-base", base, head],
        capture_output=True, text=True, check=False, stdin=subprocess.DEVNULL,
    )
    if merge_base.returncode != 0:
        return None
    names = subprocess.run(
        ["git", "-C", str(ROOT), "diff", "--name-only", merge_base.stdout.strip(), head],
        capture_output=True, text=True, check=False, stdin=subprocess.DEVNULL,
    )
    if names.returncode != 0:
        return None
    return [line for line in names.stdout.splitlines() if line]


def plan(jobs: dict[str, list[str]], changed: list[str] | None, select: set[str] | None) -> dict[str, bool]:
    if select is not None:
        unknown = select - set(jobs)
        if unknown:
            raise ValueError(
                f"{', '.join(sorted(unknown))} is not a job in ci/paths.toml. "
                f"Name one of: {', '.join(jobs)}."
            )
        return {job: job in select for job in jobs}
    if changed is None:
        return {job: True for job in jobs}
    return {job: selected(globs, changed) for job, globs in jobs.items()}


def emit(lines: list[str]) -> None:
    for line in lines:
        print(line)
    target = os.environ.get("GITHUB_OUTPUT")
    if target:
        with open(target, "a", encoding="utf-8") as out:
            out.write("".join(f"{line}\n" for line in lines))


def apple_ui_classes(changed: list[str] | None) -> str:
    if changed is None:
        return "*"
    classes: list[str] = []
    for path in changed:
        if path.startswith("WhelkUITests/") and path.endswith("UITests.swift"):
            name = Path(path).stem
            if name not in classes:
                classes.append(name)
    return ",".join(classes)


def outputs(result: dict[str, bool], changed: list[str] | None) -> list[str]:
    lines = [f"{job}={'true' if run else 'false'}" for job, run in result.items()]
    listed = changed if changed is not None and len(changed) <= MOST_PATHS else []
    lines.append(f"changed_paths={' '.join(listed)}")
    lines.append(f"apple_ui_classes={apple_ui_classes(changed)}")
    return lines


def self_test() -> int:
    failures = 0

    def check(condition: bool, message: str) -> None:
        nonlocal failures
        if not condition:
            print(f"  self-test: {message}")
            failures += 1

    check(bool(glob_regex("whelk-core/**").match("whelk-core/src/lib.rs")), "** crosses directories")
    check(not glob_regex("whelk-core/**").match("whelk-core-x/src/lib.rs"), "a sibling prefix is not a match")
    check(bool(glob_regex("scripts/*.sh").match("scripts/a.sh")), "* matches a file name")
    check(not glob_regex("scripts/*.sh").match("scripts/x/a.sh"), "* does not cross a directory")
    check(bool(glob_regex("**").match("any/path")), "** alone matches every path")
    check(not glob_regex("Cargo.toml").match("linux/Cargo.toml"), "a plain path matches only itself")
    check(bool(glob_regex("a?c").match("abc")), "? matches one character")

    jobs = {"rust": ["whelk-core/**"], "eval": ["eval/**"]}
    check(plan(jobs, ["eval/x.ts"], None) == {"rust": False, "eval": True}, "a diff selects its jobs")
    check(plan(jobs, None, None) == {"rust": True, "eval": True}, "an unknown diff selects every job")
    check(plan(jobs, [], None) == {"rust": False, "eval": False}, "an empty diff selects nothing")
    check(plan(jobs, ["eval/x.ts"], {"rust"}) == {"rust": True, "eval": False}, "a selection wins over the diff")
    try:
        plan(jobs, None, {"nope"})
        check(False, "an unknown job name was accepted")
    except ValueError:
        pass
    check(diff("", "HEAD") is None, "no base is an unknown diff")
    check(diff("0" * 40, "HEAD") is None, "the all-zero base of a new branch is an unknown diff")

    check("changed_paths=" in outputs({"rust": True}, ["a"] * (MOST_PATHS + 1)),
          "a very large diff passes no path list, so the rust job runs in full")
    check(apple_ui_classes(["WhelkUITests/ChatFlowUITests.swift"]) == "ChatFlowUITests",
          "a changed UI test file selects its class")
    check(apple_ui_classes(["WhelkUITests/TypingSupport.swift"]) == "",
          "a helper file selects no class")
    check(apple_ui_classes([]) == "", "a diff with no UI test file selects no class")
    check(apple_ui_classes(None) == "*", "an unknown diff runs every UI test class")
    check(apple_ui_classes(["Whelk/Views/ChatView.swift"]) == "",
          "an app change selects no UI test class")

    real = load()
    check(bool(real), "ci/paths.toml names no job")
    for job, globs in real.items():
        check(bool(globs), f"{job} has no paths")

    if failures:
        print(f"==> {failures} self-test case(s) failed.")
        return 1
    print("ci-changes self-test clean")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--base", default="")
    parser.add_argument("--head", default="HEAD")
    parser.add_argument("--all", action="store_true")
    parser.add_argument("--select", default="")
    parser.add_argument("--job")
    args = parser.parse_args()
    if args.self_test:
        return self_test()
    jobs = load()
    try:
        if args.job:
            changed = [line.strip() for line in sys.stdin if line.strip()]
            return 0 if plan(jobs, changed, None if args.job in jobs else {args.job})[args.job] else 1
        select = set(args.select.split()) if args.select.strip() else None
        changed = None if args.all else diff(args.base, args.head)
        emit(outputs(plan(jobs, changed, select), changed))
    except ValueError as refusal:
        print(f"ci-changes: {refusal}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
