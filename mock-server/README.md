# Mock inference server and mock Whelk Server

`whelk-mock` is one small Rust binary on the same tokio and hyper stack as
Whelk Server. It has two modes:

- `whelk-mock inference` speaks OpenAI-compatible `/v1` with SSE streaming. The
  simulator and the UI tests use it in place of real inference. This page
  describes it.
- `whelk-mock server` is a scripted Whelk Server.
  [`mock-server-api/README.md`](../mock-server-api/README.md) describes it.

## Run it

```bash
scripts/mock-server.sh start      # inference on 41234, 5 ms per token, for the UI tests
scripts/mock-server.sh stop
cargo run -p whelk-mock -- inference --port 41234             # by hand
cargo run -p whelk-mock -- inference --port 41234 --delay 5   # ms per token (default 25)
```

`scripts/mock-server.sh bin` builds the binary and prints its path, for a
script that starts the mock on another port.

> **Port convention: use 41234 for development.** The default 1234 collides
> with a real LM Studio if one runs. Requests then go to LM Studio, and they
> start real inference. The UI tests (`WhelkUITests`) expect the mock on
> `127.0.0.1:41234`. `scripts/mock-server.sh start` refuses to start when the
> port is already in use.

`GET /__fingerprint` answers the SHA-256 of the running binary, its pid and its
delay. `precheck.sh` compares the hash with the binary that this tree builds,
so a run never tests against a stale mock.

## Connect from Whelk

- **Simulator**: add a server with base URL `http://127.0.0.1:41234`. The
  simulator uses the loopback of the Mac.
- **Real device**: use the LAN or VPN address of your Mac, for example
  `http://mac-studio.local:41234`.

## Pair the mock as an agent server

In Whelk, you set up an agent through pairing. Paste (or scan) a setup blob.
Whelk then probes the candidate routes of the blob, and it uses the first route
that answers. The mock answers a GET to its base with a 404. The prober counts
that answer as reachable. Thus the mock pairs without an extra route.

Use `scripts/make-pairing-blob.ts` to generate a blob that points at the mock:

```bash
bun run scripts/make-pairing-blob.ts http://127.0.0.1:41234 --name "Mock Work Server"
```

It prints the base64url blob and the full deep link, for example:

```
whelk://pair?blob=eyJ2ZXJzaW9uIjoxLCJ1cmxzIjpbImh0dHA6Ly8xMjcuMC4wLjE6NDEyMzQiXSwibmFtZSI6Ik1vY2sgV29yayBTZXJ2ZXIifQ
```

Paste the blob into the pairing field (Onboarding → "Pair with your server", or
Settings). Or open the `whelk://pair` link on the device, which opens the
pre-loaded sheet directly. Add `--token <t>` for a server that a token
protects. You can also list several URLs (LAN, tailnet, `.local`). Whelk tries
them in order. The `PairServerUITests` paste-to-pair E2E test does exactly this.

The blob names its backend. `--kind whelk_daemon` pairs a Whelk hub. If you do
not give the flag, the kind is `opencode`. An absent field always had that
meaning, and every code printed before the field existed still has it. Pairing
previously wrote an opencode row for all codes. Thus a paired hub armed as
opencode against a hub, and it failed with no cause named:

```bash
bun run scripts/make-pairing-blob.ts http://127.0.0.1:41235 \
  --kind whelk_daemon --name "Mock Hub"
```

A Whelk Server row arms only when it has a workspace. A code names a workspace
with `--workspace /path/on/the/server`. A code without that flag pairs a row
that opens plain chats. The row stays that way until a person types the
workspace in the settings of the row (RD-891).

## Models

**The first row is necessary for the tests.** A seeded UI test reads
`/v1/models` and sends to the model that comes back first. Thus the plain model
must stay at the top. If one of the other two models is first, four tests run
against reasoning deltas or a deliberately slow stream, and nothing reports it.
The number is four and not five, because the fifth seeded test sends `!hang`.
That trigger never streams a reply, so the model name has no effect on that
test. `the_model_list_puts_the_plain_model_first` in `tests/inference.rs` fails
if the wrong model is first. Thus this paragraph is a note, not a rule that you
must hold. You can add a fourth model
safely anywhere below the first.

| Model                     | Behavior                                                                             |
| ------------------------- | ------------------------------------------------------------------------------------ |
| `whelk/mock-7b`           | Streams a canned markdown-rich reply (code fence, list, bold, quote) token by token. |
| `whelk/mock-reasoning-8b` | The same, after `reasoning_content` deltas. It tests the collapsible thinking UI.    |
| `whelk/mock-slow-70b`     | ≥200 ms per token. It tests the stop button and the slow-stream UX.                  |

## Failure triggers

Put one of these triggers anywhere in your message to simulate a failure:

| Trigger     | Result                                                                                                                                                                  |
| ----------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `!error500` | HTTP 500 with a JSON error body                                                                                                                                         |
| `!error401` | HTTP 401. It tests the bad-API-key path                                                                                                                                 |
| `!drop`     | The stream stops halfway with a clean close: no `finish_reason`, no `[DONE]`. This is the polite VPN-drop case. Whelk must keep the partial reply and show a drop error |
| `!resume`  | With `X-Whelk-Turn`, the answer is held and cut halfway. `GET /v1/chat/turns/<turn>?since=` sends the rest after `--resume-delay` ms                                     |
| `!hang`     | The server never answers the request. It tests timeouts                                                                                                                 |
| `!tool`     | Streams a `get_tide` tool call (start/fragments/finish). P1 renders it inert                                                                                            |
| `!artifact` | Replies with a fenced `html` block. It feeds the artifact preview and the gallery                                                                                       |
| `!long`     | Streams a reply of about 20 KB with Swift code blocks, 2 ms per token. The speed test uses it                                                                           |

Every streamed response ends with a usage chunk (`prompt_tokens` and others)
before `[DONE]`. This is the same shape as LM Studio.

`!hang` never releases its handler. Thus the request stays open for the life of
the process. That is the correct function of the trigger. The log below names
the trigger, because a real stall also shows as a request with no closing line.

## Read the log

Each request writes an opening line and a closing line. A stream also writes two
lines of its own:

```
2026-08-07T16:00:51.419Z --> #2 POST /v1/chat/completions  [in flight 1]
2026-08-07T16:00:51.421Z ... #2 stream open  [streams 1]
2026-08-07T16:00:51.423Z <-- #2 POST /v1/chat/completions streaming 200 4ms  [in flight 0]
2026-08-07T16:00:51.872Z === #2 stream closed 451ms  [streams 0]
```

| Mark  | Meaning                                                                      |
| ----- | ---------------------------------------------------------------------------- |
| `-->` | the request arrived                                                          |
| `<--` | the handler returned. `streaming` means that the server still sends the body |
| `...` | a stream opened, or a note about the request (`!hang`)                       |
| `===` | a stream finished: `closed`, `errored`, or `cancelled by the client`         |
| `~~~` | the heartbeat, every 15 seconds                                              |

**A `-->` with no `<--` is a stalled request.** The heartbeat names each open
stalled request and its duration:

```
2026-08-07T16:01:05.426Z ~~~ alive  [in flight 1, streams 0]  open: #5 POST /v1/chat/completions 13277ms
```

The heartbeat prints when a request is in flight and also when none is. That is
deliberate. A heartbeat that stopped when the server was idle would make a
healthy server and a stopped server look the same. The heartbeat exists to show
the difference between the two.
