---
id: ADR-0144
title: "Whelk Server bundles llama.cpp's llama-server on every target"
date: 2026-10-04
status: accepted
supersedes: null
---

# ADR-0144: Whelk Server bundles llama.cpp's llama-server on every target

Decision (the maintainer, 2026-10-04).

## Context

The claims audit of 2026-10-04 found that Whelk Server bundles no engine. It downloads and verifies a model, then launches an engine that the operator installed: ds4-server, mlx_lm.server, or `WHELK_MODEL_HOST_COMMAND`. The maintainer decided that Whelk Server must bundle its own engine and must keep the operator's own engine and upstreams as a second path.

## Decision

1. Whelk Server bundles llama.cpp's `llama-server` on every target it ships: the signed Linux binaries (x86_64, aarch64), the signed macOS universal binary, and the container image.
2. The bundled engine is the default when the operator sets no engine. `WHELK_MODEL_HOST_COMMAND`, the installed-engine path (ds4-server, mlx_lm.server) and `WHELK_UPSTREAM_*` stay as the operator's second path.
3. The reasons: MIT license, one native binary, GGUF on CPU, Metal, CUDA and Vulkan, and an OpenAI-compatible API like the engines Whelk Server launches today. mlx-lm is Apple-only and needs Python. vLLM needs a CUDA GPU and Python.

## Consequences

- The engine is a pinned, attributed dependency: the dependency table in CLAUDE.md, NOTICES.md and `legal/shipped-crates.json` (or its non-crate equivalent) name it, with its version and the reason.
- The Whelk apps still never run, bundle or download a model. Whelk the company still hosts no inference.
- Fact F3 changes when this work lands: every surface that says Whelk Server runs an operator-installed engine is updated in that change.
