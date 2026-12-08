---
id: ADR-0146
title: "A synced conversation shares one seq across devices, ordered by (seq, device)"
date: 2026-10-04
status: accepted
supersedes: null
---

# ADR-0146: A synced conversation shares one seq across devices, ordered by (seq, device)

Decision (the maintainer, 2026-10-04, in session).

## Context

ARCHITECTURE decision 46 (cross-device sync) left one call open for the maintainer: does each device number its events per device, or does a conversation share one seq across devices? The code took the shared answer on every client without a recorded decision. Earlier work made every store read in the merged order, and made each seal verify over its own device's rows.

## Decision

1. A conversation shares one seq across devices. A device writes its next event at MAX(seq) + 1 over every row it holds in that conversation, from any device. Apple, Android and whelk-record (Linux, the terminal client) all do this today.
2. `event` is unique on `(conversationId, device, seq)`. Two devices that write while offline can hold the same seq. That is expected, not a conflict.
3. The order of a conversation is `(seq, device)`, defined once in whelk-core (`MERGE_ORDER_SQL`, next to `merge_log`), and every store reads, pages, forks, exports and searches in that order.
4. A device's seal covers only the rows that device wrote, up to the seal's seq, and verification checks each device's chain on its own.

## Consequences

- No per-device sequence is introduced, and no migration is needed.
- The order is total and the same on every device, because the device id breaks every tie.
- ARCHITECTURE decision 46 cites this decision in place of the open call.
