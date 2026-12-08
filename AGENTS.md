# AGENTS.md: Whelk

This file holds the rules for each person and each coding agent that works in
this repository. `CONTRIBUTING.md` gives the steps to build, test and open a
pull request.

Whelk is one brand with two lines:

- The infrastructure line is Whelk Server and libwhelk.
- The app line is the native apps. The apps run on the infrastructure line.

Whelk is for people who run their own inference: LM Studio, Ollama, mlx-lm,
vLLM or llama.cpp.

- The apps are clients. They never download, bundle or manage a model. They are
  never a stack or a server manager.
- On Apple and on the Android `play` channel, an app can use the on-device model
  that the operating system supplies.
- Whelk Server can download a model that the user selects and check its SHA-256.
  It serves a GGUF model with the `llama-server` it carries.
- An engine that the operator installed wins when it is set.
- Whelk the company hosts no inference. It ships no model inside a binary.

The apps have two surfaces: **Chat** and **Work**. Work is the surface where an
agent does the task.

GitHub Issues hold the status of each client and each release. This file does
not. To find what ships and when, read the issue.

## Read the area rules before you work in the area

This file holds the rules that each session needs. `docs/agent-rules/` holds the
full rules for each area. Before you change, review or write about an area, read
its file. A rule in an area file binds as much as a rule in this file.

| Read this file                       | Before you                                                                                              |
| ------------------------------------ | ------------------------------------------------------------------------------------------------------- |
| `docs/agent-rules/tenets.md`         | Review work, or change privacy, sync, the network, connectors, egress, licenses, server names or crypto |
| `docs/agent-rules/code.md`           | Change code: architecture, code principles, comments, Swift, stored errors, dependencies                |
| `docs/agent-rules/build-and-test.md` | Build, test, run `scripts/precheck.sh`, or push                                                         |
| `docs/agent-rules/changes.md`        | Open, review or land a pull request, or find the cause of a CI failure                                  |
| `docs/agent-rules/linters.md`        | Say what a gate holds, or review against a gate                                                         |
| `docs/agent-rules/copy.md`           | Write copy, a string that a user sees, a fact, a translation or store text                              |
| `docs/agent-rules/design.md`         | Change UI, color, type, icons, illustrations or site CSS                                                |
| `docs/agent-rules/site.md`           | Change `site/`                                                                                          |
| `docs/agent-rules/releases.md`       | Change versions, release workflows or `scripts/train.py`                                                |
| `docs/agent-rules/issues.md`         | File, label or find an issue, or propose a decision                                                     |

## Core tenets

These tenets are mandatory. Apply them in review of all work. If a tenet and a
code principle do not agree, obey the tenet. Each item is the short rule.
`docs/agent-rules/tenets.md` holds the full rule and its checks.

1. **Privacy.** Whelk has no telemetry, no analytics and no account to run it.
   The app talks only to endpoints that the user configured. The app has no
   sign-in. The account at `account.getwhelk.com` exists only to sell
   Enterprise seats and to issue their licenses. It takes payment for seats
   through a self-serve checkout. It holds no part of the record.
2. **On-device data.** All conversation data stays on the device by default,
   encrypted at rest. Data crosses devices only through the Whelk Server that
   the user runs, opt-in and end-to-end encrypted. It never goes through a Whelk
   service, CloudKit or iCloud. Sync is never a paid feature.
3. **No hardcoded hosts in the client.** The network layer of the client must
   never contain a hardcoded external host. Search the client for URLs before
   each commit. Connectors are the one exception. They run on the server, with a
   declared host, a badge and a permission for each call. Whelk never builds a
   mesh or a coordination server. No relay that Whelk runs carries session
   traffic. Tailscale is a permanent partner.
4. **Local-first.** Cloud APIs (Anthropic, OpenAI) are an opt-in exit with a
   visible badge. The local-first core must not depend on them.
5. **Cross-client parity.** `whelk-core` holds one implementation of shared
   behavior. Shared golden fixtures hold one wire format. A stored value has one
   spelling on all clients. Each feature must be complete on each client (Apple,
   Android, Linux, the Terminal, and Windows when it exists) and on each surface
   where it appears, in the same change. The only exception is a feature that
   is technically impossible on a client. Cost is not a reason, and an issue for
   the second client is not a solution. State a forced difference in the UI,
   and file an issue for it. This is the strictest rule in this file.
6. **No scale-up paywalls.** Whelk never meters use. Enterprise seats are the
   only item that costs money. Do not add a trial, a countdown or an expiry
   that gives access. The one server product is Whelk Server. No flag,
   environment variable or secret in the open binary unlocks Enterprise.
7. **Never write your own cryptography or security boundary.** Use the
   established implementation that people maintain. Pin it. Record the reason in
   the dependency policy.
8. **Whelk is open-core, and the source is public.** The platform has the
   Apache-2.0 license, and the apps have the BSL 1.1 license (ADR-0145).
   Apache-2.0 code never depends on BSL code. The source is public at
   `https://github.com/getwhelk/whelk` (ADR-0193). Copy links that repository
   and no other. Copy must not say that the source opens at launch.
9. **Mobile-first, agent-first, low-touch.** Design each capability
   for the phone first. iPad is not a large iPhone. To arm a conversation with
   an agent is the default action, not a mode. The agent asks for as few
   approvals as its blast radius permits (ADR-0079).

## Architecture and code

Read `ARCHITECTURE.md` before you change WhelkKit. `docs/repo-layout.md` shows
the full repository tree. `docs/agent-rules/code.md` holds the full rules.

- A conversation is an event log that only appends. View state is a fold over
  the events. Never change history. Append.
- `ErrorReason` and each wire value only get new cases. Never rename or remove a
  case. Decode an unknown case to `unknown`. Do not fail.
- A change to the `SessionEvent` wire encoding, the projection fold or the SSE
  frame format must land in Swift, Rust and Kotlin in one change. The three
  suites use the same golden fixtures.
- Make each architecture decision for the long term. Never accept a temporary
  fix that somebody must replace later. If the long-term design needs a
  decision from the maintainer, ask one specific question on the issue that
  waits.
- Choose the simplest implementation that fully meets the current requirement.
  Add no abstraction, configuration or indirection for the future.
- Remove an old path. Do not put a compatibility layer around it. This applies
  to code, never to the record.
- Code has no comments. Only the five kinds of comment that a tool reads stay.
  `docs/agent-rules/code.md` lists them.
- An error that a user sees must be clear and tell the user what to do. Never
  show a raw transport error.
- Commit at each milestone. Use the imperative mood. Keep the subject under 72
  characters. Put the reason in the body.
- Use as few third-party dependencies as possible. Each dependency must have a
  reason in `docs/dependency-policy.md`. Do not make the 7-day minimum release
  age weaker. If no version is old enough, say so in the pull request.

## Build, test and push

`docs/agent-rules/build-and-test.md` holds the commands for each platform, the
launch arguments and the precheck flags.

- `cd WhelkKit && swift test` does not compile `WhelkTests/`. A change to a
  shared type can pass `swift test` and fail in CI.
- Run a clean `xcodebuild build test` before you say that a milestone is done.
  Check the UI in the simulator. Never assume it.
- Turn on the hooks: `git config core.hooksPath .githooks`.
- Run `scripts/precheck.sh` until it is clean before you push.

## Pull requests

`getwhelk/whelk` on GitHub is the origin. Each change lands through a GitHub
pull request. `docs/agent-rules/changes.md` holds the full rules.

1. Do the full work first. One instruction is one pull request. Only a real
   external blocker splits a pull request.
2. Read your own diff as a reviewer, and fix what you find.
3. Run `scripts/precheck.sh` until it is clean.
4. Push the branch to `origin`.
5. Open the pull request with `gh pr create`. Fill in the template. Write
   `Refs #123` for a related issue. Do not write `Closes #123`.
6. Answer each review comment. Fix it, or reply with the reason.
7. A maintainer approves and merges with a squash merge. An agent never merges.

- Work on one branch at a time. Never start a branch from another feature
  branch. Rebase onto `main`. Never merge `main` into a feature branch.
- Do not say "not in this change" for work that the change made. If your diff
  opens a gap, close it.
- Read the CI record (`gh pr checks`, `gh run view --log-failed`) before you
  name the cause of a failure. Quote the line that proves it.
- Never start a release workflow. A maintainer starts it, or a schedule does.
- An outside contributor signs the CLA (`CLA.md`) before a maintainer can merge
  the first pull request.

## Work text: Simplified Technical English

Write all work text in ASD-STE100. Work text is session replies, commit
messages, pull request descriptions, issues, repository docs, `docs/public/`,
`site/docs.html`, the Whelk Server admin UI and the CLI help.

1. Write one idea in one sentence.
2. Keep a procedural sentence to 20 words or fewer. Keep a descriptive sentence
   to 25 words or fewer.
3. Use the active voice. Name the thing that does the action.
4. Use simple tenses. Do not use the continuous tense.
5. Give each word one meaning. Use each word as one part of speech.
6. Use articles. Write "the log", not "log".
7. Do not put more than three nouns together.
8. Keep a paragraph to six sentences or fewer.
9. Write "must" for a requirement. Do not write "should" or "shall".
10. Do not use slang, idiom, metaphor or a figure of speech.

## Voice and copy

The app, the marketing pages, the store text and the release notes use the brand
voice, in ordinary English. Read `docs/agent-rules/copy.md` before you write
them. Use American spelling everywhere. Put no em dash in a string that a user
sees. A change that changes a fact updates `docs/facts.md` and each surface that
states the fact, in the same change.

## Design identity

`docs/agent-rules/design.md` holds the rules. They are mandatory. Apply them in
review of all work. `design/tokens.json` is the one source of color. No file in
`Whelk/` can name a color directly.

## What each platform's linters actually hold

`docs/agent-rules/linters.md` holds the table. Read it before you say that a
gate holds a rule.

## Issues and decisions

GitHub Issues track the work, and the GitHub Project shows the public roadmap.
`docs/agent-rules/issues.md` holds the full rules.

- The roadmap is in GitHub Issues and nowhere else. Never make a local roadmap
  file, a tracker or a list of open work.
- Read the issue and its comments before you start. Comment on the issue to say
  that you take it.
- Do not start an issue with the `blocked` or `needs-triage` label.
- File the work that you find with `gh issue create`. Use the issue forms.
- Report a security problem in private. `SECURITY.md` gives the steps.
- `docs/decisions/` holds the architecture decisions. Read them before you
  propose a change to the architecture or the scope. A recorded decision is
  binding. To overturn it, add a new decision with `supersedes` in a pull
  request. Never edit or delete an accepted decision.
- A document in this repository states what is built, in the present tense.
  Only the issues say when a thing ships.
