# App Review Notes

This file holds the text for the **App Review Information → Notes** field in App
Store Connect. It also holds the reasons for that text. The listing text is in
`store/`, where `xtask lint-copy` and `xtask lint-facts` read it. The review notes are
not listing text, so this file keeps them, and the written text is the rule.

## Why this file exists

Whelk does nothing until a person points it at an inference server. A reviewer
has no such server and does not install one. An app that cannot make a reply
gets the standard **Guideline 2.1, App Completeness** rejection. The 1.0.0 (470)
submission got that rejection on iOS (2026-08-19). It got a **Guideline 3.1.1**
rejection on macOS (2026-08-13) for the seat surface in Settings. Each round trip
costs days, and the launch has a date.

These notes let a reviewer verify every surface in less than five minutes. The
reviewer installs nothing and signs in to nothing.

## The notes

> Whelk is a client for language models you run yourself. It has no accounts and
> no sign-in, so there are no demo credentials: there is nothing to sign into.
> The demo endpoints below return fixed text and run no model, and every surface
> of the app can be verified against them.
>
> **Chat, with no server of your own.** The app opens on a short setup. On the
> "Choose how Whelk answers" step, under "Other ways to answer", choose "Use a
> model server or provider directly". An address field appears right there.
> Enter:
>
> - Address: `https://demo.getwhelk.com`
> - API key: leave it empty
>
> Send any message. The reply streams fixed text, and its first sentence says
> what it is.
>
> **Work, the agent surface.** Add the chat server above first. Then open
> Settings, choose "Pair with your server", and paste:
>
> `eyJ2ZXJzaW9uIjoxLCJ1cmxzIjpbImh0dHBzOi8vZGVtby1odWIuZ2V0d2hlbGsuY29tIl0sIm5hbWUiOiJXaGVsayBXb3JrIERlbW8iLCJ0b2tlbiI6ImRlbW8iLCJraW5kIjoid2hlbGtfZGFlbW9uIn0`
>
> That pairs the app with the Work demo endpoint. Start a Work session and send
> any message. A scripted agent turn streams in: it calls a tool, asks your
> permission first (Allow once, Allow for this session, Reject), and finishes. No
> machine sits behind this endpoint, and the transcript says so.
> Against a real Whelk Server the same surface drives an agent on hardware the
> user runs.
>
> **Chat, on the device.** "Use the model on this device", under "No Whelk
> Server yet" in setup, answers entirely on the device, with no server and no network. It needs Apple
> Intelligence enabled and its model downloaded; when the device is not ready,
> the option states why. The demo endpoint above covers the same surface either
> way.
>
> **The Enterprise seat (Settings).** Whelk sells nothing in the app and has no
> paid unlocks. An Enterprise seat records membership of a Whelk Server that an
> organization runs for its own staff; it changes no app functionality, and the
> app is complete without one. Organizations buy Enterprise seats outside the
> app, for their own staff, under guideline 3.1.3(c). The app has no purchase
> flow and no link to one. There is no purchasable content or subscription in
> the app to demonstrate.
>
> Cloud providers are an opt-in escape hatch in Whelk and are badged as such in
> the interface. The app's normal use is a server on your own hardware.

## What has to be filled in before submitting

**Nothing.** The notes above contain the two demo addresses and the full
pairing code. Thus no placeholder remains, and no submission needs its own work.

`scripts/make-pairing-blob.ts` makes the pairing code. The code is a plain
base64url encoding of four values: the address, the name "Whelk Work Demo", the
token `demo` and the kind. The code is deterministic and never expires. It is
not a secret: it names a public demo endpoint that holds nothing.

Put the code **in the notes before review**. Do not wait for a request. A
reviewer who must send an email and wait usually rejects first.

## The demo endpoints

The demo is two Workers. The `deploy-demo` lane deploys them together.

### Chat: `demo/chat/`, at `demo.getwhelk.com`

This Worker serves `GET /v1/models` and `POST /v1/chat/completions`, and nothing
else. It runs no model. Each reply is the same fixed text. The first sentence of
the reply says this, so a reviewer cannot think that it is inference.

**It has no `POST /session`.** That route is the Work backend handshake. This
Worker promises that no binding can hold anything, and its own config states
this. The Work demo is a separate Worker with its own stated posture, below.

**It holds nothing.** It has no KV, no D1, no Durable Object, no Analytics
Engine and no log line. The Worker reads the request body to find `stream`, and
reads nothing more. The Cloudflare edge keeps request metadata, the same as it
does for the site. That is the honest claim, and `demo/chat/src/lib.rs` is sufficient
to check it. The two Workers are Rust crates that workers-rs builds to wasm, and
`demo/completions/` holds the fixed text that they share.

### Work: `demo/hub/`, at `demo-hub.getwhelk.com`

This Worker serves the hub session surface: the `GET /app` handshake,
`POST /session`, the `GET /events` stream, messages, permissions and abort. It
also serves `GET /v1/models` and `POST /v1/chat/completions`. A paired server is
a Chat backend and also a Work backend, so the model that it advertises must
answer a turn. The chat reply is the same fixed text that the chat demo streams,
and it runs no model.

Each Work turn streams the same scripted sequence from `demo/hub/src/session.rs`: fixed
prose, one `bash` tool call, a permission request and the fixed result of the
tool. **No machine is behind it.** Nothing runs, no file exists to change, and
the diff route gives an empty answer. The text of the transcript says that the
work is scripted.

**It holds a session in memory and nothing in other places.** One Durable Object
class holds the event log of a live session in memory while a reviewer has it
open. The permission answer must reach the stream that it releases. Two requests
to a plain Worker can go to two different isolates. The object never uses its
storage API, so the log is lost when the object becomes idle. It has no KV, no
D1, no queues and no observability logs. The bearer token is the word `demo`,
and the pairing code contains it. The token has the shape of a real pairing
token, but it is not a secret.

**Undocumented is not private.** The two endpoints are on the `getwhelk.com`
zone, and any person who finds an address can reach it. One request costs
little and holds nothing durable, and that is the important part for privacy.
Neither endpoint has real auth. Each endpoint has a per-IP rate limit, the
`RATE_LIMITER` binding. The binding counts requests in a ten-second
window and holds no content. A client over the limit gets a `429`.

The exposure is acceptable because neither address has a model to use up or a
token cost behind it.

## Reached by what a person supplies, and only that

The notes give a typed address for chat and a pasted code for Work. **The
client holds no address of its own**, as tenet 3 requires. Each endpoint reaches
the app because a person supplied it, the same as every other server. No change
to the client was necessary for either endpoint to work.

A version-1 code cannot carry the chat endpoint, because `whelk-core` refuses an
`openai_compat` kind in a version-1 code. The notes give a typed address for
chat and a pasted code for Work, because each is the shortest path for a
reviewer. Any Whelk Server gives its users the same type of code.
