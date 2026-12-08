# Staging, behind Cloudflare Access

The staging domain is not in this repository. It is the `STAGING_DOMAIN`
secret in the CI store. `scripts/render-wrangler.py` writes it into the
wrangler configs before a deploy. This page writes it as `<staging-domain>`.

Four services run a second time under `<staging-domain>`. Thus a person can
test a change from end to end before it gets to a user. Cloudflare Access is
the gate.

**Why Access and not Tailscale.** A Cloudflare Worker cannot operate behind
Tailscale. Workers run on the public edge and have no tailnet interface. Thus
there were three options: an Access policy on the zone, a host on the tailnet
in place of Workers, or a shared secret in front of a public origin. Duncan
chose Access. Nothing here operates a tailnet. The rule that Whelk never builds
a mesh or a coordination server does not change.

| production              | staging                     |
| ----------------------- | --------------------------- |
| `getwhelk.com`          | `<staging-domain>`          |
| `account.getwhelk.com`  | `account.<staging-domain>`  |
| `relay.getwhelk.com`    | `relay.<staging-domain>`    |
| `demo.getwhelk.com`     | `demo.<staging-domain>`     |
| `demo-hub.getwhelk.com` | `demo-hub.<staging-domain>` |

Each service has an `[env.staging]` block in its `wrangler.jsonc`. The demo
directory holds two Workers, so the second Worker has its block in
`hub-wrangler.jsonc`. The `deploy-staging` job in `.github/workflows/deploy.yml`
deploys them. It runs at `main` when a change touches a service. A maintainer
can also run it with `gh workflow run deploy.yml -f lane=staging`.

**Staging is rung 2 of the promotion ladder**, and that is what `main` now
means. A change gets to production only through a promotion, never through a
merge. `docs/release-process.md` has the ladder and the reasons for it. This
file is about the environment itself.

## What has to exist first, and it is all console work

The lane stops before it deploys anything if the first item is not done.
The reason is that the wrangler error names a zone id, not a nameserver.

**The first two items are already done, so this list writes them in the
present tense.** An item that a reader must still do is an instruction. Thus
the mood of each item tells which kind it is. If a person reads item 2 as a
task, that person makes a second KV namespace and then must find which id is
correct.

1. **The nameservers point at Cloudflare.** `<staging-domain>` answers
   `quincy.ns.cloudflare.com` and `rosalie.ns.cloudflare.com`.

   **Nobody must make a DNS record by hand.** Every staging hostname, the root
   included, uses `custom_domain: true`. Thus wrangler makes the proxied record
   during the deploy. The production site config uses zone routes instead.
   That works only because `getwhelk.com` was parked and proxied before the
   Worker existed. A zone imported from a registrar has no such record. The
   same configuration here would deploy without an error and never serve a
   request. That is the one silent failure in this environment.

   **A record that already exists is the other half of this problem. It stops
   the deploy, and the stop is not silent.** The zone scan of Cloudflare copies
   all records that the registrar served. Thus an `A` or `AAAA` record at the
   root or at `www` can come with the zone. Wrangler treats an existing record
   at a custom-domain hostname as a conflict. The `deploy-staging` lane runs
   without interaction, so nothing can answer the prompt. This zone has no such record.
   For a zone imported later, delete any `A`, `AAAA` or `CNAME` at the root and
   at `www` before its first deploy.

2. **The staging KV namespace exists.** Its id is the `SEATS_KV_ID_STAGING`
   secret in the CI store, and `scripts/render-wrangler.py` writes it into the
   config before a deploy. `account/src/tests/email.rs` asserts that it is different from the production
   namespace. Thus a paste error cannot silently point staging at real
   customers.

3. **Set the staging secrets of each service.** They are separate values, not
   copies:

   ```bash
   cd account && bunx wrangler secret put WHELK_LICENSE_KEY --env staging
   cd account && bunx wrangler secret put STRIPE_WEBHOOK_SECRET --env staging
   cd relay   && bunx wrangler secret put RELAY_TOKEN --env staging
   cd relay   && bunx wrangler secret put APNS_KEY_ID --env staging
   cd relay   && bunx wrangler secret put APNS_TEAM_ID --env staging
   cd relay   && bunx wrangler secret put APNS_PRIVATE_KEY --env staging
   ```

   `RELAY_TOKEN` is the most important. Whelk Server sends that bearer. If the
   two environments share one value, a staging server can wake a real phone.

   Use the Stripe **test mode** webhook secret.

4. **Create the Access application**, below.

## The relay's staging secrets, and where each value comes from

The relay has four secrets, and only one of them is new.

**`RELAY_TOKEN` must be a new value.** Whelk Server sends this bearer. If the
two environments share one value, a staging server can wake a real phone. Generate the
value. Do not make one up:

```bash
openssl rand -base64 32
```

**The three APNs values are the same as the production values.** One `.p8` key
signs for the two APNs hosts. `APNS_ENVIRONMENT` selects the host, not the key.
Thus these values come from the usual location: the Apple Developer portal,
under Keys. The `.p8` file is the file that you downloaded when you created the
key.

| secret             | what it is                                | where it comes from                                        |
| ------------------ | ----------------------------------------- | ---------------------------------------------------------- |
| `RELAY_TOKEN`      | the bearer a server sends                 | generate a new one, above                                  |
| `APNS_KEY_ID`      | the key's 10-character id                 | the `.p8` filename, `AuthKey_ABCD123456.p8`, or the portal |
| `APNS_TEAM_ID`     | the developer team id                     | top right of the Apple Developer portal                    |
| `APNS_PRIVATE_KEY` | the `.p8` contents, PEM, newlines and all | the file itself                                            |

```bash
cd relay
bunx wrangler secret put RELAY_TOKEN      --env staging
bunx wrangler secret put APNS_KEY_ID      --env staging
bunx wrangler secret put APNS_TEAM_ID     --env staging
bunx wrangler secret put APNS_PRIVATE_KEY --env staging < AuthKey_XXXXXXXXXX.p8
```

On the first of these commands, wrangler offers to create a Worker with the
name `whelk-wake-relay-staging`. Answer yes. Nothing has deployed to staging
yet, so the Worker does not exist. The first deploy fills it in.

### Point a Whelk Server at the staging relay

Whelk Server needs two environment variables. Without both, it contacts no new
host:

```bash
WHELK_PUSH_RELAY_URL=https://relay.<staging-domain>/wake
WHELK_PUSH_RELAY_TOKEN=<the RELAY_TOKEN generated above>
```

`APNS_ENVIRONMENT` in the staging config is `production`. This value looks
incorrect, but it is correct. See the section above.

## The Access applications

**Use four applications, not one application with four policies.** People
often make an error here, and this page had the error once: **the policy page
has no path field**. The scope is on the _application_, in the domain row. That
row has Subdomain, Domain and Path. A policy has only an action and the people
that it matches.

Cloudflare uses the **most specific application** for a request. Thus a narrow
application with a Bypass has priority over a broad application with an Allow.
This match controls the result, not the order of the policies.

In the Zero Trust dashboard, go to **Access**, **Applications**, **Add an
application**, **Self-hosted**. Do this four times.

### 1. The Stripe webhook

| field            | value                           |
| ---------------- | ------------------------------- |
| Application name | `Whelk staging: Stripe webhook` |
| Subdomain        | `account`                       |
| Domain           | `<staging-domain>`              |
| **Path**         | `stripe/webhook`                |

One policy: **Action** Bypass, **Include** Everyone.

Stripe is not a person. Without this application, Stripe sends a post and gets
a redirect to the identity provider, not to the Worker. Then each subscription
event is lost silently. That looks like a broken account service, not a gate
that operates correctly. `STRIPE_WEBHOOK_SECRET` protects the route: the
Worker verifies the signature before it reads the body.

### 2. The demo endpoint

| field            | value                                     |
| ---------------- | ----------------------------------------- |
| Application name | `Whelk staging: demo`                     |
| Subdomain        | `demo`                                    |
| Domain           | `<staging-domain>`                        |
| Path             | leave empty, so the whole host is covered |

One policy: **Action** Bypass, **Include** Everyone.

This endpoint is an OpenAI-compatible API that the app connects to. It is not
a page that a person opens. It holds nothing, reads nothing, and answers with a
constant.

### 3. The demo hub endpoint

| field            | value                                     |
| ---------------- | ----------------------------------------- |
| Application name | `Whelk staging: demo hub`                 |
| Subdomain        | `demo-hub`                                |
| Domain           | `<staging-domain>`                        |
| Path             | leave empty, so the whole host is covered |

One policy: **Action** Bypass, **Include** Everyone.

The reason is the same as for the demo endpoint. The app uses this endpoint as
an API. The Access gate would answer the pairing probe with a redirect, and the
pairing would fail at the handshake. The endpoint runs a scripted session from
a constant. It holds a session in memory only, and it writes nothing.

### 4. The relay

| field            | value                  |
| ---------------- | ---------------------- |
| Application name | `Whelk staging: relay` |
| Subdomain        | `relay`                |
| Domain           | `<staging-domain>`     |
| Path             | leave empty            |

One policy: **Action** Bypass, **Include** Everyone.

Whelk Server sends a post with a bearer token, and it also cannot complete an
identity flow. `RELAY_TOKEN` protects the relay. Without a matching bearer, the
relay answers `401`. It accepts only `POST /wake`. Any other request gets a
`404` or a `405` before the relay examines authentication.

### 5. Everything else

| field            | value                                    |
| ---------------- | ---------------------------------------- |
| Application name | `Whelk staging`                          |
| Subdomain        | leave empty                              |
| Domain           | `<staging-domain>`                       |
| Path             | leave empty                              |
| _+ Add domain_   | Subdomain `*`, Domain `<staging-domain>` |

One policy: **Action** Allow, **Include** Emails, and your address.

The two domain rows cover the root and every subdomain. The applications above
are more specific. Thus each of them has priority for its own hostname and
path.

### What the deploy lane checks

The lane requires that `<staging-domain>` and `account.<staging-domain>` refuse
an anonymous request. It also requires that the relay **refuse** an
unauthenticated `POST /wake` with a `401`. The second check is the stronger
test. The relay must answer anonymous requests, so the important point is that
its own control operates.

## Deploy

**At `main`, with no request from a person.** The lane runs when a change at
`main` touches `site/`, `wrangler.jsonc`, `account/`, `relay/` or `demo/`. The
production deploy lanes are manual. Each run deploys all five Workers.

**By hand, at `main`.** Run
`gh workflow run deploy.yml --ref main -f lane=staging`. The run deploys every service. No lane previews a branch.

Promotion does not read a staging record. `docs/release-process.md` describes
how a change moves to production.

The last step reports what each hostname answered to an anonymous request.
**A 200 is the finding**, not the success. A host that Access protects refuses
an anonymous request with a redirect, a 401 or a 403. The step fails the lane
when a gated host answers an anonymous request, or when the relay does not
refuse `/wake` with `401`. A host that gives no answer is only reported.

## What staging cannot test

The app talks to endpoints that a user configures. Thus nothing here tests the
client against a model. A staging environment tests the **services**:
licensing, the invite path, the wake relay, the demo endpoint, and the
marketing pages.

The pages still say `getwhelk.com`, in every absolute link and in the colophon,
because `xtask lint-colophon` keeps them that way. Thus the site on
`<staging-domain>` is the production site at an unlisted hostname. It is not a
simulation of a second deployment.
