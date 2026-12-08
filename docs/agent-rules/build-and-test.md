# Build, test and push

This file holds the full rules for one area. `AGENTS.md` holds the core rules
and names this file. A rule here binds as much as a rule in `AGENTS.md`.

## Build and test

```bash
# WhelkKit unit tests (fast, host macOS, no simulator needed). WhelkKit links
# whelk-core, so build the core xcframework first. The script skips the build
# when the core did not change.
scripts/build-whelk-core-xcframework.sh debug
cd WhelkKit && swift test

# The whole Rust workspace, as the rust job runs it: fmt once, then one clippy
# pass and one nextest run over the workspace. Install cargo-nextest for the
# fast path (cargo install cargo-nextest); the script falls back to cargo test
# without it. The Linux client needs GTK, so it runs on its own (cd linux)
scripts/test-rust-workspace.sh

# App-level unit tests: logic that needs the whelk-core FFI, which WhelkKit's
# host tests cannot link. macOS, hosted in the app, no simulator.
xcodebuild -project Whelk.xcodeproj -scheme WhelkTests \
  -destination 'platform=macOS' test

# Android. Its own Gradle build root; build the .so files first
./scripts/build-whelk-core-android.sh          # arm64-v8a, armeabi-v7a, x86_64
cd android
./gradlew :core:testDebugUnitTest              # incl. the wire-parity suite
./gradlew :app:testFossDebugUnitTest
./gradlew ktlintCheck --continue               # ktlintFormat to fix
./gradlew :app:assembleFossDebug               # no Google code
./gradlew :app:assemblePlayDebug               # Gemini Nano tier

# Generate the Xcode project (after you edit project.yml)
xcodegen generate

# Build and test the app on the iOS simulator. WhelkUITests expect the mock
# server on 127.0.0.1:41234 (NOT 1234: a real LM Studio can own that port).
scripts/mock-server.sh start
xcodebuild -project Whelk.xcodeproj -scheme Whelk \
  -destination 'platform=iOS Simulator,name=iPhone 17 Pro' test
```

Android needs JDK 17, the Android SDK (platform 36, build-tools 36), NDK 28.2.x,
`cargo-ndk` and the Android Rust targets. Do the first setup with these
commands:

```bash
brew install --cask android-commandlinetools
sdkmanager "ndk;28.2.13676358" "platforms;android-36"
cargo install cargo-ndk
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
```

Always give ktlint `--continue`. Gradle stops at the first module that fails, so
a finding in `:core` hides each finding in `:app`.

Run a clean `xcodebuild build test` before you say that a milestone is done.
Check the UI in the simulator. Never assume it.

### Launch arguments

- `-whelk-reset` puts in a new database in memory, so each run starts at the
  first run.
  - It works in a release build.
  - It also clears `UserDefaults`. That half is permanent: the record does not
    change, but the stored settings do not come back.
- `-whelk-setup-preview <n>` opens the setup flow on a given step. It works only
  in DEBUG builds.
- `-whelk-seed-server <url>` and `-whelk-seed-model <id>` write the server row
  that a test needs.
  - They work only in DEBUG builds.
  - The app ignores them unless `-whelk-reset` is also present, so they cannot
    change a real record.
- `-whelk-seed-broken-seal` writes one conversation with a broken seal, for
  `BrokenSealUITests`.
  - It works only in DEBUG builds.
  - The app ignores it unless `-whelk-reset` and `-whelk-seed-server` are also
    present.
- `-whelk-seed-failed-route` writes a failed turn on a server that does not
  answer, for `RouteContinuityUITests`. It has the same limits as the last flag.
- `-whelk-seed-document` writes one reply with two revisions of a document, for
  `DocumentReaderUITests`. It has the same limits as the last flag.
- `-whelk-seed-board` writes a project with three pinned cards, for
  `BoardUITests`. It has the same limits as the last flag.
- `-whelk-seed-seat` writes a Whelk Server row at the seeded server URL and a
  seat lease in the seat store, for `SeatPairedGoldenPathUITests`. It makes the
  device paired by seat only, with no API-key server. It has the same limits as
  the last flag, and it skips the plain `-whelk-seed-server` row so the seat hub
  is the only server.
- `-whelk-reset` has no effect under `open` without `--args`. It also has no
  effect on a second launch of an app that runs, because that launch only makes
  the app active. See `docs/qa.md`.

### Tests and the setup flow

The first run is the setup flow, which has three steps.

- `XCUIApplication.launchedPastSetupFlow()` goes through the flow and checks the
  title of each step.
- No launch argument skips the flow. This is intentional: such an argument would
  leave six tests on a screen that is no longer the first run.
- `SetupFlowUITests` owns the flow.
- Most other tests skip the first-run screens with the seed arguments, through
  `XCUIApplication.launchedWithMockServer()`.

### Wire format parity

A change to the `SessionEvent` wire encoding, the projection fold or the SSE
frame format must land on each side in one change: Swift, Rust and Kotlin.

- Each side must use the same golden fixtures. If not, stored logs stop the
  round trip.
- The three suites load the same file.
- The three suites also pin its line count. A new event fails three suites at
  one time, and the failures are the list of work.

Android runs the same core. It is not a second implementation.

- `foldEventLog`, `ChatStreamDecoder` and `AnthropicStreamDecoder` run through
  UniFFI.
- Android has no Kotlin fold as a fallback.
- When the Rust fold refuses a log, the client shows a visible decode error. It
  never shows an empty transcript that looks correct.

### The trap

`cd WhelkKit && swift test` does not compile `WhelkTests/`.

- `WhelkTests/` is hosted in the app.
- It holds the conformances and the parity tests.
- A change to a shared type can pass `swift test` and fail in CI.
- `precheck.sh` runs the two suites.

## Before you push: `scripts/precheck.sh`

GitHub Actions runs the full checks on each pull request. `docs/ci.md` lists
the workflows and the jobs.

- The `changes` job of `.github/workflows/ci.yml` selects the check jobs from
  the diff. `ci/paths.toml` holds the path globs of each job.
- The `checks` job is the one required status. It fails when a selected job
  fails.
- A pull request never runs a job on a self-hosted runner.

By default, `precheck.sh` and the pre-push hook do these checks:

- The branch shape.
- The gates.
- actionlint, when the diff changes `.github/`.
- Swift format for an Apple diff.
- `cargo fmt` and `clippy` for the crates that changed.

The default takes about one minute. It runs no test, no simulator and no Android
build. `--lanes` also runs the check jobs of `ci.yml` that the diff selects.
Each lane in `precheck.sh` carries a `# lane: <job>` comment. The lane reads the
same `ci/paths.toml` as `ci.yml`, through `scripts/ci-changes.py --job`.
`scripts/ci-precheck-sync.py` fails the gates when the two lists differ.

```bash
scripts/precheck.sh                   # fast: branch shape, gates, formatting, clippy
scripts/precheck.sh --lanes           # also the check jobs that this diff selects
scripts/precheck.sh --full            # --lanes, plus the whole iOS suite
scripts/precheck.sh --no-simulator    # with --lanes, skip the iOS lane
scripts/precheck.sh --no-hygiene      # skip the branch-shape checks
scripts/precheck.sh --all             # every lane, ignore the diff (implies --full)
```

The pre-push hook runs the fast default. It skips the run when each commit in
the push is already on `origin/main`, because CI on `main` tested those commits.

A job that needs a self-hosted Mac or a store credential has no local lane. The
release jobs run only in `.github/workflows/release.yml`.

### Branch shape

The branch shape runs first. These failures cost the most, and they show last.
Two checks refuse the push:

1. The branch has a merge commit.
2. The branch contains another unmerged branch. `git checkout -b B A` makes this
   shape.

One case gives a report and does not refuse: a branch that only shares unmerged
commits with another branch. The report is only advice, because the share is
symmetric. The bottom branch of a chain shares commits with each branch above
it, and it merges correctly by itself.

The branch-shape refusal gives its own exit:

- `PRECHECK_SKIP_HYGIENE=1 git push`

### iOS lane

With `--lanes`, the iOS lane runs only when the diff selects `apple-ui`.

- It builds each test, so it finds a compile break.
- It runs only the UI test classes that the diff changes.
- The `apple-ui` job of a pull request runs the full suite on a GitHub-hosted
  `xcode-27` runner. The nightly run of `release.yml` runs it on `main` too.
- `--full` runs the full suite on your machine.
- `precheck.sh` starts the mock server on 41234 when it needs it and the port is
  free. It stops the server that it started.

### Hooks

Turn on the hooks:

```bash
git config core.hooksPath .githooks
```

- `.githooks/pre-commit` formats staged Swift with `swift-format` and stages it
  again.
- `git commit --no-verify` skips the hook. The push still refuses.

### First push on a new clone

The hook refuses the first push on a new clone with an SSH remote, one time.

- Git opens the connection before it runs the hook. A long lane can outlast the
  connection.
- The hook sets `core.sshCommand` with a keepalive. It then refuses that push,
  because it cannot fix the connection that it runs in.
- Push again. The second push works.
- The hook skips an HTTPS push URL. It skips a host that already has a
  keepalive. It warns about a `GIT_SSH_COMMAND` that another person set, and it
  does not change it.

To set the keepalive manually:

```bash
git config core.sshCommand 'ssh -o ServerAliveInterval=30 -o ServerAliveCountMax=120'
```
