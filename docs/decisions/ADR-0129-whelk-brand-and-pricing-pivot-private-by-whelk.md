---
id: ADR-0129
title: "Whelk brand and pricing pivot: Private by Whelk trust mark, warm Paper/Ink/Shell/Tide identity, and free-and-open with no paid seats today"
date: 2026-09-30
status: accepted
supersedes: null
---

# ADR-0129: Whelk brand and pricing pivot: Private by Whelk trust mark, warm Paper/Ink/Shell/Tide identity, and free-and-open with no paid seats today

## Decision

The maintainer set a combined brand and pricing pivot on 2026-09-30. This is the new canon. It amends ADR-0080 (brand/design), ADR-0088 (open-core/pricing) and ADR-0125 (positioning); those ADRs stay in the log.

### Brand and naming

- The name stays Whelk. The image is that a whelk carries its own shell: your AI, your data, and your home travel with you, sealed, on hardware you own.
- Whelk is a trust mark. "Private by Whelk" is the promise on every product, first-party or partner: your hardware, open core, nothing leaves. Private is the promise; open source is the proof.
- Naming architecture is a branded house at the platform (Whelk, Whelk Server) and a house of brands at the products. The project's own internal workspace tool is the template. Products are not prefixed "Whelk X"; a product wears the "Private by Whelk" badge, it does not take the name in its title.
- Tone is warm, human, confident and calm; Apple-approachable. Accelerationist and growth-first, with no enemy: competitors are categories to grow into.
- "Whelk Server" is the product name; "platform" is the category word only (Tenet 6, ADR-0080).

### Design identity (supersedes the prior identity)

- Colors: Paper #FBF7F0, Ink #1A1B1E, Shell #DE7A47 (primary accent), Tide #17726B (secondary). Every token a light and dark pair, generated for every platform from design/tokens.json.
- Type: Fraunces for display, Inter for text; a monospaced face for machine truth only.
- The mark is the shell; the "Private by Whelk" badge is the trust mark every product wears.
- The structural restraint carries over: two surfaces, hairline borders, the accent on a strict budget, no gradients and no shadows, status colors are brand rather than system.

### Pricing

- Free and open for everyone. There are no paid seats today. The prior Teams and Enterprise per-seat figures are removed from live canon.
- Open-core (ADR-0088) stands: Whelk Server and libwhelk are Apache-2.0; the native apps are source-available under BSL 1.1 with a personal and internal non-commercial use grant.
- Enterprise (SSO, policy, audit, MDM, support) is a separately-licensed commercial module, coming soon, and not yet sold. The community server builds and runs fully without it. When Enterprise ships, seats are the only billable axis and usage is never metered.

## Scope of this pass

Canon and on-disk docs only. Live code, the billing and checkout, the design tokens and client themes, and the public site are not changed in this pass; each is tracked as its own implementation task (design tokens, seat pricing, site and store). Nothing public changes here.

## Consequences

- The Brand & Naming canon, the GTM & Business canon, the project charter and repo CLAUDE.md state only the new truth.
- The prior identity (near-white and near-black neutrals, one electric-blue accent, Newsreader and IBM Plex Mono) is retired from canon; the code migration follows as the design-token task.
