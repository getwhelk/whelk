#!/usr/bin/env python3
"""Insert a draft changelog entry into release-notes/changelog.html.

That file is the one place a release is written up. It is HTML rather than
anything else because it was the public changelog page until the run-up to the
Aug 13 launch took it off the site, and the parsers key on markers in it. It
is edited in place rather than generated from a second source that could
drift. The file stays something you can open
and edit by hand, before and after this runs.

What it writes is a DRAFT. Commit subjects are written for the repository, not
for the people reading getwhelk.com, so the weekly workflow opens a pull request
with this output rather than publishing it. Read it, rewrite it in the app's
voice, then merge. Nothing reaches the site unread.

Two things the draft does for that editing pass:

  - Chores, docs and CI subjects are written into an HTML comment instead of the
    page. They are almost never worth a reader's time, but hiding them outright
    would mean re-reading the git log to check. They sit in the draft, invisible
    to the site, ready to be promoted.
  - Each entry is fenced by `changelog:entry <tag>` comments, so re-running for
    a tag replaces that entry instead of adding a second one. The weekly release
    workflow is explicitly re-runnable and this has to be too.

Usage:
  scripts/release-notes.sh | scripts/changelog-entry.py --tag v0.2.0-beta.20260727
  scripts/changelog-entry.py --tag v0.2.0 --notes-file notes.md --date 2026-07-27

Reads the notes from stdin unless --notes-file is given. Pure stdlib.
"""

import argparse
import datetime as dt
import html
import pathlib
import re
import sys

PAGE = pathlib.Path(__file__).resolve().parent.parent / "release-notes" / "changelog.html"

INSERT_MARKER = "<!-- changelog:insert -->"
EMPTY_OPEN = "<!-- changelog:empty -->"
EMPTY_CLOSE = "<!-- /changelog:empty -->"

HEADINGS = {
    "Features": "Added",
    "Fixes": "Fixed",
    "Everything else": "Changed",
}
HIDDEN_BUCKET = "Chores / docs / CI"

PR_REF = re.compile(r"\s*\(#\d+\)\s*$")
CONVENTIONAL_PREFIX = re.compile(r"^(feat|fix|bug|add|ship|chore|docs|ci|refactor|test|bump)(\([^)]*\))?:\s*", re.I)
TAG_DATE = re.compile(r"\.(\d{4})(\d{2})(\d{2})$")
EM_DASH = re.compile(r"\s*—\s*")


def text(value: str) -> str:
    """Escape for an HTML text node.

    `quote=False` deliberately: this page is edited by hand after this runs, and
    a paragraph full of `&#x27;` is worse to read and rewrite than the apostrophe
    it stands for. Text nodes only, never an attribute.
    """
    return html.escape(value, quote=False)


def parse_notes(text: str) -> dict[str, list[str]]:
    """Group `- subject` lines under their `### bucket` heading, in file order."""
    buckets: dict[str, list[str]] = {}
    current: str | None = None
    for raw in text.splitlines():
        line = raw.strip()
        if line.startswith("### "):
            current = line[4:].strip()
            buckets.setdefault(current, [])
        elif line.startswith("- ") and current is not None:
            buckets[current].append(line[2:].strip())
    return buckets


def tidy(subject: str, rewritten: list[str] | None = None) -> str:
    """A commit subject, trimmed of the parts written for the repository."""
    subject = PR_REF.sub("", subject)
    subject = CONVENTIONAL_PREFIX.sub("", subject)
    if EM_DASH.search(subject):
        if rewritten is not None:
            rewritten.append(subject)
        subject = EM_DASH.sub(", ", subject)
    subject = subject.strip()
    return subject[:1].upper() + subject[1:] if subject else subject


def entry_date(tag: str, override: str | None) -> str:
    """The date to show, as `27 July 2026`.

    Preferred source is the tag itself, which the release workflow stamps with
    the UTC date it cut the release. Reading a clock here instead would drift
    from the tag whenever this runs on a later day, e.g. a re-run.
    """
    if override:
        day = dt.date.fromisoformat(override)
    elif match := TAG_DATE.search(tag):
        day = dt.date(int(match.group(1)), int(match.group(2)), int(match.group(3)))
    else:
        day = dt.datetime.now(dt.timezone.utc).date()
    return f"{day.day} {day:%B %Y}"


def slug(tag: str) -> str:
    return re.sub(r"[^a-z0-9]+", "-", tag.lower()).strip("-")


def render(tag: str, date: str, buckets: dict[str, list[str]], rewritten: list[str]) -> str:
    """The HTML for one release, fenced so a re-run can replace it."""
    out: list[str] = []
    out.append(f"    <!-- changelog:entry {text(tag)} -->")
    out.append(f'    <section class="plate-section" id="{slug(tag)}">')
    out.append(f'      <p class="plate-no">{text(tag)}</p>')
    out.append(f"      <h2>{text(date)}</h2>")

    wrote_any = False
    for bucket, heading in HEADINGS.items():
        items = [tidy(item, rewritten) for item in buckets.get(bucket, [])]
        items = [item for item in items if item]
        if not items:
            continue
        wrote_any = True
        out.append(f"      <h3>{heading}</h3>")
        out.append('      <ol class="steps">')
        for item in items:
            out.append(f"        <li><span>{text(item)}</span></li>")
        out.append("      </ol>")

    if not wrote_any:
        out.append("      <p>Maintenance only. Nothing a reader would notice changed.</p>")

    hidden = [tidy(item, rewritten) for item in buckets.get(HIDDEN_BUCKET, [])]
    hidden = [item for item in hidden if item]
    if hidden:
        out.append("      <!-- Chores, docs and CI, not rendered. Promote anything worth saying:")
        for item in hidden:
            out.append(f"           - {re.sub(r'-{2,}', '-', item)}")
        out.append("      -->")

    out.append("    </section>")
    out.append("    <!-- /changelog:entry -->")
    return "\n".join(out)


def strip_empty_state(page: str) -> str:
    """Drop the "nothing has shipped yet" block once something has."""
    start = page.find(EMPTY_OPEN)
    end = page.find(EMPTY_CLOSE)
    if start == -1 or end == -1:
        return page
    while start > 0 and page[start - 1] in " \t":
        start -= 1
    end += len(EMPTY_CLOSE)
    while end < len(page) and page[end] == "\n":
        end += 1
    return page[:start] + page[end:]


def drop_existing(page: str, tag: str) -> str:
    """Remove a previous entry for this tag, so a re-run replaces rather than repeats."""
    fence = re.compile(
        rf"[ \t]*<!-- changelog:entry {re.escape(tag)} -->.*?<!-- /changelog:entry -->\n*",
        re.S,
    )
    return fence.sub("", page)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--tag", required=True, help="the release tag, e.g. v0.2.0-beta.20260727")
    parser.add_argument("--notes-file", help="release-notes.sh output (default: stdin)")
    parser.add_argument("--date", help="ISO date to show; default is the date in the tag")
    parser.add_argument("--page", type=pathlib.Path, default=PAGE, help="the changelog page to edit")
    args = parser.parse_args()

    text = pathlib.Path(args.notes_file).read_text() if args.notes_file else sys.stdin.read()
    buckets = parse_notes(text)
    if not any(buckets.values()):
        print(f"No changes parsed from the notes; leaving {args.page.name} alone.", file=sys.stderr)
        return 0

    page = args.page.read_text()
    if INSERT_MARKER not in page:
        print(
            f"{args.page} has no {INSERT_MARKER} marker, so there is nowhere to put the entry.\n"
            "Restore the marker above the newest entry and run this again.",
            file=sys.stderr,
        )
        return 1

    rewritten: list[str] = []
    page = drop_existing(page, args.tag)
    page = strip_empty_state(page)
    entry = render(args.tag, entry_date(args.tag, args.date), buckets, rewritten)
    page = page.replace(INSERT_MARKER, f"{INSERT_MARKER}\n\n{entry}", 1)
    args.page.write_text(page)

    shown = sum(len(buckets.get(bucket, [])) for bucket in HEADINGS)
    hidden = len(buckets.get(HIDDEN_BUCKET, []))
    print(f"Drafted {args.tag} into {args.page.name}: {shown} entries, {hidden} held back as a comment.")
    for subject in rewritten:
        print(f"  em dash rewritten to a comma, check it reads: {subject}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
