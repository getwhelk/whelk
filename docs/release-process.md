# How anything reaches anybody

There is one ladder with four rungs, and every surface uses the same ladder. Web
and native are different only in the top rungs. `docs/ci.md` lists the
workflows that do each step.

| rung | ref                      | web                                    | native                                 |
| ---- | ------------------------ | -------------------------------------- | -------------------------------------- |
| 1    | a pull request           | the check jobs of `ci.yml`             | the check jobs of `ci.yml`             |
| 2    | `main`                   | deploys to the staging domain          | the nightly at 12:00 UTC               |
| 3    | `beta-<build>`, `rc-<build>` | not used                           | beta, then store review at rc          |
| 4    | `v<build>`               | the production deploys of `deploy.yml` | live, the stores and the live pointers |

**The ladder has one base rule. A channel is a tag on a commit of `main`.** No
branch other than `main` carries a channel, and no job moves a branch.
`promote.yml` writes each tag, or dg pushes it.

`scripts/fast-forward-branch.sh` keeps the old rule that a branch moves only by
fast-forward. Its `--self-test` runs in the gates. No workflow calls it.

## What `main` means

`main` is the integration branch. A merge deploys to **staging**, and no person
outside the project receives it.

That rung is the purpose of the ladder. The production deploys need a person.
Thus the account service, the wake relay, the demo endpoint, the downloads
Worker and the marketing site do not go live when a pull request merges.

## The web

### Deploy a change

1. Open a pull request. `ci.yml` runs the check jobs that the diff selects. dg
   approves and merges it.
2. The merge starts `deploy-staging` in `deploy.yml` when the change touches
   `site/`, `wrangler.jsonc`, `account/`, `relay/` or `demo/`. The job deploys
   every staging Worker. It makes sure that Cloudflare Access refuses an
   anonymous request.
3. Examine the result. `docs/staging.md` gives the hostnames and the parts that
   Access protects.
4. A live promotion deploys each production surface at the live tag
   (WHK-1480, `docs/RELEASING.md`). Each production job waits for dg in the
   `release` environment.
5. For a fix between releases, dispatch `deploy.yml` at the commit, with the
   `lane` of the surface:

   ```bash
   gh workflow run deploy.yml --ref main -f lane=account
   ```

   **No job deploys production by itself.** A production deploy is an action
   toward the public, so it occurs only when a person requests it.

   Each job runs its own verification. A Workers deploy of unchanged code
   changes nothing and takes one minute.

6. `monitor.yml` probes the public endpoints one time each day at 00:00 UTC.

### Roll back

**A rollback is a deploy, never a branch move.** Dispatch `deploy.yml` with the
`lane` of the service at the last good commit. The lanes are `site`, `account`,
`relay`, `demo` and `downloads`.

```bash
gh workflow run deploy.yml --ref <last-good-sha-or-tag> -f lane=site
```

**The deploy job is the rollback path. There is intentionally no separate
path.** A job already has the correct concurrency group. It already runs the
test suite of that service. It already ends with its own verification:

- The site job purges the edge and reads every page again.
- The account job checks `/health`.
- The relay job makes sure that it still refuses an unauthenticated wake.

A separate rollback workflow must repeat all of that. On a rollback, the purge
is the most important step, because visitors get the cached copy.

At its end, each job runs `scripts/note-production-gap.sh`. The script writes
the commit that the surface serves into the summary of the run.

### The cost, stated rather than buried

A merge does not ship the site. A person must promote a build or dispatch a
deploy. That is all of the benefit and all of the cost.

## Native

Every native channel comes from `main` (ADR-0175). `docs/RELEASING.md` is the
operational source of truth.

- **The nightly.** The 12:00 UTC schedule of `release.yml` runs every release
  job at the tip of `main` when no nightly at that commit has passed. The run
  is the nightly channel.
- **The weekly schedule.** `promote.yml` promotes the newest green nightly to
  beta on Monday. It starts the review stage at that beta tag on Tuesday.
- **A beta promotion** comes from the schedule, or from dg. `promote.yml` writes
  `beta-<build>` and starts `release.yml` at it. Beta reaches external testers
  only: external TestFlight and the Play beta track.
- **An rc promotion** is dg's. `promote.yml` writes `rc-<build>` on the commit
  of the beta and starts the review jobs. `review-apple` submits the build to
  App Review. `review-android` sends it to Play production review.
- **A live promotion** is dg's. `promote.yml` writes `v<build>` and starts the
  release and store jobs. `store-apple` releases the version that Apple
  approved. `store-android` names the Play Console "Publish changes" step,
  which dg presses. The beta, rc and live tags sit on one commit, so live
  releases the build that rc submitted.
- **The changelog entry comes first.** The `changelog-gate` job runs
  `scripts/require-changelog-entry.py` on each promotion. Each release job and
  each review job also runs the script before it builds, submits or publishes.
  The nightly channel is not gated.

You cannot recall a store submission the way you can revert a commit. Thus a
live promotion is the last step, and a person must start it.

## What holds this together, rather than a person remembering it

- **The environments.** `release` and `store` need dg's approval, so no
  promotion, production deploy or store step runs without him.
- **The runner rule.** A job that signs runs only on the self-hosted
  `whelk-release` Macs, and only from `release.yml`. `xtask lint-workflows`
  refuses a self-hosted runner in a workflow that a pull request starts.
- **The `deploy-staging` job** refuses to deploy unless every staging route is
  on the staging domain (`scripts/check-staging-routes.py`).
- **The `monitor` job** checks if the deployed service answers. No other check
  in this repository does this.

## What this does not cover

- **The staging site does not test the links of the site.** `xtask
  lint-colophon` keeps every absolute link at `getwhelk.com`. Thus the staging
  domain serves the production site at an unlisted hostname. Staging rehearses
  the four services. It does not rehearse a URL.
- **The Cloudflare token is one token, and that decision is final.**
  `deploy-staging` has the same `CLOUDFLARE_API_TOKEN` as the production jobs,
  so the token can write production Workers. The job protects itself: it
  refuses a tree whose `[env.staging]` `routes` are not on the staging domain.
  **Duncan decided: it stays as it is.** Do not file a row for a staging-scoped
  token. Know the limits of the route check. It reads the `routes` array in the
  four `wrangler.jsonc` files. It does not read the singular `route` key. It
  does not check `[env.staging].name`, so a tree that names a production Worker
  passes the check.
- **Nothing here deploys the app.** The client talks to endpoints that a person
  configures. A staging environment covers the services, never the app on the
  phone.
