#!/usr/bin/env python3
"""Fill the string catalogs from what the compiler already extracted.

`SWIFT_EMIT_LOC_STRINGS` makes every build emit `.stringsdata` next to the
object files: the localizable keys and their translator comments, found by the
compiler rather than by a regex over source. But **only an Xcode IDE build
writes those back into the source `.xcstrings`** — a terminal `xcodebuild`
leaves the catalogs empty, which is why they have been empty since the
scaffolding landed.

That is the gap this closes. It reads the same `.stringsdata` the IDE would,
and merges the keys into the three catalogs, so the catalogs can be filled from
a terminal, from CI, or by an agent with no IDE.

    swift build / xcodebuild ...      # once, to emit .stringsdata
    python3 scripts/build-catalogs.py

Merging, never overwriting: an existing translation keeps its value and its
state. A key the compiler no longer emits is marked `stale` rather than deleted,
because a key that vanishes from a build might just be a target that didn't
compile this time, and silently dropping someone's translation is not
recoverable.
"""

import argparse
import collections
import json
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
DERIVED = pathlib.Path.home() / "Library/Developer/Xcode/DerivedData"

CATALOGS = {
    "Whelk": ROOT / "Whelk/Resources/Localizable.xcstrings",
    "WhelkKit": ROOT / "WhelkKit/Sources/WhelkKit/Resources/Localizable.xcstrings",
    "WhelkSSH": ROOT / "WhelkSSH/Sources/WhelkSSH/Resources/Localizable.xcstrings",
}


def extracted_keys() -> dict[str, dict[str, str | None]]:
    """Every key the compiler emitted, keyed by target then by string."""
    found: dict[str, dict[str, str | None]] = collections.defaultdict(dict)
    candidates = sorted(DERIVED.glob("Whelk-*/Build/Intermediates.noindex"))
    if not candidates:
        print(
            "No DerivedData for Whelk. Build once first so the compiler emits\n"
            "its .stringsdata, then run this again.",
            file=sys.stderr,
        )
        return {}

    def freshness(root: pathlib.Path) -> float:
        return max((p.stat().st_mtime for p in root.rglob("*.stringsdata")), default=0.0)

    root = max(candidates, key=freshness)
    if freshness(root) == 0.0:
        print(
            "DerivedData for Whelk has no .stringsdata. Build once first, then\n"
            "run this again.",
            file=sys.stderr,
        )
        return {}
    if len(candidates) > 1:
        print(f"Several DerivedData folders; reading the freshest: {root.parts[-3]}")

    for path in root.rglob("*.stringsdata"):
        target = next(
            (p[:-6] for p in path.parts if p.endswith(".build") and p[:-6] in CATALOGS),
            None,
        )
        if target is None:
            continue
        raw = subprocess.run(
            ["plutil", "-convert", "json", "-o", "-", str(path)],
            capture_output=True,
            text=True,
        )
        if raw.returncode != 0:
            continue
        try:
            data = json.loads(raw.stdout)
        except json.JSONDecodeError:
            continue
        for entry in (data.get("tables") or {}).get("Localizable", []):
            if key := entry.get("key"):
                found[target].setdefault(key, entry.get("comment"))
    return found


def load(path: pathlib.Path) -> dict:
    if path.exists() and path.read_text().strip():
        return json.loads(path.read_text())
    return {"sourceLanguage": "en", "strings": {}, "version": "1.0"}


def merge(catalog: dict, keys: dict[str, str | None]) -> tuple[int, int, int]:
    """Merge extracted keys in. Returns (added, updated comments, marked stale)."""
    strings = catalog.setdefault("strings", {})
    added = commented = 0

    for key, comment in sorted(keys.items()):
        entry = strings.setdefault(key, {})
        if not entry:
            added += 1
        entry["extractionState"] = "extracted_with_value"
        if comment and entry.get("comment") != comment:
            entry["comment"] = comment
            commented += 1
        entry.setdefault("localizations", {})

    stale = 0
    for key, entry in strings.items():
        if key not in keys and entry.get("extractionState") != "stale":
            entry["extractionState"] = "stale"
            stale += 1
    return added, commented, stale


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--check",
        action="store_true",
        help="report what would change and exit non-zero, without writing",
    )
    args = parser.parse_args()

    found = extracted_keys()
    if not found:
        return 1

    changed = False
    for target, path in CATALOGS.items():
        keys = found.get(target, {})
        if not keys:
            print(f"{target}: nothing extracted, leaving {path.name} alone")
            continue
        catalog = load(path)
        before = json.dumps(catalog, sort_keys=True)
        added, commented, stale = merge(catalog, keys)
        after = json.dumps(catalog, sort_keys=True)
        if before != after:
            changed = True
            if not args.check:
                path.write_text(
                    json.dumps(catalog, ensure_ascii=False, indent=2, sort_keys=True) + "\n"
                )
        verb = "would add" if args.check else "added"
        print(
            f"{target}: {len(keys)} extracted, {verb} {added}, "
            f"{commented} comments, {stale} newly stale -> {path.relative_to(ROOT)}"
        )

    if args.check and changed:
        print("\nCatalogs are behind the source. Run scripts/build-catalogs.py.")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
