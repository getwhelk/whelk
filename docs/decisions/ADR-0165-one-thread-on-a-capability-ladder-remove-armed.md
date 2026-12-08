---
id: ADR-0165
title: "One thread on a capability ladder: remove armed and unarmed"
date: 2026-10-20
status: accepted
supersedes: null
---

# ADR-0165: One thread on a capability ladder: remove armed and unarmed

## Context

The app shows "armed" and "unarmed" as a mode the person toggles. The 2026-10-20 first-boot try-out showed it is confusing (the maintainer). It also fights the agent-first tenet (ADR-0159, CLAUDE.md tenet 9): arming a conversation is the default motion, not a mode to find.

## Decision

Remove the concept of armed and unarmed.

- There is one object: a thread (a chat). The person does not arm it.
- A thread does the job the person states. Behind it is a capability ladder, and the thread climbs it as the job needs it:
  - Inference: the model that answers, in the F1 order (Whelk Server, a local runtime, the on-device model, a cloud key).
  - Agent capability: when the job needs tools or connectors, the thread uses the Whelk Server backend.
  - A workspace: attach one when the job needs files or code. With no workspace, the thread answers and uses connectors, but reads and writes no files.
- When a rung is missing, the thread asks the person to add it (add a server, add a workspace), not to flip a mode.
- Safety stays on the approval ladder (ADR-0079): a read is free, and a wide or irreversible action asks. The guard is blast radius, not an arm gate.
- A thread with no backend answers as a chat. This is not an unarmed mode; the capability is absent, and the app offers to add a server (ADR-0164).

## What this changes

- No arm or disarm control, and no "Armed" status as a mode.
- The visible per-thread setup is the server and the workspace, not an arm switch.
- Terminology collapses to one scheme: a thread, which does the job, with or without a workspace.

## Consequences

- The thread arms lazily: the server session starts when a tool is first needed, so a quick question carries no backend overhead.
- It holds on every client: iOS/iPadOS, macOS, Android, Linux and Terminal.

## Source

The maintainer, 2026-10-20: "get rid of the concept of armed vs. unarmed. There are threads (aka chats) that are using inference or a server but its a ladder and the user doesn't really care because they have a job to be done."
