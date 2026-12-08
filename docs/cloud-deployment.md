# Whelk Server on AWS or GCP

This document is for a person whose "own network" is a VPC. In the homelab
case, the server is a machine under a desk. Here it is the same server with the same
posture on rented hardware. This document states the difference clearly.

All the steps here use the artifacts that the release lane already publishes.
These are the Linux binary with its digest and signature, or the container image.
No step in this document needs a build from source, because no source build is
available.

## What the cloud provider can see, said plainly

**A VPC that you control is your infrastructure. That is an attestation, not
an absence of a third party.** The app applies the same logic to all
self-hosted endpoints. Whelk classifies the location of a server and shows the
applicable badge. Whelk cannot verify what a host does with the bytes after they
arrive. On your own hardware, you are the person who attests. On EC2 or GCE, you
_and_ the provider attest.

Thus, on rented hardware:

- **The provider controls the disk unless you encrypt it.** By default, EBS and
  Persistent Disk encrypt data at rest with a key that the provider holds. That
  protects against a stolen drive, but not against the provider. A
  customer-managed key (KMS, Cloud KMS) decreases that risk. It does not remove
  the provider.
- **The provider controls memory.** A hypervisor can read guest memory.
  Confidential computing (SEV-SNP, TDX) exists and decreases that risk. It is
  still an attestation that you choose to accept.
- **The provider controls metadata and the control plane.** The provider knows
  that the instance exists, when it runs, and how much traffic it sends.

These facts do not make a VPC a bad location for a server. They give "private" a
different meaning there than at home. A clear statement of that claim gets
trust, and a vague statement does not deserve it. If your threat model includes
the cloud provider, use hardware that you own.

**What does not change**: the server still holds the conversation. It still talks
only to endpoints that you configured, and it still has no account. Tenet 1 is
about what Whelk collects. Whelk collects nothing, at any location where it
runs.

## The default posture is tailnet-only

**Open no inbound port.** The server uses HTTP on 41235, and its auth is a bearer
token. With a public listener, only the token stops a stranger who wants to run
commands on your instance. Each example here joins a tailnet and publishes no
ingress.

This also keeps the client's own classification of the transport correct.
`ServerExposure` classifies a tailnet address as `privateNetwork`, which is the
usual case and shows no warning. Plain HTTP to a routable public host classifies
as `exposed`, and the client refuses to send to it. That link controls code
execution.

If you must reach the server without a tailnet, put TLS termination in front of it.
Then use `https://`, which classifies as `encrypted`. Do not send cleartext to a
public address.

## AWS

### The cheap path: Lightsail

A server that routes to models on other machines needs few resources. A 1 GB
Lightsail instance can run it. In the commands below, `<channel>` is `live`,
`beta` or `nightly`. `server-linux/<channel>/latest.json` names the current
`<version>` on that channel.

```bash
# On the instance, as the user that will own the service.
arch=$(uname -m)   # x86_64 or aarch64
base=https://downloads.getwhelk.com/server-linux/<channel>/<version>
for file in whelk-server-linux-$arch whelk-llama-linux-$arch.tar.gz; do
  curl -fLO $base/$file
  curl -fLO $base/$file.sha256
  curl -fLO $base/$file.sha256.minisig
  # Check the signature first, then the digest it signs. The other order
  # checks a number against itself.
  minisign -Vm $file.sha256 \
    -P RWQof2d6E1vZlPwcvChl4E4FDMiPP8Y35oFnpKxk8r9wOrVUFwfYmi9k
  sha256sum -c $file.sha256
done

# -D, because ~/.local/bin does not exist on a fresh cloud image.
install -D -m 755 whelk-server-linux-$arch ~/.local/bin/whelk-server
# The llama-server that Whelk Server carries, beside the binary.
tar -xzf whelk-llama-linux-$arch.tar.gz -C ~/.local/bin

curl -fLO $base/install-systemd.sh
curl -fLO $base/whelk-server.service
curl -fLO $base/server.env.example
# The explicit path matters here: Debian adds ~/.local/bin to PATH from
# ~/.profile only when it existed at login, so a directory created in this
# session is not on PATH in this session, and the installer would fall
# through to looking for a local build.
sh install-systemd.sh ~/.local/bin/whelk-server
```

**If `whelk` is installed, this is one command.** The CLI contains the
installer, the unit template and the environment example. Thus
`whelk server install` writes and starts the same service, and you do not download
three files:

```sh
whelk server install --binary ~/.local/bin/whelk-server
whelk server logs            # journalctl --user -u whelk-server, by another name
```

The command runs the same `install-systemd.sh` as above, not a second
implementation. Thus the two cannot become different. This document keeps the
manual procedure because it needs only `curl`.

**Check the signature, not only the digest.** The digest comes from the same
bucket as the file. Thus the digest alone proves only that the copy agrees with
itself. The `.minisig` is a signature over that digest. The release lane holds
the key that makes it, and the site publishes that key. The signature is what
gives the check its value. The published name is `<file>.sha256.minisig`,
because the signature covers the digest sidecar, not the binary.

Then join the tailnet and open no port:

```bash
curl -fsSL https://tailscale.com/install.sh | sh
sudo tailscale up --authkey "$TS_AUTHKEY" --ssh=false
```

**The security group opens no inbound port.** It does not open 41235 or 22.
Tailscale makes outbound connections and needs no listener. You can reach the
instance over the tailnet, also for administration.

### Two steps a headless box needs and a desktop does not

**Bind the tailnet address.** The default of `WHELK_SERVER_HOST` is `127.0.0.1`.
Thus the installed server listens on loopback, and no device on the tailnet can
reach it. A tailnet that is up does not put the server on the tailnet.

```bash
echo "WHELK_SERVER_HOST=$(tailscale ip -4)" >> ~/.config/whelk/server.env
systemctl --user restart whelk-server
```

Bind the tailnet address, not `0.0.0.0`. On a machine with no public IP, the
two addresses reach the same clients today. When a person attaches a public
address, `0.0.0.0` also reaches the public network.

**Lingering keeps the server on after you log out, and the installer enables it.**
`install-systemd.sh` installs a systemd _user_ service. A user manager stops when
the last session stops. On a VPC instance, each session is an SSH session. Thus,
without lingering, the server runs only while your terminal is open. The installer
runs `loginctl enable-linger` for you. With lingering on, systemd starts the server
at boot, not at your next login. If the account cannot enable lingering itself,
the installer tells you and shows the one line to run:

```bash
sudo loginctl enable-linger "$(id -un)"
```

The remainder of this document depends on this line. The reason to rent a server
is that an armed turn continues while your laptop is closed. That is true only
for a server that continues to run after you log out.

### GPU, if inference is co-located

`g5.xlarge` (A10G) or `g6.xlarge` (L4) can run a serving stack for a small
model. Whelk Server can pull a model, check its SHA-256, and serve it with the
`llama-server` that it carries. That engine has no CUDA, so on these GPUs it
runs on the CPU, or on Vulkan when the instance has the NVIDIA Vulkan driver.
For CUDA, install an engine and set `WHELK_MODEL_HOST_COMMAND`. Whelk Server
can also front a server that you run: set
`WHELK_UPSTREAMS` to a name and `WHELK_UPSTREAM_<NAME>_URL` to its address.

Before you rent one, read the cost note below.

## GCP

The procedure has the same shape. Use `e2-small` for a routing server. Use
`g2-standard-4` (L4) if inference is co-located.

```bash
gcloud compute instances create whelk-server \
  --machine-type=e2-small \
  --image-family=debian-13 --image-project=debian-cloud \
  --no-address                                  # no public IP at all
```

`--no-address` gives the full posture in one flag. The instance has no public
address. It reaches the internet through Cloud NAT, for outbound traffic only.
You reach it over the tailnet. The firewall needs no ingress rule, because no
ingress exists.

This document names Debian 13 intentionally. Its kernel has the Landlock
filesystem rules that the tool sandbox needs (6.2 or newer). The 6.1 kernel of
Debian 12 does not have them. On Debian 12 the server runs, but armed sessions
run no tool, because the sandbox refuses to run what it cannot confine. The
glibc of Debian 13 is well above the 2.34 minimum of the binary. For a system
with glibc older than 2.34, use the container, which brings its own libc.

## Minimal Terraform

This configuration is small, so you can audit it when you read it. That is
its purpose. It has one instance and one volume. It gets the Tailscale key from a
secret manager, not from a variable in a file.

```hcl
resource "aws_instance" "whelk_server" {
  ami           = var.debian_13_ami
  instance_type = "t4g.small"

  root_block_device {
    volume_size = 20
    encrypted   = true # provider-held key; see the framing above
  }

  # Outbound only. There is deliberately no ingress rule anywhere in this file.
  vpc_security_group_ids = [aws_security_group.egress_only.id]

  # The instance reads its own secrets, so no secret is in this file, in the
  # state file, or in instance metadata. See below: this is the whole point.
  iam_instance_profile = aws_iam_instance_profile.whelk_server.name
  user_data            = file("${path.module}/cloud-init.yaml")

  metadata_options {
    http_tokens = "required" # IMDSv2, so a plain SSRF cannot read metadata
  }
}

resource "aws_security_group" "egress_only" {
  name        = "whelk-server"
  description = "Whelk Server: outbound only, no ingress"

  egress {
    from_port   = 0
    to_port     = 0
    protocol    = "-1"
    cidr_blocks = ["0.0.0.0/0"]
  }
  # No `ingress` block. That is the posture, not an omission.
}
```

At boot, `cloud-init.yaml` fetches both secrets with the role of the instance:

```bash
aws secretsmanager get-secret-value --secret-id whelk/tailscale-authkey \
  --query SecretString --output text > /run/ts-authkey
install -d -m 700 /home/whelk/.config/whelk
printf 'WHELK_SERVER_TOKEN=%s\n' "$(aws secretsmanager get-secret-value \
  --secret-id whelk/hub-token --query SecretString --output text)" \
  >> /home/whelk/.config/whelk/server.env
```

**Never send a secret through `user_data`.** EC2 stores user data without
change. It serves the user data from `169.254.169.254/latest/user-data` to each
process on the instance. Thus each process on the machine can read a secret in
that location. A person who reaches the metadata service through an SSRF in a
different program on the machine can also read it.

This is most important for the bearer token. On a reachable server, only the token
stops a stranger who wants to run commands. The server does not start without a
token, because the link controls code execution.

An earlier version of this example made this mistake. It read the auth key from
Secrets Manager on the line above, so that the key was not "written here". Then
it wrote the key into the metadata service, which this page says the provider
controls. If you read a secret from the correct location and then put it in an
incorrect location, the risk is not less than a hardcoded secret.

Make `hub-token` one time with `openssl rand -hex 32`. Keep it in the same secret
manager as the auth key.

## What it costs, honestly

| Config                                            | Rough monthly |
| ------------------------------------------------- | ------------- |
| Lightsail 1 GB / `t4g.small`, routing server only | $5–15         |
| `e2-small` on GCE, routing server only            | $13–18        |
| `g6.xlarge` (L4) on demand, 24/7                  | $600+         |
| `g2-standard-4` (L4) on demand, 24/7              | $500+         |

**If a GPU instance runs continuously, its cost in less than one year is more
than the price of the machine.** A $200 mini-PC with an integrated GPU runs a
small model continuously for the cost of its electricity. Over a sufficiently
long period, a used workstation with a consumer card costs less than each hourly
rate here. The cloud is worth its price when the load changes quickly, when the
hardware is frequently idle, or when the machine must be at a location other than
your home.

A routing server is a different case. Fifteen dollars a month is a fair price for a
service that must be reachable while your laptop is closed. Most people who read
this document want that configuration.

## What this does not cover

This document does not cover a server for other people. Each step here is for
the server of one person on the VPC of that person. Multi-tenant serving,
per-seat isolation and audit belong to the Enterprise module, which is sold by
the seat.
