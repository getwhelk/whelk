# Architecture decisions

This directory holds the architecture decision records (ADRs) that bind Whelk.
Each file records one decision, its context and its consequences.

- A recorded decision is binding. Cite it in review, and obey it.
- The ids are not continuous. The project recorded other decisions about its
  private infrastructure and its business. Those decisions are not here,
  because they do not bind the code or the product.
- A later decision can narrow an earlier one. When two decisions do not agree,
  the later one wins. `AGENTS.md` and `docs/agent-rules/` state the current
  rules.
- The `supersedes` field can name a decision that is not here. That decision
  was replaced before the export.

## Propose a decision

1. Read the decisions in this directory that touch the area.
2. Open an issue that states the problem and the options.
3. Add a file `ADR-NNNN-short-slug.md` in a pull request. Use the next free
   number. Copy the front matter of a file here. Set `status: proposed`.
4. The maintainer accepts or rejects the decision in the pull request.
   `GOVERNANCE.md` describes how.
5. To replace a decision, set `supersedes` on the new file. Never edit the body
   of an accepted decision. Never delete a decision.

## Index

| ID | Date | Decision |
| -- | ---- | -------- |
| [ADR-0056](ADR-0056-cross-device-sync-uses-a-shared-per.md) | 2026-09-16 | Cross-device sync uses a shared per-conversation seq; the seal rests on the per-device hash chain and signed head |
| [ADR-0057](ADR-0057-drive-the-browser-through-its-own.md) | 2026-09-16 | Drive the browser through its own official MCP server as a badged connector, not hand-built automation |
| [ADR-0059](ADR-0059-on-device-speech-on-linux-and-terminal-whisper.md) | 2026-09-16 | On-device speech on Linux and terminal: whisper.cpp via whisper-rs, cpal capture, bring-your-own model path |
| [ADR-0060](ADR-0060-a-browser-automation-mcp-connector-runs-outside.md) | 2026-09-16 | A browser-automation MCP connector runs outside whelk-sandbox, bounded by the arming ladder |
| [ADR-0065](ADR-0065-tenet-1-amended-whelk-server-may-fetch-verify.md) | 2026-09-21 | Tenet 1 amended: Whelk Server may fetch, verify, and serve a user-selected open-weight model on the user's hardware |
| [ADR-0067](ADR-0067-a-headless-whelk-server-mac-runs-with-filevault.md) | 2026-09-21 | A headless Whelk Server Mac runs with FileVault on |
| [ADR-0068](ADR-0068-approvals-wake-the-phone-through-a-payload-free.md) | 2026-09-21 | Approvals wake the phone through a payload-free relay |
| [ADR-0069](ADR-0069-whelk-reaches-apple-apps-through-connectors-now.md) | 2026-09-21 | Whelk reaches Apple apps through connectors now, and the macOS client later |
| [ADR-0070](ADR-0070-openclaw-and-hermes-agent-may-be-certified-as.md) | 2026-09-21 | OpenClaw and Hermes Agent may be certified as Work-session backends after verification |
| [ADR-0079](ADR-0079-the-sovereign-agent-s-autonomy-ladder-four.md) | 2026-09-22 | The sovereign agent's autonomy ladder: four rungs by cost-to-undo, gated on blast radius |
| [ADR-0080](ADR-0080-whelk-is-one-brand-with-an-infrastructure-line.md) | 2026-09-22 | Whelk is one brand with an infrastructure line and an app line, and a new identity replaces Ledger |
| [ADR-0084](ADR-0084-the-sync-link-is-one-stateful-synclink-object.md) | 2026-09-22 | The sync link is one stateful SyncLink object in whelk-core, so the message order and the wrap target are enforced once |
| [ADR-0087](ADR-0087-whelk-server-routes-sync-segments-by-opaque.md) | 2026-09-22 | Whelk Server routes sync segments by opaque tags in a durable indexed log per capability space, and links relay in memory in a fixed order |
| [ADR-0129](ADR-0129-whelk-brand-and-pricing-pivot-private-by-whelk.md) | 2026-09-30 | Whelk brand and pricing pivot: Private by Whelk trust mark, warm Paper/Ink/Shell/Tide identity, and free-and-open with no paid seats today |
| [ADR-0137](ADR-0137-tide-leads-the-whelk-palette-shell-marks-work.md) | 2026-10-01 | Tide leads the Whelk palette, Shell marks Work, and the neutrals cool |
| [ADR-0138](ADR-0138-rust-consumers-depend-on-libwhelk-as-a-crate.md) | 2026-10-02 | Rust consumers depend on libwhelk as a crate pinned by git revision |
| [ADR-0140](ADR-0140-the-shared-brain-runs-on-the-open-whelk-server.md) | 2026-10-03 | The shared brain runs on the open Whelk Server, free, and Enterprise adds only governance |
| [ADR-0144](ADR-0144-whelk-server-bundles-llama-cpp-s-llama-server.md) | 2026-10-04 | Whelk Server bundles llama.cpp's llama-server on every target |
| [ADR-0145](ADR-0145-open-core-licenses-come-from-license-and-the.md) | 2026-10-04 | Open core licenses come from LICENSE and the REUSE.toml path map, with no per-file headers |
| [ADR-0146](ADR-0146-a-synced-conversation-shares-one-seq-across.md) | 2026-10-04 | A synced conversation shares one seq across devices, ordered by (seq, device) |
| [ADR-0155](ADR-0155-whelkkit-links-whelk-core-through-an.md) | 2026-10-11 | WhelkKit links whelk-core through an xcframework, and each Apple adapter calls the core directly |
| [ADR-0164](ADR-0164-the-app-first-run-offers-whelk-server-first-and.md) | 2026-10-20 | The app first run offers Whelk Server first, and keeps the other options optional |
| [ADR-0165](ADR-0165-one-thread-on-a-capability-ladder-remove-armed.md) | 2026-10-20 | One thread on a capability ladder: remove armed and unarmed |
| [ADR-0166](ADR-0166-the-terminal-is-a-first-class-client-for-cross.md) | 2026-10-21 | The Terminal is a first-class client for cross-client parity |
| [ADR-0167](ADR-0167-a-change-covers-every-interface-and-surface-not.md) | 2026-10-21 | A change covers every interface and surface, not just one per client |
| [ADR-0173](ADR-0173-two-client-surface-stances-the-terminal-is.md) | 2026-10-23 | Two client surface stances: the Terminal is borders-only, and diffs render foreground-only on every client |
| [ADR-0174](ADR-0174-the-libwhelk-remote-coding-run-uses-a-customer.md) | 2026-10-23 | The libwhelk remote coding run uses a customer-issued per-run clone token, and composes the existing server session, loop and diff |
| [ADR-0193](ADR-0193-whelk-opens-github-is-origin-github-actions-is.md) | 2026-12-08 | Whelk opens: GitHub is origin, GitHub Actions is CI, and the public repo starts from one fresh commit |
