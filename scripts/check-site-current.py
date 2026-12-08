#!/usr/bin/env python3
"""Is getwhelk.com serving what the `production` branch holds?

**It compares against `production`, not `main`, and that is the whole of what
this docstring used to get wrong.** A merge to `main` deploys to **staging**.
Production moves only when the Promote workflow fast-forwards the `production`
branch, so `main` running ahead of production is the ordinary state between
promotions rather than a fault. Asked against `main`, this check goes red on the
first unpromoted site commit and stays red until somebody promotes, which is the
failure mode `docs/edge-beacon-runbook.md` refuses in a lane it declined to add:
a check that is expected to be red teaches everyone to ignore it.

So `deploy-site` runs it at the commit it deployed, which is the live tag
(WHK-1480), and this reads the tree it is given. The nightly runs `--edge`,
which needs no tree: `site/` holds no `<script>`, so a script served from the
edge is one the edge injected. The
headline names the ref it compared, because a local run from a `main` checkout
will differ for a reason that is not staleness, and a reader has to be able to
tell the two apart.

**Why this exists.** `deploy-site.yml` has been failing since 2026-08-05, when
`CLOUDFLARE_API_TOKEN` was replaced to add R2 access and the Workers scope did
not come with it. The cause needs a token only Duncan can mint. This is not that
fix.

What it addresses is the cost the row records: production went stale **three
times**, and each time it was noticed by somebody happening to look. A failing
deploy is visible only in that workflow's own run, and the merge that triggered
it reports green. So the site served a paragraph that had been wrong since the
macOS binary lane landed, and nothing said so.

This asks the site directly, so it catches staleness whatever the cause: a bad
token, a hand deploy somebody forgot, a merge that never ran the lane.

**The comparison is exact rather than a heuristic.** Cloudflare serves `site/`
as static assets byte for byte, verified against the live site before this was
written: `/` is `site/index.html` and `/docs` is `site/docs.html`, to the byte.
So a difference is a difference, never a transformation.

**Every request carries a cache-buster, and that is load-bearing.** The row
records a hand deploy that read as failed because a plain `curl` returned
`cf-cache-status: HIT`. A check that reads the edge cache reports yesterday's
site and calls it current, which is worse than no check.

**Every request also sends `Accept: text/html`, and that is the other half.**
This check found Cloudflare Web Analytics injecting a beacon script into all
sixteen pages, which is a third-party request on a site whose colophon promises
none. The injection is triggered by the `Accept` header: with `text/html` it
fires, with curl's default `*/*` it does not. So the first twenty probes said the
site was clean and every real browser was being served the beacon.

That makes this one byte comparison do two jobs. Anything the edge adds to a
page changes its bytes, so an injected script, a rewritten link or an inlined
banner all read as a difference here. A check that asked the way a script asks
rather than the way a browser asks would have seen none of it.
"""

import argparse
import pathlib
import subprocess
import sys
import time
import urllib.error
import urllib.request
from collections.abc import Callable

ROOT = pathlib.Path(__file__).resolve().parent.parent
SITE = ROOT / "site"
HOST = "https://getwhelk.com"


def served_path(page: pathlib.Path) -> str:
    """The URL a page is served at.

    `html_handling: auto-trailing-slash` is on, so `index.html` is `/` and
    `docs.html` is `/docs`. Asking for `/docs.html` gets a 307, which is why this
    maps names rather than using them directly.
    """
    if page.name == "index.html":
        return "/"
    if page.parent.name == "docs":
        return f"/docs/{page.stem}"
    return "/" + page.stem


def fetch(url: str, timeout: float) -> bytes:
    request = urllib.request.Request(
        url,
        headers={
            "Accept": "text/html,application/xhtml+xml",
            "Cache-Control": "no-cache",
            "Pragma": "no-cache",
            "User-Agent": "whelk-site-currency-check",
        },
    )
    with urllib.request.urlopen(request, timeout=timeout) as response:
        return response.read()


def injects_script(served: bytes) -> bool:
    return b"<script" in served.lower()


def check_edge(pages: list[pathlib.Path], host: str, timeout: float) -> int:
    buster = str(time.time_ns())
    injected: list[str] = []
    unreachable: list[str] = []
    for page in pages:
        path = served_path(page)
        try:
            served = fetch(f"{host}{path}?cb={buster}", timeout)
        except urllib.error.HTTPError as failure:
            if failure.code != 404:
                unreachable.append(f"{path}: HTTP {failure.code}")
            continue
        except (urllib.error.URLError, TimeoutError) as failure:
            unreachable.append(f"{path}: {failure}")
            continue
        if injects_script(served):
            injected.append(path)
    for line in unreachable:
        print(f"could not be read: {line}", file=sys.stderr)
    if injected:
        print(
            f"::error::getwhelk.com serves a <script> on {len(injected)} page(s), and site/ holds none. "
            "The edge is injecting it. Check the zone's Web Analytics and Speed settings "
            "(docs/edge-beacon-runbook.md).",
            file=sys.stderr,
        )
        for path in injected:
            print(f"  {path}", file=sys.stderr)
        return 1
    print(f"getwhelk.com serves no injected script ({len(pages) - len(unreachable)} of {len(pages)} pages read).")
    return 0


def _git(*arguments: str) -> str | None:
    """What git says, or `None` when it cannot answer."""
    try:
        return subprocess.run(
            ["git", *arguments],
            capture_output=True,
            text=True,
            check=True,
            cwd=ROOT,
        ).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return None


def stale_headline(count: int, annotate: bool) -> str:
    """The one line that says the site is not serving this commit.

    **`::error::` is a separate channel from the exit code.** The runner parses
    workflow commands out of a step's output, stderr included, and posts a red
    annotation on the run for each one. Exiting 0 does not suppress it.

    That matters to `deploy-site.yml`, which polls this script while the edge
    catches up and treats a still-stale site as a warning. Without this switch
    every attempt in that loop posted an error annotation, so the run showed red
    on exactly the case the lane was changed to stop calling a failure. The
    nightly keeps the annotation, because there it is a real failure.
    """
    prefix = "::error::" if annotate else ""
    return (
        f"{prefix}getwhelk.com is serving {count} page(s) that differ from "
        f"{describe_ref()}."
    )


def ref_phrase(ref: str | None) -> str:
    """The wording, from a ref somebody else resolved.

    **Pure, because the cases have to be able to drive it.** This asked git
    itself, so its self-test could only assert on whichever ref the runner
    happened to be on: it went red on a detached checkout, and it passed on a
    wrong ref, since the disambiguating clause carries the word `production` too.

    Production serves the `production` branch, so a comparison against anything
    else differs for a reason that is not staleness. Saying which tree was read
    is what lets a person tell "the site is behind" from "you ran this on
    `main`".
    """
    if not ref or ref == "HEAD":
        return "this commit"
    if ref == "production":
        return "`production`"
    return f"`{ref}` (production serves `production`)"


def describe_ref(git: Callable[..., str | None] = _git) -> str:
    """What this checkout is, for the headline."""
    return ref_phrase(_head_ref(git))


def _head_ref(git: Callable[..., str | None] = _git) -> str | None:
    """The branch this checkout is on, or its short SHA when detached.

    **`--abbrev-ref` answers `HEAD` on a detached checkout**, which is a word
    rather than a ref and reads as one in a headline. `deploy-site.yml` checks
    out `inputs.sha || github.sha`, so it is always detached, and it is the only
    caller that shows this line to a person: it polls with `--no-annotate` and
    writes the last attempt into the step summary. Without this fallback that
    line always read "differ from this commit" and never named a tree, which is
    the case a rollback dispatch needs most, since there the branch and the edge
    disagree on purpose.

    The short SHA rather than a neutral phrase, because a detached checkout has a
    concrete answer and the SHA is it.

    Returns `None` when git cannot answer at all, because a headline is not worth
    failing a check over. The resolver is a parameter so the self-test can drive
    every answer without a second checkout.
    """
    branch = git("rev-parse", "--abbrev-ref", "HEAD")
    if branch and branch != "HEAD":
        return branch
    return git("rev-parse", "--short", "HEAD") or None


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--host", default=HOST, help="where to ask (default: the production site)"
    )
    parser.add_argument("--timeout", type=float, default=30.0)
    parser.add_argument(
        "--edge",
        action="store_true",
        help="check only that the edge injects no script, not that the site matches this tree",
    )
    parser.add_argument(
        "--no-annotate",
        action="store_true",
        help="report staleness as plain text, with no ::error:: workflow command",
    )
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="check this script's own reasoning, without touching the network",
    )
    arguments = parser.parse_args()

    if arguments.self_test:
        return self_test()

    pages = sorted(SITE.glob("*.html")) + sorted(SITE.glob("docs/*.html"))
    if not pages:
        print("error: no pages found in site/", file=sys.stderr)
        return 1

    if arguments.edge:
        return check_edge(pages, arguments.host, arguments.timeout)

    buster = str(time.time_ns())
    stale: list[str] = []
    unreachable: list[str] = []

    for page in pages:
        path = served_path(page)
        url = f"{arguments.host}{path}?cb={buster}"
        try:
            served = fetch(url, arguments.timeout)
        except urllib.error.HTTPError as failure:
            stale.append(f"{path}: HTTP {failure.code}, {page.relative_to(ROOT)} exists here")
            continue
        except (urllib.error.URLError, TimeoutError) as failure:
            unreachable.append(f"{path}: {failure}")
            continue
        if served != page.read_bytes():
            stale.append(
                f"{path}: serving {len(served)} bytes, "
                f"{page.relative_to(ROOT)} holds {len(page.read_bytes())}"
            )

    if unreachable:
        print("could not be read:", file=sys.stderr)
        for line in unreachable:
            print(f"  {line}", file=sys.stderr)

    if stale:
        print(
            stale_headline(len(stale), annotate=not arguments.no_annotate),
            file=sys.stderr,
        )
        for line in stale:
            print(f"  {line}", file=sys.stderr)
        print(
            "\nThree things produce this, and the lines above tell them apart.\n"
            "\n"
            "**A page answered `HTTP 404`.** It is in `site/` here and the edge\n"
            "does not have it, so no byte comparison was possible. One page means\n"
            "a file added by a commit this lane never deployed. Every page at once\n"
            "means the Worker itself is not deployed, and `bunx wrangler deploy`\n"
            "is the fix rather than a purge.\n"
            "\n"
            "**A deploy did not land.** The site is served from `site/` as static\n"
            "assets, so pages differ by whatever the missed commits changed.\n"
            "`deploy-site.yml` failed for a day on a missing Workers scope, and a\n"
            "merge touching site/** then needs `bunx wrangler deploy` by hand.\n"
            "\n"
            "**The edge is rewriting the page.** Every page differing by the same\n"
            "number of bytes is the signature: Cloudflare Web Analytics injected a\n"
            "beacon into all sixteen at +359 bytes each, which is a third-party\n"
            "request the colophon promises the site does not make. Check the zone's\n"
            "Web Analytics and Speed settings before looking for a bad deploy.",
            file=sys.stderr,
        )
        return 1

    if unreachable:
        print(
            f"::warning::{len(unreachable)} page(s) could not be read, "
            f"so this run checked {len(pages) - len(unreachable)} of {len(pages)}."
        )
        return 0

    print(f"getwhelk.com matches this commit ({len(pages)} pages).")
    return 0


def self_test() -> int:
    """The path mapping, which is the one piece of reasoning here.

    Everything else is a byte comparison. This is the part that would silently
    check the wrong URL, and `/docs.html` answering 307 rather than 200 is
    exactly how it would go unnoticed.
    """
    cases = {
        "index.html": "/",
        "docs.html": "/docs",
        "pricing.html": "/pricing",
        "aup.html": "/aup",
        "docs/install.html": "/docs/install",
    }
    failures = 0
    for name, expected in cases.items():
        actual = served_path(SITE / name)
        if actual != expected:
            print(f"  {name}: expected {expected}, got {actual}", file=sys.stderr)
            failures += 1
    nested = sorted(
        page.relative_to(SITE).as_posix()
        for page in SITE.rglob("*.html")
        if page.parent not in (SITE, SITE / "docs")
    )
    if nested:
        print(
            f"  pages below the top level are never checked: {', '.join(nested)}",
            file=sys.stderr,
        )
        failures += len(nested)
    for served, expected in {
        b"<html><body>plain</body></html>": False,
        b'<html><head><SCRIPT defer src="https://static.cloudflareinsights.com/beacon.min.js"></SCRIPT>': True,
        b"<p>a &lt;script&gt; in prose</p>": False,
    }.items():
        if injects_script(served) != expected:
            print(f"  injects_script({served[:40]!r}) is not {expected}", file=sys.stderr)
            failures += 1
    scripted = sorted(p.relative_to(SITE).as_posix() for p in SITE.rglob("*.html") if injects_script(p.read_bytes()))
    if scripted:
        print(f"  site/ holds a <script>, so the edge check cannot tell it apart: {', '.join(scripted)}", file=sys.stderr)
        failures += len(scripted)
    annotated = stale_headline(2, annotate=True)
    plain = stale_headline(2, annotate=False)
    phrases = {
        "production": "`production`",
        "main": "`main` (production serves `production`)",
        "HEAD": "this commit",
        "": "this commit",
        None: "this commit",
    }
    for ref, expected in phrases.items():
        actual = ref_phrase(ref)
        if actual != expected:
            print(f"  ref_phrase({ref!r}) is {actual!r}, expected {expected!r}", file=sys.stderr)
            failures += 1
    resolutions = {
        "a1b2c3d": lambda *a: "HEAD" if "--abbrev-ref" in a else "a1b2c3d",
        "production": lambda *a: "production" if "--abbrev-ref" in a else "a1b2c3d",
        None: lambda *a: None,
    }
    for expected_ref, resolver in resolutions.items():
        actual_ref = _head_ref(resolver)
        if actual_ref != expected_ref:
            print(f"  _head_ref is {actual_ref!r}, expected {expected_ref!r}", file=sys.stderr)
            failures += 1
    if describe_ref(git=lambda *a: None) != "this commit":
        print("  a checkout git cannot read lost its neutral headline", file=sys.stderr)
        failures += 1
    if not annotated.startswith("::error::"):
        print("  stale_headline(annotate=True) lost its ::error:: command", file=sys.stderr)
        failures += 1
    if "::" in plain:
        print(f"  stale_headline(annotate=False) still carries a command: {plain}", file=sys.stderr)
        failures += 1
    if annotated.removeprefix("::error::") != plain:
        print("  the two headlines disagree about anything but the prefix", file=sys.stderr)
        failures += 1

    if failures:
        print(f"check-site-current.py --self-test: {failures} failure(s)", file=sys.stderr)
        return 1
    print("check-site-current.py --self-test ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
