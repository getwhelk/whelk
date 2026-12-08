# Whelk Server as a harness

A harness is the part between a model and the world. It records what the model
was asked and what it answered. It runs the tools that the model calls. It also
lets you run the same session again against a different model, to see what
changed. Whelk Server is that harness for the models you run, on hardware you
own.

This guide is five pages in one. Each page has an example that you can run.
Each page also tells where the built part stops. A guide that tells about a plan
looks the same as a guide that tells about a product, until you try it.

## 1. Record a session

Every Whelk conversation is an append-only log of events, in the format that
[the record](#record) tells about. The location of that log depends on who runs
the session.

A personal session is a session that you drive from an app. The device records
it. The app writes and seals every event. The copy of that session on the server
is temporary. By default, the server writes nothing of it to disk. Thus, a
restart of the server loses nothing, because the device holds the record. An
operator can set `WHELK_SERVER_PERSIST_PERSONAL_SESSIONS=true`. Then the server
keeps the transcript and the log of each personal session under
`WHELK_SERVER_SESSIONS_DIR` until the session ends, so a restart does not lose
the context that the model reads.

The server can host a session on its own, as a loop or a schedule. The server
records that session. When a loop or a schedule is armed, the server writes the
record of the session and all events until then under `WHELK_SERVER_SESSIONS_DIR`.
The default is `~/.whelk/sessions`. The server then writes each new event to the
same location. Each session is one file of JSON Lines, with one event on each
line. Each line has the shape that the wire uses, plus its position and the
millisecond when the server added it:

```
{"seq":12,"at":1757100000123,"event":{"type":"message_delta","message_id":"a3","channel":"text","text":"three files"}}
```

After a restart, every hosted session comes back with its history. The server
arms a schedule again from its record. A loop that was in the middle of a run
when the server stopped does not continue.

The operator controls retention, and the client is the key. With
`WHELK_SERVER_SESSION_RETENTION=pulled`, the default, the server keeps a hosted log
until the owning client says that it holds every position. The app does this
with `POST /session/:id/ack`. Only after that do `WHELK_SERVER_SESSION_KEEP_DAYS`
(30) and `WHELK_SERVER_SESSION_KEEP_MB` (512) apply. With `forever`, the server
keeps every log. The server never removes a session that loops, that has a
schedule, or that waits on a question.

To see what the server holds and make a copy:

```
whelk sessions ls
whelk sessions export ses_7f3a --out reference.json
```

The export is a versioned archive. It contains the description of the session,
the prompts in order, and every event with its position and time. It also
contains the seals, where the record has them. Whelk removes the shapes of
credentials from all text in the archive. `--redact` names more event fields to
make blank. The bearer of the server is never in the archive.

## 2. Replay it against a second endpoint

A replay sends the prompts of a recorded session to a second model. It then
scores the answers against the record. The replay does again nothing that the
recorded session did. When the model asks for a tool call, the replay answers it
from the recorded result. Thus, a replay runs no command, reads no file and
reaches no service. Only the model runs.

```
whelk sessions export ses_7f3a --out reference.json
whelk sessions replay reference.json \
  --model box/qwen3-32b \
  --endpoint http://box.local:1234 \
  --judge box/qwen3-8b \
  --out report.json
```

`--model` is the candidate. `--endpoint` names an OpenAI-compatible server for
the candidate. Without `--endpoint`, the candidate runs on the upstreams of the
server. `--judge` names a second model. The judge reads each answer next to the
recorded answer and gives one verdict, pass or fail, on one criterion. If the
judge answers in a different shape, the result is no verdict, not a pass.

The report is one table for each task type:

```
task      model            turns  exact  judged  human   tokens    latency  ttft     cost
code      box/qwen3-32b       14    21%     79%    67%     18320    1420ms    210ms  local
```

- `exact` is the percentage of answers that agree with the recorded answer,
  after Whelk ignores differences in whitespace and case.
- `judged` is the pass rate of the judge.
- `human` is the percentage of answers that agree with what a person said the
  answer must be, where a person said so. An accepted answer is the target as
  recorded. A corrected answer has the correction as its target.
- `cost` is the cloud price where the candidate is a cloud model, and `local`
  where it is not.

The verdicts of a person come from the record. In the terminal client, the
command palette has three commands: "Mark the last answer good", "Mark the last
answer bad" and "Correct the last answer". Each command writes a `verdict` event
to the log, bound to the message that it judges. The server adds who judged it, which model
answered, the route that the answer took, and the sources that the turn read.
You can get the judged answers of a session as a dataset:

```
whelk sessions dataset ses_7f3a --out judged.jsonl
```

The dataset has one line for each judged answer. It also has one preference
pair, chosen over rejected, for each correction. Whelk reads it from the log
only, so a second tool can read it without help.

Behind the command line, a replay is `POST /replay`. The body contains the
archive, the candidate and an optional judge. The answer contains the report,
and the record of the candidate as an archive. The server removes the session of
the candidate after it writes the report. `--out` keeps both.

## 3. Write a tool definition

An MCP server supplies each tool that a model can call, and Whelk Server hosts
that MCP server. A tool definition is a file that declares one such server. It
tells where the server runs, which tools it supplies, and what it needs to run.
The file is a plugin manifest.

```
{
  "version": 1,
  "id": "tickets",
  "name": "Ticket tracker",
  "author": "Ada",
  "transport": { "kind": "stdio", "command": "tickets-mcp", "args": ["--read-only"], "network": false },
  "tools": [
    { "name": "search", "description": "Find tickets by text.", "reaches_third_party": false },
    { "name": "read", "description": "One ticket in full.", "reaches_third_party": false }
  ],
  "auth": [
    { "env": "TICKETS_TOKEN", "description": "A read-only token from the tracker's settings page." }
  ]
}
```

- `transport` is one of two things. It can be a program that the server starts
  over stdio. That program runs in the sandbox, and its network is closed
  unless the operator opens it by name in `WHELK_MCP_STDIO_NETWORK`. Or it can
  be a remote endpoint, `{ "kind": "remote", "url": "…" }`.
- `tools` declares what the server can supply. The live server can supply a tool
  that the manifest does not declare. Whelk Server then refuses that tool by
  name. Thus, the file is the contract, not a description.
- `auth` names the environment variables that the server needs. For each
  variable, it tells a person what it is, before the person types a value.

To install the manifest, name the file on the server:

```
WHELK_MCP_MANIFESTS=/etc/whelk/plugins/tickets.json
```

The manifest installs into each session when the worker of the session starts.
Its tools are available to the model of the session. The transcript shows a
badge on each call, with the tier of the manifest:

- `unsigned` for a file with no signature
- `community` for a file signed by a key that the operator did not list
- `verified` for a file signed by a key named in `WHELK_PLUGIN_ROOTS`.

The signature is a fingerprint over every field above. Whelk Server refuses a
file that somebody changed after the signature. It does not install that file at
a lower tier.

To share the manifest with a team, give the file to the team. Every server that
names the file supplies the same tools under the same id. Whelk Server refuses
by name an id that is the same as a built-in connector or an earlier manifest.
Two commands read and sign the file the same way that a server does:

```
whelk plugin check tickets.json
whelk plugin sign tickets.json --key plugin.key --out tickets.signed.json
```

`check` prints the id, the transport, the tools, what the server needs, and the
tier for the installation. It refuses by name what a server refuses. `sign`
reads a 32-byte Ed25519 seed from the file that `--key` names, never from an
argument. It prints the public key to list in `WHELK_PLUGIN_ROOTS`.

There are two shorter forms for a server that you already run and do not need to
describe. `WHELK_MCP_SERVERS` takes `id=endpoint` pairs. `WHELK_MCP_STDIO_SERVERS`
takes `id=command and its args` pairs. Both forms reach the gateway of the
server, not a session, and both need `WHELK_GATEWAY_ENABLED=1`.

Know one limit of the gateway before you build on it. Hooks run on the gateway
as they run in a session. But nobody can answer a permission card on the
gateway, so a rule that asks refuses the call there. Thus, the gateway refuses a
call that carries a URL, `web_fetch` or `browser`, because the rule for a new
host asks. A manifest installs into a session, so it does not have this limit.

## 4. Embed with libwhelk

libwhelk is a C library over the core of Whelk, with bindings for Python, Bun
and Node. The bindings are Apache-2.0. The library is compiled, and the macOS
build is signed and notarized. The library runs no model. Its ABI is eight pure
functions and a client for the Whelk Server that you run.

The pure functions do these tasks:

- fold an event log into a transcript
- decode a pairing code
- parse a slash command
- read the version
- change an exported session into its replay script
- score the answers of one session against the answers of another.

The client lists the models that your server supplies, and it streams a chat
completion from one of them. It also starts, follows and cancels a Work session
on the server.

```
import whelk
from whelk.partner import Partner

turns = whelk.replay_script(open("reference.json").read())
report = whelk.score(open("reference.json").read(), open("candidate.json").read())
print(report["exact_match"], report["human"])
```

```
import { readFileSync } from "node:fs";
import { replayScript, score } from "@getwhelk/core-node";
import { Partner } from "@getwhelk/core-node/partner.js";

const turns = replayScript(readFileSync("reference.json", "utf8"));
const report = score(readFileSync("reference.json", "utf8"), readFileSync("candidate.json", "utf8"));
```

`score` needs no server. It puts the turns of the two archives in pairs by
position. It reads the exact match, and the human target where a target was
recorded. It also reads the tokens, latency and time to first token of the
candidate from its record.

Only the server can do a replay that runs a model, from the command line or from
a seat. The replay creates a session and runs a model, and the caller must have
permission to run that model. A partner grant reaches the inference routes only.
The `Partner` client of the package has a `replay` method, but Whelk Server
refuses a replay that a partner grant asks for. A partner app uses libwhelk to
score. Export the reference and the candidate with `whelk sessions export`. Then
read the report with no server at all.

`Partner` is the HTTP client of the package over the partner routes. You make it
with a server address and a grant. It refuses to start with no address:

```
partner = Partner("https://box.tail.ts.net:4096", grant)
answer = partner.chat("box/qwen3-32b", [{"role": "user", "content": "hi"}])
```

A grant is a scoped credential that the server makes for a named partner app.
It names the specific models that the app can call, and nothing else. It has a
rate and an expiry. It reaches the inference routes only: no session, no
connector and no event stream answers to it.

```
whelk partner grant --partner tickets --model box/qwen3-32b --expires 86400
```

The library never opens your record. You give it events that you already read,
or an archive that you already exported.

## 5. The contract with no server

A partner app uses libwhelk and a grant that a Whelk Server makes. Sometimes the
person has no server, or the app cannot reach the server. Then the app can talk
directly to an inference endpoint that the person owns. On that path, the
partner app has no record, no tools, no connectors and no grant. The partner app
tells which of these it does not have. It never uses a cloud that the partner
runs as an alternative. If the person also has no endpoint, the partner app
shows how to install a Whelk Server and does nothing else.

The Whelk app has a direct path too, but it is different. On that path, the
Whelk app keeps its record on the device, and it has no server tools or
connectors. With no endpoint, the Apple clients and the Android `play` channel
can use the on-device model that the operating system supplies.

Whelk holds the two halves of that contract in different ways. The design of the
grant holds the grant half. A server makes each grant, and Whelk verifies the
grant against the key of that server. Thus, a partner app cannot hold a
credential without a server behind it. The SDK terms make the no-cloud half an
obligation of the partner. Nothing in the token flow can enforce that half, so
the partner program checks it in review.

## What this guide does not describe

Whelk Server drives two agents: its own agent, and the dsh harness. It drives
dsh over the Agent Client Protocol. The operator names the dsh program in
`WHELK_ACP_DSH_COMMAND`, and `POST /session/dsh` starts a session on it. This
guide does not describe that route. It is not part of the public surface.
