# Streaming, and how a client drives Whelk Server

The record page tells what a conversation contains. This page tells how the
events get to a client while a turn runs. It also tells the HTTP surface that a
client drives.

All of this occurs on your own network, to a machine you run. No Whelk service
is between the two.

## Server-sent events, and why not a socket

A turn makes events for as long as it runs, and the client needs them in order
as they occur. That is a one-way stream. Server-sent events are a one-way
stream, so Whelk uses them.

A WebSocket is the alternative, and it gives nothing here. The client sends
nothing on the same channel: a message, an approval and an abort are each an
ordinary request. A socket adds a second framing to implement on three
platforms. It also adds a reconnect procedure, and SSE already has one.

The framing is the standard framing. Each frame starts with an `id:` line that
carries the position of the event. A `data:` line follows with the JSON of one
event, and a blank line ends the frame.

```
id: 0
data: {"type":"message_start","message_id":"m1","role":"assistant"}

id: 1
data: {"type":"message_delta","message_id":"m1","channel":"text","text":"Hel"}

id: 2
data: {"type":"message_delta","message_id":"m1","channel":"text","text":"lo"}

id: 3
data: {"type":"message_end","message_id":"m1","stop_reason":"natural"}

```

When no event occurs for a period, the server sends a `: keepalive` comment.
A client ignores it, as the SSE standard says.

Each frame holds one event. The parser is a few dozen lines, and it is written
one time, in the shared core. Thus, every client agrees where a frame ends. This
is more important than it seems. A parser that splits a frame differently on one
platform makes a different transcript on that platform.

## Reconnection, and why the stream is a replay

A phone loses its network. A laptop goes to sleep. A VPN moves between
addresses. None of these events must cost a transcript, and none of them can.
The reason is that the stream is a replay of the log, not a feed of only the new
events.

Whelk Server keeps an append-only log for each session, and each event in it has
a position. The server can host a session on its own, as a loop or a schedule.
That session also keeps its log on disk. Thus, the log stays after a restart,
and a client that attaches later replays it from the start. A personal session
that runs through the server is in memory only by default, because the device
record is canonical for it. With `WHELK_SERVER_PERSIST_PERSONAL_SESSIONS=true`,
the server also keeps its log on disk until the session ends. A client asks for
the stream from a position:

```
GET /events?session=<id>&since=<position>
```

Whelk Server sends all events after that position. Then it continues to send
new events as they arrive. Thus, a client that disconnected at position 40 asks
from 40 and loses nothing. A client that never connected asks from the start,
which is `since=-1`, and gets the full conversation. A request with no position
gets only the events that arrive after it, not a replay. The position is how a
client tells what it already has. Whelk Server reads no position as "the client
has all events until now". A client that reconnects can send the
`Last-Event-ID` header in place of `since`.

**The positions of Whelk Server are its own.** A client that stores events
keeps its own order and does not use the numbers of Whelk Server. Two logs with
two independent position spaces are easier to understand than one shared space
that both sides can write to. Nothing needs the two to agree.

## The end of a turn

`done` is always the last event of an attempt. This is true always, also when
the turn failed and also when somebody canceled it.

A canceled turn is `message_end` with a stop reason of `cancelled`, and then
`done`. It is never `message_end` alone. A client that uses `done` as the only
end-of-turn signal is correct. A client that must guess from a stop reason will
break when a new stop reason comes.

## The surface a client drives

Every route that tells anything needs a bearer token. The token of the operator
is the root credential. You set it when you install Whelk Server. There are no
accounts. The server also accepts narrower credentials, and each one reaches
fewer routes:

- the member token, which reaches the member routes and not the routes of the
  operator
- a partner grant, which reaches the inference routes under `/v1` only
- the token of a product, which reaches the inference routes under `/v1`.

Seat leases and Enterprise sign-on are member credentials too. Each one needs
an Enterprise license. Enterprise seats are on sale at
`account.getwhelk.com`.

Some routes answer before the bearer of the operator. Each one carries nothing
that the bearer protects, or checks a credential of its own:

- `GET /admin`, the admin page, when the operator turns it on
- `GET /.well-known/whelk` (discovery, on by default)
- the opt-in `GET /healthz`
- `POST /seat/accept` (the invite code is the credential)
- `POST /partner/grant/renew` (the grant to renew is the credential)
- the ticketed connector sign-in callbacks (the ticket is the credential)
- `/products/:name/git`, `/products/:name/backups` and `/products/:name/runs`
  (the token of the product is the credential)
- `/backups/paired` (the token of the pair is the credential).

| request                              | what it does                                                                                      |
| ------------------------------------ | ------------------------------------------------------------------------------------------------- |
| `GET /app`                           | says what this is, and which protocol version it speaks                                           |
| `POST /session`                      | starts a session, given a workspace; a model endpoint is optional, and left out the server routes |
| `GET /events`                        | the stream above                                                                                  |
| `POST /session/:id/message`          | sends a turn, with optional `images` as data URLs; during a turn, queues it to run next, named by an optional `queue_id` |
| `POST /session/:id/model`            | changes the model of the session; the next turn uses it                                           |
| `POST /session/:id/permissions/:req` | answers a pending permission request                                                              |
| `POST /session/:id/abort`            | cancels the turn in flight                                                                        |
| `GET /session/:id/diff`              | the workspace's uncommitted `git diff`, as `{ diff, reason? }`                                    |
| `DELETE /session/:id`                | ends the session                                                                                  |

`GET /app` is the handshake. A client must call it first:

```json
{
  "name": "whelk-hub",
  "protocol": 1,
  "version": "<the server's own version, such as 2380.0.0>"
}
```

A client checks `protocol`. `version` is the build. A client that compares
builds, and not the protocol number, will refuse servers that it could talk to.

## Permissions are events, not a side channel

Sometimes the agent must get approval before it does an action. Then Whelk
Server sends a `permission_request` event into the same stream as all other
events, and it waits. The answer is an ordinary request that names the option
that the person selected. The result is a `permission_resolved` event in the
stream.

This is intentional. An approval is a part of what occurred, so it goes in the
record with the other events. A replay of the conversation shows what Whelk
asked, what the person answered, and when. No second log is necessary to match
against it.

A turn that waits on a permission continues to wait. No timeout changes into an
approval. A default answer to "may I run this" is an answer that nobody gave.
