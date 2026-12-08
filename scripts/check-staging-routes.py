#!/usr/bin/env python3
from __future__ import annotations

import json
import os
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CONFIGS = ("wrangler.jsonc", "account/wrangler.jsonc", "relay/wrangler.jsonc", "demo/wrangler.jsonc")


def on_domain(host: str, domain: str) -> bool:
    return host == domain or host.endswith(f".{domain}")


def problems(path: str, text: str, domain: str) -> list[str]:
    doc = json.loads(re.sub(r"^\s*//.*$", "", text, flags=re.M))
    staging = (doc.get("env") or {}).get("staging")
    if not staging:
        return [f"{path}: no [env.staging] block"]
    return [
        f"{path}: staging route {route.get('pattern')!r} is not on {domain}"
        for route in staging.get("routes", [])
        if not on_domain(route.get("pattern", "").split("/")[0], domain)
    ]


def main() -> int:
    domain = os.environ.get("STAGING_DOMAIN", "")
    if not domain:
        print("check-staging-routes: STAGING_DOMAIN is not set. Add it as a GitHub Actions secret.")
        return 1
    bad = [line for path in CONFIGS for line in problems(path, (ROOT / path).read_text(), domain)]
    if bad:
        print("deploy-staging: staging routes do not all point at staging:")
        for line in bad:
            print(f"  {line}")
        return 1
    print(f"every staging route is on {domain}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
