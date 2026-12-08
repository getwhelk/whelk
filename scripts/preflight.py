#!/usr/bin/env python3
"""Can this repository ship right now?

Three things broke the release lane in one week, and every one of them archived
green first: a runpath that fitted the other platform's bundle layout, an
entitlement added with no capability behind it, and a widget target pinning a
provisioning profile that nothing installed. The simulator build, the unit tests
and the copy lint all passed each time, because none of them reach the step that
breaks.

Two checks came out of that and run in CI already: `xtask lint-signing` reads the
repo's own consistency, and `verify-bundle.py` reads a built product. This one
reads the things neither can:

  - what the **profiles actually carry**, against what each target declares:
    entitlements, App Groups and the bundle id, which is a fact about the Apple
    portal rather than about this repository;
  - whether they are about to **expire**;
  - whether the **secret carrying each profile is as new as the profile on
    disk**, since a regenerated profile that was never uploaded is
    indistinguishable from a current one until the archive signs with the old
    one;
  - whether the **live endpoints** a release depends on are answering: the wake
    relay, and the APNs key behind it, which a relay returning 401 says nothing
    about.

It is deliberately not part of the `whelk` CLI. Whether this repository can ship
is not a question a user of the app ever asks, and putting it there would make
the client carry the build system's problems.

    python3 scripts/preflight.py            # everything it can check offline
    python3 scripts/preflight.py --live     # also probe the relay and the APNs key

The APNs check needs the key locally, which the relay does not expose:

    APNS_KEY_ID=… APNS_TEAM_ID=… APNS_TOPIC=… \
      python3 scripts/preflight.py --live --apns-key ~/keys/AuthKey_XXXX.p8

Every check degrades to a warning when it cannot answer. Only a fact that will
fail the release is a blocker.
"""

from __future__ import annotations

import argparse
import datetime
import json
import os
import plistlib
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PROJECT = ROOT / "project.yml"

EXPIRY_WARNING_DAYS = 30
CALL_TIMEOUT_SECONDS = 120

RELAY_URL = "https://relay.getwhelk.com/wake"


class Report:
    """Findings, with the distinction that matters kept explicit.

    A blocker stops a release. A warning is something to know before one, and
    reporting them at the same volume is how a check stops being read.
    """

    def __init__(self) -> None:
        self.blockers: list[str] = []
        self.warnings: list[str] = []
        self.checked: list[str] = []

    def blocker(self, message: str) -> None:
        self.blockers.append(message)

    def warn(self, message: str) -> None:
        self.warnings.append(message)

    def ok(self, message: str) -> None:
        self.checked.append(message)


def run(args: list[str]) -> tuple[int, str, str]:
    """Run a command, reporting a missing binary as a failure rather than raising.

    Every check here degrades to a warning when its tool cannot answer, and a
    `FileNotFoundError` escaping from one would take the whole run down instead:
    the opposite of the design, and on the machine least likely to have the tool.
    """
    try:
        result = subprocess.run(
            args,
            capture_output=True,
            text=True,
            check=False,
            stdin=subprocess.DEVNULL,
            timeout=CALL_TIMEOUT_SECONDS,
        )
    except FileNotFoundError:
        return 127, "", f"{args[0]} is not on PATH"
    except subprocess.TimeoutExpired:
        return 124, "", f"{args[0]} gave no answer in {CALL_TIMEOUT_SECONDS} seconds"
    return result.returncode, result.stdout, result.stderr


PROFILE_RE = r'"?PROVISIONING_PROFILE_SPECIFIER(\[sdk=([^\]]*)\])?"?\s*:\s*"([^"]+)"'
ENTITLEMENTS_RE = r'"?CODE_SIGN_ENTITLEMENTS(\[sdk=([^\]]*)\])?"?\s*:\s*"?([^"\n]+?)"?\s*$'
CONFIG_SECTION_RE = r"\n        ([A-Za-z][A-Za-z0-9]*):\n((?:          .*\n?)*)"


def _entitlement_map(section: str) -> dict[str, str]:
    return {
        sdk: path.strip()
        for _, sdk, path in re.findall(ENTITLEMENTS_RE, section, re.MULTILINE)
    }


def _base_text(block: str) -> str:
    return re.sub(r"\n        [A-Za-z][A-Za-z0-9]*:\n(?:          .*\n?)*", "", block)


def _profile_entitlement_pairs(block: str) -> list[tuple[str, str, dict[str, str]]]:
    """Each profile specifier with the entitlements declared in its own config.

    Keyed per config rather than per target, because `Release` and `Direct` both
    pin a macOS profile with a different entitlements file behind each. Matching
    on sdk alone let the later config's file answer for both, so preflight
    compared a store profile against the Developer ID entitlements and reported
    ok either way.
    """
    base = _base_text(block)
    sections = re.findall(CONFIG_SECTION_RE, block)
    pairs: list[tuple[str, str, dict[str, str]]] = []
    for _, section in sections or [("", block)]:
        section_entitlements = _entitlement_map(section)
        for _, sdk, profile_name in re.findall(PROFILE_RE, section):
            pairs.append((sdk, profile_name, section_entitlements))
    if sections:
        for _, sdk, profile_name in re.findall(PROFILE_RE, base):
            pairs.append((sdk, profile_name, {}))
    return pairs


def target_requirements() -> dict[str, dict[str, object]]:
    """What each signed target claims, read from `project.yml` and its plists.

    Keyed by profile name, and built **per SDK**, because one target can declare
    two of each. The `Whelk` target pins "Whelk App Store" for iOS and "Whelk
    Mac App Store" for macOS, with a different entitlements file behind each.
    Matching only one of them silently skips a whole platform, and macOS is the
    one that has actually shipped broken.
    """
    text = PROJECT.read_text()
    requirements: dict[str, dict[str, object]] = {}
    prefix_match = re.search(r"^bundleIdPrefix:\s*(\S+)", text, re.MULTILINE)
    prefix = prefix_match.group(1).strip() if prefix_match else None

    for block in re.split(r"\n  (?=[A-Za-z][A-Za-z0-9]*:\n)", text):
        name = block.split(":", 1)[0].strip()
        bundle = re.search(r'PRODUCT_BUNDLE_IDENTIFIER:\s*"?([^"\n]+)"?', block)

        base_entitlements = _entitlement_map(_base_text(block))

        for sdk, profile_name, section_entitlements in _profile_entitlement_pairs(block):
            path_text = (
                section_entitlements.get(sdk)
                or section_entitlements.get("")
                or base_entitlements.get(sdk)
                or base_entitlements.get("")
            )
            claims: set[str] = set()
            groups: set[str] = set()
            if path_text:
                path = ROOT / path_text
                if path.exists():
                    declared = plistlib.loads(path.read_bytes())
                    claims = set(declared)
                    groups = set(declared.get("com.apple.security.application-groups", []))
            if bundle:
                bundle_id = bundle.group(1).strip()
            elif prefix:
                bundle_id = f"{prefix}.{name}"
            else:
                bundle_id = None
            requirements[profile_name] = {
                "target": name if not sdk else f"{name} ({sdk.rstrip('*')})",
                "bundle_id": bundle_id,
                "entitlements": claims,
                "app_groups": groups,
            }
    return requirements


def read_profile(path: Path) -> dict | None:
    code, out, _ = run(["security", "cms", "-D", "-i", str(path)])
    if code != 0:
        return None
    try:
        return plistlib.loads(out.encode("utf-8", "surrogateescape"))
    except Exception:
        return None


def newest_profiles(report: Report, directories: list[Path]) -> dict[str, tuple[datetime.datetime, Path, dict]]:
    """The newest profile found for each profile *name*, keyed by that name.

    Newest wins. A browser saves a regenerated profile beside the stale one as
    "Name (1).mobileprovision", and the stale one keeps the tidier filename, so
    picking by name picks exactly the wrong file.
    """
    by_name: dict[str, tuple[datetime.datetime, Path, dict]] = {}
    paths = [p for d in directories for pattern in ("*.mobileprovision", "*.provisionprofile") for p in sorted(d.glob(pattern))]
    for path in paths:
        payload = read_profile(path)
        if not payload:
            report.warn(f"{path.name} could not be decoded; skipped.")
            continue
        created = payload.get("CreationDate")
        name = payload.get("Name", path.stem)
        previous = by_name.get(name)
        if previous is None or (created is not None and (previous[0] is None or created > previous[0])):
            by_name[name] = (created, path, payload)
    return by_name


def profile_carries(claim: str, entitlements: dict) -> bool:
    """Does a profile grant this entitlement claim?

    The App Sandbox claims (com.apple.security.*) are the app's own, and no
    profile carries them. App Groups have their own check. A macOS profile
    spells a portal capability with the com.apple.developer. prefix that the
    entitlements file leaves out, as in aps-environment.
    """
    if claim.startswith("com.apple.security."):
        return True
    return claim in entitlements or f"com.apple.developer.{claim}" in entitlements


def check_profiles(report: Report, by_name: dict[str, tuple[datetime.datetime, Path, dict]]) -> None:
    """Do the profiles on disk honor what the targets claim?

    The one thing no other check can see, because it is a fact about the Apple
    portal rather than about this repository. A profile is a *snapshot*: adding
    a capability to an App ID does nothing to a profile minted before it, which
    is precisely how a release failed after the capability work was done.
    """
    requirements = target_requirements()
    if not requirements:
        report.warn("No signed targets found in project.yml; nothing to match profiles against.")
        return

    if not by_name:
        report.warn(
            "No provisioning profiles found to check. Pass --profiles <dir> to point at the "
            "ones you have downloaded, or skip this section."
        )
        return

    for profile_name, requirement in sorted(requirements.items()):
        found = by_name.get(profile_name)
        if not found:
            report.warn(
                f'No profile named "{profile_name}" among the files checked '
                f'(needed by target {requirement["target"]}).'
            )
            continue
        _, path, payload = found
        entitlements = payload.get("Entitlements", {})

        wanted_bundle = requirement["bundle_id"]
        actual = entitlements.get("application-identifier") or entitlements.get(
            "com.apple.application-identifier", ""
        )
        if wanted_bundle and not actual.endswith("." + wanted_bundle):
            report.blocker(
                f'"{profile_name}" is bound to {actual or "nothing"}, but target '
                f'{requirement["target"]} is {wanted_bundle}. Signing that target with this '
                "profile fails at archive time."
            )

        for claim in sorted(requirement["entitlements"]):
            if not profile_carries(claim, entitlements):
                report.blocker(
                    f'{requirement["target"]} declares {claim} but "{profile_name}" does not '
                    "carry it. Enable the capability on the App ID and regenerate the profile: "
                    "a profile minted before a capability was added never gains it."
                )
        missing_groups = requirement["app_groups"] - set(
            entitlements.get("com.apple.security.application-groups", [])
        )
        for group in sorted(missing_groups):
            report.blocker(
                f'{requirement["target"]} needs the App Group {group}, which "{profile_name}" '
                "does not carry."
            )

        expiry = payload.get("ExpirationDate")
        if expiry:
            now = datetime.datetime.now(datetime.timezone.utc).replace(tzinfo=None)
            left = (expiry.replace(tzinfo=None) - now).days
            if left < 0:
                report.blocker(f'"{profile_name}" expired {abs(left)} days ago.')
            elif left < EXPIRY_WARNING_DAYS:
                report.warn(f'"{profile_name}" expires in {left} days.')

        report.ok(f'"{profile_name}" matches {requirement["target"]}')


RELEASE_WORKFLOW = ROOT / ".github" / "workflows" / "release.yml"


def release_workflow() -> str:
    """The release workflow's text, or empty when it is not where we expect.

    Empty rather than an exception: every other check here degrades to a
    warning, and a preflight that cannot run is worse than one that reports
    less.
    """
    try:
        return RELEASE_WORKFLOW.read_text()
    except OSError:
        return ""


SECRETS_BLOCK = re.compile(r"^([ \t]*)secrets:[ \t]*\n((?:(?:\1[ \t]+.*)?\n)*)", re.MULTILINE)

SECRET_ENTRY = re.compile(r"^([ \t]*)([A-Z0-9_]+):[ \t]*(.*)$")

REQUIRED_FALSE = re.compile(r"required:[ \t]*false\b")


def optional_secrets(workflow: str) -> set[str]:
    """Secret names the workflow itself declares optional.

    Both YAML spellings, because either is valid and a checker that reads only
    the one in use today fails the day somebody reformats the block:

        NAME: { required: false }
        NAME:
          required: false

    Parsed entry by entry rather than with one pattern. A block mapping may put
    other keys before `required:`, and a pattern anchored to the first child
    line misses it:

        NAME:
          description: the key
          required: false

    That name would fall back to a blocker, which is the false blocker this
    whole function exists to remove.

    Deliberately not `required: true`-by-absence: a name with no `required:` key
    defaults to optional in GitHub's schema, but reading it that way here would
    silently stop blocking on a secret somebody merely forgot to annotate. Only
    an explicit `false` downgrades a blocker to a warning.
    """
    optional: set[str] = set()
    for _, body in SECRETS_BLOCK.findall(workflow):
        optional |= _optional_in_block(body)
    return optional


def _optional_in_block(body: str) -> set[str]:
    """Names declared optional inside one `secrets:` mapping body."""
    optional: set[str] = set()
    name: str | None = None
    name_indent = 0
    children: list[str] = []

    def close() -> None:
        if name and any(REQUIRED_FALSE.search(line) for line in children):
            optional.add(name)

    for line in body.splitlines():
        entry = SECRET_ENTRY.match(line)
        if entry:
            close()
            name_indent, name, inline = len(entry.group(1)), entry.group(2), entry.group(3)
            children = []
            if inline.strip():
                if REQUIRED_FALSE.search(inline):
                    optional.add(name)
                name = None
            continue
        if name is None or not line.strip() or line.strip().startswith("#"):
            continue
        if len(line) - len(line.lstrip()) <= name_indent:
            close()
            name = None
            continue
        children.append(line)
    close()
    return optional


def check_secrets(report: Report) -> None:
    """Are the repository secrets the release lane reads actually present?

    Only presence: a secret's value is not readable, by design. An absent one is
    still worth catching here rather than three minutes into an archive.

    Two ways to learn which secrets exist, because the obvious one does not work
    where this matters most. `gh secret list` needs repository admin, and a
    workflow's GITHUB_TOKEN has no scope that grants it, so in CI it returns 403
    and the whole check skipped itself silently. Inside a workflow the names
    arrive instead through PREFLIGHT_SECRET_NAMES, which the lane fills from
    `toJSON(secrets)`: the values there are masked, and the names are what this
    reads.
    """
    from_env = os.environ.get("PREFLIGHT_SECRET_NAMES", "").strip()
    if from_env:
        try:
            present = set(json.loads(from_env).keys())
        except Exception:
            report.warn("PREFLIGHT_SECRET_NAMES is not the JSON object this expects; skipped.")
            return
    else:
        code, out, _ = run(["gh", "secret", "list", "--json", "name"])
        if code != 0:
            report.warn("Could not list repository secrets (is `gh` authenticated?); skipped.")
            return
        try:
            present = {row["name"] for row in json.loads(out)}
        except Exception:
            report.warn("Could not parse the secret list; skipped.")
            return

    workflow = release_workflow()
    if not workflow:
        report.warn(f"{RELEASE_WORKFLOW.name} is not where this expects it; secret checks skipped.")
        return
    read = set(re.findall(r"secrets\.([A-Z0-9_]+)", workflow))
    read -= {"GITHUB_TOKEN", "ACTIONS_ID_TOKEN_REQUEST_TOKEN", "ACTIONS_ID_TOKEN_REQUEST_URL"}
    optional = optional_secrets(workflow)
    for name in sorted(read - present - optional):
        report.blocker(f"The release workflow reads {name}, which is not set on this repository.")
    for name in sorted((read & optional) - present):
        report.warn(
            f"{name} is not set, so the part of the release that needs it will skip. "
            f"The workflow declares it optional, so this does not block a release."
        )
    if read & present:
        report.ok(f"{len(read & present)} release secrets present")


def secret_profile_pairs() -> dict[str, str]:
    """Which repository secret carries which provisioning profile.

    Read out of the release workflow rather than hardcoded, so adding a target
    does not leave a stale table here. Parsed **per step**, because both the iOS and the
    macOS signing steps decode into a shell variable called `PROFILE_PATH`, and
    a file-wide map would collide them and silently check one profile twice.

    Two shapes, because the two steps install differently: the iOS step calls
    `install_profile "$VAR" "Name"`, and the macOS step guards the decoded name
    against a literal instead.
    """
    text = release_workflow()
    pairs: dict[str, str] = {}
    for step in re.split(r"\n      - name:", text):
        decoded = dict(
            (var, secret)
            for secret, var in re.findall(
                r'echo\s+"\$([A-Z0-9_]+)"\s*\|\s*base64\s+--decode\s*>\s*"\$([A-Z0-9_]+)"', step
            )
        )
        if not decoded:
            continue
        for var, name in re.findall(r'install_profile\s+"\$([A-Z0-9_]+)"\s+"([^"]+)"', step):
            if var in decoded:
                pairs[decoded[var]] = name
        guard = re.search(r'PROFILE_NAME"?\s*!=\s*"([^"]+)"', step)
        if guard:
            for var, secret in decoded.items():
                if "PROFILE" in var and secret not in pairs:
                    pairs[secret] = guard.group(1)
    return pairs


def check_secret_freshness(
    report: Report, by_name: dict[str, tuple[datetime.datetime, Path, dict]]
) -> None:
    """Is the profile stored in each secret as new as the one on disk?

    A secret's value cannot be read back, so this compares *dates*: when the
    secret was last updated against when the newest matching profile was minted.
    A profile regenerated after the secret was last set is one that was never
    uploaded, which is indistinguishable from a current one until the archive
    signs with the old profile and fails for a reason that names neither.
    """
    if not by_name:
        return
    pairs = secret_profile_pairs()
    if not pairs:
        report.warn(
            f"Could not work out which secret carries which profile from "
            f"{RELEASE_WORKFLOW.name}; skipped."
        )
        return

    code, out, _ = run(["gh", "secret", "list", "--json", "name,updatedAt"])
    if code != 0:
        report.warn("Could not read secret timestamps (is `gh` authenticated?); skipped.")
        return
    try:
        updated = {
            row["name"]: datetime.datetime.fromisoformat(row["updatedAt"].replace("Z", "+00:00"))
            for row in json.loads(out)
        }
    except Exception:
        report.warn("Could not parse the secret timestamps; skipped.")
        return

    for secret, profile_name in sorted(pairs.items()):
        found = by_name.get(profile_name)
        when = updated.get(secret)
        if not found or when is None:
            continue
        created = found[0]
        if created is None:
            continue
        set_at = when.astimezone(datetime.timezone.utc).replace(tzinfo=None)
        if created > set_at:
            report.blocker(
                f'"{profile_name}" on disk was minted {created:%Y-%m-%d %H:%M} UTC, but {secret} '
                f"was last set {set_at:%Y-%m-%d %H:%M} UTC. The regenerated profile was never "
                f"uploaded, so the release will sign with the old one. Re-run: "
                f'base64 -i "{found[1]}" | gh secret set {secret}'
            )
        else:
            report.ok(f"{secret} is at least as new as the profile on disk")


def check_apns_key(report: Report, key_path: Path | None) -> None:
    """Does the APNs key still sign, and does Apple still accept it?

    The relay answering 401 proves it is up and gating. It proves nothing about
    the key behind it: a relay whose APNs key was revoked still refuses an
    unauthenticated wake, and the failure only shows up as a session parking and
    no phone ringing.

    Probes Apple directly with a deliberately invalid device token. Apple checks
    the provider token first, so `BadDeviceToken` is the *good* answer: the key
    signed and was accepted. This never sends a push to anyone.

    Needs the key locally, which the relay does not expose. Skipped, not failed,
    when it is not to hand.
    """
    key_id = os.environ.get("APNS_KEY_ID")
    team_id = os.environ.get("APNS_TEAM_ID")
    topic = os.environ.get("APNS_TOPIC")
    if key_path is None:
        key_path = Path(os.environ["APNS_KEY_PATH"]) if os.environ.get("APNS_KEY_PATH") else None
    if not (key_path and key_id and team_id and topic):
        report.warn(
            "Skipped the APNs key check. It needs --apns-key <path to the .p8> plus "
            "APNS_KEY_ID, APNS_TEAM_ID and APNS_TOPIC in the environment, matching what the "
            "relay is deployed with."
        )
        return
    if not key_path.exists():
        report.warn(f"{key_path} does not exist; skipped the APNs key check.")
        return

    try:
        import jwt
    except ImportError:
        report.warn("PyJWT is not installed, so the APNs key could not be signed with; skipped.")
        return

    try:
        now = int(datetime.datetime.now(datetime.timezone.utc).timestamp())
        token = jwt.encode(
            {"iss": team_id, "iat": now},
            key_path.read_text(),
            algorithm="ES256",
            headers={"kid": key_id},
        )
    except NotImplementedError:
        report.warn(
            "PyJWT is installed but its ES256 backend is not, so the signature could not be "
            "attempted here. Install `cryptography` to check the APNs key."
        )
        return
    except Exception as error:
        report.blocker(
            f"The APNs key at {key_path} could not sign a provider token "
            f"({type(error).__name__}: {error}). The relay mints one of these per wake, so "
            "every wake is failing."
        )
        return

    host = (
        "https://api.sandbox.push.apple.com"
        if os.environ.get("APNS_ENVIRONMENT") == "sandbox"
        else "https://api.push.apple.com"
    )
    code, out, _ = run(
        [
            "curl", "-s", "--http2", "--max-time", "15", "-w", "\n%{http_code}",
            "-X", "POST", f"{host}/3/device/{'0' * 64}",
            "-H", f"authorization: bearer {token}",
            "-H", f"apns-topic: {topic}",
            "-H", "apns-push-type: background",
            "-H", "apns-priority: 5",
            "-d", '{"aps":{"content-available":1}}',
        ]
    )
    if code != 0:
        report.warn(f"Could not reach {host} to check the APNs key; skipped.")
        return
    body, _, status = out.rpartition("\n")
    reason = ""
    try:
        reason = json.loads(body or "{}").get("reason", "")
    except Exception:
        pass

    if reason == "BadDeviceToken":
        report.ok("APNs accepted the provider token (the key still signs)")
    elif reason in {"InvalidProviderToken", "ExpiredProviderToken", "MissingProviderToken"}:
        report.blocker(
            f"APNs rejected the provider token ({reason}). The key the relay signs wakes with is "
            "no longer valid, so no wake can be delivered. Mint a new key and update the relay's "
            "APNS_PRIVATE_KEY and APNS_KEY_ID."
        )
    elif reason == "TopicDisallowed":
        report.blocker(
            f"APNs refused the topic {topic} for this key (TopicDisallowed). The key is valid but "
            "is not authorized for that bundle id."
        )
    else:
        report.warn(
            f"APNs answered {status.strip()} {reason or '(no reason given)'}, which this does not "
            "recognize. The key may still be fine; check by hand before relying on a wake."
        )


def check_relay(report: Report) -> None:
    """Is the wake relay answering, and does its key still sign?

    Nobody watches this endpoint. A relay that stopped working is invisible
    until a session parks and no phone rings.
    """
    code, out, _ = run(
        [
            "curl", "-s", "-o", "/dev/null", "-w", "%{http_code}", "--max-time", "15",
            "-X", "POST", RELAY_URL,
            "-H", "content-type: application/json",
            "-d", '{"tokens":["a"],"event_id":"preflight","expires_in":60}',
        ]
    )
    status = out.strip()
    if code != 0 or status == "000":
        report.blocker(f"The relay at {RELAY_URL} did not answer.")
    elif status != "401":
        report.blocker(
            f"The relay answered {status} to an unauthenticated wake, not 401. It is not "
            "gating requests."
        )
    else:
        report.ok("relay refuses an unauthenticated wake")


def self_test() -> int:
    """Cases for `optional_secrets`, which decides blocker against warning.

    Both directions matter here. Missing an optional declaration fails a release
    over a lane that was meant to skip, which is the bug this was written for.
    Inventing one stops blocking on a secret that really is needed, which is
    worse and silent.
    """
    cases: list[tuple[str, str, set[str]]] = [
        (
            "inline flow mapping, the spelling in use today",
            "    secrets:\n      A_KEY: { required: false }\n",
            {"A_KEY"},
        ),
        (
            "block mapping, valid YAML and equally meant",
            "    secrets:\n      A_KEY:\n        required: false\n",
            {"A_KEY"},
        ),
        (
            "block mapping with another key first, which a first-line pattern misses",
            "    secrets:\n      A_KEY:\n        description: the key\n        required: false\n",
            {"A_KEY"},
        ),
        (
            "a comment and a blank line between the name and required:",
            "    secrets:\n      A_KEY:\n        # why it is optional\n\n        required: false\n",
            {"A_KEY"},
        ),
        (
            "an uppercase name outside a secrets block is not a secret",
            "    env:\n      A_KEY:\n        required: false\n",
            set(),
        ),
        (
            "a block entry ends at the next name, so required: false does not leak back",
            "    secrets:\n      FIRST:\n        description: x\n      SECOND:\n        required: false\n",
            {"SECOND"},
        ),
        (
            "required: true is not optional",
            "    secrets:\n      A_KEY: { required: true }\n",
            set(),
        ),
        (
            "no required key at all stays a blocker, so a forgotten annotation is loud",
            "    secrets:\n      A_KEY:\n        description: something\n",
            set(),
        ),
        (
            "a mixed block reports only the false ones",
            "    secrets:\n"
            "      NEEDED: { required: true }\n"
            "      SKIPPABLE: { required: false }\n"
            "      ALSO_NEEDED: { required: true }\n",
            {"SKIPPABLE"},
        ),
        (
            "a lowercase key is not a secret name",
            "    secrets:\n      inherit: { required: false }\n",
            set(),
        ),
    ]

    failures = 0
    for label, text, expected in cases:
        found = optional_secrets(text)
        if found != expected:
            print(f"  FAIL {label}: expected {sorted(expected)}, got {sorted(found)}")
            failures += 1
        else:
            print(f"  ok   {label}")

    pairing_cases = [
        (
            "two configs pinning two profiles keep their own entitlements",
            """
  Sample:
    settings:
      base:
        PRODUCT_BUNDLE_IDENTIFIER: app.whelk.Sample
      configs:
        Release:
          "PROVISIONING_PROFILE_SPECIFIER[sdk=macosx*]": "Sample Store"
          "CODE_SIGN_ENTITLEMENTS[sdk=macosx*]": store.entitlements
        Direct:
          "PROVISIONING_PROFILE_SPECIFIER[sdk=macosx*]": "Sample Direct"
          "CODE_SIGN_ENTITLEMENTS[sdk=macosx*]": direct.entitlements
""",
            {"Sample Store": "store.entitlements", "Sample Direct": "direct.entitlements"},
        ),
        (
            "a base entitlements file serves a config that declares none",
            """
  Sample:
    settings:
      base:
        PRODUCT_BUNDLE_IDENTIFIER: app.whelk.Sample
        "CODE_SIGN_ENTITLEMENTS[sdk=iphoneos*]": base.entitlements
      configs:
        Release:
          "PROVISIONING_PROFILE_SPECIFIER[sdk=iphoneos*]": "Sample iOS"
""",
            {"Sample iOS": "base.entitlements"},
        ),
    ]
    for label, block, expected in pairing_cases:
        found = {}
        for sdk, profile_name, section in _profile_entitlement_pairs(block):
            found[profile_name] = (
                section.get(sdk) or section.get("") or _entitlement_map(block).get(sdk) or ""
            )
        if found != expected:
            print(f"  FAIL {label}: expected {expected}, got {found}")
            failures += 1
        else:
            print(f"  ok   {label}")

    carry_cases = [
        ("an iOS profile carries aps-environment as is", "aps-environment", {"aps-environment": "production"}, True),
        (
            "a macOS profile carries it with the developer prefix",
            "aps-environment",
            {"com.apple.developer.aps-environment": "production"},
            True,
        ),
        ("an App Sandbox claim needs no profile", "com.apple.security.device.camera", {}, True),
        ("a portal capability that the profile lacks is missing", "aps-environment", {}, False),
        (
            "a networkextension claim must be in the profile",
            "com.apple.developer.networking.networkextension",
            {},
            False,
        ),
    ]
    for label, claim, entitlements, expected in carry_cases:
        if profile_carries(claim, entitlements) != expected:
            print(f"  FAIL {label}: expected {expected}")
            failures += 1
        else:
            print(f"  ok   {label}")

    if failures:
        print(f"\n{failures} self-test case(s) failed.")
        return 1
    print(f"\nSelf-test clean ({len(cases)} cases).")
    return 0


def main() -> int:
    if "--self-test" in sys.argv:
        return self_test()

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--profiles",
        type=Path,
        action="append",
        help="A folder to read .mobileprovision files from. Repeat it for more folders (default: ~/Downloads).",
    )
    parser.add_argument(
        "--apns-key",
        type=Path,
        help="The APNs .p8 the relay signs wakes with (or set APNS_KEY_PATH). Checked under --live.",
    )
    parser.add_argument(
        "--live",
        action="store_true",
        help="Also probe the deployed relay and the APNs key. Off by default so this stays offline-safe.",
    )
    args = parser.parse_args()

    report = Report()
    profiles = newest_profiles(report, args.profiles or [Path.home() / "Downloads"])
    check_profiles(report, profiles)
    check_secrets(report)
    check_secret_freshness(report, profiles)
    if args.live:
        check_relay(report)
        check_apns_key(report, args.apns_key)

    for line in report.checked:
        print(f"  ok       {line}")
    for line in report.warnings:
        print(f"  warning  {line}")
    for line in report.blockers:
        print(f"  BLOCKER  {line}")

    print()
    if report.blockers:
        print(f"{len(report.blockers)} blocker(s). This will fail at archive or upload time.")
        return 1
    if report.warnings:
        print(f"No blockers, {len(report.warnings)} warning(s).")
        return 0
    print("Clear to ship, as far as this can tell.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
