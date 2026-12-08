---
id: ADR-0167
title: "A change covers every interface and surface, not just one per client"
date: 2026-10-21
status: accepted
supersedes: null
---

# ADR-0167: A change covers every interface and surface, not just one per client

## Context

Tenet 5 (cross-client parity) and ADR-0166 require a feature to ship on every client in one change. But "every client" was read as "one surface per client", and surfaces were missed.

An earlier change removed the armed/unarmed mode and its controls and banner on the main transcript of every client, and was merged as complete. A 2026-10-21 screenshot from the maintainer shows the macOS menu-bar Quick Chat still with an "Arm with agent" button and the contradictory "it cannot arm a conversation. Start a new conversation to arm one." banner. The change covered the main window but not the Quick Chat surface, so the old behavior still shipped.

The maintainer, 2026-10-21: "make sure your rules include every single interface in any change."

## Decision

A change applies its feature or fix to every interface and every surface where it appears, on every client. A surface that is missed is the same failure as a client that is missed.

- Interfaces and surfaces include, where they exist: the main window and transcript; the menu-bar Quick Chat and the macOS menu-bar panel; toolbars and header bars; the compose surface; iOS and iPadOS widgets, the control and the Live Activity; the Android quick-settings and notification surfaces; the terminal client panes and status; the Whelk Server admin UI and the CLI help; and the site, docs and store text when the change states a fact.
- When a change touches behavior, copy, or identity that appears on more than one surface, it updates every one of those surfaces in the same change. It does not land on the primary surface and leave the secondary surfaces for later.
- Scoping a change enumerates the surfaces it touches. Review checks each named surface, and checks for a surface the change forgot.
- A surface that a platform does not have is not applicable, named as such, the same as a client that cannot have a feature (ADR-0166).

## Consequence

- AGENTS.md tenet 5 states that a change covers every interface and surface, with the list above as examples.
- The automated parity reviewer, and a human review, check every surface, not only the main window.
- This builds on ADR-0166 (the Terminal is a first-class client) and the cross-client parity tenet.
