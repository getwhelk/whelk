---
id: ADR-0059
title: "On-device speech on Linux and terminal: whisper.cpp via whisper-rs, cpal capture, bring-your-own model path"
date: 2026-09-16
status: accepted
supersedes: null
---

# ADR-0059: On-device speech on Linux and terminal: whisper.cpp via whisper-rs, cpal capture, bring-your-own model path

Decision (the maintainer, 2026-09-16) for on-device speech on the Linux and terminal clients.

## The engine and capture

- Engine: whisper.cpp through whisper-rs, the maintained Rust binding. Vendored under tenet 7, hashed in PROVENANCE.md, attributed in NOTICES.md, run through lint-notices.py.
- Audio capture: cpal, a pure-Rust cross-platform crate. ALSA on Linux, CoreAudio on macOS. It scopes to the two Rust clients, linux and whelk-tui.

## The model: bring your own (Option 3)

Apple and Android use the recognizer built into the OS and manage no model file. whisper.cpp needs a model file, and Whelk's line is "never bundle or manage a model." So:

- The user points Whelk at a whisper model file they provide. Whelk bundles no model and downloads no model.
- With no model set, the client shows "point Whelk at a whisper model," the same shape as "set an endpoint." The feature is off until the user sets one.
- This mirrors "you run your own inference" and keeps the "never bundle or manage a model" line intact. On-device speech-to-text is treated the same as inference: the user provides the model.

Rejected: bundling a small model (breaks the line) and first-run download (Whelk then manages a model).

## Scope of the build

- The shared abstraction and the whisper and cpal wiring go in the two Rust clients (linux, whelk-tui). Not whelk-core, because whelk-core compiles into every client, and Apple and Android already have native on-device speech. A heavy C++ engine must not enter the shared core.
- Extend lint-voice.py to cover linux and whelk-tui, so the on-device requirement is held for all four clients, not only Apple and Android.
- Parity: the feature must land on Linux and the terminal together (tenet 5). The interim "not on this platform" message (whelk-core platform.rs) is removed on those clients when it ships.

## Known constraint on verification

The linux client does not build on macOS (WebKitGTK and toolchain). So the terminal half is built and verified on a Mac, and the Linux half rides CI.

Relates to lint-voice.py, whelk-core platform.rs, and the dependency policy table.
