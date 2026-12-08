# Release artifacts, and what they are for

This document lists what a release makes in addition to the thing a user
installs. It also says what each artifact is necessary for later. Two of these
artifacts were deleted at the end of the job. The cost of that loss appears
months later, when a crash report arrives and nobody can use it.

## The R8 mapping

R8 writes a mapping file for each release build. **No lane keeps that mapping
today.** The `release-android` lane copies only the APK and the bundle to
`dist/`, and the mapping goes away with the build directory.

R8 renames every class, method and field in a release build. Thus you cannot
read a stack trace from a shipped APK without the mapping from **that exact
build**. A mapping from a different version gives the wrong names. Wrong names
are worse than no deobfuscation.

The direct-download channel needs this mapping most. That channel has no store
between the developer and the user. Thus no Play Console collects and symbolizes
crashes. A crash report can come from a build that shipped months ago. Thus a
lane must keep the mapping of each release beside the APK, and that work is not
done.

### Read a stack trace

You need the mapping from the build that the report came from.

```bash
retrace=$(ls "$ANDROID_HOME"/cmdline-tools/latest/bin/retrace)
"$retrace" whelk-2026.10.0-mapping.txt crash.txt
```

`retrace` ships with the Android command-line tools. It reads the obfuscated
trace from stdin or from a file, and it prints the original names.

If the trace has no line numbers, the build did not include them. `retrace`
then says so. It does not guess.

## The APK and its SHA-256

The release publishes the SHA-256 of the APK beside the APK on
`downloads.getwhelk.com`. The lane makes no GitHub release and no provenance
attestation. Thus the published digest is the thing that lets an outside person
check the download. It proves that the downloaded file is the file that the
lane built.

Verify a download against the digest:

```bash
shasum -a 256 whelk-2026.10.0.apk
```

The APK also has a v2 signature, and the release records the fingerprint of
the signing certificate. The signature is the stronger of the two checks. A
digest proves that the file did not change in transit. A signature proves who
built the file.

### The signing pins, and how to rotate one

`scripts/signing-pins.json` holds the certificates of both channels.
`xtask lint-signing-pins` fails the release when the built key does not match the
`foss` pin. It also fails the release when the two pins become equal. The
record of a user depends on both pins, and no other check sees a change to
either.

**The file records both pins.** Only one pin is checked against a real
certificate on each release:

- `foss_signing_key_sha256` is the **upload key** certificate. The release lane
  compares it to the built APK with `apksigner`.
- `play_app_signing_key_sha256` is the **app signing key** certificate that
  Google made. `scripts/play-signing-cert.sh` can read it from the Play
  Developer API. No lane runs that read today.

**Do not record either pin by hand.** A pin that a person copies from a console
page can match neither the Play certificate nor the keystore certificate. It
looks correct until a check runs. For that reason, the rotation procedure below
reads both pins from an authoritative source.

The gate still fails closed on a pin that has no value. It runs before the
Gradle build and before the signing step. Thus a null pin costs only the
toolchain setup, not a full release run. Every `release-android` run checks the
pins, the nightly included.

**The lane checks the `foss` half against an artifact.** The release lane reads
the certificate of the built APK with `apksigner`. It passes that value to
`xtask lint-signing-pins` as `--fingerprint`.

**No lane checks the `play` half against Play.** `scripts/play-signing-cert.sh`
asks the Play Developer API which certificate Google uses to sign this app.
`xtask lint-signing-pins --play-fingerprint` compares that answer with the `play`
pin. The `release-android` lane passes only `--fingerprint`. The `lint` lane
runs both scripts only as a self-test. Thus the `play` pin is an attested value
until a lane runs the Play check.

**What the Play check does when a person runs it.** The check needs
`PLAY_SERVICE_ACCOUNT_JSON` and a network. Play answers for each versionCode,
and it makes the split APKs asynchronously. Thus a question about a bundle that
a run just published gets "not ready" almost every time, and checks nothing.
The signing key belongs to the app, not to a bundle. Thus the script asks the
track which release it already serves, and reads the certificate from that
release. Play has always processed that release.

The check **skips and does not fail** when it has nothing to compare against.
That is the case with no credential, with no such track, or with a track that
serves nothing. A track serves nothing before the first release of an app. The
script says which case occurred. The success line of the gate names each
comparison it made. Thus a log shows the difference between "Play agrees with
the play pin" and "both are recorded" alone.

To rotate a pin, read the new value and replace the old value. This procedure
is for a key that changed. Nobody must still do it as a step.

Read the `foss` half from the keystore:

```bash
# No pipe. keytool writes `keytool error: ...` to stdout, so a `| grep SHA256`
# eats the failure and prints nothing at all. The prompt is on stderr; answer it
# in a terminal, because an empty password lists the entry with no certificate,
# and so with no SHA256 line either.
keytool -list -v -keystore "$WHELK_KEYSTORE_PATH"
```

Read the `play` half from Play, not from a person who reads a console:

```bash
PLAY_SERVICE_ACCOUNT_JSON="$(cat sa.json)" \
  scripts/play-signing-cert.sh app.whelk.Whelk --track internal
```

**Do not copy the pin from the console page.** The repository has an
authoritative reader, so use that reader. Use the console page to _look_ at the
certificate. Do not use it as the source of a copy.

The gate accepts either format. It removes colons and ignores case before it
compares. `apksigner` prints lowercase with no separators. `keytool` and Play
Console print uppercase with colons.

A rotation of `foss` uninstalls the app for every direct-download user. The
uninstall removes the record of each of those users. The gate says so when it
refuses, and that refusal is its purpose. Rotate the key on purpose, or repair
the keystore.

## Where the signing key lives

The `foss` channel has one key. The paragraph above tells what happens when that
key changes. A loss of the key causes the same result, with no decision. Every
direct-download user must uninstall to get another build. An uninstall removes
the event log, because `allowBackup="false"` leaves no copy to restore. The
`play` channel survives a loss, because Play App Signing holds the Google key
and only the upload key goes. The direct-download channel has no such second
protection.

Thus the question is not "is the key safe in CI". The question is "does a
readable copy exist in a different location". This section records that answer.

Two copies exist, and they are of different types:

- **`ANDROID_KEYSTORE_BASE64`**, a GitHub Actions secret. The `release-android`
  job decodes it into `$RUNNER_TEMP/whelk-release.jks` for one run. **A secret
  is not a backup.** A job can use this copy, but a person cannot read it back
  from the store.
- **The offline copy that the maintainer holds.** Alias `whelk`, one
  `PrivateKeyEntry`. This is the readable copy.

**A check proves that the offline copy is the same key. Nobody inferred it.**
Its certificate is
`DA:30:C1:0E:8A:82:7F:FD:CE:47:20:80:C8:A2:FF:4D:04:9B:E9:37:25:07:37:54:2C:46:AF:1F:4D:1A:DB:12`.
That value is `foss_signing_key_sha256` in `scripts/signing-pins.json`, read
with the `foss` command in the rotation procedure above. Read the value. Do not
infer it. The alias, the file name and the creation date can all agree. None of
them tells this key apart from a second keystore made in the same week.

The certificate is a 4096-bit RSA key, valid until 2053-12-13. Play requires an
upload key that is valid after 2033. Thus this key does not expire before a
different reason makes a rotation necessary.

The passwords have the same conditions. A keystore without its passphrase is
also not a backup. The CI secrets are `ANDROID_KEYSTORE_PASSWORD`,
`ANDROID_KEY_ALIAS` and `ANDROID_KEY_PASSWORD`. The build names are
`WHELK_KEYSTORE_PASSWORD`, `WHELK_KEY_ALIAS` and `WHELK_KEY_PASSWORD`.
`android/app/build.gradle.kts` reads all four from the environment, never from
the repository. For that reason, `WHELK_KEYSTORE_PATH` is a path that a person
supplies, not a value in the repository.

**The maintainer keeps the offline copy with a backup**, so the loss of one
computer does not remove the key.

To build a signed APK locally, set the build to the offline copy:

```bash
WHELK_KEYSTORE_PATH=/path/to/whelk-upload.jks \
  WHELK_KEYSTORE_PASSWORD=… WHELK_KEY_ALIAS=whelk WHELK_KEY_PASSWORD=… \
  ./gradlew :app:assembleFossRelease
```

## The Play bundle

`whelk-<version>-play.aab`, kept 30 days. An `.aab` is an upload format. You
cannot install it on a phone. The lane keeps it so that a person can do a Play
upload again without a new build.

## A move between the two channels, and its cost

`play` and `foss` are **not** two copies of one app between which a person can
move. They share one application id and one signing **config**. The build reads
that config from `WHELK_KEYSTORE_PATH`, never from the repository. Play App
Signing signs the `play` upload again with the key enrolled for the app. That
key belongs to Google and is not the direct-download key. Thus the certificate
on a device is different for each channel. Android refuses to install an APK
over an APK with a different certificate.

Thus a move is an uninstall and then a new install. An uninstall removes the
data of the app, whatever the value of `allowBackup`. `allowBackup="false"` and
`data_extraction_rules.xml` refuse cloud backup and device transfer. Thus
**no copy exists to restore after the uninstall**. The data of the app is the
event log. The event log is the record: append-only, with no copy in a
different location, because tenet 2 says so.

### Enrollment is settled, and it took Google's key

**The Play Developer API confirms this.** A person read it with
`scripts/play-signing-cert.sh`. No lane reads it again before a release. Play
signs this app with
`05:A1:E8:D0:...`, and the direct-download key is `DA:30:C1:0E:...`. **They are
different.** Play App Signing holds a key that Google made.

Confirm this from the API, never from a console reading. A conclusion can be
correct for a reason that the evidence did not give. A fingerprint copied by
eye causes that error.

**This section records why the decision came too late.** Play App Signing is
mandatory for an app bundle. Play sets the app signing key when a person makes
the first release. At that time, Play Console offers two options: a key that
Google makes, or a key from a Java keystore that the developer supplies. Thus
the direct-download key **could** have been enrolled. The decision asked for
exactly that.

The only opportunity was the first release. It closed when `app.whelk.Whelk`
published to the internal track. Play set the key before the decision was
made. Thus the decision could not select the key that signed the publish.

Duncan stated a preference for the direct-download key. This document records
that preference because it still applies to all items that are still open. It
could not apply here. The key-upgrade path of Play does not close the gap
either. Existing installs continue to update under the legacy key, and those
installs are exactly the population that this section protects.

**This is the trade that the decision settles.** A key that Google makes is the
recommendation of Play. It makes the two channels into two apps between which a
person cannot move. The cost falls on the one person for whom the `foss`
channel exists. Enrollment of the direct-download key would have removed that
cost. But it would have put that key under the control of Play. The signature
of that channel must be independent of Play. That channel has no store between
the developer and the user to confirm the build, so the signature **is** the
provenance.

**A person who changes channels loses every conversation.** Android Settings
says so, under "This build", on both channels. The text said "can" while the
question was open. It now says what happens, because the question is closed.

### The site says it too, beside every place it offers the choice

This section had a rule for the time of the enrollment decision. Either the
site adds the sentence beside every place it offers the choice, or this section
goes. The sentence goes next to the choice, not in a footnote. Enrollment took
the Google key, so the site added the sentence.

Three pages offer the choice, and all three now show the cost beside it.
`site/privacy.html` is the most relevant. It has its own section that compares
the two channels and names the trade. The person most likely to change channels
reads it. `site/docs.html`'s third-party section and `site/features.html`'s
telemetry entry both recommend the direct download to the same reader.

Five more pages recommend the direct download, and they are not changed on
purpose: `government.html`, `enterprise.html`, `finance.html`, `legal.html` and
`healthcare.html`. Each page is about a new deployment, not about a person who
moves an installed app. Thus the cost is not part of the choice on those pages.

Before, the site said nothing because no reader could get the Play channel.
Internal testing is limited to a list of named testers. That was true. But it is
not a reason to say nothing when the cost is known and the listing will publish.

### One application id, and the one remedy left

The reasons go in this section. The tracking does not go here. The roadmap
lives in GitHub Issues and in no other location.

**One application id, `app.whelk.Whelk`, on both flavors.** A different id for
each flavor would let a person install the two side by side. That would remove
the loss that a channel change causes. Tenet 5 refused it. The tenet requires
one spelling for every persisted identifier, "including the bundle/application
id". This id matches the Apple bundle id on purpose.

That is now a fact, not a preference. An application id cannot change after a
build publishes, and `app.whelk.Whelk` published to the internal track. For
this purpose, internal testing counts as a publish. Google does not lock the id
for `foss`, because `foss` was never on Play. But APKs shipped under two tags.
Thus a change to the id now would uninstall the app for its users and remove
their record. The rule exists to prevent that loss.

**A shared signing key is not a remedy either.** Play set its app signing key
when a person made the first release. The key-upgrade path of Play does not
recover the position. Existing installs continue to update under the legacy key,
and those installs are exactly the population that this protects.

**Thus one route remains, and it exists: an archive that a person exports
before the move and imports after it.** Settings → Export your record writes a
passphrase-encrypted archive, and Import reads it back
(`whelk-core/src/archive.rs`, `RecordArchiveSection`). Markdown export is the
other route, and nothing reads that export back.

## Where a release is actually downloaded from

`getwhelk/whelk` is private until the open-core launch. A release asset on a
private repository
needs an authenticated account with access to it. Thus a visitor of
getwhelk.com who follows a download link gets a 404. That was true of the disk
image, the Homebrew cask and the de-Googled APK. The site sent people to those
three artifacts, and nobody outside the organization could get them. The hub
tarball was a fourth until the source upload was removed.

**Duncan's decision**: binaries go to Cloudflare R2 behind
`downloads.getwhelk.com`. The Homebrew tap goes to a public
`getwhelk/homebrew-whelk`. The tap is one text file, and it needs a git
repository because `brew tap` reads a git repository.

`scripts/publish-to-r2.sh` is the one uploader. The `release-apple`,
`release-android`, `release-server-macos` and other release lanes call it after
they build. The path is `<kind>/<channel>/<release>/<file>`, such as
`apple/live/2026.10.0/Whelk-2026.10.0.dmg`. The release is the version on
`live`, and the version and the build on `beta` and `nightly`, such as
`2026.10.0-1359`. The path has a release, not "latest". A cask pins an exact
version, and nobody can check a URL against a published digest if the file at
that URL changes.

**`scripts/publish-cask.sh` writes the tap, from the same lane.** The failure to
monitor is an empty tap. `brew tap getwhelk/whelk` found a repository with no
`Casks/` in it, so `brew install --cask whelk` failed. At that time, `README.md`
showed it as one of the two macOS channels. The lane ended with a notice that
asked a person to copy the file in. Thus the channel depended on a person who
remembered every release, and nobody did it even once.

A write to a second repository needs its own credential, because the scope of
`GITHUB_TOKEN` is the repository in which a workflow runs. `WHELK_TAP_TOKEN` is
a fine-grained PAT with `Contents: read and write` on `getwhelk/homebrew-whelk`,
and with no other permission or repository. Without it, the step **skips with a
clear notice** and the release still succeeds. `publish-to-r2.sh` does the same
for a missing bucket. A lane that failed hard on a credential that nobody had
made would stop every release until the credential existed.

The script refuses a cask file that is not a valid cask before it pushes. After
the push, it reads the file back from the tap. Both checks exist because an
empty tap, an old tap and a tap with a truncated file look the same. Only a
person who runs `brew install` sees the difference.

**R2 is the published record of the build.** The lanes make no GitHub
release. Each lane passes the digest that it calculated. The uploader does not
calculate a digest of the file that arrived. A checksum calculated from the
downloaded file proves nothing.

**It skips, with a clear notice, when `WHELK_R2_BUCKET` is unset.** Each call
then prints a notice, and the lane builds the artifact but does not publish it.
That is not a temporary solution. A lane that failed hard during the creation of the bucket
would have stopped every release in that period.

The bucket exists. `WHELK_R2_BUCKET` is `whelk-downloads`, and
`downloads.getwhelk.com` is bound to it. **A 404 at the root means a bound
bucket with no object at that key. It does not mean a missing bucket.** To test
it, get an uploaded object anonymously. The answer is 200.

The skip is in the script. The Play upload uses the opposite shape:
`play-upload.sh` fails hard on a missing service account, and the workflow
checks for one and exits 0 before it calls the script. Both shapes work. This
one is in the script because three lanes call the script. Three copies of a
guard are three places where a person can forget it.

### Every digest is signed, and why it is a signature and not an attestation

An attestation is bound to the repository that made it. Thus nobody outside the
organization can verify an attestation from a private repository. A signature
over the digest, with a key whose public half is on the site, needs no GitHub
account. Duncan chose this.

`publish-to-r2.sh` signs the `.sha256` sidecar with `minisign` and uploads the
signature beside it. Thus each artifact has three objects: the file, its digest,
and `<file>.sha256.minisig`. They upload in that sequence. If a run stops
between two uploads, the reverse sequence leaves a signature over an object that
a reader cannot get.

**An unset `WHELK_MINISIGN_KEY` fails the release. The release does not publish
without a signature.** getwhelk.com tells every reader that each digest is
signed, and names the file to check. Thus an unsigned publish makes shipped copy
false, and no gate can see it. Actions secrets are write-only. The only record
would be a notice in the log of a release that already published.

**minisign is pinned**, to a version and a SHA-256. `wrangler` in the same
script is pinned the same way, and so is every action these lanes use. Tenet 7
requires the pin. This step makes a signature that readers must trust. Thus it
must not take whatever a package index supplies that morning. The digest also
starts the chain of trust. minisign signs its own releases with minisign, and
nobody can check that signature before minisign exists. The run logs which
version signed.

**It signs the sidecar, not the artifact.** For a reader, the guarantee is the
same. The sidecar holds the digest of the build, and `shasum -c` ties that
digest to the bytes. It is also less expensive on a hosted runner. A signature
over a hundred-byte text file does not read a disk image again.

**The lane verifies its own signature before it uploads one**, against
`scripts/manifest-signing-key.json`. This repository often finds gates whose
signatures nobody checks. Here, this check is the only thing that can see when
the CI secret and the published key become different. Actions secrets are
write-only, so nothing else can compare them.

`xtask lint-manifest-key` closes the other half. Three keys must be one key: the
key in that file, the key on `site/docs.html`, and the `RELEASE_SIGNING_KEY` in
`whelk-cli/src/operate.rs`. `whelk server update` uses that third key to verify a
hub download before it installs it. Thus a key that it does not trust stops the
updates of every operator, not only one release. If the three keys become
different, nothing fails at that time. The release publishes a signature, the
site publishes instructions, and the client trusts a key. They meet only when a
person runs `minisign` or when the server of an operator updates itself.
Nobody monitors that moment, and every other check stays green through it.

**A key rotation makes every earlier signature unverifiable.** A new key pair
requires these changes in one commit:

- a new value in `manifest-signing-key.json`
- a new value on the site
- a new embedded value in `whelk-cli/src/operate.rs`
- new values for both secrets

The gate makes "in one commit" true. It runs on every push and reads all three
keys. Thus a rotation that does not change the client cannot pass it. The Rust
test of the client checks the same two values. But that test runs only in the
whelk-cli lane, and a rotation that changes only the pin and the site never
starts that lane.

A reader verifies with:

```bash
minisign -Vm Whelk-2026.10.0.dmg.sha256 -P "$(python3 -c 'import json;print(json.load(open("scripts/manifest-signing-key.json"))["public_key"])')"
shasum -a 256 -c Whelk-2026.10.0.dmg.sha256
```

Outside this repository, the key comes from getwhelk.com/docs. That is the
purpose of its publication there.

## Where the server binaries are, and how a server finds them

Two lanes publish the Whelk Server binaries to `downloads.getwhelk.com`.
`release-server` publishes the two Linux binaries. `release-server-macos` publishes
the universal macOS binary. Each binary has an engine archive beside it: the
`llama-server` from llama.cpp that Whelk Server carries (ADR-0144). The lanes
build it from the source that `whelk-server/llama-cpp.pin` pins, with
`scripts/build-llama-server.sh`. The archive unpacks to a `whelk-llama`
directory, which must be next to the binary. On macOS, the lane signs and
notarizes `llama-server` together with `whelk-server`. Each file goes under its
kind, its channel and its release. The release is the version on `live`, and
the version and the build on `beta` and `nightly`:

```
server-linux/<channel>/<release>/whelk-server-linux-x86_64
server-linux/<channel>/<release>/whelk-server-linux-aarch64
server-linux/<channel>/<release>/whelk-llama-linux-x86_64.tar.gz
server-linux/<channel>/<release>/whelk-llama-linux-aarch64.tar.gz
server-macos/<channel>/<release>/whelk-server
server-macos/<channel>/<release>/whelk-llama-macos.tar.gz
```

The container image carries the same Linux engine at
`/usr/local/bin/whelk-llama`, from the same build as the x86_64 archive.

The layout is the layout of the Linux client and the terminal client.
`scripts/publish-to-r2.sh` writes each file with its `.sha256` and its
`.minisig`. The minisign key is the key in `scripts/manifest-signing-key.json`.
The packaging files go beside the binaries, each with its own digest and
signature. On Linux, they are `install-systemd.sh`, `whelk-server.service`,
`server.env.example` and the two units of the opt-in update timer. On macOS, they
are `install-launchagent.sh`, `com.whelk.server.plist` and `server.env.example`.

**Each kind has a channel pointer**: `server-linux/<channel>/latest.json` and
`server-macos/<channel>/latest.json`. `scripts/channel-pointer.py` writes it. It
names the version, and the URL, the SHA-256 and the size of each binary and
each engine archive. The lane uploads it last, after every file it names. The
script refuses to replace a pointer that names a newer version.

**The channel comes from the ref of the run**, through `scripts/train.py
channel`. `main` is `nightly`, a `beta-<build>` tag is `beta`, and
only a `v<build>` tag is `live`. Thus a nightly cannot move the `live` pointer.

**A nightly writes no pointer under the old channel name.** The nightly channel
had an older name. The maintainer stopped the pointers under that name on
2026-10-07, so an older CLI on that channel finds no new release. A nightly
also writes no copy under `hub-linux/` or `hub-macos/`. Beta and live still
write those copies. `whelk server install` and `whelk server update` change a
`server.env` that names the old channel to `nightly`.

**`whelk server install` and `whelk server update` read the pointer.** The client
selects the kind from its platform and the asset from its architecture. It
downloads the binary and the engine archive, and compares the SHA-256 of each
with the pointer. Then it checks the minisign signature over each sidecar with
the key that it embeds. The
trusted comment of the signature must be `<kind>/<channel> <release> <asset>`, with the release that the pointer names as its `version`.
Thus a file signed for a different channel, version or architecture is refused.
`WHELK_SERVER_CHANNEL` selects the channel. The default is `live`. `install` puts
the binary in `~/.local/bin/whelk-server` and unpacks the engine to
`~/.local/bin/whelk-llama`, because each installer runs the binary from the
path that it gets. `update` replaces the binary and the engine together, and
it puts both back when the new server does not answer.

**A fixture holds the two sides together.** `whelk-cli/tests/fixtures/server-release/`
is a published tree that `publish-to-r2.sh` and `channel-pointer.py` wrote with a
test key. The client test serves it over loopback, and installs each platform
from it. The self-tests of the two scripts compare their output with the same
files. Thus a change to the layout or to the signed comment on one side fails a
test on the other side.

## The hub's macOS binary

`release-server-macos` runs on the Mac builder. It builds `aarch64-apple-darwin`
and `x86_64-apple-darwin`, and `lipo` joins them. Thus a person does not have to
know which Mac they have.

**It has a Developer ID Application signature, and Apple notarized it.** macOS
puts a downloaded Mach-O in quarantine. Only two honest ways past the
quarantine exist: a signature that Gatekeeper accepts, or a local build. This
binary runs commands on the computer of the user. An instruction to remove the
quarantine attribute from it is the worst habit this project could teach.

**It is not stapled. That is a property of the format, not an error.** A bare
Mach-O has no place for a notarization ticket. Thus Gatekeeper asks the Apple
service on the first run. That needs a network one time only.

**The lane starts the signed binary before it publishes it.** It runs the
binary with an empty environment, and the binary must refuse to start with no
token. The lane also fails unless notarytool reports `Accepted`.

**The lane skips and does not fail when the signing keychain or the ASC
credentials are absent**, the same as `release-tui-macos`. A skipped lane shows
in the run. A silent pass would not show.

## The hub's Linux binaries

`release-server` runs on an `x86_64` builder (`arch = "x86_64"`). It refuses to
run on any other architecture, because it builds amd64 natively and arm64
across. The two files are under one kind, and their names make them different.
A reader selects one from the output of `uname -m`.

**The same Dockerfile as the image builds them.** The x86_64 binary is the file
inside the image, copied out of it byte for byte. The aarch64 binary comes from
the `binary` target of `whelk-server/Dockerfile`. That target is a `scratch` stage.
It holds the one file that the build stage makes, and the build stage
cross-compiles on the builder. Thus the arm64 binary needs no qemu, and the lane
has none. A second job with its own cross toolchain would give a second answer
about the compiler, the libc and the flags.

**The glibc floor is measured and checked.** The lane reads the highest
`GLIBC_` symbol that each binary references, with `readelf`. It fails when that
symbol is above the number in `whelk-server/README.md`. Thus the claim stays true
when a dependency starts to call a newer function. An increase decides who can
install the server. Thus it is a reviewed change to the README, not a number
that changes without notice.

Measure the floor. Do not derive it from the builder. The glibc of the builder
is the upper limit of what a binary can need, not what it needs.

**The lane starts the amd64 binary before it publishes either binary.** The
binary must refuse to start with no token. That is the contract of the lane: it
publishes nothing that it has not built and run.

**The lane does not start the arm64 binary. This document states that limit.**
The builder is x86_64, and it cannot run an aarch64 binary. Instead, the lane
asserts that the file is an aarch64 ELF. A wrong `--platform` or a wrong copy
would cause exactly that failure. The image has the same limit: the lane builds
and pushes the amd64 image only.

**The binaries publish before the image.** `scripts/push-oci-to-r2.sh` turns
the built image into the OCI registry layout at `downloads.getwhelk.com` and
writes the version tag and `latest`. A reader then runs
`docker pull downloads.getwhelk.com/whelk-server:<version>`. The push needs
`WHELK_R2_BUCKET`, `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID`. When
`WHELK_R2_BUCKET` is absent, the script publishes nothing and the log says so.

**Tenet 8 does not apply.** A compiled binary is an artifact, not a tree.
`xtask lint-no-source` controls what a release lane can upload. It refuses
any archive-shaped file that goes to a public publisher. These binaries are of
the same class as the macOS binary.

## The Linux client, and how it is installed

The `release-linux` lane builds one AppImage and publishes it as a direct
download. It runs on every channel: the nightly at `main`, and a
person's run at `beta` or `live`. The AppImage is the artifact. Its SHA-256 is
beside it, with a signature over that digest.

The AppImage carries two binaries in `usr/bin`. `whelk` is the Linux client.
`whelk-tui` is the terminal client, which the `whelk-cli` crate builds. The
crate name never reaches a person. The download page uses `whelk-tui`, and
Settings installs it onto the path as `whelk`.

**This section uses "distribution" for the route, and "channel" for the
segment of the path.** The channel is `nightly`, `beta` or `live`, and the
ref of the run sets it. That is the `linux/<channel>/`
segment of the download path.

| Distribution    | What a person runs                | What is published                                                                                                                                                        |
| --------------- | --------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Direct download | `Whelk-<version>-x86_64.AppImage` | The AppImage, its `.sha256` sidecar and the signature over it, on `downloads.getwhelk.com/linux/<channel>/<release>/`, plus the pointer at `linux/<channel>/latest.json` |

**One route, and that is the full list.** The lane rendered files for Flathub
and the AUR, but it never published to them. It built the manifest and the
`PKGBUILD` at release time and attached them to a GitHub release. Nothing pushed
either one to its registry. At the same time, this page said that this lane
published both "today", and the release note told people to install from them.
Both renderers and the Flatpak manifest are deleted. They did not stay to
describe a route that does not exist. Each has a row.

### Why an AppImage, and not a tarball

Until the open-core launch, `xtask lint-no-source` refuses any source archive on
a public publisher. It enforces this by the **shape** of the artifact. It refuses any archive-shaped file that goes to a
public publisher, because a gate cannot open a file and read its contents. To
that gate and to a reviewer, a `.tar.gz` of the built client looks the same as
the source tarball. The same lane must never publish that source tarball.

An AppImage is one executable file, so the gate does not match it. A `.dmg` is
not matched for the same reason. That is a result of the design. It is not a
way past the gate.

### The application id is `app.whelk.Whelk`

The id is not `com.getwhelk.Whelk`. It is the Apple `PRODUCT_BUNDLE_IDENTIFIER`,
the Android `applicationId` and the GApplication id of the client. Tenet 5
names this exact value as the one spelling for all clients.

On this desktop, it is also the D-Bus well-known name, the desktop-entry name,
the icon name and the Flatpak app id. Thus a different spelling is more than a
visual difference. The session-bus proxy of Flatpak lets an application own
only its own app id. With a mismatched manifest, Flatpak refuses
`g_application_register`, and the Flatpak does not start. On Wayland, GNOME
matches the desktop entry to the `app_id` of the surface. A mismatch gives a
generic icon and an entry with no name in the GNOME desktop.

### Nothing is typed

`scripts/package-linux.sh` writes the version, the digest and the size into
`latest.json` from the build that made them. `xtask build-downloads` reads
that pointer and writes the download commands and the digest onto the site.
Nobody checks a checksum that a person types. The checksum is the full security
value of a download.

Two renderers were here before, one for the AUR and one for Flathub. Both were
deleted on 2026-08-19 with the Flatpak manifest, because nothing ever published
to those routes. Each has a row.

### The image carries the WebKitGTK helpers

WebKitGTK starts a web process for each view, and a network process. It
starts them from a directory that Debian fixes in the library at build time,
`/usr/lib/x86_64-linux-gnu/webkitgtk-6.0`. The Debian build reads no variable
that moves this directory: `WEBKIT_EXEC_PATH` works only in a developer build.

`scripts/package-linux.sh` copies the helpers into `usr/lib/webkitgtk-6.0/` in
the image. It replaces the one path in the bundled `libwebkitgtk-6.0.so.4` with
`./webkitgtk-6.0`, padded to the same length. The AppRun hook
`whelk-webkit.sh` starts the client in `usr/lib/`, so the relative path finds
the helpers. The hook also sets `WEBKIT_INJECTED_BUNDLE_PATH`, and it puts
`usr/lib/` on `LD_LIBRARY_PATH`. WebKitGTK binds each `LD_LIBRARY_PATH`
directory into its bubblewrap sandbox, so the sandboxed web process can reach
its executable and its libraries.

These variables must not reach a host app. `whelk-webkit.sh` keeps the
environment that the host started the image with, in `WHELK_HOST_ENVIRONMENT`.
The client opens each link through `host_launch::open_uri`. That function gives
the host app the kept environment, so a browser does not load the libraries,
the GTK modules or the `GDK_BACKEND` of the image. The hook reads
`/proc/$$/environ`, which keeps the start environment of `AppRun`, so the order
of the hooks does not change the result.

The WebKitGTK sandbox stays on. It needs `bwrap` and `xdg-dbus-proxy` on the
host, at `/usr/bin`, because the library names those paths too. The artifact
view keeps its content filter, which blocks every load, and its ephemeral
network session.

The script refuses to build when WebKitGTK does not ship a helper it expects,
or when the library names the helper directory other than once.

### The package list

`scripts/appimage-packages.py` reads the AppDir and finds the Debian package
that owns each file. It refuses a file that no package owns, unless this
repository writes that file. The build writes the list to
`Whelk-<version>-x86_64.AppImage.packages.txt`: one line for each package, with
its version, its source package and the source version. The `release-linux`
lane publishes the list before the AppImage and the pointer, with its own
signed digest. `NOTICES.md` points the source of each bundled library at this
list.

A library that the build makes from source has no Debian package. The list
names it by its file, its upstream version, its source and the source version,
for example `libtiff.so.6 4.7.0 tiff 4.7.0-3+deb13u3`.

### The image carries no GPL-only library

GTK 4 links `libtiff.so.6` and `libcairo-script-interpreter.so.2`. The Debian
build of each links a library under the GPL-2.0 or later only: JBIG-KIT
(`libjbig.so.0`) and LZO (`liblzo2.so.2`). No GPL-only library ships in the
AppImage, which is a BSL 1.1 application (the maintainer, 2026-10-04). Thus
`scripts/build-appimage-libs.sh` builds the two libraries from source, before
`linuxdeploy` runs:

1. It downloads each source that `linux/packaging/appimage-libs.pin` names. It
   stops when a download has a different SHA-256 from the pin.
2. It builds libtiff at the version that Debian 13 ships, with the patches of
   the pinned Debian source package, and with `--disable-jbig`.
3. It builds cairo at the version that Debian 13 ships, with `-Dlzo=disabled`,
   and keeps only `libcairo-script-interpreter.so.2`.
4. It compares each build with the Debian library on the build host. The build
   stops when the soname differs, when the build does not export a symbol that
   the Debian library exports, when the build does not link a library that the
   Debian library links, other than the GPL-only one, or when the build links a
   GPL-only library.

`scripts/package-linux.sh` puts the two builds in `usr/lib/` and their license
texts in `usr/share/doc/whelk/libraries/`. It runs `linuxdeploy` with the
builds first on `LD_LIBRARY_PATH`, so `linuxdeploy` resolves GTK 4 against them
and does not copy the Debian builds or the GPL-only libraries. Then it reads
the package list, and it stops the build when the list names a package in
`GPL_ONLY_PACKAGES`: today `libjbig0` and `liblzo2-2`.

The libtiff build does not decode a TIFF that has JBIG compression. It decodes
the other TIFF compressions that the Debian build decodes. The cairo script
interpreter does not read LZO-compressed data in a cairo script.

**The pin does not follow Debian.** A new Debian security release of `tiff`
does not change the image until a person moves `TIFF_DEBIAN_VERSION`, its
snapshot and its SHA-256 in the pin.

### The channel is in the path

The Linux client goes out on every channel. The download path names
the channel: `linux/nightly/`, `linux/beta/` and `linux/live/`. No lane
publishes any other channel. `scripts/package-linux.sh` refuses every other
value, and it refuses a run with no `--channel`.

The segment is necessary. `main` declares the next live version, so the
nightly, the beta and the live release of one version use the same version
segment. With one prefix for all three, they would have one bucket key. The
last run would then replace the live download. It would also replace the
pointer from which the site's download commands are generated.

`train.py set-versions` bumps `linux/Cargo.toml` with the other artifacts. It
also writes the AppStream `<release>` entry, as a development entry while
`main` works toward the version. After a live cut, `train.py appstream-entry`
dates the entry of the released version on `main`.

### Each build has its own path

The channel segment separates `nightly`, `beta` and `live`. It does not
separate two builds of one version on one channel. Without the build in the
path, each nightly of `2026.10.0` writes `2026.10.0` and replaces the nightly
before it. Two betas of one version do the same. On
2026-10-07 the beta `beta-2026.10.0-1359` replaced the files of beta 1323 at
the same path, so the install page gave a digest that the file no longer had.

So the release segment names the build on `beta` and `nightly`:
`linux/beta/2026.10.0-1359/`. `scripts/train.py release` writes the segment
from the ref of the run. A beta takes the build from its tag, and a nightly
takes the build number of the run. A `live` release keeps the plain version,
`linux/live/2026.10.0/`, because one version has one live release. Each
release lane passes the segment to `publish-to-r2.sh` and to
`channel-pointer.py`, so the `version` that a pointer names is the segment of
its URLs. Thus a file never changes under a path that a pointer or a page
names.

`package-linux.sh --build <suffix>` adds the build to the segment, such as
`-1359`. The file name keeps the plain version, `Whelk-2026.10.0-x86_64.AppImage`.

`channel-pointer.py` orders `2026.10.0-1359` above `2026.10.0-1323`, and a
pointer written before the build was in the path below both. It refuses to
replace a later build with an earlier one.

### The channel pointer

`tui/<channel>/latest.json` has the same version and a `platforms` map.
That lane ships two binaries, not one: `linux-x86_64` and `macos-universal`.
Each has its own `url`, `sha256` and `size`. A run with no macOS artifact names
only the platform that it published.

`linux/<channel>/latest.json` is an unversioned object. It names the newest
release on that channel.
`xtask build-downloads` reads it to write the install commands on the
site. Without it, the page would have a version-pinned URL that a person typed.
That URL becomes incorrect at the next run on that channel, and the next person
who uses it finds the error.

**Each channel has one pointer, and that separation gives the channel its
meaning.** A beta pointer that names the live build would put the live release
on the beta download commands of the site. Both builds use the same version, so
nothing after that step would see the error.

It is a pointer, not a download. The commands that it generates include the
digest, so the person who runs them verifies the file.

**`xtask build-downloads --check` reads only what the committed page names.** It
reads the URL and the digest of each download from the page. Then it gets the
`.sha256` beside each URL, and fails when a digest differs or a file is absent.
It does not read a pointer. Thus a release after the commit cannot make `main`
red: the later build is at its own path, and the files that the page names do
not change. The page names the older build until a person runs
`xtask build-downloads` with no flag and commits the result. The check also fails
when the block is not what the script writes from the URLs and digests on it.

`publish-to-r2.sh` writes it through `channel_pointer_for`, not
`remote_path_for`. `remote_path_for` always makes `kind/release/basename`. Two
functions exist so that one of them can never write an unversioned key by
accident.

### What the lane proves, and what it does not

**The lane starts the AppImage on Ubuntu 24.04 before it publishes it.**
Ubuntu 24.04 is the oldest host that the Linux client supports.
The setup step runs `scripts/start-appimage.sh --prepare
docker.io/library/ubuntu:24.04 localhost/whelk-start-appimage:ubuntu-24.04`. It
makes a buildah container from that image, with chroot isolation, as
`release-server` does. It installs Xvfb, D-Bus and the libraries that
`linuxdeploy` leaves to the host, from its own lists, and commits the result as
a local image. apt retries each fetch five times. The run step starts the
AppImage with `--in` on that local image, so the start downloads no package. A
mirror that does not answer fails the setup step, not the start after a good
build. A run that publishes a staged AppImage does not start it, so its setup
step makes no image. Then the start does two checks:

1. It extracts the image and runs `ldd -r` on each ELF file in it. A library
   that is not found, or a symbol that does not resolve, stops the lane. This
   check also covers files that the start does not load, such as the WebKit
   helpers and the GStreamer modules.
2. It starts the AppImage under Xvfb and `dbus-run-session`, with
   `APPIMAGE_EXTRACT_AND_RUN=1`. The runtime extracts the image and runs
   `AppRun` with the hooks in `apprun-hooks/`, which is also what a
   repackaged install runs. The client must map a viewable window with the
   title "Whelk" and stay up for 15 seconds.

**The build host is newer than the oldest supported host.** The lane builds on
Debian 13. `linuxdeploy` does not bundle the libraries on its excludelist, so
the host supplies them. The libgcrypt of Debian 13 calls symbols that the
libgpg-error of Ubuntu 24.04 does not have. Thus `package-linux.sh` passes
each library in `FLOOR_LIBRARIES` to `linuxdeploy` with `--library`, which
bundles it in spite of the excludelist. Today that list is `libgpg-error.so.0`
only. When the check finds another library, add it to that list.

The check does not prove these items:

- It does not open a web view, so it does not prove that the WebKit sandbox
  starts. That sandbox needs `bwrap` and `xdg-dbus-proxy` on the host.
- It does not start the AppImage on any distribution other than Ubuntu 24.04.

## The source is published in one place

Whelk is open core. The source is public at `https://github.com/getwhelk/whelk`
(ADR-0193). That repository is the one place where the source is published.
Every artifact that a release lane publishes is a build: a signed app, a signed
binary, a container image.

**The hazard is a release lane that uploads a source tarball to
`downloads.getwhelk.com`.** That bucket is anonymous by design, because a
download that nobody can get is not a download. A tarball there is a second
copy of the source that nobody reviews. It can also carry a path that the public
tree does not hold, such as the Enterprise module. `xtask lint-no-source` stops
this. Tenet 8 in `docs/agent-rules/tenets.md` specifies its two deny-by-default
halves.

State the reach of a control exactly, and never more. People read this document
and CLAUDE.md before they write code. If a document says a control is stronger
than it is, a later session trusts that claim and does not check it.

The lanes make no GitHub release. R2 is the published record of the builds,
and the repository is the record of the source.

**"Reproducible path" was the reason, and that reason expired.** A build from
source was the honest macOS channel only while no Developer ID certificate
existed to sign a binary. That certificate now exists, so the binary is the
macOS channel. The source is public under the open-core licenses.

`xtask lint-no-source` enforces this by the shape of the artifact, not by a
list of forbidden names. It has its own test cases. If this rule fails, an
unreviewed copy of the source goes to the public. Thus review alone must not
enforce it.

## Staged rollout

A production Play release goes to **10% of the track by default**, not to all
users. `scripts/play-upload.sh` reads `ROLLOUT_FRACTION`. An empty string
releases to all users. A person must set that value on purpose. It is not the
default.

If a rollout is bad, halt it in Play Console. A halt stops the release for new
users. It does not remove the release from users who already have it. That is
the reason to start small. It is not a reason to skip the halt.

Testing tracks have no staged rollout. Play sends to the full tester list in
both cases.

## When a Play track assignment fails

**Run the release again.** Nothing published, and the `versionCode` is still
available.

A Play publish is one **edit**:

1. Open the edit.
2. Upload the bundle.
3. Assign the track.
4. Commit the edit.

`scripts/play-upload.sh` exits on a track failure, before the commit. Play
discards an uncommitted edit and everything in it. Thus
`uploaded versionCode N` is a success that the script reports from inside a
transaction that it then abandons. The number in that line is still available.

Until 2026-08-15, this section said the opposite. The error message of the lane
also said the opposite, through three revisions. It said that the bundle was in
Play and needed only a new assignment. **That was false.** The 2026.8 beta cut
logged `uploaded versionCode 634`. Play Console shows twenty bundles. The
highest is 625. It shows no 634 and no `2026.8.0`.

Read the status before you run the release again. A `5xx` is a server error in
Play, and a new run is the correct action. A `401`, `403` or `404` is about the
service account or the track. A new run fails the same way until you repair
that. `play-upload.sh` names which of the three applies.

### What `Assign a Play track` is for

Use it for a bundle that Play **actually holds**:

- a bundle committed onto the wrong track
- a bundle that a person uploaded by hand
- a bundle that a run committed and then failed at a later step

A new build cannot recover these, because Play has used the `versionCode`.

Dispatch `play-assign-track.yml` with `version_code` and `track`:

```bash
gh workflow run play-assign-track.yml -f version_code=2713 -f track=alpha
```

The job uploads nothing. It reads `PLAY_SERVICE_ACCOUNT_JSON` from the GitHub
Actions secrets, so `scripts/play-upload.sh --assign` does not run from a
laptop. The job waits for the maintainer in the `store` environment. It has no
`concurrency` group. A Play edit is a transaction, so start one run at a time.
