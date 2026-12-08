---
title: Whelk is open source
status: draft
publish: only after dg approves the visibility flip and this post (ADR-0193)
---

# Whelk is open source

> DRAFT. Do not publish. getwhelk.com has no blog, so this post lives here
> until dg chooses where it goes. It links nothing that is not public at the
> flip.

The source of Whelk is public, at
[github.com/getwhelk/whelk](https://github.com/getwhelk/whelk).

Whelk is private AI on hardware you own. Your models run on your machines. The
record of every conversation stays on your device, encrypted. Nothing is sent
to Whelk. Until today, that was a claim you checked from the outside: unplug
the internet, watch your router, check each download against its signed
digest. Now you can also read the code that makes the claim true.

## What is open

Whelk is open core. Each path in the repository has one license, and
`LICENSING.md` maps every one of them.

- **The platform is Apache-2.0.** Whelk Server, `whelk-core`, `libwhelk` and
  its Python, Bun and Node bindings, the client core and the SDKs. Use it,
  change it, sell it, and build a product on it. Run Whelk Server for your
  company with no use restriction.
- **The apps are source-available, under the Business Source License 1.1.**
  The iPhone, iPad and Mac app, the Android app, the Linux app and the terminal
  client. They are free for personal use and for internal use that is not
  commercial use. Four years after each release, that release becomes
  Apache-2.0.
- **Enterprise is a separate commercial module.** It adds org policy, an audit
  log with export, and admin pages for the seat roster. It is not in the
  repository. The community server is the full server, and it builds and runs
  without it.

The name and the mark stay trademarks. `TRADEMARK.md` says what you can do
with them.

## What you can check now

- **That nothing leaves.** The client talks only to the endpoints you
  configure. Read the networking layer to check it.
- **That the record is yours.** A conversation is an event log that only
  grows. The view you read is a fold over those events. Read the fold.
- **That sync is sealed.** History crosses your devices only through the Whelk
  Server you run, end-to-end encrypted, so the server cannot read it.
- **What the agent can reach.** A connector runs on your server, declares its
  host, and asks before each call. Read the declarations.
- **What the server runs.** Whelk Server downloads a model you select, checks
  its SHA-256, and serves a GGUF model with the `llama-server` it carries. An
  engine you installed wins when you set it.

## How to take part

Issues and pull requests are open.

- **Report a bug or ask for a feature** in
  [GitHub Issues](https://github.com/getwhelk/whelk/issues).
- **Send a change.** Read `CONTRIBUTING.md`, then open a pull request. A
  contribution needs the contributor license agreement in `CLA.md`.
- **Report a vulnerability privately**, to security@getwhelk.com, as
  `SECURITY.md` says. Do not open a public issue for it.
- **Talk to the people who use it** in the
  [community on Discord](https://discord.gg/kqPnzFhVf5).

Each feature ships on every client in the same change: Apple, Android, Linux
and the terminal. A pull request that adds a capability to one client adds it
to all of them, or says why a platform cannot do it.

## What does not change

Whelk has no telemetry, no analytics and no account to use it. Whelk never
meters use. Sync is free, and the open server is free. Enterprise seats are the
only thing that costs money, at
[account.getwhelk.com](https://account.getwhelk.com/).

Private is the promise. The source is the proof.

[Read the source](https://github.com/getwhelk/whelk) ·
[Get started](https://getwhelk.com/docs)
