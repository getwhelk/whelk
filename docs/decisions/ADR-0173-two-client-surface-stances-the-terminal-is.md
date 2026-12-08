---
id: ADR-0173
title: "Two client surface stances: the Terminal is borders-only, and diffs render foreground-only on every client"
date: 2026-10-23
status: accepted
supersedes: null
---

# ADR-0173: Two client surface stances: the Terminal is borders-only, and diffs render foreground-only on every client

# Context

The design identity allows two fills, `background` and `surface`. A four-client audit found the fills are on-token but two surface treatments differ by client. The maintainer set both stances on 2026-10-23.

# Decision

1. The Terminal client stays borders-only. The TUI keeps panes on the terminal default and marks containers (composer, cards, code blocks) with hairline borders. It does not fill containers with the `surface` color. The lone inline-code `surface` fill is removed, so the code family reads as one role. A later change must not fill Terminal containers with `surface`.

2. Diffs render foreground-only on every client. A diff line shows its kind with the diff text color and the `+`/`-` prefix. No client paints a diff-row background. This matches the no-tints rule, and it removes the stacked-opacity row fills that Apple and Android used. A later change must not re-add a diff-row fill or tint.

# Rationale

- Borders-only fits the terminal idiom. A full-width `surface` block in a text UI reads as heavy, and the design rule permits a terminal idiom where the platform forces one.
- Foreground-only diffs are the most consistent treatment. Linux and Terminal already rendered diffs this way, so Apple and Android now match them, and the forbidden stacked-opacity fill is gone.

# Scope

These stances cover the surface fills only. They do not change the token palette, the selection rule (structural: `background` plus a 2px accent rule), or the square-corner rule.

Deciders: the maintainer (2026-10-23).
