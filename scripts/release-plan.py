#!/usr/bin/env python3
from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TRAIN = ROOT / "scripts" / "train.py"
WORKFLOW = "release.yml"
PROMOTED = ("beta", "rc", "live")


@dataclass
class Plan:
    channel: str
    build: str
    nightly: bool
    promote: bool
    review: bool
    skip: bool
    inputs_from: str

    def lines(self) -> list[str]:
        flag = lambda value: "true" if value else "false"
        return [
            f"channel={self.channel}",
            f"build={self.build}",
            f"nightly={flag(self.nightly and not self.skip)}",
            f"promote={flag(self.promote)}",
            f"review={flag(self.review)}",
            f"inputs_from={self.inputs_from}",
        ]


def train(*args: str) -> str:
    done = subprocess.run(
        [sys.executable, str(TRAIN), *args],
        capture_output=True, text=True, check=False, stdin=subprocess.DEVNULL,
    )
    if done.returncode != 0:
        raise ValueError(done.stderr.strip() or f"train.py {' '.join(args)} failed")
    return done.stdout.strip()


def stages(channel: str, stage: str) -> tuple[bool, bool, bool]:
    if stage not in ("release", "review"):
        raise ValueError(f"the stage is {stage!r}, and a release run takes release or review")
    if channel == "nightly":
        if stage == "review":
            raise ValueError("main has no review stage. Run the review stage at a beta or rc tag.")
        return True, False, False
    if stage == "review":
        if channel not in ("beta", "rc"):
            raise ValueError(f"App Store and Play review take a beta or rc tag, and this run is {channel}")
        return False, False, True
    if channel == "rc":
        return False, False, True
    return False, True, False


def runs_at(repository: str, sha: str) -> list[dict]:
    done = subprocess.run(
        ["gh", "api", "--paginate",
         f"repos/{repository}/actions/workflows/{WORKFLOW}/runs?head_sha={sha}&per_page=100",
         "--jq", ".workflow_runs[]"],
        capture_output=True, text=True, check=False, stdin=subprocess.DEVNULL,
    )
    if done.returncode != 0:
        raise ValueError(f"the GitHub API did not list the {WORKFLOW} runs at {sha[:12]}: {done.stderr.strip()}")
    return [json.loads(line) for line in done.stdout.splitlines() if line.strip()]


def nightly_runs(runs: list[dict], current: str) -> list[dict]:
    found = [
        run for run in runs
        if str(run.get("id")) != current
        and run.get("head_branch") == "main"
        and run.get("event") in ("schedule", "workflow_dispatch")
        and run.get("status") == "completed"
    ]
    return sorted(found, key=lambda run: run.get("run_started_at") or "", reverse=True)


def already_shipped(runs: list[dict]) -> bool:
    return any(run.get("conclusion") == "success" for run in runs)


def plan(ref: str, stage: str, event: str, runs: list[dict] | None) -> Plan:
    channel = train("channel", "--ref", ref)
    nightly, promote, review = stages(channel, stage)
    counted = train("build-number")
    build = train("build", "--ref", ref, "--build", counted)
    if channel in PROMOTED and build != counted:
        raise ValueError(
            f"{ref} names build {build}, and the commit it tags is build {counted}. "
            f"Tag the commit whose build number is {build}: python3 scripts/train.py build-number."
        )
    found = nightly_runs(runs or [], os.environ.get("GITHUB_RUN_ID", ""))
    skip = nightly and event == "schedule" and already_shipped(found)
    inputs_from = str(found[0]["id"]) if promote and found else ""
    return Plan(channel, counted, nightly, promote, review, skip, inputs_from)


def self_test() -> int:
    failures = 0

    def check(condition: bool, message: str) -> None:
        nonlocal failures
        if not condition:
            print(f"  self-test: {message}")
            failures += 1

    check(stages("nightly", "release") == (True, False, False), "main runs the nightly")
    check(stages("beta", "release") == (False, True, False), "a beta tag runs the promotion")
    check(stages("rc", "release") == (False, False, True), "an rc tag runs only the review")
    check(stages("live", "release") == (False, True, False), "a live tag runs the promotion")
    check(stages("beta", "review") == (False, False, True), "the review stage at a beta tag runs the review")
    for channel, stage in (("nightly", "review"), ("live", "review"), ("beta", "other")):
        try:
            stages(channel, stage)
            check(False, f"{channel} with stage {stage} was planned")
        except ValueError:
            pass

    runs = [
        {"id": 1, "head_branch": "main", "event": "schedule", "status": "completed",
         "conclusion": "failure", "run_started_at": "2026-12-01T12:00:00Z"},
        {"id": 2, "head_branch": "main", "event": "schedule", "status": "completed",
         "conclusion": "success", "run_started_at": "2026-12-02T12:00:00Z"},
        {"id": 3, "head_branch": "beta-1", "event": "push", "status": "completed",
         "conclusion": "success", "run_started_at": "2026-12-03T12:00:00Z"},
        {"id": 4, "head_branch": "main", "event": "schedule", "status": "in_progress",
         "conclusion": None, "run_started_at": "2026-12-04T12:00:00Z"},
    ]
    found = nightly_runs(runs, "9")
    check([run["id"] for run in found] == [2, 1], "only completed main runs are nightly inputs, newest first")
    check(already_shipped(found), "a successful nightly at the commit skips the next schedule")
    check(not already_shipped(nightly_runs(runs[:1], "9")), "a failed nightly does not skip the next one")
    check(nightly_runs(runs, "2") == [runs[0]], "the current run is not its own input")

    if failures:
        print(f"==> {failures} self-test case(s) failed.")
        return 1
    print("release-plan self-test clean (no network)")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--ref", default=os.environ.get("GITHUB_REF", ""))
    parser.add_argument("--sha", default=os.environ.get("GITHUB_SHA", ""))
    parser.add_argument("--stage", default="release")
    parser.add_argument("--event", default=os.environ.get("GITHUB_EVENT_NAME", ""))
    parser.add_argument("--repository", default=os.environ.get("GITHUB_REPOSITORY", ""))
    parser.add_argument("--offline", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        return self_test()
    try:
        runs = None if args.offline else runs_at(args.repository, args.sha)
        result = plan(args.ref, args.stage or "release", args.event, runs)
    except ValueError as refusal:
        print(f"::error::release-plan: {refusal}", file=sys.stderr)
        return 1
    lines = result.lines()
    print("\n".join(lines))
    target = os.environ.get("GITHUB_OUTPUT")
    if target:
        with open(target, "a", encoding="utf-8") as out:
            out.write("".join(f"{line}\n" for line in lines))
    return 0


if __name__ == "__main__":
    sys.exit(main())
