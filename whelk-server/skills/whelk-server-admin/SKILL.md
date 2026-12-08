---
name: Whelk Server admin
version: 1.0.0
description: Run and check a Whelk Server install on the operator's own hardware.
---

# Whelk Server admin

This skill helps an agent run and check a Whelk Server install. The server is
AI infrastructure that the operator runs. It serves models, connectors and this
skill library over MCP on the operator's own hardware. It egresses nowhere by
default.

## Check that the server answers

1. Read the base URL from the operator. The server has no hardcoded host.
2. Send a `GET` request to the health route.
3. Report the status code and the body to the operator.

## Serve a skill to a client

1. Call `skills/list` to see the skills that the server serves.
2. Call `skills/get` with the skill id to read its metadata and instructions.
3. Call `resources/read` with a `skill://` uri to read a skill file.

See `references/mcp-methods.md` for the MCP methods and their shapes.
