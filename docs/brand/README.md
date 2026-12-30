# sewa brand

The emblem is a white cat asleep on a sage-green server box, combining the
organic hand-drawn cat with mathematically symmetric CAD server geometry
(rounded chassis, pill slot, and three evenly spaced circular status dots)
inside a square `0 0 256 256` coordinate grid. The wordmark is `"sewa"` in
Nunito ExtraBold (`800`, `-0.015em` tracking), baked to transform-free SVG
`<path>` outlines.

## Colors

| Part | Color |
| --- | --- |
| Ink: outline, eyes, nose, slot, feet, wordmark on light | `#0B3D3B` deep pine |
| Device: server box fill and inner ears | `#A7C97A` sage |
| Cat body and the three status dots | `#FFFFFF` white |
| Cat belly shade | `#EDE6D6` cream |
| Refined halo around the emblem on dark, and wordmark on dark | `#FAF8F2` ivory |

Kiso `pine` + `warm` surfaces used in the web app:

| Surface | Light | Dark |
| --- | --- | --- |
| Page background (`--color-background`) | `#F4F2EE` | `#211F1C` |
| Sidebar brand bar (`--color-accent-surface`) | `#E7F3E3` | `#1B4039` |
| Primary stripe (`--color-primary`) | `#0B3D3B` | `#A7C97A` |
| Brand dark backdrop (banners / OG) | `#FAF8F2` | `#062826` |

The emblem keeps its exact colors in dark mode. The `-dark` variants add a
refined ivory halo (`#FAF8F2`) around the silhouette so the deep pine outline
separates cleanly from dark Kiso surfaces and dark browser tabs without
bloating at small sizes.

## Files

| File | Use |
| --- | --- |
| `mark.svg`, `mark-dark.svg` | Square emblem (`0 0 256 256`) for light and dark surfaces. |
| `mark-mono.svg` | Single-ink emblem in `currentColor` (`evenodd` cutouts for inner lines, slot, and dots). |
| `lockup.svg`, `lockup-dark.svg`, `lockup-mono.svg` | Horizontal emblem + wordmark (`0 0 648.95 256`, aligned to the square mark height). |
| `lockup-stacked.svg`, `lockup-stacked-dark.svg`, `lockup-stacked-mono.svg` | Centered vertical emblem above wordmark (`0 0 256 316.64`). |
| `wordmark.svg` | Outlined `"sewa"` wordmark alone in `currentColor` (`0 0 350.21 83.99`). |
| `cat-mono.svg` | Cat alone in `currentColor` (`0 0 1381 794`). |
| `favicon.svg` | Adaptive square favicon (`prefers-color-scheme: dark` enables the refined ivory halo). Keep identical to `web/public/favicon.svg`. |
| `error-403.svg`, `error-403-dark.svg` | Guarding cat for 403 / access denied. |
| `error-404.svg`, `error-404-dark.svg` | Curious cat on the box with question marks for 404 / unknown page. |
| `error-500.svg`, `error-500-dark.svg` | Cat with wrench on cracked box for 5xx server failures. |
| `error-offline.svg`, `error-offline-dark.svg` | Startled cat for offline / unreachable controller. |
| `png/` | `1024 px` transparent PNG exports for every SVG, app icons (`icon-32/180/192/512.png`), and the `1200×630` social card (`og.png`). |
| `usage.html` | Self-contained local spec preview on Kiso light/dark surfaces, browser tabs, and `128 → 16 px` scale strip. |

## In the web app

- `web/src/components/Logo.tsx` renders `BrandSymbol` (`mark.svg` /
  `mark-dark.svg`) in the collapsed rail and phone header, and `Lockup`
  (`lockup.svg` / `lockup-dark.svg`) in the open sidebar and drawer. Keep
  `web/src/brand/*.svg` identical to `docs/brand/*.svg`.
- Because `mark.svg` and `lockup.svg` share the exact `256` height and cat
  coordinates, `--brand-lockup-height` equals `--size-control-sm` directly with
  zero shift when the sidebar collapses.
- `web/public/favicon.svg` mirrors `docs/brand/favicon.svg`, and
  `web/public/apple-touch-icon.png` mirrors `docs/brand/png/icon-180.png`.
- `web/src/components/error-art/*.svg` mirrors `docs/brand/error-*.svg` so
  error illustrations stay bundled offline when the controller is unreachable.

## Production & license notes

- Every SVG uses a `0 0 W H` viewBox, transparent background, and baked
  transform-free coordinates with no `<text>`, `<image>`, scripts, or external
  references.
- Nunito is by the Nunito Project Authors and licensed under the SIL Open Font
  License 1.1. The SVGs contain static `<path>` outlines of the four letters,
  not the font file.
- Validate the kit after any edit with `validate_brand_kit.py docs/brand --strict-png`
  and `audit_brand.py --allow-organic-paths`.
