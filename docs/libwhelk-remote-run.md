# The libwhelk remote-run contract (ABI 4)

This document defines the JSON that the libwhelk remote coding run carries. Every
libwhelk consumer uses it: the Rust crate, the Python, JS and Node bindings, and
any other C-ABI caller. A consumer builds a run request and parses the events and
the result from this document alone. A consumer must not read whelk-server source
to learn these shapes.

`libwhelk/include/libwhelk.h` defines the C functions. This document defines the
JSON those functions pass. The two move together. This document is pinned to
`WHELK_ABI_VERSION`, which is 4. A consumer reads the loaded ABI with
`whelk_abi_version()` and compares it with the header constant.

## The remote coding run

The server clones a repository, runs its own agent on its own hosted model in an
ephemeral sandbox, and returns the edited tree as a diff. The server never pushes.
The run has four steps: start, read the events, read the result, free. A consumer
that wants only the result can skip the events.

## The server address

Each call takes a server address as JSON. The shape is:

```json
{ "base_url": "http://host:41235", "token": "..." }
```

- `base_url` (string, required): the address of the Whelk Server.
- `token` (string, optional): the pairing token. Omit it or leave it empty for a
  server that needs none.

## Model discovery

`whelk_models(server_json)` returns the models that the server serves, routes
included. The shape is:

```json
{ "models": [{ "id": "whelk/qwen3-coder", "cloud": false }] }
```

- `id` (string): the model identifier to put in a run config `model` field.
- `cloud` (boolean): true when the route exits to a cloud provider. false for a
  local or LAN model.

## The run config

`whelk_run_start(server_json, request_json, error_json_out)` takes the run config
as `request_json`. The shape is:

```json
{
  "git": { "remote": "https://...", "base": "main", "branch": "feature/x" },
  "clone": { "token": "...", "expires_in_secs": 900 },
  "mcp": {
    "url": "https://...",
    "token": "...",
    "name": "tracker",
    "expires_in_secs": 900
  },
  "egress_allowlist": ["host:port"],
  "model": "whelk/qwen3-coder",
  "agent": "...",
  "platform": "linux",
  "task": "Describe the change to make.",
  "budget": { "max_iterations": 20, "max_spend_micros": 0, "max_tokens": 0 }
}
```

- `git` (object, required): the repository to clone.
  - `remote` (string): the clone URL.
  - `base` (string): the base branch or ref.
  - `branch` (string): the working branch for the run.
- `clone` (object, optional): a grant to clone a private repository.
  - `token` (string): the git host token.
  - `expires_in_secs` (integer, optional): the lifetime of the grant.
- `mcp` (object, optional): one MCP server the run may call.
  - `url` (string): the MCP address.
  - `token` (string): the MCP token.
  - `name` (string, optional): the name the run uses for the server.
  - `expires_in_secs` (integer, optional): the lifetime of the grant.
- `egress_allowlist` (array of strings, optional): each entry is `host:port`. The
  sandbox denies every other host.
- `model` (string, optional): the model id from `whelk_models`. The server picks a
  default when this is absent.
- `agent` (string, optional): the agent the server runs.
- `platform` (string, optional): the run target. Set it to `"linux"` for a Linux
  sandbox, or `"macos"` for a macOS VM with Xcode. The default is `"linux"`. The
  server refuses `"macos"` when it has no macOS runner, and the refusal names how
  to enable one.
- `task` (string, required): the instruction for the run.
- `budget` (object, required): the limits that stop the run.
  - `max_iterations` (integer): the maximum number of agent steps.
  - `max_spend_micros` (integer, optional): the maximum spend, in millionths of a
    dollar. 0 means no spend limit.
  - `max_tokens` (integer, optional): the maximum token count. 0 means no token
    limit.

`whelk_run_start` returns a run handle, or null when the run did not start. On a
null return, `*error_json_out` holds the error JSON when the pointer is not null.

## The event stream

`whelk_run_next_event(run)` blocks and returns the next event. It returns one of
three shapes:

```json
{ "event": { "type": "message_delta", "channel": "text", "text": "..." } }
```

```json
{ "end": true }
```

```json
{
  "error": {
    "reason": "api_key_rejected",
    "sentence": "...",
    "underlying": "..."
  }
}
```

- `{ "event": ... }` carries one session event. The event is an object. Its `type`
  field is the event kind.
- `{ "end": true }` marks the end of the stream.
- `{ "error": ... }` marks a failure. `reason` is a snake_case code or null.
  `sentence` is a human sentence. `underlying` is a transport detail or null.

The `type` field names the event. The kinds are `message_start`, `message_delta`,
`message_end`, `tool_call_start`, `tool_call_update`, `tool_call_output`,
`tool_call_end`, `child_session_start`, `child_session_end`,
`child_session_waiting`, `permission_request`, `permission_resolved`,
`agent_boundary`, `prompt_queued`, `prompt_dequeued`, `turn_accepted`,
`context_snapshot`, `verdict`, `card_edit`, `hunk_reverted`, `error` and `done`. A
consumer that meets a kind it does not know must keep the event and ignore it, not
fail.

The full event schema is the wire contract that the golden fixtures pin:
`WhelkKit/Tests/WhelkKitTests/Fixtures/wire/samples.jsonl`. A consumer that needs
a field of a specific event reads it there.

## The result

`whelk_run_result(run)` blocks until the run loop finishes, then returns the
result. The shape is:

```json
{
  "diff": "...",
  "stop_reason": "done",
  "metering": { "prompt_tokens": 0, "completion_tokens": 0, "iterations": 0 }
}
```

- `diff` (string): the edited tree as a unified diff. The server never pushes it.
- `stop_reason` (string): one of `done`, `budget`, `time` and `error`.
  - `done`: the agent finished.
  - `budget`: the spend or token budget stopped it.
  - `time`: the time limit stopped it.
  - `error`: a failure stopped it.
- `metering` (object): the cost of the run.
  - `prompt_tokens` (integer): the prompt tokens the run used.
  - `completion_tokens` (integer): the completion tokens the run used.
  - `iterations` (integer): the agent steps the run took.

`whelk_run_result` returns `{ "error": { ... } }` instead when the result could
not be read. The error object has the same shape as a stream error.

## Cancel and free

`whelk_run_cancel(run)` stops the run loop. `whelk_run_free(run)` ends the session,
which tears the sandbox down and drops the grants, then frees the handle.

## Memory

Each call that returns `char *` returns memory that the library allocated. The
caller frees it with `whelk_string_free` and never with the C `free`. The Rust
crate owns its own memory and needs no free call.

## Versioning

This contract is ABI 4. A field is added to an event, never renamed and never
removed, so a consumer keeps working across a core change. The ABI number moves
only when a C signature changes. A consumer pins a libwhelk version and reads this
document for that version.
