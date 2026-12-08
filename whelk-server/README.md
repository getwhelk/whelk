# whelk-server

**Whelk Server** is a first-party Work backend. It is the third backend, after
OpenCode and pi/SSH. It drives an OpenAI-compatible model. It event-sources each
session as whelk-core `SessionEvent`s, and it serves them over HTTP + SSE. Thus
the `WhelkHubAdapter` of the app decodes **native** events with no mapper.

This crate is build sequence steps 2 to 5 of
[`docs/server-api.md`](../docs/server-api.md) §12: HTTP+SSE, auth, session
create/events, and a **multi-round agent loop**. The loop advertises the
[`whelk-tools`](../whelk-tools) functions to the model. It executes the tool
calls against the session workspace and sends the results back to the model. It
continues until the model gives a final answer.

- **Read tools** (`read_file`/`list_dir`/`grep`/`glob`) run freely.
- **Mutating tools** (`write_file`/`edit_file`/`bash`) wait behind a
  `permission_request` that the app answers.
- **`bash` runs inside the OS isolation of
  [`whelk-sandbox`](../whelk-sandbox)**: the filesystem is scoped to the
  workspace, network egress is denied, and an allowlist controls executables. It
  never runs on the host.

## Stack

The stack is `tokio + hyper`, with hand-rolled SSE. It uses no axum and no
reqwest. The roadmap Decision ("whelk-server HTTP/async + OpenAI-compat client
stack") got its answer here: the smallest tree over the audited async base. That
tree is the nearest to the serde-only ethos of whelk-core. The HTTP surface had
six routes then and has approximately one hundred now (`docs/server-api.md` §5 is the
list). Each new route is a new match, not a router entry. The SSE framing was
hand-rolled from the start. Thus a framework still gives no benefit.

The server **reuses the event model, the SSE parser and the OpenAI→SessionEvent
mapper from whelk-core** (`ChatStreamMapper`, `SseParser`, `SessionEvent`).
Thus the events that the server emits can never drift from the events that the
Swift client would make.

## Install

**One command.** On a new macOS or Linux machine, this command gets the `whelk`
CLI and runs `whelk server install`:

```bash
curl -fsSL https://getwhelk.com/install.sh | sh
```

The script reads the channel pointer, checks the SHA-256 of the CLI, installs it
to `~/.local/bin`, and runs the install below. Set `WHELK_SERVER_CHANNEL` to pick
a channel. Read the script first with `curl -fsSL https://getwhelk.com/install.sh`.

There are two ways to install. A person who does not work on the server must
use the first way.

**From a release.** The `release-server` lane publishes the image on GHCR and the
two Linux binaries, for amd64 and arm64. The `release-server-macos` lane publishes
the signed binary for macOS. Each lane publishes only what it built and
checked. `release-server` starts the x86_64 binary and the image. It checks only
the format of the aarch64 binary.

Each binary carries llama.cpp's `llama-server` as its engine (ADR-0144). The
engine is a second file on each platform, `whelk-llama-<platform>.tar.gz`. It
unpacks to a `whelk-llama` directory, and that directory must be next to the
`whelk-server` binary. The container image holds both at `/usr/local/bin`.

The lanes push each binary to `downloads.getwhelk.com`, under its channel and
its version: `server-linux/<channel>/<version>/` and
`server-macos/<channel>/<version>/`. The channel is `live`, `beta` or `nightly`.
`<version>` is the version that `<channel>/latest.json` names: `2026.10.0` on
`live`, and the version and the build, such as `2026.10.0-1359`, on `beta` and
`nightly`.
`<channel>/latest.json` names the current version, the URL and the SHA-256 of
each binary on that channel. Each binary has a `.sha256` and a `.sha256.minisig`
next to it: the digest, and a signature over that digest. Thus a person can check a
download with no GitHub account. The public key is on getwhelk.com.

The simplest path reads that pointer for you. `whelk server install` gets the
binary and the engine for this machine, checks the digest and the signature of
each, puts them in `~/.local/bin`, and installs the service. `whelk server update`
does the same for a server that is already installed, and it replaces the
binary and the engine together. `WHELK_SERVER_CHANNEL` selects the channel.
The default is `live`.

_macOS_: one universal file for Intel and Apple silicon. A Developer ID
Application certificate signs it, and Apple notarizes it. Thus macOS opens it,
and nobody must remove a quarantine attribute from a process that runs commands
on their machine. The file is not stapled. That is a property of the format, not
an error. A bare Mach-O has no place to keep a notarization ticket. Thus
Gatekeeper asks Apple once on the first run, and never again.

```bash
curl -fLO https://downloads.getwhelk.com/server-macos/<channel>/<version>/whelk-server
curl -fLO https://downloads.getwhelk.com/server-macos/<channel>/<version>/whelk-server.sha256
curl -fLO https://downloads.getwhelk.com/server-macos/<channel>/<version>/whelk-llama-macos.tar.gz
curl -fLO https://downloads.getwhelk.com/server-macos/<channel>/<version>/whelk-llama-macos.tar.gz.sha256
shasum -a 256 -c whelk-server.sha256
shasum -a 256 -c whelk-llama-macos.tar.gz.sha256
chmod +x whelk-server
tar -xzf whelk-llama-macos.tar.gz
WHELK_SERVER_TOKEN=your-secret ./whelk-server
```

_Linux_: one file for each architecture. `uname -m` tells you which one:

```bash
arch=$(uname -m)   # x86_64 or aarch64
curl -fLO https://downloads.getwhelk.com/server-linux/<channel>/<version>/whelk-server-linux-$arch
curl -fLO https://downloads.getwhelk.com/server-linux/<channel>/<version>/whelk-server-linux-$arch.sha256
curl -fLO https://downloads.getwhelk.com/server-linux/<channel>/<version>/whelk-llama-linux-$arch.tar.gz
curl -fLO https://downloads.getwhelk.com/server-linux/<channel>/<version>/whelk-llama-linux-$arch.tar.gz.sha256
sha256sum -c whelk-server-linux-$arch.sha256
sha256sum -c whelk-llama-linux-$arch.tar.gz.sha256
install -m 755 whelk-server-linux-$arch ~/.local/bin/whelk-server
tar -xzf whelk-llama-linux-$arch.tar.gz -C ~/.local/bin
WHELK_SERVER_TOKEN=your-secret whelk-server
```

Then use systemd to keep the server on. The release publishes the installer and
the files that it reads next to the binary. A server that you must restart
by hand is not installed.

```bash
curl -fLO https://downloads.getwhelk.com/server-linux/<channel>/<version>/install-systemd.sh
curl -fLO https://downloads.getwhelk.com/server-linux/<channel>/<version>/whelk-server.service
curl -fLO https://downloads.getwhelk.com/server-linux/<channel>/<version>/server.env.example
curl -fLO https://downloads.getwhelk.com/server-linux/<channel>/<version>/whelk-server-update.service
curl -fLO https://downloads.getwhelk.com/server-linux/<channel>/<version>/whelk-server-update.timer
sh install-systemd.sh
```

The installer uses the binary on your PATH, or a path that you give it. It never
overwrites an environment file that you already have. The two update units are
for the opt-in update timer. Each of these files has its own `.sha256` and `.sha256.minisig` next to it. Thus you can check the
installer before you run it.

**What the engine runs on.** On Linux, `llama-server` uses the CPU, and it
picks the best CPU variant at run time. It also uses Vulkan when the host has a
Vulkan loader and a driver. On macOS, it uses Metal on Apple silicon and the
CPU on Intel, and it needs macOS 13.3 or newer. The container uses the CPU
only. The engine has no CUDA and no ROCm. It reads only GGUF, so an MLX model
needs `mlx_lm.server`. An engine that you set in `server.env` wins over it.

**The Linux binary needs glibc 2.34 or newer.** That is Debian 12, Ubuntu 22.04,
RHEL 9, and all later releases. On an older x86_64 system, use the container.
It carries its own libc and has no such minimum. The published image is amd64
only, so an older aarch64 system has no published path.

That number is **measured and checked**, not derived. The release lane reads the
highest `GLIBC_` symbol that each binary and each engine file references. The
lane fails if that symbol is above the number in this file. Thus this sentence
cannot become false without notice when a dependency calls a newer symbol.

Measure the number. Never use the glibc of the builder. That number is the
maximum that a binary can need, not what it needs. If you use it, the minimum
becomes higher than the minimum of the product.

To run the server on a VPC and not on a machine you own, read
[`docs/cloud-deployment.md`](../docs/cloud-deployment.md). It uses the same
artifacts and a tailnet-only posture. It also says plainly what a cloud provider
can see.

**The source of Whelk Server is under the Apache-2.0 license** (see
`LICENSING.md`). The repository stays private until the open-core public flip
(WHK-1200), so no source tarball is published yet. The section below is for
work on the server from a clone, and a clone needs access to the repository.

**From a clone**, for work on the server:

```bash
cd whelk-server
WHELK_SERVER_TOKEN=your-secret cargo run
# → 2026-10-04T16:00:00.000Z info  on http://127.0.0.1:41235 (bearer auth on; loopback unless WHELK_SERVER_HOST is set)
```

## See what it does

The server writes to stderr. `WHELK_SERVER_LOG` sets the quantity of output:
`error`, `warn`, `info` or `debug`. The default is `info`, which gives one
timed line for each request: the caller, the route, the status, the duration,
and for inference the model, the tokens and the time to the first byte. `debug`
adds a line for each turn and each model call. `WHELK_SERVER_LOG_FORMAT=json`
writes JSON lines. `whelk server logs --follow --level --since --grep --json`
reads the log. docs/server-api.md section 4.2 gives the line format.
`--verbose` is the same as `debug`, and it has priority over the variable.

```bash
WHELK_SERVER_TOKEN=your-secret cargo run -- --verbose
```

Under the LaunchAgent, both streams go to `~/Library/Logs/Whelk/whelk-server.log`.
Thus set the level in `~/.config/whelk/server.env` and restart:

```bash
launchctl kickstart -k gui/$(id -u)/com.whelk.server
```

A log line carries shapes, never content: a session id, a model, a host, a
request size, a status. No prompt, no reply, no tool argument and no token gets
into the log. A log is a plain-text file that stays after the process stops, and
the record belongs in the encrypted event log. `tests/log_carries_no_content.rs`
reads the source of this crate and fails on a line that breaks the rule.

## Hold the agent stack in files

The agent stack is the models and upstreams, the harnesses, the skills, the
connectors, the rules and the rung table. Whelk Server reads it from versioned
JSON files in `WHELK_SERVER_STACK_DIR` (default `~/.config/whelk/stack`). Put
the directory in git, and a change to the stack is a diff that you can review,
test and roll back. A stack file wins over `server.env`, and `server.env` wins
over the default. Secrets, ports and paths stay in `server.env`.

```bash
whelk server stack export      # write the stack items in server.env as files
whelk server stack check       # check the files before a restart
whelk server stack             # the stack that the running server uses
```

The server refuses to start on a stack file that it cannot read whole, and the
refusal names the file, the key and the fix. `docs/agent-stack.md` describes
each file.

## Configure it from a browser

Without this page, you configure a headless install when you edit a file over
SSH and restart the service. Whelk Server can serve a settings page at `/admin`
in place of that. The page is off until you turn it on:

```bash
WHELK_ADMIN_ENABLED=1
```

The page binds to the same address as the server, not to loopback. Its purpose
is a server on a headless machine that a person configures from a laptop over a
private network. With loopback, the person would need an SSH port-forward to get
to a configuration page. The page exists to remove that difficulty.

**What authenticates it.** `WHELK_SERVER_TOKEN`, and nothing else. There is no
login and no account. The page itself carries no settings, so the server serves
it without the token. Every read and every write behind the page needs the
token, and you paste the token into the page. The page keeps the token for that
page only. The browser never stores it.

**What it can change.** The page can change the settings named in
`whelk-server/src/settings.rs`. They are a subset of the settings that
`packaging/server.env.example` documents. The server refuses all other settings by
name. Thus the page can never become a second source of truth for a setting
that nothing documents. Cloud provider keys are deliberately not in the list.

**A change needs a restart.** The server reads every setting once at startup.
Thus nothing that the page writes applies until the service restarts. The page
says so and gives you the command. It does not look as if it applied a change
that it did not apply.

**A write cannot leave you without a file.** The new contents go to a sibling
file with mode 600. The server then renames that file over the target. Thus a
full disk or a crash leaves the old file intact, not a truncated file. The token
is in that file, and the server does not start without a token. Thus a partial
write would give a server that does not come back.

**Over plain HTTP, the token crosses the network in clear text.** The page reads
the address that the browser used, and it gives a warning in the same words as
the clients: loopback, local, or exposed. Put the server behind a private
network or a VPN before you turn this page on.

## Keep it running

An armed turn continues on the server after you close the app. It is still
there when you go to a different device. Both statements are true only while
this process is alive. A server that stops at a reboot thus no longer does what
the feature promises, and nothing reports it.

```bash
./packaging/install-launchagent.sh
```

The script writes `~/.config/whelk/server.env` with mode 600 and a generated token.
It starts the server at every login. Run it again after a rebuild, and it points
the agent at the new binary. It never overwrites that configuration file. A lost
token that a phone already paired with is the worst result that an installer
here could cause. `--uninstall` removes the agent and does not change the
configuration.

The script uses a LaunchAgent and not a LaunchDaemon. A LaunchDaemon runs as
root before a person logs in. This process executes the commands of an agent
and reads the login keychain. Thus it must run as the person who owns them, with
no more authority than that person has.

The script also creates a hidden user, `_whelkwork`, and a sudo rule that lets
your account run commands as that user. Thus sudo asks for your password once. Read `packaging/install-launchagent.sh` before you run it.

On Linux, a **systemd user service** does the same job, for the same reason:

```bash
./packaging/install-systemd.sh
```

It has the same contract as the macOS installer. It writes the same
configuration file with mode 600 and never overwrites one. `--uninstall` does
not change the file. There are two notes for Linux only. The script states both
of them, so that you do not discover them later.

systemd stops the services of a user at logout. Thus an armed session would
stop with the ssh connection that started it. `loginctl enable-linger` keeps the
services on, and the installer turns it on, because the server must always be
on. This setting changes the behavior of the account on that machine. Thus the
script says so when it turns the setting on. Where the account cannot enable it
itself, the script prints the `sudo` line. `--uninstall` says that lingering
stays on. It does not turn lingering off, because the account can need it for a
different purpose.

The hardening of the unit stops where it would conflict with the sandbox.
`ProtectSystem=full` is set. `ProtectHome`, `ProtectSystem=strict` and
`NoNewPrivileges` are deliberately not set. `NoNewPrivileges` would stop the
`sudo -n wg set` calls of the private network. The server exists to run an
agent that reads and writes real files. If a person must make a unit less strict
before the product works, the next person learns to remove all of the
hardening.

The installer also reports whether the kernel has Landlock and seccomp. It is
careful about what their absence means. `whelk-sandbox` is fail-closed. Thus a
kernel without them does not give a less-confined hub. It gives a hub whose
agent cannot execute anything.

### An install from before the rename

Whelk Server was installed as `whelk-hub` before WHK-1423. That install has
`hub.env` with `WHELK_HUB_` names, the `whelk-hub` unit or the `com.whelk.hub`
LaunchAgent, and a `whelk-hub` binary. This server refuses to start while a
`WHELK_HUB_` name is set without its `WHELK_SERVER_` twin. The refusal names
each key.

Run `whelk server update`. It does these steps in this order:

1. It downloads the release and checks it.
2. It copies `hub.env` to `server.env` and renames each `WHELK_HUB_` key. The
   new file has mode 600. Comments and other keys stay as they are.
3. It stops the old service and puts `whelk-server` beside the old binary.
4. It installs the new service and checks that the server answers.
5. It removes the old service, the old binary and `hub.env`.

If the new server does not answer, it removes the new service and starts the
old one again, with its own binary and settings. `whelk server install` moves
an old install in the same way. A second run changes nothing. The state in
`~/.whelk` does not move, because its path does not name the old product.

The nightly channel had an older name (ADR-0152). When `server.env` sets
`WHELK_SERVER_CHANNEL` to that name, `whelk server install` and `whelk server
update` change the value to `nightly` in place. The file keeps mode 600, and
comments and other keys stay as they are. The run that makes the change uses
`nightly`. A second run changes nothing. No release is written under the old
channel name, so an older CLI on that channel finds no new release. Run
`whelk server update` once with the current CLI to move the install.

An older `whelk hub update` still reads `hub-linux/` and `hub-macos/`, which
the release lanes keep writing. It installs the new binary under the old name.
That binary refuses the old names, so the update does not answer, and the older
CLI puts the old binary back. The old server keeps running, and its log says to
run `whelk server update`.

`packaging/server.env.example` is the annotated template. The docs site gives the
same information to a reader who is not in this repository:
<https://getwhelk.com/docs>

## Run it on this machine

`dev.env.example` is the development equivalent of that template. The two files
are different on purpose. The packaging file is a deployment template. It
leaves the token blank and makes every capability a comment, because an
installer must never write a working secret. This file is a configuration that
runs without changes.

```bash
cd whelk-server
cp dev.env.example dev.env
set -a; . ./dev.env; set +a
cargo run
```

The server reads the process environment and loads no file itself. Thus
`set -a` is the full mechanism. Git ignores `dev.env`. The crates are one Cargo
workspace. Run `cargo run -p whelk-server` from the repository root, or
`cargo run` from this directory.

The file binds loopback, starts no capability that reaches the network, and
holds a token that is not a secret. The file contains the `curl` calls that
prove that the server is up. One of them is the `GET /app` handshake, which the
app checks first.

The table gives the configuration (env) that an operator sees first.
`packaging/server.env.example` is the annotated template. It does not list every
setting. `src/settings.rs` names the settings that the `/admin` page can change:

| Var                                        | Default             | Meaning                                                                                                                                                                                                                                                                                                                                     |
| ------------------------------------------ | ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `WHELK_SERVER_PORT`                        | `41235`             | Listen port (the adapter/mock default).                                                                                                                                                                                                                                                                                                     |
| `WHELK_SERVER_HOST`                        | `127.0.0.1`         | Bind address. **Loopback by default.** Set a host to expose it (a deliberate act).                                                                                                                                                                                                                                                          |
| `WHELK_SERVER_TOKEN`                       | _required_          | Bearer token. Most routes need it. The server does not start with a blank token or the built-in `dev-token`, on any bind.                                                                                                                                                                                                                   |
| `WHELK_SERVER_MAX_TURNS`                   | `4`                 | The number of sessions that can **stream from the model** at the same time (a shared permit pool). A session holds the permit for one model round, not for the full turn. A turn that runs local tools or waits on a permission answer holds no slot. Thus a permission wait at human speed never blocks the model call of a fresh session. |
| `WHELK_SERVER_MODEL_CONNECT_TIMEOUT_SECS`  | `10`                | How long a Work session and the `/v1` proxy wait to connect to a model server, from 1 to 120 s. The server does not start with a value outside the range.                                                                                                                                                                                   |
| `WHELK_SERVER_MODEL_RESPONSE_TIMEOUT_SECS` | `600`               | How long a Work session and the `/v1` proxy wait for the head of an answer, from 10 to 7200 s. The wait includes the prefill of the prompt, so a long prompt on a local model can need more.                                                                                                                                                |
| `WHELK_SERVER_MODEL_IDLE_TIMEOUT_SECS`     | `600`               | The longest gap in a streamed answer to a Work session, from 10 to 7200 s.                                                                                                                                                                                                                                                                  |
| `WHELK_SERVER_PERSIST_PERSONAL_SESSIONS`   | `false`             | By default, the server writes nothing of a personal session to disk. With `true`, it keeps the transcript, event log and queued prompts of each personal session under `WHELK_SERVER_SESSIONS_DIR` until the session ends, so a restart does not lose its context. The server refuses to start with any other value.                        |
| `WHELK_SERVER_SESSIONS_DIR`                | `~/.whelk/sessions` | Where a hosted session (a loop, a schedule) keeps its event log, so that the log stays after a restart. By default, a personal session that runs through the server never uses it. See `WHELK_SERVER_PERSIST_PERSONAL_SESSIONS`.                                                                                                            |
| `WHELK_SERVER_SESSION_RETENTION`           | `pulled`            | `pulled` keeps a hosted log until its owner reads all of it. Then `WHELK_SERVER_SESSION_KEEP_DAYS` (30) and `WHELK_SERVER_SESSION_KEEP_MB` (512) set a limit on it. `forever` keeps every log. The server never removes the log of a looping or scheduled session.                                                                          |
| `WHELK_SERVER_ACCESS_LABELS`               | `open`              | The access labels for shared output, lowest first. When it is unset, every viewer holds the one label `open`.                                                                                                                                                                                                                               |
| `WHELK_SERVER_ACCESS_SOURCES`              | _unset_             | A label for each connector id, as `github:team`. `workspace` labels the workspace. A source with no label gets the highest label.                                                                                                                                                                                                           |
| `WHELK_SERVER_ACCESS_SEATS`                | _unset_             | A clearance for each roster seat, as `sub:label`. A seat holds its label and every lower label. A seat with no clearance holds only the lowest label.                                                                                                                                                                                       |
| `WHELK_SERVER_BRAIN_URL`                   | _unset_             | The MCP address of an org brain that the operator runs. When it is unset, the server uses the `brain` product. With neither, the brain is off. See `docs/brain.md`.                                                                                                                                                                         |
| `WHELK_SERVER_BRAIN_TOKEN`                 | _unset_             | The bearer token for `WHELK_SERVER_BRAIN_URL`.                                                                                                                                                                                                                                                                                              |
| `WHELK_SERVER_BRAIN_SOURCES`               | _unset_             | What the brain reads, as `github:owner/name,files:/absolute/path`. `WHELK_SERVER_ACCESS_SOURCES` labels `github` and `workspace`.                                                                                                                                                                                                           |
| `WHELK_SERVER_BRAIN_INGEST_SECS`           | `3600`              | The seconds between two ingest passes. The minimum is 60.                                                                                                                                                                                                                                                                                   |
| `WHELK_PUSH_RELAY_URL`                     | _unset_             | Where to ask for a content-free wake when a session waits on a question, for example `https://relay.getwhelk.com/wake`. **Unset means that pushes are off**, which is the default: no registry read, no outbound call, no change in behavior.                                                                                               |
| `WHELK_PUSH_RELAY_TOKEN`                   | _unset_             | The shared secret for that relay. It is necessary together with the URL. Thus nobody can use an open relay endpoint to send pushes to tokens that another person collected.                                                                                                                                                                 |

## Surface

`docs/server-api.md` §5 gives the surface. Most routes need the bearer token. A
few answer without it: the `/admin` page, `/.well-known/whelk`, `/healthz`, and
`POST /seat/accept`, which a one-time code gates. The product routes check
tokens of their own. The routes below need the bearer token:

- `POST /session` → `{session_id}`. The body takes 13 keys, and `src/session_limits.rs` lists them. A session needs either `workspace` or `git`. With neither, the answer is `400`, because the server has no safe default. The server answers `400` for a key that it does not accept, and names the key. It never ignores the key. `mcp` is an MCP grant for one session. The server holds it in memory until `DELETE` or until it expires. `egress_allowlist` names the hosts that the commands of the session can reach (macOS only; Linux answers `422`). `docs/server-api.md` §5 gives the detail.
- `GET /events?session=<id>&since=<seq>`: SSE of `id: <seq>\ndata: <SessionEvent JSON>\n\n`. A bare connect is live. `?since=<n>` replays the events with seq > n (`since=-1` from the start).
- `POST /session/<id>/message` `{text}` → puts the message in a queue. A worker for each session runs turns one at a time, in order. Thus a message that arrives during a turn runs as the **next** turn. A single OpenAI completion cannot change direction during the stream. The server emits no user event. The app records the message of the user, and the log carries only the assistant/tool stream.
- `POST /session/<id>/abort`: cancels the turn that runs.
- `GET /session/<id>/diff`: the uncommitted `git diff` of the workspace, run under the sandbox. It returns `{ diff, reason? }`. `reason` says why an empty answer is empty (no git, not a repository).
- `POST /session/<id>/permissions/<req>` `{option_id}`: answers a parked write-tool permission (`once`/`always`/`reject`). `always` approves calls in that permission scope until the session ends. The start of a scheduled run clears every `always` answer. The answer is 404 if no request with that id waits.

## Deliberate skeleton simplifications

- **Model context** is a parallel `transcript` that the server keeps, not a
  fold over the event log. The wire that the app sees (the `SessionEvent` log)
  is the real contract, and this has no effect on it. A rebuild that folds the
  log is a follow-up.
- **HTTP or HTTPS** to the model endpoint. Local serving (LM Studio / Ollama /
  mlx-lm) is `http://`. A cloud upstream named in `WHELK_UPSTREAMS` is
  `https://`, with its key from `WHELK_UPSTREAM_<NAME>_KEY` (`upstream.rs`). The
  server holds that key, and the client never sees it.
- Sessions that the server hosts (a loop, a schedule) keep their event log on
  disk under `WHELK_SERVER_SESSIONS_DIR`. They come back after a restart with their
  history (RD-1057). By default, a personal session that runs through the
  server is in memory only, because the device record is canonical for it. With
  `WHELK_SERVER_PERSIST_PERSONAL_SESSIONS=true`, the server keeps the same files
  for a personal session until it ends, so it continues after a restart with
  its context (WHK-1435).

## Test

```bash
cargo test          # unit + tests/integration.rs (hub vs a fake model server)
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

CI: the `rust` job in `.github/workflows/ci.yml`. It runs
`scripts/test-rust-workspace.sh` over every crate in the workspace.
