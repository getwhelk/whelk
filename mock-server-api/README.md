# Mock Whelk Server

This is a scripted replacement for the real Rust Whelk Server (design:
[`docs/server-api.md`](../docs/server-api.md)). With it, you can build and test the
app-side `WhelkHubAdapter` and the Work UI **without a real hub**. It is the
`server` mode of `whelk-mock`, the Rust binary in [`mock-server/`](../mock-server).
`ci.sh` here runs its tests, which hold it to `whelk-server/contract/` and to the
shared wire fixtures.

```bash
cargo run -p whelk-mock -- server     # defaults: --port 41235 --token dev-token
cargo run -p whelk-mock -- server --port 41236 --token my-secret
```

The mock emits **native `SessionEvent`s** (the WhelkKit/whelk-core wire
vocabulary). It has no mapping layer, the same as the real hub. The `/events`
SSE stream uses the standard SSE **`id:` field as the monotonic hub-log `seq`**.
Thus a client reconnects with `?since=<seq>` (or the `Last-Event-ID` header).
It then gets the exact backfill, and after that the live tail.

## Point the app at it

Pair the app with the mock, and name the backend. The kind prevents a paired hub
from arming as opencode. Pairing previously wrote an opencode row for all codes.
Thus a hub paired that way failed, and the failure named no cause.

```bash
bun run scripts/make-pairing-blob.ts http://127.0.0.1:41235 \
  --kind whelk_daemon --token dev-token --name "Mock Hub"
```

Paste the printed blob into the pairing field, or open the `whelk://pair` link
on the device. You can also add the row by hand in Settings. That gives the same
result now.

If you do not give `--kind`, the kind is `opencode`. An absent field always had
that meaning. Thus a code printed before the field existed still pairs in the
same way as before.

## Endpoints (see `docs/server-api.md §5`)

| Method & path                             | Notes                                                                                                            |
| ----------------------------------------- | ---------------------------------------------------------------------------------------------------------------- |
| `GET /app`                                | `{name, version, protocol}`: liveness + version/protocol handshake.                                              |
| `POST /session`                           | `{workspace, model?, mcp_servers?}` → `{session_id}`. A blank `workspace` is `400`, the same as the real server. |
| `GET /mcp/servers`                        | The `listing` in `Fixtures/wire/mcp-servers.json`. An unknown or unready name is `400`.                          |
| `GET /session/:id`                        | Metadata + current `seq`.                                                                                        |
| `GET /events?session=:id&since=:seq`      | SSE; `id:` is the seq. `since`/`Last-Event-ID` replays.                                                          |
| `POST /session/:id/message`               | `{text}`: starts a scripted turn.                                                                                |
| `POST /session/:id/permissions/:req`      | `{option_id}`: `once` / `always` / `reject`.                                                                     |
| `POST /session/:id/abort`                 | Stops the parked/in-flight turn.                                                                                 |
| `GET /session/:id/diff`                   | A canned working-tree diff.                                                                                      |
| `DELETE /session/:id`                     | Removes the session.                                                                                             |
| `POST /sync/:space/segments`              | `{conversation, device, seq, sealed}` → `{cursor}` (from 0). 64-hex tags, base64 `sealed`.                       |
| `GET /sync/:space/segments?since=&limit=` | `{segments:[{cursor,conversation,device,seq,sealed}], next}`. Pages from `since`.                                |
| `POST /sync/:space/segments/batch`        | `{segments:[{conversation, device, seq, sealed}]}`, 1 to 500 → `{cursors}`. One bad segment refuses the batch.  |
| `POST /sync/links`                        | → `{link, expires_in}` (600s). Opens a device link.                                                              |
| `PUT /sync/links/:link/:slot`             | `{data}` (base64). Slots fill in the order `commitment,holder,joiner,wrapped`; write-once (`409`).               |
| `GET /sync/links/:link/:slot`             | `{data}` (base64, or `null` until written). `404` when the link is gone.                                         |
| `DELETE /sync/links/:link`                | Closes the link (`202`).                                                                                         |

**Every** request must have `Authorization: Bearer <token>`. If it does not,
the mock answers 401. This is the auth-on-by-default posture from the design.

The `/sync/*` routes are the segment store for cross-device sync and the device
link relay (WHK-123). The mock keeps them in memory, as a copy of
`whelk-server/src/sync_store.rs`. Thus you can test the client screens without a
real server. The mock checks shapes (the 64-hex space and tags, the slot order,
the write-once rule). It does not verify the sealed bytes, because the server
also never holds a key.

## Scripted turn

`POST /message` streams this sequence:

1. `message_start`.
2. Intro `message_delta`s.
3. A `bash` `tool_call_start`/`update`.
4. A `permission_request` that **parks the turn** until
   `POST …/permissions/:req` answers it.
5. On `once`/`always`, `tool_call_end(completed)` + result text. On `reject`,
   `tool_call_end(cancelled)` + a "won't run it" line.
6. `message_end(natural)`.
7. `done`.

Magic strings in the message change the path:

- `!notool`: the mock answers with text only, and makes no tool call.
- `!error`: the mock emits an `error` event in the middle of the turn
  (`message_end(error)` + `done`).
- `!test` or the words "run the tests": the bash call is `cargo test --workspace`. After approval, the
  mock writes the test output as `tool_call_output` lines, one per
  `--output-step` milliseconds (default 400). It then waits `--output-hold`
  milliseconds (default 1000) before `tool_call_end`. A client shows live
  output only before the call ends, so a screenshot capture sets a long hold.
- `!delegate` or the words "in parallel": the mock makes a `delegate` call that starts two child
  sessions. It writes `child_session_start` for each child, then
  `child_session_end` for each child, one per `--delegate-step`
  milliseconds (default 1500). Each child is a real session on the mock, so a
  client can open it and read its prompt and answer.
- `!test`: the bash call is `cargo test --workspace`. After the approval, the
  mock streams its output as `tool_call_output` events, one line per
  `--output-step` milliseconds (default 400), and then ends the call.

`--alias "<phrase>=<trigger>"` adds a trigger to every message that contains the
phrase. Give it more than one time for more than one alias. Thus a test that
shows the prompt, such as the Google Play capture, sends plain words and still
reaches a scripted path. `--no-mcp-servers` makes `GET /mcp/servers` answer an
empty list, so the arm sheet shows no MCP section.

A `POST …/message` can arrive **while a turn is in flight**, and also while the
turn is parked on a permission. The mock then handles it as a mid-turn
**steer**. The adapter's `steer(_:)` drives the same endpoint. The mock answers
`{ok: true}`, with no `steered` field, because the hub never had one. It emits
**nothing into the stream** for the steer. It runs the text as the **next
turn** after the current turn ends, and a fresh `turn_accepted` announces it.
The real hub does the same: it puts the message in a queue. It never emits a
`user` event for a message, because the app records the user's side of the
record itself. The contract (`whelk-server/contract/emitted-events.json`, `steer`)
pins that behavior, and both suites assert it.

## Quick manual drive

```bash
SID=$(curl -s -XPOST -H "Authorization: Bearer dev-token" -d '{"workspace":"/tmp/whelk-mock"}' :41235/session | jq -r .session_id)
curl -sN -H "Authorization: Bearer dev-token" ":41235/events?session=$SID&since=-1" &   # watch events
curl -s -XPOST -H "Authorization: Bearer dev-token" -d '{"text":"check the system"}' :41235/session/$SID/message
# grab the request_id from the permission_request frame, then:
curl -s -XPOST -H "Authorization: Bearer dev-token" -d '{"option_id":"once"}' :41235/session/$SID/permissions/<req>
```

## Replay a stored archive

The fixture can serve a real session in place of its scripted session. Export a
session from a Whelk Server with `whelk sessions export <id> --out session.json`.
Then do one of these:

- Start the mock with the archive.
- Give the archive to the mock while it runs.

```
cargo run -p whelk-mock -- server --archive session.json
curl -s -XPOST -H "Authorization: Bearer dev-token" -d @- :41235/session/import <<< "{\"archive\": $(cat session.json)}"
```

The events of the archive become the log of the session from position 0.
`GET /session/:id` gives the id, model, workspace and policy of the archive.
`GET /events?session=:id&since=-1` replays the archive exactly. A client that
runs against the mock then folds the same conversation that the server recorded.

## Not modeled (deliberately)

The mock has no real sandbox, no real model calls and no persistence across
restarts. It is a protocol fixture, not the hub. The real hub is `whelk-server`
(Rust; Seatbelt on macOS, Landlock and seccomp on Linux; an OpenAI-compatible
client and proxy). This fixture is older than the real hub. RD-859 pinned the
two to one contract, and a stored archive replays through the fixture (RD-1063).
