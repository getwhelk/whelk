# `@getwhelk/core` for JavaScript

This is a `bun:ffi` binding over `libwhelk`, the stable C ABI on `whelk-core`.
**It has no dependencies**: Bun's FFI is built in.

The package ships from the download registry at `https://downloads.getwhelk.com`.
It is public and needs no token. To install it, set the `@getwhelk` scope to
the registry in an `.npmrc`:

```
@getwhelk:registry=https://downloads.getwhelk.com
```

```ts
import { version, parseCommand, decodePairingCode, foldEventLog, replayScript, score } from "@getwhelk/core";

version();                     // the core this library wraps
parseCommand("/loop 20");
decodePairingCode(raw);
foldEventLog([{ timestampMs, event }, ...]);
replayScript(archive);         // the turns an exported session holds
score(reference, candidate);   // one exported session against another
```

Only the server does a replay that runs a model, from `whelk sessions replay`.
A partner grant gets to the inference routes only. `score` reads two exported
archives and needs no server.

## Bun, and Node beside it

This binding is for Bun and adds no dependency, because `bun:ffi` is built in.

Node has its own binding, in `libwhelk/node`, over `koffi`. Use this binding
for Bun.

## Find the library

The binding looks for the library in this order:

1. `WHELK_LIBRARY`.
2. Beside the package.
3. The `target/{release,debug}` of the workspace.

Thus a checkout works with nothing installed:

```sh
cargo build --manifest-path libwhelk/Cargo.toml
bun test libwhelk/js
```

A `WHELK_LIBRARY` that does not exist is an **error**, never a fallback. If it
were a fallback, a typo could load a different library and report success.

## What it is not

It is **not a second implementation**. Every call moves bytes across the
boundary and gives back what Rust decided.

It **does not open the record**. The record is SQLCipher with a key from a
platform secret store. A binding that opened it would be a second answer to
the question of where the data of a person lives.

## Publish

The package is on GitHub Packages as `@getwhelk/core`, Apache-2.0 (RD-805,
RD-814). The `.ts` file is the open binding. It is thin glue over the C ABI and
has no proprietary logic. `whelk-core` and the Rust shim are Apache-2.0 too
(ADR-0145). Their source is public at
`https://github.com/getwhelk/whelk`.
The release lane puts the signed library beside this file before it publishes.
`xtask/src/gates/no_source.rs` names the three open binding paths in `ALLOWED`.
Thus this publish passes, and a `whelk-core` or `libwhelk/src` archive stays a
finding.

## Partner SDK

`./partner.ts` is a separate client that uses only HTTP. It is for a
third-party app that runs inference on the Whelk Server of its user. It uses
`fetch` and declares no dependency. It finds the server, sends a partner grant
as the bearer token, and calls `/v1/*`.

```ts
import { Partner } from "@getwhelk/core/partner.ts";

const partner = new Partner("http://192.168.1.10:41235", grant); // from `whelk partner grant`
await partner.capabilities(); // GET /.well-known/whelk
await partner.models(); // the models the grant may call
await partner.chat("local/qwen2.5-coder", messages);
```

It **sends inference only to the server that the user runs**. With no server
address, it throws `WhelkServerUnavailable`, the hard "no runtime" error. It
does not connect to a cloud provider of its own.
