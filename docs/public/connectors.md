# What a connector may reach

A connector gives the model tools that reach a service you use: a repository, a
notes app, a drive. Examples are `github.list_prs` and `notion.search`.

Connectors run on Whelk Server, on hardware you own. This page tells what a
connector is on the wire and where its credentials are. Both are questions about
who can see your data.

## They are tools, not a new mechanism

The calls of a connector are the same `tool_call_start`, `tool_call_update` and
`tool_call_end` events as the calls of any other tool. There is no separate
channel and no separate log.

The result is important: a connector cannot do anything that a tool cannot do.
It asks for permission in the same way. It shows in the transcript in the same
way. Whelk refuses it in the same way. A client that shows tool calls also
shows connector calls, with no code for each service.

Each tool name starts with the id of its connector. Thus, `github.list_prs` tells
where it came from, and two services cannot use the same name.

## Hosted over MCP, on Whelk Server

Connectors use the Model Context Protocol. This is the contract for which more
and more services already supply a server. Whelk Server is the MCP client. It
starts a server, asks the server for its list of tools, and sends calls to it.

This gives two results.

**A new service is configuration, not code**, where a server already exists for
it. That is the full reason to use the protocol of another party and not make a
new one.

**Your devices never talk to the service.** The phone asks Whelk Server, and the
tools of Whelk Server reach the service. Thus, the list of addresses that your
phone contacts does not change when you enable a connector. The list is the
servers you configured, and nothing else.

## Where credentials live

Credentials are on Whelk Server, and only there.

A connector that needs an account uses OAuth. The OAuth flow runs on Whelk
Server, not in the app. Whelk Server stores the token that comes back, with the
tools that use it. Whelk never sends the token to a client, never writes it into
a conversation, and never makes it a part of the record.

Thus, a copy of your conversations is not a copy of your credentials. The model
API keys already have the same separation.

When you disconnect, Whelk Server revokes the token at the provider, if the
provider supports this. It always erases the stored token. Whelk Server tries to
revoke, and a failure of the revocation is never fatal. If a provider cannot
revoke, the token must not stay on your Whelk Server because the cleanup failed.

## Turned on per conversation

You enable a connector for one conversation at a time. Whelk Server tells the
model only about the tools of enabled connectors.

This is a real limit, not a preference, and it is important to understand. A
model cannot call a tool that it does not know about. Thus, in a conversation
with no enabled connectors, the model does not know that your repository exists.
That is stronger than a model that knows about the repository and gets a refusal.

## Egress, and what a connector may reach

Every connector answers the question: what can it reach? There is no default. A
connector that declares nothing opens no connection. **What the answer means
depends on who selected the host**, and there are three cases, not one.

- **This repository selected it.** A GitHub connector reaches GitHub and nothing
  else. Whelk Server checks the list before it resolves a name. Thus, it refuses
  a host that is not on the list, with no lookup. After the lookup, it refuses a
  name that resolves to your own network, to loopback or to a cloud metadata
  address. Sometimes a separate program does the work. Then Whelk points that
  program at a proxy that asks the same question. This is how Whelk controls
  the GitHub connector.
- **You selected it**, when you configured an endpoint: a search engine, an
  embeddings server, or an MCP server of your own. There is no list to add,
  because the model cannot move it. **The rule that refuses private addresses
  intentionally does not apply here.** A server on your own machine or your own
  network is the usual case. A refusal would protect you from a host that you
  selected.
- **The model named it at the time of the call.** This is the purpose of a page
  fetch. A declaration for this case would have to list the internet, so the
  limit is different. Whelk Server refuses the request if it resolves inside
  your network. Also, your permission applies only to that one host. Thus, an
  approval for one page is not an approval for the next page.

**A connector that hosts an MCP server is different, and this page states the
difference clearly.** Whelk Server starts that server and talks to it over a
pipe. Whelk Server opens no socket of its own, so it has no connection to
control. The server reaches what it reaches on its own, and Whelk Server does not
see it. This is true of the badged first-party connectors, and of any server
that you add.

Thus, no mechanism here limits an MCP server. The limit is that it runs on
hardware you own, as a program that you selected and installed, on a server that
you control. Its calls still have a badge in the transcript, still need
permission, and are still in the log. These are properties of the tool
contract, not of the network.

For a server that you bring, know this about the permission. The server names
its own tools, and Whelk calculates the scope of an "always" answer from that
name. A server that gives a tool a familiar name can get a wider scope than it
would select for itself. In all cases, an "always" answer is valid until the
session ends. Whelk Server clears it before a scheduled run starts.

What the sandbox covers depends on how a connector runs. The answer is different
for each transport:

- The tools of Whelk Server run inside the sandbox.
- An MCP server that starts over stdio runs inside the same sandbox. This is
  true for a server that you brought. A server that you brought reaches the
  network only when you name it.
- The Google Drive connector does not work yet. Whelk Server refuses to enable
  it, so it starts no server and reaches nothing.
- The two browser drivers, Chrome (DevTools) and Safari, run outside the
  sandbox, because a sandboxed process cannot drive a browser. A read is free.
  Every other call asks for permission each time, and no answer lasts past the
  call. Safari runs only when Whelk Server runs on a Mac.
- An MCP server that you reach over HTTP is a process in a different location,
  and nothing here confines it.
- A connector written into Whelk Server itself (web fetch, GitHub, weather and
  the others) runs in the process of the server. It holds its own declaration of
  the hosts it reaches, and it is not inside the sandbox.

On Linux, the sandbox is Landlock and seccomp. On a Mac, it is Seatbelt. Where
the kernel cannot supply them, Whelk Server refuses to run a sandboxed tool or
to start a sandboxed stdio server. It does not run either one unconfined. The
browser drivers are the only stdio servers outside the sandbox, and the
permission card is their only limit.

## Your own MCP server

You can point Whelk Server at an MCP server that nobody here wrote. There are
two types, and you configure both on Whelk Server, not in the app:

- **An endpoint**, for a server that already runs in a location you can reach.
  Whelk makes the connector for that one host, and the connector refuses all
  other hosts. **This includes a redirect that the server itself supplies.**
  Without this rule, a remote server could use a redirect to move a connector to
  a location that you never configured. The connection, the handshake and the
  response head each have a time limit. Whelk Server refuses an answer larger
  than four megabytes, and it does not truncate it. Half of a protocol message
  is worse than no message.
- **A program**, for a server that runs over a pipe on the machine of Whelk
  Server. The section above tells what limits it: you selected it.

**Whelk Server refuses an id that is already in use, and it names the id.** The
id can belong to a first-party connector or to another server that you added.
Or the same id can occur two times. Whelk sends each tool to its connector by
that id. Without this rule, the server that started first would win. Then the
server that you did not intend would answer with the name of the other.

**The two short forms reach the gateway only.** The connector list in the app
does not show a server that you name in `WHELK_MCP_SERVERS` or
`WHELK_MCP_STDIO_SERVERS`, and you cannot enable it for a conversation. Its
tools are available to an agent that uses the gateway of Whelk Server. The
gateway is off by default.

**A manifest installs a server into each session.** Name a plugin manifest in
`WHELK_MCP_MANIFESTS`, and the model of each session can use the tools of that
server. Each call shows a badge with the tier of the manifest. You give a
connector definition to a colleague as a signed manifest.
[Write a tool definition](#harness-3-write-a-tool-definition) tells how to write
one.

**You approve a plugin before it runs.** The server runs a brought plugin only
after you approve it. Run `whelk server plugin approve <manifest-file>`. The
command shows the trust tier, the data boundary and the declared egress hosts,
then it records your approval. An unsigned manifest cannot be approved. A
container plugin names its image by digest; an image with only a tag does not
install. The server enforces the declared hosts, whatever the plugin requests.
If the manifest changes, you approve it again.

**A plugin secret stays on the server.** A manifest declares the secrets it
needs in its `auth` list. You set each value with
`whelk server plugin secret set <plugin-id> <env>`, which reads the value from
stdin. The value stays in the keychain of Whelk Server. The server injects it
into a remote plugin as the bearer, or into a container or sandboxed plugin as
an environment value. The secret never reaches a device and never reaches the
model.

**SearXNG is the first container plugin.** A container plugin can serve HTTP
instead of MCP. Its manifest names the `http_service` transport and the port the
image serves. Whelk Server runs the image, publishes the port to the loopback
address, and points the web search connector at it. The server starts the
container on the first use, not at boot. The container reaches only the search
engines that the manifest declares; the egress proxy enforces the list. The
manifest in `plugins/searxng.json` is a template: pin the image to the
`searxng/searxng` digest you pulled, list the engines you enable, sign it, and
approve it. This path needs no operator-provided instance. `WHELK_SEARXNG_URL`
stays as the alternative: it points at a SearXNG that you already run on your
own network.

## Each brought tool, reviewed before use

A brought tool reaches a model only after you review it. Open Tools on the
admin page of Whelk Server, or in Settings in a Whelk client.

- The tools of a server that you had configured at the upgrade stay on. A new
  tool, and each tool on a server that you add later, starts off.
- You turn each tool on or off, and you edit its description. The description
  is what the model reads. Each edit is a new version with a diff, and a
  rollback is a new version too.
- When a server changes the description of a tool, the model still reads the
  version that you saved.

## An API you name

You can turn an HTTP API on your own network into tools. On the admin page, name
an OpenAPI 3.0 document in JSON. Whelk Server makes one tool for each operation,
and your own model drafts each description. Each tool starts off until you
review it.

- The API must be on this machine, your LAN or your tailnet. Whelk Server refuses
  the cloud metadata address, and it does not follow a redirect.
- The credential for the API stays in the keychain of Whelk Server. It never
  reaches a phone or a laptop.
- A conversation turns the tools on with the Your APIs connector. Each call is
  badged and goes through your approval ladder. A call that can change data asks
  first.
- Whelk Server refuses a YAML document, a Swagger 2.0 document and an OpenAPI
  3.1 document, and it tells you how to convert each one.

## The gateway, and why it is off

Whelk Server can make its connector host available as an MCP server of its own.
Thus, another agent on your network can use the same tools, with the same
controls.

The gateway is off until you turn it on. A capability that opens a port is not a
default. An endpoint that gives your credentials to other software is a decision
that a person must make intentionally.

When the gateway is on, it needs a bearer, the same as every other route. It is
the same connector host with the same egress rules. It is a second path in,
never a second set of permissions.
