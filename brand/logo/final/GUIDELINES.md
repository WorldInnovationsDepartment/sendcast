# Sendcast logo: usage

## The idea

Sendcast is drawn in grains of sand on a grid. One grain has left its place: it moved one pitch up and one pitch right, in signal orange. That grain is the post going out. Sand is also silicon: the small program on a small box.

One rule holds everywhere: **the grains sit on the grid; only the leaving grain is orange, and only it is off the grid.**

## Files

All masters are SVG in this folder; regenerate them with `python3 ../build_final.py`.

| Use | File |
|---|---|
| Primary logo on dark | `sendcast-wordmark-dark.svg` |
| Primary logo on light | `sendcast-wordmark-light.svg` |
| One colour | `sendcast-wordmark-black.svg`, `sendcast-wordmark-white.svg` |
| Stacked (square spaces) | `sendcast-stacked-dark.svg`, `sendcast-stacked-light.svg` |
| Symbol (the S on its own) | `sendcast-symbol-dark.svg`, `-light`, `-black`, `-white` |
| Avatar (GitHub, X, LinkedIn) | `sendcast-avatar.svg` |
| App icon | `sendcast-app-icon.svg` |
| Favicon, pixel-snapped 16 px | `sendcast-favicon-16.svg` |
| Social / README card 1280x640 | `sendcast-social-card.svg` |
| CLI banner | `sendcast-banner.txt` |
| Web icons, manifest, `<head>` snippet | `web/` |
| Colour tokens | `sendcast-tokens.css` |

## Colour

| Name | HEX | RGB | Role |
|---|---|---|---|
| Wafer | `#14181d` | 20 24 29 | dark ground; grains on light |
| Sand | `#e8dcc2` | 232 220 194 | grains on dark |
| Paper | `#f3f0e8` | 243 240 232 | light ground |
| Signal | `#ff6a2b` | 255 106 43 | the leaving grain only |

Print approximations, to proof before a run: Wafer C80 M70 Y60 K85 · Sand C8 M12 Y26 K0 · Signal C0 M72 Y88 K0.

Signal is the one moving thing. In the logo it is one grain; in the product it marks "sent", "now" or the primary action, and nothing else.

## Clear space and sizes

1. **Clear space:** two grain pitches on every side (the pitch is grain + gap; 20 units in the wordmark master).
2. **Wordmark:** at least **240 px wide** on screen and 50 mm in print. Below that the grains turn to texture; use the symbol, or set "sendcast" in plain type (an open-licence monospace such as JetBrains Mono).
3. **Symbol:** at least 24 px. Below 24 px use `sendcast-favicon-16.svg`, which is drawn on whole pixels and keeps the leaving grain in the corner.

## Backgrounds

1. Dark: Wafer, or any dark neutral. Use the `-dark` files.
2. Light: Paper or white. Use the `-light` files.
3. Photos: only on a calm, even area; otherwise put the logo on a Wafer plate.
4. A README on GitHub: use the transparent wordmark, not the card, so no box shows against GitHub's own background. Serve `-dark` and `-light` with `<picture>` and `prefers-color-scheme`.

## Do not

1. Move, add or remove grains, or put a second grain in orange.
2. Round the grains into dots or change the gap.
3. Set the logo in a font, or retype "sendcast" in grain style by hand. Use the files.
4. Add gradients, glow, shadow or outlines.
5. Put the symbol next to the wordmark: the wordmark already contains it. Use one or the other.
6. Recolour the leaving grain in sand, or the grains in orange.

## Notes

1. The wordmark has many anchor points by nature (one square per grain). It is still about 6 KB and needs no simplification.
2. Trademark clearance is not done. Run a professional search before registering.
3. No font licence is involved: every letter is built from squares.
