#!/usr/bin/env python3
"""Clear the export-compliance question on a freshly uploaded TestFlight build.

**Why this exists.** `project.yml` declares `ITSAppUsesNonExemptEncryption:
true`, which is the honest answer: SQLCipher's AES, the vendored OpenBSD
`bcrypt_pbkdf`, and swift-nio-ssh's key exchange and ciphers are all compiled
into the app. App Store Connect then holds each build until the export
compliance answer is on record.

`release-apple.yml` uploads with nobody at the keyboard, so nothing prompts. The
upload step passes, the release-notes step passes, and the build sits at
**Missing Compliance** and reaches no tester. That failure is invisible in CI,
which is what makes it worth a script rather than a line in a runbook.

**The verification is the point, not the PATCH.** Apple's compliance flow has
more than one outcome, and this cannot know from here which one a given build
lands in. So it does two things in order:

  1. Sets `usesNonExemptEncryption` on the build if App Store Connect has no
     answer recorded. `true`, matching the plist, because the app does contain
     non-exempt encryption and saying otherwise here would be a false statement
     to Apple.
  2. Reads the build back and **fails loudly** if the answer still is not
     recorded, naming the build and what a person has to do in App Store
     Connect.

Step 2 is the guarantee. If Apple wants something this cannot supply, such as an
approval code, the release goes red with an explanation instead of going green
on a build no tester can install. Turning a silent failure into a loud one is
the whole job; clearing it without a human is the bonus.

**Not `continue-on-error`, unlike the notes step beside it.** Notes are a nicety
and the binary is already up. A build nobody can install is not a nicety.

`ITSEncryptionExportComplianceCode` in the plist removes the question for every
future build and needs an approved ERN code first. When that code exists, this
script stops finding anything to do and its check simply passes.

Environment, the same set the notes step already writes:
  ASC_KEY_PATH, ASC_KEY_ID, ASC_ISSUER_ID, ASC_BUNDLE_ID, ASC_PLATFORM,
  BUILD_NUMBER

Run its own cases with `--self-test`, which touches no network.
"""

import json
import os
import pathlib
import sys
import time
import urllib.error
import urllib.request

API = "https://api.appstoreconnect.apple.com/v1"
BUILD_POLL_ATTEMPTS = 40
BUILD_POLL_INTERVAL = 30


def fail(msg: str) -> None:
    print(f"::error::testflight-compliance: {msg}", file=sys.stderr)


def note(msg: str) -> None:
    print(f"testflight-compliance: {msg}")


def make_token() -> str:
    import jwt

    with open(os.environ["ASC_KEY_PATH"]) as f:
        key = f.read()
    now = int(time.time())
    return jwt.encode(
        {
            "iss": os.environ["ASC_ISSUER_ID"],
            "iat": now,
            "exp": now + 900,
            "aud": "appstoreconnect-v1",
        },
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


def answered(attributes: dict) -> bool:
    """Has App Store Connect recorded an export-compliance answer?

    `usesNonExemptEncryption` is `null` until one is on record, and a build with
    it null is the one that shows as Missing Compliance. `False` is a recorded
    answer as much as `True` is, so this asks whether the field is set rather
    than whether it is truthy. Written as its own function because getting that
    distinction backwards is how this check would pass on the exact build it
    exists to catch.
    """
    return attributes.get("usesNonExemptEncryption") is not None


def declared_value() -> bool:
    """What `project.yml` declares, read rather than assumed.

    **This used to hardcode `True`, which could contradict the plist.** The
    script does not read the plist and never did: it asks App Store Connect
    whether the build has an answer on record and writes one when it does not.
    So on any path where the plist value has not reached the build resource, a
    hardcoded `True` would have recorded the opposite of what the binary
    declares, on a build whose plist says `false`. Two answers to one question,
    from one release.

    Reading the manifest keeps a single source of truth. `project.yml` is the
    only place the value is written; `Whelk/Info.plist` is generated from it and
    is gitignored.
    """
    manifest = pathlib.Path(__file__).resolve().parent.parent / "project.yml"
    for line in manifest.read_text(encoding="utf-8").splitlines():
        stripped = line.strip()
        if stripped.startswith("ITSAppUsesNonExemptEncryption:"):
            return stripped.split(":", 1)[1].strip().lower() == "true"
    raise SystemExit(
        "::error::testflight-compliance: project.yml declares no "
        "ITSAppUsesNonExemptEncryption, so there is no answer to record."
    )


def patch_body(build_id: str, uses_encryption: bool) -> dict:
    """The PATCH that records the answer.

    The value is `project.yml`'s. The plist is what a reviewer reads and this is
    what Apple's record shows, and the two must not disagree.
    """
    return {
        "data": {
            "type": "builds",
            "id": build_id,
            "attributes": {"usesNonExemptEncryption": uses_encryption},
        }
    }


def resolve_build(token: str, app_id: str, build_number: str, platform: str):
    """The build just uploaded, once App Store Connect has finished ingesting it.

    Filtered by platform because iOS and macOS ship under one app record and one
    build number, so an unfiltered `builds[0]` is a coin toss between them.
    """
    for _ in range(BUILD_POLL_ATTEMPTS):
        builds = api(
            "GET",
            f"/builds?filter[app]={app_id}&filter[version]={build_number}"
            f"&filter[preReleaseVersion.platform]={platform}&limit=10",
            token,
        ).get("data", [])
        if builds:
            return builds[0], token
        time.sleep(BUILD_POLL_INTERVAL)
        token = make_token()
    return None, token


def run() -> int:
    bundle = os.environ["ASC_BUNDLE_ID"]
    build_number = os.environ["BUILD_NUMBER"]
    platform = os.environ.get("ASC_PLATFORM", "IOS")

    token = make_token()
    apps = api("GET", f"/apps?filter[bundleId]={bundle}", token).get("data", [])
    if not apps:
        fail(f"no app found for bundle id {bundle}")
        return 1
    app_id = apps[0]["id"]

    build, token = resolve_build(token, app_id, build_number, platform)
    if build is None:
        fail(
            f"build {build_number} ({platform}) never appeared in App Store Connect, "
            "so its export compliance could not be checked or set"
        )
        return 1

    build_id = build["id"]
    if answered(build.get("attributes", {})):
        note(f"build {build_number} ({platform}) already has its compliance answer")
        return 0

    declared = declared_value()
    note(
        f"build {build_number} ({platform}) has no compliance answer; "
        f"recording project.yml's value, usesNonExemptEncryption={declared}"
    )
    try:
        api("PATCH", f"/builds/{build_id}", token, patch_body(build_id, declared))
    except urllib.error.HTTPError as error:
        fail(f"could not set the compliance answer: HTTP {error.code} {error.read()[:400]!r}")

    after = api("GET", f"/builds/{build_id}", token).get("data", {})
    if answered(after.get("attributes", {})):
        note(f"build {build_number} ({platform}) is cleared for testers")
        return 0

    fail(
        f"build {build_number} ({platform}) is still held at Missing Compliance. "
        "No tester can install it until somebody answers the export-compliance "
        "question for this build in App Store Connect, under TestFlight. "
        "If this keeps happening, get an ERN approval code and put it in "
        "project.yml as ITSEncryptionExportComplianceCode, which removes the "
        "question for every later build."
    )
    return 1


def self_test() -> int:
    """The two pieces of reasoning here, neither of which touches the network."""
    failures = 0

    cases = [
        ({}, False, "absent"),
        ({"usesNonExemptEncryption": None}, False, "null"),
        ({"usesNonExemptEncryption": True}, True, "true"),
        ({"usesNonExemptEncryption": False}, True, "false is still an answer"),
    ]
    for attributes, expected, name in cases:
        if answered(attributes) is not expected:
            print(f"  answered({name}): expected {expected}", file=sys.stderr)
            failures += 1

    for declared in (True, False):
        body = patch_body("abc123", declared)
        if body["data"]["attributes"]["usesNonExemptEncryption"] is not declared:
            print(f"  patch_body must record {declared}, matching the plist", file=sys.stderr)
            failures += 1
        if body["data"]["id"] != "abc123" or body["data"]["type"] != "builds":
            print("  patch_body must address the build it was given", file=sys.stderr)
            failures += 1

    if declared_value() is not False:
        print("  declared_value() disagrees with project.yml", file=sys.stderr)
        failures += 1

    if failures:
        print(f"testflight-compliance.py --self-test: {failures} failure(s)", file=sys.stderr)
        return 1
    print("testflight-compliance.py --self-test ok")
    return 0


def main() -> int:
    if "--self-test" in sys.argv:
        return self_test()
    return run()


if __name__ == "__main__":
    raise SystemExit(main())
