#!/usr/bin/env python3
"""Post a release notification to Discord via webhook.

Usage:
  notify_discord.py --title "Whelk 2026.8.0 is live" --body-file notes.md \
      --channel live|beta|alpha|failure [--url https://getwhelk.com/changelog]

Reads DISCORD_WEBHOOK_URL from the environment. Body is truncated to
Discord's 4096-char embed limit with a link out to the full notes.
"""
import argparse
import json
import os
import pathlib
import sys
import urllib.error
import urllib.request

USER_AGENT = "Whelk-Release (+https://getwhelk.com)"

COLORS = {"live": 0x2ECC71, "beta": 0x9B59B6, "alpha": 0xF1C40F, "failure": 0xE74C3C}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--title", required=True)
    ap.add_argument("--body-file")
    ap.add_argument("--body", default="")
    ap.add_argument("--channel", choices=list(COLORS), default="live")
    ap.add_argument("--url", default="")
    args = ap.parse_args()

    body = args.body
    if args.body_file:
        body = pathlib.Path(args.body_file).read_text()
    if len(body) > 4000:
        body = body[:4000] + "\n…"

    embed = {"title": args.title, "description": body, "color": COLORS[args.channel]}
    if args.url:
        embed["url"] = args.url

    webhook = os.environ.get("DISCORD_WEBHOOK_URL")
    if not webhook:
        print(
            "DISCORD_WEBHOOK_URL is not set, so no release notification was "
            "sent. Add it as a repository secret and pass it as an env: on the "
            "step that calls this script.",
            file=sys.stderr,
        )
        return 1

    payload = json.dumps({"embeds": [embed]}).encode()
    try:
        req = urllib.request.Request(
            webhook,
            data=payload,
            headers={"Content-Type": "application/json", "User-Agent": USER_AGENT},
        )
        with urllib.request.urlopen(req) as r:
            if r.status not in (200, 204):
                print(f"Discord webhook returned {r.status}.", file=sys.stderr)
                return 1
    except urllib.error.HTTPError as refused:
        detail = ""
        try:
            if refused.fp is not None:
                detail = refused.read().decode(errors="replace").strip()[:200]
        except Exception:  # noqa: BLE001
            detail = ""
        said = f" It said: {detail}" if detail else ""
        if refused.code == 403:
            print(
                "Discord's edge refused the request with 403 before Discord saw "
                "it, so this is not the webhook: a rotated token answers 401 and "
                f"a deleted one answers 404.{said} Nothing about the release is "
                "affected.",
                file=sys.stderr,
            )
            return 1
        if refused.code in (401, 404):
            print(
                f"Discord refused the webhook with {refused.code}, which means it "
                "was rotated or deleted: mint a new one in the server's "
                "integration settings and replace the DISCORD_WEBHOOK_URL "
                f"secret.{said} Nothing about the release is affected.",
                file=sys.stderr,
            )
            return 1
        print(
            f"Discord refused the webhook with {refused.code}.{said} "
            "Nothing about the release is affected.",
            file=sys.stderr,
        )
        return 1
    except Exception as failed:  # noqa: BLE001
        print(
            f"Discord could not be reached ({failed}). "
            "Nothing about the release is affected.",
            file=sys.stderr,
        )
        return 1
    return 0


def self_test() -> int:
    """What this script must and must not do to a release.

    **The rule is one sentence: an announcement never fails a release.** By the
    time this runs the branch is cut, the tag is pushed and the lanes are
    dispatched, so there is nothing to undo and a red job would misreport a
    release that worked. The 2026.8 train did exactly that on 2026-08-15, on an
    uncaught `HTTPError`. **The webhook itself was good**: Cloudflare refused the
    post for its `User-Agent`, which the comment on `USER_AGENT` records. Saying
    otherwise here is the more expensive copy of the two, because a reader
    reaches it while asking what the rule is for.

    **Nothing here touches the network**, which is not tidiness. An earlier
    version POSTed to `discord.com` to provoke a 403, so on a machine with no
    route to Discord the third arm answered instead, the case failed, and the
    gate went red for exactly the outage the code exists to tolerate. It also
    sent a POST to a third party on every `precheck.sh` run, and could not
    cover the success path at all. The failures are injected instead.
    """
    import contextlib
    import io

    failures = []

    def run(label, expect_code, must_say, opener=None, webhook="https://example.invalid/hook"):
        was = os.environ.get("DISCORD_WEBHOOK_URL")
        if webhook is None:
            os.environ.pop("DISCORD_WEBHOOK_URL", None)
        else:
            os.environ["DISCORD_WEBHOOK_URL"] = webhook
        argv, real = sys.argv, urllib.request.urlopen
        sys.argv = ["notify_discord.py", "--channel", "beta", "--title", "t", "--body", "b"]
        if opener is not None:
            urllib.request.urlopen = opener
        caught = io.StringIO()
        try:
            with contextlib.redirect_stderr(caught):
                code = main()
        except BaseException as raised:  # noqa: BLE001
            failures.append(f"{label}: raised {raised!r} instead of returning")
            return
        finally:
            sys.argv, urllib.request.urlopen = argv, real
            if was is None:
                os.environ.pop("DISCORD_WEBHOOK_URL", None)
            else:
                os.environ["DISCORD_WEBHOOK_URL"] = was
        said = caught.getvalue()
        if code != expect_code:
            failures.append(f"{label}: exited {code}, expected {expect_code}")
        elif must_say and must_say not in said:
            failures.append(f"{label}: did not say {must_say!r}. Said: {said.strip()!r}")
        else:
            print(f"  ok   {label}")

    def refuses(status):
        def opener(_req):
            raise urllib.error.HTTPError("https://x", status, "no", {}, None)

        return opener

    def unreachable(_req):
        raise urllib.error.URLError("no route to host")

    def delivers(status):
        class Answer:
            def __enter__(self_inner):
                return self_inner

            def __exit__(self_inner, *_):
                return False

            @property
            def status(self_inner):
                return status

        return lambda _req: Answer()

    run("a delivered announcement returns 0", 0, "", delivers(204))
    run("a 200 is also delivered", 0, "", delivers(200))
    run("a 403 blames the edge, not the webhook", 1, "not the webhook", refuses(403))
    run("a 401 says the webhook was rotated", 1, "rotated or deleted", refuses(401))
    run("a 404 says the webhook was rotated", 1, "rotated or deleted", refuses(404))
    run("an unnamed code is reported plainly", 1, "refused the webhook with 429", refuses(429))

    def refuses_with_body(status, body):
        import io as _io

        def opener(_req):
            raise urllib.error.HTTPError(
                "https://x", status, "no", {}, _io.BytesIO(body.encode())
            )

        return opener

    run(
        "the edge's own answer is printed",
        1,
        "error code 1010",
        refuses_with_body(403, "error code 1010"),
    )
    run("a refusal carrying no body does not raise", 1, "Nothing about the release", refuses(403))
    run("an unexpected status is reported", 1, "returned 500", delivers(500))
    run("an unreachable Discord reports and does not raise", 1, "Nothing about the release", unreachable)
    run("a missing webhook reports and does not raise", 1, "is not set", None, None)
    run("a malformed webhook reports and does not raise", 1, "Nothing about the release", None, "not-a-url")

    sent = {}

    def capture(req):
        sent["agent"] = req.get_header("User-agent")
        raise urllib.error.URLError("captured")

    run("the request carries a named agent", 1, "", capture)
    if not sent.get("agent"):
        failures.append("no User-Agent was set, so Cloudflare will refuse every post")
    elif "Python-urllib" in sent["agent"]:
        failures.append(f"the default agent {sent['agent']!r} is the one Cloudflare refuses")
    else:
        print(f"  ok   the request carries {sent['agent']!r}")

    if failures:
        for failure in failures:
            print(f"  FAIL {failure}")
        print(f"\nnotify_discord: {len(failures)} failure(s)")
        return 1
    print("\nnotify_discord self-test clean (15 cases, no network)")
    return 0


if __name__ == "__main__":
    sys.exit(self_test() if "--self-test" in sys.argv else main())
