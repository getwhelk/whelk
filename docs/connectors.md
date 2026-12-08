# Whelk Connectors — framework design

This document is the counterpart to [`server-api.md`](./server-api.md). It describes
the shared framework that every connector (GitHub, Notion, Google, local files,
…) uses. Because of this framework, each per-service connector is small.

This document describes the design. `whelk-connectors/` implements it. The board
answers which connectors are built and which are still necessary. This file does
not.

## 1. What a connector is

A **connector** gives the model access to an external service (GitHub, Notion,
Google, a local folder, …). It does this as a set of **tools that the model can
call**: `github.list_prs`, `notion.search`, `google_drive.search`. Some
connector tools come over **MCP** (Model Context Protocol), and others are
in-process modules. The Whelk Server **hosts all of them**. For the agent loop,
a connector tool is one more entry in the tool set (§7 of `server-api.md`), next to the `read_file`, `bash` and other tools of
`whelk-tools`. For the user, a connector is a capability that the user turns on
for each conversation. The transcript badges each call of the connector.

A connector is **not** a new transport, a new event model, or an integration on
the phone. It uses the tool and permission protocol of the server and the
`SessionEvent` log without change. The framework does four things: _it hosts MCP
servers on the server, it controls their egress and auth, it advertises their
tools to the loop, and it badges their calls._

## 2. Why server-side, over MCP

- **The server is already the trust boundary.** The server runs the agent loop.
  It holds the model roster (endpoint URL only). It runs tools in the sandbox. A
  connector is one more capability that the server supplies for the phone, with
  the same shape as serving and tools. The phone never talks to
  GitHub/Notion/Google. The phone asks the server, and the tools of the server
  talk to the service.
- **MCP is the industry contract for tools.** GitHub, Notion, Google, Slack and
  other services supply MCP servers, or a community supplies them. With MCP as
  the connector interface, a new service is _config_, not code. The server
  becomes an **MCP client / host**. It starts MCP servers or connects to them, it
  lists their tools, and it forwards `tools/call`.
- **One implementation for every client.** The calls of a connector are usual
  `tool_call_*` `SessionEvent`s. Thus every surface (iOS/iPadOS/macOS, Android,
  Linux and the terminal) shows them natively, with no UI for each connector.
  The only addition is badge metadata (§6).

## 3. Security posture (the anti-checklist)

Connectors touch the network and third-party credentials. Thus they extend the
anti-checklist of the hub (`server-api.md` §3). They do not make it less strict.
These rules are mandatory:

1. **All egress comes from the server, never from the phone.** The network calls
   of a connector start on the server. The phone uses the network only to reach
   the server (over the VPN) and the model endpoints of the user. A connector
   must never make the phone reach a third party. (The phone stays a small client
   with little egress. The tenet 1 reconciliation below gives the remaining
   argument.)
2. **OAuth occurs on the server, not on the phone.** The user completes the auth
   of each connector (OAuth authorization code or device code) on a
   **desktop/hub page**. The page is `http://<hub>/connectors/<id>/auth`, on
   loopback and the VPN, and the bearer controls access to it, as for the other
   routes of the server. The phone sees only the _result_ ("GitHub connected").
   It never sees a token, and it never does the OAuth steps in a browser.
3. **Credentials stay in the OS keychain of the server and never sync.** Tokens
   and refresh tokens are in the OS keychain of the server (macOS Keychain, or
   libsecret on Linux), with the connector id as the key. The server **never**
   writes them to the event log, the transcript, a config file, iCloud, or the
   phone. Tenet 2 stays true: no connector secret leaves the machine.
4. **The safe no-key connectors are on by default; the rest are opt-in.** A fresh
   conversation offers `weather` and `web_fetch`, and `web_search` when the
   operator set a provider, so a question like "what is the weather" is answered
   with no setup. These are first-party, need no key, and declare their hosts.
   Every connector that signs in to a third-party account (GitHub, Notion,
   Google) is off until the user turns it on. On-by-default offers a tool; it
   opens no connection (see the reconciliation with tenet 1 below). The server
   advertises to the model of a conversation only the tools of the connectors
   that are on, and the client turns any of them on or off, per conversation.
   `WHELK_DEFAULT_CONNECTORS` sets the default-on list, and an empty value turns
   the default off.
5. **The transcript badges every connector tool call.** The badge is the same
   visual treatment as the escape hatch for a cloud model. Thus the user always
   sees when a turn reached an external service. **Five entries are the
   deliberate exception:** `local_files`, `forge`, `memory`, `doc_qa` and
   `notebooks` have no badge. Each reaches only the perimeter or a host that the
   operator configured, not a third party. `memory`, `doc_qa` and `notebooks`
   are badged when the embed URL is off the perimeter.
6. **Connector tools with side effects need permission** (`server-api.md` §7). The
   user can approve reads in advance for each connector. A write (open a PR,
   edit a Notion page, send a Gmail) sends a `permission_request` that the user
   answers. The app already shows this card.
7. **Each connector has an egress allowlist.** A connector declares the hosts
   that it can reach, and the server limits it to those hosts. This is defense
   in depth, in addition to the boundary of the MCP server. A GitHub connector
   reaches `api.github.com`, not all of the internet.

   **This is built**. `Connector::egress` returns a `HostPolicy` and
   has no default. Thus every connector gives its answer where the code makes
   it, and a new connector does not compile until it gives an answer. The policy
   denies by default: a connector that declares nothing opens no connection.

   **`mcp` is the exception.** The reason is that the check would be in the
   wrong location, not that the code is missing. That connector opens no
   socket, and the MCP server behind it makes its own calls. Step 8 below sets
   the limits on a server that the user adds.

   Three of the four answers are not a list. The difference between them is
   **who chooses the host**. With `Declared`, this repository chooses.
   With `Configured`, the operator chooses when the operator sets an endpoint.
   The model cannot move that endpoint, so a declaration would add nothing.
   `CallerNamed` is `fetch` and `browse`. Their purpose is a host that the user
   names when the user calls the tool. The permission scope is their limit, and
   it narrows an answer to one host. A declaration for them would have to list
   all of the internet.

   **A proxy controls a subprocess**, because nothing in the process can see the
   connections of a subprocess. `gh` runs with the proxy environment set to an
   `egress_proxy` that starts for that call. The proxy checks the declaration
   before it resolves a host. `browse` has used this mechanism since its
   release, and this design makes it general. A check on one URL also could not
   control a headless browser.

   This design has two costs for an operator. Each cost shows as a failed tool
   call, so this document states both:

   - **The connector refuses a server that is behind its own outbound proxy,
     with a sentence.** Before, `gh` used the `HTTPS_PROXY` of the operator and
     worked. If the connector set `gh` to the Whelk proxy, `gh` would connect
     directly. It would fail ten seconds later at the connect timeout, and
     nothing would name the cause. The correct solution is a `CONNECT` through a
     `CONNECT`, and that is not built. Thus the connector refuses immediately
     and names the variable that it found.
   - **GitHub Enterprise works**, because `GH_HOST` becomes part of the
     declaration when the operator sets it. It is the host of the operator, so
     it is the same class of answer as `Configured`: the model cannot move it.

**Reconciliation with tenet 1 ("zero third-party services, no accounts. The app
talks only to user-configured endpoints").** Connectors reach third-party
services (GitHub, Notion, Google) through OAuth accounts. Those are the two
clauses that tenet 1 names most directly, so this section answers them directly.
The correct framing has the same shape as the cloud escape hatch of tenet 4. A
connector is a **per-conversation, badged escape hatch**. A connector that signs
in to a third-party account is off until the user turns it on, in the same way
that the user selects a cloud model. The safe no-key first-party connectors are
offered by default, because a tool that is offered opens no connection by itself
(b). Three things keep the _core_ of tenet 1 true while the escape hatch exists:

- **(a) The account is on the server, never on the phone.** OAuth completes on
  the server page, and the token is in the server keychain (§3.2/§3.3). The app
  never holds a third-party credential and never opens a third-party connection.
  The phone still "talks only to" the server and the model endpoints of the user.
- **(b) A connector offers a tool; it opens no connection, and every reach is
  per-call opt-in and badged, never ambient.** A reach outside the perimeter
  happens only when the model calls a tool, and that call still goes through the
  permission ladder (§6) and is badged in the transcript (§5). So the _resting_
  state still reaches nothing, even when the safe no-key first-party connectors
  are offered by default: "zero third-party services" is the resting state, and
  the user opts in to each reach and sees it. The connectors that sign in to a
  third-party account stay off until the user turns them on.
- **(c) The server is the machine of the user**, not a Whelk service. When the
  user turns on GitHub, the hub of _the user_ connects to the GitHub account of
  _the user_. No Whelk-operated account, server, or telemetry is in the path.
  The "no accounts" clause of tenet 1 forbids a Whelk account. It does not
  forbid the user's own GitHub login on the user's own machine.

Tenet 1 still forbids three things, and connectors never do them: a reach the
user did not opt in to per call, a reach the user cannot see badged, or a
Whelk-operated account or service in the path. A default-on connector offers a
tool; it reaches a third party only on a call that the user's policy gates and
the transcript badges.

**Reconciliation with tenet 3 ("no hardcoded external host").** Connectors are
the first location where Whelk deliberately ships hardcoded third-party hosts
(`api.github.com`, `api.notion.com`, the endpoints of Google). Thus this section
explains why this does not break tenet 3. Tenet 3 forbids a **hardcoded host in
the core networking layer of the client**. The phone or app must never contain a
server that it secretly calls. That rule keeps "the app talks only to
user-configured endpoints" true. The declared hosts of a connector are different
in each of these ways:

- They are in the **`whelk-connectors` config on the server**, not in the
  networking of the app.
- A connector reaches its host only on a call the user's policy gates, and the
  transcript **badges** it. The safe no-key first-party connectors are offered by
  default; the account connectors are **opt-in** (off until the user turns them
  on).
- The host is **part of the capability that the user selected**. When the user
  turns on "GitHub", the connector must reach GitHub.

They are the allowlist _values_ of `whelk-connectors`, declared and auditable.
They are not a hidden call to a home server. The rule "grep for hardcoded hosts
before every commit" still applies to `whelk-core`, WhelkKit and the app: those
must stay free of hosts. Connector hosts go in the per-connector manifest of
`whelk-connectors` and in no other location.

## 4. Architecture

```
        phone (thin client)                 Whelk Server
  ┌────────────────────────┐        ┌───────────────────────────────┐
  │ enable "GitHub" for     │  HTTP  │ ConnectorRegistry             │
  │ this conversation ──────┼───────▶│  ├─ github (in-process, gh)   │──▶ api.github.com
  │                         │        │  ├─ notion (in-process)       │──▶ api.notion.com
  │ sees: capability badge, │◀───────┤  ├─ MCP host (client)         │
  │ tool_call_* events,     │  SSE   │  ├─ local-files (in-process)  │   (workspace only)
  │ permission cards        │        │  ├─ OAuth-on-hub page         │
  └────────────────────────┘        │  ├─ keychain creds            │
                                     │  └─ egress allowlist / badging│
                                     │  agent loop advertises the    │
                                     │  union of whelk-tools + the   │
                                     │  enabled connectors' tools    │
                                     └───────────────────────────────┘
```

- **`whelk-connectors` (new crate).** It hosts the MCP clients, the connector
  registry, OAuth-on-hub, keychain access, and the egress allowlist. It depends
  on `whelk-core` (the event model), and `whelk-server` uses it. It is separate from
  `whelk-tools`, which stays in the sandbox scope. A connector tool runs on the
  server with network access. It does NOT run inside the per-tool sandbox.
- **Connector shapes.** The sourcing priority of §9 decision 2 gives three
  shapes:
  - **(a) Subprocess MCP server.** This is an official MCP server that the
    server starts over stdio (an MCP client crate, §9.1). In the current build,
    a server that the user brings runs under a `whelk-sandbox` profile with a
    network scope (§9.5). The first-party subprocess, Google Drive, runs under
    the same profile with the network open, because its purpose is to reach the
    service. Its environment is hardened. It carries the one token that the
    server made for it, and never the credentials of
    the OAuth application. The two browser drivers are the exception
    and run with no sandbox (§7, ADR-0060).
  - **(b) In-process API wrapper.** If no trustworthy official MCP server
    exists, the connector is a small module that this project writes against the
    REST API of the service. It has no third-party subprocess, and the code
    enforces the egress limits.
  - **(c) In-process, no network.** This is local-files, against the jailed
    filesystem of `whelk-tools`.

  All three give the same `Tool`-like interface to the loop. Community MCP
  servers are the last choice, and they run in the same way as (a).

- **Tool namespaces.** The server advertises the tools of a connector as
  `<connector_id>.<tool>`. Thus names cannot collide across connectors, and the
  badge layer can find the connector of a call from its prefix.
- **The shape of the agent loop does not change.** `build_tools_json()` becomes
  the union of `whelk-tools` and the tools of the connectors that are on for the
  conversation. When the name of a `tool_call` has a connector prefix, the loop
  sends it to the MCP host instead of `whelk_tools::execute`. All other behavior
  stays the same: permission gates, `spawn_blocking`, and the per-round permit.

## 5. Connector lifecycle & API surface

These are the new hub routes (bearer auth, the same as `server-api.md` §5):

- `GET  /session/<id>/connectors` → the catalog **with the enable state of this
  conversation**. For each connector it gives the id, the display name,
  `badged`, `egress`, `enabled`, and the auth state (`not_required` /
  `needs_setup` / `needs_auth` / `connected` / `error`). `egress` is the
  `HostPolicy` of the connector on the wire: `declared` with its `hosts`,
  `configured`, `caller_named` or `none` (`server-api.md` §5). Each client shows
  the label and the sentence that `whelk_core::connector_egress` holds for that
  value. An unknown value shows nothing, so a client never claims more than the
  server said. The enable state is per conversation, so
  the client reads the catalog in the scope of a session. _(A `GET /connectors`
  route with no session also exists. It gives the catalog and its prices with no
  enable state, and the arm sheet reads it, `server-api.md` §5.)_
- `POST /session/<id>/connectors/<cid>` `{enabled}` → turns this connector on or
  off for that conversation. While the connector is on, the server advertises its
  tools to the turns of the conversation. When the user turns on a connector
  that uses MCP, the server starts its MCP server.

  **Liveness.** An MCP server is a subprocess, and a subprocess can stop during
  a conversation. A connector marks itself unhealthy when a call fails at the
  transport and not in the tool (`Connector::healthy`). The session removes
  unhealthy connectors before it builds the registry for each turn. Thus the
  server stops the advertisement of a crashed server after the call that found
  the crash. It does not offer tools that fail on every turn. The removal also
  clears the live entry. Thus when the user turns the connector on again, the
  server starts a new MCP server and does not find the dead one.

  The enable path also removes unhealthy connectors, in addition to the turn
  build. Without this, a new enable request before the next turn would stop at
  the dead entry and do nothing, with no message. At the same time, the copy of
  the failed call would tell the user to turn the connector on again.

  Only a condition that **structurally** shows that the peer is gone removes the
  connector. These conditions are a closed or unwritable channel, or a task that
  stopped. The connector stays for all other conditions, because in each one the
  server can be healthy:

  - An MCP error in the protocol means that the server refused one call.
  - A timeout can come from a slow tool that is still alive.
  - One unexpected frame can be one response that is out of sequence.

  A connector that stays corrects itself. A server that is really gone shows a
  closed channel on the next call, and the server removes it then. Thus a wrong
  guess costs one failed call. It does not cost a capability that needs a manual
  enable.

- `GET  /connectors/google_drive/picker` → the **Google Picker page** (HTML,
  desktop). This is for Drive only. `drive.file` reaches nothing until the user
  gives files through the Picker. See §5 for the flow and for the location where
  the server records picks.
- `GET  /connectors/<id>/auth/where` → **where** the user connects a connector,
  as JSON. This route **arms nothing**. It claims no flow permit, binds no
  listener, and starts no waiting task. It answers `{ connector_id, auth_path,
must_open_on_hub, redirect_port, ticket_expires_in }`, and `must_open_on_hub` is always true.
  A client or a script asks this route. `whelk connectors auth` calls it and
  prints the location to go to.

  **The difference between this route and the next route is important.** The
  next route arms a flow as a side effect of its answer. Thus a request to it
  from anywhere except a browser on the server costs five minutes. On a
  fixed-port provider, it also costs the port.

  **`auth_path` carries a single-use ticket.** Without a ticket, the next route
  answers 401. The bearer controls access to it, as for every route. A browser
  cannot set an `Authorization` header on a top-level navigation. Thus before
  the ticket existed, no client on any platform could start the flow. The state
  `needs_auth` had no exit, while every client told the user to sign in on the
  server.

  The ticket is the mechanism of the Picker, used again and not made again. One
  use spends it, and it expires after `TICKET_TTL_SECONDS`. Its scope is one
  connector **and one purpose**. Thus a Picker ticket cannot open an
  authorization page, and an auth ticket cannot post picks. The ticket is in the
  query string, and that is the cost: a query parameter goes into the browser
  history and into all proxy logs. The ticket permits only the start of a flow
  that the screen of the server already offers to any person at it. It reaches
  no other route, no session, and no part of the record.

  The route still cannot give back the authorize URL of the provider. This is a
  decision, not an omission. The redirect goes to loopback on the server, so a
  URL that a person opens on a different device reaches a callback with no
  listener. The next route also makes a new PKCE verifier for each flow and moves
  it into the waiting task, so the verifier would also be lost. A flow that
  cannot complete is worse than a flow that cannot start.

- `GET  /connectors/<id>/auth` → the **server-side OAuth page** (HTML, desktop).
  The phone opens this URL on the server, or the user opens it on the screen of
  the server. The phone never handles the token. On success, the connector
  changes to `connected`, and the server writes its keychain entry. The redirect
  target is a loopback listener on the server. Google-style providers accept any
  loopback port (RFC 8252), so the server binds an ephemeral port. **Notion
  requires an exact match of the registered redirect URI, with the port.** For
  such a provider, the operator sets `WHELK_OAUTH_<ID>_REDIRECT_PORT`
  to the registered port (`http://127.0.0.1:<port>/callback`), and the server
  binds that fixed port.

  **A request to this route arms the flow.** Before the route answers, it
  claims an auth-flow permit, binds that listener, and starts a task that waits
  for the callback. Only a browser on the server must reach this route. All
  other callers must ask `/auth/where`.

- `POST /connectors/<id>/disconnect` → **revokes the credential at the provider
  first, then** deletes the stored token on the server (the keychain entry).
  The revocation runs first, while the server still has the token.

  The two OAuth providers use two different protocols. Thus `ProviderConfig`
  carries a `revocation` endpoint and the style that the endpoint expects:

  - Google uses **RFC 7009** (a form POST). It prefers the refresh token,
    because that token ends the whole grant.
  - Notion takes a JSON `{"token"}` POST with **HTTP Basic** client auth.

  Every secret goes on stdin as a curl config file. Thus no token or client
  secret ever shows in `argv`.

  Revocation is **best-effort and never fatal**. A provider with no revocation
  endpoint, a refusal, or a network that is down must not leave the token on the
  hub. Thus the local delete runs in all cases. The response tells which result
  occurred:

  ```json
  { "id": "notion", "auth": "needs_auth", "revocation": "revoked" }
  ```

  `revocation` is `revoked` (the token is dead at the provider), `unsupported`
  (nothing to revoke, or the provider publishes no endpoint), or `failed`. A
  `failed` response carries a `revocation_error` that names the reason. A
  `failed` disconnect means that the server deleted the token, but the token can
  still be live. In that case, the user must also revoke it in the settings of
  the provider.

### The access grant

A connector that signs in (GitHub, Notion and Google Drive) has a grant:
`read` or `write`. The catalog routes report it as `access`. A connector with
no sign-in has no `access` field.

- `POST /connectors/<id>/access` `{ "access": "read" }` sets the grant. Only
  the operator can set it. The server keeps each grant in
  `~/.whelk/connector-grants.json`. A connector with no saved grant is `write`.
- Under `read`, the server does not offer a write tool to the model. A write
  tool is a tool that needs permission. An MCP tool needs permission unless its
  server marks it `readOnlyHint: true`.
- Under `read`, the registry also refuses a write call that arrives by name, on
  a session turn and on the gateway.
- If the grants file does not read, each connector that signs in is `read`
  until the operator removes the file. A broken file never gives more access.

**The server enforces the grant. The provider token does not.** No provider in
the catalog can narrow its token to reads at sign-in:

- GitHub signs in through the operator's `gh` login. A classic `repo` scope
  always writes.
- Notion sends no scopes in OAuth. The capabilities of the integration decide
  what the token can do.
- Google Drive asks only for `drive.file`, which has no read-only form.
  `drive.readonly` is a restricted scope that needs Google's security review.

Each client says this beside the choice: the token from the service can still
write.

### Google Drive scope

The Drive scope is deliberately **`drive.file`**, not `drive.readonly` or full
`drive`. Under the OAuth review of Google, the broad Drive scopes are
"sensitive/restricted". A distributed app with a Whelk-registered client would
need Google verification. It would also possibly need a CASA security
assessment, again each year.

`drive.file` gives access only to the files that the user picks, and its review
is much lighter. A wider scope later is one string in `oauth::provider` **plus
that review**. The review is the real cost. Thus a test pins the scope, so that
it cannot change by accident.

**The Picker attach flow.** `drive.file` reaches only the files that the app
made or that the user gave through the **Google Picker**. `files.list` returns
nothing under this scope. Thus without the Picker, the connector authenticates
correctly and then finds an empty Drive.

The Picker runs on the **hub**, with the same posture as OAuth-on-hub. The
server serves the page, and the bearer controls access to it, as for every other
route. The user opens the page on the screen of the server. The phone never
holds a Google credential and never talks to Google. Thus tenet 1 does not
change: the only endpoint that the app contacts is still the server that the
user configured.

- `GET  /connectors/google_drive/picker` → the Picker page. It needs
  `WHELK_GOOGLE_PICKER_API_KEY` (a browser API key) and
  `WHELK_GOOGLE_PICKER_APP_ID` (the Cloud project number). If only one is set,
  the server treats the Picker as not configured. The alternative is an empty
  chooser and a console error that nobody sees. The server serves the page with
  `no-store`, because the page carries a live access token. That token must not
  stay in a browser cache after the flow.
- `POST /connectors/google_drive/picked` → when the user picks, the page posts
  `{files:[{id,name,mimeType}]}` back. The response tells how many files the
  server **stored**, not how many the page sent. If the user picks the same file
  again, the server updates its entry and does not add a second entry. Two rows
  for one file would look like two grants.

  This route accepts a **single-use pick ticket** in place of the server
  bearer. A browser page can call back only with a credential in its
  document, and the server bearer is the wrong credential for that location. The
  bearer controls every route. Also, this page loads the `api.js` of Google,
  which runs first and could redefine `fetch` to read the header. Thus the page
  carries a **single-use pick ticket**. Its scope is one connector, it expires
  in ten minutes, and it permits exactly one recorded pick. Use of the ticket
  consumes it. All other routes on the server still require the bearer,
  `GET .../picked` included.

- `GET  /connectors/google_drive/picked` → the files that the user gave until
  now.

**Where the grant actually lives, and why the server's record is not it.** When
the user picks a file, Google gives the OAuth client of the server access to
that file. That grant stays at Google. A later `files.get` from a connector would
use it, but only when a connector that reads the token exists. (Note: the
current subprocess does not read it, and the server refuses to turn it on with
that sentence.) Thus the record on the server is bookkeeping, not authorization.
It is the list that a user reads to answer "what have I shared?". Two
deliberate results follow:

- The record can fail, and no access is lost. The route tells which result
  occurred, so the page can show the truth.
- When the server forgets an entry, it does **not** revoke anything. The user
  ends a grant in the Drive sharing settings of the user.

The record is a plain JSON file (`WHELK_PICKED_FILES_PATH`, default
`$HOME/.whelk/picked-files.json`). It is not in the keychain, because a file id
is not a secret. It is not in the event log, because a Drive grant is a fact of
the server that continues after any one conversation.

The phone does four things. It lists connectors. It turns them on or off for
each conversation. It sends the user to the server auth page when a connector
needs it. For the memory connector, it lists the stored memories and forgets
any one of them.

The memory management surface is server-side. The client reads and forgets
through two admin routes:

- `GET /admin/connectors/memory/entries` returns each memory, newest first,
  with its `id`, `text`, `tags`, optional `parent_id` and `created_at`.
- `DELETE /admin/connectors/memory/entries/{id}` forgets the memory and every
  memory derived from it, and returns the `removed` ids.

A memory carries a `parent_id` when the agent derived it from another memory.
`forget` removes the whole subtree, so a derived fact never outlives its source.
The store is the per-device JSONL that the memory connector already keeps
(`WHELK_MEMORY_PATH`); an entry from an older build has no `parent_id` and reads
as a root.

## 6. Badging + native rendering (the one wire change)

The transcript must show the source of each connector tool call. The minimal
change that keeps wire parity follows the wire rule of `ARCHITECTURE.md` §8 and
CLAUDE.md: an additive change lands on Swift, Rust and Kotlin, with the same
golden fixtures.

- Add an **optional** `source` to `ToolCallStart`:
  `source: Option<ToolSource>` where `ToolSource { connector_id: String,
badged: bool }`. If it is absent, the call is a local `whelk-tools` call. That is
  the current behavior, and it stays backward-compatible. If it is present, the
  client shows the name of the connector and the escape-hatch badge. The
  exception is `badged: false`, which is local-files.
- **Why the log stores `badged` and the client does not derive it at render.**
  The event log is the durable, permanent record of _what actually happened_. It
  is the append-only, replay-stable event log of `ARCHITECTURE.md` §1 / decision 10. The server captures `badged` when it emits the event. Thus the transcript
  shows how the server treated a call **at that time**. Connector config can
  change or be deleted, and the record does not depend on it. If the client
  derived the badge from `connector_id` at render, the badge of an old turn
  would depend on the _current_ config. If a user turned off or changed a
  connector, old turns would show the wrong badge. If the connector was deleted,
  old turns would have no source. The stored bool keeps the log
  self-describing and replay-stable, and that is the purpose of an append-only
  log. (The log also stores `connector_id`, for the name and icon. It stores
  `badged` so that no client rebuilds the escape-hatch treatment from state that
  can change.)
- The change adds no new event _type_. It uses `tool_call_start/update/end`
  again. The projection fold records `source` on the view state of the tool
  call. Every client shows the badge from it, with no code for each connector.
- This is the one additive `SessionEvent` change that the framework needs. It
  must ship with the same golden fixtures on Swift, Rust and Kotlin
  (`WhelkKit/Tests/WhelkKitTests/Fixtures/wire/samples.jsonl`).

## 7. The launch connectors (built on this framework)

When §1 to §6 exist, each connector is a small row:

- **GitHub** (badged): PRs, issues, reviews, and CI status. It runs in-process
  and uses the `gh` login of the operator. It has no MCP server and no
  OAuth-on-hub. Its egress is `api.github.com`, plus `GH_HOST` for GitHub
  Enterprise.
- **Notion** (badged): pages, databases, and search. It runs in the server and
  needs no Node and no MCP server, with OAuth-on-hub. It reads the access token
  from the keychain. Its tools are `search`, `read_page`, `database_query`,
  `create_page` and `append`. The read tools are free. The two write tools,
  `create_page` and `append`, ask before each call. The connector's read and
  write grant controls whether the write tools appear: a read only grant hides
  them. Its egress is `api.notion.com`.
- **Google Drive** (badged): reads first, with OAuth-on-hub and the Picker. The
  MCP server that it starts now is deprecated and never reads the token that it
  gets. Thus this connector does not work from end to end until a
  replacement exists.
- **Google Workspace** (badged): Gmail, Calendar and Docs, with OAuth-on-hub
. It runs in the server and needs no Node and no MCP server. It reads
  the access token from the keychain and refreshes it when it is near expiry.
  Its tools are `gmail_read`, `gmail_send`, `calendar_list`,
  `calendar_create_event` and `docs_read`. The read tools are free. The two
  write tools, `gmail_send` and `calendar_create_event`, ask before each call.
  The connector's read and write grant controls whether the write tools appear
: a read only grant hides them. Its egress is the three Google API
  hosts: `gmail.googleapis.com`, `www.googleapis.com` and `docs.googleapis.com`.
- **Local files** (**unbadged**): access to a folder in the perimeter,
  **read-only** (`read_file`, `list_dir`, `grep`, `glob`). Writes use the gated tools of
  the session. It runs in-process behind the path jail, with no OAuth and no
  external egress. It is the deliberate case with no badge, because it is the
  machine of the user.

The sequence (GitHub → local files → Notion → Google) is the "Connectors/MCP
launch set" row.

### The browser drivers (ADR-0057, ADR-0060)

Two catalog connectors drive a real browser on the server's machine. Each uses
the MCP server of the browser vendor. Neither connector takes a token.

- **Chrome (DevTools)** starts `chrome-devtools-mcp`, pinned to one version.
  It starts with `--no-usage-statistics` and `--no-performance-crux`. It also
  starts with `CHROME_DEVTOOLS_MCP_NO_USAGE_STATISTICS` and
  `CHROME_DEVTOOLS_MCP_NO_UPDATE_CHECKS` set. Without these settings, the
  package sends usage data to Google. It also sends trace URLs to the CrUX API
  and asks the npm registry for a newer version. The driver also starts with
  `--redact-network-headers`. Thus a free read of a network request does not
  give the model a cookie or an authorization header. The driver starts its own
  Chrome with its own profile. It does not use the everyday profile of the
  person. On Linux, the driver starts a Chrome with a window. Thus a server with
  no display fails at the first browser call.
- **Safari** starts `/usr/bin/safaridriver --mcp`. It drives the Safari session
  of the person. On a server that is not a Mac, the server refuses to enable
  it. The refusal is a sentence that says this.

**These two drivers run outside `whelk-sandbox`.** A browser driver must start
or control a browser, and the sandbox denies that. This is the one brought
subprocess that Whelk does not confine at the OS level (ADR-0060). The arming
ladder is the limit instead:

- A tool that only reads is a free card. The two lists are
  `CHROME_DEVTOOLS_FREE_TOOLS` and `SAFARI_FREE_TOOLS` in
  `whelk-server/src/connectors.rs`. Each tool that is not on a list is armed. Thus
  a new tool in a later server version is armed until a person reads it and
  adds it to a list.
- A call whose arguments name a file is armed on every rung, reads included.
  Such an argument is a key that ends in `path` or `paths` in any case, for
  example `filePath` or `savePath`. The Safari driver is not confined. Without
  this rule, a read that saves its output can write to any location that the
  server's user can write to. chrome-devtools-mcp 1.9.0 writes only to the
  temporary directory. The card asks for it all the same.
- The browser drivers do not take the `readOnlyHint` of the MCP server. Each
  other MCP server does: a tool that it marks `readOnlyHint: true` is a free
  read on every rung but `every_action`.
- **An armed browser call asks each time.** Its card offers no "Allow for this
  session", and an earlier answer never applies to it. The same rule applies to
  each call that names a file. A navigation can go back or reload with no URL.
  It can also carry a script to run on the page. Thus no host answer can limit
  it. A click or a keystroke names no site, and a free tab switch can move it to
  a different site. The card still shows the host that a navigation names.
- The server does not check a navigation against loopback, private ranges or the
  metadata address, as it does for `fetch`. The card is the only limit, and it
  asks each time.
- The environment is an allowlist: `PATH`, `HOME`, `TMPDIR`, the locale, the
  user and the display variables. No other variable from the server's
  environment gets to an unconfined driver.
- The personal MCP gateway (§10) refuses the two drivers and shows a warning at
  start. A gateway call has no person to answer a permission card. Thus the
  ladder that limits these two drivers cannot operate there.

### The everyday tools

Most entries in the catalog above are for business work. People ask a daily
assistant about the weather much more frequently than they ask it to open a
pull request. Two connectors close the most-used part of that gap. The provider
policy sets the design of each one, not the easiest path.

- **Weather** (badged): `forecast` and `find_place`, through Open-Meteo.
  Open-Meteo needs **no account and no key** for non-commercial use. Thus there
  is no credential to hold, and an operator has nothing to configure. To enable
  the connector is the full setup. The connector has two hardcoded hosts,
  `api.open-meteo.com` and `geocoding-api.open-meteo.com`. This is the declared
  exception that §3 names, and the connector is held to these two hosts only.
  Before curl runs, `get` asks the policy for the host. Then it resolves the
  host and checks the address with `egress_guard::validated_addr`. Then it pins
  curl with `--resolve`. Thus nothing resolves the host again between the check
  and the connection. This is the in-process design of `fetch`, not the proxy
  of `gh`. The reason is that each call has one connection, and this code makes
  its URL. The §3.7 rule applies to this connector as to all others: a
  declaration is not a control until a component asks it. `find_place` is not
  a second feature. It is the first half of the forecast feature: a person asks
  about a place, and a forecast API takes coordinates.
- **News** (badged): `headlines`, from the feeds that an operator lists in
  `WHELK_FEEDS`. **It is a feed reader, not a news service.** Thus it needs no
  provider decision. To choose a news source, this repository must ship a host
  that it chose for a different person, and it must usually hold a key. The
  connector has no hardcoded host, so its egress policy is `Configured`. A hub
  with no configuration tells the operator what to set. It does not connect to
  a default that no person chose. The connector **does not follow redirects**,
  for the same reason as `fetch`. The operator chose the host of the feed. The
  operator did not choose a `302` to loopback or to a cloud metadata address.
  If a feed moves, the operator must change the configuration.

- **MCP servers you bring** (badged, `Configured`): each tool that a server
  advertises, for each server that an operator names in `WHELK_MCP_SERVERS` as
  `id=endpoint` pairs. The server sends a call on as an MCP `tools/call`. The
  pool that the first-party MCP connectors use also limits and replaces a slow
  or failed server.

  **The operator reviews each tool of these servers** (§11). A tool that the
  server did not have at the upgrade starts off.

  **These servers are available on the gateway only, and nowhere else.** A
  brought server is not a `catalog()` entry. Thus `registry_for` never builds
  one, and a person cannot enable it for each conversation. Its tools get to an
  agent that uses the gateway of this server. They do not get to a Chat or Work
  turn. The server also needs `WHELK_GATEWAY_ENABLED=1`, because the gateway is
  off by default. The endpoint list alone does nothing.

  **The app lists these servers and cannot change them**.
  `GET /connectors/brought` reports these items for each server: the id, the
  host for a remote server, the program for a stdio server, and the unverified
  tier. It also reports whether the gateway is on. The list is read-only. To
  add a server, an operator must set these variables. No route writes hub
  configuration.

  The app **lists** a brought server and never **offers** it as a toggle. The
  brought servers are a section that is separate from the catalog. The screen
  says that such a server gets to an agent through the gateway, not through the
  conversation on the screen.

  **The policy is `Configured`, not `Declared`, and this difference makes it
  usable.** `Declared` means that this repository chose the host. Here, the
  operator chose it. `Declared` also has the rule that refuses private and
  loopback addresses. That rule is correct for a host that a _model_ named. It
  is not correct for a host that an operator configured. An MCP server on the
  operator's own machine is the usual case. That rule refuses the setup that
  most people have, and it claims to protect them from a host that they chose.

  **An operator endpoint still passes a narrower guard.** `operator_addrs`
  allows loopback, the private LAN ranges, CGNAT (the tailnet range) and ULA. It
  refuses the cloud-metadata addresses (`169.254.169.254`, `100.100.100.200`,
  `192.0.0.192`, `fd00:ec2::254`, `fd20:ce::254`), link-local and the
  unroutable ranges. It resolves each hostname, `.internal` and `.ts.net`
  names included. The reason is that `metadata.google.internal` is the metadata
  address under a trusted suffix. If the guard refuses one answer, it refuses
  the endpoint. The connection goes only to the addresses that the guard
  checked, so a second DNS answer cannot move it. `feeds`, `web_search`,
  `memory`, `doc_qa` and `notebooks` give curl the same pin with `--resolve`.
  They also pass `-q` and `--noproxy '*'`, so a `~/.curlrc` or a proxy
  variable cannot send the connection on a different route. If a hub can
  connect to a configured endpoint only through a proxy, it cannot use that
  endpoint.

  The endpoint still cannot move. The connector connects to the host in the
  endpoint and refuses all other hosts. **This includes a session URL that the
  server itself supplies.** Without this rule, a remote server can redirect a
  connector to a location that no person configured. The connect, the TLS and
  the response head each have a timeout. The connector refuses a non-streaming
  answer that is larger than four megabytes. It does not truncate the answer,
  because half of a JSON-RPC message is worse than no message.

  **The guard does not limit what the server does with the data it gets.** No
  person here reviewed this server. For this reason, its tools are badged, as
  is each other connection to a third party.

  The server also names its own tools, and `permission_scope::scope_for`
  matches on the bare name. Today this has no effect on this path. Only the
  session turn calls `scope_for`, and §10 records that gateway `tools/call`s
  run without per-call permission prompts. This document records it because a
  brought server can carry its chosen name into a path that reads names at a
  later time. The one possible collision was a connector `*.search` against the
  workspace file-search tool. That collision is closed: the file-search tool is
  now `grep`, so a bare `search` gets only the empty repo arm.

- **Stdio MCP servers you bring** (badged, `None`): each tool that a server
  advertises, for each server named in `WHELK_MCP_STDIO_SERVERS`. The entries
  are `id=command and its args` pairs, with commas between them. Each entry is a
  program on the server's own machine, not an address. The server starts it
  over stdio and puts it in the pool, the same as the remote kind.

  **These servers are available on the gateway only**, and they need
  `WHELK_GATEWAY_ENABLED=1`. The reasons and the results are the same as for
  the remote servers above.

  The server splits the command at whitespace. Thus an argument cannot contain a
  space or a comma. A quoting language here would be a second command
  interpreter. If you need one, point the entry at a script.

  **The server refuses an id that is already in use, and names it.** This
  applies to the id of a first-party connector, to the id of a connector already
  on this gateway, and to an id that occurs two times in this variable. When two
  connectors have the same id, the registry keeps the first one. The second
  connector then advertises its tools under the same prefix. But dispatch,
  badging and the permission answer all go to the first connector. In a release
  build, no check finds this error.

  An id can contain only letters, digits, underscore and hyphen. A dot breaks
  the tool names. The server advertises each tool as `<id>.<tool>` and routes a
  call back by a split at the first dot. Thus `my.notes` lists a tool that no
  agent can call.

  **The server limits the start of the program.** The server stops the process
  when it drops it. The handshake has the same thirty seconds as the
  first-party MCP start. The reason is that the gateway holds a gate for each id
  across that wait. Without a time limit, one incorrect entry stops all later
  requests. With the limit, only that entry fails, and the connectors that
  operate correctly continue.

  **`None` is still the egress answer of the connector, and it is still
  correct:** the connector opens no Whelk socket. The change is that the
  subprocess now has a limit. **A brought stdio server runs inside the OS
  sandbox**: Seatbelt on macOS, and Landlock with seccomp on Linux. **The
  sandbox denies its network egress by default.**

  `egress_proxy` holds `gh`, but it does not do this, and it cannot. It sets
  proxy variables. Thus it limits a program that obeys them. It does not limit a
  program that opens a raw socket, and it gives no warning. For a binary that
  this repository did not choose, that control looks real and is not. The
  sandbox is the limit that holds, whatever the program tries, because the
  kernel refuses the syscall.

  **The operator opens egress for each server by name**, in
  `WHELK_MCP_STDIO_NETWORK`. This variable is a comma-separated list of the ids
  that can connect to the network. Many MCP servers exist only to connect to a
  service. Thus a deny for all servers would break most of them. When the
  operator names a server, the operator selects which server gets the network.

  **Egress is on or off, and there is no host allowlist on purpose.** seccomp
  filters syscalls and cannot read the address of a `connect`. Seatbelt matches
  literal addresses, not the names that a program resolves. A list of hosts for
  each server is the same fault as `egress_proxy` here: a control that looks
  real and is not. The kernel can hold on or off, so the server offers on or
  off.

  **The sandbox limits the filesystem whether egress is open or not.** The
  program can write to the workspace. It cannot read the real home directory of
  the user. It can run only binaries on the allowlist. When the operator opens
  egress, only egress opens.

  **The server finds the program on its own `PATH`.** Thus it finds a server
  that the operator installed with Homebrew or nvm. This does not make the
  sandbox wider. The operator named this program, and the kernel gates the
  resolved binary, not a search path. If this hub cannot find a program, it
  **refuses it by name**. It does not start the program outside the sandbox.

  **The sandbox owns `PATH`, `HOME`, `TMPDIR`, `LANG`, `DEVELOPER_DIR` and
  `SDKROOT`.** `PATH` is the system directories. `HOME` and `TMPDIR` are the
  workspace. A caller cannot change them. The sandbox applies the caller's
  environment after its own, and it skips those six names. Thus a server that
  looks for a configuration file in the operator's home directory does not find
  one. That is the cost of the boundary, not a bug in it.

  **The program gets the environment of this server, without the variables that
  a child process must never hold.** The removed variables are these:

  - `WHELK_SERVER_TOKEN`, `WHELK_DAEMON_TOKEN` and `WHELK_PUSH_RELAY_TOKEN`,
    because a token gives full access to the gateway.
  - Each `WHELK_UPSTREAM_*` variable, because these carry the cloud provider
    keys of the operator.
  - Each `WHELK_OAUTH_*` variable, because these carry the credentials of the
    OAuth applications.
  - `WHELK_GOOGLE_PICKER_API_KEY` and `WHELK_GOOGLE_PICKER_APP_ID`.
  - `WHELK_MCP_SERVERS`, `WHELK_MCP_STDIO_SERVERS` and `WHELK_SERVER_MCP_SERVERS`,
    because these carry the arguments of other servers. `docs/server-api.md` says
    that an operator passes a token in these arguments.
  - `WHELK_MCP_MANIFESTS`, because it points to the files that carry the same
    data for each installed plugin.

  The program gets all other variables. Thus a brought server can see a
  variable that the operator set for a different purpose.

  **This list is more important now than before.** Before the sandbox, a brought
  server had the network and the keys. Now the sandbox denies egress by
  default. Thus `WHELK_MCP_STDIO_NETWORK` is the single switch that gives one
  program both. An operator who reads "denies the network unless you opened it"
  must not find later that the switch also gave a cloud key to the program.

  The trust boundary is thus clear: **an operator brings a program and runs it
  on the operator's own machine, by the operator's own choice, inside a sandbox
  that denies the network unless the operator opened it.** Its tools are badged
  because they connect to items outside this process.

- **Signed plugin manifests you install** (badged, remote or stdio): a plugin
  is a signed manifest that declares a connector. The manifest declares the
  transport, the tools and a signing tier. `WHELK_MCP_MANIFESTS` is a list of
  manifest file paths, with commas or newlines between them. The server
  verifies each manifest before it installs it. It uses the trusted signing
  keys in `WHELK_PLUGIN_ROOTS`, a list of base64url public keys with commas or
  colons between them. The server refuses a manifest by name and does not
  install it if one of these conditions is true:

  - The manifest does not decode.
  - The manifest declares a version that this hub does not know.
  - The signature check fails.

  A verified manifest has one of three tiers: `unsigned`, `community` or
  `verified`. The badge of the tool call carries the tier to the transcript.

  **A manifest installs into each session, not into the gateway.** Thus it
  needs no `WHELK_GATEWAY_ENABLED`, and its tools get to the session's own model,
  not to `POST /mcp`. The install runs one time when the session's worker
  starts, under the session's connect lock. The full install has the same
  thirty-second limit as a single MCP handshake. Thus a plugin whose server is
  down delays the first turn one time. It does not keep the session creation
  open.

  **The id rules are the same as for brought servers.** An id can contain only
  letters, digits, underscore and hyphen. It cannot be the id of a first-party
  connector, and it cannot occur two times. The server refuses an id with a dot
  by name, for the same reason as for a brought server: the server routes tool
  names by a split at the first dot.

  **The manifest declares the hosts, and the proxy enforces them.** A stdio
  plugin runs in the same sandbox as a brought stdio server. The manifest
  declares its egress hosts. Whelk Server starts the userspace CONNECT egress
  proxy with that host list and gives the sandbox the proxy address. The
  subprocess reaches a host only through the proxy, and the proxy refuses a host
  the manifest did not declare. The sandbox network filter stays binary: it is
  on or off, because seccomp and Seatbelt cannot match a resolved name. A
  manifest with `no_host` egress opens no proxy and keeps the network off.

  **The operator keeps a second switch over the manifest.**
  `WHELK_MCP_STDIO_NETWORK` is an operator override that layers over the
  manifest. The operator can deny all network for a plugin, whatever the
  manifest declares. The effective egress is the manifest declaration and the
  operator allowance together: the plugin reaches a host only when the manifest
  declares it and the operator allows the plugin. `GET /connectors/brought`
  reports the installed manifests, read-only, each with its tier, placement and
  egress.

  **A container plugin runs a pinned image, and the proxy enforces its
  egress.** A manifest with `container` placement names a container image in its
  runtime. Whelk Server runs the image on Apple Container on macOS, and on Docker
  or Podman elsewhere; it prefers Apple Container on a Mac. Where no runtime is
  present, the container tier is off, and the server runs the other tiers only.
  The server pulls the image, then runs it with no network by default. When the
  manifest declares egress and the operator allows the plugin, the container
  reaches a declared host only through the CONNECT egress proxy, which admits the
  declared hosts and refuses loopback, private ranges and the metadata address.
  The route to the proxy differs by runtime, because the enforcement is the same:

  - On Docker or Podman the proxy runs on the host, and the container reaches it
    through the host gateway.
  - On Apple Container the guest cannot reach a host service, so the server runs
    the proxy as a sidecar container: a tiny `whelk-egress-proxy` image (the same
    `egress_proxy` boundary, std-only, in its own `whelk-egress` crate) that sits
    on both the internet and an internal link network with the plugin. The plugin
    joins the link network only, with no route out except the sidecar. The server
    tears the sidecar and the link network down with the plugin.
  - A release builds the `whelk-egress-proxy` image for the Linux guest and ships
    it beside the server as an OCI tar at `whelk-egress/whelk-egress-proxy.tar`.
    The server loads the tar on the first plugin that declares egress, so it needs
    no registry. `WHELK_EGRESS_SIDECAR_IMAGE` names a different image when the
    operator sets it.

  The server starts a container plugin on its first use, not at first boot. A
  `shared` plugin runs one instance for the whole server. A `per_session` plugin
  runs one instance for the session. A start that does not finish, or a reach
  that fails, ends with a clear sentence, not a hang.

  **A team shares the file as the definition.**
  `whelk plugin check <file>` reads a manifest in the same way as
  `plugin_install.rs`. It prints what the manifest declares and the tier at
  which it would install. It refuses by name each item that a server would
  refuse. `whelk plugin sign <file> --key <path>` signs the manifest with an
  Ed25519 seed. It reads the seed from a file, never from an argument. It
  prints the public key that an operator lists in `WHELK_PLUGIN_ROOTS` to
  install the manifest as `verified`. The signing code is in
  `whelk-core/src/plugin.rs`, next to the verification code. Thus the
  fingerprint that a signer covers and the fingerprint that a server checks
  cannot become different.

- **Exchange rates** (badged, `Declared`): `exchange_rate`, through
  Frankfurter. Frankfurter supplies daily reference rates from 84 central banks
  and needs no account and no key. The connector is held to its host in the same
  way as the weather connector.

  **The connector gives currency rates only, and it has no equities on
  purpose.** Each equity source that is good enough to quote needs a key and a
  contract. To ship one, this repository must choose whose prices a person sees
  and hold a credential to get them. That is a provider decision. When a person
  makes that decision, the design is the one that `news` uses: an endpoint that
  the operator configures, with `Configured` egress.

  The answer includes the **date** of the rates. These are daily reference
  rates, not a live market, and a number alone hides that.

- **Places** (badged, `Declared`): `find_place`. **It is the geocoder of the
  weather connector under a second catalog entry**, not a second
  implementation. A person who looks for a place lookup does not think to open
  Weather. Thus the server offers the same tool where the person looks for it.

  Tools advertise as `<connector_id>.<tool>`. Thus `places.find_place` and
  `weather.find_place` are different names, and neither hides the other. The
  unique-id rule of the registry applies to the connector id, and these are two
  ids.

  **The entry declares one host and offers one tool, and the two facts are
  connected.** The shared `get` gets the policy of the calling entry. It does
  not read the policy of the weather connector. Thus the server checks a
  `places` call against the one host that this entry declares, although the code
  below it is shared. `call` also answers `UnknownTool` for each tool other than
  `find_place`. Tests hold both facts. One test sends a forecast through the
  `places` policy, and the policy refuses it before curl runs. One test fails
  without the guard.

  The second entry has these costs. This document states them because a person
  will find them:

  - **A person answers the same card two times.** The two entries have separate
    toggles. To enable one does not enable the other. An approval for
    `weather.find_place` does not apply to `places.find_place`, because
    `scope_for` keys a call on the full prefixed name.
  - **A model sees two tools that it cannot tell apart.** When both entries are
    on, `advertised_tools` carries `weather.find_place` and `places.find_place`
    with the same description and the same schema. The reason is that this
    entry filters the list of the weather connector. The text does not say which
    tool to select. A model usually calls both tools of such a duplicate.
  - **The shared description names a tool that is not always present.** It ends
    "before asking for a forecast". A conversation with `places` on and
    `weather` off has no forecast tool.

  The last two costs are accepted on purpose. One description prevents a
  difference between the two entries. A single implementation exists to prevent
  that fault. That value is larger than the cost of the ambiguity.

**What a weather call discloses**: a service with no key is still a service. A
forecast sends a latitude and a longitude. A place lookup sends the search
text. The server sends both, not a phone, so the address of the person is not
in the request. The server sends nothing else: no identifier, no key, and no
header that names Whelk. But a third party still learns that a person behind
this server asked about a place. The badge shows this.

The RSS reader is a **scanner, not an XML parser**. The `parse_feed` code
states its limits. If the reader reads a feed incorrectly, the result is an
incorrect headline. A person sees it and reports it. Thus it is not in the class
that tenet 7 keeps for faults that nobody sees.

## 8. How the Whelk app drives it

- A **Connectors** section, in Settings and as a toggle for each conversation
  in the arm / conversation-settings sheet. It gets its list from
  `GET /session/<id>/connectors`. It lets a person enable or disable each
  connector for each conversation. A "Sign in on the server" control opens the
  server auth page with a deep link. The phone never sees the token.
- Connector tool calls show through the **existing** `tool_call_*` UI, plus the
  badge from `ToolSource` (§6). There are no new views.
- Permission cards for connector writes use `PermissionBanner` without change.
- Native rendering and badging operate on each client, because all of it is
  `SessionEvent`s.

## 9. Resolved decisions (Duncan)

1. **MCP host: use an existing Rust MCP client crate.** Do not use the
   hand-written client that the draft recommended. The crate is a dependency in
   `whelk-connectors`, and it is the first large one. CLAUDE.md's table
   justifies it, as it does swift-nio-ssh. It is scoped to the connectors crate,
   so it never touches `whelk-core` or the app. The crate is `rmcp`. It
   supports the stdio transport and the streamable HTTP transport for remote
   MCP servers (`remote_mcp.rs`).
2. **MCP server source priority: official MCP server → a wrapper that Whelk
   writes around the service API → community MCP server** (last choice). Prefer
   the vendor's official MCP server where one is trustworthy. GitHub, Notion and
   Google Workspace instead run in-process today. If no trustworthy official server exists, write a thin in-process
   connector against the REST API of the service, with no third-party
   subprocess. Use a community MCP server only when neither of the two exists.
   This keeps the trust surface of third-party subprocesses as small as
   possible.
3. **OAuth: authorization-code with a loopback redirect on the server page.**
   This is the cleaner option on a desktop hub.
4. **Badging: for each connector** (a `badged` bool on the connector, not on
   each tool).
5. **Egress enforcement.** The sandbox network filter is binary: it holds a
   connector _subprocess_ to network on or off. seccomp and Seatbelt cannot
   match a resolved name, so the filter alone cannot hold a host list. Whelk
   Server enforces the host list with the userspace CONNECT egress proxy
   (`egress_proxy.rs`). It starts the proxy with the declared hosts, gives the
   sandbox the proxy address, and the subprocess reaches a host only through the
   proxy. The proxy refuses an undeclared host, a loopback address and the
   cloud-metadata address. A brought stdio plugin declares its hosts in its
   manifest, and the proxy enforces that list. `WHELK_MCP_STDIO_NETWORK` is a
   second operator override that can deny all network over the manifest. The
   first-party Google Drive subprocess runs with the network open.
   The browser drivers run with no sandbox (ADR-0060). In-process connectors
   (the middle tier of #2) enforce their declared hosts in code. This document
   lists the declared egress of each connector, so the surface is auditable.

## 10. The personal MCP gateway (hub as MCP server)

Resolved decision (Duncan): **make the connector host of the server available as
a standard MCP endpoint on the tailnet, for use by _any_ agent** (OpenCode, pi,
Claude Code, or any later agent). The credentials, the egress guard and the
badging of the server apply equally to all agents. The server becomes the
_personal MCP gateway_. The Whelk app is the best client for it, not the only
one. This is the opposite of §2.
There, the server is an MCP _client_ that hosts external servers. Here, it is an
MCP _server_ that makes the same host available again. To point Claude Code or
another MCP client at the gateway, see `docs/coding-agents.md`.

**Endpoint.** `POST /mcp` is on the existing HTTP port of the server. It is
behind the same bearer token as all other routes (§ server-api anti-checklist). It
uses the MCP streamable-HTTP design, and it is stateless:

- `POST /mcp`: one JSON-RPC 2.0 message gets one response. The methods are:
  - `initialize` (protocol-version negotiation, plus `serverInfo` `whelk-server`).
  - `tools/list` (the `advertised_tools()` of the registry in MCP form, with
    `inputSchema` that carries the JSON Schema of each connector).
  - `tools/call` (dispatch to the `ConnectorRegistry`).
  - `ping`.

  The server acts on a notification (no `id`, for example
  `notifications/initialized`) and answers `202 Accepted` with no body. An
  unknown method gets JSON-RPC `-32601`. Incorrect `tools/call` params get
  `-32602`. The server reports a _tool_ failure in-band as a result with
  `isError: true` (the MCP convention), never as a protocol error.

- `GET`/`DELETE /mcp` gets `405`. The server advertises no SSE stream that the
  server starts, and it holds no session to delete (stateless).

**The server side is hand-written, on purpose.** §9 decision 1 uses an rmcp
_client_ crate. The reason is that a client must negotiate with many different
third-party servers, with changing capabilities, pagination and notifications.
The server here makes available a **fixed** tool set, with a **pinned** protocol
version and a **small fixed method set**. Thus it is in the same "trivial
framing" class as the SSE parser, which the project already writes by hand
(CLAUDE.md dep tenet). The hand-written code runs on the existing hyper server
of the hub. Thus the server and HTTP-transport tree of rmcp stays out of
`whelk-server`, which has no direct rmcp dep. The code also uses the bearer auth,
the body reader and `registry_for` without change. Code:
`whelk-server/src/mcp_gateway.rs` (the pure JSON-RPC core, with unit tests) and the
`/mcp` route in `http.rs`.

**Provisioning: off by default.** The gateway gives hub credentials and egress
to each holder of the bearer token. Thus an operator must enable it on purpose,
as with a bind that is not on loopback:

- `WHELK_GATEWAY_ENABLED=1`: turns the endpoint on. Without it, `/mcp` gets
  `404`.
- `WHELK_GATEWAY_WORK=1`: also offers `whelk.work.start`, `whelk.work.status`
  and `whelk.work.result`, so an MCP client on the network hands a Work session
  to this server. The session runs in the gateway workspace and names the
  calling agent in its record. Every approval goes to the operator's own
  clients, never to the caller. A cloud chat app that calls these sends its own
  prompts to its provider, and the gateway sends the result back. That is the
  operator's opt-in, badged like any cloud path (tenet 4). It is off by default.
- `WHELK_GATEWAY_CONNECTORS=web_fetch,web_search,notion,…`: the catalog ids to
  make available. The server builds in-process connectors through the **same**
  `registry_for` that a session turn uses. Thus the egress guard and badging
  operate the same way.

  **MCP-backed connectors** (google_drive) need a live subprocess. A
  session gets one when a person enables the connector. A stateless
  `POST /mcp` has nothing equivalent. Thus the server holds these connectors at
  **hub scope** in a `GatewayPool`. The pool starts a connector at the first
  gateway request that needs it. Then all later requests share it. The pool
  drops a connector when its server stops (`Connector::healthy`), and the next
  request starts it again. A start for each request was rejected. These servers
  are `npx` starts that take seconds, so each `tools/list` would wait for a
  process start.

  The start of each connector is **best-effort**. If a connector cannot start
  (not connected yet, `npx` missing, handshake failure), the server logs it and
  leaves it out. Thus the gateway continues to serve the connectors that it can
  serve. It does not fail the full request.

  The server puts starts in sequence **for each connector**, never for the full
  pool. A start is a subprocess launch plus a handshake. Only the connect
  timeout limits the handshake, and the start step runs on each request. One
  lock for the full pool would let a single stopped server hold each gateway
  request for the full timeout. This includes requests that use only in-process
  or already-live connectors. That is the exact failure that the best-effort
  design prevents: "one unavailable connector degrades the whole gateway".

- `WHELK_GATEWAY_WORKSPACE=/path`: the root for filesystem-rooted connectors
  (local_files, doc_qa, notebooks). The default is the cwd of the server.
- `WHELK_GATEWAY_TOOLS=github.list_prs,local_files.read_file`: an optional
  **allowlist for each tool**, narrower than full connectors, by advertised
  (prefixed) name. With it, an operator can give a remote agent a small surface
  on purpose. Examples are read tools without write tools, or one tool of a
  connector that offers twenty.

  The server enforces the allowlist at **both** advertise (`tools/list`) and
  dispatch (`tools/call`), and it fails closed. A filter on the list alone is
  only a suggestion, not a boundary. The reason is that a client can name any
  tool without a call to the list.

  **Unset** means no limit (each tool of each selected connector). **Set but
  empty** makes nothing available. That difference is on purpose. It is the
  same as the `allowed_tools` scope of a pre-authorized loop. If an operator
  writes an incorrect allowlist, the result makes too little available, never
  too much.

- `WHELK_SERVER_DECISION_AUDIT_LOG=/path/decisions.jsonl`: an **append-only
  audit** of the tool decisions of the server. It records each gateway tool
  call, and each tool call that a model turn makes. It is off when unset.
  `whelk server update` renames the old name, `WHELK_GATEWAY_AUDIT_LOG`, in the
  env file. The server refuses to start while only the old name is set.

  Each `tools/call` appends the same `tool_call_start` / `tool_call_end`
  `SessionEvent`s that a call in a session makes. Each is one JSON object on one
  line, with a wall-clock `at`. The audit uses the event model, not a new audit
  record. Thus `whelk-core` decodes the entries like each other log, and there
  is no second format to maintain. The server gets the connector attribution
  (`source.connector_id`, `source.badged`) from the registry. Thus a badged
  connector stays visibly badged in the record.

  The audit is a file, not a synthetic session. A session is in memory, and the
  server removes it under LRU pressure. An audit trail needs the opposite.
  **The server never records the result text.** It can hold the contents of a
  private file or a third-party document. The trail answers who, what, when and
  outcome, not the contents. The write is best-effort. A failed write shows a
  warning on stderr and never fails the call of the remote agent.

**The org brain, read-only.** When the operator configures the org brain
(`docs/brain.md`) and the gateway is on, the gateway also serves `brain.recall`
and `brain.related`. The gateway scopes each read to the caller's access labels:
a seat token reads only the labels of its seat, and the operator token reads
every label. The gateway never serves `brain.remember` or `brain.forget`. A
write to the brain needs a person on the arming ladder, and a gateway call has
none. Thus an outside agent reads the shared memory of the team, and only a
Whelk session writes to it. The viewer scope reuses the same `access_view` path
as a session recall, so the gateway reveals no fact above the caller's
clearance.

**Authorization model.** The bearer token controls _who_ can call. The opt-in of
the operator, the selection of connectors and the optional allowlist for each
tool are the authorization boundary for _what_ an agent can call. A remote agent
has no interactive approver on the hub. Thus gateway `tools/call`s run without
per-call permission prompts. The act of enable and select is the standing
approval. The in-app session flow is different. There, a tool sends a
`permission_request` that the user answers in two cases: when it changes
something (`requires_permission`), or when it connects to a third party
(`reaches_third_party`).

**Audit.** A gateway call has no session event log. Thus each `tools/call`
writes a JSONL record to `WHELK_SERVER_DECISION_AUDIT_LOG` (`decision_audit.rs`). The
record carries the tool name and the outcome. The start line also carries these
items:

- The seat subject of the caller.
- An FNV digest of the arguments.
- The gate decision (`allowed` or `denied`). For `denied`, `denied_by` names
  whether a declared rule or a `pre_tool_call` hook refused the call. It also
  names the id of that rule or hook.

The digest is a correlation key, not the arguments. Thus the trail answers who,
what, when and decision, and it does not log a secret from an argument.

**Built after this section was first written:** the allowlist for each tool
(`WHELK_GATEWAY_TOOLS`), the gateway pool (`gateway_pool.rs`), the JSONL audit
above, and the same gate that a session applies, on the gateway path
(`mcp_gateway::gate`). The declared rules engine and the operator's
`pre_tool_call` hooks both run before dispatch. If a rule or hook would block or
ask, the gateway refuses the call, because no person is present to answer a card
. This is different from the parked _thin gateway_ (session registry and
multi-device attach). The gateway here gives tool access, not session routing.

## 11. Tools you review

A brought tool reaches a model only after the operator reviews it. This rule
covers two sources: an MCP server that the operator brings, and an OpenAPI
document that the operator names. `tool_review.rs` holds the state, and
`ReviewedConnector` applies it to each connector from those sources.

**Which tools start off.**

- On the first start after the upgrade, the server records each configured
  brought MCP server: `WHELK_SERVER_MCP_SERVERS`, `WHELK_MCP_SERVERS` and
  `WHELK_MCP_STDIO_SERVERS`. The first tool list of such a server is on. This
  keeps a current install working.
- After that list, each tool that the server has not seen starts off. This
  includes a new tool on an old server, and each tool on a server that the
  operator adds later.
- Each tool from an OpenAPI source starts off.
- A tool that is off is not in the tool list of a session or of the gateway. A
  call to it is refused with a sentence.

**The review.** The operator turns a tool on or off, and edits its description.
The description is what the model reads, so it is part of the review.

- Each edit is a new version. The record of versions only appends.
- A rollback appends a new version with the text of an earlier version. It
  never removes a version.
- Each version carries a line diff against the version before it.
- When an MCP server changes the description of a tool, the model still reads
  the reviewed text. A changed description cannot reach the model without a
  review.
- The admin page and each client show the same review: Apple, Android, Linux
  and the terminal client. The routes are `GET /tools` and
  `POST /tools/<name>/enabled`, `/description` and `/rollback`. Only the
  operator token opens them.

**An OpenAPI source.** The operator adds a source on the admin page only
(`POST /admin/tools/sources`).

- The document is OpenAPI 3.0 in JSON, at an `http` or `https` address or in a
  file on the server. `openapiv3` reads it. The server refuses YAML, Swagger 2.0
  and OpenAPI 3.1, and the refusal tells the operator how to convert the
  document.
- The server makes one tool for each operation. The parameters of the path and
  the query, and a JSON request body, become the parameters of the tool. An
  operation that needs a header, a cookie or a body that is not JSON is
  skipped, and the source lists the reason.
- The operator's own model drafts each description, through the first local
  upstream or the general route (`proxy::draft`). The server sends the spec text
  of one operation and nothing else. A cloud upstream never drafts. Without a
  local model, the description is the summary in the document.
- The base URL is the endpoint that the operator configured, so the egress
  policy is `Configured`. Each call goes through `curl_guard_args`, which is
  `operator_addrs`: loopback, the LAN and the tailnet pass, and the metadata
  address does not. curl does not follow a redirect.
- A path value is percent-encoded, and the server refuses `.` and `..`. A value
  cannot move a call to a different path on the same host.
- The credential is in the keychain of the server. curl reads it, and the
  request, from its standard input, so it is never on a command line. The
  credential never reaches a client.
- A conversation turns the tools on with the `apis` catalog entry ("Your
  APIs"). Each call is badged and goes through the ladder, `scope_for`, the
  rules, the hooks and the decision audit, as each other connector call does.
  An operation that is not `GET` or `HEAD` asks for permission.
- The OpenAPI tools are not on the gateway. The gateway asks no person, and an
  API call needs the ladder.

## 12. The plugin store

The plugin store is the catalog layer over the plugin runtime. It lists the
signed plugins a server build carries, and it installs one in a single step.

- A listing is a signed plugin manifest plus store text: a summary, a category,
  a publisher and an open-core license class (`apache`, `bsl` or `enterprise`).
- The server serves the catalog at `GET /plugins/catalog`. Each row carries the
  boundary badge, the trust tier, the license and the declared egress hosts, so
  a client shows the egress review before an install.
- `POST /plugins/install` needs the operator token. The server verifies the
  signed manifest, records the operator approval of the declared egress, and
  records the install. A new session then loads the plugin through the normal
  install path. `POST /plugins/uninstall` removes it.
- A listing with the `enterprise` license installs only when the Enterprise
  module is loaded (ADR-0145). The open server refuses it with `402`.
- The first listing is SearXNG, the first container plugin.
- Every client shows the store: the Apple apps, Android, Linux, the Terminal,
  and the Whelk Server admin page. The operator also uses `whelk server plugin
catalog | install | uninstall`.
- The store is a static, signed, in-binary catalog now. A remote or
  operator-named catalog source is a later layer; the listing shape, the install
  flow and the badges do not change when it arrives.

## The built-in connectors, by what each needs

This table shows, for each catalog id, what configures it, where it keeps state,
and whether its calls are badged. The table follows the list in
`whelk-server/src/connectors.rs::catalog()`. If a row is here and no entry is
there, the document has a bug.

| id                  | Needs                                                                                                                    | State on the server                 | Badged                                              |
| ------------------- | ------------------------------------------------------------------------------------------------------------------------ | ----------------------------------- | --------------------------------------------------- |
| `local_files`       | the session's workspace                                                                                                  | none                                | no                                                  |
| `github`            | `gh auth login` on the server                                                                                            | `gh`'s own                          | yes                                                 |
| `forge`             | `WHELK_FORGE_REMOTE`; optional `WHELK_FORGE_KEY` and `WHELK_FORGE_KNOWN_HOSTS`                                           | none                                | no                                                  |
| `notion`            | OAuth (`WHELK_OAUTH_NOTION_CLIENT_ID/_SECRET`); in-process, no Node                                                      | keychain                            | yes                                                 |
| `google_drive`      | OAuth + Picker (`WHELK_OAUTH_GOOGLE_DRIVE_CLIENT_ID`, `WHELK_GOOGLE_PICKER_API_KEY/_APP_ID`), Node                       | keychain, `picked-files.json`       | yes                                                 |
| `google_workspace`  | OAuth (`WHELK_OAUTH_GOOGLE_WORKSPACE_CLIENT_ID/_SECRET`); in-process, no Node                                            | keychain                            | yes                                                 |
| `web_search`        | `WHELK_SEARXNG_URL`, a SearXNG with `json` in `search.formats`; or the SearXNG container plugin (`plugins/searxng.json`) | none                                | yes                                                 |
| `web_fetch`         | nothing; the URL is the argument                                                                                         | none                                | yes                                                 |
| `weather`, `places` | nothing (open-meteo)                                                                                                     | none                                | yes                                                 |
| `markets`           | nothing (frankfurter)                                                                                                    | none                                | yes                                                 |
| `news`              | `WHELK_FEEDS`                                                                                                            | none                                | yes                                                 |
| `memory`            | `WHELK_EMBED_URL/_MODEL` (optional; keyword fallback)                                                                    | `WHELK_MEMORY_PATH`, JSONL          | no, unless the embed URL is off-perimeter |
| `doc_qa`            | `WHELK_EMBED_URL/_MODEL`                                                                                                 | in the workspace                    | no, unless the embed URL is off-perimeter           |
| `notebooks`         | `WHELK_EMBED_URL/_MODEL`                                                                                                 | `WHELK_NOTEBOOKS_PATH`              | no, unless the embed URL is off-perimeter           |
| `deep_research`     | `WHELK_SEARXNG_URL`                                                                                                      | none                                | yes                                                 |
| `browser`           | Chromium, or `WHELK_BROWSER_BIN`                                                                                         | none                                | yes                                                 |
| `chrome_devtools`   | Google Chrome and Node (`npx`) on the server                                                                             | Chrome's own profile for the driver | yes                                                 |
| `safari`            | macOS with Safari 27 or later, and "Allow remote automation and external agents" on in Safari's Developer settings       | Safari's own                        | yes                                                 |
| `apis`              | an OpenAPI source that the operator added on the admin page, and each tool turned on in the review (§11)                 | `WHELK_SERVER_TOOLS_PATH`, keychain | yes                                                 |
