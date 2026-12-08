# Third-party software notices

Whelk includes software written by other people. This file names it, says which
license covers it, and reproduces what those licenses require.

Obligations do not depend on how Whelk itself is licensed. A license that asks
for attribution asks for it either way.

**What is distributed, and where.** These artifacts do not carry the same
dependencies, and a single flat list would attribute the hub's to the phone.

| artifact                               | what it contains                                                                                                                                                                                                                                                                   |
| -------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| The apps (iOS, iPadOS, macOS, Android) | The Swift set below, `whelk-record` with `whelk-core` and their Rust sets, the Android set on Android only, and the Fraunces and Inter faces.                                                                                                                                      |
| The Linux client                       | Its own Rust set, `whelk-core`, and the Fraunces and Inter faces, which it carries in the binary rather than beside it. The AppImage also bundles GTK4, libadwaita, WebKitGTK and the distribution libraries beneath them, which "The libraries in the AppImage" names one by one. |
| The bundled terminal binary            | `whelk-cli`'s Rust set. Rides inside the Mac app at `Contents/Helpers/whelk` and the Linux AppImage at `usr/bin/whelk-tui`, and on no other artifact. Not on iOS, iPadOS or Android.                                                                                               |
| Whelk Server                           | Its own Rust set. Published as a container image and signed binaries, separately, and not part of any app.                                                                                                                                                                         |
| The brain image                        | The org brain product (`docs/brain.md`): the Graphiti MCP server, FalkorDB and commonplace. Published as its own container image, and not part of Whelk Server's binary.                                                                                                           |
| getwhelk.com                           | The Fraunces and Inter web faces. No code.                                                                                                                                                                                                                                         |
| account.getwhelk.com                   | Two Fraunces faces and two Inter faces, imported from `site/fonts/` and inlined into the Worker. No code.                                                                                                                                                                          |

Full license texts are in `legal/licenses/`. Where a license is named below
without its text beside it, the text is in that directory.

---

## The apps

### Apache License 2.0

Each of these is used unmodified. Section 4(a) of the license asks that a copy
of the license travel with the work: it is `legal/licenses/Apache-2.0.txt`.

- **swift-nio** — Copyright 2017, 2018 The SwiftNIO Project
- **swift-nio-ssh** — Copyright the SwiftNIO project authors
- **swift-crypto** — Copyright 2019 The SwiftCrypto Project
- **swift-asn1** — Copyright 2022 The SwiftASN1 Project
- **swift-atomics** — Copyright Apple Inc. and the Swift project authors
- **swift-collections** — Copyright Apple Inc. and the Swift project authors
- **swift-system** — Copyright Apple Inc. and the Swift project authors
- **swift-markdown** — Copyright (c) 2021 Apple Inc. and the Swift project authors

#### Required NOTICE reproductions

Section 4(d) asks that where a work carries a NOTICE file, its contents are
reproduced. Four of the above do. Their notices name further work inside them,
and that nesting is why this section exists rather than a single line.

**swift-nio** contains derivations of, or files from: Netty
(https://netty.io), NodeJS's llhttp, `cpp_magic.h` from Thomas Nixon and
Jonathan Heathcote's uSHET, and `sha1.c` and `sha1.h` from FreeBSD, Copyright
(C) 1995, 1996, 1997 and 1998 WIDE Project. The full notice, which runs to 106
lines and lists each with its license and origin, is reproduced in
`legal/licenses/NOTICE-swift-nio.txt`.

**swift-crypto** contains test vectors from Google's wycheproof project and a
derivation of files from SwiftNIO. Reproduced in
`legal/licenses/NOTICE-swift-crypto.txt`.

**swift-asn1** contains derivations of scripts from SwiftNIO and from Swift
OpenAPI Generator. Reproduced in `legal/licenses/NOTICE-swift-asn1.txt`.

**swift-markdown** contains Swift Argument Parser and a derivation of the
cmark-gfm project, under BSD-2-Clause. Reproduced in
`legal/licenses/NOTICE-swift-markdown.txt`.

### MIT

Text in `legal/licenses/MIT.txt`.

- **WireGuardKit** — Copyright (c) 2018-2023 WireGuard LLC, MIT. Text in
  `legal/licenses/MIT-wireguard-apple.txt`.

  The private network's data plane on Apple, embedded in a NetworkExtension
  packet tunnel, and the `wireguard-go` bridge beneath it. Tenet 7 says this
  class is taken rather than written.

  Whelk builds `getwhelk/wireguard-apple`, branch `whelk-toolchain`, pinned to
  an immutable revision, because upstream cannot
  be consumed by this toolchain: its `Package.swift` declares
  `swift-tools-version:5.3` while using platform enum cases that only exist from
  5.5, and `WireGuardKitC.h` uses BSD types without including `<sys/types.h>`,
  which a modern Clang module build refuses. The fork changes those two lines
  and touches nothing else.

### BSD-3-Clause

- **SQLCipher**, which `whelk-record` builds through `rusqlite` with
  `bundled-sqlcipher-vendored-openssl` — Copyright (c) 2025 ZETETIC LLC,
  all rights reserved. Text in
  `legal/licenses/BSD-3-Clause-SQLCipher.txt`, reproduced in full as the license
  requires.

  SQLCipher is also why the apps declare encryption to the App Store and why an
  export self-classification is required. That is a filing rather than a notice.
  **The declaration says `false`, and that is a decision rather than an
  oversight.** Duncan's call: the export-compliance work is stopped and the
  declaration answers no until Whelk is BIS-certified. While that filing is
  open, declaring `true` makes App Store Connect refuse the upload outright,
  which is what it did when the value was set on 2026-08-06 and reverted the
  next day. The refusal is about the missing export documentation behind the
  answer, so it stops being true once the classification is in.

  This file remains the description of what the binary actually contains. Whether
  the store declaration is the right answer for that content is a question for
  counsel and for the BIS classification.

  The declaration is `ITSAppUsesNonExemptEncryption` in `project.yml`,
  which the generated `Whelk/Info.plist` follows. The annual self-classification
  report to BIS is Duncan's. Scriptorium tracks it as WBZ-46 in the
  `whelk-bizops` project, "File the annual encryption self-classification
  report with BIS", due 1 February.

  The vendored OpenBSD `bcrypt_pbkdf` and Blowfish below are the second reason.
  Both are third-party cryptographic source compiled into the binary, so the
  declaration would be `true` even without SQLCipher.

- **Blowfish** — Copyright 1997 Niels Provos, all rights reserved.
  Implementation advice by David Mazieres. Text in
  `legal/licenses/BSD-3-Clause-Blowfish.txt`, reproduced in full as clause 2
  requires for a binary distribution.

  **Vendored, not declared.** `blowfish.c` and `private/blf.h` are unmodified
  copies from openssh-portable, committed under
  `WhelkSSH/Sources/CBCryptPBKDF`. That directory's `PROVENANCE.md` carries the
  upstream revision and a SHA-256 for each file.

- **ed25519-dalek** — Copyright (c) 2017-2019 isis agora lovecruft, all rights
  reserved. Text in `legal/licenses/BSD-3-Clause-ed25519-dalek.txt`, reproduced
  in full as clause 2 requires for a binary distribution.

  This is the signature behind the record's seal: a device signs the chain head,
  so an edited log is provable rather than suspected. Tenet 7 says to take the
  maintained implementation rather than write one, and this is the plainest case
  the tenet has.

- **x25519-dalek** — Copyright (c) 2017-2021 isis agora lovecruft and (c)
  2019-2021 DebugSteven, all rights reserved. Text in
  `legal/licenses/BSD-3-Clause-x25519-dalek.txt`, reproduced in full for the
  same reason.

  This is the key agreement the private network is built on: a device derives
  the public key it publishes from the private key its own keystore minted.
  Tenet 7 puts key derivation in the class where a wrong answer passes its tests
  and ships, so the implementation is taken rather than written, from the family
  the seal already uses.

- **curve25519-dalek**, and **curve25519-dalek-derive** beneath it — Copyright
  (c) 2016-2021 isis agora lovecruft and Henry de Valence, all rights reserved.
  Text in `legal/licenses/BSD-3-Clause-curve25519-dalek.txt`, reproduced in full
  for the same reason. It is the field arithmetic `ed25519-dalek` is built on
  and is not reached directly.

### ISC

- **bcrypt_pbkdf** — Copyright (c) 2013 Ted Unangst. Text in
  `legal/licenses/ISC-bcrypt_pbkdf.txt`, reproduced in full: the license asks
  for the notice to appear in all copies, and a shipped binary is a copy.

  **Vendored, not declared.** `bcrypt_pbkdf.c` is an unmodified copy from
  openssh-portable, committed under `WhelkSSH/Sources/CBCryptPBKDF` beside
  Blowfish, and pinned by the same `PROVENANCE.md`.

  Both of these are the reason `xtask lint-notices` reads vendored source as well
  as the manifests. A committed directory of third-party C appears in no
  lockfile, so the gate that exists to stop an unattributed dependency shipping
  could not see the first one that arrived this way.

### BSD-2-Clause

- **swift-cmark** — Copyright (c) 2014 John MacFarlane. Text in
  `legal/licenses/BSD-2-Clause.txt`. Reached through swift-markdown.

### Mozilla Public License 2.0

- **uniffi**, and its `uniffi_core`, `uniffi_macros`, `uniffi_meta`,
  `uniffi_pipeline` and `uniffi_internal_macros` crates — Copyright Mozilla.

  MPL-2.0 is **file-level copyleft**: a modified MPL-covered file must be made
  available under the MPL, and combining MPL files with other code does not
  place that other code under the MPL.

  **Whelk modifies no UniFFI file.** The crates are consumed as published. The
  Kotlin and Swift bindings in this repository are the tool's output, generated
  from Whelk's own interface, and are not derived from MPL-covered source.
  Mozilla's own guidance treats generator output that way. **This position needs
  counsel's confirmation and has not had it.**

  Text in `legal/licenses/MPL-2.0.txt`.

  **Where that text came from, because it is worth checking.** `uniffi` 0.32.2
  declares `license = "MPL-2.0"` and ships **no license file at all** in the
  published crate, so there was nothing to copy from the dependency itself. The
  first committed text was a verbatim MPL-2.0 taken from another vendored copy
  on the build machine, checked by reading for all ten sections and both
  exhibits.

  **Diff it against `https://www.mozilla.org/media/MPL/2.0/index.txt`; do not
  read it.** The committed file is Mozilla's text byte for byte. A license text
  is the one file where "looks right" is not the standard: reading it for all
  ten sections returns "looks right" over a trailing space in section 1.7 and an
  Exhibit A giving the notice URL as `http` where upstream gives `https`.

### MIT or Apache-2.0, at the recipient's option

The Rust crates that `whelk-core` links, beyond those named above. Each is dual
licensed and **Whelk takes the Apache-2.0 arm**, so the Apache text above
applies. Recording the election is the point: an unrecorded choice leaves both
sets of obligations arguably attached.

anyhow, bitflags, block-buffer, camino, cargo-platform, cargo_metadata, cfg-if,
cpufeatures, crypto-common, digest, equivalent, errno, fastrand, fs-err,
generic-array, getrandom, hashbrown, heck, indexmap, itoa, libc, memchr,
once_cell, proc-macro2, quote, rustix, semver, serde, serde_core, serde_derive,
serde_json, serde_spanned, sha2, siphasher, static_assertions, syn, tempfile,
thiserror, thiserror-impl, toml, toml_datetime, toml_parser, toml_writer,
typenum, unicode-ident, winnow, zmij, bytes, base64ct, const-oid, der, ed25519,
fiat-crypto, pkcs8, rand_core, rustc_version, spki, rusty_paseto, qrcode, ring,
untrusted, iso8601, time-macros, zeroize_derive, zeroize.

Three carry an extra term worth naming rather than folding into the list:

- **rustix**, and **linux-raw-sys** beneath it, are offered under Apache-2.0
  with the LLVM exception, Apache-2.0, or MIT. The plain Apache-2.0 arm is
  taken, so the exception does not apply and no extra text is owed.

  **`linux-raw-sys` was filed under the hub alone**, and it belongs here too:
  it is `rustix`'s Linux backend and Android is a Linux target, so the apps
  carry it. It had been excluded as build-only, on a list derived on macOS
  where it is reached only by the binding generator. `covered()` does not read
  headings, so nothing disagreed; a reader doing a vendor review does, and this
  file was telling them the apps ship `rustix` and not its backend.

- **unicode-ident** is MIT or Apache-2.0 **and** Unicode-3.0, because it embeds
  Unicode character data. The Unicode-3.0 terms apply to that data in addition
  to the arm chosen.
- **memchr** is Unlicense or MIT. The MIT arm is taken.

### The record, through whelk-record

`whelk-record` holds the encrypted record of each app. It links these crates
beyond the `whelk-core` set above.

- **OpenSSL** — built from vendored source by `openssl-src` and linked
  statically, the same as on Linux. SQLCipher uses it for the encryption at
  rest, and the record archive uses it for its seal. Apache-2.0; text in
  `legal/licenses/Apache-2.0.txt`.
- Apache-2.0: **openssl**.
- MIT: **libsqlite3-sys**, **openssl-sys**, **rusqlite**, **synstructure**.
  Text in `legal/licenses/MIT.txt`.
- MIT or Apache-2.0, Apache arm taken: **displaydoc**, **fallible-iterator**,
  **fallible-streaming-iterator**, **foreign-types**, **foreign-types-shared**,
  **hashlink**, **openssl-macros**, **smallvec**, **stable_deref_trait**,
  **utf16_iter**, **utf8_iter**, **write16**. On macOS only:
  **core-foundation**, **core-foundation-sys**, **security-framework**,
  **security-framework-sys**.
- Unicode-3.0: **icu_collections**, **icu_locale_core**, **icu_normalizer**,
  **icu_normalizer_data**, **icu_provider**, **litemap**, **potential_utf**,
  **tinystr**, **writeable**, **yoke**, **yoke-derive**, **zerofrom**,
  **zerofrom-derive**, **zerotrie**, **zerovec**, **zerovec-derive**.
- Zlib: **foldhash**.

### Android only

- **AndroidX** libraries (activity, compose, lifecycle, navigation, datastore,
  work, window) — Copyright The Android Open Source Project, Apache-2.0.
- **kotlinx.coroutines** and **kotlinx.serialization** — Copyright JetBrains
  s.r.o., Apache-2.0.
- **JNA** — the JNA project. JNA is offered under **LGPL-2.1-or-later or
  Apache-2.0**, and **Whelk takes the Apache-2.0 arm**. That election is
  recorded here so no LGPL obligation attaches. JNA is not optional: UniFFI's
  Kotlin backend generates bindings against it.
- **zxing-cpp** (`io.github.zxing-cpp:android`, the `zxing-cpp` entry in the
  version catalog) — Copyright 2016 Nu-book Inc. and the ZXing authors,
  Apache-2.0. Text in `legal/licenses/Apache-2.0.txt`.

  It reads the QR code of a sync link from camera frames. It carries no Google
  service. The app excludes its one Google-namespaced transitive,
  `auto-value-annotations`, which has no runtime class.

- **com.google.guava:listenablefuture** — Apache-2.0. A stub interface pulled in
  by AndroidX Work and by the WireGuard tunnel below. It contains no Google
  service.
- **WireGuard for Android** (`com.wireguard.android:tunnel`, the
  `wireguard-tunnel` entry in the version catalog) — Copyright (c)
  2017-2023 Jason A. Donenfeld and WireGuard LLC, Apache-2.0.

  The private network's data plane on Android, over `VpnService`. Tenet 7 says a
  userspace WireGuard is taken rather than written. Its only Google coordinate is
  the `listenablefuture` stub above, which is why the `foss` channel still
  carries no Google service.

**Google Play builds only.** The Play flavor includes **ML Kit GenAI**
(`com.google.mlkit:genai-prompt`, the `mlkit-genai-prompt` entry in the version
catalog), Copyright Google LLC, under the Google APIs
Terms of Service rather than an open-source license. It brings
`com.google.android.datatransport`. The direct-download build contains no Google
service library, which is checked mechanically on every build.

### Fonts

- **Fraunces** — Copyright 2018 The Fraunces Project Authors
  (https://github.com/undercasetype/Fraunces), under the SIL Open Font License
  1.1.
- **Inter** — Copyright (c) 2016 The Inter Project Authors
  (https://github.com/rsms/inter), under the SIL Open Font License 1.1.

The license texts ship inside both apps, beside the faces on Apple
(`OFL-Fraunces.txt`, `OFL-Inter.txt`) and as `res/raw/ofl_fraunces.txt` and
`res/raw/ofl_inter.txt` on Android, because the OFL requires them to travel with
the font.

**The faces are unmodified.** Each file in `Whelk/Resources/Fonts` is a copy of
a file from its project's own release, and `Whelk/Resources/Fonts/PROVENANCE.md`
pins each by SHA-256. `xtask lint-notices` hashes the files against that
table on every push. Neither family declares a Reserved Font Name.

There is no bundled mono face. The apps use the platform's own monospace.

---

## The website

- **Fraunces** and **Inter**, as above. The site serves the upstream web
  releases, unmodified: Fraunces 1.000 `Fonts - Web/static` and Inter 4.1
  `web`. The license texts sit beside the faces in `site/fonts/`, and
  `site/fonts/PROVENANCE.md` pins each face's SHA-256. `xtask lint-notices`
  hashes the files against that table on every push.

  **Two origins serve the faces.** `account/src/fonts.rs` compiles the one copy
  out of `site/fonts/` into the account Worker, so
  `account.getwhelk.com` distributes the same bytes. The single copy is
  deliberate: a face cannot be updated on one surface and left stale on the
  other.

  **The Worker must serve the notice as well as the face.** On `getwhelk.com`
  the OFL texts are static assets and a visitor can fetch them. The Worker has
  no assets, so it serves `/fonts/OFL-Fraunces.txt` and `/fonts/OFL-Inter.txt`
  from the same `include_str!` of the two texts, in `account/src/fonts.rs`.

  **`xtask lint-font-licenses` cannot hold that.** That gate asks a
  package for committed font files, and this package has none: the faces arrive
  by `include_bytes!`. `account/src/tests/fonts.rs` holds it instead, and a case fails when a
  license is dropped from the map.

---

## The Linux client

`linux/` is a native GTK4 and libadwaita application that links `whelk-core`
directly. It ships as a binary, so everything statically linked into it is
distributed and is owed attribution here. Its lock was invisible to
`xtask lint-notices` for one review round while the gate still reported that
everything shipped was attributed, which is the failure the linter table in
CLAUDE.md opens by naming.

**The AppImage bundles the toolkit.** The AppImage is the only Linux
distribution. `scripts/package-linux.sh` runs `linuxdeploy` with its GTK
plugin, which copies GTK4, libadwaita, WebKitGTK, GLib, Pango, Cairo and the
shared libraries they load into `usr/lib/` in the image. The AppImage links
them dynamically, so a person can replace each one: extract the image with
`--appimage-extract`, put a different build of the library in `usr/lib/`, and
start `AppRun`. The crates below are the Rust bindings to them.

### The libraries in the AppImage

This list comes from the published images, not from the build script. It is
the content of `usr/lib/` in Whelk 2026.11.0 on the `nightly` channel, which
the `release-linux` lane built on Debian 13 (trixie) in the
`docker.io/library/rust:1-trixie` image. Each library is the binary of the Debian package of
the same name, with two exceptions and one change, which are named below. `linuxdeploy` also copies the
Debian `copyright` file of each package into `usr/share/doc/<package>/` in the
image, and that file carries the full copyright notices of the library.

**LGPL-2.1, or LGPL-2.0 or a later version.** Text in
`legal/licenses/LGPL-2.1.txt`, which a library under "LGPL-2.0 or later" also
takes.

- **GTK 4** (`libgtk-4`, with its CUPS and file print backends and its
  GStreamer media module), **libadwaita** (`libadwaita-1`), **GLib**
  (`libglib-2.0`, `libgobject-2.0`, `libgio-2.0`, `libgmodule-2.0`),
  **gdk-pixbuf** (`libgdk_pixbuf-2.0` and its image loaders), **Pango**
  (`libpango-1.0`, `libpangocairo-1.0`, `libpangoft2-1.0`) and **librsvg**
  (`librsvg-2`). LGPL-2.1 or later, or LGPL-2.0 or later.
- **WebKitGTK** (`libwebkitgtk-6.0`) and **JavaScriptCore**
  (`libjavascriptcoregtk-6.0`). LGPL-2.1 or later and LGPL-2.0 or later, with
  BSD-2-Clause parts (`legal/licenses/BSD-2-Clause.txt`).
- **GStreamer** (`libgstreamer-1.0`, `libgstbase-1.0`) and the GStreamer base
  libraries (`libgstallocators-1.0`, `libgstapp-1.0`, `libgstaudio-1.0`,
  `libgstfft-1.0`, `libgstgl-1.0`, `libgstpbutils-1.0`, `libgsttag-1.0`,
  `libgstvideo-1.0`). LGPL-2.0 or later.
- **libsoup** (`libsoup-3.0`), **libsecret** (`libsecret-1`), **libmanette**
  (`libmanette-0.2`), **libgudev** (`libgudev-1.0`), **libxmlb**,
  **AppStream** (`libappstream`), **colord** (`libcolord`), **Enchant**
  (`libenchant-2`), **libdatrie**, **Avahi** (`libavahi-client`,
  `libavahi-common`), **systemd** (`libsystemd`, `libudev`), **util-linux**
  (`libblkid`, `libmount`), **libgcrypt**, **libgpg-error**, **GnuTLS**
  (`libgnutls`), **libtasn1**, **librtmp** and **keyutils** (`libkeyutils`).
  LGPL-2.1 or later, or LGPL-2.0 or later. The 2026.11.0 image did not carry
  libgpg-error, and later builds do (WHK-1407): the libgcrypt of Debian 13
  needs a newer libgpg-error than Ubuntu 24.04 has.
- **libseccomp**. LGPL-2.1 only.
- **cairo** (`libcairo`, `libcairo-gobject`, `libcairo-script-interpreter`).
  LGPL-2.1 or MPL-1.1, at the recipient's option. LGPL arm taken. The build
  makes `libcairo-script-interpreter` from source, without LZO, as
  "Two libraries built for the image" says.
- **Graphite** (`libgraphite2`) and **Hyphen** (`libhyphen`). LGPL-2.1 or
  later, MPL-1.1 or GPL-2.0 or later, at the recipient's option. LGPL arm
  taken.

**LGPL-3.0 or a later version.** Text in `legal/licenses/LGPL-3.0.txt`. The
LGPL-3.0 adds terms to the GPL-3.0, so the GPL-3.0 text travels with it, in
`legal/licenses/GPL-3.0.txt`.

- **libcloudproviders**. LGPL-3.0 or later.
- **Nettle** (`libnettle`, `libhogweed`), **libidn2** and **libunistring**.
  LGPL-3.0 or later, or GPL-2.0 or later, at the recipient's option. LGPL arm
  taken.

**GPL-3.0 or later, with the GCC Runtime Library Exception.**

- **libatomic**, from GCC. The exception permits its use in a program under
  any license.

**MIT and the X11 family of permissive licenses.** Text in
`legal/licenses/MIT.txt`. The notice of each library is in its `copyright`
file in the image.

- **graphene**, **libepoxy**, **libdeflate**, **Brotli** (`libbrotlicommon`,
  `libbrotlidec`, `libbrotlienc`), **pixman**, **Wayland**
  (`libwayland-client`, `libwayland-cursor`, `libwayland-egl`,
  `libwayland-server`), **libxkbcommon**, the X client libraries (`libXau`,
  `libXcursor`, `libXdamage`, `libXdmcp`, `libXext`, `libXfixes`, `libXi`,
  `libXinerama`, `libXrandr`, `libXrender`, `libxcb-render`, `libxcb-shm`),
  **libxml2**, **libxslt**, **libyaml**, **Little CMS** (`liblcms2`),
  **libffi**, **HarfBuzz** (`libharfbuzz-icu`, `libharfbuzz-subset`),
  **libpsl**, **nghttp2**, **nghttp3**, **ngtcp2** (`libngtcp2`,
  `libngtcp2_crypto_gnutls`) and **libevdev**.

**BSD-2-Clause.** Text in `legal/licenses/BSD-2-Clause.txt`.

- **libaom**, **dav1d**, **rav1e**, **libavif** and **ORC**
  (`liborc-0.4`). libaom also carries the Alliance for Open Media patent
  license, in its `copyright` file in the image.

**BSD-3-Clause and other BSD-style licenses.** The text of each is in its
`copyright` file in the image.

- **libwebp** (`libwebp`, `libwebpdemux`, `libwebpmux`, `libsharpyuv`),
  **libjxl** (`libjxl`, `libjxl_cms`), **libyuv**, **p11-kit**, **libcap**,
  **Zstandard** (`libzstd`, BSD-3-Clause or GPL-2.0, BSD arm taken),
  **PCRE2** (`libpcre2-8`), **Snowball** (`libstemmer`), **libssh2**,
  **HIDAPI** (`libhidapi-hidraw`, BSD-3-Clause arm taken), **MIT Kerberos**
  (`libgssapi_krb5`, `libkrb5`, `libk5crypto`, `libkrb5support`) and
  **Cyrus SASL** (`libsasl2`).
- **SVT-AV1** (`libSvtAv1Enc`). BSD-3-Clause-Clear, with the Alliance for Open
  Media patent license.
- **D-Bus** (`libdbus-1`). AFL-2.1 or GPL-2.0 or later, at the recipient's
  option. AFL arm taken.
- **Flite** (`libflite` and its voice and lexicon libraries). The Flite
  license, which is BSD-style.

**Apache-2.0.** Text in `legal/licenses/Apache-2.0.txt`.

- **Abseil** (the `libabsl_*` libraries), **libgav1**, **Highway**
  (`libhwy`), **LERC** (`libLerc`), the **Vulkan loader** (`libvulkan`),
  **OpenSSL** (`libssl`, `libcrypto`) and **CUPS** (`libcups`, with the CUPS
  exception for GPL-2.0 and LGPL-2.0 software).

**Other licenses.** The text of each is in its `copyright` file in the image.

- **libpng** (`libpng16`). The PNG Reference Library License.
- **libtiff**. The libtiff license. The build makes it from source, without
  JBIG, as "Two libraries built for the image" says.
- **libjpeg-turbo** (`libjpeg`). The IJG license, BSD-3-Clause and zlib.
- **bzip2** (`libbz2`). The bzip2 license, which is BSD-style.
- **XZ Utils** (`liblzma`). 0BSD.
- **curl** (`libcurl-gnutls`). The curl license.
- **OpenLDAP** (`libldap`, `liblber`). The OpenLDAP Public License 2.8.
- **ICU** (`libicudata`, `libicui18n`, `libicuuc`). Unicode-3.0, text in
  `legal/licenses/Unicode-3.0.txt`.
- **SQLite** (`libsqlite3`) and **SELinux** (`libselinux`). Public domain.

**Whelk 2026.9.0 on the `live` channel came from a different base.** The
`release-linux` lane built it on Ubuntu 24.04, so its `usr/lib/` holds the
Ubuntu 24.04 builds of the libraries above, with these differences:

- It also carries **elfutils** (`libdw`, `libelf`), LGPL-3.0 or later or
  GPL-2.0 or later, LGPL arm taken; **libssh** (`libssh`), LGPL-2.1;
  **libbsd** and **libmd**, BSD-style; **LZ4** (`liblz4`), BSD-2-Clause;
  **libunwind**, MIT; and ICU 74 rather than ICU 76.
- It does not carry Abseil, libaom, libavif, Brotli's encoder, libcloudproviders,
  dav1d, Flite, libgav1, `libharfbuzz-subset`, HIDAPI, Highway, libjxl,
  nghttp3, ngtcp2, rav1e, SVT-AV1, libyuv, `libssl` or `libssh2`.
- It carries the Debian `copyright` file of 25 packages and not of the rest.
  This file is the notice for the others.

**Source for the LGPL and GPL libraries.** Whelk does not modify the source of any of these
libraries. The source of each one, except the two that "Two libraries built
for the image" names, is the source package of the same name in
the distribution that built the image, at the version that the distribution
archive held on the build date: Debian 13 for current builds, and Ubuntu 24.04
for Whelk 2026.9.0. Debian keeps every version of every source package at
`snapshot.debian.org`, and Ubuntu keeps every version on Launchpad. Grazier
Ventures LLC also offers, for three years after the last release of each
AppImage, to give any person the complete source of each LGPL or GPL library
in that AppImage, for no charge beyond the cost of the copy. Ask at
`legal@getwhelk.com`, and name the AppImage version.

**The image carries its notices.** The AppImage carries this file at
`usr/share/doc/whelk/NOTICES.md`, and each text in `legal/licenses/` at
`usr/share/doc/whelk/licenses/`. `linuxdeploy` also copies the Debian
`copyright` file of each bundled package into `usr/share/doc/<package>/`.

**Each build records the packages it bundles.** `scripts/appimage-packages.py`
finds the Debian package that owns each file in the image. The build writes
each package with its version, its source package and the source version, and
each library it built from source with its upstream version, its source and
the source version. The
`release-linux` lane publishes that list beside the AppImage, with a signed
digest, at
`https://downloads.getwhelk.com/linux/<channel>/<release>/Whelk-<version>-x86_64.AppImage.packages.txt`,
where `<release>` is the version that `linux/<channel>/latest.json` names.
An AppImage that was built before the list existed has no list.

**The source of the bundled libraries.** The source of each LGPL or GPL
library in an AppImage is the Debian source package at the source version that
the package list of that AppImage names. Debian keeps each version of each
source package at `snapshot.debian.org`. The source of the two libraries that
the build makes is the pinned source that "Two libraries built for the image"
names.

**One change to one bundled library.** WebKitGTK starts its web, network and
GPU processes from a directory that is fixed in the library when Debian builds
it, `/usr/lib/x86_64-linux-gnu/webkitgtk-6.0`. The AppImage carries those
processes at `usr/lib/webkitgtk-6.0/`. `scripts/package-linux.sh` replaces that
one path in the bundled `libwebkitgtk-6.0.so.4` with `./webkitgtk-6.0`, padded
with zero bytes to the same length, and the image starts in `usr/lib/`. That
replacement is the only change to a bundled library, and the script is the
complete statement of the change.

**Two libraries built for the image.** No library under the GPL with no lesser
or permissive license ships in the AppImage. The Debian builds of two libraries
that GTK 4 links pull one each in: Debian's `libtiff.so.6` links JBIG-KIT
(`libjbig.so.0`), and Debian's `libcairo-script-interpreter.so.2` links LZO
(`liblzo2.so.2`). Both are under the GPL-2.0 or later only. So
`scripts/build-appimage-libs.sh` builds these two libraries from source, at
the upstream version that Debian 13 ships, with the same soname and the same
exported symbols. `scripts/package-linux.sh` puts them in the image in place of
the Debian builds.

- **libtiff 4.7.0** (`libtiff.so.6`), under the libtiff license. The source is
  `tiff-4.7.0.tar.xz` from `download.osgeo.org/libtiff`, SHA-256
  `273a0a73b1f0bed640afee4a5df0337357ced5b53d3d5d1c405b936501f71017`, with the
  patches of the Debian source package `tiff` `4.7.0-3+deb13u3` applied, from
  `tiff_4.7.0-3+deb13u3.debian.tar.xz` on `snapshot.debian.org`, SHA-256
  `c0cbcb717e20a69964bfa7471cbb0137dd39a451434932972bc7fbcdb86345f8`. Those
  patches are Debian's security fixes. It is configured with `--disable-jbig`,
  so it does not link JBIG-KIT and does not decode a JBIG-compressed TIFF.
- **cairo 1.18.4** (`libcairo-script-interpreter.so.2`), under the LGPL-2.1 or
  the MPL-1.1, at the recipient's option, LGPL arm taken. The source is
  `cairo-1.18.4.tar.xz` from `cairographics.org/releases`, SHA-256
  `445ed8208a6e4823de1226a74ca319d3600e83f6369f99b14265006599c32ccb`, which is
  also the Debian `cairo` `1.18.4-1` source. It is configured with
  `-Dlzo=disabled`, so it does not link LZO.

`linux/packaging/appimage-libs.pin` holds each version and SHA-256, and the
build stops when a download has a different hash. The image carries the
license texts of both at `usr/share/doc/whelk/libraries/`. The package list of
the image names each of the two by its file, its upstream version, its source
and the source version. `package-linux.sh` stops the build when the package
list names `libjbig0` or `liblzo2-2`.

Whelk 2026.9.0 on the `live` channel and Whelk 2026.11.0 on the `nightly`
channel were built before this change. They carry JBIG-KIT and LZO, under the
GPL-2.0 or later, text in `legal/licenses/GPL-2.0.txt`.

### Fonts

- **Fraunces** and **Inter**, as above, unmodified. The six faces,
  `OFL-Fraunces.txt` and `OFL-Inter.txt` are compiled into this binary with
  `include_bytes!` and written beside each other into the application's data
  directory on launch, because the OFL requires the license to travel with the
  font.

  They are the **same files the Apple target ships**, included from that
  directory rather than copied, so the two clients cannot come to render the
  type in different cuts.

### Compiled into the binary, and not a Rust crate

- **OpenSSL** — built from vendored source by `openssl-src` and linked
  statically, because `rusqlite`'s `bundled-sqlcipher-vendored-openssl` feature
  is what gives every Linux the same SQLCipher rather than whatever the
  distribution ships. OpenSSL 3 is Apache-2.0; text in
  `legal/licenses/Apache-2.0.txt`. **Listed here rather than among the build
  tools**, which is where a dependency-kind walk puts it: it is a build
  dependency whose output is in the executable, and classifying it by how cargo
  reaches it rather than by what ends up shipped would have been the wrong
  answer for the one crate where it matters most.
- **SQLCipher**, and **SQLite** beneath it — the encrypted event log, the same
  upstream C library the Apple and Android clients link. Public domain (SQLite)
  and BSD-style (SQLCipher, Zetetic).

### MIT or Apache-2.0, at the recipient's option. Apache arm taken; text in `legal/licenses/Apache-2.0.txt`.

**aes**, **askama**, **askama_derive**, **askama_parser**, **async-broadcast**, **base64**, **basic-toml**, **block-padding**, **bumpalo**, **cbc**, **cipher**, **cookie**, **cookie_store**, **core-foundation**, **core-foundation-sys**, **crc32fast**, **deranged**, **field-offset**, **flate2**, **form_urlencoded**, **glob**, **hashlink**, **hex**, **hkdf**, **hmac**, **idna**, **inout**, **js-sys**, **litrs**, **num**, **num-bigint**, **num-complex**, **num-conv**, **num-integer**, **num-iter**, **num-rational**, **ordered-stream**, **percent-encoding**, **powerfmt**, **proc-macro-crate**, **secret-service**, **security-framework**, **security-framework-sys**, **stable_deref_trait**, **time**, **time-core**, **toml_edit**, **ureq**, **ureq-proto**, **utf8-zero**, **wasm-bindgen**, **wasm-bindgen-macro-support**, **wasm-bindgen-shared**, **windows-link**, **windows-sys**, **gstreamer**, **gstreamer-app**, **gstreamer-base**, **gstreamer-gl**, **gstreamer-video**, **kstring**, **pastey**, **ppv-lite86**, **rand**, **rand_chacha**. The GStreamer binding crates and the camera-capture crates that `ashpd` pulls in (WHK-1916).

### Apache-2.0 or MIT, at the recipient's option. Apache arm taken.

**atomic_refcell**, **event-listener**, **event-listener-strategy**, **futures-lite**, **idna_adapter**, **parking**, **rustc-hash**, **utf16_iter**, **utf8_iter**, **uuid**, **write16**.

### MIT or Apache-2.0, at the recipient's option, written with a slash by these crates. Apache arm taken.

**fallible-iterator**, **fallible-streaming-iterator**, **foreign-types**, **foreign-types-shared**, **minimal-lexical**, **openssl-macros**, **openssl-src**, **option-operations**.

### BSD-2-Clause, Apache-2.0 or MIT, at the recipient's option. Apache arm taken; text in `legal/licenses/Apache-2.0.txt`.

**zerocopy**, **zerocopy-derive**.

### MIT; text in `legal/licenses/MIT.txt`.

**ashpd**, **cairo-rs**, **cairo-sys-rs**, **endi**, **gdk-pixbuf**, **gdk-pixbuf-sys**, **gdk4**, **gdk4-sys**, **gdk4-win32**, **gdk4-win32-sys**, **gio**, **gio-sys**, **glib**, **glib-sys**, **gobject-sys**, **goblin**, **graphene-rs**, **graphene-sys**, **gsk4**, **gsk4-sys**, **gstreamer-app-sys**, **gstreamer-base-sys**, **gstreamer-gl-sys**, **gstreamer-sys**, **gstreamer-video-sys**, **gtk4**, **gtk4-sys**, **javascriptcore6**, **javascriptcore6-sys**, **libadwaita**, **libadwaita-sys**, **libsqlite3-sys**, **memoffset**, **muldiv**, **nom**, **openssl-sys**, **pango**, **pango-sys**, **rusqlite**, **scroll**, **simd-adler32**, **smawk**, **soup3**, **soup3-sys**, **synstructure**, **textwrap**, **uds_windows**, **webkit6**, **webkit6-sys**, **weedle2**, **zbus**, **zbus_names**, **zcheapstr**, **zvariant**, **zvariant_utils**.

### Mozilla Public License 2.0; text in `legal/licenses/MPL-2.0.txt`.

**gst-plugin-gtk4** — the GStreamer element that renders the camera preview into a GTK paintable (WHK-1916). MPL-2.0 is file-level copyleft: a modified MPL-covered file must be made available under the MPL, and combining MPL files with other code does not place that other code under the MPL. Whelk links it unmodified.

### Unicode-3.0. The ICU4X data and collation crates that Rust's own text handling pulls in.

**icu_collections**, **icu_locale_core**, **icu_normalizer**, **icu_normalizer_data**, **icu_properties**, **icu_properties_data**, **icu_provider**, **litemap**, **potential_utf**, **tinystr**, **writeable**, **yoke**, **zerofrom**, **zerotrie**, **zerovec**.

### 0BSD, MIT or Apache-2.0, at the recipient's option.

**adler2**.

### MIT, Zlib or Apache-2.0, at the recipient's option.

**miniz_oxide**.

### Apache-2.0 with the LLVM exception, or Apache-2.0, or MIT, at the recipient's option.

**wasi**, **wasip2**, **wit-bindgen**.

### MIT, Apache-2.0 or LGPL-2.1-or-later, at the recipient's option. Apache arm taken.

**r-efi**.

### Apache-2.0 only; text in `legal/licenses/Apache-2.0.txt`.

**openssl** — the Rust binding, which is a separate work from the C library
above and carries a narrower license than its dual-licensed siblings. The
binding gives the record archive its AES-256-GCM and PBKDF2, in
`whelk-record/src/seal.rs`. Tenet 7 says the implementation is taken rather
than written. It adds no library to the binary,
because `rusqlite` already links OpenSSL for SQLCipher.

### Zlib.

**foldhash**.

## The bundled terminal binary

The `whelk` binary is `whelk-cli` linked with `whelk-tui`. It rides inside the
Mac app at `Contents/Helpers/whelk` and the Linux AppImage at
`usr/bin/whelk-tui`, and it is the `whelk-tui` download for Linux and macOS.
Much of its tree is `whelk-core`, attributed above. The crates in the next two
lists are unique to it.

### MIT; text in `legal/licenses/MIT.txt`.

- **minisign-verify** — Copyright (c) Frank Denis. The operator CLI's
  verify-only minisign implementation, which checks a hub download's signed
  digest before `whelk server update` installs it.
- **ratatui**, **ratatui-core**, **ratatui-crossterm**, **ratatui-widgets** —
  Copyright (c) 2016-2022 Florian Dehau, Copyright (c) 2023-2025 The Ratatui
  Developers. The terminal interface.
- **ratatui-macros** — Copyright (c) 2024 Dheepak Krishnamurthy, Copyright (c)
  2025 The Ratatui Developers.
- **crossterm** — Copyright (c) 2019 Timon.
- **compact_str** — Copyright (c) 2021 Parker Timmerman.
- **castaway** — Copyright (c) 2021 Stephen M. Coakley.
- **lru** — Copyright (c) 2016 Jerome Froelich.

### MIT or Apache-2.0, at the recipient's option. Apache arm taken; text in `legal/licenses/Apache-2.0.txt`.

- allocator-api2, critical-section, itertools, kasuari, line-clipping,
  lock_api, num_threads, parking_lot, parking_lot_core, scopeguard,
  signal-hook-mio, unicode-segmentation, unicode-truncate, unicode-width
- signal-hook, which writes the choice as `Apache-2.0/MIT`

### On-device speech: whelk-speech (whisper.cpp via whisper-rs, cpal)

The terminal client transcribes speech on the device through whelk-speech. It
also ships in the Linux client. whisper-rs-sys compiles **whisper.cpp** (MIT,
Copyright (c) 2023-2024 Georgi Gerganov and the whisper.cpp contributors) into
the binary, so that copy rides here too; text in `legal/licenses/MIT.txt`.

- **The Unlicense; text in `legal/licenses/Unlicense.txt`.** whisper-rs,
  whisper-rs-sys.
- **Apache-2.0; text in `legal/licenses/Apache-2.0.txt`.** cpal, and alsa
  (Apache arm taken).
- **MIT; text in `legal/licenses/MIT.txt`.** alsa-sys, objc2, objc2-encode,
  objc2-foundation, block2
- **MIT or Apache-2.0, at the recipient's option. Apache arm taken; text in
  `legal/licenses/Apache-2.0.txt`.** dasp_sample, coreaudio-rs, num_enum,
  simdutf8
- **Zlib, Apache-2.0 or MIT, at the recipient's option. Apache arm taken; text
  in `legal/licenses/Apache-2.0.txt`.** dispatch2, objc2-audio-toolbox,
  objc2-avf-audio, objc2-core-audio, objc2-core-audio-types,
  objc2-core-foundation
- **BSD-2-Clause, MIT or Apache-2.0, at the recipient's option. Apache arm
  taken; text in `legal/licenses/Apache-2.0.txt`.** mach2
- **ISC; text in `legal/licenses/ISC-libloading.txt`.** libloading is used here.

## Whelk Server

Published as a multi-arch container image and as signed binaries for Linux and
macOS, separately from the apps. None of this is in any app.

The Rust crates below are in the image and in each binary. **The image carries
more**: its runtime stage is `debian:bookworm-slim`, so it ships Debian's base
userland and the `ca-certificates` package, each under its own license. A
binary carries none of that, because the operator's machine supplies it. This
file names the difference, so that one list does not stand for two artifacts.

- **tokio**, **hyper**, **hyper-util**, **http-body-util**, **tokio-stream**,
  **bytes** — MIT.
- **rmcp**, the official Rust MCP SDK — Apache-2.0.
- **sse-stream** — MIT or Apache-2.0, Apache arm taken. `rmcp`'s SSE parser,
  named here because the remote MCP transport (RD-349) implements `rmcp`'s
  client trait and its signatures carry this crate's types.
- **futures** — MIT or Apache-2.0, Apache arm taken. Same reason: the stream
  that trait returns is a `futures` `BoxStream`.
- **openapiv3**, by Glade Miller — MIT or Apache-2.0, Apache arm taken. It
  reads the OpenAPI 3.0 document that an operator names, so Whelk Server can
  make one connector tool from each operation (WHK-1529).
- **windows-targets**, with **windows_aarch64_gnullvm**,
  **windows_aarch64_msvc**, **windows_i686_gnu**, **windows_i686_gnullvm**,
  **windows_i686_msvc**, **windows_x86_64_gnu**, **windows_x86_64_gnullvm** and
  **windows_x86_64_msvc** beneath it — MIT or Apache-2.0, Apache arm taken.
  Import libraries reached only on Windows, pulled in by the same tree. Nothing
  here builds for Windows today, so they are attributed because they are in the
  lock file rather than because they ship: naming each one is what the gate
  asks for, and a wildcard would be a claim about crates nobody listed.
- **agent-client-protocol** — Apache-2.0.
- **landlock**, **seccompiler**, **libseccomp**, **libseccomp-sys**, **libc** —
  used by `whelk-sandbox` on Linux only. Apache-2.0 or MIT, Apache arm taken.
  libseccomp and libseccomp-sys bind the system libseccomp, which is LGPL-2.1
  and linked, not vendored, so no copyleft obligation attaches.
- **tokio-rustls** — MIT or Apache-2.0, Apache arm taken. TLS for the hub's
  inference proxy, so a BYOK cloud upstream is reached from the hub rather than
  from a device.
- **rustls**, with **rustls-pki-types** beneath it — Apache-2.0 or ISC or
  MIT, Apache arm taken. Text in `legal/licenses/Apache-2.0.txt`.
  **rustls-webpki**, also beneath it, is ISC only and is attributed below.
- **ring** — the crypto backend rustls is configured with here, in place of the
  default `aws-lc-rs`. **Not a plain Apache/MIT dual, and it is worth reading
  rather than assuming.** Its own `LICENSE` points at three things: new code
  under an ISC grant (`legal/licenses/ISC-ring.txt`), code sourced from
  BoringSSL under Apache-2.0, and a vendored `once_cell` polyfill under
  Apache-2.0 or MIT. All three are reproduced by the two texts this file
  already carries plus the ISC one added with it.
- **webpki-roots** — Mozilla's root certificate set, bundled so the hub trusts
  the same roots on macOS and on Linux. **CDLA-Permissive-2.0**, a data license
  rather than a software one, which is what the crate declares and is
  appropriate to what it ships: a certificate list, not code. Text in
  `legal/licenses/CDLA-Permissive-2.0.txt`.

  Read the crate; never reason about it. Mozilla's CA data is MPL-licensed,
  which makes "MPL-2.0" the plausible answer here and the wrong one: the crate
  declares CDLA-Permissive-2.0 and ships that text. A notices file is read by
  counsel doing a vendor review, and a wrong license family is the kind of error
  that survives because it looks plausible.

- **instant-acme** — Apache-2.0. The ACME client that gets a Let's Encrypt
  certificate for each name that HTTPS ingress serves (WHK-1226).
- **rcgen**, with **yasna** beneath it — MIT or Apache-2.0, Apache arm taken.
  It makes the key and the certificate request for each name.
- **pem** — MIT, which `rcgen` uses to write the key. Text in
  `legal/licenses/MIT.txt`.
- **lettre**, with **email_address** beneath it — MIT. The SMTP client of the
  mail relay that forwards product mail to the operator's mail server
  (WHK-1231). Text in `legal/licenses/MIT.txt`. The `url`, `idna` and ICU4X
  crates that it brings are attributed in the Linux client section above.
- The push relay (WHK-1232), each license read off the crate's own
  `Cargo.toml`:
  - MIT or Apache-2.0, Apache arm taken: **web-push-native**, **ece-native**,
    **p256**, **ecdsa**, **elliptic-curve**, **primeorder**, **rfc6979**,
    **sec1**, **base16ct**, **crypto-bigint**, **ff**, **pem-rfc7468**,
    **aead**, **aes-gcm**, **ctr**, **ghash**, **polyval**,
    **universal-hash**, **opaque-debug**, **fnv**. Text in
    `legal/licenses/Apache-2.0.txt`.
  - MIT: **h2**, the HTTP/2 of hyper that APNs needs. Text in
    `legal/licenses/MIT.txt`.

### The rest of the hub's tree

Everything above was written by hand, and `xtask lint-notices` read only
`whelk-core/Cargo.lock`, so none of it was checked and the crates below were
attributed by nobody. The gate reads what every listed crate ships now, from
`legal/shipped-crates.json` (RD-596, WHK-1246), which is what makes this list
complete rather than as complete as somebody remembered.

**Each license here was read off the crate's own `Cargo.toml`**, not recalled.
That is not caution for its own sake: writing the `webpki-roots` and `ring`
entries above from memory produced two wrong license families, and both looked
plausible.

Where a crate offers a choice, the Apache arm is taken, matching every entry
above. Text in `legal/licenses/Apache-2.0.txt` unless another file is named.

- MIT or Apache-2.0, Apache arm taken: **async-trait**, **chrono**,
  **enumflags2**, **enumflags2_derive**, **futures**, **futures-channel**,
  **futures-core**, **futures-executor**, **futures-io**, **futures-macro**,
  **futures-sink**, **futures-task**, **futures-util**, **httparse**,
  **httpdate**, **log**, **num-traits**, **signal-hook-registry**,
  **smallvec**, **socket2**, **atomic-waker**, **pin-project-lite**,
  **process-wrap**, **zeroize**, **http**.

  **`http` was missing from the first version of this list**, and the gate said
  nothing: `covered()` matched the `http` in a `http://` URL in an unrelated
  font entry, so a crate hyper depends on and the hub ships read as attributed.
  `names()` refuses a URL scheme now, which is what turned this into a finding
  rather than a thing somebody noticed. It is MIT or Apache-2.0, Apache arm
  taken, read off the crate: it was first written down here as plain MIT.

- MIT: **http-body**, **mio**, **nix**, **slab**, **tokio-macros**,
  **tokio-util**, **tracing**, **tracing-attributes**, **tracing-core**,
  **try-lock**, **want**. Text in `legal/licenses/MIT.txt`.
- **linux-raw-sys** — the hub's copy. The apps carry it too, and it is
  attributed with `rustix` above, where the same election is recorded.
- **subtle** — BSD-3-Clause. Text in `legal/licenses/BSD-3-Clause-subtle.txt`,
  copied from the crate, because a BSD text carries its own copyright holders
  and is not interchangeable with another project's.
- **untrusted** — ISC. Text in `legal/licenses/ISC-untrusted.txt`, for the same
  reason. It is Brian Smith's, and separate from the ISC grant `ring` carries.
- **unicode-ident** — (MIT or Apache-2.0) **and** Unicode-3.0. An `AND`, not a
  choice: the Apache arm is taken for the code and the Unicode license applies
  to the data regardless, so both texts are owed.
  `legal/licenses/Unicode-3.0.txt`.
- **memchr** — Unlicense or MIT, MIT arm taken.
- The workspace walk and the regular expressions of the `grep` and `glob`
  tools (WHK-1265), each license read off the crate's own `Cargo.toml`:
  - Unlicense or MIT, MIT arm taken: **ignore**, **globset**, **walkdir**,
    **same-file**, **winapi-util**, **aho-corasick**. Text in
    `legal/licenses/MIT.txt`.
  - MIT or Apache-2.0, Apache arm taken: **regex**, **regex-automata**,
    **regex-syntax**, **bstr**, **crossbeam-deque**, **crossbeam-epoch**.
- **rustls-webpki** — ISC. It is a separate crate from `rustls`, and it
  declares ISC alone, so there is no arm to choose. Its text is `legal/licenses/ISC-rustls-webpki.txt`, copied from the crate: an ISC
  grant carries its own copyright holders, so neither `ring`'s nor
  `untrusted`'s stands in for it.

### The S3 signer and its subtree

`whelk-server` signs each request to an operator's S3-compatible backup bucket
with **aws-sigv4** (WHK-1233), and the crates below come with it. Each license
was read off the crate's own `Cargo.toml`. Where a crate offers a choice, the
Apache arm is taken, text in `legal/licenses/Apache-2.0.txt`.

- Apache-2.0 only: **aws-sigv4**, **aws-credential-types**,
  **aws-smithy-async**, **aws-smithy-http**, **aws-smithy-runtime-api**,
  **aws-smithy-runtime-api-macros**, **aws-smithy-types**.
- Apache-2.0 or MIT, Apache arm taken: **bytes-utils**, **cmov**, **ctutils**,
  **hybrid-array**, **pin-utils**.
- Apache-2.0 or BSL-1.0, Apache arm taken: **ryu**.
- MIT: **base64-simd**, **outref**, **vsimd**. Text in
  `legal/licenses/MIT.txt`.

### The agent-client-protocol subtree

`whelk-server` links `whelk-acp`, which brings `agent-client-protocol` and a
subtree of its own into the hub's lock (RD-865). The runtime crates it adds,
each license read off the crate's own `Cargo.toml`, the Apache arm taken where a
crate offers a choice:

- MIT or Apache-2.0, Apache arm taken: **async-channel**, **async-io**,
  **async-lock**, **async-process**, **async-signal**, **async-task**,
  **blocking**, **concurrent-queue**, **crossbeam-utils**, **dyn-clone**,
  **fixedbitset**, **futures-concurrency**, **pin-project**, **piper**,
  **polling**, **ref-cast**, **serde_with**, **shell-words**.
- MIT: **derive_more**, **schemars**, **strum**. Text in
  `legal/licenses/MIT.txt`.
- **agent-client-protocol-schema** — Apache-2.0. The schema companion to
  `agent-client-protocol`, attributed above.

  The rest of the subtree is proc-macros and their compile-time helpers, crates
  behind features the hub does not enable, and `hermit-abi`, which compiles only
  for a target Whelk Server does not build. None reach the binary, so they are
  listed in `BUILD_ONLY` in `xtask/src/gates/notices.rs` rather than here.

### The llama-server it carries

Whelk Server carries **llama.cpp**'s `llama-server` as its engine (ADR-0144).
The release lanes build it from the source that `whelk-server/llama-cpp.pin`
pins: llama.cpp tag `b12969`, commit
`74e7f44650e264c311e777cd894e24f9847dc050`, and the SHA-256 of its source
tarball. It ships in the `whelk-llama` directory beside `whelk-server`, in each
signed binary download and in the container image. It is not a Rust crate,
so `legal/shipped-crates.json` does not name it, and `xtask lint-notices`
reads the pin and refuses this file when the tag here does not match it.

- **llama.cpp** and **ggml** — MIT, Copyright (c) 2023-2026 The ggml authors.
  Text in `legal/licenses/MIT-llama.cpp.txt`.
- **cpp-httplib** — MIT, Copyright (c) 2017 yhirose. Text in
  `legal/licenses/MIT-cpp-httplib.txt`.
- **nlohmann/json** — MIT, Copyright (c) 2013-2025 Niels Lohmann. Text in
  `legal/licenses/MIT-nlohmann-json.txt`.
- **stb_image** — MIT or public domain, MIT taken, Copyright (c) 2017 Sean
  Barrett. Text in `legal/licenses/MIT-stb.txt`.
- **rotate-bits** — MIT, Copyright (c) 2021 William Casarin. Text in
  `legal/licenses/MIT-rotate-bits.txt`.
- **xxHash** — BSD-2-Clause, Copyright (c) 2012-2021 Yann Collet. Text in
  `legal/licenses/BSD-2-Clause-xxhash.txt`.
- **subprocess.h** (sheredom) — the Unlicense. Text in
  `legal/licenses/Unlicense.txt`.
- **miniaudio** — public domain or MIT-0, at the recipient's option. Neither
  asks for a notice.
- The SHA-1 code by Steve Reid and the SHA-256 code by Igor Pavlov — public
  domain.

The Linux engine carries two more:

- **Vulkan-Headers** — Apache-2.0 or MIT, Apache arm taken, Copyright (c)
  2015-2026 The Khronos Group Inc. Tag `vulkan-sdk-1.4.363.0`, pinned by
  SHA-256 in the same file, because Debian 12 ships headers that are too old
  for the Vulkan backend. Text in `legal/licenses/Apache-2.0.txt`. The
  SPIR-V headers come from Debian's `spirv-headers` package, under the Khronos
  MIT-style license that its files carry.
- **libstdc++** from GCC 11, linked statically so that a host with an older C++
  runtime still starts the engine. GPL-3.0 with the GCC Runtime Library
  Exception, which lets the result ship under any terms.

---

## The brain image

Grazier Ventures LLC builds the brain image from commonplace and publishes it
as a container image, apart from every other artifact. Whelk Server pulls it
only when the operator adds the `brain` product. The image carries these, each
unmodified except where named:

- **FalkorDB**, Server Side Public License v1. The image distributes it, so its
  complete source is offered: it is at https://github.com/FalkorDB/FalkorDB,
  at the revision that the image's build records. Whelk does not offer FalkorDB
  as a service to anyone, so section 13 of the license does not apply.
- **Graphiti and its MCP server** (getzep), Apache-2.0. commonplace applies
  build patches to the MCP server, and the image records each one.
- **commonplace**, MIT.
- The Python runtime and the packages that the MCP server installs, each under
  its own license. The full list ships inside the image beside the software it
  names.

---

## The libwhelk bindings

The Node package in `libwhelk/node` is the only artifact that carries these.
No app carries them.

### MIT

Text in `legal/licenses/MIT.txt`.

- **koffi** — Copyright (c) Niels Martignène. The Node binding's FFI, and the
  only npm runtime dependency this repository has. It resolves its prebuilt
  binary out of one of the fifteen `@koromix/koffi-<platform>-<arch>` packages
  below. Each has the same copyright and the same license. Only the package
  that matches the host loads. This file lists all of them, because
  attribution follows the lockfile and not the load.
- **@koromix/koffi-darwin-arm64**, **@koromix/koffi-darwin-x64**,
  **@koromix/koffi-freebsd-arm64**, **@koromix/koffi-freebsd-ia32**,
  **@koromix/koffi-freebsd-x64**, **@koromix/koffi-linux-arm64**,
  **@koromix/koffi-linux-ia32**, **@koromix/koffi-linux-loong64**,
  **@koromix/koffi-linux-riscv64**, **@koromix/koffi-linux-x64**,
  **@koromix/koffi-openbsd-ia32**, **@koromix/koffi-openbsd-x64**,
  **@koromix/koffi-win32-arm64**, **@koromix/koffi-win32-ia32**,
  **@koromix/koffi-win32-x64** — Copyright (c) Niels Martignène. koffi's
  prebuilt binaries.

---

## Whelk's own code

Whelk is open core (ADR-0145). Whelk Server, `whelk-core`, `libwhelk` and the
client core are Apache-2.0. The apps are source-available under the Business
Source License 1.1. The Enterprise module is closed. `LICENSING.md` maps each
path to its license. The source is public at
`https://github.com/getwhelk/whelk`.

That changes none of the obligations above. A license that asks for
attribution asks for it either way.

---

## Not confirmed by counsel

**The UniFFI generated-bindings position**, stated above. It is the one claim in
this file that rests on Whelk's reading and not on counsel's.

An acknowledgments screen in both apps is a better delivery of this text than a
file. Shipping the OFL beside the fonts satisfies the font obligation; a screen
satisfies the rest more visibly. It is its own row.
