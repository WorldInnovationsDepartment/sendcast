# Proposal

## Why

In the composer, every attached file is a 132×90 thumbnail cropped to fill its box, so a wide cover image shows only its middle and there is no way to see the whole picture before publishing. A person who attaches `cover.png` and `cover.webp` cannot tell which one is right. A stray `null` also shows above a target's own text box, which looks broken.

## What Changes

- Each attachment thumbnail in the composer (shared media and every own-content part, image, video or PDF) becomes a link that opens the full file at `/media/{id}` in a new tab. The link is named `Open <file name>` for screen readers.
- A target with its own content no longer shows the text `null` above its first text box.
- Contributor rule: `AGENTS.md` (read by `CLAUDE.md`) says every pull request shows what changed: a GIF demo for UI changes, a high-level diagram for logic changes.

## Capabilities

### New Capabilities

### Modified Capabilities
- `web-composer`: adds a requirement that an attached file can be opened at full size from its thumbnail.

## Impact

- `static/composer.js` (`mediaList` and own-content part rendering), `static/app.css` (link around the thumbnail).
- `tests/browser/composer.spec.mjs`: browser tests for the link and for the missing `null`.
- New `AGENTS.md` and `CLAUDE.md` at the repository root.
- No API or server change: `/media/{id}` already serves files inline with their own content type.
