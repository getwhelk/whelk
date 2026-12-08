---
id: ADR-0065
title: "Tenet 1 amended: Whelk Server may fetch, verify, and serve a user-selected open-weight model on the user's hardware"
date: 2026-09-21
status: accepted
supersedes: null
---

# ADR-0065: Tenet 1 amended: Whelk Server may fetch, verify, and serve a user-selected open-weight model on the user's hardware

The maintainer decided option A (2026-09-21). Whelk Server can download an open-weight model the user selects, verify its checksum, and serve it on hardware the user owns. Whelk the company still hosts no inference and ships no model inside the binary; the apps remain clients that never run, bundle, or manage a model. This narrowly amends the framing tenet ("never run, bundle or manage a model") to distinguish the apps (unchanged) from Whelk Server (may serve a user-selected model). Follow-up: a change edits the tenet text in the repo CLAUDE.md framing line and the canon docs; the exact wording is pending the maintainer's proof. This unblocks the Whelk Server model download work.
