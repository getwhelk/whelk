#!/usr/bin/env python3
"""Which product line a change belongs to.

**One release covers several products.** A week's commits touch the Apple
client, the Android client, the Linux client, the terminal client, the `whelk`
command, the hub, the connectors and the site, and the notes list them as one
flat run of subjects. A tester on Android reads about the hub's sandbox, and
somebody running the hub reads about a keyboard inset. Both scroll.

**A line missing here is worse than no grouping at all**, because the notes look
grouped and one product is not in them. `linux/`, `whelk-tui/` and `whelk-cli/`
were absent until RD-683, so the Linux client's whole month printed under
"Everything else" beside unrelated infrastructure, in the notes a reader sees.
Adding a shipping artifact means adding it here: a filter in `FILTERS` with a
heading in `TITLES` and a place in `ORDER`. The self-test fails a filter that
has no heading, deny by default, because a silent gap is how the three above
went missing.

So the same commits are grouped by what they touch. This file answers only
"which line is this path", and `release-notes.sh` stays the one place notes are
written.

**This file owns the mapping.** Note grouping used to read `ci.yml`'s Scope job,
so a path that started a build lane and a path under a heading were one decision.
The Scope job is gone, so that source is gone. The path-to-line map now lives here, in
`FILTERS`, and the self-test holds it against `ORDER` and `TITLES` so a line
with a filter always has a heading.

Usage:
    python3 scripts/release-lines.py --paths <file with one path per line>
    python3 scripts/release-lines.py --self-test
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

TITLES = {
    "apple": "Apple: iPhone, iPad and Mac",
    "android": "Android",
    "linux": "Linux",
    "tui": "The terminal client",
    "cli": "The whelk command",
    "hub": "Whelk Server",
    "connectors": "Connectors",
    "acp": "Agents",
    "core": "The shared core",
    "relay": "The wake relay",
    "account": "Buying and licenses",
    "site": "The website",
}

FILTERS = {
    "apple": r"^(Whelk/|WhelkKit/|WhelkSSH/|WhelkShareExtension/|WhelkWidgets/|"
    r"WhelkTunnel/|project\.yml|whelk-core/)",
    "android": r"^(android/|whelk-core/)",
    "linux": r"^(linux/|whelk-record/|whelk-server-client/|whelk-core/)",
    "tui": r"^(whelk-tui/|whelk-record/|whelk-core/|linux/src/theme\.rs)",
    "cli": r"^(whelk-cli/|whelk-record/|whelk-core/|whelk-server/packaging/)",
    "hub": r"^(whelk-server/|whelk-tools/)",
    "connectors": r"^whelk-connectors/",
    "acp": r"^whelk-acp/",
    "relay": r"^relay/",
    "account": r"^account/",
    "core": r"^whelk-core/",
}

ORDER = [
    "apple",
    "android",
    "linux",
    "tui",
    "hub",
    "cli",
    "connectors",
    "acp",
    "account",
    "relay",
    "core",
    "site",
]


def compiled_filters():
    """`{flag: compiled regex}` from `FILTERS`, this file's own path-to-line map."""
    return {flag: re.compile(pattern) for flag, pattern in FILTERS.items()}


def line_for(path, filters):
    """Every line a path belongs to, in the order a reader meets them.

    A path can belong to more than one, and that is not a bug to resolve here:
    `whelk-core/` really is Apple's and Android's and the core's. The caller
    decides whether a subject appears once or under each.
    """
    return [flag for flag in ORDER if flag in filters and filters[flag].search(path)]


def classify(paths, filters=None):
    """A path list to a single line name, or None when nothing claims it.

    The **first** line in reader order wins, so a change to `whelk-core/` is
    filed under Apple rather than under the core: somebody reading release notes
    wants to know what moved on the thing they use, and the core is how it
    moved.

    `site/` has no build lane, because a static page starts nothing. It is
    matched here directly, since a reader does care that the website changed.
    """
    filters = filters if filters is not None else compiled_filters()
    if not filters:
        return None
    hits = []
    for path in paths:
        if path.startswith("site/"):
            hits.append("site")
            continue
        hits.extend(line_for(path, filters))
    if not hits:
        return None
    for flag in ORDER:
        if flag in hits:
            return flag
    return None


def self_test():
    """Every classification direction, and that the map and headings agree."""
    filters = compiled_filters()
    cases = [
        ("an app change is Apple", ["Whelk/Views/ChatView.swift"], "apple"),
        ("an Android change is Android", ["android/app/src/Main.kt"], "android"),
        ("a hub change is the hub", ["whelk-server/src/http.rs"], "hub"),
        ("a site change is the website", ["site/index.html"], "site"),
        ("a billing change is buying", ["account/src/lib.rs"], "account"),
        ("shared core is filed under the client", ["whelk-core/src/lib.rs"], "apple"),
        ("an unclaimed path is unfiled", ["README.md"], None),
        ("a commit touching both is filed once", ["Whelk/A.swift", "android/B.kt"], "apple"),
        ("a Linux client change is Linux", ["linux/src/window.rs"], "linux"),
        ("a terminal client change is the terminal client", ["whelk-tui/src/ui.rs"], "tui"),
        ("a CLI change is the whelk command", ["whelk-cli/src/main.rs"], "cli"),
        ("the shared stylesheet files under the client that owns it",
         ["linux/src/theme.rs"], "linux"),
        ("the record files under the first client that links it",
         ["whelk-record/src/store.rs"], "linux"),
        ("the core is still filed under Apple", ["whelk-core/src/event.rs"], "apple"),
        ("the hub's packaging is the hub's, not the command's",
         ["whelk-server/packaging/whelk-server.service"], "hub"),
        ("a change to the command itself is still the command's",
         ["whelk-cli/src/hub.rs"], "cli"),
    ]
    failures = 0
    for name, paths, expected in cases:
        got = classify(paths, filters)
        ok = got == expected
        print(f"  {'ok  ' if ok else 'FAIL'} {name} -> {got}")
        if not ok:
            failures += 1
            print(f"         expected {expected}")

    for flag in ORDER:
        if flag not in TITLES:
            print(f"  FAIL {flag} is in reader order with no heading to print under")
            failures += 1
        else:
            print(f"  ok   {flag} has a heading to print under")

    for flag in TITLES:
        if flag not in ORDER:
            print(f"  FAIL {flag} has a title and no place in reader order")
            failures += 1

    for flag in FILTERS:
        if flag not in ORDER:
            print(f"  FAIL {flag} has a filter and no place in reader order")
            failures += 1
        if flag not in TITLES:
            print(f"  FAIL {flag} has a filter and no heading to print under")
            failures += 1

    if failures:
        print(f"\n{failures} case(s) failed.")
        return 1
    total = len(cases) + len(ORDER) + len(TITLES) + len(FILTERS)
    print(f"\nall {total} cases pass.")
    return 0


def main():
    if "--self-test" in sys.argv:
        return self_test()
    if "--paths" not in sys.argv:
        print("usage: release-lines.py --paths <file> | --self-test", file=sys.stderr)
        return 2
    listing = Path(sys.argv[sys.argv.index("--paths") + 1])
    paths = [p for p in listing.read_text().splitlines() if p.strip()]
    line = classify(paths)
    if not line:
        print("")
        return 0
    print(f"{ORDER.index(line)}\t{TITLES[line]}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
