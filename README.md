# Whelk

[License: Apache-2.0 (platform)](LICENSES/Apache-2.0.txt) ·
[License: BSL 1.1 (apps)](LICENSES/LicenseRef-Whelk-BSL-1.1.txt) ·
[Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) ·
[Documentation](https://getwhelk.com/docs)

**AI infrastructure you run, and an agent that answers to you.** Private by
Whelk: your hardware, and nothing leaves.

Whelk is the platform for private AI when the model is on your own silicon.
Use it in place of a cloud AI app. Whelk Server runs on a machine you own. It
puts one address in front of the models, agents and connectors you run. The
iOS, iPadOS, macOS, Android, Linux and terminal apps are the best way to get to
it. Point Whelk Server, or one app alone, at LM Studio, Ollama, mlx-lm, vLLM,
or any OpenAI-compatible server on your LAN or VPN. Then chat with the quality
of a first-party app: token streaming, markdown, code highlighting and
reasoning display. Nothing leaves your network.

> Models run on hardware you control. The record stays in your custody.

**Status.** iOS, iPadOS and macOS are on the App Store, and TestFlight carries
the beta. macOS also installs from the notarized disk image or the Homebrew
cask. Android's Google Play build is a closed test for invited testers, and the
`foss` build is a direct APK that anyone can download. The Linux
client installs from an AppImage that needs no root. The terminal client is a
single signed binary, and the desktop apps carry it. Whelk Server is in beta. It
installs from a signed binary or a container image, and it serves people today.
Windows comes later.

People use Chat and Work every day. Work drives coding agents from your phone
on the same event-sourced core. It gives live tool rendering, steer and abort,
a diff viewer and approvals.

Full documentation: [getwhelk.com/docs](https://getwhelk.com/docs).

## Licensing and editions

Whelk is open-core, and the source is public in this repository.
[`LICENSING.md`](LICENSING.md) maps every path, and
[`REUSE.toml`](REUSE.toml) gives the same map in SPDX form.

- **The platform is open source, under Apache-2.0:** Whelk Server, `whelk-core`,
  `libwhelk`, the client core and SDKs, and the services and tooling in this
  repository.
- **The native apps are source-available, under the Business Source License
  1.1:** free for personal use and for internal use that is not commercial
  use. Commercial use of the apps needs a Whelk commercial license. Four years
  after each release, that release becomes Apache-2.0.
- **Enterprise is a separately licensed module** that Whelk Server loads. It
  gives org policy, an audit log with export, admin pages for the seat roster,
  support and the commercial license for the apps. Seats are on sale at
  `https://account.getwhelk.com/`. Its source is not in this repository. Whelk Server builds and runs in full without it.
- **Usage is never metered** on any edition: no message caps, no token caps,
  no model or speed tiers.
- **The name and the mark are trademarks.** No code license grants them. See
  [`TRADEMARK.md`](TRADEMARK.md).

## Contributing

The source is public at
[github.com/getwhelk/whelk](https://github.com/getwhelk/whelk). Issues and pull
requests are open to everyone.

- **Report a bug or ask for a feature:** open an issue at
  [github.com/getwhelk/whelk/issues](https://github.com/getwhelk/whelk/issues).
  Say what you did, what you expected, and what happened. Give the client, its
  version and the server you point it at.
- **Send a change:** read [`CONTRIBUTING.md`](CONTRIBUTING.md) first. It tells
  you how to build, test and send a pull request. Open an issue before a large
  change, so that you and the maintainers agree on the design first.
- **Sign the agreement:** a contribution needs the contributor license
  agreement in [`CLA.md`](CLA.md).
- **Know the license of the path you change:** [`LICENSING.md`](LICENSING.md)
  maps each path. Apache-2.0 code never depends on BSL 1.1 code.
- **Report a vulnerability privately:** follow [`SECURITY.md`](SECURITY.md). Do
  not open a public issue for a vulnerability.

### Build from source

The short path, for the core and the Apple and Android apps:

```bash
git clone https://github.com/getwhelk/whelk.git
cd whelk
cd whelk-core && cargo test && cd ..
cd WhelkKit && swift test && cd ..
cd android && ./gradlew :app:assembleFossDebug && cd ..
```

[Get started](#get-started) below gives the requirements and the Xcode steps.
[`CONTRIBUTING.md`](CONTRIBUTING.md) gives the full test commands and the
checks that each pull request must pass.

## Why

Models lose value with time. The interface keeps its value. Every local-model
release is a free quality upgrade to Whelk, because the app is model-agnostic by
design. Whelk is a platform, never a stack. The apps run no model server and
manage none. Run LM Studio, Ollama or vLLM as you like, and Whelk talks to them.
Whelk Server can also download a model that you select, check its SHA-256, and
serve it with llama.cpp's `llama-server`, which Whelk Server carries. An engine
that you installed wins when you set it.

## Tenets

1. **Zero telemetry.** No analytics, and no account to run Whelk. No
   third-party _services_ on Apple platforms or in the Android build that you
   download directly. For that build, a release fails if a Google service
   library gets into the shipped app. Whelk does link the _code_ of other
   people. The dependency table below lists it, with the reason for each item.
   Except ML Kit in the Play build, none of that code opens a connection. ML
   Kit is the only public route to Gemini Nano. It brings the
   `com.google.android.datatransport` library of Google, and Whelk writes
   nothing to that library. Whelk talks only to endpoints that you configure.
2. **On-device data.** Conversations are in local SQLite, encrypted at rest
   with SQLCipher on every platform. The key comes from the Keychain on Apple
   and from the hardware keystore on Android. No CloudKit, no iCloud. If
   anything crosses devices, it crosses through a server that you run.
3. **No hardcoded hosts in the client.** The networking layer of the client
   contains no external host of its own. Two presets name a host: the badged
   Anthropic and OpenRouter escape hatches, which are rows that you add. You
   type every other address. The client never fetches markdown images, because
   a model could exfiltrate data through a URL. Connectors are the one
   exception, and they are server-side. A connector has a declared host and a badge in the
   transcript. Each call that gets to the host needs permission.
4. **Local-first.** Cloud APIs are an opt-in, visually-badged escape hatch.
   Nothing in the local-first core assumes that they exist.

## Features

- Streaming chat against any OpenAI-compatible endpoint. The app batches
  updates to ~30fps, so there is no re-layout for each token
- Markdown rendering with fenced code blocks, syntax highlighting, and a copy
  control for each block
- Support for reasoning models: `reasoning_content` streams into a
  collapsible disclosure. The app keeps it with the answer and does not
  discard it
- Stop generation, regenerate, edit-and-resend, copy, share as Markdown or JSON
- A system prompt and a model override for each conversation; a default
  prompt for the app
- Multiple servers with quick-add presets (LM Studio `:1234`, Ollama
  `:11434`, mlx-lm `:8081`, llama.cpp `:8080`, vLLM `:8000`, Open WebUI
  `:3000`), connection tests and model discovery. API keys are in the Keychain
- Agent backends are in that same roster. OpenCode, Whelk Server and pi are
  servers with a kind, and you add them in the same way as a chat server.
  Thus more than one of each is a normal case, not a case the app cannot show
- Attachments: photos, images, PDFs and text files. The app extracts document
  text on the device. Drag and drop works on iPad and macOS
- Voice mode: dictate a turn and hear the reply. Recognition and speech occur
  on the device. The app refuses to fall back to server recognition, so your
  voice never goes away from the device
- Meeting recording: both sides of a call on macOS (the microphone and the
  system audio). The app transcribes it on the device, and your own model
  turns it into notes
- Image generation against your own image server (mflux, Draw Things, or
  anything that speaks one of those shapes). Whelk connects to that server.
  Whelk never runs a diffusion model itself
- Artifacts: an HTML block that a model writes renders in a network-isolated
  preview. One gallery holds every artifact that you got. The app folds the
  gallery out of the log and does not store the artifacts twice
- Presets: a named system prompt, model and connector set from which you
  start a conversation. You can share a preset as a file
- Fork a conversation from any turn. A branch is a prefix of the event log of
  the parent, so the original never changes
- Projects: a standing system prompt plus pinned files. Every conversation in
  the project shares them
- Model routing: pin a server and model for each task. Or classify each
  message on the device and route it by your own rules
- On-device answers through Apple Intelligence where it is available, with
  no server at all
- Usage and costs, folded from your own history. This data never leaves the
  device
- Automatic failover: if the app cannot get to your preferred server, the turn
  continues on the next healthy server. The transcript records the change
- Honest failure handling: if the VPN drops in the middle of a stream, the
  app keeps the partial reply. It says what occurred in plain language
- Live Activity for a running Work session: which session, which host, how
  long, and whether it works or waits for you. It holds no content, because
  other people can easily see a Lock Screen
- Optional, and off by default: when a session parks on a question, it shows
  its name and its question, and it offers its real choices. You can answer
  from the Lock Screen and not unlock the device. The device draws the alert
  from the record of the session. The push that wakes the app carries
  nothing. Your device token goes to your own server, not to the relay
  (ARCHITECTURE decision 32)
- Preview the dev server that a Work session builds, over your own network.
  The preview is a web view that can get to that host and nothing else
  (decision 33)
- A morning digest of what every session on your server did while you were
  away. The app asks for it when you open the app. Nothing pushes it
  (decision 34)
- Server vitals: load, memory, uptime and thermal pressure. Thus you can tell
  "it is slow" apart from "it is throttled and becomes slower"
- Seven launch languages (de, es, fr, ja, ko, pt-BR, zh-Hans). Translation
  occurs at build time, never through a runtime service
- When a server refuses because of a usage limit, you keep what you wrote.
  The prompt waits in the transcript with the time that your server opens
  again. Then it sends itself (ARCHITECTURE decision 29)
- Structured tool results: a diff renders as a diff, not as its characters.
  Terminal output keeps its command and its exit code
- Share sheet: send text, a URL, images, PDFs or text files from any iOS app
  directly into a draft
- iPad: `NavigationSplitView`, ⌘N new chat, ⌘↩ send
- Everything is encrypted at rest with SQLCipher, on every platform. The key
  comes from the Keychain on Apple, the hardware keystore on Android and the
  Secret Service on Linux. The encryption does not rely on FileVault or on a
  data-protection class that is inert on macOS (ARCHITECTURE decision 20)
- macOS: a native app that shares the SwiftUI with iOS, a menu-bar
  quick chat, and a Services provider. Thus "New Whelk Chat" works from the
  Services menu of any app
- Android: a native Compose client on the same `whelk-core`, with
  Chat, armed Work sessions, attachments and the share sheet. It ships in two
  flavors: `play` for the Play Store, and `foss` for the direct APK. The
  `foss` flavor contains no Google service library, and CI proves it. Wakes use
  UnifiedPush through the distributor of the user. Thus there is no relay and
  nothing in the middle to trust

## Install on a Mac

Two channels give the same app.

```bash
brew tap getwhelk/whelk
brew install --cask whelk
```

Or get the disk image from
`https://downloads.getwhelk.com/apple/live/<version>/Whelk-<version>.dmg`, and check
it before you run it:

```bash
shasum -a 256 Whelk-<version>.dmg   # matches the .sha256 published beside it
```

The download has a Developer ID signature and is notarized. The notarization
ticket is stapled to the image. Thus a Mac that is offline when it first opens
the app still accepts it. The App Store build comes from the same source, with
the other signature.

## Get started

Requirements: Xcode 26, [xcodegen](https://github.com/yonaskolb/XcodeGen)
(`brew install xcodegen`), a Rust toolchain (rustup) and Go. The build uses
Rust for `whelk-core` and Go for `wireguard-go`. The mock server also needs
[Bun](https://bun.sh).

From a checkout of the repository:

```bash
xcodegen generate          # Whelk.xcodeproj is generated, never committed
open Whelk.xcodeproj       # build & run the Whelk scheme
```

For Android, open `android/` in Android Studio. Or build the flavor that
carries no Google service library:

```bash
cd android && ./gradlew :app:assembleFossDebug
```

If you have no inference server, run the mock:

```bash
scripts/mock-server.sh start
```

Then add `http://127.0.0.1:41234` as a server in the app (the simulator
shares the loopback of your Mac). The mock streams canned
markdown/reasoning/tool-call replies, and it can simulate failures. See
[mock-server/README.md](mock-server/README.md).

## Your hardware

Whelk is the platform. The model runs on _your_ silicon. The surface sets what
that silicon needs:

These figures are a guide, not a measured limit:

- **Chat** works well at **~64GB** unified memory. That is sufficient for a
  good local chat model.
- **Work** (agent driving) works best at **~128GB+** unified memory. Below
  that, agentic quality (long tool loops, context across steps) can decrease.

Whelk needs no discrete GPU box. A single Apple-silicon Mac is sufficient. A
separate Linux + CUDA host is an optional path for heavier inference, not a
requirement.

## Test

```bash
cd WhelkKit && swift test        # unit tests, fast, no simulator

# app-level tests: the logic that needs the whelk-core FFI, which WhelkKit's
# dep-light host tests cannot link. macOS, no simulator.
xcodebuild -project Whelk.xcodeproj -scheme WhelkTests \
  -destination 'platform=macOS' test

# full suite incl. end-to-end UI tests (needs the mock server on :41234)
xcodebuild -project Whelk.xcodeproj -scheme Whelk \
  -destination 'platform=iOS Simulator,name=iPhone 17 Pro' test

# every Rust crate, as the rust job of ci.yml runs it
scripts/test-rust-workspace.sh
```

The unit tests cover these areas:

- the SSE parser (fixture-driven, with split-chunk and malformed input)
- the wire format of the event model (golden tests, because stored logs are
  permanent)
- adapter request construction for each server dialect
- storage round-trips and projection folds
- stream-truncation detection

The UI tests drive the five-step setup flow, then a chat, then a connection
drop in the middle of a stream.

## The site

`site/` is getwhelk.com: static HTML with no framework and no JavaScript,
deployed as Cloudflare Worker assets. Every page shares one stylesheet,
`site/whelk.css`, and the fonts are self-hosted. Thus a page makes zero
third-party requests. This file deliberately gives no page count. A number in
prose is a second source of truth that nothing checks.

**"No build step" means no build step between the repository and the
visitor.** A page can come from a source of truth in this repo, if it is
committed and gated. `xtask build-docs-site` does this for the docs
navigation, the contents lists and the search page. Cloudflare serves committed files, and the `deploy-site` job
needs no toolchain. `docs/agent-rules/site.md` gives the rule, and what it allows and does not allow.

```bash
bunx wrangler dev     # preview on :8787, matching production routing
```

**A merge does not publish the site.** A push to `main` that touches the site runs the `deploy-staging` job in
`.github/workflows/deploy.yml`. A maintainer runs `gh workflow run deploy.yml -f lane=site` to
publish production. Each job deploys one commit, so a
rollback is a deploy of an older commit. `docs/release-process.md` gives the
ladder. A deploy by hand is still `bunx wrangler deploy`. It is a rollback
tool, not the normal path.

Use wrangler, not a plain static server. Wrangler applies the same
`html_handling` as production, so `/docs` resolves. A plain file server serves
`/docs.html` and returns 404 for `/docs`, which is the opposite of the live
site.

## Architecture

The load-bearing design decision: conversations are **append-only event
logs**, not mutable message rows.

```
┌─────────────┐   SSE    ┌──────────────────┐  SessionEvent  ┌───────────────┐
│ your server │ ───────▶ │ OpenAICompat-    │ ─────────────▶ │ SessionRunner │
│ (LM Studio, │          │ Adapter          │                │ (termination  │
│  Ollama, …) │          │ parser + mapper  │                │  guarantee)   │
└─────────────┘          └──────────────────┘                └───────┬───────┘
                                                                     │ append
                                                             ┌───────▼───────┐
                          SwiftUI ◀── projection fold ◀───── │ SQLite event  │
                          (observes)                         │ log (Rust)    │
                                                             └───────────────┘
```

Every adapter maps into one `SessionEvent` vocabulary. The adapters are chat
completions, Whelk Server over HTTP/SSE, OpenCode over HTTP/SSE, the Anthropic
cloud escape hatch and pi over SSH. Everything else (the transcript, streaming
state, token counts) is a fold over the log. Thus sessions can reconnect, and
partial results are durable by design. The Work surface uses the same log
through its own adapters. Full rationale and decision log:
[ARCHITECTURE.md](ARCHITECTURE.md).

Whelk extracts that event model, the SSE parser, and the projection fold into
**`whelk-core`** (Rust), in stages. Thus one implementation backs the Apple,
Android, Linux and terminal clients, in place of a rewrite for each platform.
Shared golden fixtures keep it wire-compatible (mutually decodable) with the
Swift side.

Layout:

```
├── Whelk/               # SwiftUI app target (iOS + iPadOS + macOS)
├── WhelkKit/            # local SPM package: events, SSE, adapters, storage; no UI
├── WhelkSSH/            # the pi SSH transport, kept out of WhelkKit so its
│                        #   swift-nio-ssh dependency stays contained
├── WhelkShareExtension/ # iOS share extension (text/URL into a draft)
├── WhelkWidgets/        # the Live Activity for a running Work session
├── android/             # Compose client (Kotlin) over whelk-core via UniFFI;
│                        #   `play` and `foss` flavors from one source set
├── linux/               # GTK4 + libadwaita client (Rust), linking whelk-core
│                        #   as a plain crate rather than through bindings
├── WhelkTests/          # app-level unit tests (macOS-hosted; needs the FFI)
├── WhelkUITests/        # end-to-end XCUITests against the mock server
├── whelk-core/          # portable Rust core (event model, SSE, projection), a
│                        #   staged, wire-compatible extraction of WhelkKit's logic
├── whelk-server/           # the first-party agent backend (docs/server-api.md)
├── whelk-acp/           # ACP client, so every ACP agent is a Work backend
├── whelk-connectors/    # connector framework + MCP host (docs/connectors.md)
├── whelk-tools/         # Whelk Server's tool implementations
├── whelk-sandbox/       # OS-level sandboxing (Seatbelt; Landlock + seccomp)
├── whelk-server-client/    # Whelk Server's streaming client, shared by the Linux
│                        #   and terminal clients
├── whelk-record/        # the encrypted event log and keyring every Rust
│                        #   client links, so one schema serves them all
├── whelk-cli/           # `whelk`: one-shots and Whelk Server's operator surface
├── whelk-tui/           # the terminal client (ratatui), on the same record
├── libwhelk/            # the stable C ABI over whelk-core, for callers that
│                        #   are not Swift or Kotlin
├── WhelkTunnel/         # the private network's data plane on Apple: a packet
│                        #   tunnel extension over WireGuardKit
├── docs/                # agents.md, server-api.md, connectors.md, release-process.md,
│                        #   and the rest of the engineering references
├── eval/                # per-capability local-model eval harness (Bun)
├── mock-server/         # whelk-mock: the Rust mock inference server and mock Whelk Server (see mock-server/README.md)
├── mock-server-api/     # The tests of the mock Whelk Server (see mock-server-api/README.md)
├── site/                # getwhelk.com static site (Cloudflare Worker assets)
├── account/             # account.getwhelk.com: license issue and renewal
├── demo/                # the demo endpoint: answers from a fixture, runs no model
├── relay/               # the wake relay Worker (holds the APNs key, stores nothing)
├── release-notes/       # the changelog page, plus the JSON and RSS built from it
├── legal/               # the license texts NOTICES.md attributes
├── brand/               # brand assets uploaded to consoles (Google OAuth, Marketplace)
├── scripts/             # build + bindings + icon rendering + release notes,
│                        #   the lint gates, and the page generators
├── project.yml          # xcodegen spec (the .xcodeproj is generated)
├── whelk-release.toml   # the release train and every artifact's version
└── ARCHITECTURE.md      # the event model design; read before touching WhelkKit
```

## Dependencies

The app deliberately has few dependencies. The main ones are the Rust record,
**whelk-record** (SQLCipher and the event log), **swift-markdown** (the CommonMark parser
from Apple; Whelk does the rendering in its own SwiftUI), swift-nio-ssh for pi
and WireGuardKit for the private network. The Rust side carries more. The
dependency table in CLAUDE.md lists every dependency and gives the reason for
each, and NOTICES.md attributes each one. Networking is raw
URLSession with a hand-rolled SSE parser. Syntax highlighting is a small
private tokenizer. Nothing sends data back to a vendor. [CLAUDE.md](CLAUDE.md)
gives the rationale for each choice.

## Design documents

- Agent backends, which include OpenCode and
  [pi](https://github.com/earendil-works/pi) over SSH with no open HTTP port:
  [docs/agents.md](docs/agents.md)
- The Whelk Server API: [docs/server-api.md](docs/server-api.md)
- Connectors and the MCP host: [docs/connectors.md](docs/connectors.md)
- How a build gets to people: [docs/release-process.md](docs/release-process.md)
- The facts that many surfaces state, and the rule that keeps them true:
  [docs/facts.md](docs/facts.md)

A private tracker holds the execution state. This file deliberately carries no
plan. A second list drifts from the tracker, and people trust it when they
must not.
