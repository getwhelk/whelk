---
id: ADR-0060
title: "A browser-automation MCP connector runs outside whelk-sandbox, bounded by the arming ladder"
date: 2026-09-16
status: accepted
supersedes: null
---

# ADR-0060: A browser-automation MCP connector runs outside whelk-sandbox, bounded by the arming ladder

Decision (the maintainer, 2026-09-16), which unblocks the browser connector work.

A brought stdio MCP server normally runs inside whelk-sandbox, which allowlists only the named program and denies network. A browser-automation MCP server cannot work there: it must drive a browser (Safari via automation, or a Chrome it spawns with network), which the sandbox denies.

Chosen: option A. A dedicated connector class runs the browser MCP server OUTSIDE whelk-sandbox (no Seatbelt/Landlock confinement). The bound is the connector permission ladder and arming semantics, not the OS sandbox: read is a card; navigate, click, evaluate_javascript and other actions are armed, with per-site scope.

The cost, stated rather than hidden: this is the one brought subprocess Whelk does not OS-confine, and it is the highest-trust tool Whelk ships (it acts inside the user's logged-in browser). That trust is the price of driving the user's real browser, which is the whole intent (ADR-0057). Rejected: (B) a relaxed sandbox profile, which may not be expressible cleanly and is more work for the same trust; (C) waiting, which ships nothing.

The browser connector work now builds Safari MCP (/usr/bin/safaridriver --mcp) and Chrome DevTools MCP as badged, armed connectors on this unconfined-connector class.
