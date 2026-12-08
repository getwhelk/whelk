# Google brand assets

A person uploads these files by hand into Google Cloud Console. Thus they are
here and not in a bundle. **Do not edit these PNGs.** A script generates them
from the same geometry as every other Whelk icon:

```sh
swift scripts/render-icons.swift
```

If a brand asset exists only in a console, it can stop matching the product,
and nothing reports the difference. These assets regenerate with the other
icons. Thus a change to the mark gets to the Google consent screen in the same
way that it gets to the app.

| File                       | Where it goes                                    | Google's constraint             |
| -------------------------- | ------------------------------------------------ | ------------------------------- |
| `oauth-consent-120.png`    | Cloud Console → OAuth consent screen → App logo  | 120×120, PNG/JPG/BMP, under 1MB |
| `marketplace-icon-128.png` | Workspace Marketplace listing → application icon | 128×128 PNG                     |
| `marketplace-icon-32.png`  | Workspace Marketplace listing → small icon       | 32×32 PNG                       |

Today, Whelk needs only the first file. It is the logo that a user sees on the
consent screen when they connect Google Drive. That screen is the one place
where the Whelk mark shows in the flow of a different company. The Marketplace
pair is here because a listing needs both sizes, and to generate them now costs
nothing.

## Why they are rounded, and why 32 is different

Google shows these icons on a white page and applies no mask. Thus the plate
carries its own corners. The iOS slots are the opposite: they must be square
and opaque, because iOS masks them and Apple rejects an alpha channel.

The 32 uses the **reduced** cut (only the gold outer path). The 32pt macOS slot
uses it for the same reason. Below approximately 20pt, the two innermost
half-turns become one unclear mark. Thus the mark removes them. That step is
documented in `render-icons.swift`. It is not an improvised change.

## What is deliberately not here

The Marketplace **banner** (220×140) is a composition, not geometry. It sets
the mark against the wordmark, with decisions about type and spacing. Thus a
script cannot generate it. If the listing occurs, the banner is a design
deliverable.
