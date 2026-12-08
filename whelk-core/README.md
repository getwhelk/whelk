# whelk-core

This crate is the portable center of Whelk, in Rust. It gives the Apple,
Android, Linux and Windows clients **one** implementation of the event model,
the transports and replay. No platform must implement them again. Apple and
Android get to it through UniFFI. The Linux client links the crate directly.

The load-bearing design of Whelk is an append-only log of `SessionEvent`s.
Every surface comes from a fold over that log (see the `ARCHITECTURE.md` of the
repo). Today that core is in Swift (`WhelkKit/`). This crate is its staged
extraction.

## Status: phase 1

**In this crate now:**

- The canonical `SessionEvent` model (`src/event.rs`). Its serde encoding is
  proven **wire-compatible** with the Swift `Codable` wire/storage format. Thus
  the two implementations are _mutually decodable_: the same `type` tag, the
  same snake_case key set, and the same values.
  - `tests/wire_format.rs` mirrors the Swift `SessionEventCodingTests`. It uses
    the same samples and the same literal golden JSON (Rust decodes the exact
    bytes that the Swift `goldenDecode` test uses). It has the same
    unknown-type-decodes-to-`unrecognized` behavior.
  - The output is not _byte-identical_. JSON object key **order** is not
    significant for a log format. The default `Value` of `serde_json` sorts
    keys, so Rust puts keys in a different order from Swift. Each side parses
    the output of the other side.
- The projection fold (`src/projection.rs`):
  `[SessionEvent] → TranscriptState`. This is the pure, order-dependent
  reduction that every UI surface comes from. `tests/projection.rs` mirrors the
  Swift `ProjectionTests` / `PermissionProjectionTests` one scenario at a time
  (segment coalescing, tool lifecycle, streaming flags, error attachment,
  supersedes, permission parking).
- The SSE parser (`src/sse.rs`). It is byte-level `text/event-stream` framing,
  ported from `SSEParser.swift`: split chunks, CR/LF/CRLF, split multi-byte
  UTF-8, BOM, and field semantics. `tests/sse.rs` mirrors `SSEParserTests`. It
  includes the chunk-size-invariance property (split points never change the
  result).

`cargo test` validates it. `scripts/build-whelk-core-xcframework.sh` builds
the crate into `WhelkKit/CoreFFI/whelk_coreFFI.xcframework`, and WhelkKit
links it with the committed UniFFI bindings. ARCHITECTURE.md says which logic
runs in the core.

Why the model and the fold come first: every later phase depends on two
assumptions. The persisted log must have mutually-decodable (de)serialization,
and a projection must reduce it identically. Early proof of both against the
real golden scenarios decreases the risk for the rest of the extraction.

## Landed since phase 1

- **`session_tail.rs`: the armed-session tail, sans I/O.** It is the policy of
  the one subscriber:
  - the consecutive-failure budget, and its reset on progress;
  - the flush window, and the settle events that override it;
  - the rule that the cursor advances only on a confirmed write;
  - the asymmetry: a write failure keeps the batch, and a transport failure
    drops it.

  It opens no socket, writes to no database, reads no clock and spawns nothing.
  The client reports what occurred, and the tail returns `Idle`, `Flush`,
  `Reconnect` or `Stop`. Before this, the tail existed twice, in Swift and
  Kotlin. One review found five defects in one copy. See ARCHITECTURE decision 40.

- **`TurnState` on the projection, and the `turn_accepted` event.** This is the
  state that the log could not express: a hub has the turn, and no token of it
  exists yet. See ARCHITECTURE decision 41.

- **UniFFI Swift bindings + build integration.** The crate builds a static lib.
  The generated bindings (`bindings/whelk_core.swift` + C modulemap) are
  committed, and `scripts/gen-bindings.sh` refreshes them. `project.yml`
  compiles them and links them into the app target.

## Not yet (later phases)

- **Cut the app over.** Replace the Swift event model / projection / SSE call
  sites with the linked Rust core, one layer at a time, when each layer is
  trusted.
- **Adapters.** Port the stream mappers that turn SSE frames into
  `SessionEvent`s, with the same golden-fixture parity requirement. (The event
  model, the projection fold and the SSE parser are already here.)

## Build & test

```bash
cd whelk-core
cargo test        # model + wire-format parity
cargo fmt --check
cargo clippy --all-targets
```

The `rust` job in `.github/workflows/ci.yml` runs these checks on every change under
`whelk-core/**`, through `scripts/test-rust-workspace.sh`. The script runs
`cargo fmt` one time, then `cargo clippy -D warnings` and `cargo test` for each
crate. A path filter applies, so an app-only change does not start the lane. Thus CI enforces the Swift-parity proof
of this crate. The proof is not only asserted.

## Dependencies

Only `serde` + `serde_json`: the same JSON contract, and nothing more.
