# Whelk's core, for Node

This package gives the event fold, pairing codes, slash commands, replay and
Whelk Server sessions, over the C ABI of `libwhelk`.

```js
import { foldEventLog, parseCommand, replayScript, score, version } from "@getwhelk/core-node";

version(); // the whelk-core this library wraps
parseCommand("/loop 20"); // read by the core, not by JavaScript
foldEventLog([{ timestampMs: 1, event: "…" }]);
replayScript(archive); // the turns an exported session holds
score(reference, candidate); // one exported session against another
```

Only the server does a replay that runs a model, from `whelk sessions replay`.
A partner grant gets to the inference routes only. `score` reads two exported
archives and needs no server.

## Install

```sh
cargo build --manifest-path ../Cargo.toml   # build libwhelk first
npm install
npm test
```

koffi 3.x gets a prebuilt binary from an optional
`@koromix/koffi-<platform>-<arch>` dependency. The install runs no script, and
works with `ignore-scripts=true`.

## Which runtime takes which package

| Runtime    | Package                | Dependencies                |
| ---------- | ---------------------- | --------------------------- |
| **Bun**    | `libwhelk/js`          | none: `bun:ffi` is built in |
| **Node**   | `libwhelk/node` (this) | `koffi`, pinned `=3.1.4`    |
| **Python** | `libwhelk/python`      | none: `ctypes` is stdlib    |

Bun keeps its own binding, and does not use this one. The Bun binding works
today with nothing declared. To remove it for Node would replace a clean path
with a shared one.

## Why koffi and not something else

Node has no stable FFI. These are the three routes, and this binding uses
koffi:

- **`napi-rs`** would go around this ABI and bind `whelk-core` directly. That
  makes a _second_ public surface over the core, and not a consumer of the
  surface that exists.
- **A Whelk native addon** needs a build matrix for each platform and each Node
  ABI. `libwhelk` exists to prevent that matrix.
- **`koffi`** costs one runtime dependency. It gives no compiler for the user,
  and prebuilt binaries for every platform that it supports.

## Find the library

The binding looks nearest first. The Bun binding uses the same list:

1. `WHELK_LIBRARY`, if set. If the named library is **absent, that is an
   error**, never a fallback. If it were a fallback, a typo could load a
   different library and report success.
2. `libwhelk.{dylib,so,dll}` beside this file
3. `../target/{release,debug}/`

## What it does not do

**It does not open the record.** The encrypted event log is SQLCipher with a
key from a platform secret store. A binding that opened it would be a second
answer to the question of where the data of a person lives. Give it events that
you already read.

**It implements nothing.** Every call moves bytes across the boundary and gives
back what Rust decided. Tenet 5 says that shared behavior has one
implementation.

## Publish

The package is on GitHub Packages as `@getwhelk/core-node`, Apache-2.0 (RD-805,
RD-814). `whelk.js` is the open binding. It is thin glue over the C ABI and has
no proprietary logic. `whelk-core` and the Rust shim are Apache-2.0 too
(ADR-0145). Their source is public at
`https://github.com/getwhelk/whelk`. The
release lane puts the signed library beside this file before it publishes.
`xtask/src/gates/no_source.rs` names the three open binding paths in `ALLOWED`.
Thus this publish passes, and a `whelk-core` or `libwhelk/src` archive stays a
finding.

## Partner SDK

`./partner.js` is a separate client that uses only HTTP. It is for a
third-party app that runs inference on the Whelk Server of its user. It uses
the global `fetch` (Node 20+) and declares no dependency. It finds the server,
sends a partner grant as the bearer token, and calls `/v1/*`.

```js
import { Partner } from "./partner.js";

const partner = new Partner("http://192.168.1.10:41235", grant); // from `whelk partner grant`
await partner.capabilities(); // GET /.well-known/whelk
await partner.models(); // the models the grant may call
await partner.chat("local/qwen2.5-coder", messages);
```

It **sends inference only to the server that the user runs**. With no server
address, it throws `WhelkServerUnavailable`, the hard "no runtime" error. It
does not connect to a cloud provider of its own.
