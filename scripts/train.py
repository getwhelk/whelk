#!/usr/bin/env python3
from __future__ import annotations

import argparse
import datetime as dt
import os
import re
import subprocess
import sys
import tomllib
import xml.etree.ElementTree as ET
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent

APPLE_PROJECT = REPO_ROOT / "project.yml"
ANDROID_GRADLE = REPO_ROOT / "android/app/build.gradle.kts"
WORKSPACE_LOCK = REPO_ROOT / "Cargo.lock"
SERVER_CARGO = REPO_ROOT / "whelk-server/Cargo.toml"
LINUX_CARGO = REPO_ROOT / "linux/Cargo.toml"
TUI_CARGO = REPO_ROOT / "whelk-tui/Cargo.toml"
CLI_CARGO = REPO_ROOT / "whelk-cli/Cargo.toml"
LIBWHELK_CARGO = REPO_ROOT / "libwhelk/Cargo.toml"
LIBWHELK_PYPROJECT = REPO_ROOT / "libwhelk/python/pyproject.toml"
LIBWHELK_JS_PKG = REPO_ROOT / "libwhelk/js/package.json"
LIBWHELK_NODE_PKG = REPO_ROOT / "libwhelk/node/package.json"
LIBWHELK_NODE_LOCK = REPO_ROOT / "libwhelk/node/package-lock.json"

NODE_LOCK_SELF_VERSION = re.compile(
    r'("name": "@getwhelk/core-node",\n\s*"version": ")[\d.]+'
)
LINUX_METAINFO = REPO_ROOT / "linux/packaging/app.whelk.Whelk.metainfo.xml"
MANIFEST = REPO_ROOT / "whelk-release.toml"
CHANGELOG = REPO_ROOT / "release-notes/changelog.html"
CHANGELOG_TOP = re.compile(r"<!-- changelog:entry (\S+) -->")

REWRITES = (
    (APPLE_PROJECT, r'(^\s*MARKETING_VERSION:\s*")[^"]+'),
    (ANDROID_GRADLE, r'(versionName\s*=\s*")[\d.]+'),
    (SERVER_CARGO, r'(^\[package\](?:[^\[]*?\n)version\s*=\s*")[\d.]+'),
    (WORKSPACE_LOCK, r'(^name = "whelk-server"\nversion = ")[^"]*'),
    (LINUX_CARGO, r'(^\[package\](?:[^\[]*?\n)version\s*=\s*")[\d.]+'),
    (WORKSPACE_LOCK, r'(^name = "whelk-linux"\nversion = ")[^"]*'),
    (TUI_CARGO, r'(^\[package\](?:[^\[]*?\n)version\s*=\s*")[\d.]+'),
    (WORKSPACE_LOCK, r'(^name = "whelk-tui"\nversion = ")[^"]*'),
    (CLI_CARGO, r'(^\[package\](?:[^\[]*?\n)version\s*=\s*")[\d.]+'),
    (WORKSPACE_LOCK, r'(^name = "whelk-cli"\nversion = ")[^"]*'),
    (LIBWHELK_CARGO, r'(^\[package\](?:[^\[]*?\n)version\s*=\s*")[\d.]+'),
    (WORKSPACE_LOCK, r'(^name = "libwhelk"\nversion = ")[^"]*'),
    (LIBWHELK_PYPROJECT, r'(^\[project\](?:[^\[]*?\n)version\s*=\s*")[\d.]+'),
    (LIBWHELK_JS_PKG, r'(^\s*"version":\s*")[\d.]+'),
    (LIBWHELK_NODE_PKG, r'(^\s*"version":\s*")[\d.]+'),
)


# The version follows from the build number (ADR-0175). The build number is the
# commit count on main. The external version is "<build>.0.0": one integer that
# only increases, with the two trailing zeros that keep it a valid semantic
# version for cargo, npm and the App Store. No date enters the version. A beta,
# rc or live tag names the build: beta-<build>, rc-<build> and v<build>. The rc
# tag is the submit-for-review stage between beta and live (SCR-1631). All three
# tags sit on the same commit, so each tag's build equals the commit count.
CHANNELS = {"refs/heads/main": "nightly"}
VERSION = re.compile(r"(\d+)\.(\d+)\.(\d+)")
BETA_TAG = re.compile(r"refs/tags/beta-(\d+)")
RC_TAG = re.compile(r"refs/tags/rc-(\d+)")
LIVE_TAG = re.compile(r"refs/tags/v(\d+)")
CHANNEL_TAGS = ((BETA_TAG, "beta"), (RC_TAG, "rc"), (LIVE_TAG, "live"))


def train_version(build: str) -> str:
    if not build.isdigit():
        raise ValueError(
            f"the build number must be digits, not {build or 'empty'}. "
            f"Run `python3 scripts/train.py build-number` in a checkout with full history, "
            f"or set WHELK_CI_BUILD."
        )
    return f"{build}.0.0"


def version_date(version: str) -> dt.date | None:
    match = VERSION.fullmatch(version)
    if match is None:
        return None
    try:
        return dt.date(*(int(part) for part in match.groups()))
    except ValueError:
        return None


def channel_for(ref: str) -> str:
    channel = CHANNELS.get(ref)
    if channel is not None:
        return channel
    for pattern, tag_channel in CHANNEL_TAGS:
        if pattern.fullmatch(ref):
            return tag_channel
    raise ValueError(
        f"{ref or 'no ref'} is not main or a beta-<build>, rc-<build> or v<build> tag, so no "
        f"channel follows from it. Run the lane at refs/heads/main for nightly, or promote "
        f"a commit to a beta-<build>, rc-<build> or v<build> tag."
    )


def _env_build() -> str | None:
    return os.environ.get("WHELK_CI_BUILD") or None


def _git(*args: str) -> str:
    done = subprocess.run(
        ["git", "-C", str(REPO_ROOT), *args],
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
        check=False,
    )
    if done.returncode != 0:
        raise ValueError(
            f"git {' '.join(args)} failed, so no build number follows. Run it in a checkout "
            f"with full history (actions/checkout with fetch-depth: 0), or set WHELK_CI_BUILD."
        )
    return done.stdout.strip()


def build_scheme(manifest: str | None = None) -> tuple[int, str]:
    text = MANIFEST.read_text() if manifest is None else manifest
    table = tomllib.loads(text).get("build")
    if not isinstance(table, dict):
        raise ValueError("whelk-release.toml has no [build] table with offset and legacy_root")
    offset, legacy_root = table.get("offset"), table.get("legacy_root")
    if not isinstance(offset, int) or offset < 0 or not isinstance(legacy_root, str):
        raise ValueError(
            "whelk-release.toml [build] needs an integer offset and a legacy_root commit"
        )
    return offset, legacy_root


def numbered(count: int, roots: list[str], offset: int, legacy_root: str) -> int:
    if legacy_root not in roots:
        return offset + count
    if count >= offset:
        raise ValueError(
            f"the history that starts at {legacy_root[:12]} has {count} commits, and "
            f"whelk-release.toml [build] offset is {offset}. A fresh history would then "
            f"number its first build {offset + 1}, below a build that already shipped. "
            f"Raise offset above {count}, then run again."
        )
    return count


def _git_build() -> str:
    count = _git("rev-list", "--count", "HEAD")
    roots = _git("rev-list", "--max-parents=0", "HEAD").split()
    if not count.isdigit():
        raise ValueError(f"git rev-list --count HEAD gave {count or 'nothing'}, not a count")
    offset, legacy_root = build_scheme()
    return str(numbered(int(count), roots, offset, legacy_root))


def build_for(ref: str, explicit: str | None = None) -> str:
    for pattern, _ in CHANNEL_TAGS:
        match = pattern.fullmatch(ref)
        if match is not None:
            return match.group(1)
    if channel_for(ref) == "nightly":
        build = explicit or _env_build() or _git_build()
        if not build.isdigit():
            raise ValueError(
                f"a nightly needs its build number, and the run gave {build or 'none'}. "
                f"`python3 scripts/train.py build-number` gives it."
            )
        return build
    raise ValueError(f"{ref or 'no ref'} names no build.")


def version_for(ref: str, explicit: str | None = None) -> str:
    return train_version(build_for(ref, explicit))


def release_for(ref: str, version: str, build: str) -> str:
    channel = channel_for(ref)
    if channel == "nightly":
        if not build.isdigit():
            raise ValueError(
                f"a nightly of {version} needs its build number, and the run gave {build or 'none'}. "
                f"`python3 scripts/train.py build-number` gives it."
            )
        return f"{version}-{build}"
    tag_build = build_for(ref)
    expected = train_version(tag_build)
    if version != expected:
        raise ValueError(
            f"{ref} names build {tag_build}, so version {expected}, but the tree at that tag "
            f"declares {version}. Promote a commit whose build count is {tag_build}."
        )
    return version if channel == "live" else f"{version}-{tag_build}"


# A beta, rc or live promotion pins the top changelog entry's label to the build
# it ships (ADR-0191). A development push does not: the build number moves on
# every commit, so the label stays decoupled while the entry is written.
PROMOTE_CHANNELS = ("beta", "rc", "live")


def stamp(ref: str, explicit: str | None = None) -> str:
    version = version_for(ref, explicit)
    channel = channel_for(ref)
    set_versions(version, development=channel != "live")
    if channel in PROMOTE_CHANNELS:
        relabel_changelog(version)
    return version


def _changelog_slug(tag: str) -> str:
    return re.sub(r"[^a-z0-9]+", "-", tag.lower()).strip("-")


def _relabel_top_entry(text: str, tag: str, date: str) -> str | None:
    """Relabel the top changelog entry to `tag` and `date`.

    The entry's prose is this release's notes; only its version label and its
    date come from the shipping build at promote. Rewrites the four tokens that
    name the top entry: the changelog:entry marker, the section id, the plate-no
    and the date. Returns the new text, or None when the top entry already names
    `tag`. Raises ValueError when the file has no top entry, or the entry is
    missing one of the four tokens.
    """
    top = CHANGELOG_TOP.search(text)
    if top is None:
        raise ValueError("release-notes/changelog.html has no changelog:entry marker")
    if top.group(1) == tag:
        return None
    head, body = text[: top.start()], text[top.start() :]
    body, marker = re.subn(
        r"<!-- changelog:entry \S+ -->", f"<!-- changelog:entry {tag} -->", body, count=1
    )
    body, anchor = re.subn(
        r'(<section[^>]*\sid=")[^"]*(")', rf"\g<1>{_changelog_slug(tag)}\g<2>", body, count=1
    )
    body, plate = re.subn(
        r'(<p class="plate-no">)[^<]*(</p>)', rf"\g<1>{tag}\g<2>", body, count=1
    )
    body, when = re.subn(r"(<h2>)[^<]*(</h2>)", rf"\g<1>{date}\g<2>", body, count=1)
    if not (marker == anchor == plate == when == 1):
        raise ValueError(
            "the top changelog entry is missing its marker, section id, plate-no or date"
        )
    return head + body


def relabel_changelog(version: str, today: dt.date | None = None) -> bool:
    """Stamp the top changelog entry with v<version> and today's date.

    Idempotent: a top entry already named v<version> is left untouched, so a
    re-run and a second release lane never move the date. Returns True when it
    wrote the file. The caller regenerates the feed and the site page when the
    committed derived files must match (a lane with the toolchain).
    """
    tag = f"v{version}"
    today = today or dt.datetime.now(dt.timezone.utc).date()
    date = f"{today.day} {today:%B %Y}"
    try:
        new = _relabel_top_entry(CHANGELOG.read_text(), tag, date)
    except ValueError as why:
        sys.exit(
            f"train.py: {why}, so a {tag} release cannot name its build in the changelog. "
            f"Draft the entry with scripts/changelog-entry.py, then promote."
        )
    if new is None:
        return False
    CHANGELOG.write_text(new)
    print(f"  {CHANGELOG.relative_to(REPO_ROOT)} -> {tag} ({date})", file=sys.stderr)
    return True


def _regenerate_changelog() -> None:
    """Rebuild the feed and the site page from the relabeled source.

    Runs the generators the build-changelog-feed and build-changelog-page gates
    check, so the committed derived files match the relabeled source. Needs the
    Rust toolchain (scripts/xtask.sh), which the gates image carries.
    """
    for generator in ("build-changelog-feed", "build-changelog-page"):
        subprocess.run(
            ["sh", str(REPO_ROOT / "scripts" / "xtask.sh"), generator],
            cwd=REPO_ROOT,
            stdin=subprocess.DEVNULL,
            check=True,
        )


def _rewrite(path: Path, pattern: str, replacement: str, version: str) -> None:
    if not path.exists():
        sys.exit(f"no such file: {path}")
    text = path.read_text()
    new, n = re.subn(pattern, replacement.format(v=version), text, count=1, flags=re.M)
    if n == 0:
        sys.exit(f"version pattern not found in {path}")
    path.write_text(new)
    print(f"  {path.relative_to(REPO_ROOT)} -> {version}", file=sys.stderr)


def _add_appstream_release(
    version: str, today: dt.date | None = None, development: bool = False
) -> None:
    if not LINUX_METAINFO.exists():
        sys.exit(f"no such file: {LINUX_METAINFO}")
    text = LINUX_METAINFO.read_text()
    listed = _appstream_listing(text, version, today or dt.date.today(), development)
    if listed == text:
        print(f"  {LINUX_METAINFO.relative_to(REPO_ROOT)} already names {version}",
              file=sys.stderr)
        return
    LINUX_METAINFO.write_text(listed)
    print(f"  {LINUX_METAINFO.relative_to(REPO_ROOT)} -> {version}", file=sys.stderr)


def _appstream_listing(text: str, version: str, today: dt.date, development: bool) -> str:
    kept = _without_abandoned(text, version) if development else text
    listed = _appstream_with_release(kept, version, today, development=development)
    return kept if listed is None else listed


def _without_abandoned(text: str, version: str) -> str:
    def abandoned(match: re.Match) -> str:
        return "" if _version_key(match.group(1)) > _version_key(version) else match.group(0)

    return re.sub(
        r'^[ \t]*<release version="([^"]+)" type="development"[^>]*/>\n', abandoned, text, flags=re.M
    )


def _version_key(version: str) -> tuple[int, ...]:
    parts = []
    for part in version.split("."):
        if not part.isdigit():
            return (-1,)
        parts.append(int(part))
    return tuple(parts)


def _appstream_with_release(
    text: str, version: str, today: dt.date, development: bool = False
) -> str | None:
    existing = re.search(
        rf'^[ \t]*<release version="{re.escape(version)}"[^>]*/>\n', text, re.M
    )
    if existing is not None and not development and 'type="development"' in existing.group(0):
        stamped = f'    <release version="{version}" date="{today}"/>\n'
        return text[: existing.start()] + stamped + text[existing.end() :]
    if f'<release version="{version}"' in text:
        return None
    entry = (
        f'    <release version="{version}" type="development" date="{today}"/>\n'
        if development
        else f'    <release version="{version}" date="{today}"/>\n'
    )
    older = None
    for match in re.finditer(r'^[ \t]*<release version="([^"]+)"', text, re.M):
        if _version_key(match.group(1)) < _version_key(version):
            older = match.start()
            break
    if older is not None:
        return text[:older] + entry + text[older:]
    closing = re.search(r"^[ \t]*</releases>", text, re.M)
    if closing is None:
        sys.exit(
            f"{LINUX_METAINFO} has no <releases> block to add {version} to; "
            "release-linux.yml's check job would refuse every train"
        )
    return text[: closing.start()] + entry + text[closing.start() :]


def set_versions(version: str, development: bool = False) -> None:
    for path, pattern in REWRITES:
        _rewrite(path, pattern, r"\g<1>{v}", version)
    if LIBWHELK_NODE_LOCK.exists():
        text = LIBWHELK_NODE_LOCK.read_text()
        text, hits = NODE_LOCK_SELF_VERSION.subn(rf"\g<1>{version}", text)
        if hits != 2:
            sys.exit(
                "libwhelk/node/package-lock.json: expected two self-version fields "
                f"to rewrite, found {hits}; npm ci would refuse a lockfile whose "
                "version disagrees with package.json"
            )
        LIBWHELK_NODE_LOCK.write_text(text)
        print(f"  libwhelk/node/package-lock.json -> {version}", file=sys.stderr)
    _add_appstream_release(version, development=development)
    if MANIFEST.exists():
        text = MANIFEST.read_text()
        for artifact in ("apple", "android", "server", "linux", "tui", "cli", "libwhelk"):
            text, hits = re.subn(
                rf'(^\[artifacts\.{artifact}\]\s*\nversion\s*=\s*")[^"]*',
                rf"\g<1>{version}", text, count=1, flags=re.M)
            if hits == 0:
                sys.exit(
                    f"whelk-release.toml has no [artifacts.{artifact}] version to rewrite; "
                    "xtask lint-versions would refuse the tree after this bump"
                )
        MANIFEST.write_text(text)


def self_test() -> int:
    failures = 0

    def check(condition: bool, message: str) -> None:
        nonlocal failures
        if not condition:
            print(f"  self-test: {message}")
            failures += 1

    for path, pattern in REWRITES:
        check(path.exists(), f"{path} is gone, so a bump would exit half-done")
        if path.exists():
            _, hits = re.subn(pattern, r"\g<1>0.0.0", path.read_text(), count=1, flags=re.M)
            check(hits == 1, f"{path.name} has no version this script can rewrite")

    check(LIBWHELK_NODE_LOCK.exists(),
          f"{LIBWHELK_NODE_LOCK} is gone, so a bump would leave the node lockfile behind")
    if LIBWHELK_NODE_LOCK.exists():
        _, hits = NODE_LOCK_SELF_VERSION.subn(r"\g<1>0.0.0", LIBWHELK_NODE_LOCK.read_text())
        check(hits == 2,
              "the node lockfile no longer has exactly two self-version fields; a bump "
              "would leave it disagreeing with package.json and npm ci would refuse it")

    manifest = MANIFEST.read_text()
    for artifact in ("apple", "android", "server", "linux", "tui", "cli", "libwhelk"):
        check(
            re.search(rf'^\[artifacts\.{artifact}\]\s*\nversion\s*=\s*"', manifest, re.M)
            is not None,
            f"whelk-release.toml has no [artifacts.{artifact}] version to rewrite",
        )

    listing = LINUX_METAINFO.read_text()
    day = dt.date(2026, 9, 1)
    unshippable = "9999.1.0"
    added = _appstream_with_release(listing, unshippable, day)
    check(added is not None, "a version the listing does not name was not added")
    if added is not None:
        check(f'<release version="{unshippable}" date="2026-09-01"/>' in added,
              "the entry does not carry the version and the date")
        first = re.search(r'<release version="([^"]*)"', added)
        check(first is not None and first.group(1) == unshippable,
              "the new entry is not the first one the check job will read")

        check(_appstream_with_release(added, unshippable, day) is None,
              "a second run would write the version twice")
        check("<p>The first Linux release.</p>" in added,
              "adding an entry dropped an existing release's description")
        try:
            ET.fromstring(added)
        except ET.ParseError as error:
            check(False, f"the listing stopped being XML: {error}")

    ordered = _appstream_with_release(listing, "9999.1.0", day)
    if ordered is not None:
        late = _appstream_with_release(ordered, "9998.1.0", day)
        check(late is not None, "an older version the listing does not name was not added")
        if late is not None:
            versions = re.findall(r'<release version="([^"]*)"', late)
            check(versions[:2] == ["9999.1.0", "9998.1.0"],
                  f"an older entry was not placed below the newer one: {versions[:3]}")
            check(_version_key("2113.0.0") > _version_key("2112.0.0") > _version_key("1.0.0"),
                  "build versions do not order as numbers, so entries would be misplaced")

    ahead_of_main = _appstream_with_release(listing, "9999.2.0", day, development=True)
    if ahead_of_main is not None:
        moved = _appstream_listing(ahead_of_main, "9999.1.0", day, development=True)
        check('<release version="9999.2.0"' not in moved,
              "main moved below a development entry and the listing kept it, so the newest entry is not main's version")
        first = re.search(r'<release version="([^"]*)"', moved)
        check(first is not None and first.group(1) == "9999.1.0",
              "after main moved down, its version is not the first entry the check job reads")
        check(_without_abandoned(listing, "9999.1.0") == listing,
              "pruning removed an entry that is not a development entry ahead of main")

    check(_appstream_with_release(listing, "1.0.0", day) is None,
          "a version the listing already names was written a second time")

    legacy = "a" * 40
    check(numbered(2601, [legacy], 2700, legacy) == 2601,
          "the legacy history keeps its commit count as the build number")
    check(numbered(1, ["b" * 40], 2700, legacy) == 2701,
          "a fresh history adds the offset, so its first build is above every legacy build")
    check(numbered(5, ["b" * 40], 2700, legacy) > numbered(2699, [legacy], 2700, legacy),
          "the fresh history numbers every build above the last legacy build")
    try:
        numbered(2700, [legacy], 2700, legacy)
        check(False, "a legacy count that reached the offset was given a build number")
    except ValueError:
        pass
    offset, legacy_root = build_scheme()
    check(len(legacy_root) == 40, "whelk-release.toml [build] legacy_root is not a full commit id")
    check(offset > 0, "whelk-release.toml [build] offset is not above zero")
    try:
        build_scheme("[artifacts.apple]\nversion = \"1\"\n")
        check(False, "a manifest with no [build] table was accepted")
    except ValueError:
        pass

    # The version follows from the build number (ADR-0175).
    check(train_version("2113") == "2113.0.0", "the build number becomes <build>.0.0")
    for build in ("", "2113.0", "12a", "v2113"):
        try:
            train_version(build)
            check(False, f"{build or 'an empty build'} was given a version")
        except ValueError:
            pass

    check(version_for("refs/heads/main", "2113") == "2113.0.0",
          "main builds the version of its build number")
    check(version_for("refs/tags/beta-2113") == "2113.0.0",
          "a beta tag builds the version its build names")
    check(version_for("refs/tags/rc-2113") == "2113.0.0",
          "an rc tag builds the version its build names")
    check(version_for("refs/tags/v2113") == "2113.0.0",
          "a live tag builds the version its build names")

    for ref, channel in CHANNELS.items():
        check(channel_for(ref) == channel, f"{ref} is not the {channel} channel")
    check(channel_for("refs/tags/beta-1287") == "beta", "a beta tag is not the beta channel")
    check(channel_for("refs/tags/rc-1287") == "rc", "an rc tag is not the rc channel")
    check(channel_for("refs/tags/v2113") == "live", "a live tag is not the live channel")
    for ref in (
        "refs/heads/release/2026.10",
        "refs/heads/feature/x",
        "refs/tags/beta-2026.11.2-1700",
        "refs/tags/v2026.11.2",
        "refs/tags/beta-",
        "refs/tags/rc-",
        "refs/tags/v",
        "refs/tags/android-v2113",
        "refs/heads/beta",
        "refs/heads/rc",
        "refs/heads/live",
        "",
    ):
        try:
            channel_for(ref)
            check(False, f"{ref or 'an empty ref'} was given a channel")
        except ValueError:
            pass

    check(build_for("refs/tags/beta-1359") == "1359", "a beta tag does not name its build")
    check(build_for("refs/tags/rc-1359") == "1359", "an rc tag does not name its build")
    check(build_for("refs/tags/v2113") == "2113", "a live tag does not name its build")
    check(build_for("refs/heads/main", "1400") == "1400", "main does not take the build from the run")
    for ref in ("refs/tags/beta-", "refs/heads/feature/x", ""):
        try:
            build_for(ref)
            check(False, f"{ref or 'an empty ref'} was given a build")
        except ValueError:
            pass
    try:
        build_for("refs/heads/main", "12a")
        check(False, "main with a non-numeric build was given a build")
    except ValueError:
        pass

    check(release_for("refs/heads/main", "2113.0.0", "1359") == "2113.0.0-1359",
          "a nightly does not publish under its build")
    check(release_for("refs/tags/beta-1359", "1359.0.0", "") == "1359.0.0-1359",
          "a beta does not publish under the build its tag names")
    check(release_for("refs/tags/beta-1359", "1359.0.0", "1400") == "1359.0.0-1359",
          "a beta took its build from the run and not from its tag")
    check(release_for("refs/tags/rc-1359", "1359.0.0", "") == "1359.0.0-1359",
          "an rc does not publish under the build its tag names")
    check(release_for("refs/tags/v2113", "2113.0.0", "") == "2113.0.0",
          "a live release does not publish under its plain version")
    check(release_for("refs/tags/beta-1323", "1323.0.0", "")
          != release_for("refs/tags/beta-1359", "1359.0.0", ""),
          "two betas of two builds share one path")
    check(release_for("refs/heads/main", "2113.0.0", "1400")
          != release_for("refs/heads/main", "2113.0.0", "1401"),
          "two nightlies of one version share one path")
    for ref, version, build in (
        ("refs/heads/main", "2113.0.0", ""),
        ("refs/heads/main", "2113.0.0", "12a"),
        ("refs/tags/beta-1359", "2222.0.0", "1359"),
        ("refs/tags/rc-1359", "2222.0.0", "1359"),
        ("refs/tags/v2113", "2222.0.0", ""),
        ("refs/heads/feature/x", "2113.0.0", "1"),
    ):
        try:
            release_for(ref, version, build)
            check(False, f"{ref} at {version} with build {build or 'none'} was given a path")
        except ValueError:
            pass

    sample = (
        "    <!-- changelog:insert -->\n"
        "    <!-- changelog:entry v2588.0.0 -->\n"
        '    <section class="plate-section" id="v2588-0-0">\n'
        '      <p class="plate-no">v2588.0.0</p>\n'
        "      <h2>15 November 2026</h2>\n"
        "      <p>The notes.</p>\n"
        "    </section>\n"
        "    <!-- /changelog:entry -->\n"
    )
    stamped = _relabel_top_entry(sample, "v2592.0.0", "16 November 2026")
    check(stamped is not None, "a stale top changelog label is relabeled")
    if stamped is not None:
        check("<!-- changelog:entry v2592.0.0 -->" in stamped, "the marker names the shipping build")
        check('id="v2592-0-0"' in stamped, "the section id names the shipping build")
        check('<p class="plate-no">v2592.0.0</p>' in stamped, "the plate-no names the shipping build")
        check("<h2>16 November 2026</h2>" in stamped, "the date is stamped from the release")
        check("2588" not in stamped, "no v2588 token survives the relabel")
        check("<p>The notes.</p>" in stamped, "the entry prose is kept")
        check(
            _relabel_top_entry(stamped, "v2592.0.0", "17 November 2026") is None,
            "a second relabel to the same build is a no-op, so the date does not move",
        )
    check(_changelog_slug("v2592.0.0") == "v2592-0-0", "the build tag slugs to the section id")
    try:
        _relabel_top_entry("<html>no entry</html>", "v2592.0.0", "16 November 2026")
        check(False, "a page with no changelog entry was relabeled")
    except ValueError:
        pass

    if failures:
        print(f"==> {failures} self-test case(s) failed.")
        return 1
    print("train self-test clean (no network, nothing written)")
    return 0


def main() -> None:
    p = argparse.ArgumentParser()
    sub = p.add_subparsers(dest="cmd", required=True)

    s = sub.add_parser("version")
    s.add_argument("--ref", required=True)
    s.add_argument("--build")

    s = sub.add_parser("stamp")
    s.add_argument("--ref", required=True)
    s.add_argument("--build")

    s = sub.add_parser("channel")
    s.add_argument("--ref", required=True)

    s = sub.add_parser("build")
    s.add_argument("--ref", required=True)
    s.add_argument("--build")

    sub.add_parser("build-number")

    s = sub.add_parser("release")
    s.add_argument("--ref", required=True)
    s.add_argument("--version", required=True)
    s.add_argument("--build", default="")

    s = sub.add_parser("appstream-entry")
    s.add_argument("--version", required=True)
    s.add_argument("--date")

    s = sub.add_parser("set-versions")
    s.add_argument("--version", required=True)
    s.add_argument("--development", action="store_true")

    s = sub.add_parser("relabel-changelog")
    s.add_argument("--ref", required=True)
    s.add_argument("--build")

    args = p.parse_args()
    try:
        if args.cmd == "version":
            print(version_for(args.ref, args.build))
        elif args.cmd == "stamp":
            print(stamp(args.ref, args.build))
        elif args.cmd == "channel":
            print(channel_for(args.ref))
        elif args.cmd == "build":
            print(build_for(args.ref, args.build))
        elif args.cmd == "build-number":
            print(_git_build())
        elif args.cmd == "release":
            print(release_for(args.ref, args.version, args.build))
        elif args.cmd == "appstream-entry":
            _add_appstream_release(args.version, dt.date.fromisoformat(args.date) if args.date else None)
        elif args.cmd == "set-versions":
            set_versions(args.version, development=args.development)
        elif args.cmd == "relabel-changelog":
            channel = channel_for(args.ref)
            if channel not in PROMOTE_CHANNELS:
                raise ValueError(
                    "only a beta, rc or live promotion stamps the changelog label; a "
                    "development push leaves it decoupled (ADR-0191)"
                )
            if relabel_changelog(version_for(args.ref, args.build)):
                _regenerate_changelog()
    except ValueError as refusal:
        sys.exit(f"train.py: {refusal}")


if __name__ == "__main__":
    if "--self-test" in sys.argv:
        sys.exit(self_test())
    main()
