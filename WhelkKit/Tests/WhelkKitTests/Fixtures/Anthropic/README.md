# Anthropic Messages-API SSE fixtures

These fixtures are different from the OpenCode fixtures, which come from a live
`opencode serve`. These fixtures are **synthesized from Anthropic's documented
Messages-API streaming format** (`POST /v1/messages`, `stream: true`). The wire
shape is stable and public. Cloud is the opt-in escape hatch of tenet 4. Thus
nobody used a live key to capture these fixtures. If the event shapes drift,
capture them again from a real stream (any `api.anthropic.com`-compatible host).
Keep them representative, not exhaustive. `whelk-core/tests/anthropic_chat.rs`
reads each stream through the core `AnthropicStreamDecoder`.

- `anthropic_text_turn.sse`: a plain text answer. The sequence is message_start
  → text block → deltas → stop (end_turn) + usage → message_stop. It includes a
  `ping`, which proves that the parser tolerates it.
- `anthropic_tool_turn.sse`: a text preamble, then a `tool_use` block that
  streams `input_json_delta` fragments. The stop_reason is `tool_use`.
- `anthropic_error.sse`: an `overloaded_error` in the middle of the stream,
  after message_start.
