# CI, release and deploy on GitHub Actions

GitHub Actions runs the checks, the releases and the deploys of Whelk
(ADR-0193). This page lists each workflow, its trigger and its runner. It also
lists each secret and each environment that the repository needs.

## The rules that each workflow obeys

- Each workflow sets `permissions: contents: read` at the top. A job that needs
  more access gets it on the job.
- A workflow uses `pull_request`, never `pull_request_target`.
- A workflow that a pull request starts names no self-hosted runner. Thus code
  from a fork never runs on a Mac of the maintainer.
- Each third-party action is pinned to a full commit SHA, with the version in a
  comment after it.
- `xtask lint-workflows` checks these four rules in the gates.
- `scripts/actionlint.sh` checks each workflow with actionlint 1.7.12. The script
  downloads the binary and checks its SHA-256. The `lint` job and
  `precheck.sh` run it.
- `ci.yml` and `release.yml` each have a `fail-fast` job. It reads the jobs of
  the run every 20 seconds. At the first failed job, it cancels the run, so the
  other jobs stop. `ci.yml` runs it only for a pull request or a push, not when
  `release.yml` calls `ci.yml`. GitHub does not start a called workflow that
  asks for more access than its caller gives. So each `release.yml` job that
  calls `ci.yml` grants `actions: write`, although the `fail-fast` job is then
  skipped. A pull request from a fork gets a read-only token, so its run
  continues to the end.
- Dependabot opens one grouped pull request each week for the pinned actions. It
  waits seven days after a release (`.github/dependabot.yml`).

## The workflows

| File                       | Trigger                                                        | Runner                                                    |
| -------------------------- | -------------------------------------------------------------- | --------------------------------------------------------- |
| `ci.yml`                   | `pull_request`, push to `main`, `workflow_call`                | GitHub-hosted only: Ubuntu, `macos-26`, `xcode-27`        |
| `release.yml`              | schedule 12:00 UTC, push of `beta-*`, `rc-*`, `v*`, dispatch   | Ubuntu for Linux and Android, self-hosted Macs for Apple  |
| `deploy.yml`               | push to `main` on web paths, dispatch, `workflow_call`         | `ubuntu-latest`                                           |
| `promote.yml`              | schedule Monday 15:00 UTC and Tuesday 17:00 UTC, dispatch      | `ubuntu-latest`                                           |
| `monitor.yml`              | schedule 00:00 UTC, dispatch                                   | `ubuntu-latest`                                           |
| `android-instrumented.yml` | dispatch                                                       | `ubuntu-latest` with KVM                                  |
| `play-assign-track.yml`    | dispatch                                                       | `ubuntu-latest`                                           |
| `cla.yml`                  | `pull_request` opened, edited, reopened, synchronized          | `ubuntu-latest`                                           |

The self-hosted Macs carry the labels `self-hosted`, `macOS`, `ARM64` and
`whelk-release`. Only `release.yml` names them. A cron in GitHub Actions is in
UTC. The times above are the Pacific times of the old schedules in winter
(PST), so each run is one hour later in local time in summer.

### `ci.yml`: the checks

The `changes` job reads `ci/paths.toml`. Each table in that file names a check
job and the path globs that select it. `scripts/ci-changes.py` compares the
globs with `git diff` from the merge base. Each check job runs only when the
diff selects it. The `lint` job has no entry, so it always runs.

- A pull request compares its head with its base.
- A push to `main` compares the push with the commit before it.
- A run with no base, such as the first push, runs every job.
- `release.yml` calls `ci.yml` with `select`. Then the named jobs run, and the
  diff is not read.
- The `checks` job fails when a selected job fails. Make `checks` the one
  required status check in the branch rules of `main`.

The `rust` job of a pull request tests only the crates that the diff can break.
It gives the changed paths to `scripts/changed-rust-crates.py` through
`WHELK_CI_CHANGED_PATHS`. A push to `main` tests the full workspace.

| Job                        | Runner          | What it runs                                                 |
| -------------------------- | --------------- | ------------------------------------------------------------ |
| `lint`                     | `ubuntu-latest` | `scripts/gates.sh` and actionlint                            |
| `rust`                     | `ubuntu-latest` | `scripts/test-rust-workspace.sh` and the shipped-crates list |
| `bindings-fresh`           | `ubuntu-latest` | `scripts/gen-bindings.sh`, then a check for a stale file     |
| `rust-record-macos`        | `macos-26`      | `whelk-record` fmt, clippy and tests                         |
| `rust-sandbox-macos`       | `macos-26`      | `whelk-sandbox` fmt, clippy and tests                        |
| `macos-egress-confinement` | `macos-26`      | the egress boundary test, when the host has a macOS image    |
| `libwhelk-bindings`        | `ubuntu-latest` | the Python, JS and Node bindings of libwhelk                 |
| `linux-client`             | `ubuntu-24.04`  | the GTK client, with WebKitGTK                               |
| `swift-kit`                | `xcode-27`      | `swift test` in `WhelkKit`                                   |
| `swift-ssh`                | `xcode-27`      | `swift test` in `WhelkSSH`                                   |
| `apple`                    | `xcode-27`      | Swift format, the core xcframework and the macOS app tests   |
| `apple-ui`                 | `xcode-27`      | the full iOS UI suite on a simulator                         |
| `android`                  | `ubuntu-latest` | ktlint, the unit tests and the debug builds                  |
| `android-lint`             | `ubuntu-latest` | Android Lint on `:core` and `:app`                           |
| `android-promises`         | `ubuntu-latest` | `scripts/android-promises.sh`                                |
| `relay`, `account`, `downloads`, `demo` | `ubuntu-latest` | the `ci.sh` of each Worker                      |
| `eval`                     | `ubuntu-latest` | `bun test` in `eval/`, in the `oven/bun:1.3.12` container    |
| `first-answer`             | `ubuntu-latest` | `scripts/time-first-answer.py`                               |
| `mocks`                    | `ubuntu-latest` | `mock-server-api/ci.sh`                                      |

`xcode-27` is the GitHub-hosted macOS image whose default Xcode is 27.1. The
app uses iOS 27 APIs, so an older Xcode cannot build it.

The composite actions in `.github/actions/` install the toolchains:

- `setup-rust` installs the system packages on Linux, the pinned Rust toolchain,
  the Rust cache and cargo-nextest 0.9.145. It checks the SHA-256 of nextest.
- `setup-workers` installs Node 22.22.2, Bun 1.3.12, the `wasm32` target and
  `worker-build` 0.8.7. It checks the SHA-256 of Bun.
- `setup-android` installs JDK 17, the Android SDK and NDK, the Android Rust
  targets and `cargo-ndk` 4.1.2.

### `release.yml`: nightly, beta, rc and live

The `plan` job runs `scripts/release-plan.py`. The script reads the ref and
gives the channel, the build and the jobs to run.

| The ref           | The channel | What runs                                                         |
| ----------------- | ----------- | ----------------------------------------------------------------- |
| `refs/heads/main` | `nightly`   | the nightly checks, every release job, the install tests, libwhelk |
| `beta-<build>`    | `beta`      | the release jobs, libwhelk, `store-apple`, `store-android`, deploys |
| `rc-<build>`      | `rc`        | `review-apple` and `review-android`                                |
| `v<build>`        | `live`      | the release jobs, libwhelk, the store jobs, deploys, announcement  |

Another ref has no channel, and the `plan` job fails. Dispatch with
`stage: review` at a beta or rc tag runs only `review-apple` and
`review-android`.

- **Skip when unchanged.** The 12:00 UTC schedule runs nothing when a nightly
  at the same commit already passed.
- **Nightly order.** `release-apple` waits for `apple-ui` and
  `release-apple-archive`. `release-android` waits for `android`.
  `install-test-linux` waits for `release-server`. `install-test-macos` waits
  for `release-server-macos`.
- **Promotion order.** Each promotion job waits for the `approve` job. The
  `approve` job uses the `release` environment, so dg approves the promotion
  one time. `store-apple` waits for `release-apple`. `store-android` waits for
  `release-android`. The deploys wait for `changelog-gate`, and
  `announce-release` waits for the deploys.
- **The nightly build is the promoted build.** Each nightly job uploads its
  outputs as the artifact `staged-<job>` for 90 days. A promotion finds the
  newest nightly run at the same commit and downloads those artifacts into
  `$ARTIFACTS_DIR/in/<job>`. `scripts/staged-artifacts.sh staged` checks each
  file against `SHA256SUMS`. The job then publishes those files and builds
  nothing.
- **Exit 78 means skipped.** A step that exits 78 ends green with a warning,
  because GitHub has no neutral status for a step. `ci/step.sh` does this
  mapping. `scripts/release-skip.sh` still turns a publish skip red, unless
  `ci/unprovisioned-releases.toml` lists the job.

The self-hosted jobs are `release-apple-archive`, `release-apple`,
`store-apple`, `review-apple`, `release-server-macos`, `release-tui-macos`,
`release-libwhelk-macos` and `install-test-macos`. The other jobs run on
GitHub-hosted Ubuntu. `release-server` and `release-linux` run in a privileged
container, because `buildah` needs it.

### `promote.yml`: the weekly cadence

The workflow tags a commit and then starts `release.yml` at the tag. A tag that
the workflow token pushes starts no workflow, so the workflow starts the run
with `gh workflow run`.

- **Monday 15:00 UTC, beta.** The workflow takes the newest green nightly run
  on `main`. It tags that commit `beta-<build>`.
- **Tuesday 17:00 UTC, review.** The workflow starts the review stage at the
  newest beta tag.
- **Dispatch.** Choose `beta`, `rc`, `live` or `review`. For `rc` and `live`,
  give the build, or leave it empty for the newest beta. The `rc-` and `v` tags
  go on the commit of the beta tag.

The `release` environment still gates each promotion, so the scheduled beta
waits for dg in the `approve` job. A live promotion has no schedule.

### `deploy.yml`: the web surfaces

| Job                | Surface                     | Environment |
| ------------------ | --------------------------- | ----------- |
| `deploy-site`      | getwhelk.com                | `release`   |
| `deploy-account`   | account.getwhelk.com        | `release`   |
| `deploy-relay`     | relay.getwhelk.com          | `release`   |
| `deploy-demo`      | demo.getwhelk.com           | `release`   |
| `deploy-downloads` | downloads.getwhelk.com      | `release`   |
| `deploy-staging`   | each surface on staging     | `staging`   |

- A push to `main` that changes `site/`, `wrangler.jsonc`, `account/`, `relay/`
  or `demo/` runs `deploy-staging`.
- A beta or live promotion calls `deploy.yml` with each production surface. A
  beta skips them all, so only live changes production.
- To deploy one surface or to roll it back, dispatch `deploy.yml` at the commit
  with its `lane`. A rollback is a deploy at the last good commit.

### `monitor.yml`, `android-instrumented.yml` and `play-assign-track.yml`

- `monitor` probes getwhelk.com, `account.getwhelk.com/health` and the relay.
  It fails when a surface does not answer. `nightly-gate` checks that the edge
  injects no script into getwhelk.com.
- `android-instrumented` boots an API 36 emulator and runs the connected tests.
  It tries one more time after a failure.
- `play-assign-track` assigns a `versionCode` that is already in Play to a
  track. It uses the `store` environment.

### `cla.yml`

The `cla` check passes when one of these is true:

- The author is an owner, member or collaborator of the repository, or a bot.
- The pull request description holds the sentence from `CONTRIBUTING.md`.
- A merged pull request by the same author holds the sentence.

Otherwise it fails and tells the author what to add. It runs again when the
author edits the description. It uses only the read-only token and checks out
no code.

## The `WHELK_CI_*` variables

The scripts read these names. The workflows set them.

| Variable                 | Value                                                        |
| ------------------------ | ------------------------------------------------------------ |
| `WHELK_CI_SHA`           | the commit of the run                                        |
| `WHELK_CI_REF`           | the ref of the run, for example `refs/tags/beta-2700`        |
| `WHELK_CI_CHANNEL`       | `nightly`, `beta`, `rc` or `live`                            |
| `WHELK_CI_BUILD`         | the build number                                             |
| `WHELK_CI_BASE`          | the base commit of the diff                                  |
| `WHELK_CI_CHANGED_PATHS` | the changed paths, one on each line                          |
| `WHELK_CI_SOURCE`        | the root of the checkout                                     |
| `WHELK_CI_INPUTS_FROM`   | the nightly run whose artifacts a promotion publishes        |
| `WHELK_CI_KEYCHAIN`      | the signing keychain on a self-hosted Mac, from a variable   |
| `WHELK_CI_KEYCHAIN_PASS_FILE` | the file that holds the keychain password, from a variable |

## The build number

The build number must only increase, because App Store Connect and Play refuse
a lower one. The public repository starts from one fresh commit, so the commit
count starts again at 1. `whelk-release.toml` holds the offset:

```toml
[build]
offset = 2700
legacy_root = "ab073491ec2e9cdb34b4cb1aef5f8b4392a09a47"
```

- When `legacy_root` is a root commit of `HEAD`, the history is the old one.
  The build is the commit count. `train.py` fails when the count reaches the
  offset, and tells you to raise the offset before the public history starts.
- In the fresh history, the build is the offset plus the commit count. The
  first public commit is build 2701.
- `python3 scripts/train.py build-number` prints the build of `HEAD`.
- `train.py build` uses `WHELK_CI_BUILD` in place of the count when it is set.

Before the public history starts, make sure that the offset is higher than the
last build that shipped to a store. Do not lower the offset after the first
public release.

## What dg must create in GitHub

### Environments

| Environment | Protection                         | Used by                                                                         |
| ----------- | ---------------------------------- | ------------------------------------------------------------------------------- |
| `release`   | required reviewer dg, `main` and tags only | `approve` in `release.yml` and every production job in `deploy.yml`      |
| `store`     | required reviewer dg               | `store-apple`, `store-android`, `review-apple`, `review-android`, `play-assign-track` |
| `staging`   | no reviewer, `main` only           | `deploy-staging`                                                                |

### Secrets

Add each secret as a repository secret, or as a secret of the environment that
uses it.

| Secret                      | Used by                                                     |
| --------------------------- | ----------------------------------------------------------- |
| `CLOUDFLARE_API_TOKEN`      | the deploys and each R2 publish                             |
| `CLOUDFLARE_ACCOUNT_ID`     | the deploys and each R2 publish                             |
| `STAGING_DOMAIN`            | the deploys                                                 |
| `SEATS_KV_ID`               | the deploys                                                 |
| `SEATS_KV_ID_STAGING`       | the deploys                                                 |
| `WHELK_R2_BUCKET`           | the release jobs that publish to R2                         |
| `WHELK_MINISIGN_KEY`        | the release jobs that sign a pointer                        |
| `WHELK_MINISIGN_PASSWORD`   | the release jobs that sign a pointer                        |
| `ASC_KEY_ID`                | the Apple jobs                                              |
| `ASC_ISSUER_ID`             | the Apple jobs                                              |
| `WHELK_TAP_TOKEN`           | `release-apple`, for the Homebrew cask on live              |
| `WHELK_LIBWHELK_TOKEN`      | `release-libwhelk-linux`, `release-libwhelk-macos`          |
| `ANDROID_KEYSTORE_BASE64`   | `release-android`                                           |
| `ANDROID_KEYSTORE_PASSWORD` | `release-android`                                           |
| `ANDROID_KEY_ALIAS`         | `release-android`                                           |
| `ANDROID_KEY_PASSWORD`      | `release-android`                                           |
| `PLAY_SERVICE_ACCOUNT_JSON` | `release-android`, `store-android`, `review-android`, `play-assign-track` |
| `DISCORD_WEBHOOK`           | `announce-release`                                          |

The X post of `announce-release` also reads `WHELK_X_API_KEY`,
`WHELK_X_API_SECRET`, `WHELK_X_ACCESS_TOKEN` and `WHELK_X_ACCESS_SECRET`. The
workflow does not pass them yet, so the X post skips.

### Variables

`WHELK_CI_KEYCHAIN` and `WHELK_CI_KEYCHAIN_PASS_FILE` are optional repository
variables. Without them, the jobs use
`~/Library/Keychains/whelk-ci.keychain-db` and `~/.whelk-ci/keychain.pass`.

### The self-hosted Macs

Each release Mac needs these items before a job can sign:

1. A runner with the labels `self-hosted`, `macOS`, `ARM64` and
   `whelk-release`. Limit the runner group to this repository.
2. The signing keychain and its password file, at the default paths or at the
   paths that the two variables name. The keychain holds the Apple
   Distribution, Mac Installer Distribution and Developer ID Application
   identities of team USDFZ2X72H.
3. The App Store Connect key at
   `~/.appstoreconnect/private_keys/AuthKey_<ASC_KEY_ID>.p8`.
4. The provisioning profiles that the export options of `release.yml` name.
5. Xcode 27.1, Homebrew, rustup and Python 3. `ci/step.sh` runs `mise install`
   on a self-hosted runner when `.mise.toml` is present.

`scripts/ci-keychain.sh` unlocks the keychain. When the keychain or the key is
missing, the job stops through `scripts/release-skip.sh`, which names the
missing item.

## The local gate

`scripts/precheck.sh` is the local gate. The pre-push hook runs its fast mode.
`precheck.sh --lanes` runs the check jobs that `ci/paths.toml` selects for the
diff, with the same selection as `ci.yml`. `scripts/ci-precheck-sync.py` fails
the gates when a job of `ci/paths.toml` has no job in `ci.yml` or no lane in
`precheck.sh`.
