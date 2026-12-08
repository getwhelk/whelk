# Products on Whelk Server

Whelk Server can host a product, such as a project tracker, as a service container.
The product publishes a manifest. The operator accepts the manifest. Whelk
Server then runs the container, starts it again when it exits, and keeps its
state in named volumes.

This page tells how to host a product. `docs/server-api.md` §5 lists the routes.

## What each platform runs

Whelk Server does not isolate a product itself. It drives a container runtime
that the operator installs.

| Platform | Runtime                                              | Requirement                        |
| -------- | ---------------------------------------------------- | ---------------------------------- |
| Linux    | podman, rootless, as the user that runs Whelk Server | podman on the PATH of the service  |
| macOS    | Apple container: each container is its own light VM  | macOS 26 or later on Apple silicon |

These hosts cannot host products, and `whelk server product` and /admin say why:

- **A Mac with an Intel processor.** Apple container needs Apple silicon.
- **A Mac before macOS 26.** Update macOS.
- **Whelk Server that runs from its container image.** A product needs the
  container runtime of the host. To give that runtime to a container gives the
  container control of the host. Install the signed Whelk Server binary on the
  host to host products.

On macOS, run `container system start` once after you install Apple container.
The first published port also makes macOS ask for Local Network access for the
container helper. Approve it in System Settings, Privacy and Security, Local
Network. Until it is approved, a connection to the published port is reset,
although the container itself runs and the port listens.
A launchd service does not have Homebrew or `/usr/local/bin` in its `PATH`, so
set `WHELK_SERVER_CONTAINER_RUNTIME` to the path of the program
(`/usr/local/bin/container` is the default on macOS, and `podman` is the
default on Linux).

## The manifest

A manifest is one JSON file:

```json
{
  "name": "tracker",
  "service": {
    "image": "ghcr.io/example/tracker@sha256:<64 hex digits>",
    "args": ["run"],
    "user": "10420",
    "env": { "TMPDIR": "/var/lib/tracker/tmp" },
    "volumes": [
      { "name": "state", "path": "/var/lib/tracker" },
      { "name": "config", "path": "/etc/tracker" },
      { "name": "repos", "path": "/srv/tracker" }
    ],
    "ports": [
      { "name": "web", "container": 7420 },
      { "name": "ci", "container": 7421 },
      { "name": "watch", "container": 7422 }
    ],
    "stop_timeout_secs": 60,
    "restart": "always",
    "secrets": ["SESSION_KEY"]
  },
  "mail": { "max_message_kb": 1024 },
  "push": {
    "apns": { "team_id": "ABCDE12345", "key_id": "KEY1234567", "topic": "com.example.tracker" },
    "web_push": { "subject": "mailto:ops@example.com" }
  },
  "mirror": {
    "repos": ["tracker", "workspace"],
    "max_repo_mb": 4096
  },
  "backup": { "keep": 7 },
  "lanes": [
    {
      "name": "image",
      "image": "docker.io/library/rust@sha256:<64 hex digits>",
      "secrets": ["MODEL_KEY"],
      "timeout_secs": 3600,
      "deliver": { "volume": "state", "path": "builds", "from": "out" }
    }
  ]
}
```

| Field                       | Meaning                                                                                                                                                                      |
| --------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `name`                      | 1 to 32 lowercase letters, digits and dashes. It names the container `whelk-<name>` and each volume `whelk-<name>-<volume>`.                                                 |
| `service.image`             | The image, with a digest pin (`@sha256:`). A tag alone is refused, so the server runs exactly the image that the operator accepted.                                          |
| `service.args`              | The arguments after the image. The server passes them directly, with no shell.                                                                                               |
| `service.user`              | Optional. A user name or a uid, with an optional `:group`.                                                                                                                   |
| `service.env`               | Optional. Environment variables that are not secret.                                                                                                                         |
| `service.volumes`           | Named volumes and the path of each in the container. A volume is never a host path.                                                                                          |
| `service.ports`             | Each container port, published to `127.0.0.1` on the host. `host` sets a different host port. A host port must be 1024 or more, and one host port can have only one product. |
| `service.stop_timeout_secs` | The time from SIGTERM to the kill, from 1 to 600 seconds. The default is 30.                                                                                                 |
| `service.restart`           | `always` (the default) starts the service again after each exit. `on-failure` starts it again only after an exit that is not zero.                                           |
| `service.reach_server`      | Optional. `true` gives the service a path to the Whelk Server port and a token of its own (see below).                                                                       |
| `service.secrets`           | Optional. The names of the secrets that the service reads as environment variables (see below). A name is not in `env` and does not start with `WHELK_SERVER_`.              |
| `mirror.repos`              | Optional. The repos that the product mirrors to this server. Each name is 1 to 32 lowercase letters, digits and dashes (see "The git mirror remote").                        |
| `mirror.allow_rewrite`      | Optional. `true` lets a push rewrite or delete a ref. The default is `false`.                                                                                                |
| `mirror.max_repo_mb`        | Optional. The size cap of each mirror repo, in megabytes, from 1 to 1048576. The default is 2048.                                                                            |
| `backup.keep`               | Optional. The count of archives that the server keeps for the product, from 1 to 100. The default is 7 (see "Backups").                                                      |
| `backup.max_archive_mb`     | Optional. The size cap of one archive, in megabytes, from 1 to 1048576. The default is 16384.                                                                                |
| `push.apns`                 | Optional. `team_id` and `key_id` of the APNs key of the product's team, each 10 uppercase letters and digits, and `topic`, the bundle id of the app (see "The push relay"). |
| `push.web_push`             | Optional. `subject`, the `mailto:` or `https:` contact that each VAPID token carries. `push` needs `apns`, `web_push` or both. |
| `mail.max_message_kb`       | Optional. `mail` lets the product send mail through the mail relay (see "The mail relay"). This field is the size cap of one message, in kilobytes, from 1 to 51200. The default is 10240. |
| `lanes`                     | Optional. The build lanes that the CI of the product can run on this server (see "The build runner").                                                                        |

The server refuses a field that it does not know. The manifest has no field for
privileged mode, host networking, devices or added capabilities.

## A product that reaches the server

A product with `reach_server` can call the Whelk Server port, for example to use
the operator's models (`docs/brain.md`). A product with `mirror`, `backup`, `mail`, `push` or a
lane gets the same path, so that it can push to its mirror, store its archives
or start runs. The server makes a token of 64 hex digits for the product and
keeps it in `<products root>/<name>/server.token` with mode 600. It writes `WHELK_SERVER_URL` and `WHELK_SERVER_TOKEN` to
`server.env` beside it, also with mode 600, and passes the file with
`--env-file`. The token is never on the command line.

- On podman, the server adds `--network pasta:-T,<port>`, and the URL is
  `http://127.0.0.1:<port>`. pasta forwards that port in the container to the
  same port on the host's loopback address, so Whelk Server must listen on
  loopback. The older `--map-host-loopback` form is refused by the passt that
  Ubuntu 24.04 ships with podman 4.9.
- On Apple container, the URL is the gateway of the container network,
  `192.168.64.1`. Whelk Server must listen on that address: set
  `WHELK_SERVER_HOST` to `0.0.0.0` or to the address.

The token opens the inference routes under `/v1` when the manifest has
`reach_server`. It opens the product's own mirror when the manifest has
`mirror`, its own backup store when the manifest has `backup`, the mail relay
when the manifest has `mail`, its own push relay when the manifest has `push`,
and its own runs when the manifest has a lane. It opens no session, no setting, no other
product and no other route. The server also sends the token as the bearer
when it calls the product.

## Backups

A product with `backup` stores its backup archives on Whelk Server. The server
copies each archive to an off-host target, so the archives survive the loss of
the host. The product seals each archive with its own key before it sends it.
Whelk Server never holds that key and never reads an archive. Keep a copy of the
key off the host, for example in a password manager: a restore needs it.

### The routes for the product

The product uses its token as the bearer:

| Route                                 | Meaning                                                                                                                                                                                                                      |
| ------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `PUT /products/<name>/backups/<file>` | Stores the body as the archive `<file>`. Send its SHA-256 in `X-Whelk-Sha256`: the server refuses a body with a different SHA-256 with `422`. A body over `max_archive_mb` gets `413`. The server answers `201 { archive }`. |
| `GET /products/<name>/backups`        | Lists the archives, newest first: `file`, `sha256`, `bytes`, `stored_at`, and `copies`, the state of each off-host copy.                                                                                                     |
| `GET /products/<name>/backups/<file>` | Returns the archive, with its SHA-256 in `X-Whelk-Sha256`. The server reads the file again first. If it changed on disk, the server refuses it with `422`, so a restore drill never reads a changed copy.                    |

An archive name has 1 to 128 letters, digits, dots, dashes and underscores. It
does not start with a dot, and it does not end in `.json` or `.part`. A `PUT`
with the name of an archive that exists replaces it. After each `PUT`, the
server keeps the newest `keep` archives and removes the others.

The product's restore drill reads the newest archive with `GET`, opens it with
its own key, and checks what it holds. The drill is the product's job, because
only the product can open the archive.

### The off-host targets

After each `PUT`, the server copies each archive that a target does not hold to
each target. It then reads the copy back and compares its SHA-256 with the
archive. Only a copy that matches is `verified`. The server tries a failed copy
again within the hour. The server also removes from each target the archives
that it no longer keeps. The operator chooses one target or both:

- **A second Whelk Server that the operator runs.** On the second server, run
  `whelk server backup pair <source>`, where `<source>` names the first server.
  It prints a pairing token once. On the first server, set
  `WHELK_SERVER_BACKUP_PEER_URL` to the address of the second server and
  `WHELK_SERVER_BACKUP_PEER_TOKEN` to the token. The second server keeps the
  archives under `<products root>/_paired/<source>/<product>/`, and it checks
  the SHA-256 of each copy when it arrives and again before it serves it. A
  pairing token reaches only the archives of its own source. To unpair, remove
  `<products root>/_paired/<source>/token` on the second server.
- **An S3-compatible bucket.** Set `WHELK_SERVER_BACKUP_S3_ENDPOINT`,
  `WHELK_SERVER_BACKUP_S3_BUCKET`, `WHELK_SERVER_BACKUP_S3_ACCESS_KEY_ID` and
  `WHELK_SERVER_BACKUP_S3_SECRET_ACCESS_KEY`. `WHELK_SERVER_BACKUP_S3_REGION`
  defaults to `auto` and `WHELK_SERVER_BACKUP_S3_PREFIX` to `whelk/`. The server
  addresses the bucket by path, `<endpoint>/<bucket>/<prefix><product>/<file>`,
  and signs each request with AWS Signature Version 4. The signature covers the
  SHA-256 of the body, so the bucket refuses a body that changed on the way. The
  server records the SHA-256 in the object metadata `sha256`.

The server reads the tokens and the keys once when it starts, and then removes
them from its environment. They are never in a log, in a listing or in a
`GET /admin/backups` answer. The server does not use a target whose
settings are not complete, and `whelk server backup` and the server log say what
is missing.

### A restore after the loss of the host

1. Install Whelk Server on a new host, with the same target settings.
2. Add the product manifest with `whelk server product add <file>`.
3. Run `whelk server backup restore <name> peer` or
   `whelk server backup restore <name> s3`. The server fetches each archive, checks
   it against the SHA-256 that the target recorded, and refuses a copy that does
   not match.
4. The product reads the archive with `GET`, as in its restore drill, and
   restores from it with its own key.

### What the product backs up itself

Whelk Server does not copy a named volume. The product's own backup job reads
the volume and puts the archive here, for these reasons:

- **A copy of a live volume is not consistent.** The service writes the volume
  while it runs, for example a SQLite store with its write-ahead log and git
  refs. Only the product knows how to take a copy that it can restore, such as
  `VACUUM INTO` for a SQLite store. A copy that the server takes without the
  product is not consistent, or the server must stop the service first.
- **The server would hold the key.** A copy that the server takes is cleartext
  on its way to an off-host target. The server would have to seal it with a key
  that it holds, and the rule here is that the server never holds a key that
  opens product data.
- **Apple container has no volume export.** Podman has `podman volume export`,
  but the volume commands of Apple container are `create`, `delete`, `prune`,
  `list` and `inspect`. None of them reads a volume out, so a server copy would
  work on Linux only.

The product backs up its git mirror in the same way. The mirror repos and their
LFS objects are cleartext on this server, so a server copy to an off-host
target has the same key problem. The product's backup job fetches its own
mirror with its token (`git clone --mirror` and `git lfs fetch --all`), seals
it with its own key, and stores the archive with `PUT`. A product that keeps
its source repos in a volume can archive those repos instead, because the
mirror holds the same refs.

## The mail relay

A product with `mail` sends mail through Whelk Server. The product holds no SMTP
server, user or password of its own. The operator configures one upstream SMTP
server for the whole server, and the relay forwards the mail of each product
through it.

- The relay listens for SMTP on the address of the server port, at
  `WHELK_SERVER_MAIL_RELAY_PORT` (2525 when unset). On podman, pasta forwards
  that port in the container to the loopback address of the host, as it does
  for the server port.
- The server writes `WHELK_SERVER_SMTP_HOST` and `WHELK_SERVER_SMTP_PORT` to
  the `server.env` of the product. Point the SMTP setting of the product at
  them.
- The product authenticates with AUTH PLAIN or AUTH LOGIN. The user is the
  product name. The password is `WHELK_SERVER_TOKEN`. The relay refuses mail
  before authentication, and it refuses the token of a product without `mail`.
- The relay takes up to 100 recipients and `mail.max_message_kb` for each
  message. It does not change the message. It forwards the message when the
  upstream takes it, and it answers with the answer of the upstream.
- The connection from the product is cleartext SMTP on this host. The relay
  offers no STARTTLS. The connection to the upstream uses TLS, unless the
  upstream is on this host and `WHELK_SERVER_MAIL_SECURITY` is `none`.

Set these on the server. The relay is off until `WHELK_SERVER_MAIL_HOST` is
set. The server reads the password once when it starts and then removes it from
its environment.

| Setting                      | Meaning                                                                                                   |
| ---------------------------- | --------------------------------------------------------------------------------------------------------- |
| `WHELK_SERVER_MAIL_HOST`     | The upstream SMTP server. It resolves as an operator endpoint: loopback, LAN and tailnet are allowed.     |
| `WHELK_SERVER_MAIL_PORT`     | Its port. The default is 587, or 465 with `tls`.                                                          |
| `WHELK_SERVER_MAIL_SECURITY` | `starttls` (the default), `tls` for implicit TLS, or `none` for an upstream on loopback only.             |
| `WHELK_SERVER_MAIL_USER`     | The user for the upstream. Set it with the password, or set neither.                                      |
| `WHELK_SERVER_MAIL_PASSWORD` | The password for the upstream. It is a secret.                                                            |
| `WHELK_SERVER_MAIL_RELAY_PORT` | The port that the relay listens on for products. The default is 2525.                                   |

## The push relay

A product with `push` sends APNs and Web Push notifications through Whelk
Server. The product holds no push key of its own. The keys belong to the team
of the product, and the operator stores them on the server, in the store of the
product (see "Secrets"):

- `WHELK_SERVER_APNS_KEY`: the `.p8` key from the Apple developer account, as
  one line of base64:
  `base64 < AuthKey_<key id>.p8 | tr -d '\n' | whelk server secret set <name> WHELK_SERVER_APNS_KEY`.
- `WHELK_SERVER_VAPID_KEY`: the VAPID private key, 32 bytes as unpadded
  base64url, as `web-push generate-vapid-keys` prints it.

The server names these two secrets for a product with `push`, so the commands
and /admin take them. The service never gets them: the server gives the
container only the names in `service.secrets`, and a name there cannot start
with `WHELK_SERVER_`.

The product uses its token as the bearer:

| Route                                | Meaning |
| ------------------------------------ | ------- |
| `POST /products/<name>/push`         | Sends one notification. The body is `{ "apns": {...} }` or `{ "web_push": {...} }`. |
| `GET /products/<name>/push/vapid`    | `{ public_key }`, the VAPID public key as unpadded base64url. The browser gives it to `pushManager.subscribe` as `applicationServerKey`. |

An `apns` notice has `device_token` (hex), `payload` (a JSON object of 4096
bytes or fewer), and the optional `push_type` (`alert`, the default,
`background` or `liveactivity`), `priority`, `expiration`, `collapse_id` and
`sandbox` (`true` sends to the APNs development server). The relay signs an
ES256 provider token with the stored key, uses it again for 30 minutes, and
sends the notice over HTTP/2 to APNs. For `liveactivity`, the topic is
`<topic>.push-type.liveactivity`.

A `web_push` notice has `subscription` (`endpoint` and `keys` with `p256dh` and
`auth`, as `pushManager.subscribe` gives them), `payload` (a string of 3993
bytes or fewer), and the optional `ttl` in seconds (one day by default) and
`urgency`. The relay encrypts the payload for the browser (RFC 8291,
`aes128gcm`), signs a VAPID token for the push service (RFC 8292), and posts it.
The endpoint must be `https` on a public host: the relay refuses a push service
that resolves to loopback, a private range or the metadata address.

The answer is `200 { delivered: true }`. It is `410 { gone: true, reason }` when
APNs or the push service says that the token or the subscription is no longer
valid: remove it. It is `502` with the `status` and `reason` of another refusal,
`400` for a notice that is not usable, and `409` when the key is not stored.
The relay keeps no device token, no subscription and no payload.

## Secrets

A product declares the names of its secrets in `service.secrets`. The operator
stores each value on the server. The server gives the service only the names
that its manifest declares, so a product cannot read a secret that it did not
declare.

### The store

Each value is one file, `<products root>/<name>/secrets/<NAME>`. The file has
mode 600, and the `secrets` directory has mode 700. This is the trust that Whelk
Server gives to its own settings secrets and to the product token.

A value is one line of 64 KB or less. To store a value with line breaks, such as
a key file, encode it first, for example as base64.

### Set a secret

- The command line reads the value from stdin, never from an argument:
  `whelk server secret set <name> <NAME> < value.txt`. It removes one line ending
  at the end. It refuses a terminal on stdin, because a typed value shows on the
  screen.
- /admin shows each declared name as "set" or "not set", with a write-only
  field. The page never shows a value.
- `whelk server secret rm <name> <NAME>` removes a value.

The server refuses a name that the manifest does not declare. When a value
changes, the server starts the service again, so the service reads the new
value. No route returns a value.

### How the service gets a value

| Platform       | Mechanism                                                                                                                                                                                    |
| -------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Linux (podman) | A podman secret, `whelk-<name>-<NAME>`. The server sends the value to `podman secret create` on stdin, and the container gets it with `--secret whelk-<name>-<NAME>,type=env,target=<NAME>`. |
| macOS (Apple)  | Apple container has no secret mechanism. The server writes `<NAME>=<value>` to `server.env`, with mode 600, and passes the file with `--env-file`.                                           |

On both platforms the value is never on a command line. The server removes the
podman secrets when the service stops. On both platforms the runtime can show
the environment of a container to the user that runs Whelk Server:
`podman inspect` lists a `type=env` secret's value, and Apple container shows
the environment from the env file. That user can also read the store, so this
gives no new reader.

A service starts without a declared secret that is not set. The server writes a
warning with the name to its log. A product turns off the feature that needs
the secret.

### Logs

The server masks each injected value with `***` before it writes a line from the
service to `service.log`. It masks a value that two reads cut in two parts, and
it masks a value on a long line that has no line break.

### CI lanes

A lane gets its secrets by the same rule: only the names that it declares. The
operator sets them with the same command. A lane with a declared secret that is
not set does not run. It is skipped with exit code 78 and a reason that names
the secret. "The build runner" tells how a run gets its values.

## The git mirror remote

A product with `mirror` gets a private git remote on Whelk Server for each repo
in `mirror.repos`. The product's mirror job pushes to it over HTTP with the
product token, so the job needs no SSH key and no pinned host key. The remote
is:

```
$WHELK_SERVER_URL/products/<name>/git/<repo>.git
```

The server answers git smart HTTP with git's own `git http-backend`. It does
not implement the git protocol itself. It serves only the smart routes:
`info/refs`, `git-upload-pack` and `git-receive-pack`. It also serves the Git
LFS batch API at `info/lfs/objects/batch` with the basic transfer adapter, so a
repo with LFS objects mirrors in full (see "Git LFS objects").

These rules apply to each request:

- **The product token is necessary for a push and for a fetch.** Send it as the
  bearer (`http.extraHeader="Authorization: Bearer <token>"`) or as the password
  of HTTP basic authentication. The user name is not read. The operator token
  and the token of another product get `401`.
- **A repo must be in `mirror.repos`.** A repo that the manifest does not name
  gets `401`, so a request cannot find out which repos exist.
- **A push cannot rewrite or delete a ref by default.** The server runs a
  `pre-receive` hook that it owns. The hook refuses a push that deletes a ref,
  that moves a branch to a commit that does not contain the old commit, or that
  moves a tag. Git then refuses the whole push, and the client shows the reason.
  `mirror.allow_rewrite` turns the hook off for that product.
- **Each repo has a size cap.** The cap counts the git objects and the LFS
  objects of the repo together. A push to a repo that is at `max_repo_mb` or
  more gets `413`. Git's `receive.maxInputSize` refuses a pack that is larger
  than the space that remains. A product that mirrors a large LFS repo must set
  `mirror.max_repo_mb` well above its current size, for example 20480 for a
  large workspace.
- **No credential goes to git or to a log.** The server compares the token and
  gives git only the request path, the method and the body. It ignores the
  global and system git configuration of its user.

The first request to a repo makes it: a bare repo at
`<products root>/<name>/mirror/<repo>.git`, with mode 700. The hook is in
`<products root>/<name>/mirror-hooks/`, outside the repos, so a push cannot
change it. A product mirror is a set of plain bare repos, so `git clone
--mirror` with the token restores one, and a copy of the `mirror` directory is
a complete backup of the git objects.

A mirror job pushes the refs that moved, by name, and it pushes a
delete when a ref is deleted at the source. Set `allow_rewrite` for such a
product if its source history can be rewritten.

### Git LFS objects

The git-lfs client finds the LFS routes from the remote URL. It needs no other
setting. The routes take the product token in the same way as the git routes,
and every refusal of a credential is the same `401`.

- **Upload.** The batch answer gives each object that the mirror does not hold
  an `upload` and a `verify` action. The upload address names the sha256 and
  the size from the batch request. The server computes the sha256 of the bytes
  as they arrive. It keeps the object only when the sha256 and the size agree
  with the batch request. Otherwise it answers `422` and keeps nothing.
- **Download.** The batch answer gives a `download` action only for an object
  that the product uploaded to that repo. Any other object gets the error code
  `404`.
- **The cap.** An upload batch or an upload that would take the repo over
  `max_repo_mb` gets `413`.

The server keeps each object at
`<products root>/<name>/mirror-lfs/<repo>/<aa>/<bb>/<sha256>`, where `aa` and
`bb` are the first four hex digits. Each directory has mode 700. The objects
are content-addressed, so a copy of the `mirror-lfs` directory is a complete
backup of them. The server writes an upload to `mirror-lfs/<repo>/tmp/`
first. It removes the upload when the upload stops for any reason. When the
server starts, it removes each file that remains in a `tmp/` directory. The cap does not count `tmp/`. The
server does not serve the LFS locking API, so the client
skips lock verification after one `404`.

A mirror on the same host as the product is not off the host. This server does
not copy the mirror repos to another host itself. The product's backup job
takes them off the host in its sealed archive (see "What the product backs up
itself").

## What the server runs

Each service runs with these controls:

- a read-only root filesystem, so the volumes are the only places that keep a
  write (podman also mounts a temporary filesystem at `/tmp`, `/var/tmp` and
  `/run`);
- an init process as PID 1, which forwards signals and collects child
  processes;
- on Linux, `no-new-privileges`;
- ports on the loopback address of the host only.

The server starts the container with `--rm`. All state is in the named volumes,
so a new container starts on the same state.

## The build runner

A product can declare lanes. A lane is a build step that the CI of the product
sends to Whelk Server. The server runs each run of a lane in its own container,
apart from the host and apart from the product. The product's CI needs no SSH
builder and no `dev_local_image_lanes` setting.

### The lane fields

| Field                      | Meaning                                                                                                                                 |
| -------------------------- | --------------------------------------------------------------------------------------------------------------------------------------- |
| `lanes[].name`             | 1 to 32 lowercase letters, digits and dashes. Each lane has its own name.                                                               |
| `lanes[].image`            | The image of the lane, with a digest pin (`@sha256:`). A tag alone is refused.                                                          |
| `lanes[].dockerfile`       | A path in the repo, in place of `image`. The server builds the image (see below). A lane names exactly one of `image`, `dockerfile` and `macos`. |
| `lanes[].macos`            | `{}` or `{ identity, identity_password }`, in place of `image`: each run gets its own macOS VM (see "The macOS runner").                 |
| `lanes[].reach_server`     | Optional. `true` gives each run a path to the Whelk Server port and a token for its models (see below).                                 |
| `lanes[].artifacts`        | Optional. Paths under `/work/out` that a passed run keeps (see below).                                                                  |
| `lanes[].artifacts_max_mb` | Optional. The size cap of the artifacts of one run, from 1 to 65536 megabytes. The default is 1024.                                     |
| `lanes[].cache_key`        | Optional. Paths in the repo whose contents select the cache, for example `Cargo.lock`.                                                  |
| `lanes[].secrets`          | Optional. The names of the secrets that the lane reads as environment variables. No name starts `WHELK_`.                               |
| `lanes[].network`          | Optional. `true` gives the lane a network. The default is `false`, and the lane then has no network.                                    |
| `lanes[].timeout_secs`     | Optional. The time limit of a run, from 1 to 86400 seconds. The default is 3600.                                                        |
| `lanes[].memory_mb`        | Optional. The memory limit of a run, from 256 to 262144 megabytes. The default is 4096.                                                 |
| `lanes[].cpus`             | Optional. The CPU limit of a run, from 1 to 64. The default is 2.                                                                       |
| `lanes[].deliver`          | Optional. `{ volume, path, from }`: where a passed run puts its build in a volume of the service (see "Build delivery").               |

A lane has no field for a volume, privileged mode, devices or added
capabilities. The server refuses a field that it does not know.

### What a run gets

- One container from the lane image, with a read-only root, an init process and
  `--rm`.
- No network, unless the lane sets `network` or `reach_server`.
- The memory and CPU limits of the lane and the time limit of the lane. On
  Linux, also `no-new-privileges` and a limit of 4096 processes.
- `/work`: a new directory for the run that holds the source at the commit. The
  command starts in it.
- `/cache`: a private copy of the cache of the lane (see below).
- `/tmp`: a temporary filesystem.
- The environment variables `WHELK_RUN_ID`, `WHELK_RUN_LANE` and
  `WHELK_RUN_SHA`, and the declared secrets.

A run never mounts a volume of the product, the state of the server or a host
path other than its own work directory and its own copy of the cache. The
server removes both when the run ends. Only the output and the artifacts come
back from a run.

The source comes from the bare repo `<products root>/<name>/mirror/<repo>.git`.
The server checks out the commit with git into the work directory, and it does
not change the repo. The commit must be in the repo before the run starts.

A run gets its secrets by the mechanism of the service. On podman, each value
goes to `podman secret create whelk-<name>_run-<id>-<NAME>` on stdin, and the
server removes the podman secret when the run ends. On Apple container, the
values go to `lane.env` in the run directory, with mode 600, outside `/work`.
The server removes the file when the run ends. The server masks each value with
`***` in the output.

### A lane built from a dockerfile

A lane can name `dockerfile` in place of `image`. The server then builds the
image on this server, before the run:

- The server reads the dockerfile from the mirror repo at the commit of the
  run. It does not read it from the work directory, so a link in the repo can
  not point the build at a host file.
- The build context is the directory of the dockerfile, in the work directory.
- The tag is `whelk-<name>_lane-<lane>:<hash>`. The hash is the SHA-256 of the
  dockerfile and the git tree id of the context. A run with the same dockerfile
  and the same context uses the image that the server built before. A change
  elsewhere in the repo does not start a new build.
- The build runs with `podman build` (buildah) on Linux and `container build` on
  macOS. It has a network, so that it can pull its base image. It has no secret,
  no volume of the product and no cache of the lane. Its time limit is
  `timeout_secs` of the lane, and its output goes to the output of the run.
- A failed build gives the state `failed`.
- The server computes the tag when the run is queued. A commit with no
  dockerfile at the path gets `400`.
- For each lane, the server keeps the 3 built images that runs used last. A
  run that uses an image moves it to the front. When a run takes its image, and
  when Whelk Server starts, the server removes the other built images with
  `podman image rm` or `container image delete`. It never removes an image that
  a queued or running run uses, or an image that it did not build. It records
  the images that it built in `<products root>/<name>/images/<lane>`.

### The cache

Each lane has a cache directory on the server,
`<products root>/<name>/caches/<lane>/<key>/`. A run never writes to it:

- Before the run starts, the server copies the cache into the run directory, and
  the run mounts the copy at `/cache`. The copy is a clone where the filesystem
  can clone files (APFS on macOS, and `cp --reflink=auto` on Btrfs or XFS on
  Linux). On another filesystem it is a full copy, which takes time and space
  for a large cache.
- Only a run that passed replaces the cache with its copy. The server renames
  the copy into place. A run that failed, was skipped, was cancelled or passed
  its time limit discards its copy, so a bad run can not damage the cache.
- With `cache_key`, the key is a hash of the git object of each named path at
  the commit. A change to one of the files starts a new, empty cache. Without
  `cache_key`, the key is `default`. The server keeps the 3 newest keys of each
  lane.

### Artifacts

A lane can name `artifacts`: paths under `/work/out`, for example
`["bin/tracker", "build.json"]`. When a run passes, the server packs the
paths into `<run directory>/artifacts.tar`, with mode 600, and the run object
gives its size in `artifacts_bytes`.

- A declared path that the run did not write gives the state `failed`.
- A path whose parent is a symbolic link, or a `/work/out` that is a symbolic
  link, gives the state `failed`. The server packs a symbolic link inside a path
  as a link, and does not follow it.
- Artifacts over `artifacts_max_mb` give the state `failed`, with the size in
  the reason, and the server keeps no file.
- A run that did not pass keeps no artifacts.
- The server removes the file with the run.

### Build delivery

A lane can declare `deliver`. When a run of the lane passes, the server copies
the directory `/work/<from>` of the run into the volume `<volume>` of the
service, at `<path>/<sha>`. The product then reads the new build from its own
volume and decides when to use it. The product needs no SSH key and no timer on
the host.

```json
"deliver": { "volume": "state", "path": "builds", "from": "out" }
```

- `volume` must be a volume in `service.volumes`. `path` and `from` are relative
  paths with no leading slash, no `..`, colon or comma.
- The server copies the build to `<path>/.whelk-new-<run id>` in the same
  volume, and then renames it to `<path>/<sha>`. The rename is atomic, so the
  product never reads half a build. A second delivery of the same sha replaces
  the first.
- The copy runs in a container of its own: the image of the lane, with
  `--network none`, a read-only root, the run directory `/work/<from>` read-only
  (on podman) and the one declared volume. It runs as `service.user`, or as uid
  0 in the container when the service has no user, so that the service owns the
  build. The image must have `sh`, `cp` and `mv`.
- A run that did not pass delivers nothing. A `from` that the run did not write
  as a directory, or that is behind a symbolic link, gives the state `failed`. A
  copy that fails gives the state `error`, and the volume keeps no partial
  build.
- The run object gives the target in `delivered_to`, for example
  `state:builds/<sha>`. The output of the run and the product log
  (`whelk server product log <name>`) each get a line for the delivery.
- `<products root>/<name>/deliveries.json` keeps the last delivery of each lane.
  `GET /admin/products`, `/admin` and `whelk server product` show it.

A product that verifies its builds reads a manifest in the build, for example
`<sha>/build.json` with the SHA-256 of each binary, and checks each binary
before it swaps. The lane writes that manifest into `/work/<from>`.

### A lane that reaches the server

A lane with `reach_server` can call the models of the operator. Each run gets
`WHELK_SERVER_URL` and `WHELK_SERVER_TOKEN` in a mode-600 env file, never on a
command line, and the server masks the token in the output.

- The token is new for each run. It opens the inference routes under `/v1` for
  as long as the run lives, and no other route. A run cannot start other runs,
  read other runs or read artifacts.
- On podman, a lane without `network` gets
  `--network pasta:-T,<port>,-o,127.0.0.1,-4,--no-udp,--no-icmp,--no-map-gw`.
  Port `<port>` of the loopback of the run reaches the Whelk Server port on the
  host. Every other connection fails: the outbound source is the loopback
  address, so no packet leaves the host, and IPv6, UDP and ICMP are off.
  `WHELK_SERVER_URL` is `http://127.0.0.1:<port>`. A lane with `network` gets
  `--network pasta:-T,<port>` and the same URL, with the general network too.
- On Apple container, a container reaches the server only through its network.
  A lane with `reach_server` therefore gets the full network on macOS, and the
  output of the run says so. `WHELK_SERVER_URL` is `http://192.168.64.1:<port>`.

### Slots, records and cleanup

- `WHELK_SERVER_RUNS_MAX` runs run at one time, for all the products together. The
  default is 2. A run that has no slot waits in the state `queued`. When 32 runs
  wait, the server refuses a new run with `429`.
- Each run has a directory, `<products root>/<name>/runs/<id>/`, with mode 700.
  It holds `run.json` and `output.log`, with mode 600.
- The server keeps the output to 32 MB for each run. It then writes one line
  that says so and drops the rest.
- The server keeps the newest 50 finished runs of each product and removes the
  older run directories.
- When Whelk Server stops, it cancels each run. When it starts, it gives the
  state `error` to each run that was not finished, and removes its container,
  its podman secrets, its work directory and its copy of the cache.

### The macOS runner

A lane with `macos` runs in a macOS VM, not in a container. Each run gets a new
VM, and the server deletes the VM when the run ends. A product's native macOS
lane, for example an Xcode build that signs, uses it. The product needs no setup
on the host: no keychain, no provisioning profile and no SSH builder.

```json
{
  "name": "mac",
  "macos": { "identity": "APPLE_P12", "identity_password": "APPLE_P12_PASSWORD" },
  "secrets": ["APPLE_P12", "APPLE_P12_PASSWORD"],
  "network": true,
  "artifacts": ["Whelk.xcarchive.tar"],
  "timeout_secs": 7200,
  "memory_mb": 16384,
  "cpus": 6
}
```

The operator registers the runner on a Mac with Apple silicon:

1. Install tart (`brew install openai/tools/tart`). tart drives Apple's
   Virtualization.framework. Whelk Server does not ship it.
2. Harden the DHCP lease time for the tart shared network. Run:
   `sudo defaults write /Library/Preferences/SystemConfiguration/com.apple.InternetSharing.default.plist bootpd -dict DHCPLeaseTimeSecs -int 600`.
   tart uses the macOS Internet Sharing service for the shared network, and the
   long default lease exhausts the address pool when the host clones many VMs. A
   600 second lease frees each address soon after a VM goes.
3. Make the golden image: a macOS VM that holds Xcode and the tart guest agent.
   Put no signing identity and no other secret in it.
4. Set `WHELK_SERVER_MACOS_IMAGE` to the name of the VM. Set
   `WHELK_SERVER_MACOS_TOOL` when tart is not at `/opt/homebrew/bin/tart`.
5. Restart the server. It reads the golden image with `tart get` and logs
   that the runner is registered. `whelk server product` and /admin show the
   runner, or the reason that there is none.

Each run has these steps:

1. **Clone.** `tart clone` makes the VM `whelk-<name>_run-<id>` from the golden
   image. APFS clones the disk, so the clone is fast and the golden image does
   not change.
2. **Size.** `tart set` gives the VM `cpus` and `memory_mb` of the lane, a new
   MAC address and a new serial number.
3. **Start.** `tart run` starts the VM with no window. The work directory and
   the copy of the cache are shared into the VM at
   `/Volumes/My Shared Files/work` and `/Volumes/My Shared Files/cache`. These
   are `/work` and `/cache` of a container run, so a passed run writes its
   artifacts to `out/` in the work directory.
4. **Run.** The server waits for the guest agent, then runs the command with
   `tart exec` in the work directory. The output comes back as for a container.
5. **Collect.** The server keeps the artifacts and the cache from the work
   directory on the host, by the same rules as a container run.
6. **Destroy.** The server stops the VM and deletes it, also when the run
   failed, timed out or was cancelled. When Whelk Server starts, it deletes the
   VM of each run that was not finished.

Apple's license permits at most two macOS VMs at one time on one Mac. The
server starts at most 2 VMs, for all the products together. A run that has a
slot but no VM waits in the state `running`, and its output says that it
waits. `WHELK_SERVER_RUNS_MAX` still limits all runs together.

**The signing identity.** `identity` names the secret that holds the signing
identity as a base64 PKCS #12 file. `identity_password` names the secret that
holds its password. The lane must declare the two names in `secrets`, so a run
with a name that is not set is skipped. The values go to the VM on the standard
input of `tart exec`. The server writes them to no new file on the host, to no
command line on the host and to no golden image. In the VM, the run imports the
identity with Apple's `security` tool into a new keychain with a random
password. The command gets
the keychain, not the two values. The keychain is in the VM, so it goes when the
server deletes the VM. The server masks each value with `***` in the output.
Each other secret of the lane reaches the command as an environment variable.

**The network.** A lane with `network` gets the shared NAT network of tart. A
lane without `network` gets `--net-host`: the VM can reach this Mac and no other
host. A macOS lane cannot use `reach_server` or `deliver`. It keeps its build
with `artifacts`, and `memory_mb` is 4096 or more.

### The contract for a CI builder backend

This is the interface that the builder backend of a CI service uses, for
example the CI service of a project tracker.

**Authentication.** Send `Authorization: Bearer <token>`. The token is the
product token: `WHELK_SERVER_TOKEN` in the environment of the service, and
`WHELK_SERVER_URL` is the base URL. The operator can read the token in
`<products root>/<name>/server.token`. Only a product with a lane has the runs
routes. Any other token gets `401`, and the operator token also gets `401`. A
product that does not exist also gets `401`, so a caller cannot find which
products exist.

**Start a run.** `POST /products/<name>/runs` with this body:

```json
{
  "lane": "image",
  "repo": "tracker",
  "sha": "<40 or 64 lowercase hex digits>",
  "command": ["sh", "scripts/test-rust-workspace.sh"]
}
```

- `lane` is a lane in the manifest.
- `repo` is a mirror repo of the product, and `sha` is a full commit id in it.
  Push the commit to the mirror before you start the run.
- `command` is the program and its arguments: 1 to 64 items, each 8192 bytes or
  fewer. The server runs it in `/work`, with no shell. To use a shell, send
  `["sh", "-c", "..."]`.
- The body has no other field. The image, the limits and the secrets come from
  the manifest only, so a body with another field gets `400`.

The answer is `202 { "run": <run> }`.

**The run object.**

```json
{
  "id": "0192f3a4b5c6d7e8f9a0",
  "product": "tracker",
  "lane": "image",
  "repo": "tracker",
  "sha": "<the commit>",
  "state": "failed",
  "exit_code": 3,
  "reason": "the lane exited 3. Read the output for the cause.",
  "queued_at": 1759536000,
  "started_at": 1759536001,
  "finished_at": 1759536100,
  "artifacts_bytes": 52428800,
  "delivered_to": "state:builds/<the commit>"
}
```

The `id` is 20 lowercase hex digits, and a later run has a greater id. A time is
seconds since 1970. The server leaves out `exit_code`, `reason`, `started_at`,
`finished_at`, `artifacts_bytes` and `delivered_to` until it knows them.

| `state`     | Finished | Meaning                                                                                                                                                                 | `exit_code`       |
| ----------- | -------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------- |
| `queued`    | no       | The run waits for a slot.                                                                                                                                               | none              |
| `running`   | no       | The container runs.                                                                                                                                                     | none              |
| `passed`    | yes      | The command exited 0.                                                                                                                                                   | 0                 |
| `failed`    | yes      | The command exited with a code other than 0 and 78, or the runtime process ended on a signal. Or the image build failed, the artifacts were missing or over the cap, or the delivered directory was missing. | the code, or none |
| `skipped`   | yes      | A declared secret is not set, and the container did not start. Or the command exited 78 to skip itself.                                                                 | 78                |
| `cancelled` | yes      | The CI cancelled the run.                                                                                                                                               | none              |
| `timed-out` | yes      | The run passed `timeout_secs`, and the server stopped it.                                                                                                               | none              |
| `error`     | yes      | The server could not run the lane: the checkout failed, the runtime did not start, the copy of a delivery failed, or the server stopped during the run.                  | none              |

A CI maps `passed` to a pass, `skipped` to a skip (exit 78), `failed` and
`timed-out` to a failure, and `cancelled` to a cancel. `error` is a fault of the
server and not of the lane, so it is safe to start the run again. On podman, an
exit code of 125, 126 or 127 can come from podman itself. The output then holds
the message of podman.

**Read the state.** `GET /products/<name>/runs/<id>` answers
`200 { "run": <run> }`, and `404` for an id that the product does not have.
`GET /products/<name>/runs` answers `200 { "runs": [<run>, ...] }`, the newest
first.

**Read the output.** `GET /products/<name>/runs/<id>/log?from=<offset>` answers
`200` with `text/plain; charset=utf-8`. The body is the output from the byte
offset `from`, at most 1 MB.

- The header `x-whelk-log-next` gives the offset for the next request.
- The header `x-whelk-run-state` gives the state of the run.
- The output holds stdout and stderr in one stream. The server writes a line
  when the line ends, or after 64 KB with no line break, so that it can mask a
  secret value whole.
- Start with `from=0`. Send the next request with `from` set to the
  value of `x-whelk-log-next`. Stop when the state is
  finished and the body is empty. The server reads the state before the bytes,
  so a finished state means that the output is complete.
- Wait 1 or 2 seconds before the next request when a body is empty.

**Get the artifacts.** `GET /products/<name>/runs/<id>/artifacts` answers
`200` with `application/x-tar` and a `content-length`. The body is the
`artifacts.tar` of a passed run. It answers `404` when the run kept no
artifacts. Read `artifacts_bytes` in the run object first.

**Cancel a run.** `POST /products/<name>/runs/<id>/cancel` answers
`202 { "run": <run> }`. A queued run becomes `cancelled` and never starts. For a
running run, the server stops the container, waits 10 seconds, and then kills
it. The state then becomes `cancelled`. A cancel of a finished run changes
nothing. Read the state until it is finished.

**Errors.** An error is `{ "error": "<what is wrong and what to do>" }`.

| Status | Cause                                                                                                                                                                                                                             |
| ------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `400`  | The body is not JSON or has a field that the server does not know. Or the lane, the repo, the commit or the command is not usable, the commit is not in the mirror repo, or the commit has no dockerfile at the path of the lane. |
| `401`  | The token is not the token of this product, or the product has no lane.                                                                                                                                                           |
| `404`  | The product has no run with this id, the run kept no artifacts, or the route does not exist.                                                                                                                                      |
| `429`  | 32 runs wait for a slot. Start the run again later.                                                                                                                                                                               |
| `503`  | This host cannot run containers, or the lane is a macOS lane and this server has no macOS runner. The error gives the reason.                                                                                                     |

## The lifecycle

1. `whelk server product add <file>` (or the Products section of /admin) sends the
   manifest. The server checks it, writes it to
   `<products root>/<name>/product.json`, and starts the service.
2. When the service exits, the server records the exit and starts the service
   again. The wait starts at 1 second and doubles to a maximum of 60 seconds. A
   run of 60 seconds or more sets the wait back to 1 second.
3. When Whelk Server starts, it starts each product that has a manifest.
4. When Whelk Server stops, it stops each product: `stop` with the timeout of the
   manifest, and then a kill. It also cancels each lane run.
5. `whelk server product rm <name>` stops the service, cancels its lane runs, and
   removes the manifest. The volumes, the secret store, the mirror repos and the
   LFS objects stay. To remove a volume, use the runtime:
   `podman volume rm whelk-<name>-<volume>` or
   `container volume delete whelk-<name>-<volume>`.

Whelk Server reads the output of the service and writes it to
`<products root>/<name>/service.log`, with mode 600. When a write takes the file
over 8 MB, the server moves it to `service.log.1` and starts a new file, also
while the service runs.
`whelk server product log <name>` shows the last 200 lines.

## HTTPS ingress

Whelk Server can serve a port of a product over HTTPS at a DNS name that you
control, for example `https://tracker.example.com:8443`. The server ends
TLS itself and sends each request to the loopback port of the product. It
streams the answer, so Server-Sent Events pass through. One name serves one
product port, and the product keeps its root path.

The certificate comes from Let's Encrypt through ACME. Point the DNS name at
this server first. Then pick one of two challenges:

| Challenge | Use it when                                             | What the server does                                                                               |
| --------- | ------------------------------------------------------- | -------------------------------------------------------------------------------------------------- |
| `http-01` | Port 80 of the name is public                           | It answers the challenge on `WHELK_SERVER_INGRESS_HTTP_PORT`. It sends other requests there to HTTPS. |
| `dns-01`  | The server is not public, such as a server on a tailnet | It writes a TXT record through the Cloudflare API, and removes it after the check.                 |

Each request to Let's Encrypt and to Cloudflare comes from this server. No
Whelk service is in the path.

For `http-01`, port 80 of the name must reach `WHELK_SERVER_INGRESS_HTTP_PORT`.
On Linux, a user that is not root cannot listen on a port below 1024. Forward
port 80 to a higher port, or set `net.ipv4.ip_unprivileged_port_start`. The
HTTPS port is 8443 by default for the same reason. Set
`WHELK_SERVER_INGRESS_PORT=443` when the server can listen on it.

For `dns-01`, make a Cloudflare API token with the permission Zone, DNS, Edit
for the zone of each name. Set it in `WHELK_SERVER_CLOUDFLARE_TOKEN`. It is a
secret setting: the server reads it at start, and no process that the server
starts gets it. The server never writes the token to a log.

To serve a product:

1. Set `WHELK_SERVER_ACME_CHALLENGE`, and for a test set
   `WHELK_SERVER_ACME_DIRECTORY=staging`. Restart the server.
2. Run `whelk server ingress add tracker.example.com tracker web`, or use
   the HTTPS ingress section of /admin. The product and its port must be on this
   server.
3. The server asks Let's Encrypt for the certificate. `whelk server ingress` shows
   the certificate, or the reason that there is none. The server tries again
   each hour.

A staging certificate is not trusted by a browser. Use it to prove the setup,
then set `WHELK_SERVER_ACME_DIRECTORY=production` and restart the server. At start,
the server does not use a certificate from a different directory, so it asks
the new directory for each name.

The HTTPS port and the `http-01` port listen on every address of the host.

The server keeps its ingress files in `<products root>/.ingress`, with mode 600
in a directory with mode 700:

- `routes.json`: each name and its product port;
- `account.json`: the ACME account and its private key;
- `certs/<name>.json`: the certificate chain, its private key and the time that
  it was issued.

The server renews a certificate when it is 30 days old. A Let's Encrypt
certificate is valid for 90 days, so a renewal has 60 days to succeed. The
server checks each hour. When you remove a name, the server deletes its
certificate.

## Settings

| Setting                                                                                                 | Meaning                                                                                         |
| ------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------- |
| `WHELK_ADMIN_ENABLED=1`                                                                                 | Turns on the `/admin` routes, which `whelk server product` uses.                                   |
| `WHELK_SERVER_CONTAINER_RUNTIME`                                                                           | The path of the runtime program.                                                                |
| `WHELK_PRODUCTS_ROOT`                                                                                   | Where the manifests and the logs are. The default is `~/.whelk/products`.                       |
| `WHELK_SERVER_ACME_CHALLENGE`                                                                              | `http-01` or `dns-01`. Unset turns HTTPS ingress off.                                           |
| `WHELK_SERVER_ACME_DIRECTORY`                                                                              | `production` (the default), `staging`, or the `https://` URL of a directory.                    |
| `WHELK_SERVER_ACME_EMAIL`                                                                                  | The address that Let's Encrypt writes to about a certificate.                                   |
| `WHELK_SERVER_CLOUDFLARE_TOKEN`                                                                            | The Cloudflare API token for `dns-01`. It is a secret.                                          |
| `WHELK_SERVER_INGRESS_PORT`                                                                                | The HTTPS port. The default is 8443.                                                            |
| `WHELK_SERVER_INGRESS_HTTP_PORT`                                                                           | The port for the `http-01` challenge. The default is 80.                                        |
| `WHELK_SERVER_BACKUP_PEER_URL`, `WHELK_SERVER_BACKUP_PEER_TOKEN`                                              | The paired Whelk Server that keeps a copy of each archive (see "Backups").                      |
| `WHELK_SERVER_BACKUP_S3_ENDPOINT`, `_BUCKET`, `_REGION`, `_PREFIX`, `_ACCESS_KEY_ID`, `_SECRET_ACCESS_KEY` | The S3-compatible bucket that keeps a copy of each archive.                                     |
| `WHELK_SERVER_RUNS_MAX`                                                                                    | The number of lane runs that run at one time, from 1 to 64. The default is 2.                   |
| `WHELK_SERVER_MACOS_IMAGE`                                                                                 | The name of the tart VM that is the golden image of the macOS runner. Unset turns the runner off. |
| `WHELK_SERVER_MACOS_TOOL`                                                                                  | The path of tart. The default is `/opt/homebrew/bin/tart`.                                      |
| `WHELK_SERVER_GIT`                                                                                         | The path of the git program for the mirror and for the checkout of a run. The default is `git`. |
| `WHELK_SERVER_MAIL_HOST`, `_PORT`, `_SECURITY`, `_USER`, `_PASSWORD`, `_RELAY_PORT`                        | The upstream SMTP server of the mail relay, and the port of the relay (see "The mail relay").   |

## Commands

```
whelk server product                  # the runtime and each product's state
whelk server product add <file>       # accept a manifest and start the service
whelk server product rm <name>        # stop it and remove the manifest
whelk server product log <name>       # the last 200 lines of its output
whelk server secret set <name> <NAME> # store a secret from stdin
whelk server secret rm <name> <NAME>  # remove a secret
whelk server ingress                  # each HTTPS name and its certificate
whelk server ingress add <name> <product> <port>
                                   # serve a product port at a name
whelk server ingress rm <name>        # stop serving it, delete its certificate
whelk server backup                   # the off-host targets and the paired servers
whelk server backup pair <source>     # let the server <source> keep its archives here
whelk server backup ls <name>         # the archives of a product and their copies
whelk server backup restore <name> <peer|s3>
                                   # fetch the archives from an off-host target
```
