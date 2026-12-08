---
id: ADR-0057
title: "Drive the browser through its own official MCP server as a badged connector, not hand-built automation"
date: 2026-09-16
status: accepted
supersedes: null
---

# ADR-0057: Drive the browser through its own official MCP server as a badged connector, not hand-built automation

Decision (the maintainer, 2026-09-16). Both browsers now ship an official MCP server, so browser automation rides the existing connector and MCP-host framework rather than a new CDP or WebDriver bridge.

## The facts

- Safari MCP server: stdio, `/usr/bin/safaridriver --mcp` (Safari 27 beta; STP 247+ at the STP path). 14 tools (screenshot, evaluate_javascript, page_interactions, navigate_to_url, list_network_requests, get_page_content, browser_console_messages, set_viewport_size, DOM inspection). It drives the user's real Safari session. It runs locally, no network, no access to AutoFill. It needs Settings > Developer > "Allow remote automation and external agents". safaridriver is a system binary, so Whelk vendors nothing. macOS only.
  https://webkit.org/blog/18136/introducing-the-safari-mcp-server-for-web-developers/
- Chrome DevTools MCP: stdio, `npx chrome-devtools-mcp@latest`. It launches a Chrome instance by default and can attach to a running Chrome over a WebSocket. Performance, network, and inspection tools. Needs Node.
  https://github.com/ChromeDevTools/chrome-devtools-mcp

## The decision

Add the browsers' own MCP servers as **brought stdio MCP connectors** on the existing framework (WHELK_MCP_STDIO_SERVERS / the brought-MCP path), badged in the transcript, permission-gated. This replaces option (a), a Whelk-authored CDP/safaridriver bridge.

- Egress is the mcp case: the connector opens no socket; the browser makes its own calls (tenet 3).
- High-trust: any action beyond read is an armed step. Read is a card; navigate, click, evaluate_javascript, and page_interactions need the ladder.
- macOS-first, because Safari MCP is macOS and driving a person's logged-in browser is a desktop act.

## Open questions for build time (not blockers to the decision)

- whelk-sandbox: a brought stdio server runs inside the sandbox with egress denied by default. safaridriver drives Safari, a separate app, so confirm Seatbelt lets the subprocess control it, or run this connector outside the stdio sandbox with a stated reason.
- Chrome MCP needs Node on the operator's machine; Safari MCP needs Safari 27 and the automation toggle. Both are operator setup, documented, not bundled.
- A first-class badged catalog entry versus the generic brought-server path, and the arming scope per tool.

Relates to docs/connectors.md and the connector permission ladder.
