---
id: ADR-0084
title: "The sync link is one stateful SyncLink object in whelk-core, so the message order and the wrap target are enforced once"
date: 2026-09-22
status: accepted
supersedes: ADR-0083
---

# ADR-0084: The sync link is one stateful SyncLink object in whelk-core, so the message order and the wrap target are enforced once

This decision keeps everything in ADR-0083: the committed X25519 link through the operator's server, the 6-digit code, random segment nonces, per-(conversation, device) segment keys, and the directional key wrap. It changes only the interface of the link.

## Fault

ADR-0083 exported the link as free functions. The protocol is sound only when two rules hold, and free functions leave both rules to each client:

- The joiner must not reveal its public key before the holder's key arrives. If it does, the commitment is useless, and the relay can search for a matching code again.
- The holder must wrap the sync key only to the key the person confirmed. If a client asks the relay for the joiner key again at confirm time, the relay can put in its own key.

Tenet 5 puts shared behavior in whelk-core once, so each client must not carry these rules.

## Decision

- `sync_link_new(role)` returns a `SyncLink` for the Holder or the Joiner role. The core mints the ephemeral X25519 secret from ring's SystemRandom, and the secret never leaves the object.
- Joiner: `commitment()`, then `accept_holder(holder_public)`, which returns the code. `public_key()` returns nothing until `accept_holder` succeeds.
- Holder: `public_key()`, then `accept_joiner(joiner_public, commitment)`. This returns the code only for a key that matches the commitment.
- A link binds one peer only. A second accept is refused.
- `wrap(sync_key)` is on the holder only and wraps to the bound peer. `unwrap(wrapped)` is on the joiner only.
- Each call from the wrong role returns nothing.
- The segment functions `sync_seal_segment` and `sync_open_segment` stay pure functions.

## Cost

- The link is a stateful UniFFI object, not pure functions.
- A client must keep the object alive for the whole link. A lost object means a new link and a new code.
