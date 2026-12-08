# Shared wire fixtures

Each file here is the **single, language-neutral** source of truth for one
thing that every client must agree on.

`samples.jsonl` is the persisted `SessionEvent` wire format. It has one
canonical JSON object on each line, and it covers every event-type tag. **All
three** suites load it:

- Swift: `SessionEventCodingTests.sharedWireFixtures` (through `Bundle.module`)
- Rust: `whelk-core/tests/wire_format.rs::shared_wire_fixtures_round_trip`
  (through a repo-relative path, `../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/`)
- Kotlin: the `SessionEventCodingTest` of `android/core` (through the same
  repo-relative path)

`fold-state.json` is the **folded state** that `whelk_core::projection` makes.
It is one canonical `TranscriptState`, with every field of every type set to a
value. Three suites load it:

- Rust: `whelk-core/tests/fold_state.rs`
- Swift: `FoldStateFixtureTests`
- Kotlin: the `FoldStateFixtureTest` of `android/core`

**This file exists because `samples.jsonl` covers events and says nothing about
the output of the fold** (RD-686). Both client decoders ignore the keys that
they do not name. Thus, if the fold makes a field and a mirror omits it, the
decoder drops the field and reports nothing. RD-631 added
`TranscriptMessage.mentions` and updated the Swift mirror, but not the Kotlin
mirror. Every suite stayed green. Android would have decoded every transcript
correctly and shown no mention, on a record that held mentions.

Each suite pins the key set and then reads every field through its own mirror.
The pin makes the suite a gate. When a person adds a field to the Rust struct,
the fixture regenerates, the key sets change, and all three suites fail at the
same time. The field reads catch a key that the fixture has and a mirror does
not name. The pin alone does not find that problem.

**The pin goes into the nested types that exist only in the projection**:
`TranscriptBoundary`, `QueuedPrompt`, `TurnState` and `ToolCallView`. It stops
there on purpose. If a nested type is also an event type, `samples.jsonl` above
already holds it. A second pin would be a second list to keep aligned with the
first.

**The Rust half also does a round trip.** It decodes the fixture and encodes it
again. The other two halves cannot do this. `TranscriptState` is not
`Encodable` on the Swift side, and the Kotlin mirror is a read model. Thus
their half of the coupling is the key-set pin, not a re-encode.

**The Rust half generates the fixture.** `fold_state.rs` builds the canonical
value from the types of the core. It asserts that the committed file is equal
to the serialized value. Thus, if a person adds a field to `TranscriptState`,
that test stops compiling before the field can become a silent gap anywhere
else. Regenerate the file. Do not edit it by hand.

**Every field has a value on purpose.** `mentions`, `started_at_ms`,
`not_before`, `parts` and the `SessionError` options carry
`skip_serializing_if`. A default value would omit the key, and then the fixture
would prove nothing about that key.

`unknown-values.jsonl` is the other half of the unknown-event contract. Each
line is a known event that carries a **value** that this build has no name for
(a role, a channel, a stop reason, a tool status), or that has no error code.
Android once wrote an `error` event with no `code` (WHK-1580), so a missing code
reads as `unknown`. Every closed wire enum gets
only new cases. Thus each line must decode to its named event, with the enum
field read as `unknown`, and must never fail. The same three suites that load
`unknown-events.jsonl` load this file. RD-841 is the reason for this file. A
fold became empty when one `message_end` carried a newer stop reason. A skip of
the row would have written a false cut-off into the record, and a refusal made
the conversation blank.

`protocol.json` holds the wire protocol number. **Six** implementations declare
it:

- the hub (`whelk-server/src/http.rs`)
- the Apple client (`WhelkHubAdapter.expectedProtocol`)
- the Kotlin client (`WhelkHubAdapter.EXPECTED_PROTOCOL`)
- the Rust streaming client (`whelk-server-client/src/lib.rs`)
- the mock (`mock-server/src/server_api.rs`)
- the demo (`demo/hub/src/lib.rs`)

`mcp-servers.json` is the contract for named MCP servers (WHK-1269).
`whelk-server` makes the `GET /mcp/servers` answer from `entries` and makes sure
that it is equal to `listing`. The Rust client (`whelk-server-client`), Swift
(`NamedMcpServersTests`), Kotlin (`HubNamedMcpServersTest`) and `whelk-mock` each
read `listing` and check the result. Each client also changes `picked` into the
`mcp_servers` that it sends on `POST /session`, and checks that the result is
equal to `mcp_servers`. The order is the order of the listing, and a server that
is not healthy is left out.

`text-tool-calls/` is the contract for a tool call that a model writes as text
(WHK-1268). Some servers do not change the Qwen3-Coder form
(`<tool_call><function=...>`) or the JSON form (`<tool_call>{...}</tool_call>`)
into OpenAI `tool_calls`. The chat stream mapper in whelk-core then finds the
call in the text. Each `.sse` file is one chat stream.
`qwen3.8-two-reads.sse` is a real stream from `qwen3.8-27b-mlx` on LM Studio.
`expected.json` gives the text, the tool calls and the stop reason for each
stream. Three suites send each stream through `ChatStreamDecoder` in chunks of
different sizes, and compare the result with `expected.json`:

- Rust: `whelk-core/tests/text_tool_calls.rs`
- Swift: `RustStreamDecoderTests` in `WhelkTests`
- Kotlin: the `TextToolCallFixtureTest` of `android/core`

`approval-rungs.json` is the contract for the approval ladder (WHK-1270).
`whelk-server` checks its `LADDER` and its default rung against `rungs` and
`default`. The Rust client (`whelk-server-client`), Swift (`ApprovalRungTests`)
and Kotlin (`HubApprovalRungTest`) check their own list and the rung that the
arm screen selects first. Each client decodes `unknown` to no rung, and sends
the picked rung as `policy` on `POST /session`.

`openai-chat.json` is the OpenAI-compatible chat adapter (WHK-1470). It holds
the chat, models and resume requests, the model lists, the failures with their
stored reasons, and the turn endings. whelk-core builds and classifies each
case once:

- Rust: `whelk-core/tests/openai_chat.rs` reads every section.
- Swift: `OpenAIChatFixtureTests` in `WhelkTests` reads the requests, the model
  lists and the failures through `RustChatWire`.
- Kotlin: the `OpenAIChatFixtureTest` of `android/core` reads the same sections
  through the mapping of `OpenAICompatAdapter`.

`client-failures.json` is the failure table for each adapter (WHK-1470). It
holds each failure that a client can raise outside the chat wire, with its
stored reason, arguments, code and underlying detail. It also holds the shapes
of a server sentence. whelk-core classifies each case once:

- Rust: `whelk-core/tests/client_failure.rs` reads every case.
- Swift: `ClientFailureFixtureTests` in `WhelkKitTests` maps each case to an
  `AdapterError` and reads its `sessionError`.
- Kotlin: the `ClientFailureFixtureTest` of `android/core` maps each case to an
  `AdapterError` and reads it through `coreError`.

A client renders the sentence from the reason in its own language. Apple has no
rate-limit case outside the chat wire. Android has no frame-overrun case and no
case for a mint with no session.

`hub-wire.json` is the Whelk Server client (WHK-1470). It holds the request
for each hub, seat and sync endpoint, the handshake shapes, the 403 seat rule,
the credential retry, and the decode of each answer. whelk-core builds and
decodes each case once:

- Rust: `whelk-core/tests/hub_wire.rs` reads every section.
  `whelk-server-client` calls the same functions.
- Swift and Kotlin call the same core functions through UniFFI. Their hub
  tests check the transport around them: the credential retry, the skew probe
  and the stream.

A number field that holds a string refuses the whole answer on every client. A
row with no `id` is dropped, and the other rows stay.

`anthropic-chat.json` is the Anthropic adapter (WHK-1142, WHK-1470). It holds
the chat and models requests that a client sends straight to an Anthropic
endpoint, the model lists, the failures with their stored reasons, and the turn
endings. whelk-core builds and classifies each case once:

- Rust: `whelk-core/tests/anthropic_chat.rs` reads every section. It also reads
  the streams in `../Anthropic/`.
- Swift: `AnthropicChatFixtureTests` in `WhelkTests` reads every section
  through `RustAnthropicWire`.
- Kotlin: the `AnthropicChatFixtureTest` of `android/core` reads every section
  through the mapping of `AnthropicCompatAdapter`.

With prompt caching on, the body has two cache marks. One mark is on the
system block. The other mark is on the last block of the last turn, so the next
turn reads the conversation prefix from the cache. An empty turn gets no mark, because the API
refuses a cache mark on an empty text block. The client sends no tool list, so
no mark goes on a tool.

Each suite compares its own constant with this file. The hub reads its number
from its own `/app` response, not from the constant, because a client sees the
wire. Increase the number only when the format changes in a way that an older
client cannot read. When you do, every client refuses a hub without the new
number until the client gets an update.

**Until recently, nothing enforced the Kotlin half. Know this fact.** These
fixtures are outside the Android module. Thus Gradle did not see them, and it
marked the test task `UP-TO-DATE` when only the fixtures changed. A corrupted
`samples.jsonl` left the Kotlin lane green. The coupling was asserted there but
not enforced, and this file says that must never be true. Now
`android/core/build.gradle.kts` declares the fixtures as test inputs. If you
move these files, move that declaration too.

Each suite decodes every line into its own `SessionEvent` and encodes it again.
Then it asserts that the result is equal to the canonical bytes (semantically,
because key order is not significant). Thus the two implementations are
**mechanically coupled**. Two different triggers apply, and the type of change
selects the trigger:

- A **rename, removal, or newly-_required_ field** changes what Swift encodes
  for the _existing_ lines. Thus the **Swift** round trip breaks against this
  fixture immediately. When you update the fixture to match, the **Rust** lane
  breaks until `event.rs` agrees with it.
- An **additive optional field** is the only kind that ARCHITECTURE §2 permits.
  It encodes to nothing for the existing lines. Thus both lanes stay green until
  someone **adds a fixture line that uses the new field**. Then the **Rust**
  lane breaks first. Serde drops the unknown key on decode and encodes again
  without it, so the round trip ≠ canonical until `event.rs` gets the field.
  Thus only a line here _arms_ the coupling for a new field. Keep that
  discipline.

In both cases the construction enforces the coupling. It does not depend on a
reviewer who must remember to edit three hand-copied suites. When you add a
`SessionEvent` field or variant, add or extend a line here.
`MessageStart.server` is absent on purpose. Whelk never serializes it (it is
not in `CodingKeys`).

`field-writes.jsonl` is the sealed body of one settings or preset field write
that cross-device sync carries (WHK-1212). Each line is one canonical body.
`whelk_core::field_sync` encodes and decodes it, and three suites load it:

- Rust: `whelk-core/tests/field_writes.rs`
- Swift: `FieldWritesFixtureTests` in `WhelkTests`
- Kotlin: the `FieldWritesFixtureTest` of `android/core`

Each suite decodes every line, encodes it again, and compares the bytes. Each
suite also pins the line count, so a new field fails all three suites at once.

`access-checks.json` is the contract for access labels on shared output
(WHK-496). `view` holds the cases of the one check, `access_view`: the output,
the label set of the viewer, and the answer. The answer is the text, or a
redaction with its reason and the name of the label. `highest` holds the cases
of the combination rule, `access_highest`. `decode` holds raw `access` values
and the label that each event mirror must read from them. A malformed value
reads as no label and never fails the event. Four suites load it:

- Rust: `whelk-core/tests/access.rs`
- Swift: `AccessLabelDecodeTests` in WhelkKit, and `AccessParityTests` in
  `WhelkTests`, which runs `view` and `highest` through the FFI
- Kotlin: the `AccessParityTest` of `android/core`, through the FFI

Each suite pins the case count, so a new case fails all of them at once.

`brain-answers.json` is the contract for an org brain answer (WHK-251). The
server writes the result of `brain.recall` and `brain.related` with
`whelk_core::brain::brain_result`, and each client reads it with
`brain_answer`. `answers` holds tool results and the answer that each must
give, or none. `citations` holds an answer text, the brain calls of the
conversation, and the fact ids that `brain_citations` must give, in order of
first use. `source_lines` holds a provenance record and the line that
`brain_source_line` must give. `validity` holds a fact's `valid_at` and
`invalid_at` with the `current` flag and the `label` that `fact_validity` must
give. `abstain` holds a reason and the line that `brain_abstain_line` must give.
Four suites load it:

- Rust: `whelk-core/tests/brain.rs`
- Swift: `BrainParityTests` in `WhelkTests`, through the FFI
- Kotlin: the `BrainParityTest` of `android/core`, through the FFI
- Linux and the terminal client link `whelk-core` and run the Rust suite

Each suite pins the case count, so a new case fails all of them at once.

`merged-order.json` is the contract for the merged read order of a synced
conversation (WHK-1402, decision 46). `rows` holds the events of two devices
in the order they arrive. Both devices write seq 4, 5 and 6. `merged` holds
the `(device, seq)` order that `merge_log` gives and that every store must
read. `messages` holds the message ids that the fold of that order gives.
Each suite writes the rows to its own store and reads them back:

- Rust: `whelk-core/tests/merged_order.rs` (through `merge_log`), and the
  `whelk-record` store test that Linux and the terminal client share
- Swift: `MergedOrderTests` in WhelkKit, and `MergedOrderParityTests` in
  `WhelkTests`, which compares the store with `merge_log` through the FFI
- Kotlin: the `MergedOrderFixtureTest` of `android/core`, and the
  instrumented `ConversationStoreTest`, which reads the file as a test asset

Each suite pins the row count, so a new row fails all of them at once.

`two-device-seal.json` is the contract for the seal of a synced
conversation (WHK-1406, decisions 45 and 46). `rows` holds the events of two
devices in the merged order, and each row carries the chain of its own device.
Both devices write seq 4, 5 and 6. Each entry in `devices` holds a test key,
the head of the chain over the rows of that device alone, and the seal that the
key signs. `whole_conversation_head` is the head of one chain over all the
rows, and no device signs it. Each suite reads the file:

- Rust: `whelk-core/tests/two_device_seal.rs`, and the `whelk-record` store
  test that Linux and the terminal client share
- Swift: `TwoDeviceSealParityTests` in `WhelkTests`, which writes the rows to
  the store and checks the seal through the FFI
- Kotlin: the `TwoDeviceSealFixtureTest` of `android/core`, and the
  instrumented `ConversationStoreTest`, which reads the file as a test asset

Each suite pins the row count, so a new row fails all of them at once.

`change-set.json` is the contract for the Changes view of a Work session
(WHK-1520). `porcelain` is the output of `git status --porcelain=v1 -z`.
`change_set` is the body of `GET /session/{id}/changes`. `rows` is the file
tree that `change_rows` makes from it, with the folders first at each level.
Each suite reads the file:

- Rust: `whelk-core/tests/change_set.rs`, which also parses `porcelain`
- Swift: `ChangeSetParityTests` in `WhelkTests`, through the FFI
- Kotlin: the `ChangeSetParityTest` of `android/core`, through the FFI

Each suite pins the row count, so a new row fails all of them at once.

`links.json` is the contract for the `whelk://` route table (WHK-1507).
`parse_whelk_link` in whelk-core reads each `url`, and `route` is the answer.
A null `route` opens nothing and shows nothing. `sections` lists each Settings
section that a link can open. Each suite reads the file:

- Rust: `whelk-core/tests/links.rs`, which the Linux client calls directly
- Swift: `WhelkLinkParityTests` in `WhelkTests`, through the FFI
- Kotlin: the `WhelkLinkParityTest` of `android/core`, through the FFI

Each suite pins the case count, so a new case fails all of them at once.

`tools.json` is the answer of `GET /tools`, the tool review (WHK-1529). Four
suites read it: `tool_review.rs` in Whelk Server makes it and compares it, and
`ToolReviewTests` (Swift), `ToolReviewTest` (Kotlin) and `tools.rs` in
`whelk-server-client` (the Linux and terminal clients) decode it.

`managed-policy.json` is the signed managed policy (WHK-130). `signed` is the
body that `GET /enterprise/policy` answers. A test root signs the org license,
and the sub-key of the license signs the policy. whelk-core makes the file and
checks that it signs the same bytes. Each suite verifies `signed` against
`roots` at `now` through `verify_managed_policy`, and refuses `tampered`,
`wrong_key`, `expired`, `another_org` and `not_a_policy`. Each suite also
checks that a refused answer and the `older` policy keep the last good policy.
The suites are `whelk-core/src/managed_policy.rs`, `ManagedPolicyTests`
(Swift), `ManagedPolicyTest` (Kotlin), and the policy tests of the Linux and
terminal clients. Whelk Server signs its own policies in
`tests/enterprise_policy.rs`, because its test module needs a license that
names the sub-key of that test.
