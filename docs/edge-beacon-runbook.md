# Runbook: the edge beacon

## State

**The edge does not inject a beacon now.** A fetch of `/`, `/pricing` and
`/privacy` used `Accept: text/html` and a cache-busting query. Each response
had zero `<script>` tags and zero beacon markers.

`check-site-current.py` reports the pages as stale. The cause is a deploy that
is behind the tree, not the beacon. A beacon adds approximately 359 bytes to
each page. Production serves **fewer** bytes than the tree holds, not more.

Thus the procedure below is for a beacon that comes back. It is not a fix that
waits for use. The `deploy-site` job of `deploy.yml` runs the check after each
deploy, as a hard gate. The `nightly-gate` job of `monitor.yml` runs `--edge`
each day, whether `main` changed or not. It fails when a served page holds a
`<script>`, because `site/` holds none.

## What happened

`scripts/check-site-current.py` found that Cloudflare Web Analytics injected a
beacon script into each page of getwhelk.com. It injected the script only into
the response to a request that sends `Accept: text/html`. Each real browser
sends that header, and almost no probe sends it.

The colophon on each page promises "no requests to anyone else's servers". The
edge broke that promise for the operator.

## Fix (Cloudflare dashboard, ~2 minutes)

1. In the Cloudflare dashboard, go to the getwhelk.com zone, then to
   **Analytics & Logs → Web Analytics**.
2. If the site is in the list, **disable automatic setup** (the JS snippet
   injection). Alternatively, remove the site from Web Analytics fully.
   Server-side zone analytics need no injection, and they can stay on.
3. Examine **Speed → Optimization** and **Scrape Shield**. Rocket Loader, Email
   Obfuscation and Mirage each inject a script too. Set all three to off for
   this zone.

Email Obfuscation is important here. The colophon and the support pages have
plain mailto links. Email Obfuscation rewrites these links with an injected
script.

## Verify

Use any machine. The check found that the Accept header controls the
injection, so send that header:

    curl -s -H "Accept: text/html" "https://getwhelk.com/?nocache=$(date +%s)" \
      | grep -c "cloudflareinsights\|beacon.min.js\|rocket-loader\|email-decode"

The correct result is `0`. Then compare the served bytes with the repository:

    python3 scripts/check-site-current.py

## Keep it fixed

The `deploy-site` job of `deploy.yml` runs this check after each deploy, and
fails when the site is not current. The schedule of `monitor.yml` starts the
`nightly-gate` job each day at 00:00 UTC. The schedule does not look for a
change on `main`. The job runs `check-site-current.py --edge`. Thus a day when
`main` did not change also gets the check. Only a scheduled run can find a
beacon that comes back between deploys. A toggle at the edge makes no commit,
so only a recurring check finds it. The
nightly check needs no tree: `site/` holds no `<script>`, so any script that a
page serves is one the edge injected.

**There is intentionally no currency check against `main`.** A change that
lands on `main` does not move production. Production moves at a live promotion,
when `deploy-site` runs at the live tag (WHK-1480). Thus, when a site change
lands on `main`, production is _correctly_ behind the tree. A currency check at
that point fails on each site change, and a check that people expect to fail
teaches them to ignore it. That is why the nightly checks only for an injected
script.

To run the check manually at any time, use
`python3 scripts/check-site-current.py` from a checkout of the live tag, or
`python3 scripts/check-site-current.py --edge` from any checkout.
Alternatively, start `monitor.yml`, which runs the `nightly-gate` job:

    gh workflow run monitor.yml --ref main
