#!/usr/bin/env python3
"""What CI costs, per job, either side of a date.

Written for RD-558, to answer whether moving to Blacksmith runners was worth
it. Kept because "is CI slower than it was" is a question that recurs and was
being answered by memory.

**Compare jobs, never runs.** This is the whole method, and the reason is a
number this script produced on its first run:

    run-level wall clock, before 938s, after 35s, -96%

That is not a speedup. `ci.yml` is path-filtered, so most runs skip most lanes,
and the two samples contained different work. A run that only touched `site/`
finishes in 35 seconds on any hardware. Comparing run durations across a change
that did not touch path filters measures which files people edited that week.

A job name is the like-for-like unit: `Build and test (Apple)` does the same
work in both samples or it does not appear in both. So the comparison is per
job, on medians, and a job present on only one side is reported separately
rather than folded into a total.

Three more things this refuses to do, each because it would flatter the answer:

  * **A skipped job is not a fast job.** Only `success` is measured. A
    path-filtered skip has a duration near zero and would drag every median
    toward it.
  * **A failed job is not a measurement.** It stopped early, so its duration
    describes where it broke.
  * **The sum of median job time is a cost proxy, not wall clock.** Jobs run in
    parallel, so it says roughly what the runners were rented for, and says
    nothing about how long anybody waited.

A red **run** is not excluded, and that is deliberate. Only the failed job in it
is. Failures concentrate in one lane, so dropping the whole run would throw away
the twenty-odd jobs that passed beside it to exclude one the job filter already
catches.

Usage:

    scripts/ci-timing.py                     # around the Blacksmith migration
    scripts/ci-timing.py --since 2026-08-07T20:36:46Z
    scripts/ci-timing.py --limit 60 --workflow ci.yml
    scripts/ci-timing.py --self-test

Needs `gh`, authenticated. Reads the API only.
"""

from __future__ import annotations

import argparse
import json
import statistics
import subprocess
import sys
from datetime import datetime, timezone

BLACKSMITH_MIGRATION = "2026-08-07T20:36:46Z"

def repo_slug() -> str:
    """The repository `gh` itself resolves from the checkout.

    A constant here would be a second source of truth. `gh run list` below
    reads the remote, so on a fork every run id would come from that repo and
    every jobs fetch would 404 against the hard-coded one, landing on the
    silent skip and exiting with "not enough successful runs", which names the
    wrong cause. Every other caller of this endpoint in the repository reads it
    from context, and so does this.
    """
    out = subprocess.run(
        ["gh", "repo", "view", "--json", "nameWithOwner", "-q", ".nameWithOwner"],
        capture_output=True, text=True,
    )
    return out.stdout.strip() if out.returncode == 0 else ""


def parse_time(value: str | None) -> datetime | None:
    """None for anything unreadable, including a shape `fromisoformat` rejects.

    That call raises rather than returning, so letting it propagate meant the
    written error was reachable only via `--since ""`, while `2026-8-7`,
    `yesterday` and `08/07/2026` all exited on a traceback.
    """
    if not value:
        return None
    try:
        return datetime.fromisoformat(value.replace("Z", "+00:00"))
    except ValueError:
        return None


def durations(jobs: list[dict]) -> dict[str, float]:
    """Seconds per successful job. Everything else is excluded, and why is
    in the module docstring."""
    out: dict[str, float] = {}
    for job in jobs:
        if job.get("conclusion") != "success":
            continue
        started, completed = parse_time(job.get("started_at")), parse_time(
            job.get("completed_at")
        )
        if not started or not completed:
            continue
        seconds = (completed - started).total_seconds()
        if seconds > 0:
            out[job["name"]] = seconds
    return out


def compare(
    before: dict[str, list[float]], after: dict[str, list[float]]
) -> list[tuple[float, str, float, float, int, int]]:
    """Per job, sorted by change. Only jobs seen on both sides.

    A job on one side alone is not a regression or an improvement, it is a lane
    that did not run, and the caller reports those by name instead.
    """
    rows = []
    for name in sorted(set(before) & set(after)):
        b, a = before[name], after[name]
        median_before, median_after = statistics.median(b), statistics.median(a)
        change = (median_after - median_before) / median_before * 100
        rows.append((change, name, median_before, median_after, len(b), len(a)))
    return sorted(rows)


def side_of(created: datetime, boundary: datetime) -> str:
    """Which sample a run belongs to. Hoisted out of `collect` so it can be
    tested: a run misfiled across the boundary produces a plausible table with
    no symptom, which is the failure this file opens by warning about."""
    return "before" if created < boundary else "after"


def gh_json(args: list[str]) -> object | None:
    result = subprocess.run(args, capture_output=True, text=True)
    if result.returncode != 0:
        return None
    try:
        return json.loads(result.stdout)
    except json.JSONDecodeError:
        return None


def collect(workflow: str, branch: str, limit: int, boundary: datetime, cap: int):
    runs = gh_json(
        ["gh", "run", "list", f"--workflow={workflow}", "--branch", branch,
         "--limit", str(limit), "--json", "databaseId,createdAt,conclusion"]
    )
    if runs is None:
        print("could not list runs. Is `gh` authenticated?", file=sys.stderr)
        raise SystemExit(1)

    before: dict[str, list[float]] = {}
    after: dict[str, list[float]] = {}
    counted = {"before": 0, "after": 0}

    slug = repo_slug()
    if not slug:
        print("could not resolve the repository. Is `gh` authenticated?", file=sys.stderr)
        raise SystemExit(1)

    for run in runs:
        created = parse_time(run["createdAt"])
        if created is None:
            continue
        side = side_of(created, boundary)
        if counted[side] >= cap:
            continue
        payload = gh_json(
            ["gh", "api",
             f"repos/{slug}/actions/runs/{run['databaseId']}/jobs?per_page=100"]
        )
        if not payload:
            print(f"could not read jobs for run {run['databaseId']}, skipping it",
                  file=sys.stderr)
            continue
        seen = durations(payload.get("jobs", []))
        if not seen:
            continue
        bucket = before if side == "before" else after
        for name, seconds in seen.items():
            bucket.setdefault(name, []).append(seconds)
        counted[side] += 1

    return before, after, counted


def self_test() -> int:
    """The two rules that make this measurement honest, held as cases."""
    failures = 0

    def case(name: str, ok: bool) -> None:
        nonlocal failures
        print(f"  {'ok  ' if ok else 'FAIL'} {name}")
        if not ok:
            failures += 1

    jobs = [
        {"name": "a", "conclusion": "success",
         "started_at": "2026-08-07T00:00:00Z", "completed_at": "2026-08-07T00:01:00Z"},
        {"name": "skipped one", "conclusion": "skipped",
         "started_at": "2026-08-07T00:00:00Z", "completed_at": "2026-08-07T00:00:00Z"},
        {"name": "failed one", "conclusion": "failure",
         "started_at": "2026-08-07T00:00:00Z", "completed_at": "2026-08-07T00:00:05Z"},
    ]
    seen = durations(jobs)
    case("a successful job is measured", seen.get("a") == 60.0)
    case("a skipped job is excluded, not counted as fast", "skipped one" not in seen)
    case("a failed job is excluded", "failed one" not in seen)

    rows = compare({"both": [100.0], "old only": [50.0]}, {"both": [50.0], "new only": [10.0]})
    case("only jobs on both sides are compared", [r[1] for r in rows] == ["both"])
    case("the change is signed and correct", round(rows[0][0]) == -50)

    boundary = datetime(2026, 8, 7, 20, 36, 46, tzinfo=timezone.utc)
    one_second_before = datetime(2026, 8, 7, 20, 36, 45, tzinfo=timezone.utc)
    case("a run before the boundary is before", side_of(one_second_before, boundary) == "before")
    case("a run on the boundary is after", side_of(boundary, boundary) == "after")
    case("a run after the boundary is after",
         side_of(datetime(2026, 8, 8, tzinfo=timezone.utc), boundary) == "after")

    case("an unreadable --since reads as None", parse_time("2026-8-7") is None)
    case("a readable --since parses", parse_time("2026-08-07T20:36:46Z") is not None)

    print("ci-timing self-test failed" if failures else "ci-timing self-test clean")
    return 1 if failures else 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--since", default=BLACKSMITH_MIGRATION,
                        help="the boundary, ISO 8601. Defaults to the Blacksmith migration.")
    parser.add_argument("--workflow", default="ci.yml")
    parser.add_argument("--branch", default="main")
    parser.add_argument("--limit", type=int, default=200, help="runs to consider")
    parser.add_argument("--cap", type=int, default=12, help="runs to sample per side")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()

    if args.self_test:
        return self_test()

    boundary = parse_time(args.since)
    if boundary is None:
        print(f"could not read --since {args.since!r}", file=sys.stderr)
        return 1
    if boundary.tzinfo is None:
        boundary = boundary.replace(tzinfo=timezone.utc)

    before, after, counted = collect(
        args.workflow, args.branch, args.limit, boundary, args.cap
    )
    if not before or not after:
        empty = "before" if not before else "after"
        print(
            f"no runs with successful jobs on the {empty} side of {args.since}.\n"
            f"The window is the newest {args.limit} runs of {args.workflow} on "
            f"{args.branch}, so widen it with --limit if the boundary is older "
            f"than that.",
            file=sys.stderr,
        )
        return 1

    print(f"{args.workflow} on {args.branch}, boundary {args.since}")
    print(f"runs sampled: {counted['before']} before, {counted['after']} after\n")
    print(f"{'job':<44} {'before':>8} {'after':>8} {'change':>16}  n")
    print("-" * 88)
    for change, name, median_before, median_after, n_b, n_a in compare(before, after):
        word = "faster" if change < 0 else "slower"
        print(
            f"{name:<44} {median_before:>7.0f}s {median_after:>7.0f}s "
            f"{abs(change):>8.0f}% {word:<6} {n_b}/{n_a}"
        )

    for label, names in (
        ("only before", sorted(set(before) - set(after))),
        ("only after", sorted(set(after) - set(before))),
    ):
        if names:
            print(f"\n{label}: {', '.join(names)}")
    print(
        "\nA job on one side only is a lane that did not run in the other sample, "
        "not a change.\nThe module docstring says why run-level wall clock is not "
        "reported here."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
