#!/usr/bin/env python3
"""Choose the WhelkUITests classes one apple-ui shard runs.

The apple-ui job in ci.yml runs the class list in its shard and prints one
`-only-testing:WhelkUITests/<Class>` argument for each. `--classes` is the
output of scripts/ci-changes.py: `*` runs every class, an empty value runs
none, and a comma list runs the named ones.
"""
from __future__ import annotations

import argparse
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TESTS = ROOT / "WhelkUITests"


def all_classes() -> list[str]:
    return sorted(path.stem for path in TESTS.glob("*UITests.swift"))


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--classes", default="")
    parser.add_argument("--shard", type=int, default=0)
    parser.add_argument("--shards", type=int, default=1)
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args()
    if args.shards < 1 or args.shard < 0 or args.shard >= args.shards:
        print("ui-test-shard: shard is outside 0..shards", file=sys.stderr)
        return 2
    pool = all_classes() if args.classes == "*" else [c for c in args.classes.split(",") if c]
    picked = [name for index, name in enumerate(pool) if index % args.shards == args.shard]
    if args.json:
        print(repr(picked).replace("'", '"'))
    else:
        print(" ".join(f"-only-testing:WhelkUITests/{name}" for name in picked))
    return 0


if __name__ == "__main__":
    sys.exit(main())
