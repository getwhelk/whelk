#!/usr/bin/env python3
"""Whether a scheduled build has anything to ship for one target (RD-456).

A nightly or weekly builds every target on a timer, so an artifact goes out
with an identical binary and a new version number, and a tester is asked to
install a build that changes nothing for them. That costs a tester's trust
first, store review budget second, and runner minutes last.

**This is not CI's Scope job and must not be confused with it.** Scope asks
"does this push touch this lane", per push. This asks "has anything landed on
`main` since the last build *of this target*", which is a different question
with a different input: the previous build's commit rather than the previous
push's. `RD-444` is the per-push half and is deliberately a separate mechanism.

Usage:
    target-changed.py <target> <since-sha>
    target-changed.py --self-test

**Exit 1 is the only answer that means skip.** 0 builds, 1 skips, and anything
else is this script failing to answer, which the caller treats as build. Two
states would make a typo in a target name, a wrong argument count or any future
exception read as "nothing changed", and that is the direction `changed_paths`
already goes out of its way to avoid: a build nobody needed costs runner
minutes, a build somebody needed and did not get is a fix that never shipped.

`<target>` is `apple`, `android` or `hub`. The paths are listed rather than
derived, because a derived rule is one nobody can read at review time, and a
wrong answer here is either a build nobody wanted or a fix that never reaches
anybody.
"""

import pathlib
import subprocess
import sys

SHIPPED = {
    "apple": (
        "Whelk/",
        "WhelkKit/",
        "WhelkSSH/",
        "WhelkShareExtension/",
        "WhelkWidgets/",
        "whelk-core/",
        "whelk-record/",
        "project.yml",
        "rust-toolchain.toml",
        "Cargo.toml",
        "Cargo.lock",
        ".cargo/config.toml",
    ),
    "android": (
        "android/",
        "whelk-core/",
        "whelk-record/",
        "rust-toolchain.toml",
        "Cargo.toml",
        "Cargo.lock",
        ".cargo/config.toml",
    ),
    "hub": (
        "whelk-server/",
        "whelk-tools/",
        "whelk-connectors/",
        "whelk-sandbox/",
        "whelk-core/",
        "rust-toolchain.toml",
        "Cargo.toml",
        "Cargo.lock",
        ".cargo/config.toml",
    ),
}

BUILDS = {
    "apple": (
        ".github/workflows/release.yml",
        "scripts/build-whelk-core-xcframework.sh",
        "scripts/build-wireguard-go.sh",
        "scripts/build-whelk-tui.sh",
        "scripts/xcfilelists/",
        "scripts/gen-bindings.sh",
        "scripts/testflight-notes.py",
        "scripts/release-notes.sh",
        "scripts/testflight-compliance.py",
        "scripts/publish-cask.sh",
        "scripts/verify-bundle.py",
        "scripts/preflight.py",
        "scripts/package-macos.sh",
        "scripts/render-cask.py",
    ),
    "android": (
        ".github/workflows/release.yml",
        "scripts/build-whelk-core-android.sh",
        "scripts/gen-bindings.sh",
        "scripts/play-upload.sh",
        "scripts/release-notes.sh",
        "xtask lint-signing-pins",
        "scripts/signing-pins.json",
    ),
    "hub": (
        ".github/workflows/release.yml",
        "scripts/publish-to-r2.sh",
    ),
}


def changed_paths(since: str, head: str = "HEAD") -> list[str]:
    """Paths that changed between two commits, or `[]` when they are the same."""
    if since == head:
        return []
    out = subprocess.run(
        ["git", "diff", "--name-only", f"{since}..{head}"],
        capture_output=True,
        text=True,
        check=False,
    )
    if out.returncode != 0:
        raise LookupError(out.stderr.strip() or f"cannot diff {since}..{head}")
    return [line for line in out.stdout.splitlines() if line]


def should_build(target: str, paths: list[str]) -> bool:
    """Whether `target` has anything to ship, given the paths that changed."""
    if target not in SHIPPED:
        raise KeyError(f"unknown target {target!r}; known: {', '.join(sorted(SHIPPED))}")
    prefixes = SHIPPED[target] + BUILDS[target]
    return any(path.startswith(prefix) for path in paths for prefix in prefixes)


def reason(target: str, paths: list[str]) -> str:
    """One line saying which path decided it, or that nothing did.

    A scheduled lane that silently does nothing is indistinguishable from one
    that is broken, which is the fault this row names in its own scope.
    """
    prefixes = SHIPPED[target] + BUILDS[target]
    hits = [p for p in paths if any(p.startswith(x) for x in prefixes)]
    if not hits:
        return f"{target}: nothing that ships in it changed, across {len(paths)} changed path(s)."
    shown = ", ".join(hits[:3])
    more = f" and {len(hits) - 3} more" if len(hits) > 3 else ""
    return f"{target}: {len(hits)} changed path(s) reach it: {shown}{more}."


def self_test() -> int:
    failures = 0

    def case(name: str, got, want) -> None:
        nonlocal failures
        ok = got == want
        failures += not ok
        print(f"  {'ok  ' if ok else 'FAIL'} {name}")
        if not ok:
            print(f"         expected {want}, got {got}")

    core = ["whelk-core/src/lib.rs"]
    for target in ("apple", "android", "hub"):
        case(f"whelk-core builds {target}", should_build(target, core), True)

    site = ["site/index.html", "site/whelk.css"]
    for target in ("apple", "android", "hub"):
        case(f"a site change does not build {target}", should_build(target, site), False)

    case("Whelk/ builds apple", should_build("apple", ["Whelk/Views/RootView.swift"]), True)
    case("Whelk/ does not build android", should_build("android", ["Whelk/Views/RootView.swift"]), False)
    case("android/ builds android", should_build("android", ["android/app/src/main/x.kt"]), True)
    case("android/ does not build apple", should_build("apple", ["android/app/src/main/x.kt"]), False)
    case("whelk-server/ builds hub", should_build("hub", ["whelk-server/src/main.rs"]), True)
    case("whelk-server/ does not build apple", should_build("apple", ["whelk-server/src/main.rs"]), False)

    case(
        "a change to the release workflow builds apple",
        should_build("apple", [".github/workflows/release.yml"]),
        True,
    )
    case(
        "an apple-only build script does not build the hub",
        should_build("hub", ["scripts/package-macos.sh"]),
        False,
    )
    for doc in ("AGENTS.md", "CLAUDE.md", "docs/qa.md", "README.md"):
        for target in ("apple", "android", "hub"):
            case(f"{doc} does not build {target}", should_build(target, [doc]), False)

    case(
        "android/ does not match a path that merely starts with it",
        should_build("android", ["androidx-notes.md"]),
        False,
    )

    for target in ("apple", "android", "hub"):
        case(f"no changes means no {target} build", should_build(target, []), False)

    r = reason("apple", ["Whelk/A.swift", "site/x.html"])
    case("the reason names the deciding path", "Whelk/A.swift" in r, True)
    case("and says how many paths it looked at when none match",
         "across 1 changed path(s)" in reason("hub", ["site/x.html"]), True)

    try:
        should_build("windows", core)
        case("an unknown target raises", False, True)
    except KeyError:
        case("an unknown target raises", True, True)

    import subprocess as sp

    here = str(pathlib.Path(__file__).resolve())
    case(
        "an unknown target exits 2, not 1",
        sp.run([sys.executable, here, "windows", "HEAD"], capture_output=True).returncode,
        2,
    )
    case(
        "a wrong argument count exits 2, not 1",
        sp.run([sys.executable, here, "apple"], capture_output=True).returncode,
        2,
    )

    if failures:
        print(f"\n{failures} case(s) failed")
        return 1
    print("\ntarget-changed self-test clean")
    return 0


def main() -> int:
    args = sys.argv[1:]
    if "--self-test" in args:
        return self_test()
    if len(args) != 2:
        print(__doc__)
        return 2
    target, since = args
    try:
        paths = changed_paths(since)
    except LookupError as e:
        print(f"::warning::cannot tell what changed since {since} ({e}), so {target} builds.")
        return 0
    try:
        build = should_build(target, paths)
    except KeyError as e:
        print(f"::error::{e}", file=sys.stderr)
        return 2
    print(reason(target, paths))
    return 0 if build else 1


if __name__ == "__main__":
    sys.exit(main())
