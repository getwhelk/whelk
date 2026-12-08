#!/usr/bin/env python3
"""Set TestFlight "What to Test" notes on a just-uploaded build via the App
Store Connect API.

Best-effort by design: the binary upload has already succeeded by the time this
runs, so notes are a nice-to-have — ANY failure here warns and exits 0 rather
than reding the release. Reads its config from the environment:

  ASC_KEY_ID, ASC_ISSUER_ID, ASC_KEY_PATH   the App Store Connect API key
  ASC_BUNDLE_ID                             the app's bundle id
  BUILD_NUMBER                              the uploaded build's number (git count)
  NOTES_FILE                                path to the notes text to ship

Pure stdlib + PyJWT (for the ES256 token). No fastlane.
"""

import json
import os
import sys
import time
import urllib.error
import urllib.request

API = "https://api.appstoreconnect.apple.com/v1"
MAX_NOTES = 3900
BUILD_POLL_ATTEMPTS = 40
BUILD_POLL_INTERVAL = 30

NOTES_HEADER = (
    "Your private AI. Models run on hardware you control, and the record stays "
    "in your custody: on the device, on your network, under your key.\n\n"
    "Landed in this build:\n"
)


def warn(msg: str) -> None:
    print(f"::warning::testflight-notes: {msg}")


def make_token() -> str:
    import jwt

    with open(os.environ["ASC_KEY_PATH"]) as f:
        key = f.read()
    now = int(time.time())
    return jwt.encode(
        {"iss": os.environ["ASC_ISSUER_ID"], "iat": now, "exp": now + 900, "aud": "appstoreconnect-v1"},
        key,
        algorithm="ES256",
        headers={"kid": os.environ["ASC_KEY_ID"], "typ": "JWT"},
    )


def api(method: str, path: str, token: str, body=None):
    url = path if path.startswith("http") else f"{API}{path}"
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(
        url,
        data=data,
        method=method,
        headers={"Authorization": f"Bearer {token}", "Content-Type": "application/json"},
    )
    with urllib.request.urlopen(req, timeout=30) as resp:
        raw = resp.read()
        return json.loads(raw) if raw else {}


def run() -> None:
    bundle = os.environ["ASC_BUNDLE_ID"]
    build_number = os.environ["BUILD_NUMBER"]
    with open(os.environ["NOTES_FILE"]) as f:
        changes = f.read().strip()
    if not changes:
        warn("notes are empty; skipping")
        return
    notes = (NOTES_HEADER + changes)[:MAX_NOTES]

    token = make_token()
    apps = api("GET", f"/apps?filter[bundleId]={bundle}", token).get("data", [])
    if not apps:
        warn(f"no app found for bundle id {bundle}")
        return
    app_id = apps[0]["id"]

    platform = os.environ.get("ASC_PLATFORM", "IOS")
    build_id = None
    for _ in range(BUILD_POLL_ATTEMPTS):
        builds = api(
            "GET",
            f"/builds?filter[app]={app_id}&filter[version]={build_number}"
            f"&filter[preReleaseVersion.platform]={platform}&limit=10",
            token,
        ).get("data", [])
        if builds:
            build_id = builds[0]["id"]
            break
        time.sleep(BUILD_POLL_INTERVAL)
        token = make_token()
    if not build_id:
        warn(f"build {build_number} did not appear within the wait window; notes not set")
        return

    locs = api("GET", f"/builds/{build_id}/betaBuildLocalizations", token).get("data", [])
    en = next((loc for loc in locs if loc["attributes"]["locale"] == "en-US"), None)
    if en:
        api(
            "PATCH",
            f"/betaBuildLocalizations/{en['id']}",
            token,
            {"data": {"type": "betaBuildLocalizations", "id": en["id"], "attributes": {"whatsNew": notes}}},
        )
    else:
        api(
            "POST",
            "/betaBuildLocalizations",
            token,
            {
                "data": {
                    "type": "betaBuildLocalizations",
                    "attributes": {"locale": "en-US", "whatsNew": notes},
                    "relationships": {"build": {"data": {"type": "builds", "id": build_id}}},
                }
            },
        )
    print(f"Set TestFlight notes on build {build_number} ({len(notes)} chars).")


def main() -> int:
    try:
        run()
    except urllib.error.HTTPError as e:
        warn(f"HTTP {e.code}: {e.read().decode(errors='replace')[:300]}")
    except Exception as e:
        warn(f"{type(e).__name__}: {e}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
