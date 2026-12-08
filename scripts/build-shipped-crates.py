#!/usr/bin/env python3
import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "legal" / "shipped-crates.json"
CRATES = {
    "whelk-core": "whelk-core",
    "whelk-server": "whelk-server",
    "whelk-tools": "whelk-tools",
    "whelk-connectors": "whelk-connectors",
    "whelk-sandbox": "whelk-sandbox",
    "whelk-record": "whelk-record",
    "whelk-server-client": "whelk-server-client",
    "libwhelk": "libwhelk",
    "whelk-acp": "whelk-acp",
    "whelk-speech": "whelk-speech",
    "linux": "whelk-linux",
    "whelk-cli": "whelk-cli",
    "whelk-tui": "whelk-tui",
    "whelk-sync-fold": "whelk-sync-fold",
}
LINE = re.compile(r"^(\S+) v\S+")


def names(tree: str) -> list[str]:
    found = set()
    for line in tree.splitlines():
        match = LINE.match(line.strip())
        if match:
            found.add(match.group(1))
    return sorted(found)


def tree(package: str) -> str:
    return subprocess.run(
        ["cargo", "tree", "--locked", "-p", package, "-e", "normal", "--target", "all",
         "--prefix", "none", "--format", "{p}"],
        cwd=ROOT, check=True, capture_output=True, text=True,
    ).stdout


def built() -> str:
    shipped = {crate: names(tree(package)) for crate, package in CRATES.items()}
    return json.dumps(shipped, indent=2, sort_keys=True) + "\n"


def self_test() -> int:
    sample = "whelk-core v1.0.0 (/src/whelk-core)\nring v0.17.14\nring v0.17.14 (*)\ncc v1.2.0\n"
    got = names(sample)
    if got != ["cc", "ring", "whelk-core"]:
        print(f"build-shipped-crates.py: self-test failed: {got}", file=sys.stderr)
        return 1
    print("build-shipped-crates.py: self-test clean")
    return 0


def main() -> int:
    if "--self-test" in sys.argv:
        return self_test()
    text = built()
    if "--check" in sys.argv:
        if not OUTPUT.exists() or OUTPUT.read_text() != text:
            print("::error::legal/shipped-crates.json is not what cargo tree resolves from Cargo.lock. "
                  "Run python3 scripts/build-shipped-crates.py and commit, then add any new crate to NOTICES.md.")
            return 1
        print("legal/shipped-crates.json matches cargo tree.")
        return 0
    OUTPUT.write_text(text)
    print(f"  {OUTPUT.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
