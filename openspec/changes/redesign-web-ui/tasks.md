# Tasks

## 1. Baseline and Hallmark setup

- [x] 1.1 Start from a clean tree on `add-design`. Run the instance with fixture data, then run Hallmark's `sloplint --before --scope app --render` against the 12 screens (`/signin`, `/setup`, `/`, `/compose`, `/compose/<id>`, `/calendar`, `/calendar?view=list`, `/accounts`, `/accounts/connect/fake`, `/accounts/<id>/settings`, `/groups`, `/settings`, plus the message page). Verify that `.hallmark/before.json` lists every link, field, handler and `data-*` hook.
- [x] 1.2 Run `theme.mjs scaffold --brand --redesign full --scope app` with the palette from `brand/logo/final/sendcast-tokens.css`. Fold the generated `tokens.css` and `base.css` into the top of `static/app.css` under the stamp (design decision 2). Verify that `cargo build` passes and that `/static/app.css` serves the new token block.
- [x] 1.3 Fix the derived neutrals (`--panel`, `--muted`, `--hairline` light, `--bad` per scheme) and check every text/ground pair at 4.5:1 or more and every control/focus pair at 3:1 or more in both schemes. Verify by recording the ratios in the stamp's critique line.

## 2. Brand assets and type

- [x] 2.1 Copy `brand/logo/final/web/*` into `static/brand/`, rewrite the icon paths in `site.webmanifest`, embed the files with `include_bytes!`, and add routes for `/static/brand/*` and `/favicon.ico` with the right content types. Verify with a test in `src/web/tests.rs` that each route returns 200 and the expected `content-type`.
- [x] 2.2 Add the JetBrains Mono WOFF2 files (400 and 600, Latin subset) and `static/fonts/OFL.txt`, embed them, serve them from `/static/fonts/*` with long cache headers, and declare `@font-face` with `font-display: swap`. Verify the route test, and that `shell.spec.mjs` (all outside requests blocked) still passes.
- [x] 2.3 Note the font licence in the README's licence section. Measure the binary size before and after, and verify the growth is no more than about 150 KB.

## 3. Shell: header, footer and colour scheme

- [x] 3.1 Add `started: Instant` to `App`, and a `Chrome { version, uptime, rss_mb }` builder that reads `VmRSS` from `/proc/self/status` on Linux and gives `None` elsewhere. Add `chrome` to every signed-in page struct. Verify with unit tests for the uptime formatting and for parsing `VmRSS` from a sample `/proc` text.
- [x] 3.2 Recompose `templates/base.html`: the head snippet (favicons and manifest), `color-scheme`, the inline 24 px symbol linked to `/` with `aria-label="Sendcast"`, lowercase mono nav with the current page marked, Sign out, and the footer line. Keep `main`, `#flash` and the sign-out form. Verify that `shell.spec.mjs` passes after its background assertion moves to the dark ground `rgb(20, 24, 29)` (the only test edit; give the reason in the PR).
- [x] 3.3 Add a browser test that emulates `prefers-color-scheme: light` and checks a Paper ground, then emulates dark and checks a Wafer ground. Verify that it passes.

## 4. Target strip and the leave

- [x] 4.1 Add a `GrainView` and a strip helper in `src/web/mod.rs` that maps target states to `queued`, `sent`, `failed` and `empty` and builds the `aria-label`. Use it in the Home "Coming up" rows, the calendar list rows and the month-cell posts. Verify with unit tests for the state mapping and the label text, including a partial post.
- [x] 4.2 Add an Askama partial for the strip and the CSS for grain geometry (8 px grain, 2 px gap, sent shown as `translate(10px,-10px)`, failed hollow with a red outline, empty slot in `--hairline`). Verify with a browser test that a fixture post with published, failed and cancelled targets renders three grain states in order, with the expected computed transform on the sent grain.
- [x] 4.3 Implement `sc_seen`: read it on signed-in page views, mark targets with `published_at > sc_seen` as `fresh`, and set the cookie to now (`HttpOnly`, `SameSite=Lax`). With no cookie, nothing is fresh. Verify with tests in `src/web/tests.rs` for the three cases: no cookie, older cookie with a newer publish, and a reload.
- [x] 4.4 Add the `.grain.sent.fresh` keyframe (240 ms, `--signal` to `--ink`, transform only) with `animation: none` under `prefers-reduced-motion: reduce`. Verify with a browser test using reduced-motion emulation that the fresh grain has no running animation and sits at its final transform.
- [x] 4.5 Add `window.sendcast.strip()` to `static/app.js` and use it in `static/composer.js` for the selection markers on account chips. Keep `.chip`, `.group` and every existing hook. Verify that `composer.spec.mjs` and `shell.spec.mjs` (`#accounts .chip` count) pass, plus a new check that a chip's grain markup matches the server partial's structure.

## 5. Screens

- [x] 5.1 Recompose `home.html`: "Needs attention" as a dense list leading the page, "Coming up" as a ledger with strips. Keep `#attention`, `[data-account]`, `[data-target]`, `.reason`, `data-op="retry-target"` and the Reconnect, Open and Retry actions. Verify that `shell.spec.mjs` passes.
- [x] 5.2 Recompose `compose.html` and the markup `composer.js` builds for target cards, parts, media, counters and previews: flat sections, a grain rail, and Schedule as the single Signal control. Keep every `id`, `data-*`, `.part`, `.preview .post`, `.errors [data-code]` and button name. Verify that `composer.spec.mjs`, `x.spec.mjs`, `site.spec.mjs` and `phone.spec.mjs` pass.
- [x] 5.3 Recompose `calendar.html`: the filter toolbar, the month grid with hairline cells and the today grain (instance time zone), the list ledger with strips, and drafts. Add the phone `:target` day sheet (design decision 7). Keep the filter form names, `.post-row`, `data-post-id`, `.has-problem`, `#drafts` and the Filter button. Verify that `calendar.spec.mjs` passes, plus a new phone test at 390 px that has no horizontal scroll and shows a day's posts with time and text after the day is chosen.
- [x] 5.4 Recompose `accounts.html`, `connect.html`, `account_settings.html`, `groups.html` and `settings.html` as tables and forms, with 36 px controls, a 44 px hit area and all eight states. Keep every form field, `#start-login`, `#redirect-uri`, `#settings-errors`, `.group`, `input.group-name` and the button names. Verify that `accounts.spec.mjs` and `groups.spec.mjs` pass.
- [x] 5.5 Recompose `signin.html`, `setup.html` and `message.html` as a narrow column with the brand mark (the stacked mark only at 240 px or more, else the symbol). Verify that the sign-in flow in `shell.spec.mjs` passes and that `setup.html` still posts its existing fields.
- [x] 5.6 Remove the amber warning badges: show `partial`, `publishing`, `processing` and `reconnect_soon` by label and form, and make sure Signal appears on at most one kind of element per screen. Verify by a grep showing no warn colour token remains, and by checking each screen's screenshot during the Hallmark sweep.

## 6. Integration and the Hallmark sweep

- [x] 6.1 Run `sloplint --scope app --render --kept` on all 12 screens. Fix every Floor FAIL and every `FAIL kept`; waive the Reflex findings for the mono nav, the footer `·` and the folded stylesheet on the record in the stamp. Verify that the run reports 0 Floor FAIL and 0 kept FAIL, and that `.hallmark/compare.html` exists.
- [x] 6.2 Run Hallmark's finish review in fresh context with the before screenshots, act on its verdict and record the outcome in the stamp. Verify that the stamp's last line records the review result.
- [x] 6.3 Run the full project checks: `cargo fmt --check`, `cargo clippy`, `cargo test`, the browser suite (`tests/browser`) and the memory measurement script. Verify that everything passes and that idle and peak memory stay within 40 MB and 96 MB.
- [x] 6.4 Check by hand on a 390 px phone and at 1440 px in both schemes, with scripting disabled, that every post, strip and label is visible and the forms still submit. Verify with screenshots attached to the PR.

## Workflow follow-up

- Open the PR from `add-design` with the before and after comparison and the note on the test assertion.
- Archive the change after review, once `bootstrap-sendcast` is archived, so `web-visual-identity` lands beside `web-composer` in `openspec/specs/`.
