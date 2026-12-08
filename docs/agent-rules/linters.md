# What each platform's linters actually hold

This file holds the full rules for one area. `AGENTS.md` holds the core rules
and names this file. A rule here binds as much as a rule in `AGENTS.md`.

A false belief about a gate is worse than no gate. A reviewer reports
against a check that does not exist. Then other people dismiss the finding as
"already covered".

|                    | Android                           | Apple                             | Rust clients (`linux/`, `whelk-tui/`)  | Site (`site/`)                                                       |
| ------------------ | --------------------------------- | --------------------------------- | -------------------------------------- | -------------------------------------------------------------------- |
| Formatting         | ktlint, in CI                     | swift-format, in CI and on commit | `cargo fmt --all --check`, `rust` lane | **nothing**                                                          |
| Unused imports     | ktlint `no-unused-imports`, in CI | **nothing**                       | `cargo clippy -D warnings`             | not applicable                                                       |
| Color literals     | `xtask lint-ledger`               | `xtask lint-ledger`               | `xtask lint-ledger`                    | `xtask lint-site-ledger` (hex and functional only, not named colors) |
| Tinted prose       | `xtask lint-ledger`               | `xtask lint-ledger`               | **nothing** (issue)                    | `xtask lint-site-ledger`                                             |
| Accent fill budget | **nothing**                       | **nothing**                       | **nothing**                            | `xtask lint-site-ledger`                                             |
| Work budget        | **nothing**                       | **nothing**                       | **nothing**                            | `xtask lint-site-ledger`                                             |
| Mono prose         | **nothing**                       | **nothing**                       | **nothing**                            | `xtask lint-site-ledger`                                             |
| Gradients, shadows | **nothing**                       | **nothing**                       | **nothing**                            | `xtask lint-site-ledger`                                             |
| Shipped copy       | `xtask lint-copy`                 | `xtask lint-copy`                 | **nothing** (issue)                    | `xtask lint-copy` (and `release-notes/`)                             |
| Spelling           | `xtask lint-spelling`             | `xtask lint-spelling`             | `xtask lint-spelling`                  | `xtask lint-spelling`                                                |
| Approved facts     | `xtask lint-facts`                | `xtask lint-facts`                | `xtask lint-facts`                     | `xtask lint-facts`                                                   |
| On-device speech   | `xtask lint-voice`                | `xtask lint-voice`                | not applicable                         | not applicable                                                       |
| Sheet toggle style | not applicable                    | `xtask lint-ledger`               | not applicable                         | not applicable                                                       |

- No gate holds tinted prose and shipped copy on the Rust clients.
  - The prose arm of `xtask lint-ledger` and `xtask lint-copy` read string literals in
    Swift and Kotlin. They do not read Rust.
  - An issue tracks this gap.
- The site holds the accent fill budget. No client holds it.
  - On the site, a stylesheet and a page are two files that a script compares.
  - A SwiftUI or Compose screen makes its controls at runtime.
  - Only review finds a second control with an accent fill in a client.
- A SwiftUI sheet does not inherit the toggle style of its window. A toggle in
  the sheet then draws in system green.
  - `xtask lint-ledger` refuses a raw `.sheet(`, `.popover(`, `.fullScreenCover(`
    or `.inspector(` in `Whelk/`.
  - `.ledgerSheet` in `LedgerLabels.swift` applies the seal toggle style to the
    content of the sheet.
- `xtask lint-site-ledger` and `xtask lint-ledger` are separate tools on purpose. One
  reads two languages. The other resolves a CSS cascade.
- `xtask lint-voice` refuses two calls:
  - An Android `createSpeechRecognizer(` call.
  - An `SFSpeechAudioBufferRecognitionRequest()` that does not set
    `requiresOnDeviceRecognition = true`.
  - On this one feature, the platform default sends the microphone audio of a
    person to the recognizer of another party.
- ktlint finds an unused import in `:core` and in `:app`. To test it again, use a
  name that occurs nowhere in the file, and run with `--continue`.
- Apple uses `swift-format` and no other lint tool.
  - It is part of the Xcode toolchain, so it is not a dependency.
    `xcrun --find swift-format` finds it.
  - It uses its defaults with no configuration file.
  - It reads each Swift file that git tracks. It skips the generated UniFFI
    bindings and each file that starts with `#!`. On such a file, swift-format
    changes the shebang line on each run, so its output never becomes stable.
  - The hook does not format a file that has only part of its changes staged,
    and it says so. `--in-place` would put the unstaged changes into the commit.
  - It formats only. Never use `--strict`. The strict rules include
    `AlwaysUseLowerCamelCase`, and many names here are wire keys: `max_tokens`,
    `input_tokens`, `media_type`, `cache_control`.
- Apple has no check for unused imports, and this is intentional. A Swift
  `import` names a module, not a symbol. The text of the file cannot show if the
  import is necessary.
