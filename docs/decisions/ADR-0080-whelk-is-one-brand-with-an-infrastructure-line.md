---
id: ADR-0080
title: "Whelk is one brand with an infrastructure line and an app line, and a new identity replaces Ledger"
date: 2026-09-22
status: accepted
supersedes: ADR-0054
---

# ADR-0080: Whelk is one brand with an infrastructure line and an app line, and a new identity replaces Ledger

Decision (the maintainer, 2026-09-22, in session).

## Strategy

Whelk has two halves:

1. An infrastructure line, like Tailscale: libwhelk and Whelk Server.
2. An app line: best-in-class apps that run on libwhelk and Whelk Server. Their competitive target is a consumer AI app. Its name is internal only, and the competitor copy rule still holds on every surface.

The roadmap work since the sovereign-agent sweep serves this split.

## Identity

- One brand, two lines. Whelk is the master brand. The two lines share the mark and the core tokens. Each line has its own register: technical for the infrastructure, consumer for the apps.
- The Ledger identity is retired. A new identity replaces it on the site (site/), on every client, in the docs, and on the app stores.
- The line "Your private AI." is replaced everywhere. Each line gets a new positioning line, and the store name changes with them. All new copy needs the maintainer's proof before it ships.
- The maintainer supplies the visual references. The identity is built from them and the maintainer approves it before any build.
- The identity ships as one cutover. One token source generates the tokens for every platform, and every surface switches on the same train. The old identity never ships beside the new one.

## What this supersedes

ADR-0054 kept Ledger and rejected the email-app reference. The Ledger half of that decision is overturned. The tenets it upheld still hold: no metered tiers (tenet 6), no competitor names in copy, and the private-AI product. The email-app screenshots are still not the design source.

## Consequences

- The CLAUDE.md sections "Design identity: Ledger" and "Voice and copy", and the charter's tagline, pillar and store name, get rewritten when the identity is approved.
- lint-ledger.py and lint-site-ledger.py hold Ledger rules. They get replaced with gates for the new tokens, in the same change as the new token source.
