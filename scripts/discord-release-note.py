#!/usr/bin/env python3
"""The announcement for a published release, built from the changelog entry.

## The open question this row asked to decide first

Whether to announce at release time from the raw notes, or when the curated
entry publishes.

**The curated entry.** `scripts/release-notes.sh` emits commit subjects, which
are written for whoever reads the repository. A community channel is a public
surface, and posting commit subjects into one is the same mistake the changelog
already refused to make: PR #212 settled that CI drafts and a person edits, and
merging is what publishes.

So the announcement is generated from `release-notes/changelog.html`, the same
source the feed comes from. One edit produces both, and a typo is fixed in one
place. It costs almost nothing extra: `xtask build-changelog-feed` already parses
that file, so this reads the entries from there rather than parsing them again.

Since the public changelog page came off the site for the run-up to launch,
Discord is the surface a release is announced on rather than one of several.

## When it posts

Not from the release lane. That lane runs before anybody has edited anything,
which is exactly what option 2 rejects. It posts from `deploy-site.yml`, on the
push to `main` that publishes the entry, so the post and the page go live
together and a post can never point at a page that does not have the entry yet.

## The three constraints the row set, and how each is met

- **Only the published path.** `deploy-site.yml` runs on `main`. A drafted
  release never reaches it, because a draft has no changelog PR merged for it.
- **Never red the release.** Nothing here can fail the deploy: the workflow step
  warns and exits 0, the same contract `scripts/testflight-notes.py` has, and
  for the same reason. The site is already published by then.
- **Re-runnable, with no second post.** The version is compared against the one
  in the previous commit. A site change that does not add a release announces
  nothing, and a re-run of the same commit announces nothing, without keeping a
  file of what has been posted. State that has to be maintained is state that
  goes wrong.

## Not a third-party service in the product

This is the project's CI talking to a webhook. Nothing in the app, the event
log, or anyone's data is involved. Tenet 1 governs what the app connects to, and
the app is not part of this.

Run with `--self-test` to check the reader and the formatting.
"""

from __future__ import annotations

import json
import pathlib
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
PAGE = ROOT / "release-notes" / "changelog.html"
SITE = "https://getwhelk.com"

LIMIT = 1800


def entries(page: str) -> list[dict]:
    """The changelog parser of the feed gate, borrowed rather than written a second time."""
    with tempfile.NamedTemporaryFile("w", suffix=".html", encoding="utf-8") as held:
        held.write(page)
        held.flush()
        done = subprocess.run(
            ["sh", str(ROOT / "scripts" / "xtask.sh"), "build-changelog-feed", "--entries", held.name],
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            check=False,
        )
    if done.returncode != 0:
        raise SystemExit(done.stdout + done.stderr)
    return json.loads(done.stdout)


def newest(page: str) -> dict | None:
    """The most recent release on the page, or `None` when there is none."""
    found = entries(page)
    return found[0] if found else None


def note(entry: dict) -> str:
    """What gets posted.

    The version, when it shipped, and the summary somebody wrote.

    It ends with a link to the entry on the public changelog page. That link was
    dropped while the page was off the site, because it would have sent a
    reader through a redirect to the home page. The page is served again, and
    `xtask build-changelog-page` emits a bare anchor per release so this link
    resolves to the entry rather than to the top.

    Restored because `x-release-post.py` links there from the same entry, and
    two announcements built from one source must not disagree about whether
    there is somewhere to read more.

    No mention of testers being notified, because TestFlight already does that
    and saying it twice is noise.
    """
    summary = (
        entry["summary"].strip()
        or entry.get("detail", "").strip()
        or entry.get("body", "").strip()
    )
    head = f"**{entry['version']}** is out."
    link = f"\n\n{SITE}/changelog#{entry['anchor']}"
    room = LIMIT - len(head) - len(link) - 2
    if len(summary) > room:
        summary = summary[: max(room - 1, 0)].rstrip() + "…"
    return f"{head}\n\n{summary}{link}"


def payload(entry: dict) -> str:
    return json.dumps(
        {"content": note(entry), "allowed_mentions": {"parse": []}},
        ensure_ascii=False,
    )



FIXTURE = """
<!-- changelog:entry v0.3.0-beta.20260803 -->
<section id="v0-3-0-beta-20260803">
  <p class="plate-no">v0.3.0-beta.20260803</p>
  <h2>3 August 2026</h2>
  <p>The week the hub learned to keep going without the phone.</p>
</section>

<!-- changelog:entry v0.2.0-beta.20260727 -->
<section id="v0-2-0-beta-20260727">
  <p class="plate-no">v0.2.0-beta.20260727</p>
  <h2>27 July 2026</h2>
  <p>The first one.</p>
</section>
"""


def self_test() -> int:
    failures = 0

    def expect(condition: bool, label: str) -> None:
        nonlocal failures
        if condition:
            print(f"  ok: {label}")
        else:
            print(f"  WRONG: {label}")
            failures += 1

    entry = newest(FIXTURE)
    expect(entry is not None, "an entry is found")
    expect(entry["version"] == "v0.3.0-beta.20260803", "the newest one, not the first written")

    text = note(entry)
    expect("v0.3.0-beta.20260803" in text, "the version is named")
    expect("keep going without the phone" in text, "the curated summary is used")
    expect(len(text) <= 2000, "it fits inside what Discord accepts")
    expect(
        f"{SITE}/changelog#{entry['anchor']}" in text,
        "it links the entry on the changelog page, which is published again",
    )

    bare = dict(
        entry,
        summary="",
        detail="**Changed**\n- Something changed.\n- Something else did.",
        body="Changed Something changed. Something else did.",
    )
    bare_text = note(bare)
    expect("Something changed." in bare_text, "an entry with no lede falls back to its detail")
    expect(
        "- Something changed.\n- Something else did." in bare_text,
        "and the detail keeps its line breaks rather than reading as one run-on line",
    )

    empty = dict(entry, summary="", detail="", body="")
    expect(
        note(empty).strip()
        == f"**{empty['version']}** is out.\n\n\n\n{SITE}/changelog#{empty['anchor']}".strip(),
        "an entry with no detail still announces the version and links it, and nothing is invented",
    )
    expect(
        "is out." in note(empty) and note(empty).count("http") == 1,
        "and it invents no prose to fill the gap",
    )

    long_entry = dict(entry, summary="word " * 900)
    long_text = note(long_entry)
    expect(len(long_text) <= 2000, "an over-long summary is cut to fit")
    expect("…" in long_text, "and the cut is visible rather than silent")

    body = json.loads(payload(entry))
    expect(body["allowed_mentions"]["parse"] == [], "nothing in a note can ping a channel")
    expect(body["content"] == text, "the payload carries the note")

    expect(newest("<html></html>") is None, "a page with no releases announces nothing")

    real = newest(PAGE.read_text(encoding="utf-8"))
    expect(real is not None, "the shipped changelog still parses")
    expect(len(note(real)) <= 2000, "and its newest note fits")
    return 1 if failures else 0


def main() -> int:
    if "--self-test" in sys.argv:
        print("==> discord-release-note self-test")
        return self_test()

    previous = None
    if "--since" in sys.argv:
        path = pathlib.Path(sys.argv[sys.argv.index("--since") + 1])
        if path.is_file():
            previous = newest(path.read_text(encoding="utf-8"))

    entry = newest(PAGE.read_text(encoding="utf-8"))
    if entry is None:
        print("::notice::no releases on the changelog; nothing to announce.")
        return 0
    if previous and previous["version"] == entry["version"]:
        print(f"::notice::{entry['version']} was already the newest; nothing to announce.")
        return 0

    print(payload(entry))
    return 0


if __name__ == "__main__":
    sys.exit(main())
