# Architecture, code and dependencies

This file holds the full rules for one area. `AGENTS.md` holds the core rules
and names this file. A rule here binds as much as a rule in `AGENTS.md`.

## Architecture

Read `ARCHITECTURE.md` before you change WhelkKit. The unified `SessionEvent`
model is the base for each surface.

- A conversation is an event log that only appends (SQLCipher through
  `whelk-record`).
- View state is a fold over the events.
- Never change history. Append.
- `ErrorReason` and each wire value only get new cases.
  - Never rename or remove a case.
  - Decode an unknown case to `unknown`. Do not fail.
- A reader still shows `message` for a log from before `message_key` existed.
  That is the format, not an old path.
- On the first open, `whelk-record` adopts the record of an older build in
  place. It refuses a record that a newer build wrote.

### Decide for the long term

Make each architecture decision for the long term.

- Never accept a temporary fix that somebody must replace later.
- A temporary design becomes the permanent design. The person who replaces it
  knows less than you know now.
- This rule controls the shape of a design, not its size. It permits no extra
  work.
- If the long-term design needs a decision from the maintainer, ask one
  specific question on the issue or the pull request that waits for it.
- Do not file a separate "Decide whether…" issue.
- Do not write the temporary fix while you wait.

### Code principles

These principles control code. The tenets control the product.

- Choose the simplest implementation that fully meets the current requirement.
  Add no abstraction, configuration or indirection for the future.
- Grow the system in layers.
  - Start with the smallest version that works from end to end.
  - Add each capability on top of a part that already works.
  - Never give up a product that works for a complex part that is not complete.
- Keep each component modular. Keep each concern separate.
  - `WhelkSSH` exists so that SwiftNIO-SSH never gets into WhelkKit.
  - `whelk-sandbox` exists so that the kernel primitives never get into the
    client.
- Use an established library that people maintain where it makes the code
  simpler or more reliable.
- Use the dependencies that are already here before you add one. Read the docs
  and the types of a library before you decide that it cannot do a task.
- Remove an old path. Do not put a compatibility layer around it. A fallback that
  you keep "just in case" is a second path that nobody tests.
- The last rule applies to code, never to the record.
  - If this repository owns the thing, remove it.
  - If a device already holds the thing, you cannot remove it. The
    compatibility is the feature.

### Components

- `WhelkKit/`: the local SPM package. It holds all logic and no UI: the event
  model, the SSE parser, `OpenAICompatAdapter`, `ServerStore`, `ModelCatalog`
  and the event log store.
- `Whelk/`: the SwiftUI app target for iOS, iPadOS and macOS. The UI gets all
  view state from the event log.
- `whelk-core/`: the portable Rust core.
  - One implementation of the event model, the transports and replay serves each
    platform.
  - It connects through UniFFI and a C ABI.
  - Shared golden fixtures keep it compatible with the Swift side on the wire.

`docs/repo-layout.md` shows the full repository tree, with one line for each
path.

## Conventions

### Do not write comments

Code has no comments: no explanation block, no doc comment, no note above a
difficult line and no `MARK`.

- Put the reason for a decision in the commit message and in the pull request
  description. People can search them there.
- Put an explanation for an outsider in `docs/`.
- If code needs a paragraph to explain it, change the code.

A tool reads five kinds of comment, so they stay. If you remove one, the
behavior changes:

1. `// swift-tools-version:` at the top of a `Package.swift`.
2. `// lint-copy: not-user-facing`.
3. `# lane:` in `scripts/precheck.sh`.
4. A `# Safety` doc on an `unsafe fn`. `clippy::missing_safety_doc` requires it.
5. A shebang.

If a linter reads a new kind of comment, add it to this list when you add the
linter.

### Swift and tests

- Use Swift 6 language mode and strict concurrency. Use `@unchecked Sendable`
  only where the type enforces the invariant.
- Use SwiftUI only. Use UIKit only if a capability is impossible without it.
  Then isolate it behind a representable, and write a note in ARCHITECTURE.md.
- Write tests with Swift Testing (`import Testing`). Use fixtures for parse
  tests. Test behavior, not implementation.
- Keep WhelkKit independent of the platform. It uses only Foundation, Security,
  and the Rust record, so `swift test` runs on the host without a simulator.
  - WhelkKit links whelk-record, which holds whelk-core, through the
    `WhelkCore` target and the `whelk_recordFFI.xcframework` binary target.
  - `scripts/build-whelk-core-xcframework.sh` builds the xcframework into
    `WhelkKit/CoreFFI/`, which git ignores. Run it before `swift test` and
    before an Xcode build. Give it `release` for an archive.
  - The app gets the core through WhelkKit. It does not compile the bindings
    itself.
- WhelkKit defines the `PiTransport` protocol. `WhelkSSH` conforms to it.
- An error that a user sees must be clear and tell the user what to do. For
  example: "Can't reach your server. Is your VPN connected?" Never show a raw
  transport error. Put the raw detail in `SessionError.underlying`.
- Commit at each milestone. Use the imperative mood. Keep the subject under 72
  characters. Put the reason in the body.

### A stored error keeps a reason, never a sentence

`SessionError` carries `message_key` (an `ErrorReason`) and `message_args`. The
reader makes the sentence.

- If the device that writes the log makes the sentence, the sentence stays in
  the language of that device forever. The log only appends.
- `SessionError.sentence(for:arguments:)` owns each sentence.
  `AdapterError.userMessage` reads the sentences from it.
- Android makes the same sentences from its own `strings.xml`.
- Show `displayMessage`. Never show `message`. `message` is the fallback for a
  log from before `message_key` existed, and for a reason that a build does not
  know.
- `ErrorReason` is a wire contract in the three languages. Add cases. Never
  rename or remove a case. Decode an unknown value to `unknown`, so one unknown
  reason does not lose a full event.
- Put values in `message_args` as strings. Put a time as seconds since 1970, so
  the reader formats it in its own locale and time zone. Never store a formatted
  number or date.

## Dependency policy

Use as few third-party dependencies as possible.

- Each dependency must have a reason in `docs/dependency-policy.md`.
- Pin a dependency that is sensitive to security to an exact version. Then a
  newer version needs a visible edit to the manifest.
- The global package manager config requires a minimum release age of 7 days. Do
  not make this rule weaker. If no version is old enough, say so in the pull
  request. The maintainer decides.
- `legal/shipped-crates.json` lists what each crate ships. `xtask lint-notices`
  reads it.

The client has no third-party network library. This makes tenet 3 easy to audit.

- Apple uses URLSession and an SSE parser in this repository.
- Android uses `HttpURLConnection`.

Syntax color comes from the `highlight` tokenizer in whelk-core.
`CodeHighlighter` colors its tokens from the design tokens. An unknown language
shows as plain text.
