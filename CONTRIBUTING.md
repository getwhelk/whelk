# Contributing to Whelk

Thank you for your help. This page tells you how to build Whelk, how to test a
change, and how a pull request gets to `main`.

`AGENTS.md` holds the full rules for this repository. The rules apply to people
and to coding agents. `docs/agent-rules/` holds the rules for each area.

## Before you start

- **Read the code of conduct.** [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md)
  applies in each issue, pull request and discussion.
- **Sign the contributor license agreement.** Each contribution needs it. The
  section [Sign the CLA](#sign-the-cla) gives the step.
- **Read the licensing map.** [`LICENSING.md`](LICENSING.md) tells you which
  paths are Apache-2.0 and which are BSL 1.1. Code under Apache-2.0 must never
  depend on code under BSL 1.1. `xtask lint-licensing` refuses a change that
  adds such a dependency.
- **Report a vulnerability in private.** Use [`SECURITY.md`](SECURITY.md). Do
  not open a public issue.
- **Discuss a large change first.** Open an issue that says what you want to
  change and why. Then the maintainer and you can agree on the design before you
  write the code. Read the decisions in [`docs/decisions/`](docs/decisions/)
  that touch the area.
- **Find work.** Issues with the `good first issue` or `help wanted` label are a
  good start. Comment on the issue before you start, so that two people do not
  do the same work.

## What Whelk holds to

These rules decide most reviews. `docs/agent-rules/tenets.md` gives each rule in
full.

- **No telemetry, no analytics, and no account to use Whelk.** Review refuses a
  change that adds a network call that a person did not configure.
- **Each feature ships on each client**: Apple, Android, Linux and the
  Terminal, in the same pull request, unless a platform cannot do it.
- **Shared behavior has one implementation, in `whelk-core`.** A client does not
  carry a second implementation of the event model, the fold or the stream
  mappers.
- **The wire format and the record only grow.** A stored value gets new cases.
  Nobody renames or removes a case.
- **Cryptography and security boundaries come from maintained libraries.**
  Nobody writes them here.
- **Code has no comments.** The reason for a change goes in its commit message
  and its pull request description.
- **Docs use Simplified Technical English.** `AGENTS.md` lists the rules for
  work text.

## Set up

1. Fork `getwhelk/whelk` on GitHub, and clone your fork.
2. Turn on the git hooks:

   ```bash
   git config core.hooksPath .githooks
   ```

3. Install the toolchains for the parts that you change:
   - Rust: `rustup` reads `rust-toolchain.toml`. Install `cargo-nextest` for
     faster tests.
   - Apple: Xcode and `xcodegen` (`brew install xcodegen`).
   - Android: JDK 17, the Android SDK, the NDK and `cargo-ndk`.
     `docs/agent-rules/build-and-test.md` gives the setup commands.
   - Linux client: GTK 4 and libadwaita development packages.

## Build and test each client

`docs/agent-rules/build-and-test.md` lists each command in full. The short form
follows.

The Rust workspace (`whelk-core`, Whelk Server, libwhelk, the Terminal client and
the other crates):

```bash
scripts/test-rust-workspace.sh
cargo run -p whelk-server
cargo run -p whelk-tui
```

The Linux client:

```bash
cd linux && cargo build && cargo test
```

The Apple apps (iOS, iPadOS and macOS):

```bash
scripts/build-whelk-core-xcframework.sh debug
cd WhelkKit && swift test && cd ..
xcodegen generate
xcodebuild -project Whelk.xcodeproj -scheme WhelkTests \
  -destination 'platform=macOS' test
scripts/mock-server.sh start
xcodebuild -project Whelk.xcodeproj -scheme Whelk \
  -destination 'platform=iOS Simulator,name=iPhone 17 Pro' test
```

The Android app:

```bash
./scripts/build-whelk-core-android.sh
cd android
./gradlew :core:testDebugUnitTest :app:testFossDebugUnitTest
./gradlew ktlintCheck --continue
./gradlew :app:assembleFossDebug
```

## Run precheck

Before you push, run the same checks that CI runs on the paths that you changed:

```bash
scripts/precheck.sh
```

The script runs the repository gates, the formatters and the lints for the
parts that the branch touches. `scripts/precheck.sh --lanes` also runs the build
and test lanes. Fix each problem that it reports before you push.
`docs/agent-rules/build-and-test.md` describes each flag.

## Open a pull request

1. Make a branch from `main`. Use `feature/short-description` or
   `fix/short-description`.
2. Commit at each milestone. Write the subject in the imperative mood, under 72
   characters. Write a body that says why.
3. Rebase the branch onto `main`. Do not merge `main` into a branch.
4. Run `scripts/precheck.sh` until it is clean.
5. Push the branch to your fork, and open the pull request:

   ```bash
   git push -u origin feature/short-description
   gh pr create --base main
   ```

6. Fill in each item of the pull request template.
7. Answer each review comment. Fix it, or reply with the reason.

Keep one pull request to one solution. Land the model, the storage, the UI and
the copy together, on each client. Use American spelling. `xtask
lint-spelling` checks it.

The maintainer reviews each pull request. Only a maintainer merges. A pull
request merges with a squash merge when its checks pass, the CLA is signed and a
maintainer approves it. `docs/agent-rules/changes.md` holds the full rules.

## Sign the CLA

[`CLA.md`](CLA.md) is the contributor license agreement with Grazier Ventures
LLC, which owns Whelk. It lets Whelk offer the apps under both the Business
Source License and a commercial license. You keep the copyright in your work.

To sign, write this sentence in the description of your first pull request:

> I agree to the Whelk Contributor License Agreement in CLA.md.

The name and the email address in the commits of that pull request identify
you. You sign one time. The `cla` check on each pull request looks for the
sentence, and it runs again when you edit the description. The maintainer does
not merge a pull request from a person who has not signed. If your employer has rights in your work, get its
permission before you sign.

## Get help

[`SUPPORT.md`](SUPPORT.md) tells you where to ask a question.
[`GOVERNANCE.md`](GOVERNANCE.md) tells you how the project makes decisions.
