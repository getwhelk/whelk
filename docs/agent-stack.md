# The agent stack as files

The agent stack is the set of decisions that make an agent on Whelk Server:
the models and their upstreams, the harnesses, the skills, the connectors, the
rules and the rung table. Whelk Server reads the stack from a directory of
versioned files on the operator's own server. A change to the stack is a diff
that the operator can review, test and roll back. Put the directory in git.

This page is for an operator. `docs/server-api.md` describes the route.

## The directory

`WHELK_SERVER_STACK_DIR` names the directory. The default is
`~/.config/whelk/stack`, beside `server.env`.

| File              | What it holds                                         |
| ----------------- | ----------------------------------------------------- |
| `models.json`     | The upstreams, the per-task routes and the model host |
| `harnesses.json`  | The ACP harnesses                                     |
| `skills.json`     | The playbooks and the keys that sign them             |
| `connectors.json` | The named MCP servers, search, feeds and the gateway  |
| `rungs.json`      | The default rung, and facts that a rung adds          |
| `rules.json`      | The operator rules, in the `WHELK_RULES_PATH` format  |
| `hooks.json`      | The operator hooks, in the `WHELK_HOOKS_PATH` format  |

Each file is optional. A file that is not there sets nothing. The server reads
only the files above. It refuses a `.json` file with a different name, because
a misspelled file name must not look like a file that took effect. Other files,
such as a `README.md` or `.git`, are permitted.

Each file except `rules.json` and `hooks.json` starts with `"version": 1`. The
server refuses a version that it does not read.

## Precedence

A stack file wins over the environment, and the environment wins over the
default.

- A file owns each top-level key that it declares, and each value under that
  key. For example, when `models.json` declares `model_host` without
  `command`, the server does not read `WHELK_MODEL_HOST_COMMAND`.
- The server reads the environment for each item that no file declares. Thus an
  existing `server.env` works with no stack directory, and with a stack
  directory that holds only part of the stack.
- When a file shadows a value in the environment, the server writes a warning
  at startup. The warning names the variable and the file. `GET /stack` lists
  the same lines under `shadowed`.

The server resolves the stack one time, at startup, before any part of it
reads a setting. Restart the server to apply a change.

## Secrets stay in the environment

A stack file never holds a secret. Secrets, ports and paths stay in
`server.env`.

- An upstream key stays in `WHELK_UPSTREAM_<NAME>_KEY`.
- A named MCP server names the variable that holds its token in `bearer_env`.
- The environment of a harness stays in `WHELK_ACP_<NAME>_ENV`, so the dsh
  harness reads `WHELK_ACP_DSH_ENV`.
- The brought MCP servers stay in `WHELK_MCP_SERVERS` and
  `WHELK_MCP_STDIO_SERVERS`, because their addresses and arguments can carry a
  token.
- The server refuses a URL in a stack file with a user, a password or a query
  string, because that is where a credential goes.

A stack file names no host that the environment could not name. Each URL in a
file is an endpoint that the operator configures, and each connector keeps its
host policy.

## The files

Each key below has the meaning of the environment variable beside it.

### models.json

```json
{
  "version": 1,
  "upstreams": [
    {
      "name": "lmstudio",
      "url": "http://127.0.0.1:1234/v1",
      "exposure": "local"
    },
    {
      "name": "cloud",
      "url": "https://api.example.com/v1",
      "exposure": "cloud",
      "context": 128000
    }
  ],
  "routes": {
    "general": ["lmstudio/qwen3"],
    "code": ["certified", "lmstudio/qwen3-coder"]
  },
  "model_host": {
    "name": "builtin",
    "model": "certified",
    "command": ["llama-server", "--port", "8091"]
  }
}
```

| Key                    | Variable                          |
| ---------------------- | --------------------------------- |
| `upstreams[].name`     | `WHELK_UPSTREAMS`                 |
| `upstreams[].url`      | `WHELK_UPSTREAM_<NAME>_URL`       |
| `upstreams[].exposure` | `WHELK_UPSTREAM_<NAME>_EXPOSURE`  |
| `upstreams[].context`  | `WHELK_UPSTREAM_<NAME>_CONTEXT`   |
| `routes.<task>`        | `WHELK_ROUTE_<TASK>`              |
| `ladder.<task>`        | `WHELK_LADDER_<TASK>`             |
| `ladder.routine_max`   | `WHELK_LADDER_ROUTINE_MAX_TOKENS` |
| `ladder.rules`         | `WHELK_LADDER_RULES`              |
| `model_host.name`      | `WHELK_MODEL_HOST_NAME`           |
| `model_host.model`     | `WHELK_MODEL_HOST_MODEL`          |
| `model_host.command`   | `WHELK_MODEL_HOST_COMMAND`        |

The tasks are `general`, `code` and `research`. A route entry is
`<upstream>/<model>` or `certified`. The model host port stays in
`WHELK_MODEL_HOST_PORT`.

The ladder routes a task by difficulty. A `WHELK_LADDER_<TASK>` rung is
`<band>:<upstream>/<model>`, where the band is `routine` or `hard`. The ladder
is off until the operator sets it. See `docs/server-api.md` for the full rule
language.

### harnesses.json

```json
{
  "version": 1,
  "harnesses": {
    "dsh": { "command": ["dsh", "acp"], "network": false },
    "claude-code": { "command": ["claude-code", "acp"], "network": true }
  }
}
```

Each key is a harness name of one to 32 lowercase letters, digits or hyphens.
A client arms one by name through `POST /session/acp/<name>`; `POST /session/dsh`
arms the `dsh` harness. For the `dsh` harness, `command` reads from
`WHELK_ACP_DSH_COMMAND` and `network` from `WHELK_ACP_DSH_NETWORK` when no file
is present. The network is off unless the entry sets `true`. The environment of
a harness holds secrets, so it stays in `WHELK_ACP_<NAME>_ENV`, never in this
file. The server merges it at load. A hosted ACP session records its harness and
resumes on the same harness after a restart.

### skills.json

```json
{
  "version": 1,
  "playbooks": ["/srv/whelk/playbooks"],
  "playbook_roots": ["<base64url key>"]
}
```

`playbooks` is `WHELK_PLAYBOOKS`, and `playbook_roots` is
`WHELK_PLAYBOOK_ROOTS`. A skill library over MCP is not built.

### connectors.json

```json
{
  "version": 1,
  "mcp_servers": [
    {
      "name": "tracker",
      "url": "https://tracker.example/mcp",
      "bearer_env": "TRACKER_TOKEN",
      "seats": true
    }
  ],
  "stdio_network": ["notes"],
  "searxng_url": "http://127.0.0.1:8888",
  "feeds": ["https://news.example/feed.xml"],
  "embed": { "url": "http://127.0.0.1:11434/v1", "model": "nomic-embed-text" },
  "gateway": {
    "enabled": true,
    "connectors": ["notion"],
    "tools": ["local_files.read_file"]
  }
}
```

| Key                  | Variable                   |
| -------------------- | -------------------------- |
| `mcp_servers`        | `WHELK_SERVER_MCP_SERVERS` |
| `stdio_network`      | `WHELK_MCP_STDIO_NETWORK`  |
| `searxng_url`        | `WHELK_SEARXNG_URL`        |
| `feeds`              | `WHELK_FEEDS`              |
| `embed.url`          | `WHELK_EMBED_URL`          |
| `embed.model`        | `WHELK_EMBED_MODEL`        |
| `gateway.enabled`    | `WHELK_GATEWAY_ENABLED`    |
| `gateway.connectors` | `WHELK_GATEWAY_CONNECTORS` |
| `gateway.tools`      | `WHELK_GATEWAY_TOOLS`      |

The gateway workspace, the memory path and the notebooks path stay in the
environment.

### rungs.json

The rung table decides which calls park for approval on each rung of the
autonomy ladder (ADR-0079). The server carries the built-in table as a
versioned file, `whelk-server/src/stack/builtin-rungs.json`. The ladder tests
load that file.

| Rung               | Parks a call that has one of these facts   |
| ------------------ | ------------------------------------------ |
| `every_action`     | `every_call`                               |
| `writes`           | `side_effecting`, `third_party`            |
| `leaves_workspace` | `third_party`, `shell`, `leaves_workspace` |
| `network_only`     | `third_party`                              |

The built-in default is `leaves_workspace`. An operator file can move the
default, and it can add a fact to a rung:

```json
{
  "version": 1,
  "default": "writes",
  "rungs": { "network_only": { "also_parks": ["shell"] } }
}
```

A file can never take a fact away from a rung. Each client describes a rung by
what it asks, so a rung that asks less than its words would mislead a person.
The default applies to a session that names no policy. A client that sends a
policy keeps it.

## Commands

- `whelk server stack` prints the effective stack: each item, its value, its
  source (stack, environment or default) and its variable. It reads
  `GET /stack`.
- `whelk server stack check [<dir>]` checks a stack directory and prints the
  stack that it makes, with no restart. Check a change before you restart the
  server.
- `whelk server stack export [<dir>]` writes the stack items in `server.env` as
  stack files. It never replaces a file. It lists each variable that a stack
  file now holds. Read the files, remove those lines from `server.env`, then
  restart the server. An item that a stack file cannot hold, such as a URL
  with a token in its query, stays in the environment, and the command says
  why.

The two `check` and `export` commands run `whelk-server stack check` and
`whelk-server stack export` with the assignments in `server.env`. In a
container, run `whelk-server stack` in the container.

## Errors

The server refuses to start on a stack file that it cannot read whole. Each
line of the refusal names the file, the key, the problem and the fix:

```
refusing to start: the agent stack in /home/op/.config/whelk/stack is not valid, ...
  models.json: upstreams[0].exposure: "nearby" is not an exposure. Write local or cloud, or leave the key out to decide by the address.
```

The server also refuses a stack file or a stack directory that any user on the
machine can write, because the stack names the programs that the server runs.
Run `chmod o-w` on it.

The admin page shows a setting that a stack file holds as read-only, and it
names the file. A write to that setting through the admin page is refused,
because the file would win at the next restart.
