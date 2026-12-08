---
id: ADR-0166
title: "The Terminal is a first-class client for cross-client parity"
date: 2026-10-21
status: accepted
supersedes: null
---

# ADR-0166: The Terminal is a first-class client for cross-client parity

## Context

Tenet 5 in AGENTS.md ("A feature ships on every client, or it does not ship") names the clients as "Apple, Android, Linux, and Windows when it exists." It does not name the Terminal. But the Terminal client (whelk-tui) is a real, shipping client: "Terminal" is a valid clients value in the project tracker, and an earlier change shipped on all five clients, the Terminal included. So the tenet's client list and the practice did not agree.

The gap showed in the first-run and setup work: the tickets listed only iOS/iPadOS, macOS, Android and Linux, which matched the tenet's letter, so the Terminal was left out at first.

The maintainer, 2026-10-21: "Make it a standing rule. This seems like a weird oversight."

## Decision

The Terminal (whelk-tui) is a first-class client for cross-client parity, the same as Apple, Android and Linux.

- A user-facing feature ships on the Terminal in the same change as the other clients.
- The only exception is the same one tenet 5 already states: the feature is technically impossible on that client. A platform idiom difference is allowed where the terminal forces it (for example, a key hint in place of a pointer button), stated in the UI and filed. Cost is not an exception.
- A new ticket's clients include the Terminal by default, unless the feature cannot exist there. An example that cannot exist there is a pointer or layout fix with no meaning in a terminal (the paste-field alignment fix was correctly Terminal-excluded for this reason).

## Consequence

- AGENTS.md tenet 5 adds the Terminal to its client list, so the written rule and the practice agree.
- The project charter and new tickets default their clients to include the Terminal.
- This decision is the binding source until superseded. The AGENTS.md and charter text follow it.
