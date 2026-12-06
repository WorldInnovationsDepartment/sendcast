# Tasks

## 1. Open attachments at full size

- [x] 1.1 In `static/composer.js` `mediaList`, wrap each thumbnail (`img` or `video`) in `<a href="/media/{id}" target="_blank" rel="noopener" aria-label="Open <name>">`; verify with the browser test in 1.3
- [x] 1.2 In `static/app.css`, style the thumbnail link (block, no underline, visible focus ring, pointer cursor) so the tile looks as before; verify visually in the demo recording (3.1)
- [x] 1.3 Add browser tests in `tests/browser/composer.spec.mjs`: (a) a shared image's thumbnail is a link named `Open cover.png` to `/media/<id>` with `target=_blank`, and clicking it opens a page that loads the image (status 200, image content type) while the composer keeps its text; (b) the same link exists on a target's own-content image; (c) an attached video (`mp4()` fixture) has a link named `Open demo.mp4` to `/media/<id>` that serves `video/mp4`, and its thumbnail has no `controls`; verify with `npx playwright test composer` in `tests/browser`

## 2. No stray "null" in own content

- [x] 2.1 In own-content part rendering in `static/composer.js`, stop passing `null` to the native `append` (build the part with `el()` or filter out the empty child); verify with a browser test in `composer.spec.mjs` that a target with its own single-part content has no text node "null" in its card

## 3. Pull request rule and demo

- [x] 3.1 Record a GIF of opening a cover image and then a video from the composer (Playwright video → ffmpeg) to `docs/demo/open-media-full-size.gif`; verify the file exists and plays
- [x] 3.2 Add `AGENTS.md` at the repository root with the rule that every pull request includes a GIF demo of what changed when it touches UI and a high-level diagram when it changes logic, and `CLAUDE.md` that imports it (`@AGENTS.md`); verify both files exist and read correctly
- [x] 3.3 Run the full browser suite (`npx playwright test` in `tests/browser`) and `cargo test`; verify both pass

## Workflow follow-up

- Archive the change after the tasks are done.
- Open a pull request whose description embeds the GIF from 3.1, following the new rule.
