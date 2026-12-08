# Design identity

This file holds the full rules for one area. `AGENTS.md` holds the core rules
and names this file. A rule here binds as much as a rule in `AGENTS.md`.

These rules are mandatory. Apply them in review of all work.

The app, getwhelk.com and the docs share one identity:

- Warm Paper and near-black Ink.
- A Tide accent and a Shell second color.
- Mono only for machine truth.

### The color source

`design/tokens.json` is the one source of color.

- It holds each color as a light and dark pair.
- It holds the contrast minimum that each pair must meet.
- `xtask build-tokens` writes the values into each platform file, the site
  CSS, the `admin.css` of the server and the `theme-color` of each page.
- To change a color, change the JSON and run the script.
- `--check` fails precheck and CI when a platform file does not agree with the
  source.
- The script refuses a pair below its contrast minimum.

Search for color literals before each commit. No file in `Whelk/` can name a
color directly. The only exception is a cover over content that the app does not
control.

### The rules

- The palette has four colors:
  - Paper `#FBF7F0` is the ground.
  - Ink `#1A1B1E` is the text and the mark.
  - Tide `#17726B` is the primary accent (the `accent` token).
  - Shell `#DE7A47` is the second color (the `work` token).
- `success` is equal to Tide.
- The type is Fraunces for display and Inter for text.
- The mark is the shell. Each product wears the "Private by Whelk" badge.
- There are two surfaces, and only two:
  - `background` is for content panes and the transcript.
  - `surface` is for the sidebar, cards, code blocks and tool blocks. Each has a
    `hairline` border and square corners.
  - Use no third fill, no layers of opacity and no material tints.
  - Only bubbles and pills have round corners.
- The accent has a 2px budget.
  - It can be a rule or border of 1 to 2px, a glyph or icon, or a text link.
  - It can fill one control on each screen. In practice, this is the send
    button.
  - It can never fill a list row, a segment, a card, a banner, a header or a
    bubble.
- Selection uses structure, not color. The selected row changes to
  `background`, gets a 2px accent rule on its leading edge, and keeps a label in
  the foreground color.
- An on/off indicator uses `seal` with inverted text (`sealText`), never the
  accent.
- Shell marks the armed session and the Work state, on each client and the site.
  - It is the `work` token: light `#A94F28` and dark `#DE7A47`. Shell on Paper is
    below the text minimum, so the light value is darker.
  - It has the same 2px budget as the accent, and it never fills a control.
  - Its one fill is the subject of an illustration: Tuck's crab.
  - "Waiting for you" stays the accent, because it asks the person to act.
  - Disarmed state and chat stay `secondary`.
  - On the site, it is the `.work` class: a 2px leading rule on a Work term or
    caption, and never a text color. `xtask lint-site-ledger` refuses `--work` in
    each declaration except `border-left: 2px` and a `fill` under `.tuck`.
- Body text never has a tint. Prose is `foreground` in the two appearances.
  `secondary` is only for metadata, never a full sentence of content.
- Mono is a permitted list. Use `.monospaced` only for these items:
  - Code spans and fenced blocks.
  - Tool names, shell commands and JSON payloads.
  - Hosts, ports, paths and SHAs.
  - Token counts, timestamps and model identifiers.
  - Uppercase labels and list group headers at 0.14em.
- Never use mono for these items:
  - Assistant prose and user messages.
  - A full sentence.
  - Conversation titles and nav titles.
  - Error sentences and status sentences.
  - Text above 12px.
- Work sessions show prose in a proportional font, the same as Chat.
- Use no gradients and no shadows. Separate parts with a hairline or with a
  surface step.
- Status colors are brand colors, not system colors.
  - Success, failure and "in flight" (`secondary`) come from
    `design/tokens.json`.
  - Do not use `systemGreen` or `systemRed` inside a branded surface.
- Each token is a light and dark pair. Check the two before you say that a
  screen is done.
- The identity and Liquid Glass do not conflict.
  - Use glass only for short-lived floating chrome: the permission banner, the
    turn-error banner, the "answered by" pill, the armed-session header, the
    composer bar and the macOS menu-bar panel.
  - Each part that holds the record is flat and opaque, the sidebar included.
  - Glass has no color of its own. It takes the brand color from the fill behind
    it. Never tint glass with the accent, and never put a serif font on it.
- The fonts are bundled. The app never downloads a font.
  - Fraunces and Inter ship as files in the repo.
  - Mono is the monospace font of the platform.
  - There is no CDN or Google Fonts path. A network font request breaks tenet 1.
- An illustration uses only the tokens.
  - The line is `foreground`. It is a filled outline shape.
  - The fills are `background`, `surface` and `hairline`.
  - The `work` token fills one subject in each illustration. For Tuck, it is the
    crab. That is a figure, not a control, so it does not count against the
    budget of one filled control.
  - Use no gradient, no shadow, no white and no color outside
    `design/tokens.json`.
  - Each illustration has one source in `brand/`. Its fills are role names, not
    colors.
  - `xtask build-tuck` writes `brand/tuck-light.svg` and
    `brand/tuck-dark.svg`. `--check` holds the pair.
  - `xtask lint-site-ledger` fails a color in `brand/*-light.svg` or
    `brand/*-dark.svg` that is not a token value for that appearance.
- Tuck is an optional app icon on iPhone, iPad and Android. The mark stays the
  default icon and the store icon.
  - The icon is the Tuck figure, the same art as `Whelk/Assets.xcassets/Tuck.imageset`
    and the site. `xtask build-tuck-icon` reads `brand/tuck-source.svg`.
  - `xtask build-tuck-icon` writes `Whelk/Tuck.icon`, the Android Tuck layers and
    the `TuckIcon` preview imageset from that source and the tokens.
  - It scales the figure into the safe area: a circle with radius 430 in the
    1024 square. It refuses a point outside that circle.
  - It draws the monochrome launcher layer from the figure outline role.
  - `--check` holds each file that it writes.

The design bundle (`design_handoff_ledger_identity/`) is a local reference. It is
not in the repository. The app icon is the Icon Composer document
`Whelk/Whelk.icon`. `ASSETCATALOG_COMPILER_APPICON_NAME` selects it, and Xcode
makes each platform slot from it. There is no `AppIcon.appiconset`, because a
second set would be a second source for the same mark. Make each other icon again
from the geometry of the mark with `swift scripts/render-icons.swift`.
