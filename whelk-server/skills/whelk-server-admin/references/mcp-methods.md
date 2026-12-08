# MCP methods for the skill library

Whelk Server serves the skill library over MCP on the operator's hardware. The
store reads the files from disk. It opens no socket and sends no request.

## skills/list

Returns the skills that the server serves. Each entry holds the id, the name,
the version, the description, the SKILL.md uri and the file resources.

## skills/get

Takes a skill `id`. Returns the same metadata, the file resources and the
SKILL.md text in `instructions`.

## resources/list

Returns one resource for each skill file. Each resource holds the uri, the
name, the description and the mime type.

## resources/read

Takes a `skill://<id>/<file>` uri. Returns the file text. A uri that leaves the
skills directory is refused.
