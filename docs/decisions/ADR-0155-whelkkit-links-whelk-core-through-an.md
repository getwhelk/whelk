---
id: ADR-0155
title: "WhelkKit links whelk-core through an xcframework, and each Apple adapter calls the core directly"
date: 2026-10-11
status: accepted
supersedes: null
---

# ADR-0155: WhelkKit links whelk-core through an xcframework, and each Apple adapter calls the core directly

## Context

A multi-part migration moves each request builder and answer decoder of the clients into whelk-core. Before this decision, WhelkKit did not link the core, so that `swift test` could run without the compiled core. Parts 1 to 3 crossed that line with protocols that the app target filled at launch: `OpenAIChatWire`, `AnthropicChatWire` and an adapter failure table. Parts 4 to 6 cover about 40 hub, seat, sync, OpenCode and Pi endpoints and their answer types. A protocol for each one would have doubled the answer types.

The maintainer decided on 2026-10-11 between three options: move the clients into the app target, let WhelkKit link the core, or inject a table for each client. The maintainer chose to let WhelkKit link the core.

## Decision

- `scripts/build-whelk-core-xcframework.sh [debug|release]` builds whelk-core for macOS, iOS and the iOS simulator into `WhelkKit/CoreFFI/whelk_coreFFI.xcframework`, which git ignores. It skips the build when the core did not change.
- `WhelkKit/Package.swift` has a binary target for that xcframework and a `WhelkCore` target for the committed bindings. WhelkKit depends on it and re-exports it.
- The app gets the core through WhelkKit. It does not compile the bindings and does not run a core build phase.
- Each Apple adapter calls the core directly. Swift keeps URLSession and the retry and stream loops as the transport.
- The transport protocols stay only as seams for the transport tests. They are not a way to reach the core.

## Consequences

- `swift test` in WhelkKit and WhelkSSH, and each Xcode build, needs the xcframework first. precheck and the CI jobs that test WhelkKit, WhelkSSH, the Apple app, the Apple UI and the release archive run the script. The archive job builds `release`.
- The WhelkKit host tests run against the real core. The classification tests that lived in `WhelkTests` only because of the old rule moved back.
- AGENTS.md and ARCHITECTURE.md say that WhelkKit uses Foundation, Security, GRDB and whelk-core.
