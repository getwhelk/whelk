# Repo layout, gates, and release process

This document is reference. AGENTS.md holds the core rules. `docs/agent-rules/` holds the full rules for each
area. Both point here.

```
whelk/
├── project.yml          # The xcodegen spec. It generates the .xcodeproj.
├── Whelk/               # The app target: SwiftUI for iOS, iPadOS and macOS.
├── WhelkKit/            # The local SPM package: logic, no UI.
├── WhelkSSH/            # The pi SSH transport, kept apart from WhelkKit.
├── WhelkShareExtension/ # The iOS share extension: text or URL to whelk://share.
├── WhelkWidgets/        # The Live Activity for a Work session. It holds no
│                        #   content.
├── WhelkTunnel/         # The private network data plane on Apple: a
│                        #   NetworkExtension packet tunnel over WireGuardKit.
├── WhelkTests/          # App-level unit tests. macOS hosts them. They need
│                        #   the FFI.
├── WhelkUITests/        # End-to-end XCUITests. They need the mock server on
│                        #   :41234.
├── whelk-core/          # The portable Rust core. The UniFFI bindings are
│                        #   committed.
├── android/             # The Android client: `core` (logic) and `app`
│                        #   (Compose). The flavors are `play` (Gemini Nano)
│                        #   and `foss` (no Google code). It loads whelk-core
│                        #   as a .so.
├── linux/               # The Linux client: GTK4 and libadwaita, in Rust. It
│                        #   links whelk-core as a plain crate. It keeps its
│                        #   own encrypted log, keyed from the Secret Service.
├── whelk-cli/           # `whelk`: one-shot commands and the Whelk Server
│                        #   operator surface. It calls routes that exist.
│                        #   Exceptions: `server install|uninstall|update|logs`,
│                        #   `server net enable|disable|status` and
│                        #   `push enable|disable`. These write local files,
│                        #   fetch a verified release, or run the packaging
│                        #   installer that the binary carries.
├── whelk-tui/           # The terminal client: ratatui and crossterm. It uses
│                        #   the same core and record as every other client.
│                        #   It keeps its own encrypted log. It is not a server
│                        #   view. The Developer ID Mac app carries it at
│                        #   Contents/Helpers/whelk. The Linux AppImage carries
│                        #   it at usr/bin/whelk-tui. The store build cannot.
├── whelk-record/        # The encrypted event log and the keyring. Every Rust
│                        #   client links it, so one schema serves all.
├── whelk-sync-fold/     # The cross-device sync fold for the Linux and
│                        #   terminal clients. It links whelk-record and the
│                        #   sync transport, so both clients fold one way.
├── whelk-speech/        # On-device speech to text for the Linux and terminal
│                        #   clients. The user supplies the Whisper model.
├── whelk-server-client/ # The Whelk Server streaming client: sessions, turns,
│                        #   the SSE subscription, permissions, loops,
│                        #   connectors, and the session driver over the
│                        #   whelk-core tail. Every client that talks to a
│                        #   server links it.
├── libwhelk/            # The stable C ABI over whelk-core, for callers that
│                        #   are not Swift or Kotlin. It ships as a signed
│                        #   library and the committed header. Its source is
│                        #   Apache-2.0 (Tenet 8, open-core).
│   ├── python/          #   The `whelk` package: ctypes over the ABI. It has
│                        #   no dependency, because ctypes is stdlib.
│   ├── js/              #   The same over bun:ffi, with no dependency. See
│                        #   docs/dependency-policy.md.
│   └── node/            #   The same over koffi, because Node has no stable
│                        #   FFI. It is the one binding with a dependency. See
│                        #   docs/dependency-policy.md.
├── whelk-acp/           # The ACP client: every ACP agent as a Work backend.
│                        #   whelk-server links it to drive the dsh harness
│                        #.
├── whelk-server/        # Whelk Server: the first-party agent backend. See
│                        #   docs/server-api.md.
│   └── packaging/       # The LaunchAgent, configuration template, installer.
├── whelk-connectors/    # The connector framework and MCP host. See
│                        #   docs/connectors.md.
├── whelk-egress/        # The egress boundary (host guard and CONNECT proxy),
│                        #   std-only, and the whelk-egress-proxy sidecar binary.
├── whelk-tools/         # The Whelk Server tool implementations.
├── whelk-sandbox/       # Seatbelt on macOS. Landlock and seccomp on Linux.
├── docs/                # One document for each question an outsider asks.
│   ├── agent-rules/     # The full agent rules for each area. AGENTS.md names them.
│   ├── decisions/       # The architecture decision records (ADRs).
│   └── public/          # record.md, streaming.md, parity.md, connectors.md.
├── eval-harness/        # The per-capability local-model eval harness (Rust):
│                        #   the coding run, the replay grader, the tracker, the
│                        #   real-work corpus and the replacement table. It reads
│                        #   eval/bar.json and writes eval/reports.
├── eval/                # bar.json, the corpus test fixtures and latency.ts, the
│                        #   one Bun tool the harness keeps.
├── relay/               # The wake relay (Cloudflare Worker, Rust). It holds
│                        #   the APNs key, forwards a content-free push, and
│                        #   stores nothing.
├── mock-server/         # whelk-mock: the Rust mock inference server and mock
│                        #   Whelk Server. See its README.md.
├── mock-server-api/     # The tests of the mock Whelk Server. See its README.md.
├── site/                # getwhelk.com: static marketing pages and docs.
├── account/             # account.getwhelk.com: license issue and renewal.
│                        #   A Rust Worker (workers-rs).
├── demo/                # The demo endpoint. It streams from a fixture and
│                        #   runs no model. Two Rust Workers (workers-rs).
├── release-notes/       # changelog.html is hand-written. A script builds the
│                        #   JSON and RSS from it.
├── store/               # The App Store and Google Play listing text, as each
│                        #   console holds it. The copy and fact gates read it.
├── legal/               # The license texts that NOTICES.md points to.
├── brand/               # Assets that an operator uploads to an external
│                        #   console.
├── scripts/             # Build, release, gates and committed generators.
├── .github/             # The GitHub Actions workflows, the issue forms, the
│                        #   pull request template and CODEOWNERS.
│                        #   docs/ci.md describes the workflows.
├── Cargo.toml           # The Rust workspace: every crate, one Cargo.lock.
├── whelk-release.toml   # The next live version and each artifact's version.
├── wrangler.jsonc       # The site deploy config.
├── README.md
└── ARCHITECTURE.md      # The event model design and the decision log.
```

## Rules for this layout

- **Do not list the gates here.** `xtask list` names every gate. A partial
  list looks like a complete list.
- **The gates are one Rust binary, `xtask`**:
  - Each gate and each generator is a module in `xtask/src/gates/` and a row
    in `ALL`. `xtask gates` runs every gate at one time, in parallel.
  - `scripts/xtask.sh <gate> [args]` builds the binary and runs one gate. A
    generator writes its files, and `--check` compares them.
  - The cases of each gate are cargo tests:
    `cargo test --manifest-path xtask/Cargo.toml`.
  - `scripts/gates.sh` runs the tests, `xtask gates`, and the self-tests of
    the release tools that stay in `scripts/`. CI and `scripts/precheck.sh`
    both run it.
  - `xtask/` is its own Cargo workspace with its own `Cargo.lock`. A product
    dependency bump then does not rebuild the gates, and a new gate does not
    start every CI job that watches the root `Cargo.lock`.
- **GitHub Actions runs CI.** `.github/workflows/` holds the workflows, and
  `docs/ci.md` describes them.
- Two gates run outside the main lint job:
  - `lint-swift-format.py` runs in the Apple job. That job runs on macOS, and
    swift-format cannot run on Ubuntu.
  - `xtask lint-no-google` reads the real classpath of the Android build. It
    also reads the shipped dex of the Android release build.
- `xtask test-doc-attachment` is a gate that runs its case table on every tree.
- **A new gate is a module in `xtask/src/gates/` and a row in `ALL`.** Then
  `xtask gates` runs it.
- Each web service has a `ci.sh` that is its test: `relay/`, `account/`,
  `demo/` and `mock-server-api/`. CI and `precheck.sh` run it, so a change to
  how a service tests never edits a workflow.
- `scripts/mock-server.sh start` and `stop` run the mock server for the iOS
  UI suite, in CI and in `precheck.sh`.
- These generators write committed, gated output: `xtask build-docs-site`,
  `xtask build-docs-tech`, `xtask build-changelog-feed`, `xtask build-tokens`,
  `xtask build-account-tokens`, `xtask build-tuck`, `xtask build-tuck-icon`,
  `build-shipped-crates.py`.
- **The Rust crates are one Cargo workspace**:
  - The root `Cargo.toml` lists every crate. They share one `Cargo.lock` and one
    `target/`.
  - CI runs `scripts/test-rust-workspace.sh`. It runs fmt once,
    then clippy and test for each crate with `-p`.
  - A workspace-wide build unifies features. It would test a crate with
    features that the crate never ships.
  - The Linux client is its own CI job, for GTK and WebKit. macOS jobs test the
    Keychain and Seatbelt paths.
  - `legal/shipped-crates.json` records what each listed crate ships, from
    `cargo tree -e normal`. `xtask lint-notices` reads it. A lockfile cannot say
    what one crate ships.
- **Server release paths:**
  - The server release publishes the amd64 GHCR image and the signed Linux
    binaries (x86_64 and aarch64). They go under
    `downloads.getwhelk.com/server-linux/<channel>/<release>/`.
  - The macOS server release publishes the signed, notarized universal macOS
    binary under `server-macos/<channel>/<release>/`.
  - The release is the version on live. It is `<version>-<build>` on beta and
    nightly. Thus no file changes under a path after publication.
  - Each binary has a `whelk-llama-<platform>.tar.gz` next to it. This archive
    holds the `llama-server` that the binary carries (ADR-0144).
  - The archive unpacks to a `whelk-llama` directory next to the binary. The
    image holds the same directory at `/usr/local/bin`.
  - Each file has its SHA-256 and a minisign signature. Each kind has its
    `<channel>/latest.json`.
  - `whelk server install` and `whelk server update` read those three files.
    They are the install paths.
  - Each run also copies the binaries and engines under their old names to
    `hub-linux/` and `hub-macos/`. Each copy is signed for its path, so an older `whelk hub update` still finds a release.
  - A nightly also writes each server kind under the old name of the nightly
    channel, signed for that path. The old-name copies go there too.
  - Each release has a provenance attestation as a release asset.
- The Apple app, the Android app and Whelk Server have separate releases and
  installs. They carry one version number. Beta and live are tags on `main`.
- `monitor` sends unauthenticated requests to the public Whelk endpoints and
  reads the status code. It detects a sustained outage. It does not measure
  uptime.

## Versioning

Every shipping artifact carries `<build>.0.0`, the build number. An
example is `2113.0.0`. The build number is the commit count on `main`. Each
platform calculates it. No date is in the version.

`<build>.0.0` is three-part semver for the tooling. Thus `xtask lint-versions`,
Cargo and both stores accept it unchanged. `xtask lint-versions` holds every
shipping version to a valid semantic version. Internal libraries that never ship
alone (`whelk-core`, `WhelkKit`) keep their own numbers.

**Every channel comes from `main`.** There are no release branches. The
channels are nightly, beta and live. A maintainer or a schedule starts each
release. `docs/agent-rules/releases.md` holds the release rules, and
`docs/ci.md` describes the release workflows.

`scripts/train.py` calculates each version number, so a person types no version
number. Each release job stamps the build-number version over the manifests
before it builds. `xtask lint-versions` holds each shipping version to a valid
semantic version.
