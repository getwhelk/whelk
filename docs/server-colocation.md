# The hub on the same box as your models

This page is for the usual Linux setup. One machine runs the serving stack, and
you want to reach it from a phone. This page tells where the hub sits on that
machine and the address it must bind to. It also tells how the hub reaches your
tailnet with nothing on the public internet.

This page is for vLLM, llama.cpp and Ollama, because people run these servers.
Only the systemd unit is specific to a distribution.

## The shape, and why it is this shape

**Two processes run on one box, and only one of them is reachable.**

```
   phone / laptop                    the box
   ─────────────                     ───────
   Whelk client  ──── tailnet ────▶  whelk-server          :41235
                                        │
                                        └── loopback ──▶ vLLM / llama.cpp / Ollama
```

The serving stack binds to loopback, and only the hub reaches it. The hub is the
only process on the tailnet. It is the only process that holds a token. It is the
only process that you must configure with care.

**Do not expose the model server itself.** An OpenAI-compatible server has no
authentication in front of it. Any device that can reach it can use your GPU and
read every prompt on the wire.

**Not all of them bind to loopback by default.** llama.cpp and Ollama bind to
loopback. **vLLM does not**: `--host` has the default `0.0.0.0`, so a plain
`vllm serve` listens on every interface. The vLLM security guide tells you to put
a firewall in front of it (docs.vllm.ai, `cli/serve` and `usage/security`).
Thus, for vLLM, the `--host` flag is the fix and not only a formality.

## Bind the serving stack to loopback

```bash
# vLLM binds every interface unless you say otherwise. Say otherwise.
vllm serve <model> --host 127.0.0.1 --port 8000

# llama.cpp defaults to loopback; explicit so a later edit is deliberate.
llama-server -m model.gguf --host 127.0.0.1 --port 8080

# Ollama binds 127.0.0.1:11434 by default. If OLLAMA_HOST was ever widened,
# put it back.
OLLAMA_HOST=127.0.0.1:11434 ollama serve
```

When a first connection from a phone fails, people often add `--host 0.0.0.0`.
Do not do this. Change the reach of the **hub** instead, as the sections below
tell.

## Point the hub at them

The hub reaches the servers over loopback, so these addresses stay on the
machine. Put them in `~/.config/whelk/server.env`:

```ini
# **This line is what loads them.** The hub reads WHELK_UPSTREAMS and then reads
# only the names in it, so a WHELK_UPSTREAM_<NAME>_URL whose name is missing here
# is never read and gets no warning. Without it the hub has no upstreams and
# `/v1` answers 404.
WHELK_UPSTREAMS=local,ollama

WHELK_UPSTREAM_LOCAL_URL=http://127.0.0.1:8000/v1
WHELK_UPSTREAM_LOCAL_EXPOSURE=local

# A second stack on the same box is a second upstream, not a second hub.
WHELK_UPSTREAM_OLLAMA_URL=http://127.0.0.1:11434/v1
WHELK_UPSTREAM_OLLAMA_EXPOSURE=local
```

`docs/server-api.md` gives all of the upstream and routing settings. It also tells
how to give a task a chain of upstreams. With a chain, a conversation continues
when you change the hardware.

## Give the hub the tailnet, and nothing else

By default, the hub binds to loopback. That is correct for a hub that no other
device reaches. It is not correct for this hub. Bind it to the **tailnet
address** of the machine, not to `0.0.0.0`:

```bash
tailscale ip -4          # e.g. 100.101.102.103
```

```ini
WHELK_SERVER_HOST=100.101.102.103
WHELK_SERVER_PORT=41235
WHELK_SERVER_TOKEN=<a long random secret>
```

**Do not use `0.0.0.0`.** Each discussion of "I could not connect from my
phone" comes to this mistake. `0.0.0.0` binds every interface, which includes the
interface to your router. Then a forwarded port or a permissive firewall makes
the hub reachable from outside. Only devices that you authorized can reach a
tailnet address.

Whelk Server does not start with a blank or default token, whatever address it
binds.

## Run it under systemd

`install-systemd.sh` comes with the server binary in the download. It writes a
**user** service and makes a token. It also writes `server.env` with mode 600, and
it does not overwrite a `server.env` that you already have.

The service is a user service and not a system service. The reason is the same
reason that the macOS service is a LaunchAgent. The hub runs an agent that edits
your files, reaches your VPN and holds your tokens. Thus the hub is you, and it
runs as you.

```bash
sh install-systemd.sh          # enables and starts the service itself
systemctl --user status whelk-server
```

**Lingering** keeps the service alive when you log out. Without it, the service
stops and an armed turn stops with it. `install-systemd.sh` turns lingering on
for you. If the account cannot turn it on, the installer prints this command for
you to run:

```bash
sudo loginctl enable-linger "$USER"
```

With lingering, the hub continues after a reboot. Without it, the hub runs only
while a person is logged in at the machine. An armed session continues while the
app is closed only while the process is alive.

## Start order, so the server does not start before the models

**A single upstream never falls back.** When a person names a model, a different
server does not answer without their knowledge. Thus a request to a stack that
still loads its weights ends with `502`, and not with a slower answer. For this
reason, this section is a necessary fix and not an optional step.

Only a **chain** falls back. `WHELK_ROUTE_*` makes a chain, and this page does
not set one up. In a chain, the hub skips a step that does not answer. But this
costs time. A stack can accept the connection and then send nothing. Then the
hub waits for the 300-second head timeout before it tries the next step.

If your serving stack is also a user service, add this file:

```ini
# ~/.config/systemd/user/whelk-server.service.d/after-models.conf
[Unit]
After=vllm.service
Wants=vllm.service
```

`After=` sets the order and not the readiness. systemd starts the services in
order. A model server can need ninety seconds to load weights, and it is not
ready when the hub starts. Thus `After=` makes the gap smaller but does not
remove it. To remove the gap, wait until the stack answers before you send it a
request. The first `curl` below does this check.

## Check it

`GET /vitals` is the request with the lowest cost. It gives the load, the core
count, the uptime and the number of live sessions. It is a readout and not
telemetry: the hub does not collect or report its data.

**The hub binds one address, not two.** When `WHELK_SERVER_HOST` is the tailnet
address, `127.0.0.1:41235` does not answer, and the hub is still healthy. Thus,
on the box, send the request to the tailnet address also:

```bash
# The token lives in server.env, which systemd reads through EnvironmentFile and
# never exports to a login shell, so read it out of the file.
TOKEN=$(sed -n 's/^WHELK_SERVER_TOKEN=//p' ~/.config/whelk/server.env)

curl -sS -H "Authorization: Bearer $TOKEN" \
  http://100.101.102.103:41235/vitals
```

Then send the same request, to the same address, from a different device on the
tailnet.

Every route that gives data needs the bearer token. Without the token, a request
gets `401`. These routes are the exceptions:

- `GET /healthz`, when `WHELK_HEALTHZ` turns it on. It gives `200` and nothing
  else.
- `GET /.well-known/whelk`, for discovery. It is on by default, and it gives only
  the name and the version.
- The `/admin` page frame, when `WHELK_ADMIN_ENABLED` is on. The page itself
  contains no settings.
- The ticketed OAuth callback routes. Each of them has its own one-time ticket.

`server-api.md` §5.11 lists these routes.

Use the two results as follows:

- **The request works from the box, but not from the phone.** The cause is the
  tailnet, not the hub. Make sure that `tailscale status` shows both devices.
- **The request also fails from the box, with no answer.** The cause is the bind
  address. Make sure that `WHELK_SERVER_HOST` is the same as `tailscale ip -4`, and
  that the service runs.
- **Either device gets `401`.** The cause is the token, and only the token. A
  wrong bind gives no answer. A wrong token gives `401`.

Before you set `WHELK_SERVER_HOST`, send the same request to
`http://127.0.0.1:41235/vitals`. This request tells you if the hub runs, because
a hub with no host setting binds to loopback.

## What the client does about the address you enter

**The client refuses a public address over plain HTTP before it opens a
socket.** This is true in every field where you type an address. The check is in
the send path and not in a screen. Thus it applies to every field. It also stops
the case that this page tells you not to make.

**Each address field shows a written notice, and the hub address field in the
first-run setup flow has one too**. Whelk shows a sentence that tells
the cost of an address. The sentence shows under Add Server, pairing, the image
server in settings, and onboarding.

The notice is most important for the case that this page recommends against. The
client shows a **badge for a tunnel service and never blocks it**. A block would
break a setup that a person chose. A tunnel removes the encryption as the data
goes through it. Thus the operator of the tunnel can read the prompts and any
key. The client tells the person this, in every field.

`site/docs.html` gives the same information about tunnels to a reader who does
not have this repository.

## What this page does not cover

- **The client on the same box.** The Linux client (`linux/`) and the terminal
  client both run next to a server. Those clients probe the Whelk Server port
  and the usual runtime ports on the same machine, and they offer what answers.
- **Exposure to the public internet.** If you want that, read
  `docs/cloud-deployment.md`. It tells the full facts, including what a cloud
  provider can see.
- **The model to run.** Whelk Server can pull a model and serve it with the
  `llama-server` that it carries, or with an engine that you install. This
  page covers only a model server that you started yourself.
