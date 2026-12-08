---
name: Whelk UI design
version: 1.0.0
description: Apply the Whelk ledger identity to a client screen, with reusable patterns from public design skills.
---

# Whelk UI design

This skill helps a reviewer or an agent raise the quality of a Whelk client
screen. It is internal tooling. It is not a shipped product surface. It has no
client axis.

The skill takes the best patterns from public design skills. It keeps only the
patterns that obey the Whelk ledger identity. It shows how to apply each pattern
inside the identity. It names the patterns that break the identity and rejects
them.

## Where this skill lives

This file sits in `docs/`. The directory `whelk-server/skills/` is the skill
library that Whelk Server serves to an operator over MCP. This design skill is
internal review tooling for the Whelk clients, so it must not ship in that
library. The repository has no `.claude/skills/` directory, so `docs/` is the
correct home.

## The source of truth

The Whelk ledger identity is the source of truth. It wins over any pattern in
this file. Two files hold it:

- `docs/agent-rules/design.md`, the design identity. It holds the rules and the
  reason for each rule.
- `design/tokens.json`. It holds the exact color values and the contrast
  minimum for each pair.

Read both files before you change a screen. The tokens hold the values. The
prose explains why the values exist. This pair is the one authoritative design
file for Whelk. Never invent a new token. Never name a color directly in a
screen. Run `xtask build-tokens` after you change the JSON.

## The identity in short

- The palette has four colors: Paper, Ink, Tide and Shell. Each color is a
  light and dark pair in the tokens.
- Tide is the one accent. Shell marks the armed session and the Work state.
- The accent has a 2px budget. It fills one control on each screen. It never
  fills a row, a card, a header, a banner or a bubble.
- There are two surfaces: `background` and `surface`. A `hairline` border or a
  surface step separates parts.
- Corners are square. Only bubbles and pills are round.
- The type is Fraunces for display and Inter for text. Mono is only for machine
  truth.
- Whelk uses no gradient and no shadow.

## How to use this skill

1. Read `docs/agent-rules/design.md` and `design/tokens.json`.
2. Open the screen in the running app. Check the phone width first.
3. Walk the patterns below. Apply each compatible pattern.
4. Walk the rejected patterns. Remove any one that the screen contains.
5. Check the screen in light and dark.
6. Run the gates. See "Tiered checks" below.

## The reusable patterns

Each pattern names its source. Each pattern shows how to apply it inside the
identity.

### 1. One authoritative design file

Source: google-labs-code/design.md and VoltAgent/awesome-design-md.

The tokens hold the exact values. The prose holds the reason. Apply this with
the files that Whelk already has. `design/tokens.json` is the token file.
`docs/agent-rules/design.md` is the prose. Do not add a second source for a
color.

### 2. Semantic color roles, never raw values

Source: nextlevelbuilder/ui-ux-pro-max-skill.

Name a color by its role, not its value. Apply this with the Whelk roles:
`background`, `surface`, `foreground`, `secondary`, `accent`, `work`, `seal`
and `hairline`. A raw color literal in `Whelk/` is a finding. The gate
`xtask lint-ledger` holds this rule.

### 3. A contrast floor, and no meaning by color alone

Source: nextlevelbuilder/ui-ux-pro-max-skill.

Keep body text above the contrast minimum. The tokens set the minimum for each
pair. Do not carry a meaning in color alone. Add a glyph or a label. Whelk
ships colorblind and high-contrast diff tokens for this reason.

### 4. A quiet page frame

Source: Leonxlnx/taste-skill.

Give each screen one clear title on the first view. Keep the side margins
equal. Do not push a section to one side. Do not leave an empty stretch. The
"Chats" title on the conversation list is an example of the clear title.

### 5. Spend color on data, keep panels quiet

Source: Leonxlnx/taste-skill.

A panel stays quiet. Color marks the data, not the decoration. This matches the
2px accent budget. Fill no row, card or header with the accent. Let one control
carry the accent on each screen.

### 6. Tint the neutrals, and do not stack cards

Source: pbakaus/impeccable.

Do not use pure black or pure gray. Tint the neutrals. Do not wrap every item
in a card. Do not nest a card in a card. Apply this with the Whelk neutrals,
which are already tinted: Ink is `#1A1B1E` and Paper is `#FBF7F0`. Group items
with a surface step and a hairline, not with a card stack. Reject the "soft
shadow" advice from this same source. See the rejected patterns.

### 7. Build around the reader's job

Source: Nutlope/hallmark.

Put the primary action where its category expects it. The page ends on that
action. Apply this on the chat screen: the composer sits at the bottom, and the
send button is the one accent control.

### 8. Tiered checks

Source: Nutlope/hallmark.

Sort each check into one of three tiers. Apply this with the Whelk gates.

- A hard floor never ships. A breach of a tenet is a hard floor. The gates
  `xtask lint-ledger`, `xtask lint-copy`, `xtask lint-facts`,
  `xtask lint-spelling` and `xtask lint-voice` hold the floor.
- A reflex gate needs a recorded reason to pass. A forced platform difference
  is an example. State the reason in the UI and file a task.
- A finish check is a craft nit. It never blocks a release.

### 9. Real material, not invented

Source: Nutlope/hallmark.

Show the real host, the real token count and the real error text. Do not fake a
value in a screen or a screenshot. The Whelk voice rule already requires the
real numbers. See `docs/agent-rules/copy.md`, "Voice and copy".

### 10. Verify in the rendered app

Source: Leonxlnx/taste-skill, Nutlope/hallmark and pbakaus/impeccable.

Render the screen and look at it. Check the phone width first, because the
phone is the primary surface. Check light and dark. Have a fresh reviewer check
the result. `AGENTS.md` requires a clean `xcodebuild` run and a look in the
simulator.

### 11. Stress the screen with worst-case data

Source: emilkowalski/skills and pbakaus/impeccable.

Test a long name, an empty list and a large count. Apply this on the
conversation list: test a long conversation title, zero chats and a large chat
count.

### 12. Restrained motion, and correct easing

Source: emilkowalski/skills and pbakaus/impeccable.

Animate only the motion that helps. Use an ease-out curve for an element that
enters. Do not fade in every section. Do not add a bounce or an elastic curve.
Keep motion off the main thread. Respect the reduced-motion setting. Keep the
motion inside the glass-chrome rule. The record panes stay flat.

### 13. A precise motion vocabulary

Source: emilkowalski/skills.

Name the motion exactly in the task and the review. Write "ease-out, 160 ms,
opacity and a 4 pt rise". Do not write "smooth".

## The rejected patterns

Each pattern here breaks the identity. Do not put one in a screen. Remove one
that a screen already has.

- A gradient fill. Source: magicuidesign/magicui and oso95/scroll-world. The
  identity forbids a gradient. Use a hairline or a surface step.
- A drop shadow, a soft shadow or a glow for depth. Source: emilkowalski/skills
  and magicuidesign/magicui. The identity forbids a shadow. Use a hairline.
- A second accent fill, or a colored active row. Source: a common web list
  style. The accent has a 2px budget and one filled control per screen.
  Selection swaps the row to `background` and adds a 2px accent rule on the
  leading edge.
- A mono font for prose. Source: a common code-styled layout. Mono is only for
  machine truth, such as a host, a path, a token count or a SHA.
- A neon color, an AI purple or pink, or any color outside the tokens. Source:
  nextlevelbuilder names the risk, and pbakaus names the tell. Whelk allows
  only the four palette colors, through the tokens.
- A round corner on a panel or a row. Source: magicuidesign/magicui. Whelk uses
  square corners. Only bubbles and pills are round.
- A card around every item, or a nested card. Source: pbakaus/impeccable names
  this too. Group with a surface step and a hairline.
- Heavy decorative motion, scroll-scrubbed 3D or a canvas scene. Source:
  oso95/scroll-world, greensock/gsap-skills, DavidHDev/canvas-ui and
  enesozturk/dimensional-drawing. This fights the custody voice and the flat
  record panes.

## The repositories

First confirm each repository on the web. The source list came from a
screenshot, so a name or a star count may be wrong.

### Repositories this skill used

The skill took the principles, not the framework code.

- nextlevelbuilder/ui-ux-pro-max-skill. Semantic color roles, a contrast floor
  and no meaning by color alone.
- Leonxlnx/taste-skill. A quiet page frame, color on the data, and a render
  check at several widths.
- pbakaus/impeccable. Tinted neutrals, no card stack, and restrained motion.
- Nutlope/hallmark. Tiered checks, real material, and a fresh-reviewer check.
- emilkowalski/skills. Correct easing, motion restraint, worst-case data, and a
  precise motion vocabulary.
- google-labs-code/design.md. The tokens hold the values and the prose holds
  the reason.
- VoltAgent/awesome-design-md. One authoritative design file per project.

### Repositories this skill rejected

- nexu-io/open-design. It exists. It is a workspace and a catalog that re-lists
  other skills. It holds no distinct taste. Reason: aggregator, not a principle
  source.
- DavidHDev/react-bits. Web-only React component code. Reason:
  web-only-not-applicable.
- magicuidesign/magicui. Web-only React components that lean on gradients and
  shadows. Reason: web-only-not-applicable and conflicts-with-identity.
- greensock/gsap-skills. A web-only motion library. Reason:
  web-only-not-applicable. The motion taste is covered by emilkowalski/skills.
- oso95/scroll-world. Web-only scroll-scrubbed 3D landing pages. Reason:
  web-only-not-applicable and conflicts-with-identity.
- DavidHDev/canvas-ui. A web-only canvas UI. Reason: web-only-not-applicable.
- enesozturk/dimensional-drawing. A web-only canvas drawing tool. Reason:
  web-only-not-applicable.

## Worked example: the conversation list

The screen is `Whelk/Views/ConversationListView.swift`. It is the sidebar on
macOS and the first tab on the phone. It shows the chats in day groups. This
example shows how the skill shapes the screen, and how the screen obeys the
identity.

1. Title (pattern 4). The screen shows one clear title, "Chats". The count sits
   next to the title in the mono data font, because a count is machine truth.
2. Selection (rejected pattern: a colored active row). The selected row does not
   take an accent fill. The row swaps to `background`. A 2px accent rule marks
   its leading edge. The label stays in the foreground color. The other rows sit
   on `surface`.
3. Surfaces and separators (pattern 6). The sidebar is flat and opaque. A
   hairline and a surface step group the rows. There is no card and no shadow.
4. Accent budget (pattern 5). The accent marks only the "Waiting for you" count,
   which asks the reader to act. No row, header or group label takes an accent
   fill.
5. Shell for Work (identity). An armed session shows the Shell color, inside the
   same 2px budget. A disarmed chat stays in the secondary color.
6. Type (rejected pattern: mono for prose). A conversation title uses the
   proportional text font. The chat count and the timestamp use the mono data
   font, because they are machine truth.
7. Worst-case data (pattern 11). Check a long title, zero chats and a large
   count. A long title wraps or truncates. The empty state shows "No Chats".
8. Verify (pattern 10). Build the app. Open the list on the phone width first.
   Check light and dark. Check the selected row in both.

A reviewer who follows these steps gets a screen that obeys the identity.

## The quick checklist

- The screen names no color directly. It uses a token role.
- The accent fills one control. It fills no row, card, header or bubble.
- The corners are square. Only a bubble or a pill is round.
- There is no gradient and no shadow.
- Prose uses a proportional font. Mono marks only machine truth.
- The body text meets the contrast minimum in light and dark.
- The screen works at the phone width.
- The gates pass.
