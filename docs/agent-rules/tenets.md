# Core tenets: the full rules

This file holds the full rules for one area. `AGENTS.md` holds the core rules
and names this file. A rule here binds as much as a rule in `AGENTS.md`.

## Core tenets

These tenets are mandatory. Apply them in review of all work. If a tenet and a
code principle do not agree, obey the tenet.

### 1. Privacy

- Whelk has no telemetry, no analytics and no account to run it.
- The app talks only to endpoints that the user configured. The app keeps its
  record on the device.
- An account exists only for the commercial relationship, at
  `account.getwhelk.com`.
  - The account sells Enterprise seats through a self-serve checkout. Its root
    page holds the buy form and states the price.
  - The account takes payment for seats only. A payment processor takes the
    card. The account never sees the card number.
  - The account issues and renews licenses.
  - The account has no cookie, no session and no analytics.
  - The account keeps only what a license needs: the organization name, the
    seat count, the subscription and the license keys. The payment processor
    keeps the billing details and the email address of the payer.
- The account holds no conversation, no prompt and no part of the record. The app
  has no sign-in.
- The account also sends a renewed license to the operator's own Whelk Server.
  - This occurs only when the operator stored a pull token.
  - It is one request from the operator's server, on a timer, for the
    subscription. The request carries no device identity.
  - `WHELK_ACCOUNT_URL` sends the request to a different address.
  - The account keeps no record of which device holds a seat.
- The account is not team management. It has no login, no user record and no
  member route. Devices share a roster directly.
  - The free roster needs no license. A person's own server invites a device,
    mints a seat lease with the server's own device key, and the device verifies
    the lease against the server device key. The device learns the key at
    pairing, and also from the server handshake, so a device that an operator
    added by hand verifies the lease too. No org license and no Enterprise
    module are in this path.
  - The paid org license, the seat count and the true-up are the Enterprise
    module's. The open server stores only the signed license blob, which the
    module-load gate reads.
- Say the two halves: what the account is for, and what it is not for.
- Apple and the Android `foss` channel use zero third-party services.
  - `xtask lint-no-google` refuses all Google coordinates unless a rule allows one.
    It proves that no Google service library ships.
  - It does not prove that Whelk contains no third-party code. That claim is
    false on every platform. Never write it.
- The `play` channel carries `com.google.android.datatransport` through ML Kit.
  That is the cost of the Gemini Nano tier. Name the channel where you make the
  claim.

### 2. On-device data

- All conversation data stays on the device by default.
- The data leaves the device only when a person opts in. It can go to a server
  or runtime that the user runs. It can also go to a badged cloud provider that
  the person selects.
- Each platform encrypts the event log at rest:
  - Apple: SQLCipher, with a key from the Keychain. iOS also keeps Data
    Protection.
  - Android: SQLCipher, with a key from the hardware keystore.
  - Linux: a key from the Secret Service.
- Data that crosses devices goes only through Whelk Server, which the user runs.
  It never goes through a Whelk service, CloudKit or iCloud.
- Cross-device sync is on every client.
  - It is opt-in and end-to-end. It stores and forwards through the operator's
    own Whelk Server.
  - It is off until a person turns it on.
  - It moves chat history, settings and presets between the devices of one
    person.
  - Server addresses, keys and device keys stay on each device.
  - A Work session continues across devices through the session tail.
- Whelk Server keeps a copy, so a device that was offline can catch up. The
  server cannot read the copy.
  - The key stays on the devices of the person. It never goes to the server.
  - The operator sees only ciphertext.
  - No Whelk service is in the path. There is no account and no cloud copy.
- Sync is free for each person who runs a server. It is never a paid feature.
  Without a server, there is no sync.

### 3. No hardcoded hosts in the client

- The network layer of the client must never contain a hardcoded external host.
  A person configures each endpoint that the client talks to.
- Search the client for URLs before each commit.
- Connectors are the one exception, and they run on the server:
  - Each connector has a declared host.
  - The transcript shows a badge for it.
  - Each call needs permission.
  - It runs on a server that the user runs.
- The client never decides where your data goes.
- `Connector::egress` returns a `HostPolicy` and has no default. A new connector
  does not compile until it gives an answer. A connector that declares nothing
  opens no connection.
- The four answers differ by who chooses the host:
  - `Declared`: this repository chooses the host.
  - `Configured`: the operator sets the endpoint. The model cannot change it.
  - `CallerNamed`: `fetch` and `browse`. The permission scope limits the host.
  - `None`: `mcp`. It opens no socket. The MCP server subprocess makes its own
    calls.
- A **brought** stdio MCP server runs inside `whelk-sandbox`.
  - The sandbox denies its network access unless the operator named the server
    in `WHELK_MCP_STDIO_NETWORK`.
  - The setting is on or off. It is never a host list, because seccomp cannot
    read the address of a `connect` call.
- The Chrome (DevTools) and Safari drivers run outside `whelk-sandbox`. A process
  in the sandbox cannot control a browser.
  - The arming ladder limits these drivers.
  - A read is free. Each other tool asks on each call, and no answer lasts after
    that call.
  - A call that names a file path asks on every rung.
  - A navigation gets no `egress_guard` check. The permission card is its only
    limit.
- `egress_proxy` holds a subprocess connector to its declaration. The proxy
  environment sends `gh` through it.
- `egress_guard` and `egress_proxy` refuse a host that the model chose if it
  resolves to loopback, a private range or the metadata address.
- An endpoint that the operator configured goes through `operator_addrs`.
  - It allows loopback, the LAN and the tailnet.
  - It refuses the metadata address and addresses that do not route.
  - It connects only to the addresses that it resolved and checked.
  - curl gets `-q` and `--noproxy '*'`, so a proxy cannot move the connection.
- `reaches_third_party` makes a read from an unknown party an act that needs
  permission.
- An MCP tool that its server marks `readOnlyHint: true` is a free read on each
  rung except `every_action`. The browser drivers ignore the hint and keep their
  own list of free reads.
- `scope_for` matches on the bare tool name.
  - `fetch`, `browse` and the navigation tools of the browser drivers narrow to
    the host.
  - The file tools narrow to a directory when the call has a `path`.
  - `grep` sets the path to `.` by default. `list_dir` needs no path. The two
    tools get an empty set of atoms.
  - A tool that `scope_for` does not know falls to the last arm, which reads
    `repo`.
  - An answer gets its widest scope only when the call has no known argument.
- For those tools, the session is the limit. An answer lasts until the session
  ends. `forget_always_approvals` clears it before a scheduled run starts.
- The workspace file search tool is `grep`, not `search`.
  - `search` is now only a connector tool: `searxng.search` and
    `web_search.search`.
  - A bare `search` goes to the last arm and an empty set of atoms. It never goes
    to the arm for file paths.
- See `docs/prompt-injection-posture.md`.

#### The private network

Whelk builds a hub-spoke network over the operator's own server. Whelk never
builds a mesh.

- Whelk Server and each client join a WireGuard network. The network works with
  Tailscale. The status is beta.
  - Apple and Android carry WireGuard in the app.
  - Whelk Server, Linux and the terminal client use `wireguard-tools`. The
    operator installs it.
  - Managed server setup works only on Linux.
- Each client has one peer: the server that its operator runs. The server holds
  the other peers.
- Only the server needs a UDP endpoint that a client can reach. A client dials
  out and keeps the mapping open.
- The device makes its keys. The private key never leaves the device.
- No Whelk service is in the path. The only parties are the clients and the
  server of one person.
- Whelk never builds a mesh. It builds no peer-to-peer traversal, no hole
  punch, no DERP, no rendezvous and no coordination server. That work belongs to
  Tailscale. It would also put a Whelk service in the path, which tenet 1
  forbids.
- No relay that Whelk runs ever carries session traffic.
  - The wake relay is the one relay that Whelk runs. It holds the APNs key,
    sends a push with no content, and stores nothing.
  - No part of the private network can become a second relay.
- Tailscale is a permanent partner. Point a person to Tailscale or Headscale for
  a server behind CGNAT, or for a mesh between devices. Never build a relay for
  these cases.
- Say the cost. In hub-spoke, the server ends both tunnels. Traffic from one
  client to another goes through the server in cleartext. The operator runs the
  server, so tenet 2 already trusts it.

### 4. Local-first

Cloud APIs (Anthropic, OpenAI) are an opt-in exit with a visible badge. The
local-first core must not depend on them.

### 5. Cross-client parity

Each client is the same product. The record moves between clients without
change.

- **One implementation of shared behavior.** `whelk-core` holds the event model,
  the projection fold, the SSE frame format and the stream mappers. When a client
  needs a primitive, export it from the core. Never write a second
  implementation in Swift or Kotlin. If a client cannot reach the core, it shows
  a visible error.
- **One wire format, with shared fixtures as proof.** A change to the
  `SessionEvent` encoding lands on every side in one change. Each side uses the
  same golden fixtures:
  `WhelkKit/Tests/WhelkKitTests/Fixtures/wire/samples.jsonl`.
- **One spelling for a stored value.** Wire values, raw enum cases, database
  column names, identifiers and the bundle id are the same on all clients.
- **One identity.** Ledger tokens, copy rules and the voice apply to each client.
  A platform can use its own idioms. It cannot make its own look.
- **A difference is allowed only where the platform forces it.** State the
  difference in the UI, and file an issue for it. A silent difference in what the record
  means is never acceptable.

#### A feature ships on every client, or it does not ship

Each feature must be complete on each Whelk client in the same change. The only
exception is a feature that is technically impossible on a client. The clients
are Apple, Android, Linux, the Terminal, and Windows when it exists (ADR-0166).
The Terminal is first-class: a feature ships on it in the same change, and a
terminal idiom is allowed where it forces one, such as a key hint in place of a
pointer button. State the difference in the UI, and file an issue for it. This is the
strictest rule in this file.

A change covers every interface and surface where the feature appears, not just
one surface per client (ADR-0167). A missed surface is the same failure as a
missed client. The surfaces include, where they exist:

- The main window and transcript.
- The menu-bar Quick Chat and the macOS menu-bar panel.
- Toolbars and header bars.
- iOS and iPadOS widgets, the control and the Live Activity.
- The terminal client panes and status.
- The Whelk Server admin UI and the CLI help.
- The site, the docs and the store text, when the change states a fact.

Enumerate the surfaces a change touches, and review each for a surface the change
forgot. A surface a platform does not have is not applicable, named as such.

- The test is impossibility, not cost. These are not reasons:
  - "Harder on Kotlin."
  - "The Linux client is younger."
  - "No time this week."
  - "The other platform has fewer users."
  - "I will file an issue."
- An issue for the second client is the shape that this rule forbids. The issue
  makes the gap look handled, but the person on that platform does not have the
  feature.
- Technically impossible means that the platform cannot do it. These are the
  examples:
  - iOS cannot start a process, so an ACP agent runs on the server.
  - Gemini Nano exists only on Android.
  - The Secret Service is not on macOS.
  - A pointer or layout fix has no meaning in the Terminal.
- At the point of difference, write the reason in the code. Say it in the UI of
  the client that does not have the feature.
- Part of a feature is not the feature. An issue with the feature on two clients
  of three is not complete. Its pull request is not ready to open.
- If one client has the feature, it is possible. Port it in the change that
  needs it, or do not make the change.
- Put the shared half in `whelk-core`, one time. If a client cannot reach the
  core, export the table, decision or rule from the core. A parity test in the
  app-hosted suite holds the two answers together.
- Say the cost. Features land more slowly and branches are larger. Whelk accepts
  this cost on purpose.

### 6. No scale-up paywalls

- Whelk never meters use.
  - No message caps and no token caps.
  - No model tiers and no speed tiers.
  - No gates on feature count.
  - This applies to each tier, Free included.
- Whelk is free and open for each person. Sync and the open server stay free.
- Enterprise seats are the only item that costs money.
  - The price is $25 for each seat each month, or $250 for each seat each year.
  - There is no seat minimum and there are no volume tiers.
  - Payment buys commercial governance and support. It never buys more Whelk.
  - Whelk adds no markup on tokens for the cloud exit.
- Nothing that Whelk ships can be a metered SKU. In the audit and reports of
  Whelk Server, "usage true-up" means the seat count only.
- Enterprise has no free trial. A license is valid or it is not.
  - Do not add a trial flag, a countdown or an expiry that gives access.
- There is one server product, and its name is Whelk Server.
  - Its retired names are not its name, and they do not name a second product.
  - `docs/facts.md` lists the retired names.
  - `xtask lint-facts` refuses them on each surface that a person reads.
- Enterprise is a commercial module with a separate license (ADR-0145).
  - It adds governance only (ADR-0140): org policy, an audit log with export,
    and admin pages for the license, the seat roster, the policy and audit
    search.
  - The open server loads it through a plugin interface.
  - The community server builds and runs fully without it.
- No flag, environment variable or secret in the open binary unlocks Enterprise.
  - Enterprise loads only when a signed license and the commercial module are
    both present.
  - A test fails if a community build shows an Enterprise feature.
- The code names also say server:
  - The crates are `whelk-server` and `whelk-server-client`.
  - The binary is `whelk-server`.
  - The command is `whelk server`.
  - Each setting is `WHELK_SERVER_*`.
- Migrate an old install. Never alias it.
  - `whelk server install` and `whelk server update` move an old install in
    place.
  - The server refuses to start while a setting has the retired prefix and has
    no `WHELK_SERVER_` twin.
- The rename does not cover wire routes and wire values.
  - The handshake still answers `"name": "whelk-hub"`.
  - The server kind is still `whelk_daemon`.
  - A stored value does not change.
- Each surface that a person reads says "Whelk Server". The check finds the
  retired name on those surfaces and must return nothing. Always scope the
  check. A bare search also finds the retired name where it belongs.

  ```
  git grep -I '<retired server name>' -- Whelk WhelkKit android linux/src \
    whelk-tui whelk-cli whelk-server site docs mock-server-api eval .github
  ```

### 7. Never write your own cryptography or security boundary

Use the established implementation that people maintain. Pin it. Record the
reason in the dependency policy.

- The test is the cost of a wrong answer.
  - A wrong SSE parse shows a broken transcript, and a person reports it.
  - A wrong hash, signature check, key derivation or sandbox filter passes its
    tests and ships. An attacker finds it.
- This class includes hashes, signatures, key derivation, TLS, SSH, sandbox
  filters and random numbers.
- A vendored copy has more obligations than a declared dependency:
  - Watch the upstream project.
  - Add the license to `NOTICES.md` manually.
  - Pin the files by SHA-256 in a committed `PROVENANCE.md`.
- `xtask lint-notices` refuses a vendored directory with no attribution. It hashes
  the files and does not trust the table.
- This rule permits nothing else. The dependency policy still applies. To make
  and keep a key is not the hard part.

### 8. Whelk is open-core, and the source is public

- The platform has the Apache-2.0 license. The apps have the BSL 1.1 license
  (ADR-0145).
- The source is public at `https://github.com/getwhelk/whelk` (ADR-0193).
  - Copy can say that the source is public. Copy can link that repository and
    the paths under it.
  - That is the one repository that copy links. Copy links no other `getwhelk`
    repository, no other repository host and no private forge address.
  - Copy must not say that the source opens at launch, or that the source is
    not public yet.
  - `xtask lint-facts` holds these three rules.
- **Core: Apache-2.0.**
  - Whelk Server, `whelk-core`, `libwhelk`, the client core and the SDKs ship
    under Apache-2.0.
  - `LICENSE` is at the root. `REUSE.toml` holds the path map.
  - A source file has no SPDX header. The committed C header is the exception.
- **Apps: BSL 1.1.**
  - The Additional Use Grant permits personal use and internal non-commercial
    use.
  - Production use and commercial use need a Whelk commercial license.
  - The Change Date is four years after each release. The Change License is
    Apache-2.0.
- The Enterprise module has a closed commercial license. It is not in the open
  server. Its source does not ship.
- These files hold the license map:
  - `LICENSING.md` maps each path to its license.
  - `REUSE.toml` is the same map in SPDX form.
  - `LICENSES/` holds the texts.
  - `TRADEMARK.md` limits the use of the Whelk name, mark and logo.
  - `CLA.md` is the contributor license agreement. Each outside contributor
    signs it before a merge.
- `xtask lint-licensing` refuses these items:
  - An Apache crate or the Android core module that depends on a BSL path.
  - A license id with no text.
  - A BSL path that `LICENSING.md` does not name.
- Nothing private goes into a commit: no secret, no internal host name and no
  personal data. The repository is public.
- `xtask lint-no-source` keeps a source archive off every public host. The
  repository is the one place where the source is published.
  `xtask lint-licensing` holds the line between the apps and the core.

### 9. Mobile-first, agent-first, low-touch

Each client follows this platform design tenet. Apply it in review of all work.

- **Mobile-first.** The phone is the primary surface.
  - Design each capability for the phone first.
  - Then adapt it for larger screens: iPad split and sidebar, macOS sidebar, and
    the foldable tabletop layout.
  - Never build a feature for the phone last.
  - iPad is not a large iPhone.
- **Agent-first.** To arm a conversation with an agent is the default action. It
  is not a mode that a person must find.
  - Chat and Work are one surface.
  - A conversation gets Work as a capability, in place.
- **Low-touch.** The agent asks for as few approvals as its blast radius
  permits. The autonomy ladder controls this (ADR-0079).
  - A read is free.
  - A wide action asks. An action that is hard to reverse asks.
  - The person approves only what the blast radius requires. The client shows
    this on the arming ladder.
- A client fails this tenet if it does one of these:
  - It puts the phone last.
  - It hides arming behind a mode.
  - It asks for approvals that its blast radius does not need.
- State a forced difference in the UI and file an issue for it.
