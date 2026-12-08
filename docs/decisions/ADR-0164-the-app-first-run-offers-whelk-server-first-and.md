---
id: ADR-0164
title: "The app first run offers Whelk Server first, and keeps the other options optional"
date: 2026-10-20
status: accepted
supersedes: ADR-0161
---

# ADR-0164: The app first run offers Whelk Server first, and keeps the other options optional

## Context

ADR-0161 set the first-boot bar: one install in, one scan out, a first answer and a first Work turn, on every client. It also said the app first run must stay server-optional and must not be server-first. The 2026-10-20 try-out showed the cost of the ordering rule: the "Choose how Whelk answers" step put the no-server options first and buried Whelk Server and pairing at the bottom. An operator who just installed a server could not find the primary action.

## Decision

The app first run offers Whelk Server as the primary choice.

- Pairing a Whelk Server is the top action on the setup answers step.
- The other options stay available and optional, below the primary one: a direct model server or provider, the on-device model, and a cloud key.
- The run still works with no server. Whelk Server is the recommended path, not a gate.

## What stands from ADR-0161

- The bar: one install, one scan, a first answer and a first Work turn, on iOS/iPadOS, macOS, Android, Linux and Terminal.
- whelk server install reaches a working, reachable, model-serving state on its own.
- Two doors, one journey: the operator door installs the server; the app-user door still answers with no server. The two doors meet at the scan.
- The change here is the ordering and the emphasis only. Whelk Server leads; the no-server paths remain.

## Source

The maintainer, 2026-10-20: "Override 0161 to make whelk server the primary, but allow anything else as optional."
