# Releasing Whelk

This file is the release policy. ADR-0175 (2026-10-30) decides it, and ADR-0193
moves the mechanism to GitHub Actions. The channels are `nightly`, `beta`, `rc`
and `live`. The version is the build number. The nightly is automatic. A weekly
schedule promotes the newest green nightly to beta and sends it to store
review. Live is a manual promotion that dg starts. No person types a version
number. `scripts/train.py` computes every number from the build.

`docs/ci.md` lists the workflows, the secrets and the environments.

## Every channel comes from main

Each channel publishes a commit on `main`. There are no release branches. A
promotion writes a tag and runs `.github/workflows/release.yml` at the tag.

| Channel | The ref of the run | Who starts it                          | Reaches                                                                                    |
| ------- | ------------------ | -------------------------------------- | ------------------------------------------------------------------------------------------ |
| Nightly | `main`             | The 12:00 UTC schedule of `release.yml` | TestFlight, Play internal, the `nightly` R2 pointers                                       |
| Beta    | `beta-<build>`     | The Monday schedule, or dg             | External TestFlight, the Play beta track, the `beta` R2 pointers                           |
| Rc      | `rc-<build>`       | dg                                     | App Store review, Play production review                                                   |
| Live    | `v<build>`         | dg                                     | App Store (after review), Play production, Homebrew, the `live` R2 pointers, getwhelk.com |

The version is `<build>.0.0`, for example `2713.0.0`. A tag names the build, so
`beta-2713`, `rc-2713` and `v2713` all build `2713.0.0`. The three tags sit on
one commit.

### How dg promotes

Run the `promote.yml` workflow. It writes the tag and starts `release.yml` at
it. The `approve` job of that run waits in the `release` environment until dg
approves it.

```bash
gh workflow run promote.yml -f stage=beta
gh workflow run promote.yml -f stage=rc -f build=2713
gh workflow run promote.yml -f stage=live -f build=2713
```

- **Beta.** The workflow takes the newest nightly run on `main` that passed. It
  writes `beta-<build>` at that commit. Beta reaches external testers only:
  external TestFlight and the Play beta track. Beta does not go to App Store or
  Play production review.
- **Rc.** The workflow writes `rc-<build>` on the commit of `beta-<build>`. The
  run sends the build to review. `review-apple` submits it to App Review, and
  `review-android` sends it to Play production review. The rc stage is the
  release candidate. dg starts live only after rc.
- **Live.** The workflow writes `v<build>` on the same commit. The store jobs
  release the build after each store approves it. A fix is a higher build
  number, not a new cut of the same build.

An empty `build` takes the newest beta tag. dg can also push a tag by hand. A
tag push of `beta-*`, `rc-*` or `v*` starts `release.yml` too.

### The weekly schedule

`promote.yml` holds the cadence. The times are UTC. They match 07:00 and 09:00
Pacific in winter.

1. **Beta, Monday 15:00 UTC.** The workflow promotes the newest green nightly
   to beta. The run waits for dg in the `release` environment.
2. **Review, Tuesday 17:00 UTC.** The workflow starts the review stage at the
   newest beta tag. The review stage writes no `rc-` tag, so the review jobs
   accept a beta tag and an rc tag. The jobs wait for dg in the `store`
   environment.
3. **Live.** dg promotes the reviewed build to live. Live has no schedule.

The changelog entry for the build must be on `main` before the Monday beta. A
person writes it. No job drafts it.

### The site moves with live

getwhelk.com changes in the same act as the apps (WHK-1480). A live promotion
calls `deploy.yml`, and `deploy-site` deploys the site of the tag:

- On live, it deploys the tag's `site/` and then fails unless getwhelk.com
  serves that tree byte for byte.
- On beta, it exits as skipped. A beta does not change the public site.
- Staging follows `main`. `deploy-staging` runs on each push to `main` that
  touches `site/**`.
- The daily `nightly-gate` job of `monitor.yml` checks only that the edge
  injects no script into a page.
- For an urgent site fix, dg dispatches `deploy.yml` with `lane: site` at a
  commit on `main`.

The libwhelk jobs run on the nightly, beta and live channels. A beta or live
run waits for the release approval. The nightly publishes the library and the
header only. Beta and live also publish the wheel and the npm packages. An rc
run skips the libwhelk jobs.

## The channel comes from the ref

The `plan` job of `release.yml` runs `scripts/release-plan.py`. The script runs
`train.py channel --ref "$GITHUB_REF"`, and each job gets the answer as
`WHELK_CI_CHANNEL`.

- `refs/heads/main` is `nightly`.
- `refs/tags/beta-<build>` is `beta`.
- `refs/tags/rc-<build>` is `rc`.
- `refs/tags/v<build>` is `live`.
- Every other ref has no channel. The `plan` job fails and nothing runs.

`release-plan.py` also fails when a tag names a build that is not the build of
the commit under the tag.

### A promotion publishes the nightly's build

A promotion builds nothing when the nightly already built its commit (WHK-1478).

- Each release job writes the files that its publish step reads to
  `$ARTIFACTS_DIR/out/`, with a `SHA256SUMS` list. `scripts/staged-artifacts.sh
  keep` writes them. The nightly uploads them as the artifact `staged-<job>`,
  which GitHub keeps for 90 days.
- A promotion finds the newest completed nightly run at the same commit. Each
  job downloads its artifact from that run into `$ARTIFACTS_DIR/in/<job>/`, and
  `WHELK_CI_INPUTS_FROM` names the run.
- `scripts/staged-artifacts.sh staged` checks each staged file against
  `SHA256SUMS`. A file that does not match fails the job. The job never builds
  again to replace a bad file.
- When the files match, the job publishes them for the channel of the tag, and
  builds nothing. App Store Connect and Play get no second upload.
- When no files are staged, the job builds the commit, as the nightly does.

What each job does on each channel:

- **Apple.** `release-apple-archive` archives and signs the iOS, macOS and
  Developer ID builds next to `apple-ui`, and passes them on as artifacts.
  `release-apple` waits for both, then uploads and publishes (WHK-1465). Nightly
  uploads the iOS and the macOS builds to App Store Connect. A promotion
  uploads nothing, because the nightly already put that build number there.
  `store-apple` and `review-apple` do the App Store Connect steps. The Developer
  ID disk image publishes on every channel, from the staged copy on a
  promotion. The Homebrew cask moves only on live.
- **Android.** Nightly goes to the Play internal track. A refusal from Play
  fails `release-android`. Only a run with no Play credential skips the upload,
  and it logs a warning. A beta assigns the nightly's `versionCode` to the Play
  beta track with `play-upload.sh --assign`. The FOSS APK publishes to R2 from
  the staged copy.
- **Whelk Server.** A promotion publishes the staged Linux binaries and
  `llama-server` archives, or the staged signed macOS binary and archive, under
  its channel with that channel's `latest.json`. The nightly pushed the image
  `downloads.getwhelk.com/whelk-server:<version>`, so a promotion pushes no
  image.
- **Linux and the terminal client.** A promotion publishes the staged AppImage
  or binary under its channel, with that channel's `latest.json` pointer.

## The store steps

The jobs do every App Store Connect step and every Play step. No person adds a
build to a TestFlight group, submits a build for review, or moves a Play track.

| When | The ref        | Job               | Step                                                                                                                                                                         |
| ---- | -------------- | ----------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Beta | `beta-<build>` | `store-apple`     | Sets What to Test of build N on iOS and macOS to the changelog entry, and adds the build to the external TestFlight groups `Alpha` and `Beta`. A second run changes nothing. |
| Beta | `beta-<build>` | `release-android` | Assigns `versionCode` N to the Play beta track, with the notes of the changelog entry.                                                                                       |
| Rc   | `rc-<build>`   | `review-apple`    | Makes or updates the App Store version on iOS and macOS. Attaches build N, sets What's New, sets the release type to manual, and submits the version for App Review.         |
| Rc   | `rc-<build>`   | `review-android`  | Puts `versionCode` N on the production track as a staged rollout at 10%. Managed publishing holds the release after Google reviews it.                                       |
| Live | `v<build>`     | `store-apple`     | Releases the iOS and the macOS version that Apple approved.                                                                                                                  |
| Live | `v<build>`     | `store-android`   | Gives the step that publishes the held production release.                                                                                                                  |

The store and review jobs use the `store` environment, so each one waits for
dg. Each job runs `scripts/train.py stamp --ref` first, so it reads the version
that the tag names.

- **`scripts/app-store.py`** does the App Store Connect steps. It uses
  `ASC_KEY_ID`, `ASC_ISSUER_ID` and the `.p8` key on the release Mac. It finds
  the app, the builds and the TestFlight groups by name at run time.
- **What's New** is the lede of the newest changelog entry and as many items as
  fit in 4,000 characters.
- **A missing group stops the job.** It names the group that is missing and the
  groups that exist.
- **A version that Apple has not approved stops the live release.** The job
  releases no platform until Apple approves both. Run `store-apple` again after
  approval: re-run the job in the live run.
- **A version already in review with another build stops `review-apple`.**
  Remove that version from review in App Store Connect, and run the job again.
- **`scripts/play-production.py`** does the Play production steps. Whelk does
  not have production access on Google Play yet. Until Play grants it,
  `review-android` and `store-android` exit 78 and say so.
- **The Play Developer API has no call that publishes a change that managed
  publishing holds.** So at live, `store-android` tells the person to press
  Publish changes on Publishing overview in Play Console.

## The version

Every shipping artifact carries `<build>.0.0` (ADR-0175). No date is in the
version. A later build is a higher number.

`train.py version --ref <ref> [--build <n>]` gives the version of a run:

- At `main`, it is `<build>.0.0`, from the build number of the run.
- At a beta, rc or live tag, it is the version that the tag's build names.

**The build number.** `train.py build-number` prints the build of `HEAD`. It is
the commit count. In the public history it is the commit count plus the offset
in `whelk-release.toml`, so it stays above the last build that shipped.
`train.py build` uses `WHELK_CI_BUILD` in place of it when it is set.
`docs/ci.md` gives the full scheme.

`train.py --self-test` holds the version, the channel of each ref, the build
that each tag names, the offset scheme and the refusal of a ref that names no
channel. `xtask lint-versions` holds every shipping version to three numeric
components.

**No commit moves the version.** Each release job stamps the real number before
it builds. `train.py stamp --ref "$WHELK_CI_REF"` writes `<build>.0.0` into
every manifest of the job's tree in one pass, and commits nothing. The
manifests are `project.yml`, `android/app/build.gradle.kts`, the Rust
manifests, the workspace `Cargo.lock`, the libwhelk packages, the AppStream
listing and `whelk-release.toml`.

`project.yml` sets `CURRENT_PROJECT_VERSION` from the build number, and
`android/app/build.gradle.kts` sets `versionCode` from it. The marketing
version is `<build>.0.0`. Internal libraries that never ship alone
(`whelk-core`, `WhelkKit`) keep their own versions.

## Whelk Server binaries

- `release-server` runs on GitHub-hosted Ubuntu in a privileged
  `rust:1-bookworm` container. It builds the amd64 image with `buildah`. It
  publishes the Linux binaries for x86_64 and aarch64 and a `llama-server`
  archive for each under `server-linux/<channel>/<release>/`, and then
  `server-linux/<channel>/latest.json`.
- `release-server-macos` runs on a release Mac. It builds the universal
  `llama-server`, signs and notarizes it with the universal binary, and
  publishes both under `server-macos/<channel>/`.
- The release is the version on live, and `<version>-<build>` on beta and
  nightly. `scripts/train.py release` writes it from the ref of the run.
- `scripts/publish-server.sh` does the publish for both jobs.
- The nightly then runs `install-test-linux` in a clean Debian container and
  `install-test-macos` on a release Mac (WHK-1967). Each runs
  `scripts/install-upgrade-test.sh nightly`. It installs the nightly in a new
  temporary `HOME`, then installs live and updates it to the nightly. Stub
  service commands keep the test away from the services of the host.

## When a Play track assignment fails

**Run the release again.** Nothing was published, and the `versionCode` is
still available.

A Play publish is one **edit**: open the edit, upload the bundle, assign the
track and commit. A failure at the track step exits before the commit. Play
discards an uncommitted edit and all of its contents. Thus
`uploaded versionCode N` in the log is not proof that Play holds the bundle.

`play-assign-track.yml` is not the repair for this failure. It is for a bundle
that Play really holds. Examples are a bundle on the wrong track and a bundle
that a person uploaded.

## Notifications

A live promotion runs `announce-release` after the deploys. It posts the newest
changelog entry to Discord, so the post links to a page that already holds the
entry. A beta skips it.

## Changelogs and release notes

The changelog entry for a build must be on `main` before dg promotes that build.

- The entry label is a date, `vYYYY.MM.DD`. It carries no build number. Every
  job that needs the entry reads the newest entry at the top of the page.
- `release-lines.py` groups the commit subjects by product line, for a person
  who writes the entry.
- The `changelog-gate` job runs `scripts/require-changelog-entry.py` on each
  beta and live promotion. The review jobs run the same script before they
  submit. At a tag, the script fails when the page has no entry, or when the
  newest entry is the one that the last live release shipped. On nightly, the
  script passes and does nothing.

`release-android` takes the Play release notes from the newest entry with
`scripts/play-release-notes.py`. It writes the lede and as many items as fit in
500 characters.

## Guards

- A promotion tags a commit on `main`. Every artifact of a run comes from that
  commit.
- A job takes its channel from the ref of its run. `live` follows only from a
  `v<build>` tag, and `rc` only from an `rc-<build>` tag.
- The build number only increases, so a live tag never names a build below the
  last live.
- A pull request never runs a release job, and no release job runs on a fork.
