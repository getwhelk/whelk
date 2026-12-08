---
id: ADR-0069
title: "Whelk reaches Apple apps through connectors now, and the macOS client later"
date: 2026-09-21
status: accepted
supersedes: null
---

# ADR-0069: Whelk reaches Apple apps through connectors now, and the macOS client later

The maintainer decided option C then A (2026-09-21). For the near-term goal, mail and calendar reach the agent through connectors such as the Google Workspace connector. Later, the macOS client on the user's own Mac exposes Apple apps (Mail, Messages, Calendar, Notes) as local tools to the Server. The appliance does not sign in with the user's Apple ID.
