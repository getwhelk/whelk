# Drive agents from Whelk: OpenCode and pi

Whelk has two surfaces: **Chat**, where you talk to a model, and **Work**, where
you drive a coding agent. You **arm** a conversation to make it a Work session.
To arm it, you attach an agent backend. The backend can run tools, edit files
and run code on a machine that you control.

Add a Whelk Server and give it a workspace. Then each new conversation opens
armed against that server. Without such a server, a new conversation is a plain
chat. A new conversation also opens plain when the server does not answer. Whelk
shows no error for that case. The Whelk app is the client, and the agent runs on
your hardware.

Whelk supports three agent backends. Not every client has each backend:

| Backend      | Transport          | Runs on                      | Clients                                  | Best when                                                            |
| ------------ | ------------------ | ---------------------------- | ---------------------------------------- | -------------------------------------------------------------------- |
| Whelk Server | HTTP + SSE         | a machine you run            | every client                             | The first-party backend: one address for chat, agents and connectors |
| **OpenCode** | HTTP + SSE         | any host reachable over HTTP | iPhone, iPad, Mac, Android, Linux        | the agent host exposes a port on your LAN/VPN                        |
| **pi**       | SSH (exec channel) | any host you can `ssh` into  | iPhone, iPad and Mac only                | you do not want to expose an HTTP port. SSH is the perimeter         |

Android, Linux and the terminal client have no pi backend. The Linux client
refuses a pairing code that carries a pi host. The Linux client adds an OpenCode
backend only through a pairing code. The terminal client reaches Work only
through Whelk Server.

All backends map onto the same event log. Thus the transcript, the tool cards,
the approvals, abort and reconnect work the same for each backend. Each backend
also takes a message sent during a turn. pi and OpenCode read it in the running
turn. Whelk Server queues it and runs it as the next turn.

> **The honest limit of client-side approval.** Whelk's permission cards are an
> interface over the _agent's own_ permission gate. They are not a sandbox. A
> "Don't allow" answer blocks that one call. It does not limit what the agent
> host can do. That machine runs commands and edits files with the privileges
> that you gave the agent when you started it. The real security boundary is a
> connection to the correct host over a safe transport. Use loopback, your
> LAN/VPN, HTTPS or SSH. Do not use plain HTTP to a routable public host. Whelk
> shows a warning when it finds that.

---

## OpenCode (HTTP/SSE)

[OpenCode](https://opencode.ai) is a coding agent that exposes an HTTP server.

### 1. Run the server on your agent host

```bash
# on the machine that will do the work (your Mac Studio, a dev box, …)
opencode serve --port 4096
# it prints the address it's listening on
```

Run the server in the working directory where you want the agent to work.
OpenCode's session takes that cwd. Whelk shows the cwd, but Whelk cannot point
the session at a different path.

### 2. Point Whelk at it

- Go to **Settings → Other agent backends → Add Agent Server**, and enter the URL:
  `http://mac-studio.local:4096`. Use the host's LAN name or IP, not
  `localhost`, because the phone is not the host. An agent server is a roster
  entry, the same as a chat server. Thus a second OpenCode host is a second row.
  It does not overwrite a setting. The arm sheet lets you select between the
  rows.
- Whelk probes the address. If the URL is plain HTTP to a routable public host,
  Whelk shows an **exposure notice**, because the link sends code-execution
  traffic without encryption. Loopback, `.local`/LAN and HTTPS show no notice.
- If your server uses a token, Whelk sends `Authorization: Bearer <token>`.
  Whelk keeps the token in the Keychain, never in the database.

You can also pair with a **QR / setup blob** and not type the URL. See the
in-app "Add agent server" flow. It scans a QR and probes each candidate route.

### 3. Arm a conversation

- In a new conversation, select **Arm with agent…**. You can also arm an
  existing chat in the middle of the thread. This moves its context into a new
  agent session ("take this discussion and go do it"). Three marks make the
  armed state clear: a tinted header, a badge in the session list and a divider
  in the transcript.
- Drive the session. Prompts stream tool calls live. Approve or deny permission
  requests. Send a message in the middle of a turn, or abort. Open the diff viewer to see
  the changes in the workspace.

---

## pi (over SSH)

[pi](https://github.com/earendil-works/pi) (`@earendil-works/pi-coding-agent`)
is a coding-agent CLI. Whelk drives it over **SSH**, and exposes no HTTP port.
The SSH connection that you already trust _is_ the transport perimeter (tenets
1–3).

### 1. Install pi on the agent host

```bash
# on the host that will do the work
npm install -g @earendil-works/pi-coding-agent    # or: mise use -g npm:@earendil-works/pi-coding-agent
pi --version                                       # confirm it's on PATH

# configure a provider/model for pi (its own config, not Whelk's).
# a local one keeps everything on your silicon, e.g. LM Studio:
#   ~/.pi/agent/settings.json → { "defaultProvider": "lmstudio", "defaultModel": "…" }
pi "say hello"                                      # sanity-check it runs
```

Whelk starts pi in **RPC mode** (`pi --mode rpc`). RPC mode is a headless JSONL
protocol over the stdin and stdout of the SSH channel. You do not run this
command. Whelk runs it.

### 2. Make sure you can SSH in with a key

pi over SSH accepts **key-only** authentication. You can set the host, the port
and the user. From a different machine, make sure that key authentication works
and that no password prompt appears:

```bash
ssh -i ~/.ssh/id_ed25519 you@gpu-box.local     # should log in without a password
```

If a password prompt appears, add your key to the host first
(`ssh-copy-id you@gpu-box.local`).

### 3. Add the pi host in Whelk

Go to **Settings → Other agent backends → Add pi Host (SSH)**. The host goes into the
same roster as your other backends. The SSH form keeps its own editor, because
the configuration is the private key and the pinned fingerprint. A URL field has
no place for them.

Give the SSH coordinates and the remote workspace:

- **Host / port / user**: Whelk stores these as `ssh://you@gpu-box.local:22`.
- **Workspace**: the remote directory where pi works (for example,
  `~/code/whelk`).
- **Private key**: Whelk keeps it in the **Keychain**, never in the database or
  a backup.
- **Host-key trust (TOFU):** on the first connection, Whelk **pins** the SSH key
  fingerprint of the host. If the fingerprint changes, Whelk stops and shows a
  warning. A changed fingerprint can show a machine-in-the-middle attack.
  Continue only if you changed the host yourself.

### 4. Arm with pi

- Arm a conversation, select the **pi over SSH** row, and select the host that
  you added. The armed header shows `host · pi · workspace`.
- All other behavior is the same as OpenCode: live tool cards, approvals, steer
  and abort. pi's approval prompts show as Whelk permission cards.

### Reconnect after a disconnect

Mobile SSH connections disconnect frequently, for example when the app goes to
the background or the network changes. pi keeps each session on the host
(`~/.pi/agent/sessions/`, a JSONL tree with stable entry ids). Thus Whelk
**attaches again to the same session** on the next turn, and your context stays
complete. When a turn stops, the log keeps the partial reply and says what
occurred. This is the same behavior as a Chat VPN disconnect.

### Troubleshooting

| Symptom                                   | Likely cause / fix                                                                                                      |
| ----------------------------------------- | ----------------------------------------------------------------------------------------------------------------------- |
| "Can't reach this host over SSH"          | The host is offline, the port is wrong, or you are off the LAN/VPN. Test `ssh you@host` first.                          |
| "SSH rejected your key"                   | The host does not authorize the key, or the username is wrong. Run `ssh-copy-id` for the key.                           |
| "This host's SSH key changed…"            | The host was installed again or changed, or an attacker is in the path. Do not continue unless you expected the change. |
| "Couldn't start pi on the host"           | `pi` is not installed, or it is not on the PATH of the SSH login on that host.                                          |
| pi runs but every turn errors immediately | pi has no provider/model configured on the host. Set one in `~/.pi/agent`.                                              |

---

## Select a backend

- Use **OpenCode** if you already expose an HTTP agent port on your LAN/VPN and
  you want the simplest setup.
- Use **pi** if you do not want to expose a port. You already have SSH to the
  machine, and SSH is the stronger transport that is already in place.

No backend sends data off your network by itself. Whelk has two cloud paths. The
first is the Anthropic option in the app, which has an explicit badge. The
second is a cloud upstream that the operator names on a Whelk Server
(`WHELK_UPSTREAM_<NAME>_EXPOSURE=cloud`). A Work session reaches that upstream
when its model resolves there. No client draws the badge for that second path
yet.
