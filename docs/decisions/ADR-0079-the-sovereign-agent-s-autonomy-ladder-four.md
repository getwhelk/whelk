---
id: ADR-0079
title: "The sovereign agent's autonomy ladder: four rungs by cost-to-undo, gated on blast radius"
date: 2026-09-22
status: accepted
supersedes: null
---

# ADR-0079: The sovereign agent's autonomy ladder: four rungs by cost-to-undo, gated on blast radius

Decision (the maintainer, 2026-09-22), from the autonomy-ladder spec. Resolves the launch-rung-defaults question and grounds the agent runtime, approval and fan-out work.

The sovereign agent's autonomy is a four-rung ladder, set by cost-to-undo, not model confidence (the one input the model can inflate):

- Rung 0 read only (read, search, summarize, draft): runs free, no gate.
- Rung 1 reversible and contained (calendar hold, local file write, isolated draft): runs once deterministic checks pass.
- Rung 2 reversible but wide (send email, post, a change many read): runs after checks pass and the trajectory is clean, behind the approval line.
- Rung 3 hard to reverse (payments, deletions, anything that moves money or touches another person for good): the lane does not open on a score; a human approves each time or it does not run.
- Never: credentials, financial trades, the prohibited list. Not the agent's to take.

Launch posture (the maintainer): rung 0 and rung 1 auto, rung 2 gated by default, rung 3 never auto. Loosen only on evidence (logged rollback rates), never on a demo.

Mechanism:

- Fresh-context verifiers: the worker never checks its own work. The verifier is a separate node with its own context that tries to kill the finding, and it checks a real signal (the test that ran), not "the agent says done".
- Blast-radius gate: classify each action into a rung when proposed. Inside an open lane, read evidence in order: deterministic results, then trajectory, then historical rollback rate, model self-assessment last. Rung 3 is a closed lane, not a high threshold.
- Human on one step: one approval at the highest consequence and lowest reversibility, not on intermediate steps.

The reference architecture maps OpenAI's agentic software factory onto Whelk (verifiers on fresh context, blast-radius classification, the gate opened on blast radius not confidence, the human on the least-reversible step, post-action monitoring feeding the planner). The factory works because every arrow lands on a deterministic anchor; the agent earns trust only as far as those checks reach. So the launch builds anchors first: a browser action preview and a send/pay dry-run, because the personal agent's anchors are harder than held-out tests.

Consequences: the agent runtime folds in the four rungs; fan-out uses the fresh-context verifiers and the gate; approval renders on a real preview (the anchors above); the long-horizon work keeps the long-horizon checkpoint pass rate as the gate to lights-off; the durable runtime must hold the launch-runtime invariants.
