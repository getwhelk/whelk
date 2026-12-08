---
name: Whelk sessions
version: 1.0.0
description: Hand a task to a Whelk session and follow it to the end from the terminal.
---

# Drive Whelk sessions

Whelk runs a session on the operator's own server. Use the `whelk` command to
hand a task to a session and follow it to the end. Set the server address and
the token first, or run `whelk pair`. The client has no hardcoded host.

## List the sessions

Run this to see the sessions on the server:

    whelk sessions ls

## Start a session

Name the model and a workspace directory on the server:

    whelk sessions new --model <id> --workspace <dir>

Clone a repository instead of a local directory:

    whelk sessions new --model <id> --git <remote> --base <branch> --branch <name>

The command prints the session id. Keep the id for the next steps.

## Send a steer

Send the task, or the next instruction, to the session:

    whelk sessions steer <id> <message>

## Read the status

Read the state of a session at any time:

    whelk sessions show <id>

## Wait for the turn to finish

Block until the session stops working, then read the result:

    whelk sessions wait <id>

The session reads one of these states when it stops:

- `idle`: the turn finished. Send the next steer.
- `waiting_for_you`: the session needs an answer or an approval. Read the
  transcript, then steer it.
- `done`: the work is complete.

Read the full transcript with:

    whelk sessions trace <id>
