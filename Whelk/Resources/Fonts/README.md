# Fraunces and Inter, the display and text faces

`WhelkFont` (`Whelk/Support/WhelkTheme.swift`) asks for these PostScript names:

| File | Weight | PostScript name | Use |
|---|---|---|---|
| `Fraunces72pt-Light.ttf` | 300 | `Fraunces72pt-Light` | `WhelkFont.display` |
| `Fraunces72pt-Regular.ttf` | 400 | `Fraunces72pt-Regular` | `WhelkFont.title` |
| `Inter-Regular.ttf` | 400 | `Inter-Regular` | `WhelkFont.ui`, `WhelkFont.text` |
| `Inter-Medium.ttf` | 500 | `Inter-Medium` | the same, at `.medium` |
| `Inter-SemiBold.ttf` | 600 | `Inter-SemiBold` | the same, at `.semibold` |
| `Inter-Bold.ttf` | 700 | `Inter-Bold` | the same, at `.bold` |

`project.yml` declares each face under `UIAppFonts` (iOS) and
`ATSApplicationFontsPath` (macOS), which generate `Whelk/Info.plist`. The
Android build copies the same files into `res/font`, and the Linux client
compiles them into its binary.

There is no bundled mono face. `WhelkFont.data` is the system monospaced
design.

`PROVENANCE.md` pins each file by SHA-256.

## Rules

- **Bundled, never fetched.** A network font request breaks tenet 1. There is
  no CDN or Google Fonts path in the app or the site.
- The SIL Open Font License 1.1 must travel with the fonts. `OFL-Fraunces.txt`
  and `OFL-Inter.txt` sit beside them.
