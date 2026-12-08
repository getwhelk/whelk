# Store brand assets

A person uploads these files by hand to App Store Connect and to the Google
Play Console. **Do not edit these files.** Two scripts write them.

| File                                    | Where it goes                                | The store's limit                       |
| --------------------------------------- | -------------------------------------------- | --------------------------------------- |
| `app-store-header-3840x1646.png`        | App Store Connect, product page header asset | 3840 × 1646 px                          |
| `app-store-search-3840x2560.png`        | App Store Connect, search results asset      | 3840 × 2560 px                          |
| `play-feature-graphic-1024x500.png`     | Play Console, store listing, feature graphic | 1024 × 500 px, 24-bit PNG with no alpha |
| `play-icon-512.png`                     | Play Console, store listing, app icon        | 512 × 512 px, 32-bit PNG, 1024 KB limit |
| `app-store-event-card-1920x1080.png`    | App Store Connect, in-app event card         | 16:9, 1920 × 1080 px, no alpha          |
| `app-store-event-details-1080x1920.png` | App Store Connect, in-app event details page | 9:16, 1080 × 1920 px, no alpha          |

## The compositions

The three compositions are one creative at three sizes. The source is
`brand/store-source.svg`. Its fills are role names, and Tuck comes from
`brand/tuck-source.svg`. The script puts the composition in the center of each
canvas, so a crop on a device does not cut the line.

The in-app event has two images with one look. The sources are
`brand/event-card-source.svg` and `brand/event-details-source.svg`. App Store
puts the event title and badge on the bottom third of the card. Thus the
script centers the art in the top two thirds. On the details page, App Store puts
the title, the description and a button over the bottom half. Thus the details
art is between y 100 and y 900, and it has no line. The art does not repeat the
badge text.

```sh
sh scripts/xtask.sh build-store-assets
```

The script writes the SVG for each canvas and renders it with `rsvg-convert`
(`brew install librsvg`). It renders the text in Fraunces and Inter from
`Whelk/Resources/Fonts/`, and it uses no other font. `exports.json` records
the SHA-256 of each SVG and of each PNG. The `lint` lane runs `--check`. The
check fails when the source, Tuck or a token changes and nobody renders the
PNGs again. It also fails when a person edits a PNG by hand.

## The icon

The Play icon is the mark. `swift scripts/render-icons.swift` writes it from
the same geometry as every other Whelk icon. Play applies its own mask, so the
plate is square and has no frame.
