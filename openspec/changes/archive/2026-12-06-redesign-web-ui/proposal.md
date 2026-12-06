# Proposal

## Why

The web screens work but have no design: a system font, a stock blue accent and white bordered cards that share nothing with the Sendcast identity in `brand/logo/final/`. That identity is now finished, and its one idea fits the product well: grains of sand on a grid, with one orange grain that has left its place, which stands for the post going out. Without a matching system, the instance looks unfinished and its states (queued, sent, failed, partial) are hard to read at a glance.

## What Changes

- Replace `static/app.css` with a token-based system taken from the brand files: Wafer, Sand, Paper, Signal and Dim; corners of 2 to 4 px and no pills; flat sections divided by hairlines instead of cards.
- Follow the operating system's light or dark setting. Dark (Wafer) is designed first and is also the fallback. There is no toggle.
- Type: the system sans for prose, labels and post text; JetBrains Mono, served by the instance in Latin-subset WOFF2, for times, counters, state labels and navigation.
- Introduce the **target strip**: one grain per target, shown wherever a post appears (Home, calendar list, month cells, composer account chips). A grain's look and position encode the target's state. A published target's grain sits one pitch up and one pitch right, which is the move from the logo.
- A target published since the person last looked plays the leave once, in Signal orange, and then settles to Sand. The server decides which targets are fresh, so with scripting off or with reduced motion the final state shows directly.
- Signal orange marks only the primary action, today and fresh sends: at most one kind per screen. Amber warning colours are removed; those states are told apart by form and label.
- On phone widths, month cells show strips only, and today's cell carries the single off-grid orange grain in its corner.
- The header uses the brand symbol (24 px or more) in place of the text "Sendcast". The favicon, app icons and web manifest from `brand/logo/final/web/` are served by the instance.
- A one-line mono footer shows the version, resident memory and uptime (memory only where the operating system reports it).
- Every screen is recomposed inside the existing shell. Every route, form field, `id`, `data-*` hook and button name that `app.js`, `composer.js` or the browser tests read stays as it is.
- **Not changing:** routes, operations, the API, the CLI, the database schema, connector behaviour and post content.

## Capabilities

### New Capabilities
- `web-visual-identity`: how the web screens look and signal state. It covers the brand tokens and colour modes, the type roles, the target strip and its state encoding, the leave motion and its fallbacks, the rules for the accent colour, the brand assets the instance serves, and the instance footer.

### Modified Capabilities
<!-- None. The web-composer requirements (screens, flows, phone width, no external resources) are unchanged; this change is held to them. They live in the in-flight bootstrap-sendcast change and are not yet in openspec/specs/. -->

## Impact

- **Templates:** all 12 files in `templates/` are recomposed; their wiring hooks are kept.
- **Static assets:** `static/app.css` is rewritten. New embedded assets: a JetBrains Mono WOFF2 file or two (OFL, Latin subset), the brand symbol SVG, and the favicons, icons and manifest. Each needs a route in `src/web/mod.rs`, because static files are compiled in with `include_str!`/`include_bytes!` and served from explicit routes.
- **Rust (small):** `src/web/mod.rs` view structs gain a per-target `fresh` flag and a footer struct. "Fresh" compares the existing `targets.published_at` with a last-seen time kept in a cookie, so no migration is needed. Memory is read from `/proc/self/status` on Linux.
- **JS:** `static/app.js` and `static/composer.js` change only where they build markup for chips and targets, to emit the strip markup. The logic stays.
- **Tests:** `tests/browser/shell.spec.mjs` asserts the old background colour `rgb(246, 246, 244)` as proof that the stylesheet applied; that assertion moves to the new token value. No other test changes, and the phone and no-outside-requests tests must still pass.
- **Content security policy:** unchanged. Fonts and icons come from `'self'`, and no inline styles are used.
- **Binary and memory:** the binary grows by roughly 30 to 60 KB of fonts and icons. The memory budget in `resource-footprint` must still hold.
