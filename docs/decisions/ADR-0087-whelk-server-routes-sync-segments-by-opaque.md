---
id: ADR-0087
title: "Whelk Server routes sync segments by opaque tags in a durable indexed log per capability space, and links relay in memory in a fixed order"
date: 2026-09-22
status: accepted
supersedes: ADR-0086
---

# ADR-0087: Whelk Server routes sync segments by opaque tags in a durable indexed log per capability space, and links relay in memory in a fixed order

This supersedes ADR-0086. It also changes one part of ADR-0084, the segment format, and it keeps the rest of ADR-0084. The local review of the server slice found that the server stored the conversation and device ids in cleartext. Tenet 2 says the operator sees only ciphertext, so the ids now travel sealed.

## Routing by tags (changes ADR-0084's segment format)

- `sync_route(sync_key, conversation, device)` derives two 64 hex tags with HKDF-SHA256 from the sync key. The labels are "whelk-sync-v1/route/conversation" and "whelk-sync-v1/route/device".
- `sync_seal_segment` seals the framed (conversation, device, payload). The key is per (conversation tag, device tag), and the associated data is the framed tags and seq.
- `sync_open_segment(sync_key, conversation_tag, device_tag, seq, sealed)` returns the real conversation, device and payload. It refuses a segment whose inner ids do not derive its tags.
- The server stores only tags. It still sees the count, the size, the seq and the arrival time of each segment. That is the cost of store-and-forward, and the docs say so.

## Space

- A space id is 64 hex characters from `sync_space_id` (HKDF, label "whelk-sync-v1/space"). The space is a capability, so the server needs no per-person identity. The routes take any credential the server accepts. Tenet 6: sync is never a paid unlock.
- Rejected: partitioning by the seat subject. A person's devices do not always share one seat, and an operator or member token has no subject.

## Store

- Each space is one append-only JSONL file under `~/.whelk/sync/` (`WHELK_SYNC_ROOT`). The files are mode 600, and the directory is mode 700.
- Each append is flushed with fsync before the server answers, and the directory is flushed when a space file is created. So a cursor that was given out is not given out again after a power loss.
- The server keeps each line's byte offset in memory. A page read seeks to its cursor and reads outside the lock. A page stops at 500 segments or near 8 MiB, with at least one segment.
- A line that a crash cut off is truncated when the space is next opened. No reader saw it, because the server never answered for it. A failed write is cut back at once.
- A lock file holds the directory for one server process. A second process answers 500 and logs the reason.
- `WHELK_SYNC_MAX_BYTES` sets an optional limit on the whole store, and the answer is 507 when it is full. A storage limit is not metering, so tenet 6 allows it.
- A read of an unknown space keeps nothing in memory.
- File errors answer 500 with an actionable sentence. The path stays in the server log and is not in the reply. The debug log redacts the space id.

## Link relay

- A link lives only in memory, for 600 seconds. There are four write-once slots in a fixed order: commitment, holder, joiner, wrapped. A link id is 8 characters of Crockford base32, and at most 256 links are open at once.
- One credential holder can fill all 256 slots and block linking for ten minutes at a time. That is accepted for now: any credential holder can already disrupt a server they share, and the commitment keeps a relay from winning the key.
