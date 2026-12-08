#!/usr/bin/env python3
"""Generate release notes from merged PRs between two refs.

Usage:
  release_notes.py --repo getwhelk/whelk --from-ref v2026.8.0 --to-ref <sha> \
      --format github|discord|site

**There is deliberately no `--title`.** It was here, and no format rendered it
once the discord body stopped repeating the embed's heading. The title a reader
sees comes from the caller: `notify_discord.py --title` and the changelog
surfaces. Passing one here now exits 2, which is why the four monthly-train
call sites were changed in the same commit as the flag.

Reads GITHUB_TOKEN from the environment. PR titles are the changelog lines:
write better titles, get better notes.

**The platform mapping is `release-lines.py`'s, not this file's.** The bundle
shipped its own `GROUPS` table with path prefixes beside each heading, and it
was a second answer to a question `release-lines.py` already decides. It was
also wrong on the day it landed: it looked for `apple/`, `ios/` and `macos/`,
and this repository has none of those directories. So the headings, the reader
order and the path filters all come from there, and a line added to
`release-lines.py`'s `FILTERS` reaches the release notes without anybody editing
this file.

A PR is placed by its `platform:*` label when it carries one, because a label
is a person's own answer and beats a guess. Without one its changed paths
decide, which is the fallback the bundle's docstring promised and its code did
not have.
"""
import argparse
import importlib.util
import json
import os
import re
import sys
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent


def _release_lines():
    """`release-lines.py`, whose name is not an importable identifier."""
    path = ROOT / "release-lines.py"
    spec = importlib.util.spec_from_file_location("release_lines", path)
    if spec is None or spec.loader is None:
        sys.exit(f"cannot load {path}, which owns the path-to-platform mapping")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


LINES = _release_lines()

LABELS = {
    "platform:apple": "apple",
    "platform:android": "android",
    "platform:hub": "hub",
    "platform:site": "site",
}
OTHER = "Everything else"


def gh(url: str):
    token = os.environ.get("GITHUB_TOKEN")
    if not token:
        sys.exit(
            "GITHUB_TOKEN is not set. The release lanes pass it as an env: on "
            "the step that calls this script."
        )
    req = urllib.request.Request(url, headers={
        "Authorization": f"Bearer {token}",
        "Accept": "application/vnd.github+json",
        "X-GitHub-Api-Version": "2022-11-28",
    })
    with urllib.request.urlopen(req) as r:
        return json.load(r)


def commits_between(repo: str, from_ref: str, to_ref: str) -> list[dict]:
    """Every commit in the range, paginated, or refuse to write partial notes.

    **`compare` caps `commits` at 250 and does not say so in a way a caller
    reads.** A monthly train covers a month of `main`, which is plausibly more
    than that here, so the unpaginated form drops the oldest commits and the
    notes read as complete. `total_commits` is the whole count whatever one
    page holds, so it is the thing to check against.
    """
    collected: list[dict] = []
    page, total = 1, None
    while True:
        try:
            data = gh(
                f"https://api.github.com/repos/{repo}/compare/"
                f"{from_ref}...{to_ref}?per_page=100&page={page}"
            )
        except urllib.error.HTTPError as failure:
            if failure.code == 404:
                sys.exit(
                    f"GitHub has no range {from_ref}...{to_ref} in {repo}. "
                    "One of those refs does not exist. Check the tag the "
                    "calling lane resolved."
                )
            raise
        total = data.get("total_commits", 0)
        batch = data.get("commits", [])
        collected += batch
        if not batch or len(collected) >= total:
            break
        page += 1
    if total is not None and len(collected) < total:
        sys.exit(
            f"collected {len(collected)} of {total} commits between {from_ref} "
            f"and {to_ref}. Partial notes read as complete ones, so this stops "
            "rather than publishing them."
        )
    return collected


SUBJECT_PR = re.compile(r"\(#(\d+)\)\s*$")


def pr_numbers(repo: str, commits: list[dict]) -> list[int]:
    """The pull requests in the range, cheapest source first.

    The bundle asked GitHub which pull requests contained each commit, which is
    one request per commit: 250+ on a monthly train, against a rate limit, for
    an answer the subject line already carries. `main` also takes rebase-merges,
    and those commits carry no number, so those still ask.
    """
    numbers, seen = [], set()
    for commit in commits:
        subject = commit.get("commit", {}).get("message", "").splitlines()[:1]
        match = SUBJECT_PR.search(subject[0]) if subject else None
        if match:
            found = [int(match.group(1))]
        else:
            found = [
                pr["number"]
                for pr in gh(
                    f"https://api.github.com/repos/{repo}/commits/"
                    f"{commit['sha']}/pulls"
                )
            ]
        for number in found:
            if number not in seen:
                seen.add(number)
                numbers.append(number)
    return numbers


def pull_request(repo: str, number: int) -> dict:
    data = gh(f"https://api.github.com/repos/{repo}/pulls/{number}")
    return {
        "number": number,
        "title": data["title"],
        "labels": [label["name"] for label in data.get("labels", [])],
        "url": data["html_url"],
    }


def changed_paths(repo: str, number: int) -> list[str]:
    """A pull request's files, asked for only when no label answered."""
    try:
        return [
            f["filename"]
            for f in gh(
                f"https://api.github.com/repos/{repo}/pulls/{number}/files"
                "?per_page=100"
            )
        ]
    except urllib.error.HTTPError:
        return []


def merged_prs(repo: str, from_ref: str, to_ref: str) -> list[dict]:
    commits = commits_between(repo, from_ref, to_ref)
    return [pull_request(repo, number) for number in pr_numbers(repo, commits)]


def group(prs: list[dict], repo: str) -> dict[str, list[dict]]:
    """Each pull request under one heading: its label's, else its paths'."""
    filters = LINES.scope_filters()
    out: dict[str, list[dict]] = {}
    for pr in prs:
        line = next(
            (LABELS[label] for label in pr["labels"] if label in LABELS), None
        )
        if line is None and filters:
            line = LINES.classify(changed_paths(repo, pr["number"]), filters)
        heading = LINES.TITLES.get(line, OTHER) if line else OTHER
        out.setdefault(heading, []).append(pr)
    return out


def headings() -> list[str]:
    """The reader order, which is `release-lines.py`'s: clients first."""
    return [LINES.TITLES[flag] for flag in LINES.ORDER if flag in LINES.TITLES]


def render(grouped: dict[str, list[dict]], fmt: str) -> str:
    lines = []
    if fmt == "github":
        for heading in headings() + [OTHER]:
            if heading in grouped:
                lines.append(f"### {heading}\n")
                lines += [f"- {p['title']} (#{p['number']})" for p in grouped[heading]]
                lines.append("")
    elif fmt == "discord":
        for heading in headings() + [OTHER]:
            if heading in grouped:
                lines.append(f"__{heading}__")
                lines += [f"• {p['title']}" for p in grouped[heading][:8]]
                extra = len(grouped[heading]) - 8
                if extra > 0:
                    lines.append(f"• …and {extra} more")
                lines.append("")
    elif fmt == "site":
        for heading, prs in grouped.items():
            for p in prs:
                lines.append(json.dumps({"platform": heading, "title": p["title"], "pr": p["number"]}))
    return "\n".join(lines).strip() + "\n"


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--repo", required=True)
    ap.add_argument("--from-ref", required=True)
    ap.add_argument("--to-ref", required=True)
    ap.add_argument("--format", choices=["github", "discord", "site"], default="github")
    args = ap.parse_args()
    prs = merged_prs(args.repo, args.from_ref, args.to_ref)
    if not prs:
        print(
            f"No merged pull requests between {args.from_ref} and "
            f"{args.to_ref}.",
            file=sys.stderr,
        )
        if args.format != "site":
            sys.stdout.write(
                f"No merged pull requests between `{args.from_ref}` and "
                f"`{args.to_ref}`.\n"
            )
            return
    sys.stdout.write(render(group(prs, args.repo), args.format))


def self_test() -> int:
    """Cases for `render`, which is the half that reaches a person.

    **This script had none, and the bug that followed shipped to Discord**: the
    discord body opened with the same sentence the embed already carried as its
    title, so every announcement repeated itself. Nothing here could fail,
    because nothing here was checked.

    No network: `render` takes grouped pull requests and returns text.
    """
    failures = 0
    grouped = {
        "Apple: iPhone, iPad and Mac": [
            {"title": "Say what arming could cost", "number": 641}
        ],
        OTHER: [{"title": "Drop serde from the lockfile", "number": 638}],
    }

    body = render(grouped, "discord")
    if not body.splitlines()[0].startswith("__"):
        print(f"  self-test: the discord body opens with {body.splitlines()[0]!r}, not a section")
        failures += 1
    if "Say what arming could cost" not in body:
        print("  self-test: the discord body dropped a pull request")
        failures += 1

    if render({}, "discord").strip():
        print("  self-test: an empty range produced a body")
        failures += 1

    github = render(grouped, "github")
    if "### Apple: iPhone, iPad and Mac" not in github or "(#641)" not in github:
        print("  self-test: the github format lost its headings or numbers")
        failures += 1

    if failures:
        print(f"==> {failures} self-test case(s) failed.")
        return 1
    print("release_notes self-test clean (4 cases, no network)")
    return 0


if __name__ == "__main__":
    sys.exit(self_test() if "--self-test" in sys.argv else (main() or 0))
