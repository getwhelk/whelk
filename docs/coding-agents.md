# Point a coding agent at Whelk Server

You keep the coding agent you already run. One setup step points it at Whelk
Server's OpenAI-compatible API. The step saves a backup of the old setting. One
step restores it.

This page is for Codex, OpenCode and Claude Code. Codex and OpenCode speak the
OpenAI-compatible API. Claude Code speaks the Anthropic Messages API. Whelk
Server answers both, so each agent uses Whelk Server as the model. Claude Code
also reaches Whelk's connectors, memory and tools through the MCP gateway. Read
the Claude Code section below.

Whelk Server runs on your own machine, so the agent sends to your own server,
not to a cloud.

## The base URL and the model

- The base URL is `http://<host>:<port>/v1`. The default is
  `http://127.0.0.1:41235/v1`.
- The host and the port are the ones Whelk Server binds. Read
  `docs/server-colocation.md` for the bind address.
- The model id is the one Whelk Server serves. Run `whelk server model` to list
  the ids. You name one id with `--model`.

## The setup step

```bash
# Write the model setting of each agent, and back up the old setting.
whelk server connect-agent --model <id>

# Name the server when it is not the default, and send a token.
whelk server connect-agent --model <id> --url http://127.0.0.1:41235/v1 --token <token>
```

The command finds the server in this order: the `--url` value, then
`WHELK_SERVER`, then this machine's `WHELK_SERVER_HOST` and `WHELK_SERVER_PORT`,
then the first Whelk Server on this device's roster.

The command writes these files, and saves each old file beside it with the
suffix `.whelk-backup`:

- Codex: `~/.codex/config.toml`. The command sets `model`, `model_provider` and
  a `[model_providers.whelk]` table with the base URL.
- OpenCode: `~/.config/opencode/opencode.json`. The command sets a `whelk`
  provider with the base URL and the model.
- Claude Code: `~/.claude/settings.json`. The command sets `env` with
  `ANTHROPIC_BASE_URL`, `ANTHROPIC_MODEL` and `ANTHROPIC_SMALL_FAST_MODEL`. The
  base URL is the server root, because Claude Code adds `/v1/messages` itself.

The command runs on macOS and Linux. Run it a second time to update the setting.
It reads the pristine backup each time, so a second run matches the first.

## The revert step

```bash
whelk server revert-agent
```

This restores the exact old setting of Codex, OpenCode and Claude Code from the
backup, and removes the backup. An agent that had no config file before loses the
file the command made.

## The token

- Codex reads the token from the `WHELK_API_KEY` environment variable. Export
  the token there before you run Codex.
- OpenCode stores the token in its config file, so you need no environment
  variable for it.
- Claude Code reads the token from `ANTHROPIC_AUTH_TOKEN`, which the command
  writes into `settings.json`. Claude Code sends it as a bearer token.

## Claude Code

Claude Code reaches Whelk two ways. The tools work today. The model waits.

### The tools, through the MCP gateway (today)

Claude Code is an MCP client. Whelk Server is an MCP server at `POST /mcp`, the
personal MCP gateway. Point Claude Code at the gateway, and Claude Code uses
Whelk's connectors, memory and tools. Each call runs with the server's egress
guard, badging and audit, so the data stays on your server. See
`docs/connectors.md` section 10 for the gateway.

Turn the gateway on first. Set `WHELK_GATEWAY_ENABLED=1` on Whelk Server, and
name the connectors with `WHELK_GATEWAY_CONNECTORS`. The gateway answers 404
while it is off.

Add the server to Claude Code with one command. The URL is the server address
and `/mcp`. The default is `http://127.0.0.1:41235/mcp`. The bearer token is
`WHELK_SERVER_TOKEN`, the operator token.

A seat holder uses a per-user token instead. The seat lease of a person is the
bearer, and the gateway scopes the org brain to that person's access labels. The
operator token reads every label. Thus each person on the server recalls only
the facts their labels allow, from the same URL.

```bash
claude mcp add --transport http whelk http://127.0.0.1:41235/mcp \
  --header "Authorization: Bearer $WHELK_SERVER_TOKEN"
```

A project file sets the same server for one repository. Write `.mcp.json` at the
repository root:

```json
{
  "mcpServers": {
    "whelk": {
      "type": "http",
      "url": "http://127.0.0.1:41235/mcp",
      "headers": { "Authorization": "Bearer <token>" }
    }
  }
}
```

Use the tailnet address of the server from another machine, not loopback. Serve
the gateway over HTTPS for a remote client, the same as every other route.

Check the connection. Run `/mcp` in Claude Code to see the server and its tools.
Each tool name carries the connector prefix, for example `local_files.read_file`.
A request with no bearer token gets 401.

Recall the org brain from the agent. When the operator configures the brain
(`docs/brain.md`), the gateway serves `brain.recall` and `brain.related`. The
agent asks a question, and the server returns the team's facts within the
caller's access labels, each with its sources. The gateway does not write to the
brain: `brain.remember` runs only in a Whelk session, where a person approves it.

Narrow the surface when you want less. `WHELK_GATEWAY_TOOLS` names the exact
tools the gateway serves, by prefixed name. `WHELK_GATEWAY_WORKSPACE` sets the
root for the filesystem connectors.

### The model

Claude Code sends the Anthropic Messages API. Whelk Server answers it at
`POST /v1/messages`. The ingress maps each Anthropic request to the
OpenAI-compatible path. It runs the request through the same model routing. It
streams the reply back as Anthropic events.

`whelk server connect-agent` writes the Claude Code model config. It sets
`ANTHROPIC_BASE_URL` to the server root. It sets `ANTHROPIC_MODEL` and
`ANTHROPIC_SMALL_FAST_MODEL` to the model id you name. It sets
`ANTHROPIC_AUTH_TOKEN` to the token you send.

Name a model id that `whelk server model` lists. The Anthropic `model` field
means a Whelk model id here, not an anthropic.com model name. Run
`whelk server revert-agent` to restore the old Claude Code config.

## Hand a task to a Whelk session

A coding agent can drive a Whelk session from the terminal. `whelk --skill`
prints a short guide. The guide teaches the agent to list sessions, start a
session, send a steer, read the status and wait for the turn to finish.

The same guide ships as an installable skill at
`whelk-cli/skills/whelk-sessions/SKILL.md`.

- Claude Code: copy the `whelk-sessions` directory into `~/.claude/skills/`.
- Codex: write the guide to a Codex prompt file.

```bash
mkdir -p ~/.codex/prompts && whelk --skill > ~/.codex/prompts/whelk-sessions.md
```

The guide and the skill carry the same text, so the one guide drives a session
on every agent.
