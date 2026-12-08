# Prompt-injection posture for connector content

This document is the fourth and last deep-dive area of the CISO-tier hardening
row. The row calls it "the largest of the three and the one that is a judgment
rather than a check". That description is correct. Thus this document states the
posture. It does not report a pass.

This document reads against `main` at `6d2d5ac8`. Each claim below cites a line of
code or a test. Where a control does not exist, this document says so. It does
not describe the planned control.

## The threat, stated for this product rather than in general

A connector brings text from a stranger into a turn. Examples are a GitHub issue
body, a Notion page, a web page and a search result. That text arrives in the
same context window as the instructions of the user. The text can contain
instructions of its own.

The failure is not that text can mislead the model. The failure is that text can
make the model **call a tool**. A tool is the only thing that reaches outside the
conversation. Thus the question is not "can text mislead a model". Text can
always mislead a model. The question is "what can a misled model do here before a
person sees it".

The defenses for the two cases below are not equal:

- **A person is present.** The person sees the turn and answers the prompts.
- **No person is present.** An armed loop or a scheduled fire runs on Whelk
  Server while the app is closed. This case is the important one.

## What defends this today

Ten controls defend this today. Each control was verified, not recalled.

| control                                   | where                    | what it stops                                                                 |
| ----------------------------------------- | ------------------------ | ----------------------------------------------------------------------------- |
| A third-party call asks first             | `model.rs:727`           | The **first** arrival of injected text going unnoticed                        |
| Permission answers are per-atom           | `permission_scope.rs:52` | One "always" covering a host it was never given for, for `fetch` and `browse` |
| A loop's tool scope is a hard boundary    | `model.rs:693`           | An unattended run calling a tool nobody sanctioned                            |
| A loop's connector scope, likewise        | `model.rs:704`           | An unattended run reaching a connector nobody sanctioned                      |
| Enforcement, not merely non-advertisement | `model.rs:693`           | A model naming a tool it was never offered                                    |
| A loop is not implicit auto-approve       | `model.rs:188`           | An unattended loop mutating without an answer                                 |
| `bash` runs sandboxed                     | `whelk-sandbox`          | The injected command reaching the filesystem or the network                   |
| A fetched host is SSRF-checked            | `egress_guard.rs`        | A model-chosen URL aimed at loopback, RFC1918 or the metadata address         |
| A result loses its credentials first      | `redact.rs`              | Injected text that asks the model to send a key it read                       |
| A brought tool is reviewed before use     | `tool_review.rs`         | A new MCP tool, or a changed description, that reaches the model unseen       |

**The review row covers the description, not only the tool**. The
description of a tool is text that the model reads in each turn. A brought MCP
server can change it at any time, and that change is an injection with no
fetch. The model reads the reviewed version, so a changed description has no
effect until the operator saves a new version. A new tool on a brought server,
and each tool from an OpenAPI source, starts off. The operator's own model
drafts an OpenAPI description from text that another party wrote, and the
operator reads the draft before the tool is on.

Two rows have a qualifier, and the sections below make each qualifier precise.
The third-party gate covers the first arrival, but it does not cover recall. The
per-atom limit applies to `fetch` and `browse`, but not to all connectors. The
browser drivers accept no "always" answer.

**The strongest control is that a loop is not auto-approve.** When an unattended
loop reaches a tool that needs permission, the loop parks and waits for a person.
Consider the usual attack: fetch a page, obey its instructions, then run a
destructive command. That attack stops at the last step, and the loop stays
marked active. This behavior is intentional, and the call site documents it.

The flag `reaches_third_party` makes the first row work. Its own comment names
this threat: "a fetch that changes nothing is still how 'now run rm -rf'
arrives". The gate makes a read from a stranger an act that needs permission.
Most agent stacks do not do this.

## What does not defend it

### The badge is for the human, not for the model

Whelk records the connector that a tool result came from in
`ToolSource { connector_id, badged }`. It also records whether that connector has
a badge. That record goes to the transcript and to the audit trail. A person who
reads the conversation sees it.

**The record does not go to the model.** `TranscriptMsg` has only `role`,
`content`, `tool_calls` and `tool_call_id` (`session.rs:73`). `push_tool_result`
writes the raw string as `role: "tool"` (`session.rs:538`). Nothing adds a source
to the request body.

Thus, in the context of the model, two items have the same kind. One item is a
GitHub issue body from a stranger. The other item is the contents of a file on
the disk of the user. The product knows the difference, but the prompt does not
carry it.

This is not a defect against a specification. No document claimed that the
model gets this information. It is the gap between what the record knows and
what the model knows. This document names that gap because all the other controls
here apply only **after** the model decides.

### The per-connector egress allowlist

`Connector::egress` returns a `HostPolicy` and has no default implementation.
Thus each connector gives an answer where it is constructed. A new connector does
not compile until a person writes that answer. The default is deny: a connector
that declares nothing opens no connection. `egress_proxy::declared_policy` checks
**identity first, then shape**. It reads the declaration before
`validated_addr`, so a refused name does not cause a DNS query.

**One connector is not bounded by this, and this document must say so.** `mcp`
returns `None` because it opens no socket. It talks to an MCP server over stdio,
and that subprocess makes its own calls. Thus "declares nothing, reaches nothing"
is true of the connector. It is not true of the process behind the connector.
The proxy holds `gh`. The sandbox holds an MCP server instead. The reason is that
`gh` obeys proxy variables, and this repository cannot assume that a program it
did not choose obeys them.

A stdio MCP server, brought or first-party, runs inside `whelk-sandbox`
(Seatbelt; Landlock and seccomp). The two browser drivers are the exception. The
network of the server is denied unless the operator names the server in
`WHELK_MCP_STDIO_NETWORK`. The catalog opens the network for the two first-party
spawns, Notion and Google Drive, because their purpose is the service
.
The environment of the server is hardened. It does not get a setting that
`settings.rs` marks secret, the upstream keys or the credentials of the OAuth
applications. It gets only the one token minted for it. Every other program
that Whelk Server starts, such as `curl`, `git`, `gh`, a hook, a container
runtime or the model engine, gets no `WHELK_` variable except one that the
server sets for it. The sandbox clears the environment of the dsh
harness, and the harness gets the pairs in `WHELK_ACP_DSH_ENV`. The server
reads each bearer variable that `WHELK_SERVER_MCP_SERVERS` names when it starts,
and removes the variable from its own environment. Only the connection to that
MCP server gets the bearer, and no child gets it. A remote MCP server that Whelk Server reaches over HTTP is a
process on a different machine. Only the permission gate bounds it. `HostPolicy`
stays the vocabulary for what a connector itself reaches.

**The browser drivers are the one unconfined subprocess.** Chrome (DevTools) and
Safari must start or control a browser, and the sandbox denies that (ADR-0060).
They control a browser that can hold the logins of the person. Thus a page that
the driver reads is injected text with the sessions of the person behind it. The
arming ladder is the bound. A read is a free card. A navigation, click,
keystroke or script asks on each call, and no answer lasts after that call. A
call whose arguments name a file path asks the same way on each rung. The reason
is that an unconfined read that saves its output can write to any location that
the user of the server can write to. A navigation passes no `egress_guard` check,
so the card is its only bound (`connectors.md` §7).

**The proxy holds a subprocess**, because no in-process check can see the
connections of a subprocess. `gh` runs with the proxy environment set to an
`egress_proxy`. The server starts that proxy for the call and stops it after the
call. `browse` used this mechanism from its first release, and this design
applies it more widely. The server clears `NO_PROXY` and does not inherit it.
Thus a host that the environment of the server exempts is not exempt here.

Ten connectors intentionally have no declared host. The difference is **who
chooses the host**. `searxng`, `memory`, `doc_qa`, `notebooks`, `feeds`, `forge`
and a remote MCP server reach an endpoint that the operator configured. The model
cannot move that endpoint. `fetch`, `browse` and `deep_research` reach a host that
the caller names, which is the purpose of the tool. Their bound is the permission
scope, which limits an answer to one host. `mcp` and `local_files` are `None`,
and the text above covers `mcp`, which makes no connection of its own.
`deep_research` is `CallerNamed`. It controls two connectors, and each of those
connectors has its own policy. Each of these is a `HostPolicy` variant, not an omission, so the type
carries the reason.

The tests of `egress_proxy` prove the enforcement. They run the real proxy and
assert that the refusal **names the declaration**. They do not only check for a 403. The first version checked only the status. That version passed when the
identity check was deleted. The cause was that the host in the test did not
resolve, so the shape guard refused it. A check like that cannot fail on its own
bug. The test author found this when they removed the check and ran the tests
again.

### The record: there was no per-connector egress allowlist, and the tenets said there was

This section is the record at commit `6d2d5ac8`. The per-connector allowlist
landed later, and the section above describes it.

Until that change, Tenet 3 in `CLAUDE.md` described a connector as:

> a declared host, badged in the transcript, behind a per-connector egress
> allowlist, on a hub the user runs.

The allowlist did not exist. `whelk-connectors/src/lib.rs:15` said so in the
module documentation of the crate: OAuth-on-hub, keychain access and
"per-connector egress allowlist are later steps". `docs/connectors.md:363` listed
it as step 4 of a build sequence.

**Only the per-connector host allowlist was missing.** A draft of this document
said that no enforcement code existed anywhere in `whelk-connectors`. That
statement was false, and the change that it justified depended on it.
`egress_guard.rs` and `egress_proxy.rs` were 692 lines of egress enforcement with
their own test cases, and the code used both. `web_fetch.rs:121` resolved through
`egress_guard::validated_addr`. `browser.rs:114` sent each browser connection
through `egress_proxy`. Thus the proxy also checked a sub-resource load and a
`fetch()` inside page JavaScript.

That false draft claim came from a grep for "allowlist", but the code had the
name `egress_guard`. This row has recorded three wrong instruments. The first was
`ps eww` in the Seatbelt pass. The second was `deny_out_of_scope` in the
armed-session pass. This one is the third, and it is the first that went into a
document. The other two were found during the probe.

The important distinction is **what the check compares a host against**.
`egress_guard` answers the question "is this address publicly routable". It
refuses loopback, RFC1918, link-local (which includes the cloud metadata
address), CGNAT and ULA. It connects to the address that it validated, so no
DNS-rebinding window exists. It does not answer the question "can this connector
reach this host". At `6d2d5ac8`, a connector could point at any public address.

**This finding is more important than the missing feature.** `CLAUDE.md` controls
what gets built, and each session reads it before it writes code. A claim in the
present tense in that file has more effect than a marketing sentence. A session
can reason from it. A session can decide not to build the control because the
tenets say that it exists. A session can also repeat the claim to a buyer.

The readiness walk had the same fault on #414, one level higher. A document that
overstates a security control is the failure that this row finds again and
again. This instance is in the file that controls the other files.

That change made the tenet name the permission gate, which was the control that
existed. The same change corrected the tenet and added this document, so neither
file described the old state of the other. The tenet now also names the
per-connector `HostPolicy`, which a later change added.

### Recall is a second arrival, and it is not gated

The third-party gate applies to the tool that **reaches out**. By default, the
in-perimeter connectors reach nothing. Thus they are `reaches_third_party: false`
and `requires_permission: false`, and they have no badge (`memory.rs`,
`doc_qa.rs`, `notebooks.rs`, `local_files.rs`). The store is a JSONL file that
the user owns, and the embedding endpoint belongs to the server. If you set
`WHELK_EMBED_URL` to an endpoint outside the perimeter, all three connectors use
it. Then each recall has a badge, reaches a third party and goes through the
gate like all other reaches. The connector list shows the flag as built.

**The trust class of the contents of a store is the trust class of what was
written into it.** In one turn, a person can approve one `web_fetch` card. That
turn can write the fetched text through `memory.remember`. A later unattended
loop turn can get that text back with `memory.search`. That recall shows no card
and no badge, because recall reaches nothing and the gate asks only about reach.

Thus the gate controls the first arrival of text from a stranger, but not the
second arrival. The second arrival is the one that stays after the turn
boundary. `forget_always_approvals` clears permission answers before a
scheduled run, and the end of the session clears them. Nothing clears what was
written to memory.

This does not cancel the section above. The tools that change state still go
through the gate, so a loop still parks before an effect. It limits the claim of
the first table row. That gate makes sure that the first arrival is noticed. It
does not do this for all arrivals.

### The workspace's own conventions file is read into the system prompt

A Work session reads the `CLAUDE.md` file at the workspace root into the system
prompt on each turn (`session.rs`, `load_conventions`). If that file is absent,
the session reads `AGENTS.md`. This gives the content of a workspace file the
authority of the system prompt, which is above the persona prompt of the client.
This trust class is different from all other workspace reads. `local_files.rs`
returns workspace content as tool output inside a user turn or an assistant turn.
It never returns that content as system text.

This higher authority is intentional, and it agrees with the usual practice of
coding agents. The agent must obey the build commands and rules of the
repository. A harness such as Claude Code loads the same file in the same way.
Three facts limit the risk:

- The workspace belongs to the user, and the user armed the session against it.
- The session puts the content in a `<file name="...">` block. Thus the content
  has a label as file content. It does not look like an instruction from the
  operator.
- The session reads the file from the filesystem of the server. `rules.rs` and
  `hooks.rs` already read workspace configuration from that path, so the file
  adds no new reach.

Some risk stays. The user can clone a repository that the user did not write into
the workspace. That repository can have a `CLAUDE.md` that tries to control the
agent. The gate that defends the remainder of the posture still applies. The
conventions text can change a plan. But each path from that text to an
**effect** still goes through a permission card that the person answers. Thus a
hostile conventions file can mislead, but it cannot act.

### A connector call is not sandboxed

`model.rs:723` states this clearly. A connector call runs in the process of the
server. It does not run inside Seatbelt or Landlock, so the egress denial of the
sandbox does not apply to it. `run_tool` sends it to the blocking pool
(`model.rs:783`).

This architecture is intentional, not an oversight. It is the reason for the
permission gate on `reaches_third_party`. This document includes it because it
limits what the sandbox row covers. The sandbox defends `bash`. It does not
defend a connector.

## Residual risk, stated plainly

**When a person is present, the posture is sound.** Each path from injected text
to an **effect** goes through a prompt that the person answers. That property is
the important one, because an effect is the only thing that leaves the
conversation.

Not every path to the context of the model goes through a prompt. Recall from
memory, doc Q&A or a notebook has no gate and no badge. Thus text that a person
approved one time can come back in a later turn, and the person does not see it
again. The person sees the effect gate. The person does not see the second
arrival.

**When no person is present, the residual risk is a loop whose sanctioned scope
is sufficient for an attack.** Consider a loop with a scope that includes a
connector that reads and a connector that writes. Text that the loop fetched can
tell the loop to write something different. No later step can tell the
instruction from the data, because the prompt does not carry provenance.

That is the limit of the current design. It is a property of the design, not a
bug: an unattended agent that has authority to act also has authority to make a
mistake. The narrowness of the scope at creation is what limits it.

**The scope is no longer the full boundary. This paragraph said that it was until
the behavior rules landed.** The behavior rules in `whelk-server/src/rules.rs` run before the gate and
can refuse a call that the scope allows. They limit these items:

- **The rules refuse one sequence inside a sanctioned scope.** `EXFIL-001` blocks
  a call that sends data to a third party after the session reads a
  credential-shaped path. That is a pair of calls that each have approval, which
  is the shape that this section describes. A rules engine can stop it, and a
  per-call gate cannot.
- **The rules show a new host.** `FETCH-001` asks the first time a session
  reaches a new host. Thus a silent increase in reach becomes a card.
- **Two rules refuse a single call.** One applies to persistence changes and one
  applies to privilege escalation. Neither is about injection.
- **The first paid call to a connector asks** (`PAID-001`). Thus a session that
  starts to spend money does so with the answer of a person on record.

The rules do **not** limit the general case, and the paragraph above stays
correct. A loop with a scope that includes a reader and a writer can still get an
instruction to write the wrong thing. That is one sanctioned call that makes one
sanctioned effect, and no rule reads intent. `EXFIL-001` is one named pattern. It
is not a class. A session that never touches a credential-shaped filename passes
it without examination.

**An operator can add to that set and does not have to wait for this
repository**. A hook runs at the same point and can refuse a call. Thus
a team with its own detection is not limited to the five rules above.

A hook does not change the limit, and a hook sees less than a rule. **A hook sees
one call.** Its payload has the event, the session id, the workspace, the tool
and its arguments. It has no history. Each call starts a new process, so the hook
must remember a sequence itself, with the session id as the key. The built-in
rules read history, and `EXFIL-001` needs that history to fire. A hook also has
no provenance.

Hooks run at the tool gate inside the loop, so they do not apply to `POST /mcp`.
The rules also do not apply to it. A team that connects a fleet monitor to Whelk
can expect hooks to apply there. On the gateway, that wrong expectation can cause
damage.

This document states two more limits, so that nobody has to find them later.
`secret_path` is a **name** test. Thus it cannot see a credential in a file with
the name `notes.txt`. Also, the rules read only what the session itself did. They
see nothing about a second session. They also see nothing when the server restarts
between the read and the egress.

## What would change it, and what would not

- **Mark third-party content in the prompt.** This change lets the model treat
  that content as data. It is the smallest change with a real effect, because
  `push_tool_result` already knows the source. It has a cost, because it changes
  what goes to each model. The decision belongs to Duncan, not to this pass.
- **The per-connector host allowlist shipped later.** It limits where a
  connector can reach, and thus where an injected instruction can send data.
  `egress_guard` limits a connector to publicly routable addresses. The
  allowlist answers a narrower question: which public hosts each connector is
  for. The section on the allowlist above describes it.
- **Gate or badge recall.** Then text that comes back from memory, doc Q&A or a
  notebook looks different from text that a person just approved. The cost is
  lower than it seems. The connectors already declare their flags. The missing
  distinction is between a reach and the return of something that a reach
  brought in.
- **Add a rule that reads the sequence, not the call.** This shipped for the
  pair of a read followed by egress, as the section above describes. The general
  version is not possible. A rule can see that two calls occurred in an order. It
  cannot see that text from the first call caused the second call, because the
  prompt carries no provenance. Marking third-party content, the first item in
  this list, makes that visible. That decision stays with Duncan.
- **Do not build a defense out of the model.** This document states this item
  clearly. A request to the model to ignore instructions inside tool results is
  not a control, because the attack targets the model itself. Nothing here makes
  that request, and nothing must start to make it.

## Method

**State a control as conditional where the code is conditional.** The usual
error in this area is the opposite. A person finds a control with a grep for its
expected name and then describes it as absolute. Read the match arm, not the
symbol.

The pass read `main` at `6d2d5ac8`. It traced `reaches_third_party` from its
declaration through the permission gate. It read `run_tool` from start to end. It
read `TranscriptMsg`, `push_tool_result` and the code that builds the request
body, and it confirmed that no provenance goes to the model. It did a grep of
`whelk-connectors` for egress enforcement. It found the module documentation that
says the enforcement is not built.

**This pass found that last clause, and the body above says what ships today.**
The per-connector allowlist landed after this baseline. Neither
`HostPolicy` nor `fn egress` exists at `6d2d5ac8`. If this section described the
allowlist, it would describe a pass that nobody ran. That is the error that the
paragraph above names. A read of the allowlist is a new pass with a new hash.

This pass did not attack a live model with injection. It did not run a connector
from start to end with hostile content. This document is a read of the controls,
not a test of them.
