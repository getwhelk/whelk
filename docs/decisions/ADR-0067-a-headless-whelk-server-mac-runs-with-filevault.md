---
id: ADR-0067
title: "A headless Whelk Server Mac runs with FileVault on"
date: 2026-09-21
status: accepted
supersedes: null
---

# ADR-0067: A headless Whelk Server Mac runs with FileVault on

The maintainer decided option A (2026-09-21). The appliance runs with FileVault on. Planned restarts use fdesetup authrestart. A power loss needs a documented unlock step; confirm whether unlock over SSH in current macOS covers it. This feeds the appliance software image and the pilot unit.
