---
id: ADR-0140
title: "The shared brain runs on the open Whelk Server, free, and Enterprise adds only governance"
date: 2026-10-03
status: accepted
supersedes: ADR-0058
---

# ADR-0140: The shared brain runs on the open Whelk Server, free, and Enterprise adds only governance

## Context

ADR-0058 (2026-09-16) decided two things for the shared brain: the store, and the tier. The store is to embed an existing knowledge-graph memory store on the operator's Whelk Server. The tier was "a Teams capability, with Enterprise governance". ADR-0139 removed the Teams tier: there is no Teams tier, only Enterprise. So the tier half of ADR-0058 no longer has a tier to name.

## Decision

The maintainer decided on 2026-10-03, in session, in answer to a question on the shared-brain work:

- The shared brain runs on the open Whelk Server and is free for everyone. It is not a paid unlock (tenet 6).
- The Enterprise module adds only governance: per-group visibility, DLP and redaction, retention windows, audit to SIEM, and access control at query time.
- The store half of ADR-0058 stands unchanged: embed the existing knowledge-graph memory store in the perimeter, on the operator's Whelk Server, not a bespoke store.

## Consequences

- The shared-brain work is defined against the open server, not a tier.
- ADR-0078 still gates the shared brain: the information-flow policy lands first, so an agent cannot read a document one seat may see and write a summary every seat may see.
- No AI-and-tools layer is specified up front, as ADR-0058 said.
