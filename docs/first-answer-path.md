# From a new Whelk Server to the first answer on a phone

This document counts the steps a person does between a new Whelk Server install
and the first reply on a phone. It records what can fail at each step and what
each step costs. It then gives the path after the model host pulls the model.

Three decisions bound the path:

- ADR-0065: Whelk Server may download a model that the user selects, verify it,
  and serve it.
- The operator installs the inference engine, or the Mac appliance
  preinstalls it.
- ADR-0144: Whelk Server carries `llama-server` from llama.cpp, and serves a
  GGUF model with it when no engine is set. An engine that the operator
  installed wins when it is set.
- The maintainer, 2026-10-03: when Whelk Server serves a model that it downloaded, it
  starts a model-specific engine, such as ds4, for the models that engine
  supports.

The apps are clients. They never download, bundle or manage a model. No step
below moves model work onto a phone.

## The path before the model host pulls the model

| #   | Step                                                                    | What can fail                                                                                 | Cost                                   |
| --- | ----------------------------------------------------------------------- | --------------------------------------------------------------------------------------------- | -------------------------------------- |
| 1   | Install the inference engine.                                           | The build does not match the hardware. The engine cannot read the model format.               | Outside Whelk. Minutes to hours.       |
| 2   | Download the signed Whelk Server binary and the `whelk` CLI.            | The architecture is wrong. Gatekeeper refuses an unsigned copy.                               | One download.                          |
| 3   | Run `whelk server install`.                                             | No LaunchAgent or systemd user service. No binary beside the CLI.                             | One command.                           |
| 4   | Edit `server.env`: set `WHELK_SERVER_HOST`.                             | The default is loopback, which a phone cannot reach. A wrong address.                         | A text editor and the right address.   |
| 5   | Edit `server.env`: set `WHELK_MODEL_HOST_COMMAND`.                      | A wrong path. The engine wants other flags.                                                   | A text editor and the engine's manual. |
| 6   | Edit `server.env`: set `WHELK_ADMIN_ENABLED=1`.                         | Without it, `whelk server model pull` gets a `404`, because the pull route is an admin route. | A text editor.                         |
| 7   | Restart the service.                                                    | The person does not know the `launchctl` or `systemctl` command.                              | One command.                           |
| 8   | Run `whelk server model pull <owner/name>`.                             | A malformed repo name. No network. The disk budget refuses the pull.                          | One command.                           |
| 9   | Wait for the download and the hash check. Poll `whelk server model`.    | A file hash does not match. The repo is private.                                              | The model size over the bandwidth.     |
| 10  | Edit `server.env`: set `WHELK_MODEL_HOST_MODEL`.                        | A typo. The engine then starts with no `WHELK_MODEL_PATH`.                                    | A text editor.                         |
| 11  | Restart the service again.                                              | The model path is read only at start, so a forgotten restart serves nothing.                  | One command.                           |
| 12  | Wait for the engine to load the model.                                  | The engine refuses the files. Only the log says so.                                           | The load time. No status to read.      |
| 13  | Install the app on the phone.                                           | None that Whelk controls.                                                                     | One store install.                     |
| 14  | In the setup flow, type the server address.                             | A typo. The VPN is off. The address is loopback.                                              | Typing on a phone.                     |
| 15  | Copy the 64-character token from `server.env` and type it on the phone. | A typo, which reads as `401`.                                                                 | The highest error rate on the path.    |
| 16  | Tap Test.                                                               | Each failure above shows here, one at a time.                                                 | One tap per attempt.                   |
| 17  | Finish the setup flow: stacks, approvals, default model.                | None new.                                                                                     | Three screens.                         |
| 18  | Send the first message.                                                 | The engine is not ready. The model list is empty.                                             | One message.                           |

That is 18 steps. Five of them edit a file, and two of them restart the
service.

## What the model pull changes

### Whelk Server pulls the model that the operator names

`WHELK_MODEL_HOST_MODEL` now turns the model host on by itself. When no copy of
the named repo is in the store, the server pulls it at `main`, checks every
file against the hash that Hugging Face lists, and starts the engine when the
pull is done. The host starts the engine at the end of the pull. It does not
wait for its next check. The pull does not need `WHELK_ADMIN_ENABLED`, because the server
starts it from its own configuration and not from an admin route. The server
pulls once in each run. A failed pull stays failed until the next start, so a
broken repo does not cause repeated downloads.

Every pull reads the total size of the repo before it downloads a byte. The
server refuses a pull that is larger than the free space on the volume that
holds `WHELK_MODEL_DIR`, and it reads that space with `df -Pk`. The `pulling`
reason gives the total size in GB when the server knows it.

This joins steps 6, 8, 10 and 11 into the one setting.

### Whelk Server chooses the engine

The server keeps a table of the engines that it knows how to start
(`whelk-server/src/engine.rs`). Each row holds the model families that the engine
supports, the argument template, and the health path. The operator names each
installed engine by the path of its binary:

```sh
WHELK_SERVER_ENGINE_DS4=/opt/ds4/ds4-server
WHELK_SERVER_ENGINE_DS4_ARGS='--model {model} --host 127.0.0.1 --port {port}'
```

The `_ARGS` line is optional. `{model}` is the GGUF file, `{model_dir}` is its
directory, `{repo}` is the `owner/name` of the model, and `{port}` is
`WHELK_MODEL_HOST_PORT`. A path that names no file is ignored, and the log says
so.

The table holds two engines:

| Engine          | Setting                   | Serves                                                   | Default arguments                                |
| --------------- | ------------------------- | -------------------------------------------------------- | ------------------------------------------------ |
| `ds4-server`    | `WHELK_SERVER_ENGINE_DS4` | The families below, from GGUF files made for ds4.        | `--model {model} --host 127.0.0.1 --port {port}` |
| `mlx_lm.server` | `WHELK_SERVER_ENGINE_MLX` | A model in MLX weights, in a repo whose name says `mlx`. | `--model {repo} --host 127.0.0.1 --port {port}`  |

Whelk Server also carries `llama-server` from llama.cpp (ADR-0144). It is in
the `whelk-llama` directory beside the `whelk-server` binary, and it needs no
setting. Its arguments are `--model {model} --host 127.0.0.1 --port {port}
--alias {repo} --offline --no-ui --cache-reuse 256`. `--cache-reuse 256` lets
the engine reuse a cached run of 256 or more prompt tokens after the prompt
changes in front of it. Thus a Work turn reads the system prompt and the tool
list again only when they change.

The selection rule:

1. When a model is named and pulled, the server takes the first installed
   engine that supports it.
2. Else, when `WHELK_MODEL_HOST_COMMAND` is set, the server starts that general
   engine. The server fills the same placeholders in this command, so the
   engine needs no wrapper script. For example:
   `WHELK_MODEL_HOST_COMMAND='mlx_lm.server --model {repo} --port {port}'`, or
   `WHELK_MODEL_HOST_COMMAND='llama-server -m {model} --port {port}'`. In a general command, `{model}` is
   the one GGUF file of the model, or its directory when the model has no GGUF
   file. A command that holds `{model}`, `{model_dir}` or `{repo}` with no model
   named is refused, and the reason says why.
3. Else, when the model holds one GGUF model, the server starts the
   `llama-server` that it carries.
4. Else, the server refuses. The status and the log name the model, the
   engines that exist, what each supports, and the setting to change. When the
   carried `llama-server` is missing, the reason gives its path and tells the
   operator to run `whelk server update --force`.

ds4 supports DeepSeek V4 Flash and PRO, V4.1 Flash, GLM 5.2 and 5.3, and Qwen
3.8 Flash Next. It reads only GGUF files made for it. The server gives a model
to ds4 when three things are true. The server reads only the name part of
`owner/name`, and it cuts that name into tokens at each character that is not
a letter or a digit.

- `ds4` is one whole token. `cards4u` and `ds40` do not match.
- A family is a run of whole tokens. `GLM-5.2` matches `GLM 5.2`, and
  `GLM-5.25` does not.
- The pulled copy holds exactly one GGUF model. The server ignores `mmproj` and
  `imatrix` files. For a split GGUF (`-00001-of-00003.gguf`), it passes the
  first part, and it refuses a set that does not hold every part. When the repo
  holds two or more models, the server refuses and says which files it found.
  To serve one of them, name the file in `WHELK_SERVER_ENGINE_DS4_ARGS` as
  `{model_dir}/<file>`.

The server fills `{model}`, `{model_dir}` and `{port}` in one pass, so a path
that holds a placeholder is not filled a second time.

A general GGUF of a supported family goes to the general engine, or to the
carried `llama-server` when no general engine is set, because ds4 cannot read
it.

The server supervises each engine the same way. It starts the engine, polls
the health path on `127.0.0.1`, and restarts the engine 3 seconds after it
exits. The host is `ready` only when the health path answers with a model in
its list. An engine that answers `200` with an empty list, or that fails in the
middle of its answer, stays `starting`. The engine gets `WHELK_MODEL_HOST_PORT`
and `WHELK_MODEL_PATH` in its environment, as before.

When a client creates a Work session, the server sends one warm-up request to
the model of the session. The request holds the prefix of the first request of
the session: the system prompt, the project instructions and the full tool
list, in the same order. It asks for one token. The model server then holds
that prefix in its cache, so the first turn does not read it cold. The
warm-up goes to each local model server, LM Studio included, and not only to
an engine that the server started. It never goes to an upstream that is marked
`cloud`, because that request has a cost. The first turn waits for the warm-up
to end, so the two requests do not read the same prefix at the same time. The
log says how long the warm-up took, or why it failed.

A Work session also warms the workspace. A session runs the agent's commands in
whelk-sandbox: on macOS a Seatbelt profile under the `_whelkwork` user, in a VM
from the pool for a macOS build. The session tree today is a fresh `git clone`,
so the first minutes go to the dependency install. With
`WHELK_SERVER_WORK_PREPARE` on, the server keeps one prepared base per
repository and base ref: it clones the repository once, runs the repository's
`.whelk/setup` script or the `WHELK_SERVER_WORK_SETUP` command to install the
dependencies, and records the lockfiles. A new session copies the base, by
copy-on-write on a filesystem such as APFS, so the session starts with the
dependencies in place. The base refreshes when a lockfile changes. The install
runs on the server, with the network, at the same trust as the clone, not
inside the session sandbox, because the install needs the network that the
sandbox denies.

When the host serves a model that the server pulled, the engine also gets two
Hugging Face settings:

- `HF_HUB_OFFLINE=1`. A request that names a different model cannot make the
  engine download it. The engine answers `404`.
- `HF_HUB_CACHE`, which points at `.hf-cache` in the store. The server writes
  this folder again at each start. It holds only the model that the host
  serves, as a link to the checked copy. Thus `mlx_lm.server` loads the model
  by its `owner/name`, and `GET /v1/models` lists it as
  `builtin/<owner/name>`. The engine does not see the other models in the
  Hugging Face cache of the user.

### The choice is visible

The log says which engine serves which model, and when the engine answers. `GET
/config` carries `model_host`, and `GET /admin/models` carries the same object
as `host`:

```json
{
  "state": "ready",
  "model": "org/GLM-5.3-ds4-GGUF",
  "engine": "ds4",
  "program": "/opt/ds4/ds4-server"
}
```

`engine` is `ds4`, `mlx`, `llama` (the carried `llama-server`) or `general`.

`state` is `off`, `pulling`, `starting`, `ready`, `exited` or `refused`.
`reason` is present when the host waits or refuses. `whelk server status` prints
one line from it, so step 12 now has a status to read.

### Whelk Server picks the certified model for the hardware

Set `WHELK_MODEL_HOST_MODEL=certified`, or run
`whelk server install --model certified`. At start, the server reads the memory of
the machine:

- On Apple silicon, it reads the unified memory with `sysctl hw.memsize`.
- On Linux, it reads the GPU memory of the largest card with `nvidia-smi`.

The server puts the machine on the largest tier that its memory reaches. The
tiers are 16, 32, 64, 128, 256 and 512 GB of unified memory, and 8, 12, 16, 24,
32, 48 and 80 GB of GPU memory. The catalog in `whelk-server/src/certified.rs`
gives one model for each tier at most. Each entry records these items:

- The repo, and the commit that the eval measured. The server pulls that
  commit, so a later push to the repo cannot change the model.
- The license of the model.
- The engine that serves it.
- The eval run that certified it: the task, the date, the suite, the hardware
  and the result.

The coding eval in `eval/` supplies the evidence. The catalog holds one entry
today:

| Tier                               | Model                                     | License    | Engine | Eval run                                                                                     |
| ---------------------------------- | ----------------------------------------- | ---------- | ------ | -------------------------------------------------------------------------------------------- |
| 128 GB to 255 GB of unified memory | `lmstudio-community/Qwen3.8-27B-MLX-4bit` | Apache-2.0 | `mlx`  | 2026-10-03, `eval/coding-run.ts` on an Apple M5 Max with 128 GB, through LM Studio |

A Mac with 256 GB or more of unified memory is in a higher tier, and that tier
has no certified model. A tier with no eval run has no certified model. The
server does not take the model of a different tier. The host state is `refused`, and the reason names the
tier and the fix: name a model as `owner/name`, or run the coding eval on that
machine. A machine whose memory the server cannot read gets the same refusal.

`whelk server model` and the `/admin` page show the tier, the certified model, its
license and its eval run, or the reason that there is none. `GET /admin/models`
carries the same data as `certified`.

### The built-in host is one upstream beside the others

The built-in host is never required. LM Studio, Ollama, mlx-lm, vLLM and
llama.cpp stay first-class upstreams in `WHELK_UPSTREAMS`. The server can run
both kinds at once, with the same discovery, routing and failover:

- `GET /v1/models` lists the models of each upstream, and the built-in host
  comes after the upstreams that the operator names.
- A bare model name goes to the first upstream that serves it, so the built-in
  host never takes a model that an upstream of the operator serves.
- A route such as
  `WHELK_ROUTE_CODE=builtin/lmstudio-community/Qwen3.8-27B-MLX-4bit,lmstudio/qwen3.8-27b-mlx`
  can name the built-in host. When one step does not answer, the next step
  answers. The server registers the built-in host before it reads the routes,
  so a route step that names it is kept.

### Install takes the model and the address, and ends with a pairing code

```sh
whelk server install --model org/GLM-5.3-ds4-GGUF --host 100.64.0.2
```

`--model` writes `WHELK_MODEL_HOST_MODEL`. `--host` writes `WHELK_SERVER_HOST`,
and it must be an IPv4 address, because the server binds only IPv4. When
either is given, install restarts the service once. Install then prints:

- what the server does with the model, with the total size when the server
  reports it within 30 seconds, or the reason it refused the pull,
- a sentence when no engine is set: the carried `llama-server` serves a GGUF
  model, and the sentence gives the settings that name another engine. A line
  follows for each of `mlx_lm.server` and `ds4-server` that the CLI finds on
  its `PATH`, with the setting that names it,
- a `whelk://pair` code and a QR for the server's address, token and device key.

`whelk server pair` prints the same code again. A loopback server gets no code. It
gets the sentence that names `--host` instead.

The code carries the server's bearer token, so the install output says to show
it only to the person's own devices. Every client already stores a token from a
pairing code as the row's key: Apple (`PairServerView`), Android
(`ServerStore.applyPairingCode`), Linux (`pairing_view.rs`) and the terminal
(`whelk pair accept`). So the scan needs no client change.

This joins steps 4 and 7 into the install command, and steps 14, 15 and 16 into
one scan.

## The path after the model pull

| #   | Step                                                                      | What can fail                                                                                                  |
| --- | ------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------- |
| 1   | Install the inference engine.                                             | As before. The Mac appliance preinstalls it.                                                                   |
| 2   | Download the signed Whelk Server binary and the `whelk` CLI.              | As before.                                                                                                     |
| 3   | Run `whelk server install --model <owner/name> --host <address>`.         | A repo name that is not `owner/name`. A host that is not an IPv4 address. Both refuse before the install runs. |
| 4   | Name the engine in `server.env` and restart, if install says none is set. | A wrong path, which the log names.                                                                             |
| 5   | Wait until `whelk server status` says `ready`.                            | A failed pull or a refused model. The status names the cause and the fix.                                      |
| 6   | Install the app on the phone.                                             | None that Whelk controls.                                                                                      |
| 7   | Scan the pairing code.                                                    | The phone is not on the network that the address belongs to.                                                   |
| 8   | Finish the setup flow: stacks, approvals, default model.                  | None new.                                                                                                      |
| 9   | Send the first message.                                                   | None new.                                                                                                      |

That is 9 steps, from 18. One file edit remains, and only when no engine is set.

## The path with the carried `llama-server`

Whelk Server carries `llama-server` (ADR-0144), and `whelk server install` fetches
it with the server and checks its digest and its signature. For a GGUF model,
steps 1 and 4 above are gone, so the path is 7 steps. An MLX model or a model
made for ds4 still takes steps 1 and 4.

## Five minutes to a working agent

This section adds the last step, arming a session, and times the whole path. The
times below come from a Mac with an M5 Max on 2026-10-03, with mlx-lm as the
engine and `mlx-community/Qwen3-4B-4bit` (2.3 GB) as the model.

| Step                                              | Time    | Source   |
| ------------------------------------------------- | ------- | -------- |
| Install the engine (`mlx-lm`, cold cache)         | 9.8 s   | measured |
| Download the server and the CLI, check the digest | 3.3 s   | measured |
| Install the service                               | 10 s    | estimate |
| Download and verify the model, at about 22 MB/s   | 102.3 s | measured |
| Wait for the model host to see the finished pull  | 7.7 s   | measured |
| Load the model in the engine                      | 4.5 s   | measured |
| Install the app on the phone                      | 45 s    | estimate |
| Scan the pairing code, finish the setup flow      | 60 s    | estimate |
| First answer                                      | 11.2 s  | measured |
| Arm a session and run one turn with one tool call | 12.8 s  | measured |

That is about 4.5 minutes. The model size and the link speed set most of it.

### Arming needs no typed path

Apple, Android and Linux ask for an absolute path on the server before they
arm a session, unless the server row holds a workspace. A phone user does not
know that path. The pairing code can carry a workspace, so install now writes
one:

```sh
whelk server install --model <owner/name> --host <address> --workspace ~/Whelk
```

`--workspace` takes an absolute path. Install makes the directory when it is
missing and writes `WHELK_SERVER_WORKSPACE` to `server.env`. `whelk server pair` puts
the workspace in the pairing code. Apple, Android and Linux already store it
on the row. The terminal client dropped it, and now keeps it. When no
workspace is named, install says that a paired device will ask for a path,
and how to name one.

### The CLI finds the server it installed

Install tells the person to run `whelk server status` and `whelk server model`.
Before this change, both said "no hub" on the server machine unless the person
exported `server.env` first. The CLI now reads the address and the token from the
installed `server.env` when no other source names a server. The other sources
keep their order: `WHELK_SERVER`, the server's own environment, and then the
record.

### What the install flow removes

Two steps stop a person on a clean machine, and both belong to the model host:

- `WHELK_MODEL_HOST_COMMAND` is split on spaces and fills no `{model}` or
  `{port}`. mlx_lm.server and llama-server read flags, not
  `WHELK_MODEL_PATH`, so the person writes a wrapper script.
- mlx_lm.server fails `GET /v1/models` when `~/.cache/huggingface/hub` does
  not exist, which is true on a clean machine. The server still says `ready`,
  and every client shows no model. The model id is also the absolute path of
  the pulled copy.

The end of a pull wakes the model host at once, so the engine starts without
a wait for the next poll.

### The check

`scripts/time-first-answer.py` runs the part that Whelk owns with the real
server and CLI. A fake Hugging Face endpoint serves a small repo, and a fake
engine serves it. The script writes `server.env` as install writes it, starts the
server, waits until `whelk server status` says `ready`, reads the code from
`whelk server pair`, sends the first message, and arms a session in the
workspace that the code carries. It adds the steps that CI cannot run, from
the table above, and fails when the sum is over 300 seconds or when a step
fails. The `first-answer` job of `ci.yml` runs it on a change to the server,
the CLI or the core. The nightly run of `release.yml` also runs it, with the
release jobs.

## What stays, and why

- **The engine install (step 1), for a model that is not GGUF.** The carried
  `llama-server` reads only GGUF. An MLX model needs `mlx_lm.server`, and a
  model made for ds4 needs `ds4-server`. The operator installs them.
- **The engine path (step 4), for the same models.** The operator names the
  engine. `whelk server install` proposes an engine that it finds on the `PATH`,
  and the operator decides. An appliance that preinstalls the engine can also
  set the path, and then the step is gone.
- **Setup flow screens 3 to 5 (step 8).** The approval policy, the default
  model and routing kept their own screens. One change removed those screens on
  every client (Apple, Android, Linux and the terminal) in one change. The three
  choices keep their recommended defaults and move to settings. The first run is
  now three steps: a welcome, one answer step, and a start step. The answer step
  leads with a no-server answer (a local runtime, the on-device model, or a
  badged cloud key) and offers a Whelk Server as the next step.
- **The admin page for a second model.** `whelk server model pull` still uses the
  admin route. The first-answer path no longer needs it.

## What real hardware must prove

- The default ds4 arguments (`--model`, `--host`, `--port`) are not checked
  against a real `ds4-server`. If they differ, set
  `WHELK_SERVER_ENGINE_DS4_ARGS`, and correct the default in `engine.rs`.
- The `ds4` repo-name marker is the rule for "a GGUF made for ds4". It needs a
  check against the repos that publish ds4 files.
- A full pull, verify and serve of a ds4 model on a Mac, ended by a first answer
  on a phone that scanned the install code.
- A scan of the code on iPhone, iPad, Android and Linux while the setup flow is
  open.
- A full pull of the certified model from Hugging Face on a new Mac. On
  2026-10-03 the host served the certified model through `mlx_lm.server` from a
  store copy of the same commit, beside LM Studio, on the Mac that the eval
  used. The pull itself was not run, because the copy was already on disk.
