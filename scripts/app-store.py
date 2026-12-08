#!/usr/bin/env python3
from __future__ import annotations

import argparse
import importlib.util
import pathlib
import sys
import time
import urllib.error

ROOT = pathlib.Path(__file__).resolve().parent.parent
PAGE = ROOT / "release-notes" / "changelog.html"
MANIFEST = ROOT / "whelk-release.toml"
BUNDLE_ID = "app.whelk.Whelk"
PLATFORMS = {"IOS": "iOS", "MAC_OS": "macOS"}
TESTFLIGHT_GROUPS = ("Alpha", "Beta")
TESTFLIGHT_LOCALE = "en-US"
WHATS_NEW_LIMIT = 4000
TOKEN_LIFETIME = 600
POLL_ATTEMPTS = 40
POLL_INTERVAL = 30
EDITABLE = {"PREPARE_FOR_SUBMISSION", "READY_FOR_REVIEW", "DEVELOPER_REJECTED", "REJECTED", "METADATA_REJECTED", "INVALID_BINARY"}
IN_FLIGHT = {"WAITING_FOR_EXPORT_COMPLIANCE", "WAITING_FOR_REVIEW", "IN_REVIEW", "ACCEPTED", "PENDING_DEVELOPER_RELEASE", "PENDING_APPLE_RELEASE", "PROCESSING_FOR_DISTRIBUTION"}
RELEASABLE = {"PENDING_DEVELOPER_RELEASE"}
RELEASED = {"PENDING_APPLE_RELEASE", "PROCESSING_FOR_DISTRIBUTION", "READY_FOR_DISTRIBUTION", "READY_FOR_SALE"}


class Refusal(Exception):
    pass


class ApiError(Exception):
    def __init__(self, status: int, method: str, path: str, detail: str):
        super().__init__(f"App Store Connect answered HTTP {status} to {method} {path}: {detail}")
        self.status = status


def _module(name: str, file: str):
    spec = importlib.util.spec_from_file_location(name, ROOT / "scripts" / file)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def note(message: str) -> None:
    print(f"app-store: {message}")


class Client:
    def __init__(self):
        self.auth = _module("testflight_compliance", "testflight-compliance.py")
        self.token = None
        self.minted = 0.0

    def sleep(self, seconds: int) -> None:
        time.sleep(seconds)

    def call(self, method: str, path: str, body=None):
        if self.token is None or time.monotonic() - self.minted > TOKEN_LIFETIME:
            self.token = self.auth.make_token()
            self.minted = time.monotonic()
        try:
            return self.auth.api(method, path, self.token, body)
        except urllib.error.HTTPError as error:
            raise ApiError(error.code, method, path, error.read()[:600].decode("utf-8", "replace")) from error

    def get(self, path: str):
        return self.call("GET", path)

    def post(self, path: str, body: dict):
        return self.call("POST", path, body)

    def patch(self, path: str, body: dict):
        return self.call("PATCH", path, body)


def readable(state: str) -> str:
    return state.replace("_", " ").title()


def ref(kind: str, ident: str) -> dict:
    return {"data": {"type": kind, "id": ident}}


def app_id(client) -> str:
    apps = client.get(f"/apps?filter[bundleId]={BUNDLE_ID}").get("data", [])
    if not apps:
        raise Refusal(f"App Store Connect has no app with the bundle id {BUNDLE_ID}. Check that ASC_KEY_ID belongs to the team that owns the app.")
    return apps[0]["id"]


def find_build(client, app: str, build: str, platform: str, wait: bool) -> str:
    label = PLATFORMS[platform]
    attempts = POLL_ATTEMPTS if wait else 1
    state = "not in App Store Connect"
    for attempt in range(attempts):
        builds = client.get(
            f"/builds?filter[app]={app}&filter[version]={build}"
            f"&filter[preReleaseVersion.platform]={platform}&limit=10"
        ).get("data", [])
        if builds:
            state = builds[0].get("attributes", {}).get("processingState") or "unknown"
            if state == "VALID":
                return builds[0]["id"]
            if state in ("FAILED", "INVALID"):
                break
        if attempt + 1 < attempts:
            client.sleep(POLL_INTERVAL)
    raise Refusal(
        f"{label} build {build} is {readable(state).lower()}, so no store step can use it. "
        f"Check that release-apple uploaded build {build}, then run this lane again."
    )


def group_ids(client, app: str) -> list[str]:
    groups = client.get(f"/apps/{app}/betaGroups?limit=200").get("data", [])
    by_name = {group.get("attributes", {}).get("name"): group["id"] for group in groups}
    missing = [name for name in TESTFLIGHT_GROUPS if name not in by_name]
    if missing:
        found = ", ".join(sorted(name for name in by_name if name)) or "none"
        raise Refusal(
            f"App Store Connect has no TestFlight group named {', '.join(missing)} (groups found: {found}). "
            f"Create the group in TestFlight, then run this lane again."
        )
    return [by_name[name] for name in TESTFLIGHT_GROUPS]


def to_testflight(client, build_id: str, groups: list[str], label: str) -> None:
    client.post(f"/builds/{build_id}/relationships/betaGroups", {"data": [{"type": "betaGroups", "id": g} for g in groups]})
    note(f"{label} build is in the TestFlight groups {', '.join(TESTFLIGHT_GROUPS)}")
    submitted = client.get(f"/betaAppReviewSubmissions?filter[build]={build_id}").get("data", [])
    if submitted:
        state = submitted[0].get("attributes", {}).get("betaReviewState", "submitted")
        note(f"{label} build is already submitted for beta review ({readable(state).lower()})")
        return
    client.post("/betaAppReviewSubmissions", {"data": {"type": "betaAppReviewSubmissions", "relationships": {"build": ref("builds", build_id)}}})
    note(f"{label} build is submitted for beta review")


def set_what_to_test(client, build_id: str, text: str, label: str) -> None:
    localizations = client.get(f"/builds/{build_id}/betaBuildLocalizations").get("data", [])
    english = next((it for it in localizations if it.get("attributes", {}).get("locale") == TESTFLIGHT_LOCALE), None)
    if english is not None and english.get("attributes", {}).get("whatsNew") == text:
        note(f"{label} build already has the changelog entry as What to Test")
        return
    if english is None:
        client.post("/betaBuildLocalizations", {"data": {
            "type": "betaBuildLocalizations",
            "attributes": {"locale": TESTFLIGHT_LOCALE, "whatsNew": text},
            "relationships": {"build": ref("builds", build_id)},
        }})
    else:
        client.patch(f"/betaBuildLocalizations/{english['id']}", {"data": {
            "type": "betaBuildLocalizations", "id": english["id"], "attributes": {"whatsNew": text},
        }})
    note(f"{label} build has the changelog entry as What to Test")


def beta(client, version: str, build: str, text: str) -> None:
    app = app_id(client)
    groups = group_ids(client, app)
    for platform, label in PLATFORMS.items():
        build_id = find_build(client, app, build, platform, wait=True)
        set_what_to_test(client, build_id, text, f"{label} {version} ({build})")
        to_testflight(client, build_id, groups, f"{label} {version} ({build})")


def store_version(client, app: str, platform: str, version: str) -> dict | None:
    found = client.get(
        f"/apps/{app}/appStoreVersions?filter[platform]={platform}&filter[versionString]={version}&limit=1"
    ).get("data", [])
    return found[0] if found else None


def open_versions(client, app: str, platform: str) -> list[dict]:
    states = ",".join(sorted(EDITABLE | IN_FLIGHT))
    return client.get(
        f"/apps/{app}/appStoreVersions?filter[platform]={platform}&filter[appVersionState]={states}&limit=10"
    ).get("data", [])


def version_string(record: dict) -> str:
    return record.get("attributes", {}).get("versionString") or "an unnamed version"


def open_version_to_reuse(client, app: str, platform: str, version: str) -> dict | None:
    label = PLATFORMS[platform]
    found = open_versions(client, app, platform)
    editable = next((it for it in found if state_of(it) in EDITABLE), None)
    if editable is not None:
        note(f"{label} {version_string(editable)} is {readable(state_of(editable))}, so review-apple renames it to {version}")
        return editable
    blocking = next((it for it in found if state_of(it) in IN_FLIGHT), None)
    if blocking is not None:
        raise Refusal(
            f"{label} {version_string(blocking)} is {readable(state_of(blocking))}, and App Store Connect allows one open version "
            f"for each platform, so release it or remove it from review in App Store Connect, then run review-apple again."
        )
    return None


def state_of(record: dict) -> str:
    attributes = record.get("attributes", {})
    return attributes.get("appVersionState") or attributes.get("appStoreState") or "UNKNOWN"


def whats_new(page: str) -> str:
    notes = _module("play_release_notes", "play-release-notes.py")
    entry = notes.newest_entry(page)
    if entry is None:
        raise Refusal("release-notes/changelog.html has no entry, so What's New and What to Test have no text. Write it with scripts/changelog-entry.py.")
    return notes.notes(entry, WHATS_NEW_LIMIT)


def review_plan(client, app: str, version: str, build: str) -> list[tuple[str, str, dict | None]]:
    plan = []
    for platform, label in PLATFORMS.items():
        build_id = find_build(client, app, build, platform, wait=False)
        record = store_version(client, app, platform, version)
        if record is None:
            record = open_version_to_reuse(client, app, platform, version)
        if record is not None and state_of(record) not in EDITABLE:
            attached = (client.get(f"/appStoreVersions/{record['id']}/build").get("data") or {}).get("id")
            if attached != build_id:
                raise Refusal(
                    f"{label} {version} is {readable(state_of(record))} with another build. "
                    f"Remove it from review in App Store Connect, then run review-apple again."
                )
            note(f"{label} {version} is already {readable(state_of(record))} with build {build}")
            continue
        plan.append((platform, build_id, record))
    return plan


def put_version(client, app: str, platform: str, version: str, build_id: str, record: dict | None) -> str:
    if record is None:
        created = client.post("/appStoreVersions", {"data": {
            "type": "appStoreVersions",
            "attributes": {"platform": platform, "versionString": version, "releaseType": "MANUAL"},
            "relationships": {"app": ref("apps", app), "build": ref("builds", build_id)},
        }})
        return created["data"]["id"]
    attributes = {"releaseType": "MANUAL"}
    if version_string(record) != version:
        attributes["versionString"] = version
    client.patch(f"/appStoreVersions/{record['id']}", {"data": {
        "type": "appStoreVersions",
        "id": record["id"],
        "attributes": attributes,
        "relationships": {"build": ref("builds", build_id)},
    }})
    return record["id"]


def set_whats_new(client, version_id: str, text: str, label: str) -> None:
    localizations = client.get(f"/appStoreVersions/{version_id}/appStoreVersionLocalizations").get("data", [])
    if not localizations:
        raise Refusal(f"{label} has no App Store localization, so What's New has nowhere to go. Add the primary language in App Store Connect.")
    for localization in localizations:
        client.patch(f"/appStoreVersionLocalizations/{localization['id']}", {"data": {
            "type": "appStoreVersionLocalizations", "id": localization["id"], "attributes": {"whatsNew": text},
        }})


def submit(client, app: str, platform: str, version_id: str) -> None:
    drafts = client.get(f"/reviewSubmissions?filter[app]={app}&filter[platform]={platform}&filter[state]=READY_FOR_REVIEW").get("data", [])
    if drafts:
        submission = drafts[0]["id"]
    else:
        submission = client.post("/reviewSubmissions", {"data": {
            "type": "reviewSubmissions", "attributes": {"platform": platform}, "relationships": {"app": ref("apps", app)},
        }})["data"]["id"]
    items = client.get(f"/reviewSubmissions/{submission}/items?include=appStoreVersion").get("data", [])
    held = {((item.get("relationships", {}).get("appStoreVersion") or {}).get("data") or {}).get("id") for item in items}
    if version_id not in held:
        client.post("/reviewSubmissionItems", {"data": {"type": "reviewSubmissionItems", "relationships": {
            "reviewSubmission": ref("reviewSubmissions", submission),
            "appStoreVersion": ref("appStoreVersions", version_id),
        }}})
    client.patch(f"/reviewSubmissions/{submission}", {"data": {"type": "reviewSubmissions", "id": submission, "attributes": {"submitted": True}}})


def review(client, version: str, build: str, text: str) -> None:
    app = app_id(client)
    for platform, build_id, record in review_plan(client, app, version, build):
        label = f"{PLATFORMS[platform]} {version}"
        version_id = put_version(client, app, platform, version, build_id, record)
        set_whats_new(client, version_id, text, label)
        submit(client, app, platform, version_id)
        note(f"{label} with build {build} is submitted for App Review; the live promotion releases it after approval")


def release_plan(states: dict[str, str | None], ids: dict[str, str | None], version: str):
    """Sort the platforms into released, ready, waiting and broken.

    `ready` is approved and awaiting release, so the live promotion releases it
    now. `waiting` is still in Apple review, so the live promotion arms it to
    release automatically the moment Apple approves it (releaseType
    AFTER_APPROVAL). `problems` is a platform with no version, or one Apple
    rejected, that a person must fix."""
    problems, waiting, ready, released = [], [], [], []
    for platform, label in PLATFORMS.items():
        state = states.get(platform)
        if state is None:
            problems.append(f"{label} {version} has no App Store version; run review-apple at the beta tag, then promote live")
        elif state in RELEASED:
            released.append((label, state))
        elif state in RELEASABLE:
            ready.append((label, ids[platform]))
        elif state in IN_FLIGHT:
            waiting.append((label, ids[platform], state))
        else:
            problems.append(f"{label} {version} is {readable(state)}; fix it in App Store Connect, then promote live again")
    return problems, waiting, ready, released


def release(client, version: str) -> None:
    """Release the approved platforms, and arm the ones still in review.

    A live promotion runs this. A platform Apple has approved is released now;
    a platform still in review is set to releaseType AFTER_APPROVAL, so Apple
    releases it the moment it approves, with no second promotion. iOS and macOS
    go live as each is approved, so neither waits on the other (ADR-0175 flow)."""
    app = app_id(client)
    states, ids = {}, {}
    for platform in PLATFORMS:
        record = store_version(client, app, platform, version)
        states[platform] = state_of(record) if record is not None else None
        ids[platform] = record["id"] if record is not None else None
    problems, waiting, ready, released = release_plan(states, ids, version)
    for label, state in released:
        note(f"{label} {version} is already {readable(state)}")
    if problems:
        raise Refusal(". ".join(problems) + ". No platform was released, so iOS and macOS stay on one version.")
    for label, version_id in ready:
        client.post("/appStoreVersionReleaseRequests", {"data": {
            "type": "appStoreVersionReleaseRequests", "relationships": {"appStoreVersion": ref("appStoreVersions", version_id)},
        }})
        note(f"{label} {version} is released on the App Store")
    for label, version_id, state in waiting:
        client.patch(f"/appStoreVersions/{version_id}", {"data": {
            "type": "appStoreVersions", "id": version_id, "attributes": {"releaseType": "AFTER_APPROVAL"},
        }})
        note(f"{label} {version} is {readable(state)}; Apple releases it automatically when it approves it")


class Fake:
    def __init__(self, answers: dict):
        self.answers = answers
        self.calls = []
        self.slept = 0

    def sleep(self, seconds: int) -> None:
        self.slept += 1

    def call(self, method: str, path: str, body=None):
        self.calls.append((method, path, body))
        answer = self.answers.get((method, path), {})
        if isinstance(answer, list):
            answer = answer.pop(0) if len(answer) > 1 else answer[0]
        if isinstance(answer, Exception):
            raise answer
        return answer

    def get(self, path):
        return self.call("GET", path)

    def post(self, path, body):
        return self.call("POST", path, body)

    def patch(self, path, body):
        return self.call("PATCH", path, body)

    def writes(self) -> list:
        return [call for call in self.calls if call[0] != "GET"]


def _builds(build: str, state: str = "VALID") -> dict:
    answers = {}
    for platform in PLATFORMS:
        path = f"/builds?filter[app]=A1&filter[version]={build}&filter[preReleaseVersion.platform]={platform}&limit=10"
        answers[("GET", path)] = {"data": [{"id": f"B-{platform}", "attributes": {"processingState": state}}]}
    return answers


def _versions(version: str, states: dict) -> dict:
    answers = {}
    for platform in PLATFORMS:
        path = f"/apps/A1/appStoreVersions?filter[platform]={platform}&filter[versionString]={version}&limit=1"
        state = states.get(platform)
        answers[("GET", path)] = {"data": [{"id": f"V-{platform}", "attributes": {"appVersionState": state, "versionString": version}}] if state else []}
    return answers


def _open_versions(version: str, states: dict) -> dict:
    answers = {}
    for platform in PLATFORMS:
        path = f"/apps/A1/appStoreVersions?filter[platform]={platform}&filter[appVersionState]={','.join(sorted(EDITABLE | IN_FLIGHT))}&limit=10"
        state = states.get(platform)
        answers[("GET", path)] = {"data": [{"id": f"O-{platform}", "attributes": {"appVersionState": state, "versionString": version}}] if state else []}
    return answers


APP = {("GET", f"/apps?filter[bundleId]={BUNDLE_ID}"): {"data": [{"id": "A1"}]}}
GROUPS = {("GET", "/apps/A1/betaGroups?limit=200"): {"data": [
    {"id": "G-int", "attributes": {"name": "Internal"}},
    {"id": "G-a", "attributes": {"name": "Alpha"}},
    {"id": "G-b", "attributes": {"name": "Beta"}},
]}}


def self_test() -> int:
    failures = 0

    def expect(condition: bool, label: str) -> None:
        nonlocal failures
        print(f"  {'ok' if condition else 'WRONG'}: {label}")
        failures += 0 if condition else 1

    def refused(action) -> str:
        try:
            action()
        except Refusal as refusal:
            return str(refusal)
        return ""

    page = _module("play_release_notes", "play-release-notes.py").FIXTURE
    entry = whats_new(page)
    held = {
        ("GET", "/builds/B-IOS/betaBuildLocalizations"): {"data": [{"id": "BL-IOS", "attributes": {"locale": "en-US", "whatsNew": "- Fix a crash (abc1234)"}}]},
        ("GET", "/builds/B-MAC_OS/betaBuildLocalizations"): {"data": []},
    }
    fake = Fake({**APP, **GROUPS, **_builds("1359"), **held, ("GET", "/betaAppReviewSubmissions?filter[build]=B-MAC_OS"): {"data": [{"id": "S", "attributes": {"betaReviewState": "APPROVED"}}]}})
    expect(run(fake, "beta", "2026.10.0", "1359", page) == 0, "beta passes")
    texts = [body for method, path, body in fake.writes() if "betaBuildLocalizations" in path]
    expect(len(texts) == 2 and all(body["data"]["attributes"]["whatsNew"] == entry for body in texts), "beta sets What to Test on iOS and macOS to the changelog entry")
    expect(("PATCH", "/betaBuildLocalizations/BL-IOS") in [(m, p) for m, p, b in fake.writes()], "beta replaces the nightly's What to Test")
    expect(texts[1]["data"]["relationships"]["build"]["data"]["id"] == "B-MAC_OS", "beta writes What to Test for a build that has none")
    first_text = next(i for i, call in enumerate(fake.calls) if "betaBuildLocalizations" in call[1] and call[0] != "GET")
    first_review = next(i for i, call in enumerate(fake.calls) if call[1] == "/betaAppReviewSubmissions" and call[0] == "POST")
    expect(first_text < first_review, "What to Test is set before the build goes to beta review")
    adds = [body for method, path, body in fake.writes() if path.endswith("/relationships/betaGroups")]
    expect(len(adds) == 2, "beta adds the iOS and the macOS build to the groups")
    expect(all([g["id"] for g in body["data"]] == ["G-a", "G-b"] for body in adds), "beta finds Alpha and Beta by name and leaves the internal group alone")
    submissions = [body for method, path, body in fake.writes() if path == "/betaAppReviewSubmissions"]
    expect(len(submissions) == 1 and submissions[0]["data"]["relationships"]["build"]["data"]["id"] == "B-IOS", "beta submits only the build that has no beta review yet")

    done = {
        ("GET", f"/builds/B-{platform}/betaBuildLocalizations"): {"data": [{"id": f"BL-{platform}", "attributes": {"locale": "en-US", "whatsNew": entry}}]}
        for platform in PLATFORMS
    }
    reviewed = {("GET", f"/betaAppReviewSubmissions?filter[build]=B-{platform}"): {"data": [{"id": "S", "attributes": {"betaReviewState": "WAITING_FOR_REVIEW"}}]} for platform in PLATFORMS}
    fake = Fake({**APP, **GROUPS, **_builds("1359"), **done, **reviewed})
    expect(run(fake, "beta", "2026.10.0", "1359", page) == 0, "beta run again passes")
    expect(not [p for m, p, b in fake.writes() if "betaBuildLocalizations" in p or p == "/betaAppReviewSubmissions"], "beta run again writes no What to Test and no second submission")

    refusal = ApiError(409, "PATCH", "/betaBuildLocalizations/BL-IOS", "ENTITY_ERROR.ATTRIBUTE.INVALID")
    fake = Fake({**APP, **GROUPS, **_builds("1359"), **held, ("PATCH", "/betaBuildLocalizations/BL-IOS"): refusal})
    expect(run(fake, "beta", "2026.10.0", "1359", page) == 1, "a refused What to Test exits non-zero")
    expect(not [p for m, p, b in fake.writes() if p == "/betaAppReviewSubmissions" or p.endswith("/relationships/betaGroups")], "a refused What to Test adds no group and submits nothing")
    fake = Fake({**APP, **GROUPS, **_builds("1359")})
    expect(run(fake, "beta", "2026.10.0", "1359", "") == 1 and not fake.writes(), "beta with no changelog entry exits non-zero and writes nothing")

    fake = Fake({**APP, ("GET", "/apps/A1/betaGroups?limit=200"): {"data": [{"id": "G-a", "attributes": {"name": "Alpha"}}]}, **_builds("1359")})
    said = refused(lambda: beta(fake, "2026.10.0", "1359", entry))
    expect("named Beta" in said and "Alpha" in said, "a missing group is named, with the groups that exist")
    expect(not fake.writes(), "a missing group writes nothing")

    path = f"/builds?filter[app]=A1&filter[version]=1359&filter[preReleaseVersion.platform]=IOS&limit=10"
    fake = Fake({("GET", path): [{"data": [{"id": "B", "attributes": {"processingState": "PROCESSING"}}]}, {"data": [{"id": "B", "attributes": {"processingState": "VALID"}}]}]})
    expect(find_build(fake, "A1", "1359", "IOS", wait=True) == "B" and fake.slept == 1, "beta waits for a processing build")
    fake = Fake({("GET", path): {"data": []}})
    said = refused(lambda: find_build(fake, "A1", "1359", "IOS", wait=False))
    expect("iOS build 1359 is not in app store connect" in said and fake.slept == 0, "review does not wait, and names a missing build")

    text = whats_new(_module("play_release_notes", "play-release-notes.py").FIXTURE)
    expect(text.startswith("History follows you") and "- Turn on sync." in text, "What's New is the newest changelog entry")
    expect("no entry" in refused(lambda: whats_new("")), "an empty changelog has no What's New")

    fake = Fake({**APP, **_builds("1359"), **_versions("2026.10.0", {}),
                 ("POST", "/appStoreVersions"): {"data": {"id": "NEW"}},
                 ("GET", "/appStoreVersions/NEW/appStoreVersionLocalizations"): {"data": [{"id": "L1"}]},
                 ("POST", "/reviewSubmissions"): {"data": {"id": "R1"}}})
    review(fake, "2026.10.0", "1359", "Notes.")
    created = [body for method, path, body in fake.writes() if path == "/appStoreVersions"]
    expect(len(created) == 2, "review creates the iOS and the macOS version when no version is open")
    first = created[0]["data"]
    expect(first["attributes"] == {"platform": "IOS", "versionString": "2026.10.0", "releaseType": "MANUAL"}, "the version is the train, released by hand")
    expect(first["relationships"]["build"]["data"]["id"] == "B-IOS", "the version carries build N")
    expect(("PATCH", "/appStoreVersionLocalizations/L1", {"data": {"type": "appStoreVersionLocalizations", "id": "L1", "attributes": {"whatsNew": "Notes."}}}) in fake.calls, "review sets What's New")
    expect(sum(1 for m, p, b in fake.writes() if p == "/reviewSubmissionItems") == 2, "review adds each version to a submission")
    expect(("PATCH", "/reviewSubmissions/R1", {"data": {"type": "reviewSubmissions", "id": "R1", "attributes": {"submitted": True}}}) in fake.calls, "review submits for App Review")

    fake = Fake({**APP, **_builds("1359"), **_versions("2026.10.0", {"IOS": "PREPARE_FOR_SUBMISSION", "MAC_OS": "WAITING_FOR_REVIEW"}),
                 ("GET", "/appStoreVersions/V-MAC_OS/build"): {"data": {"id": "B-MAC_OS"}},
                 ("GET", "/appStoreVersions/V-IOS/appStoreVersionLocalizations"): {"data": [{"id": "L1"}]},
                 ("GET", "/reviewSubmissions?filter[app]=A1&filter[platform]=IOS&filter[state]=READY_FOR_REVIEW"): {"data": [{"id": "D1"}]},
                 ("GET", "/reviewSubmissions/D1/items?include=appStoreVersion"): {"data": [{"relationships": {"appStoreVersion": {"data": {"id": "V-IOS"}}}}]}})
    review(fake, "2026.10.0", "1359", "Notes.")
    paths = [(m, p) for m, p, b in fake.writes()]
    expect(("PATCH", "/appStoreVersions/V-IOS") in paths and ("POST", "/appStoreVersions") not in paths, "review updates a version that exists")
    expect(("POST", "/reviewSubmissions") not in paths and ("POST", "/reviewSubmissionItems") not in paths, "review reuses the open draft and its item")
    expect(not any("MAC_OS" in p for m, p in paths), "a version already in review with build N is left alone")

    fake = Fake({**APP, **_builds("1359"), **_versions("2026.10.0", {"IOS": "PREPARE_FOR_SUBMISSION", "MAC_OS": "IN_REVIEW"}),
                 ("GET", "/appStoreVersions/V-MAC_OS/build"): {"data": {"id": "OLD"}}})
    said = refused(lambda: review(fake, "2026.10.0", "1359", "Notes."))
    expect("macOS 2026.10.0 is In Review with another build" in said, "a version in review with another build is refused")
    expect(not fake.writes(), "a refusal on one platform writes nothing on the other")

    fake = Fake({**APP, **_builds("1359"), **_versions("2026.10.0", {}), **_open_versions("2026.9.0", {"IOS": "PREPARE_FOR_SUBMISSION", "MAC_OS": "REJECTED"}),
                 ("GET", "/appStoreVersions/O-IOS/appStoreVersionLocalizations"): {"data": [{"id": "L1"}]},
                 ("GET", "/appStoreVersions/O-MAC_OS/appStoreVersionLocalizations"): {"data": [{"id": "L2"}]},
                 ("POST", "/reviewSubmissions"): {"data": {"id": "R1"}}})
    review(fake, "2026.10.0", "1359", "Notes.")
    paths = [(m, p) for m, p, b in fake.writes()]
    renamed = [b for m, p, b in fake.writes() if m == "PATCH" and p == "/appStoreVersions/O-IOS"]
    expect(("POST", "/appStoreVersions") not in paths, "review creates no version while an older editable version is open")
    expect(len(renamed) == 1 and renamed[0]["data"]["attributes"] == {"releaseType": "MANUAL", "versionString": "2026.10.0"}, "review renames the open older version to the train")
    expect(renamed and renamed[0]["data"]["relationships"]["build"]["data"]["id"] == "B-IOS", "the reused version carries build N")
    expect(("PATCH", "/appStoreVersions/O-MAC_OS") in paths and sum(1 for m, p in paths if p == "/reviewSubmissionItems") == 2, "review reuses and submits the open version on each platform")

    fake = Fake({**APP, **_builds("1359"), **_versions("2026.10.0", {}), **_open_versions("2026.9.0", {"MAC_OS": "WAITING_FOR_REVIEW"})})
    said = refused(lambda: review(fake, "2026.10.0", "1359", "Notes."))
    expect("macOS 2026.9.0 is Waiting For Review" in said and "in App Store Connect" in said and said.count(". ") == 0, "an older version in review is refused in one sentence that names it, its state and the step")
    expect(not fake.writes(), "an older version in review stops the review on each platform before any write")

    fake = Fake({**APP, **_builds("1359"), **_versions("2026.10.0", {"IOS": "PREPARE_FOR_SUBMISSION"}), **_open_versions("2026.10.0", {}),
                 ("GET", "/appStoreVersions/V-IOS/appStoreVersionLocalizations"): {"data": [{"id": "L1"}]},
                 ("POST", "/appStoreVersions"): {"data": {"id": "NEW"}},
                 ("GET", "/appStoreVersions/NEW/appStoreVersionLocalizations"): {"data": [{"id": "L2"}]},
                 ("POST", "/reviewSubmissions"): {"data": {"id": "R1"}}})
    review(fake, "2026.10.0", "1359", "Notes.")
    patched = [b for m, p, b in fake.writes() if m == "PATCH" and p == "/appStoreVersions/V-IOS"]
    expect(patched and "versionString" not in patched[0]["data"]["attributes"], "a version for the train keeps its version string")
    expect(sum(1 for m, p, b in fake.writes() if p == "/appStoreVersions") == 1, "the platform with no open version gets a new version")

    fake = Fake({**APP, **_versions("2026.11.16", {"IOS": "PENDING_DEVELOPER_RELEASE", "MAC_OS": "PENDING_DEVELOPER_RELEASE"})})
    release(fake, "2026.11.16")
    requests = [b for m, p, b in fake.writes() if p == "/appStoreVersionReleaseRequests"]
    expect([r["data"]["relationships"]["appStoreVersion"]["data"]["id"] for r in requests] == ["V-IOS", "V-MAC_OS"], "live releases both approved versions")

    fake = Fake({**APP, **_versions("2026.11.16", {"IOS": "IN_REVIEW", "MAC_OS": "PENDING_DEVELOPER_RELEASE"})})
    release(fake, "2026.11.16")
    requests = [b for m, p, b in fake.writes() if p == "/appStoreVersionReleaseRequests"]
    armed = [(p, b) for m, p, b in fake.writes() if m == "PATCH" and p == "/appStoreVersions/V-IOS"]
    expect([r["data"]["relationships"]["appStoreVersion"]["data"]["id"] for r in requests] == ["V-MAC_OS"], "the approved macOS version is released now")
    expect(len(armed) == 1 and armed[0][1]["data"]["attributes"]["releaseType"] == "AFTER_APPROVAL", "the iOS version still in review is armed to release when Apple approves it")
    expect(run(fake, "release", "2026.11.16", None, page) == 0, "a live release with one platform still in review is green, because the other released and this one is armed")

    fake = Fake({**APP, **_versions("2026.11.16", {"IOS": "WAITING_FOR_REVIEW", "MAC_OS": "WAITING_FOR_REVIEW"})})
    release(fake, "2026.11.16")
    armed = [b for m, p, b in fake.writes() if m == "PATCH" and p.startswith("/appStoreVersions/V-")]
    expect(not [p for m, p, b in fake.writes() if p == "/appStoreVersionReleaseRequests"], "neither platform is approved yet, so neither is released now")
    expect(len(armed) == 2 and all(b["data"]["attributes"]["releaseType"] == "AFTER_APPROVAL" for b in armed), "both platforms in review are armed to release on approval")

    fake = Fake({**APP, **_versions("2026.11.16", {"IOS": "PENDING_DEVELOPER_RELEASE", "MAC_OS": "REJECTED"})})
    said = refused(lambda: release(fake, "2026.11.16"))
    expect("macOS 2026.11.16 is Rejected" in said and "No platform was released" in said, "a rejected platform is a problem a person must fix, not an arm")
    expect(not fake.writes(), "a rejected platform stops the release before it releases or arms the other")

    fake = Fake({**APP, **_versions("2026.11.16", {"IOS": "READY_FOR_SALE", "MAC_OS": "READY_FOR_DISTRIBUTION"})})
    release(fake, "2026.11.16")
    expect(not fake.writes(), "live run again releases nothing twice")
    expect(run(fake, "release", "2026.11.16", None, page) == 0, "a build already live on both platforms is done")
    fake = Fake({**APP, **_versions("2026.11.16", {})})
    expect("has no App Store version" in refused(lambda: release(fake, "2026.11.16")), "live with no version says to run review-apple")

    error = ApiError(409, "POST", "/reviewSubmissionItems", "STATE_ERROR")
    expect("HTTP 409" in str(error) and "STATE_ERROR" in str(error), "an API error carries Apple's status and detail")

    print("app-store self-test " + ("failed" if failures else "clean (no network)"))
    return 1 if failures else 0


def main() -> int:
    if "--self-test" in sys.argv:
        print("==> app-store self-test")
        return self_test()
    parser = argparse.ArgumentParser()
    sub = parser.add_subparsers(dest="step", required=True)
    for step in ("beta", "review"):
        sub.add_parser(step).add_argument("--build", required=True)
    sub.add_parser("release")
    args = parser.parse_args()
    version = _module("require_changelog_entry", "require-changelog-entry.py").train(MANIFEST.read_text(encoding="utf-8"))
    return run(Client(), args.step, version, getattr(args, "build", None), PAGE.read_text(encoding="utf-8"))


def run(client, step: str, version: str, build: str | None, page: str) -> int:
    try:
        if step == "beta":
            beta(client, version, build, whats_new(page))
        elif step == "review":
            review(client, version, build, whats_new(page))
        else:
            release(client, version)
    except (Refusal, ApiError) as refusal:
        print(f"::error::app-store: {refusal}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
