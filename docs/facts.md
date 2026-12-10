# Facts

This file lists the facts about Whelk that many surfaces state. A surface is a
place that a person reads: a doc, a site page, a screen, in-app help, store
text, release notes, the CLI help or the Whelk Server admin UI. dg approved
each fact on 2026-10-04.

## The rule

- A change that alters a fact must update this file in the same change.
- The same change must update every surface that states the fact.
- `xtask lint-facts` refuses known false phrases on every surface in this
  repository. Its phrase table is `RULES` in that script, and its reasoned
  exceptions are `ALLOW`. The `lint` lane and `scripts/precheck.sh` run it.
- A reviewer reads this file with the diff of each change. A sentence that
  contradicts a fact must be fixed. A change that alters a fact must update
  every surface.

A phrase in `RULES` is a symptom, not the fact. When a fact changes, change
this file first. Then change `RULES`, so that the gate refuses the old
statement.

## F1. Inference tiers

A client uses these tiers, in this order:

1. Whelk Server.
2. A runtime that the operator runs: LM Studio, Ollama, vMLX, mlx-lm or vLLM.
3. The on-device model that the operating system supplies:
   - Apple FoundationModels on iOS 26 and macOS 26
     (`Whelk/Support/FoundationModelsChatSession.swift`).
   - Gemini Nano on Android, in the `play` channel only
     (`android/app/src/play/kotlin/app/whelk/ondevice/OnDeviceEngineFactory.kt`).
4. A cloud provider. This tier is opt-in, and the client badges it.

A client never downloads a model, and a client never bundles a model.

Speech to text runs on the device:

- Apple and Android use the on-device speech recognizer of the operating
  system.
- The Linux client and the terminal client use a Whisper model that the person
  supplies in `WHELK_WHISPER_MODEL`.

Source: dg, 2026-10-04.

## F2. Open core

- Whelk Server, `whelk-core`, `libwhelk`, the client core and the SDKs are
  Apache-2.0.
- The native apps are BSL 1.1.
- The Enterprise module is closed and has a commercial license.
- `LICENSE` and the path map in `REUSE.toml` give the license of each path.
  `LICENSING.md` is the same map in prose.
- A source file has no SPDX header. The one exception is
  `libwhelk/include/libwhelk.h`.
- The source is public at `https://github.com/getwhelk/whelk` (ADR-0193).
  GitHub Issues and pull requests are open to outside contributors.
  `CONTRIBUTING.md` says how to send a change, and `CLA.md` holds the
  contributor license agreement.
- Copy can say that the source is public, and can link
  `https://github.com/getwhelk/whelk` and the paths under it. That is the one
  repository that copy links. Copy links no other `getwhelk` repository and no
  other repository host.
- Retired: copy must not say that the source opens at launch, or that the
  source or the repository is not public yet.
- The Python binding is a wheel on the downloads site,
  `https://downloads.getwhelk.com/libwhelk/<channel>/<version>/`. It is not on PyPI: copy must not tell a reader to install it from PyPI by name.
- The npm packages `@getwhelk/core` and `@getwhelk/core-node` ship from the
  public download registry at `https://downloads.getwhelk.com`, which needs no
  token. Set the `@getwhelk` scope to that registry in an `.npmrc`. The retired
  registry asked for a token. Copy must not tell a reader to install
  them from `npm.pkg.github.com`.
- The `whelk-server` container image ships from `downloads.getwhelk.com`. A
  reader runs `docker pull downloads.getwhelk.com/whelk-server:<version>`. The
  image is public and needs no login. The retired host is `ghcr.io`.

Source: ADR-0145, which supersedes ADR-0143 and ADR-0088. The public source:
ADR-0193. The download
registry: WHK-1685 moved the npm packages and the `whelk-server` image off
GitHub to `downloads.getwhelk.com` (Cloudflare R2). A release job of
`release.yml` publishes them, and the download Worker serves them.

## F3. Whelk Server runs models

- Whelk Server downloads a model from Hugging Face and checks the SHA-256 of
  each file (`whelk-server/src/model_store.rs`).
- Whelk Server carries `llama-server` from llama.cpp (ADR-0144). It serves a
  GGUF model with that engine when the operator sets no engine
  (`whelk-server/src/engine.rs`). The engine is in the `whelk-llama` directory
  beside `whelk-server`, in each signed binary download and in the container
  image. `whelk-server/llama-cpp.pin` pins its source.
- The carried engine uses the CPU on every target. On Linux it also uses
  Vulkan when the host has a Vulkan loader and a driver. On macOS it uses Metal
  on Apple silicon. The container uses the CPU only. The carried engine has no
  CUDA and no ROCm.
- An engine that the operator installed wins when it is set: `ds4-server`,
  `mlx_lm.server`, or the command in `WHELK_MODEL_HOST_COMMAND`. An MLX model
  needs `mlx_lm.server`, because `llama-server` reads only GGUF.
- Whelk Server can also send requests to an upstream that the operator runs.
  The `WHELK_UPSTREAM_*` settings name each upstream.
- A client never bundles or downloads a model, and Whelk the company
  hosts no inference.

Source: ADR-0144, WHK-1396, `whelk-server/src/model_store.rs`,
`whelk-server/src/engine.rs`, `whelk-server/llama-cpp.pin`.

## F4. What is for sale

- There is no Teams tier (ADR-0139).
- Enterprise is the only paid offer. Enterprise seats are on sale through a
  self-serve checkout at `https://account.getwhelk.com/` (ADR-0189).
- The price is $25 for each seat each month, or $250 for each seat each year.
  There is no seat minimum, there are no volume tiers and there is no trial.
- Seats are the only item that costs money (tenet 6). Whelk never meters use.
  Sync and the open server stay free.
- Enterprise is a closed module that a licensed Whelk Server loads. It adds
  governance only (ADR-0140): org policy (the cloud provider kill switch, the
  connector allowlist, the autonomy ceiling and the roster lock), an audit log
  with export, and admin pages for the license status, the seat roster, the
  policy and audit search.
- Grazier Ventures LLC is the party to each sale and each license (ADR-0139).
- The account at `account.getwhelk.com` takes payment for seats and issues
  their licenses. It has no sign-in, and the app has no sign-in. It holds no
  part of the record.
- The buyer installs Enterprise in these steps: buy seats on the account, get
  the license and the pull token, download the signed module, store the
  license, set `WHELK_SERVER_ENTERPRISE_MODULE` and restart Whelk Server.
  Then the operator opens `/enterprise/admin/key` on the server, pastes the
  sealed organization key from the license email and enters the setup code.
  The module then signs the org policy.
- The account serves the module to the pull token at
  `https://account.getwhelk.com/module/<platform>`, and its signature at the
  same address with `.sig`. The platforms are `linux-x86_64`,
  `linux-aarch64` and `macos-aarch64`. The license email and
  `site/docs/enterprise.html` hold the commands.
- The one server product is Whelk Server. Retired names: Whelk Hub, Admin Server, the daemon.
- The operator command is `whelk server`, and every server setting is a
  `WHELK_SERVER_` name. Retired: `whelk hub` and the `WHELK_HUB_` names. The
  server refuses to start while an old name is set without its new twin.

Surfaces: `site/pricing.html`, `site/enterprise.html`, `site/index.html`,
`site/privacy.html`, `site/aup.html`, `site/docs.html`, `site/docs/use.html`,
`site/docs/network.html`, `site/docs/search.html`, `site/docs/enterprise.html`,
`site/support-terms.html`, `site/enterprise-terms.html`, the account root page
(`account/src/page.rs`), the license email (`account/src/email.rs`), the store descriptions under `store/`, `README.md`,
`LICENSING.md` and the Enterprise refusals in `whelk-server/src/enterprise.rs`.

Source: ADR-0139, ADR-0140, ADR-0189 (dg, 2026-11-13). WHK-1423,
`whelk-server/src/config.rs`, `whelk-cli/src/migrate.rs`.

## F5. Voice

- These surfaces use the brand voice: the site, the store text, the release
  notes and the in-app copy.
- These surfaces use ASD-STE100: `docs/`, `docs/public/`, `site/docs.html`,
  the pages under `site/docs/`, `site/protocol.html`, the Whelk Server admin
  UI and the CLI help.

Source: dg, 2026-10-04. CLAUDE.md, "Working language".

## F6. Where Android is

- The Google Play build is on a closed or internal Play track. Only invited
  testers get it. It is not in production and not in open testing.
- The public Play listing for `app.whelk.Whelk` does not exist, so no surface
  links to it.
- The `foss` build is a direct APK that anyone can download.

Source: dg, 2026-10-06, on WHK-1366.

## F7. Accessibility on Apple

App Store Connect declares these accessibility features for the Apple app. The
audit used the common tasks: the setup flow, a chat, the conversation list and
search, Settings, arming a conversation, an approval and drag and drop.

| Feature                           | iOS and iPadOS | macOS          |
| --------------------------------- | -------------- | -------------- |
| VoiceOver                         | Supported      | Supported      |
| Voice Control                     | Supported      | Supported      |
| Larger Text                       | Supported      | Supported      |
| Dark Interface                    | Supported      | Supported      |
| Differentiate Without Color Alone | Supported      | Supported      |
| Sufficient Contrast               | Supported      | Supported      |
| Reduced Motion                    | Supported      | Supported      |
| Captions                          | Not applicable | Not applicable |
| Audio Descriptions                | Not applicable | Not applicable |

How each feature was checked:

- VoiceOver and Voice Control: `WhelkUITests/AccessibilityAuditUITests.swift`
  runs `performAccessibilityAudit()` on each setup step, the conversation list,
  a chat, Settings, the arm sheet and an armed chat. It checks the element
  description, element detection and trait types, on iPhone and iPad. On a
  chat, it also checks the hit region type. A review
  of the views found a label on each icon-only control, a button trait on each
  row that a tap opens, and an announcement when an approval arrives. The Mac
  app uses the same SwiftUI views, so the Mac check is that review.
- Larger Text: every font comes from `WhelkFont`, which scales with Dynamic
  Type. The common screens were run at the largest accessibility text size in
  the simulator, and the setup flow and the armed header wrap at that size.
  macOS has no Dynamic Type. On macOS, Settings has a text size control, and
  the View menu has Make Text Bigger (Command-plus), Make Text Smaller
  (Command-minus) and Make Text Normal Size (Command-0). The control scales
  every `WhelkFont` style from 100 to 200 percent. The common screens were run
  at 200 percent, and they wrap at that size (WHK-1508).
- Dark Interface: every color in `design/tokens.json` is a light and dark pair,
  and the app follows the system appearance by default. The common screens
  were run in the dark appearance in the simulator.
- Differentiate Without Color Alone: each status has a word or a glyph shape
  as well as a color. Examples are "Armed" and "Working" in the list, the
  status glyphs on a tool call and in the connector inspector, the plus and
  minus signs in a diff, and the leading rule on a selected choice. Each added
  or removed line in a diff starts with + or -. Settings has three diff
  colors: Default, Colorblind (blue and orange) and High contrast. The choice
  applies to each diff and syncs like the appearance (WHK-1521).
- Sufficient Contrast: `xtask build-tokens` refuses a token pair under its
  contrast floor in either appearance. The floor is 7:1 for body text and 4.5:1
  for secondary text, the accent, the work mark and the status colors. The
  floor for the Default and Colorblind diff colors is 4.5:1, and for High
  contrast it is 7:1. Secondary
  text uses the token, not the system color. A comment in a highlighted code
  block uses the secondary token at full strength, in italic.
- Reduced Motion: the app has no slide, zoom or parallax motion. Its
  animations are cross-fades and symbol pulses. The audit ran with Reduce
  Motion on.
- Captions and Audio Descriptions: the app plays no video.

Source: WHK-1489, 2026-10-06. macOS Larger Text: WHK-1508, 2026-10-10.

## F8. Accessibility on Android

The Android app supports these accessibility features. Google Play has no
accessibility declaration like the App Store, but a store or site claim about
accessibility must be true on Android too. F7 holds the Apple result. The audit
used the same common tasks: the setup flow, a chat, the conversation list and
search, Settings, arming a conversation, an approval and drag and drop.

| Feature                              | Android        |
| ------------------------------------ | -------------- |
| TalkBack (VoiceOver)                 | Supported      |
| Switch Access and Voice Access       | Supported      |
| Font size at 200% (Larger Text)      | Supported      |
| Dark theme (Dark Interface)          | Supported      |
| Information not given by color alone | Supported      |
| Sufficient contrast                  | Supported      |
| Remove animations (Reduced Motion)   | Supported      |
| Captions                             | Not applicable |
| Audio descriptions                   | Not applicable |

How each feature was checked:

- TalkBack: `AccessibilityChecksTest` runs the Accessibility Test Framework
  checks, the engine of Google's Accessibility Scanner, on the setup flow, the
  conversation list, Settings, the chat header, the arm sheet, an approval card
  and tool calls. It runs in
  light and dark, at font scale 1.0 and 2.0. It checks labels, touch target
  size and duplicate descriptions. It does not check contrast, because the
  checks run without a screenshot. On Settings and the chat header, the test
  also asserts that each text link is at least 48dp by 48dp. On an emulator, the view tree of each common
  screen shows a label on each icon-only control and the composer field.
  Choices announce their selected state, toggles announce on or off, and an
  approval announces its title when it arrives.
- Switch Access and Voice Access: by a review of the code only. Each control
  is one focusable node with a click action and a visible or spoken label.
  Neither service was run on a device.
- Font size at 200%: every type style uses `sp`. The common screens were run on
  an emulator at font scale 2.0. The conversation list header, the setup
  choices and the setup review wrap at that size.
- Dark theme: every color in `design/tokens.json` is a light and dark pair, and
  the app follows the system theme by default. The common screens were run on
  an emulator in the dark theme.
- Information not given by color alone: each status has a word or a glyph
  shape as well as a color. Examples are "Armed" and "Working" in the list, the
  check, cross, dash and ellipsis on a tool call, the "On" pill on a toggle,
  and the leading rule on a selected row. A diff marks each changed line with +
  or -, and Settings has the same three diff colors as F7.
- Sufficient contrast: `xtask build-tokens` refuses a token pair under its
  contrast floor in either theme, the same floors as F7. Secondary text uses
  the token. A comment in a highlighted code block uses the secondary token
  at full strength, in italic.
- Remove animations: Compose animations follow the system animator duration
  scale. The app has no slide, zoom or parallax motion. Its animations are two
  opacity pulses and a list scroll. The audit ran with the animator duration
  scale at 0.
- Drag and drop: a drop on the composer attaches the file. The labeled attach
  control does the same thing without a drag.
- Captions and audio descriptions: the app plays no video.

Source: WHK-1497, 2026-10-06.

## F9. Release channels and version

- A nightly build of `main` runs every day at 04:00 Pacific when `main`
  changed. It goes to internal distribution: TestFlight, the Play internal
  track, and the nightly channel.
- A beta is a manual promotion. A person promotes a build to external beta:
  external TestFlight and the Play beta track.
- Live is a manual promotion. A person promotes a build to the App Store and to
  production. A person chooses the build, so live can use the beta build or a
  newer build.
- The version is the build number, `<build>.0.0`, such as `2113.0.0`. The build
  number is the commit count on `main`. No date is in the version.
- No commit moves the version. Each release run computes it from the build
  number, or from the beta or live tag that it builds.

Source: ADR-0175, dg, 2026-10-30. `scripts/train.py`.

## F10. A Work session survives a server outage

- A client keeps following an armed Work session while Whelk Server does not
  answer. It never stops on an unreachable server.
- It waits 300 ms after the first failure, doubles the wait each time, and
  waits at most 30 s. It shows the wait and the attempt.
- When the server answers again, the session resumes from its cursor. The
  record loses no event.
- Only these answers end the session: the session is gone (404), the token is
  refused (401), a seat is refused (403 that names a seat or names nothing),
  or the protocol versions do not match.
- The rule is one implementation, `SessionTail` and `tail_ends_on_refusal` in
  `whelk-core/src/session_tail.rs`. Apple, Android, Linux and the terminal
  client use it.

Surfaces: the wait line under the armed header on Apple
(`Whelk/ArmedSessionFollower.swift`), in the chat on Android
(`chat_tail_wait`), on Linux (`linux/src/window.rs`) and in the status line of
the terminal client (`reconnecting_words`).

Source: WHK-1271 (c-0953) for the Rust clients, WHK-1425 (c-1046) for Apple
and Android.

## F11. A tool card keeps the whole result

- A Work session with more than 24 connector and MCP tools gives the model four
  search tools in place of the schemas. Each call that `invoke_tool` makes
  passes the same gates and audit as a direct call.
- Each client card names the tool that ran, never `invoke_tool`.
- The record keeps the whole result of each tool call. When the model got only
  some fields, or a workspace file path, the card shows the whole result and
  states what reached the model.
- The server removes credentials from each tool result before the model reads
  it. The operator can also remove chosen personal data. The record keeps the
  whole result, and the card names each rule that removed text.
- No client has a per-server tool picker. Tool search removes the schema cost.

Surfaces: the tool card on Apple (`Whelk/Views/MessageView.swift`), Android
(`tool_model_saw_fields`, `tool_model_saw_file`, `tool_model_saw_redacted`), Linux
(`linux/src/tool_layout.rs`) and the terminal client (`model_view_lines`), and
`docs/server-api.md` §6.

Source: dg, 2026-10-09 (WHK-1527, WHK-1528).

## F12. What Whelk Server keeps of a personal session

- A personal session is a Work session that an app drives through Whelk
  Server. The device record is canonical for it, and the session is not hosted.
- By default, the server writes nothing of a personal session to disk. Its copy
  on the server is in memory and transient.
- `WHELK_SERVER_PERSIST_PERSONAL_SESSIONS=true` turns on a copy on the server's
  own disk under `WHELK_SERVER_SESSIONS_DIR`: the record, the event log, the
  transcript that the model reads and the queued turns. Each file has mode 600.
  The setting is off by default, and the server refuses to start with any value
  other than `true` or `false`.
- With the setting on, a restart of the server keeps the session id, the
  positions and the model context. The client continues from its cursor.
- The copy lasts no longer than the session. The server removes every file at
  `DELETE /session/:id`, at eviction, and by retention.
- No Whelk service gets the copy, and the server sends it to no other party.

Surfaces: `docs/server-api.md` §6, `docs/public/streaming.md`,
`docs/public/harness.md`, `site/protocol.html`, `site/docs/server.html`,
`site/developers.html`, `whelk-server/README.md`, the two `.env.example` files,
and the `WHELK_SERVER_PERSIST_PERSONAL_SESSIONS` line on the settings page
(`whelk-server/src/settings.rs`).

Source: dg, 2026-10-09 (WHK-1435).

## F13. Whelk works with the internet disconnected

- A client needs no account, no sign-in and no license check to run. It calls
  no Whelk service to start or to answer (tenet 1).
- A client talks only to the endpoints that a person configured (tenet 3).
- A license, when a device holds one, is verified on the device against a key
  in the app. The check uses no network (`check_seat` in
  `whelk-core/src/seat.rs`).
- With the internet disconnected, a client opens its record. A model on the
  same machine or on the local network answers, and the on-device model of F1
  answers with no server and no network.
- A person can verify this claim: disconnect the internet, or watch the
  router. Copy can compare it with a privacy claim that a person must trust.
- A cloud provider is an opt-in exit with a badge (F1, tier 4). With the
  internet disconnected, that tier does not answer. Copy must never say that
  no data can ever leave the device.

Surfaces: the hero and the meta description of `site/index.html`, the lede and
"Check it yourself" on `site/privacy.html`, `brand/ads/privacy.md`, the "Works
offline" row on `site/pricing.html`, and `site/government.html`.

Source: tenet 1 and tenet 3 in `docs/agent-rules/tenets.md`, F1, `docs/app-review-notes.md`
(the on-device path answers with no server and no network), and
`whelk-core/src/seat.rs`. WHK-1558, 2026-10-11.

## F14. The agent stack lives in files on the operator's server

- Whelk Server reads its agent stack from versioned JSON files in
  `WHELK_SERVER_STACK_DIR`, by default `~/.config/whelk/stack`: the models and
  upstreams, the harnesses, the skills, the connectors, the rules and the rung
  table.
- A stack file wins over the environment, and the environment wins over the
  default. An existing `server.env` keeps working, and the server warns when a
  file shadows a value in it.
- A stack file never holds a secret. Secrets, ports and paths stay in the
  environment.
- The server refuses to start on a stack file that it cannot read whole.
- The stack is part of the open server and is never a paid feature (tenet 6).

Surfaces: `docs/agent-stack.md`, `docs/server-api.md` (`GET /stack`),
`whelk-server/README.md`, `site/docs/server.html`,
`whelk-server/packaging/server.env.example`, the `whelk server stack` help, and
the `WHELK_SERVER_STACK_DIR` line on the settings page
(`whelk-server/src/settings.rs`).

Source: WHK-1189, `whelk-server/src/stack/`.

## F15. How a device pairs with Whelk Server

- Whelk Server shows a pairing code so a device can connect. The code carries
  the server address, the token, the workspace and the server device key.
- A person keeps the code private, because it carries the server token.
- The three pair paths emit a byte-identical code. `whelk server install` and
  `whelk server pair` (`whelk-cli/src/operate.rs`), the server binary `pair`
  (`whelk-server/src/pair.rs`) and `GET /admin/pair` all carry the device key.
  A device verifies a free seat lease against that key.
- The admin page `/admin/pair` shows the code as a URL and a QR image, in the
  "Pair a device" section (`whelk-server/src/admin.rs`).
- `whelk server pair` prints the same code as a URL and a text QR
  (`whelk-server/src/pair.rs`, `whelk-cli/src/operate.rs`).
- The server shows no pairing code while it listens on loopback. A phone cannot
  reach loopback. The reason names the fix: install with the address a phone
  reaches the machine on.
- The admin page warns the operator when it serves the page over plain HTTP off
  loopback. The warning says the code and its token cross the network in the
  clear, and it tells the operator to prefer a trusted network or a private VPN.

Surfaces: the "Pair a device" section of the admin UI and `GET /admin/pair`
(`whelk-server/src/admin.rs`), and the `whelk server pair` help
(`whelk-server/src/pair.rs`, `whelk-cli/src/operate.rs`).

Source: WHK-1644 (c-1135), `whelk-server/src/pair.rs`,
`whelk-server/src/admin.rs`.

## F16. The certified model records its evidence

- Whelk Server can pick a certified model for the hardware tier. The operator
  sets `WHELK_MODEL_HOST_MODEL=certified` or installs with `--model certified`.
- The catalog in `whelk-server/src/certified.rs` holds one model for each tier
  at most.
- Each entry records the repo and the commit, the license of the model, the
  engine that serves it, and the eval run that certified it: the task, the date,
  the suite, the hardware and the result.
- The server pulls the recorded commit, so a later push to the repo cannot
  change the model.
- A tier with no eval run has no certified model. The host state is then
  `refused`, and the reason names the tier and the fix.
- `whelk server model`, the `/admin` page and `GET /admin/models` show the tier,
  the certified model, its license and its eval run, or the reason that there is
  none.

Surfaces: `docs/first-answer-path.md`, the `whelk server model` help and status
(`whelk server status`), the `/admin` page and `GET /admin/models`
(`whelk-server/src/certified.rs`).

Source: WHK-1267, 2026-10-03, `whelk-server/src/certified.rs`,
`docs/first-answer-path.md`. WHK-1643 (c-1134) records this surface.

## F17. The arm-grant copy

- Each client shows one sentence before a person arms a conversation. The
  sentence names the workspace tools that arming grants: read and edit files,
  run commands, build and test, and search.
- The sentence is the same on each client.

Surfaces: Apple (`Whelk/Views/ArmConversationSheet.swift`), Android
(`arm_tools_granted` in `android/app/src/main/res/values/strings.xml`), Linux
(`linux/src/arm_view.rs`) and the terminal client (`ARM_GRANT_COPY` in
`whelk-tui/src/ui.rs`).

Source: WHK-1643 (c-1134) and WHK-1644 (c-1135).
