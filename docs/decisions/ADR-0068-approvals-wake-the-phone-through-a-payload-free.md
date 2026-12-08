---
id: ADR-0068
title: "Approvals wake the phone through a payload-free relay"
date: 2026-09-21
status: accepted
supersedes: null
---

# ADR-0068: Approvals wake the phone through a payload-free relay

The maintainer decided option A (2026-09-21). Whelk runs a relay that sends an empty wake signal; the client then pulls the approval over the private network. This requires a written statement of what the relay sees: a device token and a time. It is a tenet-1 exception in the same class as the existing wake relay (ARCHITECTURE decision 32). This supersedes the earlier recommendation of option B for early access.
