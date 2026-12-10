# Dependency policy table

The policy is in `docs/agent-rules/code.md`. This is the table it points to: every dependency, its scope, and the reason to carry it.

### swift-markdown (=0.8.0)

- Scope: the app target.
- It is the CommonMark parser that Apple maintains.
- Whelk renders the parsed tree with its own SwiftUI code.
- The renderer never fetches a remote image.

### swift-nio-ssh (=0.14.1), swift-nio, swift-crypto

- Scope: WhelkSSH.
- These crates give SSH for pi.
- Tenet 7 applies: SSH cryptography is not a thing to write by hand, unlike SSE framing.
- The scope keeps them out of the dependency-light host tests of WhelkKit.

### OpenBSD `bcrypt_pbkdf` and Blowfish (vendored)

- Scope: WhelkSSH.
- This is the KDF that opens a passphrase-protected key.
- No package here ships it.
- The copy is unmodified, hashed in `PROVENANCE.md`, and attributed by hand.

### nix (=0.31.3)

- Scope: whelk-cli, unix targets only.
- It wraps the `getifaddrs` syscall, with the `net` feature.
- Install auto-detect reads the interface list to find the tailnet address
  (CGNAT 100.64.0.0/10) without the `tailscale` CLI, which a non-login SSH shell
  drops from PATH.
- nix owns the `unsafe` for the syscall, so this crate carries none.
- It is already in the workspace tree. This entry adds the `net` feature and the
  direct dependency.

### sha2 (=0.10.9)

- Scope: whelk-core.
- It gives SHA-256 for the shared-preset fingerprint.
- The fingerprint lets a recipient tell an edited persona from the original.

### rusty_paseto (=0.10.1)

- Scope: whelk-core.
- It gives PASETO v4.public for the two-tier seat chain.
- The root signs an org license. The license delegates a sub-key. The operator's own server signs a paid seat lease with that sub-key.
- The free roster uses the same format with the server's own device key. The server signs a roster lease with that key. A client checks the lease against the key it learned at pairing. No org license is in this path.
- Tenet 7 applies in its plainest case.
- The design page prefers this format to hand-framed JWS.
- A versioned token format with no `alg` field is not trivial framing.
- Alg confusion is the bug class that review keeps finding in the alternative.
- The crate sets `default-features = false` and takes `v4_public` and `serde_json`.
- So the crate takes no `v4_local`, no `batteries_included` and no second JSON stack.
- The manifest names `serde_json` because upstream `v4_public` does not pull it, and the crate does not compile without it.
- It signs with `ed25519-dalek`, which whelk-core already carries for the seal of the record.
- It pulls `ring` for `getrandom`.
- `ring` builds C and assembly code.
- `whelk-core` compiles into every client: the Apple static library, three Android ABIs, the Linux client, `libwhelk` and the terminal client.
- So the compiled cryptography of `ring` ships in every client, not only in the server. `tokio-rustls` already brought `ring` to the server.
- That build surface is the cost. Whelk accepts it for the versioned token format that tenet 7 asks for.
- `xtask lint-notices` marks `cc`, `shlex` and `find-msvc-tools` as build-only.
- `xtask lint-notices` attributes `ring` and `untrusted` as distributed.
- The pin is exact, for the same reason as `sha2`.
- Version 0.10.1 published 2026-08-29, past the 7-day minimum release age.

### ed25519-dalek (=2.2.0)

- Scope: whelk-core.
- It gives the seal of the record.
- A device signs the chain head, so an edited log is provable and not only suspected.
- Tenet 7 applies in its plainest case.
- The pin holds the 2.x line and not 3.0, for the same reason that `sha2` holds 0.10.
- Version 2.2.0 has been out since July 2025, with sixty-eight million downloads.
- Version 3.0.0 is six weeks old.
- `rand_core` is off, because the keystore of the client mints each key.
- This crate never generates a key.

### x25519-dalek (=2.0.1)

- Scope: whelk-core.
- It gives the key agreement of WireGuard.
- The private network uses it to derive a public key the same way `wg pubkey` does.
- Tenet 7 applies: key derivation is the class where a wrong answer passes its tests and ships.
- It comes from the same maintained family as `ed25519-dalek`.
- It uses the `curve25519-dalek` 4.1 that the lock already holds. So it adds a binding and not a second curve.
- `getrandom` is off, for the same reason that `rand_core` is off above.
- The keystore of the client mints the private key. It already holds the database key.
- This crate derives a public key from a private key. It generates neither.
- A test checks the derivation against an RFC 7748 vector. The vector was computed outside this repository, not by this crate.

### landlock, seccompiler and libc

- Scope: whelk-sandbox.
- These are kernel isolation primitives.
- Landlock controls the filesystem. seccomp-bpf controls egress and syscalls.
- A wrong filter is a silent sandbox escape.
- The crates build on Linux only. `libc` is `cfg(unix)`.

### libseccomp (0.4)

- Scope: whelk-sandbox, Linux only.
- seccompiler compiles a static BPF filter and has no user-notification action.
- A Work session must reach only the per-session egress proxy on loopback, or
  the whole of loopback for local_network. That needs a per-address decision,
  which only the seccomp user-notification listener can make.
- libseccomp is the reference implementation of seccomp and carries the
  notification API, including the id-valid recheck that closes the
  time-of-check gap. A wrong filter is a silent sandbox escape, so this class
  uses the maintained implementation, never a hand-rolled one (tenet 7).
- It links the system libseccomp through libseccomp-sys and pkg-config at
  build, and needs libseccomp at runtime. The system library is LGPL-2.1, and
  Whelk links it, so no copyleft obligation attaches to the Whelk source.

### agent-client-protocol (=1.2.0)

- Scope: whelk-acp and whelk-server.
- It is the official ACP SDK.
- One implementation of ACP makes every agent in the registry a Work backend.
- A versioned protocol with a capability handshake is not trivial framing.
- `whelk-acp` owns the mapping from the ACP `SessionUpdate` to the Whelk `SessionEvent`.
- `whelk-server` links both crates to drive the dsh harness as a server-side Work session.
- `acp.rs` names the `Client` and `Agent` roles of the SDK and its `ByteStreams` transport.
- Both crates pin the same exact version, so they resolve to one copy.
- The pin exists to share one version with `whelk-acp`. It does not track the newest release.

### tokio-util (0.7, `compat`)

- Scope: whelk-server.
- It bridges the tokio child pipes of the spawned dsh harness to the `ByteStreams` of the ACP SDK.
- `ByteStreams` uses the IO traits of `futures`.
- The tree already resolves this crate as a transitive dependency.
- So the manifest declares a crate that the binary already carries.
- `compat` is the only feature it adds.

### ignore (0.4.33) and regex (1)

- Scope: whelk-tools.
- They give the workspace walk and the line match behind the `grep` and `glob` tools.
- A Work session greps by regular expression, honors `.gitignore`, and skips `target/`.
- `ignore` is the walker of ripgrep. The author of `regex` wrote it.
- Gitignore semantics are hard: negation, anchoring, nested files and `.git/info/exclude`.
- A hand-written walker agrees with git in the tests and differs on a real repository.
- `regex` was already in the lock.
- `ignore` adds `globset`, `bstr`, `crossbeam-deque` and `crossbeam-epoch`.
- Each of those crates published more than 7 days before Whelk took it.
- Whelk uses only the matchers of `ignore`.
- `.gitignore` and hidden files prune the walk.
- The `glob` and `type` filters apply to each file after the walk. So a filter can never whitelist an ignored path.
- `git_global` is off, so the `~/.config/git/ignore` of the server never changes what a session sees.
- `parents` is off, so the walk reads no ignore file above the workspace.
- NOTICES attributes these crates under Whelk Server.
- `regex` also has the scope whelk-server. It runs the redaction rules over each tool result.
- The rules are in `whelk-server/src/redact.rs`. No maintained Rust crate ships a secret pattern set.
- The crates on crates.io that claim one are young, and each has one author. None has a history of upstream review.
- The maintained sets (gitleaks, Nosey Parker) are Go or YAML data with hundreds of rules. A vendored copy needs an upstream watch and a `PROVENANCE.md`.
- So the rules cover the formats that a person meets on a home server. A format with no rule goes to the model. `docs/server-api.md` states that limit.
- A regular expression that misses a key is the class of wrong answer that a person sees in the transcript. It is not a key derivation or a signature check, so tenet 7 does not apply.

### rmcp and tokio

- Scope: whelk-connectors.
- `rmcp` is the official MCP SDK.
- With it, a new badged connector is configuration and not code.
- The default features are off.
- The streamable HTTP transport is the variant without reqwest, so this crate supplies its own client.

### hyper, hyper-util, http-body-util and bytes

- Scope: whelk-connectors.
- They give the HTTP client behind the remote MCP transport.
- The client lives in this crate so its sockets stay inside the crate where `egress_guard` lives.
- The stack and the versions are the same as in Whelk Server.

### xtask: fancy-regex (=0.11.0), regex, serde_json, toml (=1.1.4), sha2 (=0.10.9), ed25519-dalek (=2.2.0), getrandom (=0.3.4) and base64 (=0.22.1)

- Scope: xtask (`xtask/`). It holds the gates and the generators that the `lint` lane and precheck run. No release ships it.
- `xtask/` is its own Cargo workspace with its own `Cargo.lock`. Each version in that lock is also in the root lock, so the gates take no crate that the product does not already take.
- `fancy-regex` reproduces the lookaround of the Python gates that the patterns came from. A pattern with no lookaround uses `regex`.
- `toml` reads `REUSE.toml`, `whelk-release.toml` and each `Cargo.toml`. `serde_json` reads and writes the JSON sources and outputs in their key order.
- `sha2` hashes the vendored files, the migration pins and the signing keys.
- `ed25519-dalek`, `getrandom` and `base64` make and use the offline Enterprise module key (tenet 7). `xtask module-key new` takes a 32-byte seed from the operating system's random source with `getrandom`. `xtask module-sign` signs with `ed25519-dalek`, the same crate and version that `whelk-core` pins. `base64` writes the URL-safe signature that section 5.13 of `docs/server-api.md` defines. No code in the repository does the cryptography itself.
- `tempfile` is a dev-dependency for the fixture trees of the tests.

### whelk-mock: tokio, hyper, hyper-util, http-body-util, tokio-stream, bytes, serde_json, regex and sha2

- Scope: whelk-mock (`mock-server/`). It is a test tool, and no release ships it.
- It is the mock inference server and the mock Whelk Server that the UI tests and the store captures run against.
- It takes the stack and the versions of Whelk Server, so it adds no crate to the lock.
- `regex` matches the routes and the plain-English triggers.
- `sha2` hashes the running binary for `/__fingerprint`, so a test run never uses a stale mock. It keeps the exact pin of whelk-core.
- `ureq` (`=3.4.0`) is a dev-dependency. The tests use it as the client.

### eval-harness: serde, serde_json, ureq (=3.4.0), regex, sha2 (=0.10.9), tempfile and url

- Scope: eval-harness (`eval-harness/`). It is the local-model eval harness, and no release ships it.
- It runs the coding run, the replay grader, the tracker, the real-work corpus and the replacement table. It talks to an OpenAI-compatible endpoint and to Whelk Server over HTTP.
- Every crate is already in the root lock, so it adds nothing new to the tree.
- `ureq` (`=3.4.0`) is the HTTP client. It holds the exact pin and stack of whelk-server-client.
- `serde` and `serde_json` read each report and write each report in the shape the Bun harness used, so an old report still reads.
- `regex` runs the grader patterns. `sha2` makes the config fingerprint. `tempfile` makes the clone of a workspace. `url` reads the host of an endpoint for the cloud-host check.

### futures and sse-stream

- Scope: whelk-connectors.
- The manifest names them because an implementation of `StreamableHttpClient` must name the types in its signatures.
- The pins match the versions that `rmcp` resolves, so no second copy enters the tree.

### openapiv3 (=2.2.0)

- Scope: whelk-connectors.
- It reads an OpenAPI 3.0 document in JSON into typed structs. Whelk Server then makes one connector tool from each operation.
- Without it, this repository would hold its own reader for a large format. A wrong read shows as a wrong tool, and the operator reviews each tool before it is on.
- It depends only on serde, serde_json and indexmap. The tree already has the three.
- It reads OpenAPI 3.0 only. The server refuses a YAML document, a Swagger 2.0 document and an OpenAPI 3.1 document, and the refusal tells the operator how to convert it.
- The pin is exact, so a new version needs a visible edit to the manifest.

### tokio-rustls (=0.26.4) and webpki-roots (=1.0.9)

- Scope: whelk-server.
- They give TLS for the cloud upstreams of the inference proxy.
- So Whelk Server holds the BYOK keys, and a device does not.
- The backend is `ring` and not `aws-lc-rs`, to avoid a C and assembly build.
- The bundled roots give the same answer on both platforms.

### ring (=0.17.14)

- Scope: whelk-server and whelk-core.
- In whelk-server, it gives random bytes and SHA-256.
- The tree already holds `ring` as the backend of `tokio-rustls`. So the manifest declares a crate that the binary already carries.
- The pin is exact.
- In whelk-core, it gives the AES-256-GCM and PBKDF2-HMAC-SHA256 of `envelope::open_sealed_sub_key`.
- That function is the one opener of the sealed org sub-key that the account delivers to the operator. The Enterprise module calls it.
- Tenet 7 names key derivation and AEAD as a class to take and not to write.
- The matching seal is `account/src/envelope.rs`, which uses RustCrypto `aes-gcm` and `pbkdf2`.
- `account/envelope.fixture.json` and a round trip in the account tests prove that the two sides agree on the format.
- In whelk-core (ADR-0084, ADR-0087), it gives the ChaCha20-Poly1305, HKDF-SHA256 and random numbers of the sync layer.
- The sync layer seals each segment under a key that the server never holds.
- The key moves between devices through a `SyncLink`.
- The `SyncLink` mints its own ephemeral X25519 secret.
- It commits the key of the joiner before the exchange, and it shows a six-digit code.
- `rusty_paseto` already brought `ring` into the tree of whelk-core. So the manifest names a crate that every client already carries.

### qrcode (=0.14.1)

- Scope: whelk-server, whelk-cli and whelk-core.
- It renders a `whelk://seat` invite as a QR code.
- The Server shows an SVG on its `/admin` page. The CLI prints a terminal QR code.
- In whelk-core, it is the one encoder behind `qr::qr_modules`.
- `qr::qr_modules` returns the module matrix over UniFFI.
- So every client draws the partner-grant QR code the same way, and no client carries its own QR library.
- A QR encoder with Reed-Solomon error correction is common functionality. Whelk takes it and does not write it again.
- The pin is exact, with `default-features = false`.
- Only the hub takes `svg`, so the `image` backend stays out.
- The CLI and the core take only the encoder. Each client renders the matrix in its own idiom.
- The crate has no transitive dependencies.

### instant-acme (=0.8.5)

- Scope: whelk-server.
- It is the ACME client behind HTTPS ingress.
- Whelk Server gets a Let's Encrypt certificate for each name that serves a product port, and renews it.
- It supports two challenges.
- HTTP-01 applies when the server has a public port 80.
- DNS-01 goes through the Cloudflare API, for a server that is on the tailnet only.
- Tenet 7 applies: an ACME client signs JWS requests with an account key.
- A wrong signature or key authorization passes its own tests and fails against the CA. So Whelk takes the client.
- It sets `default-features = false` and takes `ring` and `rcgen`.
- So there is no `aws-lc-rs` C build and no `hyper-rustls`.
- whelk-server gives it an `HttpClient` over the `tokio-rustls` and `hyper` that it already carries.
- `rcgen`, with `yasna` and `pem`, makes the key and the certificate request.
- The test suite also takes `rcgen` with `x509-parser` as a dev-dependency.
- An in-process fake CA signs the request, so no test reaches the internet. That half never ships.
- The pin is exact.
- Version 0.8.5 published 2026-02-24, past the 7-day minimum release age.

### aws-sigv4 (=1.6.0), aws-credential-types (=1.3.0) and aws-smithy-runtime-api (=1.18.0)

- Scope: whelk-server.
- `aws-sigv4` signs each request to the S3-compatible bucket that an operator names as a product backup target.
- The two off-host backup targets are a paired Whelk Server and an S3 bucket.
- Tenet 7 applies: SigV4 is an HMAC key-derivation chain over a canonical request.
- That is the class where a wrong answer passes its tests and ships. So Whelk takes the signer from the AWS SDK.
- It sets `default-features = false` and takes only `sign-http` and `http1`.
- So there is no SigV4a, no event stream and no `p256`.
- The manifest declares the other two crates only to name the credential and identity types that the signer takes.
- Both were already in the tree of the signer.
- The request goes out through the own hyper and `tokio-rustls` client of this crate. So no AWS HTTP stack enters.
- It brings `sha2 0.11` and `hmac 0.13` beside the `ring` that the rest of the server uses.
- The pins are exact.
- Version 1.6.0 published 2026-09-22.
- `aws-smithy-runtime-api` stays at 1.18.0 and `pin-utils` stays at 0.1.0.
- Their newest releases are inside the 7-day minimum release age.

### lettre (=0.11.23)

- Scope: whelk-server.
- It is the SMTP client of the mail relay.
- The relay takes mail from a product and forwards it through the SMTP server that the operator configures.
- Tenet 7 applies: the client does STARTTLS or implicit TLS and the SMTP authentication.
- A wrong TLS upgrade sends the password in cleartext and still passes a test. So Whelk takes the client.
- The relay itself only receives SMTP from a product on this host. It does no cryptography.
- It sets `default-features = false` and takes `smtp-transport`, `tokio1-rustls`, `ring` and `webpki-roots`.
- So there is no `native-tls`, no OpenSSL, no `aws-lc-rs` and no platform trust store.
- It uses the `rustls`, `ring` and `webpki-roots` that the server already carries.
- It brings `email_address`, and `url` and `idna` with the ICU4X crates.
- The pin is exact.
- Version 0.11.23 published 2026-08-03, past the 7-day minimum release age.

### web-push-native (=0.5.0) and p256 (=0.13.2)

- Scope: whelk-server.
- They are the cryptography of the push relay.
- The relay sends APNs and Web Push notifications for a product, with keys that the operator stores on the server.
- Tenet 7 applies: Web Push encrypts each payload (RFC 8291, aes128gcm), and APNs and VAPID each need an ES256 signature.
- A wrong encryption or signature passes its own tests and fails at the push service. So Whelk takes both.
- `web-push-native` encrypts the payload with `ece-native`, `aes-gcm` and `hkdf`.
- It sets `default-features = false`, so it takes no `jwt-simple`.
- `jwt-simple` would bring RSA, ML-DSA, Ed25519, secp256k1 and P-384 for one ES256 signature.
- `p256` signs the APNs provider token and the VAPID token. The relay only joins the base64url header, claims and signature.
- The `p256` pin is the version that `web-push-native` requires, so the tree has one copy.
- It takes `ecdsa` and `pem`. `pem` reads the `.p8` key from Apple.
- APNs needs HTTP/2. The manifest turns on the `http2` feature of the hyper that the server already carries. That brings `h2`.
- The pins are exact.
- Version 0.5.0 published 2026-07-26. Version 0.13.2 published 2023-04-15. Both are past the 7-day minimum release age.

### WireGuardKit (fork `getwhelk/wireguard-apple`, pinned to a revision)

- Scope: WhelkTunnel (Apple).
- It is the data plane of the private network on Apple.
- It runs inside a NetworkExtension packet tunnel.
- Tenet 7 applies: a userspace WireGuard is the class where a wrong answer passes its tests and ships. So Whelk takes the implementation.
- The fork exists because this toolchain cannot use upstream. There are two causes.
- First, `Package.swift` declares `swift-tools-version:5.3` and uses `.macOS(.v12)` and `.iOS(.v15)`. Those enum cases exist only from 5.5.
- Second, `WireGuardKitC.h` uses `u_int32_t` and `u_char` and does not include `<sys/types.h>`. A modern Clang module build refuses that.
- Each cause has a one-line fix.
- The last upstream commit is from 2023-02-15.
- A vendored copy would be 119 files and 18,803 lines.
- Duncan keeps the fork current with upstream by hand.
- It brings `wireguard-go`, which `scripts/build-wireguard-go.sh` builds with the Go toolchain.
- So the Apple lane must have the Go toolchain to build.

### com.wireguard.android:tunnel (1.0.20230706)

- Scope: android/app.
- It is the same data plane on Android, over `VpnService`.
- Whelk takes it for the same reason as WireGuardKit.
- It resolves cleanly on the `foss` channel.
- Its only Google coordinate is `com.google.guava:listenablefuture`.
- That is the empty stub that `xtask lint-no-google` already allows by name, with the reason beside it.
- The gate passes on the release classpath.

### JNA

- Scope: android/core.
- This is not a choice. The Kotlin backend of UniFFI generates code against JNA.
- The alternative is to write JNI by hand.
- JNA loads only `libwhelk_record.so`, which holds whelk-core.

### io.github.zxing-cpp:android (=3.1.1)

- Scope: android/app.
- It reads the QR code of a sync link from camera frames. It is Apache-2.0 and ships native libraries.
- Android has no QR reader in the platform. The other choices are ML Kit and the `com.google.zxing` Java decoder.
- ML Kit links Google code. `xtask lint-no-google` refuses `com.google.zxing` on the `foss` channel.
- Release 3.1.1 is from 2026-07-29. It is older than the 7 day minimum.
- The app uses only the `Bitmap` reader. The camera is the platform `camera2` API, so no CameraX runtime comes in.
- The AAR depends on `androidx.camera:camera-core`. That artifact declares `com.google.auto.value:auto-value-annotations`.
- It is a compile-time annotation jar with no runtime class. The app excludes it from the classpath.
- `xtask lint-no-google --classpath` passes on the `fossReleaseRuntimeClasspath`.
- The merged manifest adds the `CAMERA` permission. It asks only when a person presses the scan control.

### androidx (Compose, activity, lifecycle, navigation, datastore, work, window)

- Scope: android.
- It is the platform toolkit. It does for Kotlin what SwiftUI and Foundation do for Swift.
- The wake path depends on `work`.
- `window` (1.5.0, Jetpack WindowManager) is the only way that Android reports the posture and bounds of a fold.
- The tabletop layout of a foldable reads it.
- `window-core` is the half of the same release that holds the width size classes. `window` already carries it. The app declares it so that the list-detail layout can read the expanded breakpoint.
- iOS reads the same fold from the reserved division region of SwiftUI.
- The manifest removes two permissions that the merge adds.
- The manifest keeps `WAKE_LOCK`, documents it, and a CI step pins it.

### kotlinx.serialization and kotlinx.coroutines

- Scope: android.
- They are the first-party JSON and concurrency libraries of Kotlin.
- So a wire drift is a decode failure, not a null at runtime.

### gtk4 and libadwaita

- Scope: linux.
- They are the own toolkit of the Linux desktop. That is what native means there.
- Whelk refuses a shared cross-platform shell.
- Parity is about the record and the identity. It is never one widget tree.

### ashpd, gstreamer, gstreamer-app and gst-plugin-gtk4

- Scope: linux, target-gated to `cfg(target_os = "linux")`.
- They give the camera, which a photo attached in-session needs.
- On this desktop a camera is reached through the XDG desktop portal and PipeWire, never a device node the client opens. `ashpd` asks the portal and returns a PipeWire remote file descriptor. GStreamer renders that remote with `pipewiresrc` and a `gtk4paintablesink`, and encodes one frame to JPEG.
- PipeWire and the portal are Linux technologies with no macOS build. The client also builds on macOS for development, so the camera module is `#[cfg(target_os = "linux")]` and these crates are target-gated. The macOS build and the local Linux-client precheck lane never compile them.
- A range, not an exact pin: they are a toolkit capability, the same class as `gtk4` and `libadwaita` beside them, not a security boundary.

### rusqlite (`bundled-sqlcipher-vendored-openssl`)

- Scope: whelk-record.
- It gives encryption at rest for every Rust client and for the Apple and Android apps, which link `whelk-record`.
- It is vendored, because the build of a distribution is not a pin, and most distributions do not have SQLCipher.
- The manifest declares it once, in the one crate that opens the database.
- `linux/` also declared it until the record moved out.
- That gave two independent exact pins on the cryptography and two feature sets that could drift apart.

### secret-service

- Scope: whelk-record.
- It is the freedesktop credential store over D-Bus. It does the job of the Keychain.
- Its scope is `cfg(not(target_os = "macos"))`, because a Mac has no session bus.

### security-framework (=3.7.0) and security-framework-sys (=2.17.0)

- Scope: whelk-record.
- They give the Keychain, on the one platform that has one.
- The `release-tui-macos` lane ships a signed, notarized universal macOS binary.
- Before, this crate was Linux-only. So the binary built on macOS and failed at runtime.
- To reach Security.framework from Rust by hand is unsafe CoreFoundation FFI.
- It also needs manual retain and release around the key that encrypts the record.
- Tenet 7 says to take that class and not to write it.
- The pins are exact, and the scope is `cfg(target_os = "macos")`.
- It uses the same item shape as the Apple client: a generic password under the service `app.whelk.server-api-key`.
- It does not open the record of the Apple client.
- That app is sandboxed. Its file is under `~/Library/Containers/app.whelk.Whelk/Data/`, and its Keychain items carry the access group of the app.
- One record per device across the Mac app and the Rust clients needs an app group container and a shared access group.
- That is a decision, not a path.

### openssl (=0.10.81, `vendored`)

- Scope: whelk-record.
- It gives the AES-256-GCM and PBKDF2 of the record archive, in `seal.rs`.
- Tenet 7 applies: Whelk takes it and does not write it.
- It adds a binding and not a library.
- The `bundled-sqlcipher-vendored-openssl` feature of `rusqlite` already links OpenSSL for the encryption at rest of the whole record.
- It moved here from `linux`.
- So the Linux client and the terminal client share one implementation of the seal. They do not each declare the crate.

### icu_normalizer

- Scope: whelk-record.
- It gives NFC normalization of an archive passphrase, and nothing else.
- The lock already holds it through `idna` for `ureq`.
- So the manifest declares a crate that the binary already carries. It adds no normalization library.
- Its default features pull `utf16_iter` and `write16`. The narrower use of `idna` did not need them.
- The envelope normalizes the passphrase before it derives the key.
- The `str` type of Rust does not normalize, the same as the `String` type of Swift.
- Without normalization, a decomposed input source writes an archive that refuses the same words when the person types them again on the same machine.
- It moved here from `linux`, beside the seal it serves.

### webkit6

- Scope: linux.
- This is the one dependency here that is a security surface and not a capability.
- The choice is `webkit6`, sandboxed, with no network.
- An artifact is HTML that a model wrote, and GTK has no HTML renderer.
- The Apple client keeps a `WKWebView` behind a representable for the same reason.
- The sandbox is the condition for this dependency.
- The content-filter layer of WebKit blocks every load.
- The rule comes from `whelk_core::artifact::artifact_block_rules`, because `WebKitUserContentFilterStore` and `WKContentRuleList` take the same JSON.
- It brings `javascriptcore6`, `soup3` and their `-sys` crates. All are MIT, and all are attributed.
- It is also the reason that `linux/` does not build on macOS.
- WebKitGTK has no Homebrew bottle. Its formula depends on `systemd`, `mesa`, `libdrm` and `wayland`.
- So the Ubuntu CI job is the compiler of this module.
- The crate takes it through a `webkit` cargo feature that is on by default. Every shipped build takes it.
- When `webkitgtk-6.0` is absent, `precheck.sh` drops the default feature.
- It still builds, tests and lints the rest of the crate. So a Mac loses this one module, not the whole client.

### libtiff (=4.7.0, Debian 4.7.0-3+deb13u3 patches) and the cairo script interpreter (=1.18.4), built for the image

- Scope: the Linux AppImage.
- release-linux builds them with `scripts/build-appimage-libs.sh`.
- `linux/packaging/appimage-libs.pin` pins the sources by SHA-256.
- So the AppImage carries no library that is only GPL.
- GTK 4 links libtiff and the cairo script interpreter.
- The Debian builds of those link libjbig and liblzo2. Both are GPL-2.0 or later, with no lesser license.
- The build of libtiff omits JBIG and keeps the Debian security patch series.
- The build of cairo omits LZO.
- The build stops if a soname, a versioned symbol or a linked library differs from Debian, other than the GPL-only one.
- The sources come from download.osgeo.org, snapshot.debian.org and cairographics.org, at build time only.
- The pin does not follow the Debian security updates by itself.
- So a newer Debian tiff fix needs a pin move.

### zbus and tokio

- Scope: linux.
- They give the tray, over D-Bus.
- GTK4 removed `GtkStatusIcon`. A status icon is now an object that a process exports on the session bus.
- Both were already in the lock, through the `secret-service` of `whelk-record`.
- The crate takes them with `default-features = false` and the `tokio` feature.
- So the `async-io` stack that the defaults pull stays out, and no second async runtime enters the tree.
- The lockfile gains two lines. Those lines are this crate naming the two crates directly.
- Whelk refused `ksni`. It wraps `zbus` and adds a layer for convenience, not for capability.

### ureq

- Scope: whelk-server-client, linux, whelk-cli and whelk-tui.
- It does one blocking streaming POST.
- GTK owns the main loop, so an async runtime would be a second scheduler.
- A one-shot command has no loop to protect, and it gains nothing from a runtime either.
- So both Rust binaries take the same blocking client.
- Every manifest that declares it uses the same exact pin (`=3.4.0`).
- So a turn sent from a terminal, from the TUI and from the window behaves the same.
- `whelk-server-client` holds the server half for a client that streams a session.
- The GTK client and the terminal client both link it. So one implementation talks to Whelk Server.
- The `hub.rs` of the CLI is a different surface.
- It is a small JSON `get`, `post` and `delete` client over the operator routes. It holds no session and streams nothing.
- The question of whether to fold the two together has no answer yet.
- The SSE framing and the stream mapping stay in whelk-core.

### minisign-verify (=0.2.5)

- Scope: whelk-cli.
- It verifies the minisign signature over the digest of a hub download before `whelk server update` installs it.
- Tenet 7 applies. The binary installs itself as a service and runs.
- For that class, a wrong provenance check passes its tests and ships.
- So Whelk takes the verifier and does not write it.
- Frank Denis, the author of minisign, wrote this crate.
- It only verifies. It is pure Rust and has no transitive dependencies.
- whelk-cli embeds the public half of the signing key.
- A test binds that key to `scripts/manifest-signing-key.json`, the pin that `publish-to-r2.sh` already signs against.
- So the client of the operator and the publisher share one key.
- The pin is exact.
- Version 0.2.5 published 2026-03-03, well past the 7-day minimum release age.
- NOTICES attributes it under "The bundled terminal binary".
- It ships only in the `whelk` binary that the Mac app carries at `Contents/Helpers/whelk`, and in the Linux AppImage at `usr/bin/whelk-tui`.

### whisper-rs (=0.16.0) and cpal (=0.18.2)

- Scope: whelk-speech (linux, whelk-tui).
- They give on-device speech to text for the two Rust desktop clients (ADR-0059).
- `whisper-rs` runs whisper.cpp, which it compiles in.
- `cpal` captures the microphone.
- They are deliberately not in whelk-core, which compiles into every client.
- Apple and Android use the recognizer of the operating system. So a heavy C++ engine must not enter the shared core.
- The person brings the model (`WHELK_WHISPER_MODEL`).
- Whelk bundles no speech model and downloads none. Whelk still ships no model inside any binary.
- The pins are exact.
- The whisper lane must have `cmake` to build, the same way the Apple lane must have the Go toolchain for WireGuardKit.
- The root `.cargo/config.toml` sets `CMAKE_POLICY_VERSION_MINIMUM`, so whisper.cpp builds under cmake 4.
- NOTICES attributes them under "The bundled terminal binary".
- `xtask lint-voice` holds these clients to on-device recognition.

### llama.cpp `llama-server` (tag `b12969`, source built, pinned by SHA-256)

- Scope: the whelk-server artifacts.
- It is the engine that Whelk Server carries (ADR-0144).
- It is MIT and one native binary.
- It runs GGUF on CPU, Metal and Vulkan.
- It speaks the OpenAI-compatible API that the engines Whelk Server launched before already spoke.
- mlx-lm runs only on Apple and needs Python.
- vLLM needs a CUDA GPU and Python.
- So neither fits as the one bundled engine.
- The release lanes build it from source. They do not take the release binaries of llama.cpp.
- Those binaries are unsigned.
- Their asset names and backend sets change from build to build.
- They are built on a newer glibc than the floor that `whelk-server/README.md` holds.
- A pinned tag and a SHA-256 of the tarball give the provenance. The lanes choose the backends.
- `whelk-server/llama-cpp.pin` is the one place that holds the version.
- `scripts/build-llama-server.sh` refuses a source that does not hash to the pin.
- `xtask lint-notices` refuses a NOTICES.md that does not name it.
- On Linux, one build serves the binaries and the image.
- The Linux build has CPU support, with every ggml CPU variant chosen at run time.
- It also has Vulkan, which loads only where the host has a Vulkan loader.
- libstdc++ (from GCC 11) is static, and OpenMP is off.
- So a bare host at the glibc 2.34 floor still starts it.
- The Linux build compiles with the `clang-19` of Debian 12.
- `gcc-12` cannot target the newest Arm variants.
- The libstdc++ of GCC 12 needs glibc 2.36 or a GCC 12 runtime.
- It compiles against the Khronos Vulkan-Headers `vulkan-sdk-1.4.363.0`, which the same file pins.
- The headers of Debian 12 are too old.
- On macOS, the build is universal, and it is signed and notarized with `whelk-server`.
- It uses Metal on Apple silicon, and CPU with AVX2 on Intel.
- There is no CUDA, no ROCm, and no GPU in the container. The container runs it on the CPU.
- The web UI is off.
- No build step fetches anything other than the two pinned tarballs.
- 7-day rule: `b12969` published 2026-12-03, and the headers tag published 2026-09-18. The maintainer waived the rule for `b12969` on 2026-12-06, because it is the first build that loads Qwen4.
- To move the version, change the pin and the tag in NOTICES.md in one change.
- Then prove `scripts/build-llama-server.sh linux` in the engine stage of the Dockerfile, and `macos` on a Mac.
- Then let the scheduled release lanes build it.

### ratatui and crossterm

- Scope: whelk-tui.
- They are the own toolkit of the terminal. That is what native means there.
- `ratatui` draws.
- `crossterm` owns raw mode, the alternate screen and the event stream.
- Whelk refuses a shared cross-platform shell, for the same reason as on Linux.
- Parity is about the record and the identity. It is never one widget tree.
- The manifest declares `crossterm` directly, although `ratatui` re-exports it, because the event loop names its types.
- The pin of `ratatui` is exact at `=0.30.2`, for its `unstable-rendered-line-info` feature.
- That feature tells the transcript how far it can scroll.
- The pane wraps text. So the answer is the number of rows that the widget draws, not the number of lines that it holds.
- An unstable feature is outside the semver promise, and a patch release can withdraw it.
- A caret range would let `cargo update` drop the feature with no manifest edit to review.
- The alternative was to write word wrapping again, which would drift from what `ratatui` draws.

### worker (=0.8.7), wasm-bindgen (=0.2.129) and wasm-bindgen-futures (=0.4.79)

- Scope: the Workers in `demo/`, `relay/` and `account/`. No app and no Whelk Server carries them.
- `worker` is workers-rs, the Rust binding that Cloudflare maintains for the Workers runtime.
- It gives the fetch entry point, the request and the response, and the bindings: KV, Durable Objects, the rate limiter and `send_email`.
- `wasm-bindgen` is a direct dependency because the `#[durable_object]` macro names it.
- `wasm-bindgen-futures` runs the scripted turn of the demo session in the background, the same as a promise that nothing awaits.
- The build tool is `worker-build` 0.8.7. The `setup-workers` action in `.github/actions/` and the `build` command of each `wrangler.jsonc` pin it.
- `worker-build` downloads `wasm-opt` and `esbuild` at build time. Its own release pins both.
- The pins are exact. The workers-rs line moves fast, so an update is a visible edit.

### serde_json (=1.0.151, `preserve_order`), getrandom (=0.2.17, `js`) and futures-channel, futures-util, futures-executor (=0.3.34)

- Scope: the Workers in `demo/`, `relay/` and `account/`.
- `preserve_order` keeps the key order of each JSON body. The order is the same as the JavaScript Workers wrote, so a body does not change.
- `getrandom` with `js` reads `crypto.getRandomValues` of the Workers runtime. Each random id, key seed, salt and nonce comes from it.
- The futures channels carry the demo session events to each open stream. `futures-executor` runs the async tests on the host and does not ship.

### The wake relay Worker: p256 (=0.13.2), sha2 (=0.10.9), subtle (=2.6.1) and base64 (=0.22.1)

- Scope: `relay/`. The Worker held these in Web Crypto at an earlier time.
- `p256` with `ecdsa` and `pkcs8` signs the APNs provider token (ES256). Tenet 7 puts a signature in the class to take, not to write.
- It is the version that Whelk Server already pins, so the two relays sign with one implementation.
- It takes no `pem`. The relay strips the PEM armor itself, as the JavaScript Worker did, so a `.p8` secret that the old Worker read still reads.
- `sha2` hashes the bearer for the per-token rate counter, and hashes the two bearers before the compare.
- `subtle` compares the two hashes in constant time. A compare of two hashes of one length reveals no length.
- `base64` decodes the key and encodes the token. The pins are exact.

### The account Worker: aes-gcm (=0.10.3), pbkdf2 (=0.12.2), hmac (=0.12.1), sha2 (=0.10.9), subtle (=2.6.1), ed25519-dalek (=2.2.0, `pkcs8`) and base64 (=0.22.1)

- Scope: `account/`. The Worker held these in Web Crypto at an earlier time.
- `aes-gcm` and `pbkdf2` seal the org sub-key for the buyer and wrap it at rest. Tenet 7 puts key derivation and AEAD in the class to take, not to write.
- The 0.10 and 0.12 lines, not 0.11 and 0.13: the older lines have years of use, and the newer ones are months old. AES-GCM and PBKDF2 are not a place to be early.
- `account/envelope.fixture.json` proves the seal against the opener in whelk-core in both directions. The Rust seal writes the fixture byte for byte from its salt and iv, and a test opens a fresh seal with `whelk_core::envelope::open_sealed_sub_key`.
- The Worker does not take its format constants from whelk-core, because whelk-core carries `ring` and does not build for wasm32. A test asserts that the two sets of constants are equal.
- `hmac` and `sha2` check the Stripe webhook signature. `subtle` compares the hex digests in constant time.
- `ed25519-dalek` signs the PASETO v4.public org license, at the pin of whelk-core. The crate writes the pre-authentication encoding, which is a length prefix and not a primitive.
- `rusty_paseto` is not in the Worker, because it always carries `ring`, and `ring` does not build for wasm32 without a C toolchain for that target. A dev-dependency test runs the `rusty_paseto` verifier of whelk-core on each license the Worker mints, and the whelk-core fixture token is signed here byte for byte.
- whelk-core and `rusty_paseto` are dev-dependencies only. They prove the two cross-language fixtures and do not ship.
- The pins are exact.

### Nothing (`bun:ffi`)

- Scope: libwhelk/js.
- This entry names an absence, the same as the entry for libwhelk/python.
- The FFI of Bun is built in, so the JS binding installs with nothing.
- An earlier assessment refused `koffi` because it was believed to carry an npm `install` script that builds a native module.
- That belief was wrong.
- `koffi` 3.x resolves a prebuilt binary through an optional dependency.
- So a clean install with `ignore-scripts=true` needs nothing to run.
- `napi-rs` would bypass this ABI and bind `whelk-core` directly.
- That would be a second public surface over the core, not a consumer of the one that exists.
- Node takes `koffi`, in `libwhelk/node`. See the next entry.
- Bun keeps this binding, because it works today with nothing declared.
- To remove it for Node would trade a clean path for a shared one.

### koffi (=3.1.4)

- Scope: libwhelk/node.
- This is the one binding that declares a dependency.
- Node has no stable FFI.
- Whelk refused `napi-rs`, because it bypasses this ABI to bind `whelk-core` directly.
- That would be a second public surface over the core, not a consumer of the one that exists.
- Whelk refused a native addon of its own.
- That is the build matrix per platform and per ABI that `libwhelk` exists to avoid.
- `koffi` means the user needs no compiler, and it gives prebuilt binaries per platform.
- It has two costs.
- First, it breaks the zero-dependency line that the Python and Bun bindings hold.
- Second, it was filed in the belief that it runs an npm install script.
- That belief was wrong. `koffi` 3.x ships its prebuilt binary through an optional `@koromix/koffi-<platform>-<arch>` dependency.
- So a clean install with `ignore-scripts=true` needs nothing to run.
- `ignore-scripts=false` appears nowhere in this repository.
- The pin is exact at `=3.1.4`, because 3.1.5 published 2026-08-13, inside the 7-day minimum release age.

### Nothing (`ctypes`)

- Scope: libwhelk/python.
- This entry names an absence, because the absence is the decision.
- The Python binding is `ctypes` over the C ABI.
- `ctypes` is in the standard library.
- So the package installs with no dependency and no compiled wheel.
- PyO3, cffi and maturin each add a build toolchain to reach the same six symbols.
- A test loads the real library. So the test covers the boundary, not a mock of it.

### Brain image: Graphiti MCP and FalkorDB (product container, digest-pinned)

- Scope: whelk-server.
- It is the shared brain (ADR-0140).
- It holds the Graphiti MCP server and FalkorDB.
- Whelk Server runs it as one supervised product container, or reaches it at an operator endpoint (`WHELK_SERVER_BRAIN_URL`).
- The Whelk Server binary never links it.
- So Python and the graph database stay out of the binary and out of the Apache-2.0 code.
- Grazier Ventures LLC builds the image in a separate repository and pins it by digest.
- Its model calls go only to the own Whelk Server of the operator, through `reach_server`, with no hosted API.
- FalkorDB is SSPLv1.
- To ship the image distributes FalkorDB. So NOTICES names it, and Whelk offers its source.
- Whelk does not offer FalkorDB as a service. So section 13 of the SSPL does not apply.
- Graphiti is Apache-2.0.

### tart (operator-installed, 2.40.1 or later)

- Scope: whelk-server, the macOS runner.
- Whelk Server drives tart to clone, start, run in, stop and delete a macOS VM for each macOS lane run.
- tart is the maintained command line of Cirrus Labs for Apple's Virtualization.framework, and the guest agent that `tart exec` uses.
- Whelk does not write a hypervisor or a guest agent. A VM is an isolation boundary, so tenet 7 applies.
- The operator installs tart, the same way as podman and Apple container. Whelk Server does not ship, link or download it.
- tart has the Functional Source License 1.1 (FSL-1.1-ALv2). Each release becomes Apache-2.0 two years after it ships.
- FSL permits internal use. It refuses a competing use: a commercial product or service that substitutes for tart.
- The operator runs tart for its own CI on its own Mac. That is internal use.
- NOTICES does not name it, because no Whelk artifact carries it.
- The maintainer accepted tart on 2026-10-10. Whelk does not ship, resell or host tart. The runner is one capability of the server that the operator runs.
- A hosted macOS CI that Whelk sells could be a competing use. Read the license again before such a product exists.

### ktlint (build-time)

- Scope: android.
- It makes formatting and import hygiene mechanical, so review by eye does not have to hold them.
- Nothing from it ships in the APK.

### androidx.benchmark:benchmark-macro-junit4 (=1.5.0, test-only)

- Scope: `android/macrobenchmark`, a `com.android.test` module. Nothing from it ships in the APK.
- It measures launch, the time to open a long conversation, and the frame time while a reply streams.
- It is the platform tool for this measurement. It reads the `android.os.Trace` sections of the app from a Perfetto trace.
- It brings UI Automator and the AndroidX test runner. The app already uses the runner for its instrumented tests.
- Version 1.5.0 is older than the 7-day minimum release age.
- `xtask lint-no-google` finds no Google code on the classpath of the module.
