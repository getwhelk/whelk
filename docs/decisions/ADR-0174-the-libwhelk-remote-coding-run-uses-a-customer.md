---
id: ADR-0174
title: "The libwhelk remote coding run uses a customer-issued per-run clone token, and composes the existing server session, loop and diff"
date: 2026-10-23
status: accepted
supersedes: null
---

# ADR-0174: The libwhelk remote coding run uses a customer-issued per-run clone token, and composes the existing server session, loop and diff

# Context

A planned capability builds a libwhelk remote coding run: a customer submits a repo ref and a task; Whelk clones the repo, runs its own agent on its own hosted LLM in an ephemeral sandbox, and returns the edited tree as a diff. Whelk never pushes. A companion piece of work is the security envelope. The audit of 2026-10-23 found that most of the machinery already exists on `POST /session` with a `git` source: the ephemeral clone (`git_workspace.rs`), the per-run egress allowlist (`SessionEgress`), the per-run MCP grant (`McpGrant`/`SessionMcp`), the hosted LLM at `/v1`, the budgeted loop with a typed `LoopExit` stop reason (`drive_loop`, `anti_stall.rs`), and the working-tree diff (`working_tree_diff`).

# Decision

1. **The git-host clone credential is a customer-issued per-run token.** The customer mints a short-lived token scoped to the one repo and passes it in the libwhelk call, next to the MCP grant. Whelk uses it only for the clone, holds it in memory for the run, drops it at teardown, and never writes it to a log or the on-disk session record. Whelk holds NO standing git-host credential and mints no token itself. The maintainer chose this over a whelk-held scoped grant on 2026-10-23, because a whelk-held credential is standing access to customer repos, which tenet 1 avoids.

2. **The remote run composes the existing server pieces; it does not add a parallel agent path.** The run clones with the per-run token, creates a session pointed at the clone with the egress allowlist (strict, refuse, not ask), the MCP grant and the budget, runs the existing unattended loop on the hosted LLM, and returns the working-tree diff against the base sha plus the metering and a stop reason mapped from `LoopExit` to {done | budget | time | error}. Whelk performs no git push and opens no change.

3. **libwhelk is the frozen contract; HTTP is secondary.** The run entry point is a new `WhelkRun` handle in libwhelk (ABI v4), JSON in and JSON out, following the existing `WhelkWork` pattern. The worked example client that the project CI runs is a libwhelk client.

4. **The local `workspace` path stays.** Only the customer co-location workflow is replaced by the remote run. The operator and app Work sessions still use a local workspace path. An external co-location bridge that used the local path is its owner's to drop.

# Consequences

- A new per-run clone token is a novel secret shape. It must be registered with `crate::log::withhold` for the run and kept out of every event and `limits` payload, because the static redaction table in `redact.rs` only matches known secret shapes.
- The token budget mechanism exists for child sessions only (`session.rs`), so the public create or loop API gains a token-budget knob.
- No packed-tree output. The diff against the base sha is the return.
