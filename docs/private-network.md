# The private network

Whelk Server can give addresses on a WireGuard network that contains only your
own devices. The topology is hub-spoke. Each client holds exactly one peer,
which is the server. The server holds all other peers.

This is the private network that Whelk builds. Whelk never builds a mesh: no
peer-to-peer traversal, no hole punching, no DERP, no rendezvous and no
coordination server. Tailscale answers the cases that hub-spoke cannot answer.
Tailscale is a permanent partner, not a product to replace. Tenet 3 in
`CLAUDE.md` states the two halves together.

The private network is in beta.

## What runs where

By default, the operator starts a WireGuard interface on the machine that runs
Whelk Server. The server manages the peers on that interface through one grant:
`sudo -n wg set` on that interface. `whelk server net enable` (below) writes the
grant to `/etc/sudoers.d/whelk-server-net`. In managed mode
(`WHELK_OVERLAY_MANAGE_INTERFACE=1`, Linux only), the server also mints its own
key. In that mode, it starts the interface with `wg-quick` at each start. In
the two modes, `wg` must be installed next to the server. Under launchd, the
PATH does not include Homebrew, so `WHELK_WG_PATH` must name `wg`. `net enable`
also writes that setting.

A client mints its own private key in the keystore that its platform already
trusts with secrets. The private half never leaves the device. The client
publishes only the public half.

Every client can join. Each client starts the tunnel with the method of its
platform:

| Client                     | Key store                                    | Tunnel                           |
| -------------------------- | -------------------------------------------- | -------------------------------- |
| Apple (iOS, iPadOS, macOS) | Keychain                                     | a NetworkExtension packet tunnel |
| Android                    | the hardware keystore                        | `VpnService`                     |
| Linux                      | the Secret Service                           | `wg-quick`, through `pkexec`     |
| Terminal                   | the Secret Service, or the Keychain on a Mac | `wg-quick`, through `pkexec`     |

A tunnel changes the routing of the machine, and that needs administrator
rights. Apple asks through the VPN permission of the system. Android asks
through `VpnService`. The two Rust clients run as the user, so they ask the
desktop. They use `pkexec` where polkit is available. Where polkit is not
available, they use the macOS authorization prompt through `osascript`. A
machine with neither is usually a Linux machine with no display. On that
machine, the client shows the `wg-quick` command for the user to run. No client
needs rights to read whether the tunnel is up. On macOS, the client reads the
interface that `wg-quick` recorded, not the name of the file, because Darwin
names the interface `utunN`.

Settings has a Private network section on Apple, Android and Linux. In a
conversation, `/net status`, `/net join`, `/net leave` and `/net open` do the
same work on all four clients.

## Turn it on

Run one command on the machine that runs the server:

    sudo whelk server net enable --endpoint mac-studio.local:51820

The command does these steps:

- It mints the private key of the interface.
- It writes `~/.config/whelk/whelk-server-net.conf` at mode 600.
- It starts the interface with `wg-quick`.
- It writes the settings that the server reads: the endpoint, the public key,
  the interface and the path of `wg`.
- It prints the public key that clients get.

Then restart the server. The server reads each setting one time, at startup.

**The command also gives the server the one right that it needs.** The server
adds and removes peers with `wg set`, and that needs administrator rights. The
server runs as you, not as root. On macOS it is a LaunchAgent, and on Linux it
is a `systemd --user` service. Thus `net enable` writes
`/etc/sudoers.d/whelk-server-net`. That file lets your account run `wg set`
**on this one interface** with no further prompt. The server calls
`sudo -n wg set`. `net disable` removes the file, and `net status` tells
whether the file exists.

The server does not run as root, by design. The server holds the record. The
key of the record comes from your login Keychain on macOS and from the Secret
Service on Linux, and root has access to neither. The server also runs the
tools that a Work session calls, and these tools stay yours, not root's. Thus
the grant is one command on one interface, in a file that you can read.
`visudo` checks the file before it is installed.

The endpoint is the address and port where your devices reach this machine.
Nothing guesses the endpoint, because only the operator knows the address that
a phone can reach. Root must start an interface, so this command uses `sudo`.
The one privilege of the server is `wg set` on that interface, through the
grant above. In managed mode, the server also has `wg-quick` on that interface.

### Every setting

An operator sets two settings by hand:

- `WHELK_OVERLAY_ENDPOINT`: the address and port where devices reach this
  machine.
- `WHELK_OVERLAY_PUBLIC_KEY`: the public key of the interface.

The other settings are these:

- `WHELK_OVERLAY_INTERFACE` (`wg0`).
- `WHELK_OVERLAY_LISTEN_PORT` (`51820`).
- `WHELK_OVERLAY_REACH` (`solo`).
- `WHELK_OVERLAY_GATEWAY`: the router that the reachability check asks.
- `WHELK_OVERLAY_PEERS_PATH`: the roster, `~/.whelk/overlay-peers.json`.
- `WHELK_OVERLAY_MANAGE_INTERFACE`.
- `WHELK_OVERLAY_KEY_PATH` (`~/.config/whelk/overlay-server.key`). The server
  mints this key one time and never mints it again, because a new key
  disconnects every enrolled peer.
- `WHELK_WG_PATH` and `WHELK_WG_QUICK_PATH`.

The router port mapping lasts 7200 s, and the server renews it every 3600 s.

`whelk server net status` tells whether the interface is up and which public key
clients get. `whelk server net disable` stops the interface and keeps the key.
Thus, when you turn it on again, this server keeps its identity, and every
enrolled device can still reach it. To start again from the beginning, delete
the file. Then every device must join again.

`wg` and `wg-quick` must be installed next to the server. On macOS, use
`brew install wireguard-tools`. On Linux, use the package of the distribution.
If they are not installed, the command names them and stops. It does not fail
partially.

### By hand

You can set the three settings yourself, with the same result. The network
stays off if the first two settings are not set:

    WHELK_OVERLAY_ENDPOINT=server.example.com:51820
    WHELK_OVERLAY_PUBLIC_KEY=<the interface's public key>
    WHELK_OVERLAY_INTERFACE=wg0

If the public key is not a WireGuard public key, the network stays off and the
log says so. The network does not start partially.

## Test it end to end

1. On the server, run this command, then restart the server:
   `sudo whelk server net enable --endpoint <this machine>:51820`.
2. Run `whelk server net status`. It shows the interface as up, names a public
   key, and tells that the peer rights are granted.
3. On a client, open Settings, find Private network, and push Join. The first
   time, Android asks for the system permission to make a tunnel, because only
   a screen can ask. If the user closes the dialog, push Join again. The
   sentence names the address that this device got and the endpoint that it
   reaches.
4. On the server, run `whelk server net status` and `GET /net/peers`. Both name
   the device.
5. If the server is not already reachable from outside, push Open the port. The
   sentence names NAT-PMP or UPnP and the port.
6. Share a pairing code from the joined client. The code carries the network.
   Thus the next device that scans it joins when it pairs.
7. Push Leave. The roster removes the device. If the device joins again, it
   mints a new key and gets a new address.

## The addresses

The overlay is `100.64.0.0/10`. That is the carrier-grade NAT range, and it
does not conflict with a home LAN. The server is `100.64.0.1`. A device gets
the lowest free address. When you remove a device, its address becomes free for
the next device.

**Do not run this network and Tailscale on the same device.** Tailscale and
Headscale also give addresses from `100.64.0.0/10`, and they route the full
range. Assume a client joins this network while Tailscale is up. Then two
interfaces claim one prefix. The interface that controls the route table also
takes the tailnet. The failure looks like a Tailscale fault, not a Whelk fault.
Select one: this network, or Tailscale as the section below describes. Both
together give no advantage, because each one already reaches the server alone.

## What a client is told

The client sends `POST /net/peers` with a device id and a public key. The
answer contains the address, the prefix, the public key and endpoint of the
server, and a configuration that the client can start.
`DELETE /net/peers/<device id>` removes the device. Only the token that
enrolled a device may remove it. Thus a member token cannot revoke a device
that the operator enrolled. `GET /net/peers` lists what the server holds. All
three routes need a bearer token. The remove route is the only route that
examines which token it got.

The configuration names exactly one peer. That is the meaning of hub-spoke: a
client knows the server and never knows another client.

## Who reaches what

`WHELK_OVERLAY_REACH` selects a template. The template sets the `AllowedIPs`
that a client gets. The template never increases what a peer may _claim_ to
be: the server binds every peer to its own address, whatever the template
says.

- `solo` is the default. Every device that you enroll reaches every other
  device through the server.
- `family` gives each device the server and nothing else on the network.
- `team` is `solo` with named shared endpoints. Today it gives the same result
  as `solo`.

An unset or unrecognized value is `solo`. Thus a template that nobody selected
does not unexpectedly decrease access.

## Open the port

`POST /net/peers/reachability` asks the router to open the UDP port of the
endpoint. It then reports the result. Every client has this function: a button
in Settings on Apple, Android and Linux, and `/net open` in a conversation.

The server tries NAT-PMP first, then UPnP, because a router usually supports
one protocol and not the other. If the server tries both and neither opens the
port, the answer gives the more specific reason. For example, a router that
answered NAT-PMP and refused gives more useful data than a router that ignored
UPnP.

If no router answers, the route gives an answer and does not wait without end.
The answer names the alternatives: forward the port by hand, or use Tailscale
if this network cannot forward at all.

If a router opens a port that is _different_ from the requested port, the
server reports a refusal, not a success. Clients get one endpoint. A map to a
different port would connect them to nothing.

The server reads the router from the routing table. On macOS it uses
`route -n get default`, and on other systems it uses `ip route show default`.
`WHELK_OVERLAY_GATEWAY` names the router when the server cannot read that
table. It also names the router when the default route is not the correct
router to ask.

The interface forwards packets between peers. That makes the `solo` and `team`
templates true. The two templates say that a device reaches the other devices
through the server. If the kernel does not forward, the two statements are
false. `whelk server net enable` writes the `PostUp` that turns forwarding on. An
interface that you make by hand needs `net.ipv4.ip_forward=1` on Linux or
`net.inet.ip.forwarding=1` on macOS.

The map names this machine as the internal client. The server reads that
address from the local end of the socket that reached the gateway. If the
request asks a router to map to no address, the router answers 402. That answer
looks like a router that cannot forward, but the request caused the fault.

## Join in one scan

A pairing code can carry the network: the endpoint, the public key of the
server, and the template. The device that joined the network keeps the invite,
under the name that `overlay_invite_storage_key` gives. It adds the invite to
the next code that it writes. On Apple, Android and Linux, a device that scans
that code **joins when it pairs**. No other step is necessary. A code from
before this function decodes with no network and does not fail. A test holds
this behavior.

The terminal client has no pairing surface. It says so, and it names a client
that has one. When a server is in its record, the terminal client joins with
`/net join`.

## The failures, and what they do

**The interface refuses the peer.** The server rolls back the enrollment, and
the route answers 503. The server never gives a device an address that the
kernel does not know. Such a device would time out on every turn and have no
error to read.

**A token tries to remove a device that it did not enroll.** The route answers
403 and does not change the interface. The server checks the enroller before it
removes the peer from the tunnel. Thus a seat holder cannot disconnect the
device of the operator, or of another member, from the private network.

**The interface refuses to remove a peer.** The route reports this and does not
report success. The worst failure is a device that is out of the roster while
the tunnel still accepts it, so the route reports it clearly. For the same
reason, the route answers 409 when the roster entry of a peer changes during
the request. In that case the interface removed the peer, so the route says
that the roster still lists it. It does not report a clean removal.

## The cost, said rather than hidden

In hub-spoke, the server terminates the two tunnels. Thus traffic between two of
your own clients goes through the server in cleartext. That is a real decrease
in security from the end-to-end encryption of a mesh. Today nothing above the
tunnel encrypts that traffic.

Whelk accepts this cost and does not hide it. You run the server, and the
record already trusts the server to the same level.

## Tailscale, if you already have it

Tailscale is a permanent partner, not a product that this network replaces.
Tailscale answers three cases that a network run from a server cannot answer:

- You already run Tailscale, and a second network gives no advantage.
- You want your devices to connect to each other **directly**, not through the
  server. That is the mesh that this network does not build, by design.
- Your server is behind a carrier-grade NAT that you cannot forward through.

Point Whelk at the tailnet address of the machine. Do not turn the overlay on.
Nothing else changes: the bind rule, the token and the record stay the same.

## When hub-spoke cannot serve you

The server needs a UDP endpoint that other devices can reach from outside. A
home router usually needs one port forward. If your server is behind a
carrier-grade NAT that you cannot forward through, hub-spoke cannot reach you.
The answer is then Tailscale or Headscale, not a Whelk relay. No Whelk-run
relay carries session traffic, and Whelk builds no relay to hide this gap.
