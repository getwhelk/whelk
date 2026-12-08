---
id: ADR-0145
title: "Open core licenses come from LICENSE and the REUSE.toml path map, with no per-file headers"
date: 2026-10-04
status: accepted
supersedes: ADR-0143
---

# ADR-0145: Open core licenses come from LICENSE and the REUSE.toml path map, with no per-file headers

Decision (the maintainer, 2026-10-04, in session).

## Context

ADR-0143 item 1 said the core ships "with LICENSE and SPDX headers". The code carries an SPDX header only in the committed C header `libwhelk/include/libwhelk.h`. Every other path takes its license from `REUSE.toml`, which maps each path to its license in SPDX form. CLAUDE.md forbids comments in code, and an SPDX header is a comment that is not on its list of tool-read exceptions. The maintainer chose the path map. A decision is never edited, so this ADR supersedes ADR-0143 and restates every item, with item 1 changed.

## Decision

1. Core is Apache-2.0. Whelk Server (whelk-hub), whelk-core, libwhelk, and the client core and SDKs ship under Apache-2.0. The license of each path comes from `LICENSE`, the texts in `LICENSES/`, and the `REUSE.toml` path map. Source files carry no SPDX header. The one exception is the committed C header, which a consumer copies out of the repository on its own.
2. Apps are BSL 1.1. The native apps are source-available. The Additional Use Grant is personal and internal non-commercial use. Production or commercial use needs a Whelk commercial license. The Change Date is four years per release. The Change License is Apache-2.0.
3. Enterprise is a separately-licensed commercial module. SSO, policy, and audit move out of in-binary flags into a module with its own commercial license, loaded by the open server through a plugin interface. The community server builds and runs fully without it. No flag, environment variable, or secret in the open binary unlocks Enterprise. A test fails if a community build exposes any Enterprise feature. Enterprise loads only when a signed license and the commercial module are both present.
4. The Teams seat-lease path stays. Its enforcement is now backed by the app's BSL 1.1 commercial clause.
5. Pricing is unchanged. Seats stay the only billable axis. Tenet 6's no-metering rule survives intact.
6. The public flip is the last step. No repo goes public until every readiness and separation task lands and the maintainer approves the flip. Before the flip, site, store and app copy may say that Whelk is open core and that the source opens at launch. Copy must never say or imply that the source is public now, and it gives no repository link until the flip.

## Notes on later decisions

ADR-0129 and ADR-0139 amend items 4 and 5: there is no Teams tier, there are no paid seats today, and Enterprise is the only paid offer, not yet sold. This ADR does not change them.

## Consequences

- No task adds SPDX headers to source files. `scripts/lint-licensing.py` and the REUSE map stay the check.
- CLAUDE.md tenet 8 states item 1 as written here, and cites this ADR in place of ADR-0143.
