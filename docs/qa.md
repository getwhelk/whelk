# QA and quality engineering

This document says what Whelk tests, what it does not test, and what changed
here.

An evaluator's engineer and a QE candidate ask the same question: how do you know
that it works? The honest answer has three parts. The third part is the list of
things that nothing here proves.

## What exists today

Whelk has approximately 1700 automated tests. They run in GitHub Actions as
jobs with path filters. Thus a change to the site does not run the Android suite.

**These counts are a snapshot, and nothing checks them.** This document says
elsewhere that a count in prose goes stale after a commit by somebody else. That
statement applies here too.

The counts stay because the shape of the suite is the important point. A reader
needs an order of magnitude. Count the tests again, and do not trust these
numbers:

```bash
grep -rho '@Test' WhelkKit/Tests | wc -l          # and WhelkTests/
grep -rho '#\[test\]' whelk-core --include='*.rs' | wc -l
grep -rho '@Test' $(find android -type d -name androidTest) | wc -l
```

| suite                | count | what it covers                                             |
| -------------------- | ----- | ---------------------------------------------------------- |
| `WhelkKit`           | 502   | The event model, the SSE parse, the adapters, persistence. |
| `WhelkTests`         | 176   | Logic that needs the whelk-core FFI, and wire parity.      |
| `WhelkUITests`       | 11    | The app end to end, on an iOS simulator.                   |
| Rust crates          | 584   | The core, the hub, connectors, tools, the sandbox, ACP.    |
| Android unit         | 196   | The Kotlin half, including the wire-parity suite.          |
| Android instrumented | 106   | Storage and encryption, on an emulator.                    |
| Bun services         | 143   | The eval harness, the relay, the account service.          |

Three properties are more important than the count.

**One wire format, with shared fixtures as the proof.** Swift, Rust and Kotlin
load the same `samples.jsonl` and pin its line count. A new event causes a
failure in all three suites, and the three failures are the to-do list. Three
languages read a stored log, so each language must decode what the others
write.

**The gates have their own tests.** Each gate in `xtask/` keeps its cases as
cargo tests, and `scripts/gates.sh` runs them before `xtask gates`. The release
tools that stay in `scripts/` run their cases behind `--self-test`. A checker
has more states than the code that it checks.

**Each lane runs where its tool exists.** The formatting gate runs on macOS,
because `swift-format` cannot exist on the Ubuntu lint runner. A gate on a
runner without its tool reports success and checks nothing.

## The three things asked for

### 1. The eval harness against a live model

**The gap was not the model. The gap was the socket.**

`eval/` scores local models for each capability. Each test in it injected a
scripted `Complete` function. That is the correct seam for the grade logic.
But it also left two functions with no coverage: `endpointComplete` and
`listModels`. These two functions talk to software that Whelk did not write.

A fake that this repository writes cannot disagree with the code that calls it.
Thus a mistake in the request body did not cause a test failure. Hours later, it
caused a confusing run against a real hub, and the run looked like a bad model.

`eval/endpoint.test.ts` starts an HTTP server and sends the real client to it.
The test proves the client half of the contract:

- The request has the model, the messages, `stream: false` and
  `temperature: 0`. The last two are necessary for a scorecard. A temperature
  above zero makes a score into a sample.
- The client wraps each tool as `{type, function}`. The definition in a probe is
  the inner half. If the client sends it raw, an endpoint ignores the tool. The
  model then looks unable to call a tool.
- A probe with no tools sends no `tools` key. The empty case is the important
  case. A server that gets `tools: []` can change to its tool-call prompt
  template.
- The client sends a key as a bearer. If there is no key, the client sends no
  header.
- A non-2xx response causes a throw that names the model, the status and the
  body. If the client drops a turn, the turn scores as a bad answer.

For each test, a deliberate fault in the client made the test fail. That
failure is the proof of the test.

**This test does not score a model.** A score needs GPUs. Thus scoring is a
command that Duncan runs on the hub, not a CI job. `eval/README.md` says this,
and that text did not change.

**At first, one test was a decoy.** It called the client with no tools at all.
Any guard skips `undefined`, so the test passed against the correct code and
against the broken code. The test now sends an empty array, which is the case
that the guard exists for. A test that cannot fail is worse than no test,
because the count includes it.

### 2. Real-device end-to-end

**This item is not cheap, and it is not done.**

What runs today:

- 11 XCUITests drive the full iOS app on a simulator.
- 106 Android instrumented tests run on an emulator.

A simulator is not a device. A simulator does not prove these behaviors:

- The Keychain accessibility classes work correctly under a real lock screen.
- The app continues to run after a real memory warning.
- A real APNs push wakes a real phone.

The cheap options got an examination. None of them gives real-device coverage:

- A **device farm** is a third-party service and a recurring cost. It is also
  the only real answer.
- **TestFlight** puts real builds on real devices. Nothing automates it. Thus it
  is a manual pass, not a lane.
- A **self-hosted runner** with a phone on a desk is possible. It needs
  hardware, a runner that Duncan maintains, and a device that stays unlocked
  and charged. That is an operating cost, not a cheap gain.

Thus this coverage is intentionally absent. This document records the gap
because a green CI board looks like device coverage, and it is not.

The wake path is the most important case. It ends at APNs and a real phone.
Nothing in CI touches APNs or a real phone.

### 3. Synthetic monitoring

**Nothing asked whether the deployed surface answers.** Each other check asks
whether the code is correct. Somebody can delete a Worker. A route can
disappear. A certificate can expire. In each case, all tests stay green while a
person sees nothing.

A scheduled `monitor` job probes three public surfaces one time each day:

| surface | probe                                 | alive means |
| ------- | ------------------------------------- | ----------- |
| site    | `https://getwhelk.com`                | 200         |
| account | `https://account.getwhelk.com/health` | 200         |
| relay   | `https://relay.getwhelk.com/`         | 405         |

The 405 from the relay is intentional. The relay serves one route behind a
shared secret, so a monitor must not have a credential for it. The first line
of the Worker sends the 405. Thus a 405 proves DNS, TLS, the route binding and
the isolate.

The monitor tries each surface two times before it reports. When a surface
does not give the expected status, the `monitor` job of `monitor.yml` fails.
The red run in GitHub Actions is the notification.

**This monitor is not telemetry.** Tenet 1 controls what the product collects
from its users. This monitor makes unauthenticated requests to the endpoints of
Whelk and reads a status code. The tenet forbids a hosted monitoring service,
because that service puts a third party in front of the endpoints.

**The limits of the monitor:**

- The job runs one time each day, at 00:00 UTC. Thus an outage can continue
  for up to a day before a run sees it.
- The monitor finds a sustained outage. It does not measure uptime. A
  percentage from these runs measures the scheduler.
- A red run is visible only to a person who reads the runs in GitHub Actions.

## Return a development build to first run

This section helps a person who examines the onboarding and the setup flow
manually. Somebody asked this question, and the other documents did not answer
it. Thus the answer is here.

### The flag, which is the correct tool

**Each build accepts `-whelk-reset`**, and a release build accepts it too. The
flag replaces the database and the keychain with in-memory copies. Thus the
launch starts at first run, and the real record and the real API keys do not
change. Set the flag in the scheme under
`Run → Arguments → Arguments Passed On Launch`, or give it directly:

```bash
/path/to/Whelk.app/Contents/MacOS/Whelk -whelk-reset
```

`-whelk-setup-preview <n>` opens the flow **on step n**. It needs
`-whelk-reset` next to it. Without a number, it opens on the first step. It
lets a person examine each step, not only the first step.

`-whelk-seed-broken-seal` writes one conversation with a broken seal, so a
person can examine the notice and its actions. It works only in DEBUG builds.
It needs `-whelk-reset` and `-whelk-seed-server` next to it, or the app ignores
it.

**The flag clears `UserDefaults`, and that half is permanent.**
`WhelkApp.prepareLaunch()` removes each key in `SettingsKeys.all`, and
`completedSetupFlow` is one of these keys. It removes them **before** the app
builds the environment. Thus a fresh roster cannot adopt the agent address of a
previous run.

These settings do not come back on the next normal launch. The removed
settings are:

- The system prompt.
- The model pins for each task.
- The pi host and workspace.
- The image server.
- The appearance.

That loss is what a reset is. Know it before you use the flag on a machine with
settings that you want to keep.

The record is the other half, and the flag does not change it. Quit the app and
start it normally, and each conversation shows again.

**The real problem is that the flag can fail silently in two ways.** From the
outside, the two failures look the same: the app opens on the existing record,
as if you gave no flag.

- **`open Whelk.app` does not send arguments.** Use
  `open -a Whelk --args -whelk-reset`, or run the binary inside the bundle
  directly.
- **A second launch of a running app is an activation**, not a launch. macOS
  moves the existing instance to the front and does not read the new arguments.

There were three failures. In the third, a release build ignored the flag,
because `isResetLaunch` was inside `#if DEBUG`. The build that people install
accepted the argument and did nothing with it. That failure is the reason for
this section. The fix is in, and this note stays because a nightly from before
that date still has the old behavior.

On a DEBUG build, the app prints `whelk: reset launch` when the flag has an
effect. If the console does not show that line, one of the two failures above is
the cause. Deleting files does not change that cause.

### The full wipe, when the flag is not sufficient

Quit the app first. The record keeps the database open. If you delete the file while a
connection is open, a companion file stays behind.

```bash
# The record, and everything it leaves beside itself. The glob is deliberate:
# `WhelkRecord.companionPaths` lists `-journal`, `-wal` and `-shm`, because the
# record is in WAL mode.
rm -f ~/Library/Containers/app.whelk.Whelk/Data/Library/Application\ Support/Whelk/whelk.sqlite*

# Every preference, including completedSetupFlow.
defaults delete app.whelk.Whelk

# The Keychain. One `security` call deletes one item, and there is one per
# server or host, so each service is drained rather than asked once.
for service in app.whelk.server-api-key app.whelk.license app.whelk.agent-server \
               app.whelk.pi-key app.whelk.pi-passphrase app.whelk.pi-hostkey \
               app.whelk.team-policy app.whelk.seat; do
  while security delete-generic-password -s "$service" >/dev/null 2>&1; do :; done
done
```

**You cannot reverse the Keychain step.** `app.whelk.server-api-key` holds the
API keys. It also holds the database key, under the account
`whelk.database.key`. Thus, after you delete it, a kept copy of the old
`whelk.sqlite` becomes unreadable. That is the correct behavior of at-rest
encryption. Know it before you run the step.

## Prove the work user on a Mac

On macOS, Whelk Server runs Work commands as the user `_whelkwork`.
`docs/server-api.md` section 8 describes the user, the sudo rule and the file
access. The tests that need the user run only where it exists. Each one skips
with a line on stderr when the user is absent.

1. Run `whelk server install`, or `whelk-server/packaging/install-launchagent.sh`.
2. Make sure that `sudo -n -u _whelkwork /usr/bin/true` exits 0.
3. Run the tests with the user required:

   ```bash
   WHELK_SANDBOX_REQUIRED=1 WHELK_WORK_USER_REQUIRED=1 \
     cargo test -p whelk-sandbox -p whelk-tools -p whelk-server
   ```

`WHELK_WORK_USER_REQUIRED` makes a skip into a failure. Set it only on a
machine that must have the user.

To remove the user, run `whelk server uninstall`. The uninstall removes the file
access first, then the sudo rule, the user, the group and the home.

## Capture the store screenshots

The App Store set went stale, and nobody saw it. The images that were live on
2026-09-01 came from 6 August, before the 1.0 launch. One image showed body text
from the app with the retired server name two times in one sentence. All images
in the set were dark, but the app is light-first. The images were not the cause.
The capture was a manual job, so somebody did it one time and did not do it
again.

Run one command to make the whole set again:

```bash
scripts/capture-store-screenshots.sh
scripts/capture-store-screenshots.sh --devices "iphone ipad" --out /tmp/shots
```

The script does these steps:

1. It starts `mock-server` on 41234 when that port is free.
2. It starts `mock-server-api` on 41246, and it makes a `whelk://pair` link for
   it.
3. It makes a simulator of its own for each slot, named `Whelk Store <device>`.
   Another test run cannot then drive the same simulator.
4. It sets light mode, the 9:41 status bar and the keyboard setting on each
   simulator.
5. It runs `WhelkUITests/StoreScreenshotCapture.swift` on each slot.
6. It frames each capture with `scripts/frame-screenshots.swift`.

The framed PNGs are in `build/store-screenshots/<slot>/`. The raw captures are
in `<slot>/raw/`, and the logs are beside them. The default slots are `iphone`,
`duo-outer`, `ipad` and `mac`. `duo-inner` is a slot too, but it is not a
default (see below).

| Slot        | Device                | Size      |
| ----------- | --------------------- | --------- |
| `iphone`    | iPhone 17 Pro         | 1206x2622 |
| `duo-outer` | iPhone Duo, closed    | 1398x2034 |
| `duo-inner` | iPhone Duo, open      | 2007x2853 |
| `ipad`      | iPad Pro 13-inch (M5) | 2064x2752 |
| `mac`       | The Mac window        | 2880x1800 |

**The test skips unless `WHELK_CAPTURE` gets to the runner.** Thus the suite
spends 0.1 seconds on it. Only the `TEST_RUNNER_` prefix moves a value into the
process of the simulator. The script sets `TEST_RUNNER_WHELK_CAPTURE`,
`TEST_RUNNER_WHELK_CAPTURE_DIR` and `TEST_RUNNER_WHELK_CAPTURE_PAIR_URL`.

`testCaptureStory` tells one story, best feature first:

1. `01-arm`: the arm sheet, with the task for the agent.
2. `02-approval`: the approval card for a test run.
3. `03-command-output`: the live output of that run.
4. `04-child-sessions`: a delegate call with two child sessions.
5. `05-chat`: a chat with the model the person runs.
6. `06-list`: the conversation list.
7. `07-sync`: cross-device sync after Sync now.

The capture writes each image as `<name>.png` into `WHELK_CAPTURE_DIR`, and it
attaches it to the result bundle too. A failure writes `failure.png` and
`failure.txt`, the hierarchy of the app at that moment.

**The mocks write store copy, and no gate reads it.** The chat shot shows
`CANNED_REPLY` from `mock-server/src/inference.rs`. The Work shots show the
`!test` and `!delegate` turns of `mock-server/src/server_api.rs`, which a
plain phrase also starts ("run the tests", "in parallel"), so no magic string
shows in a store image. `xtask lint-copy` does not read either mock. Keep each
sentence free of any claim that the tenets do not support, as on a marketing
surface.

**The chat model id is the one the capture seeds.** The mock answers any model
id and names it in the reply, so the shot shows `qwen3-30b-a3b` and not a mock
name.

**The iPhone Duo inner display does not capture.** The simulator starts closed,
so the inner display is black, and only the Device menu of Simulator opens it.
`simctl` has no fold command. On the open display, XCUITest never gets the idle
signal of the app, and `simctl io screenshot` hangs there too. Thus
`duo-inner` is not a default slot. Split View, two sessions side by side and the
tabletop layout on that display need the maintainer's device. The `duo-outer` slot frames display 0, the cover
display.

## Frame the captures

`scripts/frame-screenshots.swift` makes the frame of the store set. The frame
has these parts:

- The Paper ground.
- The caption in Fraunces.
- The accent hairline under the caption.
- The capture, inset behind a 2px accent border.

The script reads a `WHELK_CAPTURE_DIR`, or an export of
`xcrun xcresulttool export attachments`. It writes one PNG for each capture, at
the size of the capture. Thus the framed image has the size that the store
accepts. On the iPhone Duo, give `--display <n>` to select the lit display.

```bash
swift scripts/frame-screenshots.swift --shots shots --out framed
```

The script refuses a portrait capture with a size that is not a store slot. It
names the correct sizes. The store rejects a resized image at upload, not at the
time somebody made it, so the script stops the error early.

The script scales a Mac window into the 2880x1800 Mac canvas. Give
`--canvas mac` on that run, so that you select the canvas and the script does
not guess it from the shape of the window. The script registers
`Whelk/Resources/Fonts/Fraunces72pt-Light.ttf` from the checkout. Thus, when
you run it from a different location, give `--repo`.

**The captions are store copy in
`store/app-store/<locale>/screenshot_captions.txt`**, one `<capture>: <caption>`
line for each capture. `xtask lint-copy` reads every file in `store/`, so it holds
the captions to the copy rules. `--locale` selects the language, and `en-US` is
the default. The maintainer proves each caption before upload.

## The Mac set

`WhelkUITests` builds for iOS and macOS. Thus the same story captures the Mac
app. Two things are different on macOS, and the test has a branch for each.

On macOS, `XCUIScreen.main.screenshot()` captures the full display, with the
desktop behind the app. Thus the Mac path captures `app.windows.firstMatch`. The
framing script scales the window into the store canvas, so no step must set the
size of a window.

On macOS, Settings is a `Settings` scene, not a button in the list header. Thus
the test opens it with command comma and closes it with command W.

The Mac slot builds with `CODE_SIGN_IDENTITY="-" CODE_SIGN_STYLE=Manual
CODE_SIGNING_ALLOWED=NO`, the three arguments that the Apple CI job
gives for the macOS app tests. Without them, the embedded
`WhelkTunnel` cannot sign against a local development profile.

**The Mac slot needs Automation Mode.** macOS runs a UI test only when
Automation Mode is on, and turning it on asks for the password of the person at
the Mac. Without it, the run stops with "The test runner hung before
establishing connection". Run the `mac` slot at the Mac, or turn Automation Mode
on one time with `sudo automationmodetool enable-automationmode-without-authentication`.

**No CI lane runs the store capture.** The macOS job uses the `WhelkTests`
scheme, which does not include `WhelkUITests`, and the capture skips without
`WHELK_CAPTURE`.

## Capture the Google Play screenshots

`scripts/capture-play-screenshots.sh` makes the Google Play sets from the
Android app. One command makes all of the sets:

```bash
scripts/capture-play-screenshots.sh
```

The script does these steps:

1. It builds whelk-core for `arm64-v8a` and the `play` debug app and test APKs.
2. It starts the two mock servers on ports 41434 and 41435. These ports are not
   the usual ports, so the run does not use a mock that another session started.
3. For each profile, it boots an emulator with no window and sets the display.
4. It clears the app data and runs `PlayScreenshotCapture`, which drives the app
   through the accessibility tree and saves a PNG at each surface.
5. It pulls the PNGs and frames each set with `frame-play-screenshots.swift`.

| Profile      | Emulator           | Display                                   | Set          |
| ------------ | ------------------ | ----------------------------------------- | ------------ |
| `phone`      | `whelk-pixel10pro` | 1280x2856                                 | `phone`      |
| `tablet7`    | `whelk-tablet`     | 1200x1920 at 320 dpi                      | `tablet-7`   |
| `tablet10`   | `whelk-tablet`     | 2560x1600                                 | `tablet-10`  |
| `fold`       | `whelk-fold`       | Half open and turned, the tabletop layout | `tablet-10`  |
| `chromebook` | `whelk-tablet`     | 2560x1440 at 320 dpi                      | `chromebook` |

The script makes `whelk-fold` from the `pixel_9_pro_fold` profile if it is
missing. No desktop system image is installed, so the Chromebook set comes from
the tablet emulator at a 16:9 size. `WHELK_PLAY_PROFILES` selects profiles,
`WHELK_PLAY_SKIP_BUILD=1` uses the APKs that are there, and
`WHELK_PLAY_PHONE_AVD`, `WHELK_PLAY_TABLET_AVD` and `WHELK_PLAY_FOLD_AVD` name
other emulators.

The framed sets go to
`android/app/build/play-screenshots/framed/<locale>/<set>/`. Each image is a
24-bit PNG with no alpha. The portrait sets are 1440x2560 and the landscape sets
are 2560x1440. The frame removes the status bar and the navigation bar, so no
clock or battery shows.

**The captions are store copy.** They are in
`store/google-play/<locale>/screenshot_captions.txt`, and `xtask lint-copy` reads
them. `store/google-play/screenshot_sets.json` names the shots of each set. A new
listing language is a new folder with a captions file. The app in the image
stays in the language of the emulator.

**The mock text is store copy too, and no gate reads it.** The capture starts
the mock Whelk Server with two aliases, so the prompts on the images have no magic
string. "Run the tests" runs the `!test` path, which streams `cargo test` output
after the approval. "Audit the error handling" runs the `!delegate` path. The
output lines and the child answers are in `mock-server/src/server_api.rs`.

**The test skips unless `whelkCapture=1` gets to the runner.** Thus the
connected suite spends no time on it. The seed turns off "Block screenshots and
screen recordings", because the app blocks screen capture by default.

**The images show the mock address.** The permission card and the arm sheet
show `10.0.2.2`, which is the address of the host from the emulator. Read those
images before they ship.

## The marketing-site captures

`WhelkUITests/SiteScreenshotCapture.swift` makes the dark macOS captures for the
marketing site. It works the same way as the store capture. It drives the app
against the mock server and captures each window with `screenshot()`. Thus the
image is the window alone, with no desktop and no shadow. It is for macOS only.
It skips unless `WHELK_SITE_CAPTURE=1` gets to the runner.

`testCaptureChatDark` and `testCaptureSettingsDark` seed the mock, so start the
mock first. This run needs no signing arguments, unlike the store capture. The
macOS UI-test runner injects into a signed app. The `CODE_SIGNING_ALLOWED=NO`
of the store block stops that injection here, so do not use those arguments.

```bash
scripts/mock-server.sh start

TEST_RUNNER_WHELK_SITE_CAPTURE=1 xcodebuild test \
  -project Whelk.xcodeproj -scheme Whelk -destination 'platform=macOS' \
  -only-testing:WhelkUITests/SiteScreenshotCapture \
  -resultBundlePath site.xcresult

xcrun xcresulttool export attachments --path site.xcresult --output-path shots
```

`cwebp` changes the exported PNGs into the committed WebP. The `width` and
`height` on each `<img>` in `site/*.html` must match the WebP of that line.
Otherwise, the browser distorts the image:

```bash
cwebp -q 80 shots/site-04-chat.png -o site/img/macos-chat.webp
```

`-appearance dark` selects the dark appearance through `UserDefaults`. The
DEBUG-only `-whelk-window-size WxH` sets the content size of the window, so a
short onboarding screen fills its frame. The window has a minimum height of
approximately 820 points. A smaller value increases to that minimum.

**The armed capture needs a live agent.** `testCaptureArmedDiffDark` skips
unless `WHELK_OPENCODE_URL` points to a running `opencode serve`. The armed Work
state comes from the event stream of the agent, and no mock sends that stream.
The agent runs commands and edits files in its own working directory. Thus run
it against a throwaway checkout. The permission configuration of the agent, not
Whelk, decides whether an edit stops for approval.

**These images and their captions are shipped marketing, and only review
controls them.** No gate reads them. Before you commit, use `git checkout` to
revert each file that an agent edited during the armed capture.

## Measure client speed

Each client measures three things: launch, the open of a long conversation,
and the frame time while a reply streams. Each measurement uses the same log: 2,000
messages that alternate user and assistant, with 12 sentences in each message.
The streamed reply is about 20 KB. The board holds the baselines. Each speed
task records its number, the machine and the command.

No measurement runs in CI. Each one prints numbers that depend on the machine,
so a lane cannot judge them. Run a measurement before and after a change, on the
same machine.

### whelk-core, the record, sync and the terminal client

These are ignored Rust tests that print p50 and p90. They use no benchmark
library, because the tests already give the distribution that the speed tasks
name. Always use `--release`.

```bash
cargo test --release -p whelk-core --test fold_cost -- --ignored --nocapture --test-threads=1
cargo test --release -p whelk-record --test append_cost -- --ignored --nocapture --test-threads=1
cargo test --release -p whelk-sync-fold --test sync_cost -- --ignored --nocapture --test-threads=1
cargo test --release -p whelk-tui render_cost -- --ignored --nocapture --test-threads=1
```

- `fold_cost` folds the full log, one delta over it, and one delta late in a
  20 KB reply. It prints the size of each patch. It also times the markdown
  parse of a 20 KB answer with code, as a full parse on each flush and as a
  parse of only the open block.
- `append_cost` times one append and one batch at 10,000 events. It also times
  the open, the read and the seal check of that record. The seal check runs as
  two reads and as the one pass that each client now uses.
- `sync_cost` applies one 500-event page. It also pushes and pulls 5,000 events
  through a loopback server.
- `render_cost` in the terminal client draws on a 120 by 40 test backend.

### Linux

The client logs three intervals in the GLib domain `whelk-speed`: launch to the
first frame, the open of a conversation, and each transcript wake.

```bash
G_MESSAGES_DEBUG=whelk-speed whelk-linux
```

An ignored test draws the long log in a GTK window. It needs a display. In the
`linux-client` image, install `xvfb` and run it under `xvfb-run`:

```bash
cd linux
xvfb-run -a cargo test --release render_cost -- --ignored --nocapture --test-threads=1
```

Xvfb draws in software, so its frame times are higher than on a desktop.

### Apple

The app marks four `OSSignposter` intervals in the subsystem `app.whelk.Whelk`
and the category `speed`: `OpenRecord`, `OpenConversation`, `FlushToFrame` and
`MarkdownParse`. `FlushToFrame` ends when SwiftUI runs the update of the
conversation view for the new state, before the frame commits.

`SpeedUITests` skips unless `WHELK_SPEED=1`. It needs a mock server with the
`!long` trigger. In a DEBUG build, `-whelk-seed-long-conversation <n>` writes the
long log. It works only with `-whelk-reset` and `-whelk-seed-server`.

```bash
scripts/mock-server.sh start
TEST_RUNNER_WHELK_SPEED=1 xcodebuild test -project Whelk.xcodeproj -scheme Whelk \
  -destination 'platform=iOS Simulator,name=iPhone 17 Pro' \
  -only-testing:WhelkUITests/SpeedUITests -resultBundlePath speed.xcresult
```

`TEST_RUNNER_WHELK_SPEED_MOCK_URL` points the test at a different mock server.
XCTest gives one value for each iteration. For p50 and p90 of each interval,
record a trace while the test runs, and read it with the script:

```bash
xcrun xctrace record --template Logging --device <UDID> --all-processes \
  --time-limit 280s --output speed.trace
scripts/signpost-intervals.py speed.trace
```

`testLaunchOnTheRecord` launches with no argument, so the app opens its
encrypted record in the app container of the simulator. The other tests use the
in-memory record of `-whelk-reset`.

A launch on the simulator needs a dyld shared cache for the runtime. Without the
cache, dyld loads each system library from disk, and one launch takes seconds.
`ls /Library/Developer/CoreSimulator/Caches/dyld/` lists the runtimes that have
a cache. `xcrun simctl runtime dyld_shared_cache update <runtime>` builds one.
Record the runtime with each number.

`RecordCostTests` in the app-hosted suite times one append and a 32-event batch
at 10,000 events. It also times the apply of one 500-event sync page. It uses an
encrypted record on disk and the whelk-core seal, and it prints p50 and p90. It
skips unless `WHELK_SPEED=1`:

```bash
TEST_RUNNER_WHELK_SPEED=1 xcodebuild test -project Whelk.xcodeproj -scheme WhelkTests \
  -destination 'platform=macOS' -only-testing:WhelkTests/RecordCostTests \
  CODE_SIGN_IDENTITY="-" CODE_SIGN_STYLE=Manual CODE_SIGNING_ALLOWED=NO
```

### Android

The app marks five `android.os.Trace` sections: `whelk.open-record`,
`whelk.open-conversation`, `whelk.flush-to-frame`, `whelk.fold-flush` and
`whelk.markdown-parse`. The `macrobenchmark` module measures cold start, the
open section, and `FrameTimingMetric` while a `!long` reply streams. The app
draws its first frame before it opens the record, so the `launch` test waits
for the list. It reports `timeToInitialDisplayMs` for the first frame and
`timeToFullDisplayMs` for the open record. It runs
against the `benchmark` build type of the app. That build is release, signed
with the debug key and profileable.

```bash
scripts/mock-server.sh start
cd android
ANDROID_SERIAL=<serial> ./gradlew :macrobenchmark:connectedFossBenchmarkAndroidTest \
  -Pandroid.testInstrumentationRunnerArguments.whelkMockServer=http://10.0.2.2:41234
```

The results are in
`macrobenchmark/build/outputs/connected_android_test_additional_output/`. An
emulator is not a device. Record which one you used.

`RecordCostTest` in `:core` times the same record cases as `RecordCostTests`
on Apple. It skips unless the `whelkSpeed` argument is `1`. It logs p50 and p90
to the `whelk-speed` tag:

```bash
ANDROID_SERIAL=<serial> ./gradlew :core:connectedDebugAndroidTest \
  -Pandroid.testInstrumentationRunnerArguments.class=app.whelk.core.storage.RecordCostTest \
  -Pandroid.testInstrumentationRunnerArguments.whelkSpeed=1
adb logcat -d -s whelk-speed:I
```

The debug test build carries the debug whelk-core, so each chain step costs more
than in a release build.

## What nothing here proves

- **No third-party penetration test.** Nothing is independent.
- **No load or soak test.** No surface has a known failure point.
- **No real-device coverage.** Refer to the section above.
- **No test against a real inference server.** The eval harness proves the
  shape of the request. LM Studio, Ollama, vLLM and llama.cpp are not in CI.
- **No test against real Stripe.** The account suite uses its own fixtures.
- **No proof that the transactional email provider accepts the call from
  Whelk.** A mock cannot disagree with the code that writes it. The first real
  send is the proof.
- **No accessibility audit.** Nobody did a VoiceOver or Dynamic Type pass.
- **No localization audit.** Seven languages ship on Apple and Android. They
  have translations, but no speaker of each language reviewed them.

## What a QE would do first

Do these items in this order. The order comes from evidence, not preference:

1. **Real-device coverage for the wake path.** It has the least coverage of all
   features, and its failure is the most visible.
2. **A load test on the account service.** It has no rate limit, and each
   checkout spends about 150 ms of CPU on PBKDF2. Nothing proves its behavior
   under load.
3. **An accessibility pass.** It is a launch risk and a review risk.
4. **A first real send of each transactional message**, to a test address,
   before a person's license depends on one.
