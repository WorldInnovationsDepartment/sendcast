# Design

## Context

See `proposal.md` for the motivation and `specs/web-visual-identity/spec.md` for the requirements.

The current state and the constraints that shape the approach:

- **Rendering.** Screens are Askama templates rendered on the server (`templates/*.html`, `src/web/mod.rs`). `static/app.js` handles operations, flashes and retries. `static/composer.js` builds the composer's chips, target cards and previews on the client from a JSON boot block.
- **Static files** are compiled into the binary with `include_str!` (`src/web/mod.rs:24-26`) and served from explicit routes (`src/web/mod.rs:84-95`). Every new asset needs a constant and a route.
- **The content security policy** (`src/server.rs:68-72`) allows only `'self'` for scripts and styles and permits no inline `style=`. Fonts fall back to `default-src 'self'`. The design must use classes only, with no style attributes.
- **Published time.** Targets already record `published_at` (`src/store/migrations/0001_init.sql:80`, exposed in `src/core/posts.rs:133`), so "fresh" can be worked out without a migration.
- **Browser tests** (`tests/browser/*.spec.mjs`) are the wiring contract. They select by `#shared-text`, `#when`, `#flash`, `#tz`, `#drafts`, `#attention`, `#accounts .chip`, `.group`, `.post-row`, `.preview .post`, `.part`, `.reason`, `.result`, `[data-counter]`, `[data-errors]`, `[data-warnings]`, `[data-account]`, `[data-target]`, `[data-option=…]` and `[data-code=…]`, and by the button names Schedule, Save, Save draft, Retry, Filter, Sign in and Add thread part, and by `main h1`. `shell.spec.mjs` also asserts the body background `rgb(246, 246, 244)`.
- **Memory.** The budget is 40 MB idle and 96 MB at peak (`resource-footprint`), and the phone width is 390 px with no horizontal scroll (`web-composer`).
- **Second opinion.** A design review by a second model shaped the decisions below. It argued that the grain motif belongs on per-target state only, and that the button lift, skeleton loaders and any falling or pouring sand should be dropped.

## Goals / Non-Goals

**Goals:**
- One stylesheet built on tokens that carries the brand into every screen, in both colour schemes.
- The target strip as the product's signature object, rendered by the server so it works with scripting off.
- A Hallmark full redesign in app scope, with a before and after record proving that every hook was kept.

**Non-Goals:**
- No new screens, routes, operations or flows. The calendar's day expansion is done in CSS (see below), not with a new query.
- No client-side polling or live updates. The leave is played on the next page view after a publish, not at the moment of publishing.
- No illustration, sand texture, noise, or sand that falls, pours or piles; no grain-style lettering outside the logo files (brand guideline 3).
- No change to the CLI banner, the README or docs styling.

## Decisions

### 1. The redesign runs Hallmark as `redesign` at full depth, in app scope, keeping the brand
The run uses `scaffold --brand --redesign full --scope app`. The brand files outrank a dealt theme, and app scope turns off the marketing-page gates (hero, fold, word budget, sections) that do not fit a tool. The run records `sloplint --before` on the 12 screens first and ends with `--kept` and `.hallmark/compare.html`.
- *Alternative:* restyle depth, which keeps the layouts. This was rejected because Home, the calendar and the composer need recomposing, not just recolouring, for the strip to lead.

### 2. One stylesheet, with Hallmark's tokens and base folded in
Hallmark's scaffold writes `tokens.css` and `base.css`. Their contents go at the top of `static/app.css`, under the Hallmark stamp, instead of being served as separate files. That keeps one request, one embedded constant and no new CSS routes. The fold is recorded as a waiver in the stamp.
- *Alternative:* serve three files through `@import`. This was rejected because it adds two routes and two round trips on a Pi over Tailscale for no gain.

### 3. Tokens
| Token | Dark | Light | Use |
|---|---|---|---|
| `--ground` | Wafer `#14181d` | Paper `#f3f0e8` | page |
| `--ink` | Sand `#e8dcc2` | Wafer `#14181d` | text, queued grains |
| `--panel` | a step lighter than Wafer | a step darker than Paper | header, toolbars (second neutral) |
| `--hairline` | Dim `#2a3038` | derived | dividers, empty slots |
| `--muted` | derived from Sand | derived from Wafer | hints (≥ 4.5:1, checked) |
| `--signal` | `#ff6a2b` | `#ff6a2b` (fill only) | primary action, today, fresh |
| `--on-signal` | Wafer | Wafer | text on Signal (white fails at 2.86:1) |
| `--bad` | a red tuned per scheme | a red tuned per scheme | failed outline and text |

Dark goes in `:root`, and light in `@media (prefers-color-scheme: light)`, so a browser with no preference gets dark. `color-scheme: light dark` on `:root` makes native date, select and file controls follow. The derived values are fixed during the build, after a contrast check, and recorded in the stamp.

### 4. Geometry from the logo's ratio, not its absolute size
The logo grain to gap ratio is 16:4 (4:1) and its corner radius is 12%. In the UI a grain is 8 px, a gap 2 px and a pitch 10 px, and the leave is `translate(10px, -10px)`. Controls, chips and badges use a 3 px radius (4 px at most); there are no pills. The spacing scale stays on Hallmark's shared 4 px base. The pitch is used only where grains are drawn.
- *Alternative:* derive all spacing from the pitch. This was rejected as false precision: the ratio matters, not the number.

### 5. Target strip markup is rendered by the server; the composer mirrors it
A strip is a `<span class="strip" role="img" aria-label="LinkedIn: published, X: failed">` holding one `<i class="grain" data-state="…">` per target. Each state class (`queued`, `sent`, `failed`, `empty`) sets position and form, and colour only on top of that, so the strip still reads in greyscale. The Askama view rows gain a `strip: Vec<GrainView>` built in one helper in `src/web/mod.rs`. Home, the calendar list and month cells render the same partial. `composer.js` builds the same markup inside each account chip from the target state it already holds. The class `.chip` and its count are kept.
- *Alternative:* draw strips in JS everywhere. This was rejected because it breaks the scripting-off requirement and the second opinion's "the server is the truth" point.

### 6. "Fresh" is a cookie comparison, not a database field
On each signed-in page view, the handler reads the `sc_seen` cookie (Unix seconds), marks every target with `published_at > sc_seen` as `fresh`, then sets `sc_seen` to now (`HttpOnly`, `SameSite=Lax`, `Path=/`, one-year lifetime). With no cookie (first visit, new browser), nothing is fresh: this avoids a flood of orange on the first view. The CSS animation is a keyframe on `.grain.sent.fresh`: from `transform: none` with background `--signal` to `translate(pitch,-pitch)` with background `--ink`, in 240 ms with `ease-out`, one iteration. Under `prefers-reduced-motion: reduce`, `animation: none`. With scripting off, CSS still plays it; that is allowed, because the requirement is only that the final state shows.
- *Alternative:* a `seen_at` column per session. This was rejected because it needs a migration and a write on every view, for one animation.
- *Alternative:* fresh means published in the last N minutes. This was rejected because it replays on every reload within the window.

### 7. Phone month view expands a day with `:target`, without JS or a new query
Each day cell gets `id="d-YYYY-MM-DD"` and, at phone widths, a link to `#d-…`. Below 700 px, post text in cells is visually hidden, leaving strips only. `.day:target` opens as a full-width sheet under the grid, showing that day's posts with time and text, which the month view already has in the DOM. On desktop, cells show time and text as they do now.
- *Alternative:* a `?day=` filter in the list view. This was rejected because it is a backend change for a layout problem.

### 8. Type: system sans and one self-hosted mono
Prose uses `system-ui`. Mono uses JetBrains Mono (OFL 1.1), subset to Basic Latin and Latin-1 plus the punctuation used (`·`, `‹`, `›`, en dash), in WOFF2 at weights 400 and 600, each around 20 KB. The fonts are served from `/static/fonts/…` with long cache headers and `font-display: swap`, and the OFL text sits beside them in `static/fonts/OFL.txt`. The scale is fixed at a ratio of 1.125 (app scope), with a 16 px body. Navigation is lowercase mono, which matches the CLI. Labels are never in tracked capitals.
- *Alternative:* all mono. This was rejected because post text is prose, may be in any script, and an all-mono tool reads as a terminal costume.

### 9. Chrome
The top bar holds the symbol SVG at 24 px (inline in `base.html`, with `aria-label="Sendcast"`, linked to `/`), then the five destinations in lowercase mono, with the current one marked by an underline in `--ink` (not orange), then Sign out. Five destinations do not justify a sidebar. Below 60rem the nav wraps as it does now (no hamburger: five links fit on two lines). The footer is one mono line: `sendcast 0.1.0 · up 3 d 4 h · 14 MB`. The `·` here separates data fields in a monospace status line; the stamp records a waiver for Hallmark gate 63 with that reason. If the reviewer rejects it, the fallback is spacing alone.

### 10. Footer data
`App` gains `started: Instant`. A `Chrome { version, uptime, rss_mb: Option<u32> }` struct is built per request. `rss_mb` reads `VmRSS` from `/proc/self/status` on Linux and is `None` elsewhere. It is a few-microsecond read on a page view and runs only on page views, not on API calls. Every signed-in page struct gains `chrome: Chrome`, and `base.html` renders it when `signed_in` is true.

### 11. Brand assets
Copy the files from `brand/logo/final/web/` (favicons, `apple-touch-icon.png`, `icon-192/512`, `maskable-512.png`, `site.webmanifest`, `favicon.svg`) into `static/brand/`, embed them with `include_bytes!`, route them under `/static/brand/…` plus `/favicon.ico`, and adapt `head-snippet.html` into `base.html`. The manifest's icon paths are rewritten to the served paths. Before embedding, check that the binary grows by no more than about 150 KB in total.

### 12. Screen compositions (app scope; the content and hooks stay)
- **Home.** "Needs attention" leads, as a dense list: state label in mono, account, reason, then the actions. "Coming up" follows as a ledger of rows (time in mono, text, strip). Fresh sends appear in the strips here, which is where most first views land.
- **Compose.** Account chips carry a one-grain marker showing whether they are selected. The shared text area is the largest object. Target cards become flat sections with a left grain rail in place of the coloured left border. The action row puts Schedule in Signal; Publish now and Save draft are secondary.
- **Calendar.** The filter row becomes a toolbar on `--panel`. The month grid has hairline cells and the today grain. The list view becomes a ledger with strips. The drafts section stays below.
- **Accounts, Groups, Settings, Connect, Account settings.** Tables before cards; forms with 36 px controls, a 44 px hit area, and every one of the eight states.
- **Sign in, Setup, Message.** A narrow centred column with the symbol above it. This is the only place the stacked brand mark may appear, and it must be at least 240 px wide or else the symbol is used instead.

## Risks / Trade-offs

- [Orange beside red on a partial post could read as two alarms] → Orange appears only during the 240 ms leave and then settles to `--ink`; failures are hollow and red, a different form.
- [`sc_seen` is per browser, so a second device replays the leave for the same sends] → Accepted. It is once per device, and only for sends since that device last looked.
- [Hallmark's gates may fight the brand: the mono nav, the `·` footer, the folded stylesheet] → Each one is waived on the record in the stamp with its reason; the Floor stays unwaived.
- [The light scheme's Signal fails as text (2.51:1)] → Signal is fill-only in light mode, with Wafer text (`--on-signal`), and is never used for links or labels. The contrast is checked in the sweep.
- [Changing the shell test's colour assertion looks like editing a test to pass] → The assertion's intent ("the stylesheet applied") is kept. Only the literal moves to the new dark ground `rgb(20, 24, 29)`, because Playwright runs with no colour preference and so gets dark. This is called out in the PR.
- [The fonts and icons grow the binary and resident memory] → Embedded bytes are mapped, not copied, so resident memory grows only when they are served. The CI memory measurement must still pass.
- [`composer.js` drifts from the server's strip markup] → A single grain-markup helper in `app.js` (`window.sendcast.strip`) is used by `composer.js`, and a browser test checks that both produce the same structure.

## Migration Plan

This is a pure UI change with no data migration. Ship it in one release; to roll back, revert the commit. The `sc_seen` cookie is harmless if a rollback leaves it behind.

## Open Questions

- The exact derived neutrals (`--panel`, `--muted` and the light `--hairline`) are tuned during the build against the contrast checks. They do not change the specs or the tasks.
