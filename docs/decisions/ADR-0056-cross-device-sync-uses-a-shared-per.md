---
id: ADR-0056
title: "Cross-device sync uses a shared per-conversation seq; the seal rests on the per-device hash chain and signed head"
date: 2026-09-16
status: accepted
supersedes: null
---

# ADR-0056: Cross-device sync uses a shared per-conversation seq; the seal rests on the per-device hash chain and signed head

Decision (the maintainer, 2026-09-16). This unblocks cross-device sync past its merged first layer.

## The decision

A synced conversation uses a SHARED per-conversation seq (option B), not a per-device seq (option A).

- The seq is one count for the whole conversation. Two devices agree on the count. They collide on a seq value only where their logs differ.
- The merge order is the shipped whelk-core merge_log: sort by seq, then device, then time, then event json. No change.
- The record schema adds a device column. The uniqueness key becomes (conversation, device, seq). Two devices may hold the same seq value where they differ.
- The seal drops the plus-one seq check. After a merge, a device's own rows no longer count by one, so the plus-one rule cannot hold. Integrity rests on the per-device hash chain and the per-device signed head.

## Why B, not A

- B keeps the shipped, tested merge order and matches the earlier sync design ("both write the next seq").
- B drops only a check that the hash chain and the signed head already cover. The hash chain finds a reorder and a middle deletion. The signed head finds a tail deletion. The plus-one seq check repeated this cover.
- A keeps a simpler seal, but a per-device seq holds no global order. A would need a new logical-clock wire field for all time, and it would rebuild the shipped merge. A was never a real contender. It looked possible only because the current seal checks the plus-one seq; hold that seal fixed and A is the shape that keeps it. It is recorded here so the path is rejected in the open and not reopened.

## The forever point the maintainer accepted

Integrity no longer uses the plus-one seq. It rests on the per-device hash chain and the per-device signed head. A plus-one seq cannot survive a merge, so this is the correct base.

## Downstream layers, each its own change

- whelk-core: generalize verify_chain to a per-device hash chain plus signed head; drop the plus-one seq requirement; keep merge_log as is.
- whelk-record: add the device column; widen the event uniqueness key to (conversation, device, seq).
- whelk-hub: store-and-forward of encrypted per-device segments; the server holds a durable encrypted copy and no key.
- The four clients: the per-device sync opt-in, off until turned on.
- Copy sweep: no surface presents sync until the whole capability ships.

Relates to ARCHITECTURE decision 46 and the earlier sync design.
