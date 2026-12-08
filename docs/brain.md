# The org brain

The org brain is a shared store of facts on Whelk Server. Every session on the
server can read it and write to it. It is free on the open server (ADR-0140).
The store is the Graphiti MCP server over FalkorDB.

The brain is off until the operator configures it. With no brain, a session has
no brain tools and no recall.

## How the brain runs

Whelk Server finds the brain in one of two ways:

1. `WHELK_SERVER_BRAIN_URL` and `WHELK_SERVER_BRAIN_TOKEN` name a brain that the
   operator runs. Use this on a host that cannot host products: an Intel Mac,
   macOS before 26, or the container install of Whelk Server.
2. When the URL is unset, the server uses the product named `brain`
   (`docs/products.md`). The product port named `mcp` is the address.

The brain product is one container. It holds the Graphiti MCP server and
FalkorDB, and Grazier Ventures LLC builds its image in a separate repository. A
`brain-vX.Y.Z` tag in that repository publishes it to `ghcr.io/getwhelk/brain`, and
nothing else does. The brain image belongs to that repository, and that
repository tracks it. The move of the `whelk-server` image and the npm
packages to `downloads.getwhelk.com` does not change the brain path.
The manifest pins the image by digest. This digest is the
image that the `brain-v1.0.0` tag published. The GHCR tag `1.0.0` resolved to
this digest on 2026-10-04:

```json
{
  "name": "brain",
  "service": {
    "image": "ghcr.io/getwhelk/brain@sha256:b6981d184d2ab40f774e33eb1218d9b3a4846813069f85c450f946611e6645c3",
    "env": {
      "WHELK_BRAIN_MODEL": "lmstudio/qwen3.8-27b-mlx",
      "WHELK_BRAIN_EMBED_MODEL": "lmstudio/text-embedding-nomic-embed-text-v1.5"
    },
    "volumes": [{ "name": "graph", "path": "/var/lib/falkordb/data" }],
    "ports": [{ "name": "mcp", "container": 8000, "host": 41250 }],
    "reach_server": true
  }
}
```

`reach_server` gives the container a path to the Whelk Server port and a token
of its own. The brain sends its extraction and embedding calls to
`/v1/chat/completions` and `/v1/embeddings` on Whelk Server, so the models are
the operator's own. No call goes to a hosted model API. The same token is the
bearer that Whelk Server sends to the brain.

## Labels

The brain keeps each access label (`WHELK_SERVER_ACCESS_LABELS`) in its own
Graphiti group. The group of the label `team` is `whelk-team`. A label that is
not lowercase letters, digits, `-` and `_` gets `whelkx-` and its bytes in hex.
Graphiti merges facts only inside one group, so a summary never mixes content
from two labels.

- **A write** goes to the group of the session's mark: the highest label of
  each source that the session read before the write. A write reveals nothing
  to the session, so it does not raise the mark.
- **A read** asks only for the groups of the labels that the seat holds. Then
  each fact goes through `access_view` for that seat. A fact from a group that
  the seat does not hold, or from a group with no declared label, is dropped.
  It never reaches the model, the event log or a client.
- A brain read raises the session mark to the clearance of the seat, because
  the server does not know the results before the call starts.

## Session tools

| Tool             | What                                                                 | Asks          |
| ---------------- | -------------------------------------------------------------------- | ------------- |
| `brain.recall`   | The facts for a query, each with its sources and a citation marker.  | no            |
| `brain.related`  | An entity, and the facts that join it to other entities.             | no            |
| `brain.remember` | Writes one fact. The server sets the group, the seat and the source. | on the ladder |

Before each turn, the server also recalls facts for the prompt. When facts
pass the check, the server records a `brain.recall` call in its own assistant
message, and the model reads the result as a tool result. An answer cites a
fact with its marker, as `[b:3f2a9c1d]`.

## The MCP gateway

The personal MCP gateway (`docs/connectors.md` section 10) serves `brain.recall`
and `brain.related` to an outside agent when the operator turns the gateway on.
An agent in any MCP client reads the brain through one URL and one token. The
gateway scopes each read to the caller's access labels: a seat token reads the
labels of its seat, and the operator token reads every label. The gateway does
not serve `brain.remember` or `brain.forget`, because a write needs a person on
the arming ladder.

## Session takeaways

When a Work session wraps, the server captures what the session learned, so a
teammate does not stop to write it down. On the first turn that ends with a
final answer after the session did real work, the server runs one model pass
over the session record. The pass drafts the durable takeaways: what changed,
why, the decisions made, and the gotchas hit. The server writes them to the
brain through the same path as `brain.remember`, so the write carries the
session's access label and its provenance. The server records a
`brain.remember` call in the session, so the record shows the write. A later
session that touches the same topic recalls these takeaways and cites them.

The capture runs once per session, and only when the brain is configured. A
session that did no tool work, or a server with no brain, captures nothing.
Human curation of the takeaways belongs to the Enterprise module.

## Provenance

Each episode carries a JSON record in its `source_description`:
`source`, `at` (RFC 3339, UTC), `seat` or `agent`, and `url`. A session write
names `session`, the seat and the model. An ingested item names its source
and the agent `whelk-server ingest`.

## Ingestion

`WHELK_SERVER_BRAIN_SOURCES` lists what the brain reads:

- `github:owner/name` reads the issues and the pull requests through the
  GitHub connector. The label is the label of `github` in
  `WHELK_SERVER_ACCESS_SOURCES`.
- `files:/absolute/path` reads the text files (`md`, `markdown`, `txt`, `rst`,
  `adoc`, `org`) under the directory. The label is the label of `workspace`.
- `google:gmail` and `google:calendar` read the Google Workspace connector. The
  server summarizes the new items into a changes-and-decisions digest with the
  operator's own model and writes the digest, not the raw items. The label is
  the label of `google_workspace`. A read needs a connected Google Workspace.

A github or files source ingests raw; a connector source is summarized. A
source with no label takes the highest label. Each source takes an optional
`@<seconds>` interval, for example `google:gmail@900`; without one it uses
`WHELK_SERVER_BRAIN_INGEST_SECS` (3600 by default). A cursor for each source, in
`~/.whelk/brain/cursors.json`, keeps a pass from reading an item two times, and
records when each connector source last ran.

To delete one source's data, call `brain.forget` with `source` set to the source
name, for example `github` or `google_workspace`. It removes every memory from
that source that the seat can see.

## Writing-style profile

`WHELK_SERVER_STYLE_PROFILE` turns on a writing-style profile. The server reads a
sample of your sent mail through the Google Workspace connector, builds a style
profile with the operator's own model, and stores it. An agent reads the profile
when it drafts a message, so a draft matches your voice. No data leaves the
network, and a draft still needs your approval before it sends, because the send
tool asks.

- The server reads your sent mail with the connector's `gmail_read` tool and the
  query `in:sent`. `WHELK_SERVER_STYLE_PROFILE_SAMPLE` sets how many recent
  messages it reads, 1 to 50, and 40 by default.
- The profile is one local JSON file, `~/.whelk/brain/style-profile.json`, the
  same shape as the ingest cursors. It is not a brain fact.
- You build the profile from the connector page, or with `whelk style rebuild`.
  Building needs a connected Google Workspace.
- You view, edit and delete the profile from the connector page on each client,
  or with `whelk style show`, `whelk style set` and `whelk style forget`. An edit
  marks the profile as edited, so a later rebuild is a clear choice, not a
  surprise.

## Clients

`whelk_core::brain` reads a brain result once for every client. Apple, Android,
Linux and the terminal client show a brain result as "Org brain, on your
server" with each fact and its sources. Under an answer, each client shows the
facts that the answer cites.

Apple, Android and Linux show the writing-style profile on the connector page,
where you view, rebuild, edit and delete it. The terminal client manages the
same profile with `whelk style`.
