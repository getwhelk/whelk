#!/usr/bin/env python3
"""Post a published release to X, from the same entry Discord is posted from.

`discord-release-note.py` settled the question this would otherwise re-ask:
announce from the curated changelog entry, never from commit subjects, because
a public timeline is a public surface. This reads that module rather than
parsing the changelog a third time, so one edit produces the feed, the Discord
message and this.

**OAuth 1.0a, with the standard library.** X requires user-context auth to
post; a bearer token is app-only and can read. The signature is HMAC-SHA1 over
a canonical base string, and `hmac` and `hashlib` are where that primitive comes
from. Tenet 7 is about not writing the primitive, and this does not: it
assembles the base string RFC 5849 specifies and hands it to the standard
library. Taking a dependency to do that would add a transitive tree to a script
that runs once per release.

**280 characters, counted before it is sent.** X refuses a longer post, and a
refusal at release time is a release nobody announced. The note is trimmed on a
sentence boundary and the link is kept, because the link is the point.

Run with `--dry-run` to print exactly what would be posted and send nothing,
and `--self-test` for the signing and the trimming.
"""

from __future__ import annotations

import argparse
import base64
import hashlib
import hmac
import importlib.util
import json
import os
import pathlib
import secrets
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
SOURCE = ROOT / "release-notes" / "changelog.html"
ENDPOINT = "https://api.x.com/2/tweets"
LIMIT = 280
SITE = "https://getwhelk.com"

CREDENTIALS = (
    "WHELK_X_API_KEY",
    "WHELK_X_API_SECRET",
    "WHELK_X_ACCESS_TOKEN",
    "WHELK_X_ACCESS_SECRET",
)


def _discord_module():
    spec = importlib.util.spec_from_file_location(
        "discord_release_note", ROOT / "scripts" / "discord-release-note.py"
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


DISCORD = _discord_module()


def quote(value: str) -> str:
    return urllib.parse.quote(str(value), safe="~-._")


def signature_base(method: str, url: str, params: dict[str, str]) -> str:
    """The string RFC 5849 section 3.4.1 says to sign."""
    encoded = sorted((quote(k), quote(v)) for k, v in params.items())
    joined = "&".join(f"{k}={v}" for k, v in encoded)
    return "&".join([method.upper(), quote(url), quote(joined)])


def sign(base: str, consumer_secret: str, token_secret: str) -> str:
    key = f"{quote(consumer_secret)}&{quote(token_secret)}".encode()
    digest = hmac.new(key, base.encode(), hashlib.sha1).digest()
    return base64.b64encode(digest).decode()


def authorization(
    method: str,
    url: str,
    credentials: dict[str, str],
    nonce: str | None = None,
    stamp: str | None = None,
) -> str:
    params = {
        "oauth_consumer_key": credentials["WHELK_X_API_KEY"],
        "oauth_nonce": nonce or secrets.token_hex(16),
        "oauth_signature_method": "HMAC-SHA1",
        "oauth_timestamp": stamp or str(int(time.time())),
        "oauth_token": credentials["WHELK_X_ACCESS_TOKEN"],
        "oauth_version": "1.0",
    }
    params["oauth_signature"] = sign(
        signature_base(method, url, params),
        credentials["WHELK_X_API_SECRET"],
        credentials["WHELK_X_ACCESS_SECRET"],
    )
    inner = ", ".join(f'{quote(k)}="{quote(v)}"' for k, v in sorted(params.items()))
    return f"OAuth {inner}"


def trim(version: str, note: str, limit: int = LIMIT, anchor: str = "") -> str:
    """A post that fits, with the link kept because the link is the point.

    The link carries the entry's anchor, the one `xtask build-changelog-page`
    emits a bare id for. `discord-release-note.py` links the same place from
    the same entry, and two announcements built from one source must not point
    a reader at different ones.
    """
    head = f"{version} is out."
    tail = f"\n\n{SITE}/changelog" + (f"#{anchor}" if anchor else "")
    room = limit - len(head) - len(tail)
    body = " ".join(note.split())
    if room <= 0:
        return f"{head}{tail}"[:limit]
    if len(body) + 2 <= room:
        return f"{head}\n\n{body}{tail}"
    kept = ""
    for sentence in body.replace("! ", ". ").split(". "):
        candidate = f"{kept} {sentence}".strip() if kept else sentence
        if not candidate.endswith("."):
            candidate += "."
        if len(candidate) + 2 > room:
            break
        kept = candidate
    if not kept:
        return f"{head}{tail}"
    return f"{head}\n\n{kept}{tail}"


def summary_of(entry: dict) -> str:
    """The prose somebody wrote, following `note()`'s own fallback chain.

    Not `DISCORD.note()`. That returns Discord's finished message, which
    already carries its own `**version** is out.` head and Discord's markdown.
    Passing it here posted the headline twice with literal asterisks, because X
    renders no markdown. The reuse worth having from that module is the parse,
    not the formatting.
    """
    return (
        entry["summary"].strip()
        or entry.get("detail", "").strip()
        or entry.get("body", "").strip()
    )


def compose(page: str) -> str | None:
    entry = DISCORD.newest(page)
    if not entry:
        return None
    return trim(entry["version"], summary_of(entry), anchor=entry.get("anchor", ""))


def post(text: str, credentials: dict[str, str]) -> int:
    body = json.dumps({"text": text}).encode()
    request = urllib.request.Request(
        ENDPOINT,
        data=body,
        headers={
            "Authorization": authorization("POST", ENDPOINT, credentials),
            "Content-Type": "application/json",
            "User-Agent": "whelk-release-announcer",
        },
    )
    try:
        with urllib.request.urlopen(request, timeout=20) as response:
            return response.status
    except urllib.error.HTTPError as error:
        detail = error.read().decode(errors="replace")[:400]
        print(f"::warning::X returned {error.code}, so this release was not posted there.")
        print(f"::warning::{detail}")
        return error.code
    except (urllib.error.URLError, TimeoutError) as error:
        print(f"::warning::X could not be reached, so this release was not posted there: {error}")
        return 0


def self_test() -> int:
    failures = 0

    def expect(condition: bool, label: str) -> None:
        nonlocal failures
        print(("  ok   " if condition else "  FAIL ") + label)
        if not condition:
            failures += 1

    # RFC 5849 section 3.4.1.1's own worked example.
    base = signature_base(
        "POST",
        "http://example.com/request",
        {
            "b5": "=%3D",
            "a3": "a",
            "c@": "",
            "a2": "r b",
            "oauth_consumer_key": "9djdj82h48djs9d2",
            "oauth_token": "kkk9d7dh3k39sjv7",
            "oauth_signature_method": "HMAC-SHA1",
            "oauth_timestamp": "137131201",
            "oauth_nonce": "7d8f3e4a",
        },
    )
    expect(
        base.startswith("POST&http%3A%2F%2Fexample.com%2Frequest&"),
        "the base string is method, url and params, each encoded",
    )
    expect("a2%3Dr%2520b" in base, "a space is encoded twice, as the spec requires")
    expect(base.index("a2") < base.index("a3") < base.index("b5"), "params are sorted")

    expect(
        sign("base", "cs", "ts") == sign("base", "cs", "ts"),
        "the same input signs the same way",
    )
    expect(sign("base", "cs", "ts") != sign("base", "cs", "other"), "the token secret matters")

    creds = {k: "x" for k in CREDENTIALS}
    header = authorization("POST", ENDPOINT, creds, nonce="n", stamp="1")
    expect(header.startswith("OAuth "), "the header is an OAuth header")
    expect("oauth_signature=" in header, "and it carries a signature")
    expect(
        "oauth_body_hash" not in header,
        "the JSON body is not signed, which is what X expects for v2",
    )

    composed = compose(SOURCE.read_text())
    if composed:
        version = DISCORD.newest(SOURCE.read_text())["version"]
        expect(
            composed.count(f"{version} is out.") == 1,
            "the headline appears once, not once here and once from Discord's",
        )
        expect("**" not in composed, "no markdown, because X renders none")
        expect(len(composed) <= LIMIT, f"the real entry fits ({len(composed)})")

    short = trim("2026.9.0", "A short note.")
    expect(short.endswith(f"{SITE}/changelog") and len(short) <= LIMIT, "a short note keeps the link")
    expect("A short note." in short, "and keeps the note")

    long_note = ("This sentence is here to take up a great deal of room. " * 12).strip()
    long_post = trim("2026.9.0", long_note)
    expect(len(long_post) <= LIMIT, f"a long note is trimmed to fit ({len(long_post)})")
    expect(long_post.endswith(f"{SITE}/changelog"), "and still ends with the link")
    expect(long_post.count("This sentence") >= 1, "and keeps as much as fits")

    unbroken = trim("2026.9.0", "x" * 900)
    expect(len(unbroken) <= LIMIT, "a note with no sentence break still fits")
    expect(unbroken.endswith(f"{SITE}/changelog"), "and still carries the link")

    anchored = trim("2026.9.0", "A note.", anchor="v1-0-0")
    expect(
        anchored.endswith(f"{SITE}/changelog#v1-0-0"),
        "an entry's anchor is carried, so the post lands on that release",
    )
    expect(
        anchored.count("http") == 1, "and there is one link, not one per section"
    )

    if failures == 0:
        print("x-release-post.py --self-test ok")
    return failures


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--self-test", action="store_true", dest="self_test")
    parser.add_argument("--dry-run", action="store_true", dest="dry_run")
    parser.add_argument("--since", default=None)
    args = parser.parse_args()

    if args.self_test:
        return self_test()

    page = SOURCE.read_text()
    if args.since:
        previous = pathlib.Path(args.since).read_text()
        if DISCORD.newest(previous) and DISCORD.newest(previous)["version"] == (
            DISCORD.newest(page) or {}
        ).get("version"):
            print("::notice::the newest entry is unchanged, so nothing is posted to X.")
            return 0

    text = compose(page)
    if not text:
        print("::notice::no changelog entry to post.")
        return 0

    if args.dry_run:
        print(f"--- {len(text)} characters ---")
        print(text)
        return 0

    missing = [name for name in CREDENTIALS if not os.environ.get(name, "").strip()]
    if missing:
        print(f"::notice::{', '.join(missing)} not set, so nothing was posted to X.")
        return 0

    credentials = {name: os.environ[name].strip() for name in CREDENTIALS}
    status = post(text, credentials)
    if status in (200, 201):
        print("Posted the release to X.")
        return 0
    # A refusal is reported rather than swallowed. Returning 0 on every path
    # would put "announced" in the lane's log for a release nobody announced,
    # which is the failure shape this repository keeps finding elsewhere.
    return 1


if __name__ == "__main__":
    sys.exit(main())
