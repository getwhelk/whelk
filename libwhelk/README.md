# libwhelk for Rust

libwhelk is a Rust crate. A Rust product builds on Whelk by pinning this crate
and calling it with cargo. It needs no C ABI, no FFI and no prebuilt shared
library. This is the fourth first-class binding, beside Python, JS and Node.

The crate also builds the stable C ABI (`cdylib` and `staticlib`) that the other
bindings load. A Rust consumer does not use that path; it uses the native API in
the `whelk::server` module.

## Pin it

The crate is not on crates.io. A consumer pins it from the Whelk repository that
the consumer has access to, at a tag or a commit:

```toml
[dependencies]
libwhelk = { git = "<the Whelk repository>", tag = "2026.11.2" }
```

The library name is `whelk`, so the code reads `use whelk::server;`.

## Discover the models

```rust
use whelk::server::Server;

let server = Server::new("http://host:41235", Some("token".into()));
for model in server.models()? {
    println!("{} (cloud: {})", model.id, model.cloud);
}
```

## Run a remote coding run

The server clones a repository, runs its own agent on its own hosted model in an
ephemeral sandbox, and returns the edited tree as a diff. The server never
pushes.

```rust
use serde_json::json;
use whelk::server::Server;

let server = Server::new("http://host:41235", Some("token".into()));
let config = json!({
    "git": { "remote": "https://example.test/repo.git", "base": "main", "branch": "feature/x" },
    "task": "Make the change.",
    "budget": { "max_iterations": 20 },
});
let result = server.start_run(&config)?.into_result()?;
println!("{} ({})", result.diff, result.stop_reason);
```

`into_result` waits for the run loop, returns the diff, the stop reason and the
metering, then ends the session. To watch the run as it goes, call
`run.follow()` and read the events.

The full run config, the event payloads and the result shape are in
[`docs/libwhelk-remote-run.md`](../docs/libwhelk-remote-run.md), ABI 4. The
crate `libwhelk-example` is a minimal consumer, with a test that runs a remote
run end to end against a fake server.

## What it is not

The crate runs no model and holds no session of its own. It reaches the sessions
that the operator's Whelk Server holds. It never opens your record.
