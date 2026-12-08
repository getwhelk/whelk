# What a conversation is made of

In Whelk, a conversation is a log of events, not a list of messages. The log
only gets larger. Nothing in it is edited and nothing is deleted. Whelk
calculates what you see on the screen from the log each time.

This page tells about that log, the shape of its events, and the rule that
changes the log back into a conversation. Your own data uses this format, so the
format is written down. It is not left to the implementation.

## Why a log

A client must change a message list. An answer arrives one token at a time. A
tool runs in the middle of the answer. A person edits a question and asks again.
A turn fails halfway. Each of these changes something that is already on the
screen. A client that stores the screen must do each change correctly, in order,
on every device.

A log stores what occurred. An edit is a new event that supersedes an old event.
A failure is an event. A tool call is three events: the start, the progress and
the end. Nothing that already occurred is written again. Thus, a later event
cannot corrupt an earlier event.

The design gives two properties, and they are the reason for it:

- **The record is portable.** A phone and a Mac that read the same log show the
  same conversation, because they read it with the same rule.
- **The record is auditable.** A turn that went wrong leaves its evidence in the
  log, in order. The evidence includes the failure.

## The wire format

The format is one event on each line, as JSON. Each line is complete in itself.
A reader that does not understand a line can skip it, and it keeps the lines
around it.

```
{"type":"message_start","message_id":"m1","role":"assistant","model":"qwen3-30b"}
{"type":"message_delta","message_id":"m1","channel":"reasoning","text":"thinking…"}
{"type":"message_delta","message_id":"m1","channel":"text","text":"Hello"}
{"type":"message_end","message_id":"m1","stop_reason":"natural"}
```

**A delta names its channel, and the difference is important.** `text` is the
answer. `reasoning` is the model as it thinks aloud, and a client shows it
separately or not at all. A reader can fold every delta into one body. Then it
shows the private reasoning of the model as the reply. This format makes that
mistake easy to prevent and expensive to make.

Every field name is `snake_case`, on every platform. One client can store a
value with one spelling, and another client with a different spelling. Then the
log is not portable. Thus, the spelling is a part of the format, not a choice of
style.

### The events

| type                  | what it records                                                  |
| --------------------- | ---------------------------------------------------------------- |
| `turn_accepted`       | a turn was accepted, and work has started                        |
| `message_start`       | a message begins, with its author and the model that produced it |
| `message_delta`       | more text for a message already begun                            |
| `message_end`         | that message is complete                                         |
| `tool_call_start`     | the agent invoked a tool                                         |
| `tool_call_update`    | progress from a tool that has not stopped                        |
| `tool_call_output`    | output from a command that still runs                            |
| `tool_call_end`       | the tool finished, with its result                               |
| `child_session_start` | the agent started a child session for a tool call                |
| `child_session_end`   | that child session stopped, with its answer                      |
| `permission_request`  | the agent asks to do an action that needs approval               |
| `permission_resolved` | somebody answered, and how                                       |
| `context_snapshot`    | the files a mention attached to a turn, as the turn carried them |
| `prompt_queued`       | a prompt arrived while a turn ran                                |
| `prompt_dequeued`     | that prompt has now started                                      |
| `agent_boundary`      | the backend for the conversation changed                         |
| `verdict`             | a person judged an answer good or bad, or corrected it           |
| `card_edit`           | a person ticked a board item or changed a cell of a pinned card  |
| `error`               | something failed, with a reason                                  |
| `done`                | the turn is over                                                 |

A message is three events, not one, because the conversation occurs in the
middle of the message. A tool runs between a `message_start` and its
`message_end`, and the log shows this in order.

### Edits that change nothing in the log

`message_start` can carry `supersedes`, which names an earlier message. This is
how a person edits a question. The old message stays in the log exactly as it
was, and the reading rule knows that it must show the new message.

```
{"type":"message_start","message_id":"m9","role":"user","supersedes":"m2"}
```

Nothing is lost, and this is more important than it seems. An edited
conversation still contains the original question. Thus, a reader can always
find again the question that the model answered.

### Errors carry a reason, never a sentence

An `error` event stores a machine-readable reason and its values. The reader
changes that into a sentence in its own language when it shows the error.

This is not a preference of style. A device can write a sentence in its own
language. That sentence stays in that language for ever, and the log is
append-only, so nobody can correct it. One time, an error from a phone set to
German showed in German on an English iPhone. The record exists to move between
those two devices. Thus, the record keeps the reason, and the reader adds the
sentence.

An unrecognized reason shows as unknown, and the event does not fail. One
unfamiliar value must not cost a full event.

## How a client reads the log

The view state is a fold over the events, in order, from the start. There is no
second source of truth: no cached message list, no separate index, and nothing
that can disagree with the log.

The rule is short:

1. Start with nothing.
2. Take each event in order, and apply it.
3. The result at the end is the conversation.

A `message_delta` adds to the message that its `message_id` names. A
`tool_call_end` completes the call that its id names. A `tool_call_output` adds
to the live output of a call that has not stopped, and the projection keeps the
last 32 KB of it. The result of the `tool_call_end` replaces that output. The
first `tool_call_output` of a call that waits on a `permission_request` also
closes that request, because the call runs only after an answer. A
`child_session_start` adds a child session to the call that its `tool_call_id`
names, and the `child_session_end` for that `session_id` completes it. A
`message_start` that
carries `supersedes` replaces the message that it supersedes. It does this only
in the projection, and never in the log.

The fold is deterministic and the log is append-only. Thus, two clients that
hold the same log show the same conversation. That is all of the portability
guarantee. It is also why every client shares one implementation of the fold,
and no platform has its own.

## The seal

Each row in the record carries a digest of its own contents, chained from the
row before it. When a turn stops, the device that wrote it signs the head of
that chain. The key for the signature is in the keystore of the platform, with
the key that encrypts the file.

Together, the chain and the signature answer one question: did something in this
conversation change after it was written? A rewritten entry, a removed entry,
or entries out of order each break the chain. Then the client says so at the
top of the conversation, in a sentence that names the problem.

The notice also says what the seal proves and what it does not prove, and it
gives three actions:

- **Keep reading.** The notice closes, and it comes back when the conversation
  opens again.
- **Export as is.** The client exports the conversation as it is now.
- **Start a new sealed conversation from here.** The client copies the messages
  that finished into a new conversation, and this device seals the copy. The
  old conversation stays, and its notice stays. The new seal covers only the
  copy. It does not prove what the old conversation held before the copy.

The seal intentionally does not do four things.

- **It does not lock you out.** A conversation with a broken seal opens as any
  other conversation does, with the notice above it. The record is yours, and a
  corrupted row must never cost you your own history.
- **It does not identify you.** The key belongs to the device. Thus, the seal
  proves which machine wrote the turn, not which person used the machine.
  Nothing goes to a different location: the check runs on the device that holds
  the conversation.
- **It does not apply to the past.** A conversation from before Whelk sealed
  anything has no chain. It shows as unsealed, not as broken.
- **It finds damage. It does not stop a person who already has your keys.**
  The chain is a plain digest that anybody can calculate again. The signature is
  checked against the public key that is stored with it. Thus, a person who can
  open the record can also rewrite it and sign it again. The record is
  encrypted, and the signing key is in the same keystore as the key that opens
  it. Thus, that person already has both keys. The seal finds a row that
  something damaged, dropped, truncated or edited without a new chain. That is
  the usual problem in practice.

## What is not in the log

The log holds the conversation. It does not hold credentials, and it never
holds a license. The tokens for the servers you configured are in the secret
storage of the platform, not in the record. Thus, a copy of a conversation is
not a copy of your keys.
