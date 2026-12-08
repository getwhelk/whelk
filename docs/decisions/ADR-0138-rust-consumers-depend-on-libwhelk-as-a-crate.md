---
id: ADR-0138
title: "Rust consumers depend on libwhelk as a crate pinned by git revision"
date: 2026-10-02
status: accepted
supersedes: null
---

# ADR-0138: Rust consumers depend on libwhelk as a crate pinned by git revision

## Context

The first Rust consumer of libwhelk, the project's own internal workspace tool, gets every AI capability from Whelk Server through libwhelk. libwhelk ships as a signed C library with a committed header (ABI 2), and its Cargo.toml says it is never published; Python, Bun and Node bind the C ABI. The crate already builds as `lib` as well as `cdylib` and `staticlib`.

## Decision

The maintainer, 2026-10-02: a Rust consumer depends on libwhelk as a Rust crate, pinned by git revision, and calls its Rust API. The internal workspace tool is the first.

- libwhelk's Rust API is the primary surface. New capabilities (Work sessions, model calls) land there first, and the C ABI wraps the same code.
- It is still not published to crates.io.
- Non-Rust consumers keep the signed C library and its bindings.

## Consequences

- A Rust consumer needs no unsafe FFI wrapper and no per-platform binary.
- libwhelk's Rust API becomes a compatibility surface with its own versioning beside the C ABI version.
- The statement that a consumer receives only a signed binary now holds for non-Rust consumers only.
