---
title: Open source launch posts
status: draft
publish: only after dg approves the visibility flip and each post (ADR-0193)
---

# Open source launch posts

> DRAFT. Do not post. dg approves each post separately (ADR-0193). Each post
> links only `https://github.com/getwhelk/whelk` and getwhelk.com. Each post
> is inside the length limit of its channel. The heading gives the limit.
> Counts on 2026-12-08, with each URL at its full length: X 261, Bluesky 276,
> Mastodon 394, LinkedIn 1185, Discord 710, the Show HN title 66.

Channels that the repository already uses:

- **Discord**: the community server, `https://discord.gg/kqPnzFhVf5`. The
  `announce-release` lane posts release notes to it through `DISCORD_WEBHOOK`.
- **X**: `scripts/x-release-post.py` posts from the same lane with the
  `WHELK_X_*` credentials.

No account for the other channels below is named in the repository. dg posts
those by hand from his own account, or drops them.

## X (limit 280)

```text
Whelk is open source.

Private AI on hardware you own: Whelk Server, the core and libwhelk are Apache-2.0. The apps are source-available.

Read the code that keeps your record on your device. Issues and pull requests are open.

https://github.com/getwhelk/whelk
```

## Bluesky (limit 300)

```text
Whelk is open source.

Private AI on hardware you own. Whelk Server, the core and libwhelk are Apache-2.0. The apps are source-available under BSL 1.1.

No telemetry, no account, nothing sent to Whelk. Now you can read the code that says so.

https://github.com/getwhelk/whelk
```

## Mastodon (limit 500)

```text
Whelk is open source.

Whelk is private AI on hardware you own. Point it at LM Studio, Ollama, mlx-lm, vLLM or llama.cpp. The record stays on your device, encrypted. Nothing is sent to Whelk.

Whelk Server, the core and libwhelk are Apache-2.0. The apps are source-available under BSL 1.1. Issues and pull requests are open.

https://github.com/getwhelk/whelk

#LocalLLM #SelfHosted #OpenSource
```

## LinkedIn (limit 3000)

```text
Whelk is open source.

Whelk is private AI on hardware you own. Whelk Server runs on a machine your organization controls and puts one address in front of the models, agents and connectors you run. The apps for iPhone, iPad, Mac, Android, Linux and the terminal reach it. The record of every conversation stays on the device, encrypted. Nothing is sent to Whelk.

Until today, a team checked that from the outside: watch the network, check each download against its signed digest. Now the team can also read the code.

What is open:
- Whelk Server, whelk-core, libwhelk and the SDKs are Apache-2.0. Run the server for your company with no use restriction.
- The apps are source-available under the Business Source License 1.1. Personal use and internal use that is not commercial use are free. Each release becomes Apache-2.0 four years after it ships.
- Enterprise is a separate commercial module: org policy, an audit log with export, and admin pages for the seat roster. Seats are $25 each month or $250 each year, at account.getwhelk.com.

Whelk never meters use. Seats are the only thing that costs money.

Source: https://github.com/getwhelk/whelk
Docs: https://getwhelk.com/docs
```

## Discord (limit 2000)

```text
**Whelk is open source.**

The source is public at <https://github.com/getwhelk/whelk>.

- Whelk Server, `whelk-core`, `libwhelk` and the SDKs are Apache-2.0.
- The apps are source-available under the Business Source License 1.1: free for personal use and for internal use that is not commercial use.
- Enterprise stays a separate commercial module, outside the repository.

Issues and pull requests are open. Report a bug or ask for a feature in GitHub Issues. Before you send a pull request, read `CONTRIBUTING.md`. A contribution needs the agreement in `CLA.md`. Report a vulnerability privately to security@getwhelk.com, never in a public issue.

This server stays the place to ask how to set something up.
```

## Hacker News: Show HN

Title (limit 80):

```text
Show HN: Whelk, private AI on hardware you own, is now open source
```

Text (no hard limit, keep it short):

```text
Whelk is a set of native apps and a server for people who run their own inference: LM Studio, Ollama, mlx-lm, vLLM or llama.cpp.

The apps (iPhone, iPad, Mac, Android, Linux, terminal) talk only to the endpoints you configure. A conversation is an event log that only grows, stored on the device in SQLite with SQLCipher. Whelk Server is optional. It adds an agent surface (Work), connectors that declare their hosts and ask before each call, and sync between your devices that is end-to-end encrypted so the server cannot read it. It can download a GGUF model you select, check its SHA-256, and serve it with the llama-server it carries.

There is no telemetry, no analytics and no account. Whelk hosts no inference.

Licenses: Whelk Server, the Rust core and libwhelk (a C ABI with Python, Bun and Node bindings) are Apache-2.0. The apps are BSL 1.1, free for personal use and internal non-commercial use, and each release becomes Apache-2.0 after four years. An Enterprise module (org policy, audit log, seat roster) is commercial and not in the repo. Usage is never metered.

Source: https://github.com/getwhelk/whelk
Docs: https://getwhelk.com/docs
```

## Reddit: r/LocalLLaMA

Title (limit 300):

```text
Whelk is now open source: native apps and a server for the models you already run
```

Body (limit 40000):

```text
Whelk is a client and a server for your own inference. Point the apps at LM Studio, Ollama, mlx-lm, vLLM, llama.cpp or any OpenAI-compatible server on your LAN or VPN.

- Native apps for iPhone, iPad, Mac, Android, Linux and the terminal. Token streaming, markdown, code highlighting and a reasoning display.
- The apps never download or bundle a model. They talk only to the endpoints you set.
- Whelk Server is optional. It can download a GGUF model you pick, check its SHA-256 and serve it with the llama-server it carries. An engine you installed wins when you set it.
- Work arms a conversation with an agent. Each connector declares its host and asks before each call.
- No telemetry, no analytics, no account.

Whelk Server, the core and libwhelk are Apache-2.0. The apps are source-available under BSL 1.1, free for personal use.

Source: https://github.com/getwhelk/whelk

Issues and pull requests are open.
```

## Reddit: r/selfhosted

Title (limit 300):

```text
Whelk Server is now open source (Apache-2.0): one address for your models, agents and connectors
```

Body (limit 40000):

```text
Whelk Server runs on a machine you own and puts one address in front of the models, agents and connectors you run. It installs from a signed binary or a public container image:

docker pull downloads.getwhelk.com/whelk-server:<version>

- It sends requests to an upstream you run, or serves a GGUF model with the llama-server it carries.
- It syncs history between your devices, end-to-end encrypted, so the server cannot read it.
- Connectors run on the server, declare their hosts and ask before each call.
- By default it writes nothing of a personal session to disk.
- No telemetry, no account, and no Whelk service in the path.

Whelk Server, the core and libwhelk are Apache-2.0. The native apps are source-available under BSL 1.1. Enterprise is a separate paid module, and the community server is the full server without it.

Source: https://github.com/getwhelk/whelk
Docs: https://getwhelk.com/docs/server
```
