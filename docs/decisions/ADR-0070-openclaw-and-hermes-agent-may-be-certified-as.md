---
id: ADR-0070
title: "OpenClaw and Hermes Agent may be certified as Work-session backends after verification"
date: 2026-09-21
status: accepted
supersedes: null
---

# ADR-0070: OpenClaw and Hermes Agent may be certified as Work-session backends after verification

The maintainer decided option A (2026-09-21). Whelk may certify OpenClaw and Hermes Agent as backends a Work session arms, after verification that each exposes ACP or another protocol the Server can drive, and that a backend running inside the agent VM keeps every request behind the egress gate. Whelk supplies the native clients, the private network, the agent VM, the egress gate, and the vault. Reconcile scope with the Hermes evaluation before either proceeds.
