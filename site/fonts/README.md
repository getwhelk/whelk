# Site faces

`site/whelk.css` declares these faces in its `@font-face` block. All are
self-hosted: the colophon promises no third-party requests, and the first tenet
is zero telemetry, so a Google Fonts `<link>` would break both.

| File | Family | Weight |
| --- | --- | --- |
| `Fraunces72pt-Light.woff2` | Fraunces | 300 |
| `Fraunces72pt-Regular.woff2` | Fraunces | 400 |
| `Fraunces72pt-LightItalic.woff2` | Fraunces | 300 italic |
| `Fraunces72pt-Italic.woff2` | Fraunces | 400 italic |
| `Inter-Regular.woff2` | Inter | 400 |
| `Inter-Medium.woff2` | Inter | 500 |
| `Inter-SemiBold.woff2` | Inter | 600 |

Fraunces is the display face (`--display`). Inter is the text face (`--ui`).
There is no bundled mono face: `--mono` is the platform's own monospace.

The two italics are bundled because display headlines set a word in `<em>`.
With no italic face a browser slants the roman, and a synthetic italic in a
serif reads as a rendering fault rather than emphasis.

Every file is an unmodified upstream release file. `PROVENANCE.md` beside it
pins the SHA-256, and `xtask lint-notices` hashes each file on every push.
