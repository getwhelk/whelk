---
id: ADR-0137
title: "Tide leads the Whelk palette, Shell marks Work, and the neutrals cool"
date: 2026-10-01
status: accepted
supersedes: null
---

# ADR-0137: Tide leads the Whelk palette, Shell marks Work, and the neutrals cool

## Context

ADR-0129 set the Whelk palette: Paper #FBF7F0, Ink #1A1B1E, Shell #DE7A47 as the primary accent, and Tide #17726B as the secondary. The design-token work derived the rest, including a warm surface (#F3EDE2) and hairline (#E4DCCD) and a deep light-mode accent (#A94F28). The maintainer asked whether the "mustard" look had to stay. Three directions were compared on one swatch page: the current palette, cooler neutrals with the same accent, and Tide as the primary accent.

Earlier work on 2026-10-01 gave Tide one role: it marks the armed session and the Work state.

## Decision

The maintainer chose direction C on 2026-10-01. This amends ADR-0129's palette; ADR-0129's badge, pricing and type decisions stand.

1. **Tide is the primary accent.** It fills the one control per screen, it is the text link, and it is the 2px selection rule. Light #17726B, dark #4FB3A8.
2. **Shell is the secondary accent, and it marks the armed session and the Work state** (the role previously given to Tide). The token is named for the role, `work`. Light #A94F28 (Shell on Paper is 2.82:1, under the text floor), dark #DE7A47. It keeps Tide's 2px budget and never fills.
3. **The neutrals cool.** Surface #F1EFEA, hairline #E0DDD6, secondary #5F5D59, hairline emphasis #8A8782 in light; secondary #A5A39E and hairline emphasis #76746F in dark. Paper and Ink do not change.
4. **Success stays equal to Tide** (the maintainer). A passed tool call and the accent share one color.
5. **Tuck's crab stays Shell.** The illustration rule's single-subject fill moves from the accent to the `work` token, so the crab keeps its color.

## Consequences

- `design/tokens.json` changes once, and `build-tokens.py` regenerates every platform. Every contrast floor still passes.
- The `tide` token becomes `work` on every platform and on the site (`--work`, `.work`). `lint-site-ledger.py` holds `--work` to a 2px leading rule.
- CLAUDE.md's design identity section states the swapped roles.
- "Waiting for you" stays the accent, so it is now Tide, and the armed and Working words are Shell.
