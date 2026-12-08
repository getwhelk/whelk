#!/usr/bin/env python3
from __future__ import annotations

import os
import re
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CONFIGS = [
    "wrangler.jsonc",
    "account/wrangler.jsonc",
    "relay/wrangler.jsonc",
    "demo/wrangler.jsonc",
    "demo/hub-wrangler.jsonc",
    "downloads/wrangler.jsonc",
]
TOKENS = {
    "__STAGING_DOMAIN__": "STAGING_DOMAIN",
    "__SEATS_KV_ID__": "SEATS_KV_ID",
    "__SEATS_KV_ID_STAGING__": "SEATS_KV_ID_STAGING",
}
TOKEN = re.compile("|".join(re.escape(t) for t in sorted(TOKENS, key=len, reverse=True)))


def render(text: str, env: dict[str, str]) -> tuple[str, list[str]]:
    missing = sorted({TOKENS[t] for t in TOKEN.findall(text) if not env.get(TOKENS[t])})
    if missing:
        return text, missing
    return TOKEN.sub(lambda m: env[TOKENS[m.group(0)]], text), []


def render_files(root: Path, env: dict[str, str]) -> list[str]:
    problems = []
    for config in CONFIGS:
        path = root / config
        rendered, missing = render(path.read_text(), env)
        if missing:
            problems.append(
                f"{config} needs {', '.join(missing)}. Declare it on the lane and set it in the "
                "secret store, so a placeholder never reaches Cloudflare."
            )
            continue
        path.write_text(rendered)
    return problems


def self_test() -> int:
    env = {"STAGING_DOMAIN": "staging.example", "SEATS_KV_ID": "prod", "SEATS_KV_ID_STAGING": "stage"}
    cases = [
        ("a domain renders", render('"account.__STAGING_DOMAIN__"', env)[0] == '"account.staging.example"'),
        ("the longer KV token is not cut short", render("__SEATS_KV_ID_STAGING__", env)[0] == "stage"),
        ("the shorter KV token renders", render("__SEATS_KV_ID__", env)[0] == "prod"),
        ("a missing value is named", render("__SEATS_KV_ID__", {})[1] == ["SEATS_KV_ID"]),
        ("a file with no token needs nothing", render('"name": "x"', {}) == ('"name": "x"', [])),
    ]
    with tempfile.TemporaryDirectory() as raw:
        root = Path(raw)
        for config in CONFIGS:
            (root / config).parent.mkdir(parents=True, exist_ok=True)
            (root / config).write_text('"relay.__STAGING_DOMAIN__"')
        problems = render_files(root, {})
        cases.append(("a missing value leaves every file unrendered", len(problems) == len(CONFIGS)
                      and "__STAGING_DOMAIN__" in (root / CONFIGS[0]).read_text()))
    failures = 0
    for name, ok in cases:
        print(f"  {'ok  ' if ok else 'FAIL'} {name}")
        failures += not ok
    print(f"\n{'all' if not failures else failures} self-test case(s) {'pass' if not failures else 'failed'}.")
    return 1 if failures else 0


def main() -> int:
    if "--self-test" in sys.argv:
        return self_test()
    problems = render_files(ROOT, dict(os.environ))
    for problem in problems:
        print(problem, file=sys.stderr)
    if problems:
        return 1
    print("rendered the deploy values into the wrangler configs.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
