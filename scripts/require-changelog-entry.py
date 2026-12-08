#!/usr/bin/env python3
"""Refuse a beta, rc or live release that carries no fresh, named changelog entry.

A release must say what changed. The gate reads the newest entry at the top of
release-notes/changelog.html and refuses a beta, rc or live promotion in three
cases:

  - the file has no entry at all;
  - the newest entry is the one the last live release already shipped; or
  - the newest entry's label does not name the build this release ships.

During development the gate does NOT tie the changelog to the build number. The
external version is the build number (ADR-0175), and the build number is the
commit count, so it moves on every commit; a gate that made the entry match it
would make writing the entry change the number it had to match. So from a
development push the gate reads only which entry sits on top, never its number.

At a promotion the build is fixed: the tag names it, and whelk-release.toml at
that commit declares v<build>. A beta, rc or live then also requires the top
entry's label to be that build (v<build>). This is the one place the label and
the build must agree, and it is what keeps the site changelog and the Discord
announcement from naming an older build than the one that shipped. The label is
decoupled while you write, and pinned when you ship.

"Already shipped" means the top entry equals the top entry at the most recent
live tag. A beta that previews the next live keeps the same top entry as that
live will, and both differ from the previous live, so a normal beta and its live
both pass. Promoting the same live twice does not, because its top entry already
went out.
"""
from __future__ import annotations

import os
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
PAGE = ROOT / "release-notes" / "changelog.html"
MANIFEST = ROOT / "whelk-release.toml"
GATED = ("beta", "rc", "live")
MARKER = re.compile(r"<!-- changelog:entry (\S+) -->")
# A clean live tag: the build form v<build> (ADR-0175) or the older date form
# vYYYY.M.D. A tag with a channel or date suffix, such as a -beta or -stable
# tag, is not a live release of a train and is left out.
LIVE_TAG = re.compile(r"^v\d+(\.\d+\.\d+)?$")


def newest(page: str) -> str | None:
    found = MARKER.search(page)
    return found.group(1) if found is not None else None


def train(manifest: str) -> str:
    # The shipping version (ships = true) that train.py stamped into the
    # manifest. The gate no longer reads it, but
    # app-store.py and play-production.py import this helper to name the build.
    for block in re.split(r"\n(?=\[)", manifest):
        if block.startswith("[artifacts.") and re.search(r"^\s*ships\s*=\s*true\s*$", block, re.M):
            version = re.search(r'^\s*version\s*=\s*"([^"]+)"', block, re.M)
            if version is not None:
                return version.group(1)
    raise SystemExit(
        "::error::whelk-release.toml names no shipping artifact (ships = true) with a version, "
        "so no release version can be named."
    )


def _git(*args: str) -> str | None:
    try:
        done = subprocess.run(
            ["git", "-C", str(ROOT), *args],
            capture_output=True,
            text=True,
            check=True,
        )
    except (OSError, subprocess.CalledProcessError):
        return None
    return done.stdout


def last_live_entry() -> str | None:
    listing = _git(
        "for-each-ref", "--sort=-creatordate",
        "--format=%(refname:short)", "refs/tags/v*",
    )
    if listing is None:
        return None
    for tag in listing.splitlines():
        if not LIVE_TAG.match(tag):
            continue
        page = _git("show", f"{tag}:release-notes/changelog.html")
        if page is None:
            continue
        return newest(page)
    return None


def refusal(page: str, channel: str, shipped: str | None) -> str | None:
    if channel not in GATED:
        return None
    top = newest(page)
    if top is None:
        return (
            f"release-notes/changelog.html has no entry, so a {channel} release must "
            f"not run. Write this release's notes as the top entry with "
            f"scripts/changelog-entry.py, merge it to main, and promote that commit."
        )
    if shipped is not None and top == shipped:
        return (
            f"the newest changelog entry ({top}) already shipped in the last live "
            f"release, so a {channel} release must not run. Write this release's "
            f"notes as a new top entry, merge it to main, and promote that commit."
        )
    return None


def build_refusal(page: str, channel: str, version: str | None) -> str | None:
    """Refuse a gated release whose top entry does not name the shipping build.

    `version` is the shipping build's version (train, e.g. 2588.0.0). The label
    it requires is `v<version>`. A development push (no gated channel) and a run
    that cannot read the version are not checked.
    """
    if channel not in GATED or version is None:
        return None
    top = newest(page)
    if top is None:
        return None
    want = f"v{version}"
    if top == want:
        return None
    return (
        f"the newest changelog entry is {top}, but this release ships build {want}. "
        f"The top entry must name the build it ships (ADR-0175), or the site changelog "
        f"and the release announcement name an older build than the one that shipped. "
        f"Relabel the top entry in release-notes/changelog.html to {want} (the "
        f"changelog:entry marker, the plate-no, the section id {want.replace('.', '-')}, "
        f"and the date), regenerate with `xtask build-changelog-feed` and "
        f"`xtask build-changelog-page`, merge to main, and promote that commit."
    )


FIXTURE_NEW = """
<!-- changelog:entry v2026.11.9 -->
<section id="v2026-11-9"><p class="plate-no">v2026.11.9</p><h2>9 November 2026</h2>
<p>The new one.</p></section>
<!-- changelog:entry v2026.11.2 -->
<section id="v2026-11-2"><p class="plate-no">v2026.11.2</p><h2>2 November 2026</h2>
<p>The shipped one.</p></section>
"""
FIXTURE_STALE = """
<!-- changelog:entry v2026.11.2 -->
<section id="v2026-11-2"><p class="plate-no">v2026.11.2</p><h2>2 November 2026</h2>
<p>The shipped one.</p></section>
"""


def self_test() -> int:
    failures = 0

    def expect(condition: bool, label: str) -> None:
        nonlocal failures
        print(f"  {'ok' if condition else 'WRONG'}: {label}")
        failures += 0 if condition else 1

    expect(newest(FIXTURE_NEW) == "v2026.11.9", "the newest entry is the top one")
    expect(newest("") is None, "an empty page has no entry")
    expect(
        refusal(FIXTURE_NEW, "beta", "v2026.11.2") is None,
        "a beta whose top entry is newer than the last live runs",
    )
    expect(
        refusal(FIXTURE_NEW, "live", "v2026.11.2") is None,
        "a live whose top entry is new runs",
    )
    expect(
        refusal(FIXTURE_STALE, "live", "v2026.11.2") is not None,
        "a live whose top entry already shipped is refused",
    )
    expect(
        refusal(FIXTURE_STALE, "beta", "v2026.11.2") is not None,
        "a beta whose top entry already shipped is refused too",
    )
    expect(
        refusal(FIXTURE_NEW, "rc", "v2026.11.2") is None,
        "an rc whose top entry is new runs",
    )
    expect(
        refusal(FIXTURE_STALE, "rc", "v2026.11.2") is not None,
        "an rc whose top entry already shipped is refused too",
    )
    expect(
        refusal(FIXTURE_NEW, "nightly", "v2026.11.2") is None,
        "a nightly is not gated here",
    )
    expect(refusal(FIXTURE_NEW, "", None) is None, "a run with no channel is not gated")
    expect(
        refusal("", "live", None) is not None,
        "a live with no entry at all is refused",
    )
    expect(
        refusal(FIXTURE_NEW, "live", None) is None,
        "a live runs when the last live entry cannot be read",
    )
    shipping = '[artifacts.server]\nversion = "2324.0.0"\nsource = "x"\nships = true\n'
    crate = '[artifacts.core]\nversion = "1.0.0"\nsource = "y"\n'
    expect(train(crate + shipping) == "2324.0.0", "train reads a shipping artifact's version")
    expect(train(shipping + crate) == "2324.0.0", "a non-shipping crate's version is not the train")
    expect(
        re.fullmatch(r"\d+\.\d+\.\d+", train(MANIFEST.read_text(encoding="utf-8"))) is not None,
        "the real manifest names a shipping version",
    )
    expect(
        build_refusal(FIXTURE_NEW, "live", "2026.11.9") is None,
        "a live whose top entry names the shipping build runs",
    )
    expect(
        build_refusal(FIXTURE_NEW, "live", "2588.0.0") is not None,
        "a live whose top entry names an older build than it ships is refused",
    )
    expect(
        build_refusal(FIXTURE_NEW, "rc", "2588.0.0") is not None,
        "an rc that ships a build its top entry does not name is refused too",
    )
    expect(
        build_refusal(FIXTURE_NEW, "nightly", "2588.0.0") is None,
        "a nightly is not held to the build label",
    )
    expect(
        build_refusal(FIXTURE_NEW, "", "2588.0.0") is None,
        "a run with no channel is not held to the build label",
    )
    expect(
        build_refusal(FIXTURE_NEW, "live", None) is None,
        "a live whose build cannot be read is not held to the label",
    )
    expect(
        build_refusal("", "live", "2588.0.0") is None,
        "the no-entry case is left to the entry check, not the build check",
    )
    return 1 if failures else 0


def main() -> int:
    if "--self-test" in sys.argv:
        print("==> require-changelog-entry self-test")
        return self_test()
    channel = os.environ.get("WHELK_CI_CHANNEL", "")
    page = PAGE.read_text(encoding="utf-8")
    problem = refusal(page, channel, last_live_entry())
    if not problem and channel in GATED:
        problem = build_refusal(page, channel, train(MANIFEST.read_text(encoding="utf-8")))
    if problem:
        print(f"::error::{problem}", file=sys.stderr)
        return 1
    if channel in GATED:
        print(
            f"require-changelog-entry: the {channel} release has a fresh changelog "
            f"entry that names the shipping build."
        )
    return 0


if __name__ == "__main__":
    sys.exit(main())
