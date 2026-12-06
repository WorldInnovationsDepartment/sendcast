# Design

## Context

`mediaList` in `static/composer.js` draws each attachment as a `<figure>` with a 132×90 `<img>` or `<video>` (`object-fit: cover`), a caption, an alt-text field for images and a Remove button. Shared media and own-content parts both use it. `/media/{id}` already returns the file with its real `Content-Type` and no `Content-Disposition`, so the browser shows it inline. The own-content part calls the native `Element.append` with `own.length > 1 ? … : null`, and the browser turns that `null` into the text "null". The `el()` helper skips `null`, but this call doesn't use it.

## Goals / Non-Goals

**Goals:**
- One click from a thumbnail to the whole file, anywhere the composer shows an attachment.
- Keyboard and screen-reader reachable.

**Non-Goals:**
- An in-page viewer, zoom, gallery navigation or image editing.
- Bigger thumbnails or a changed tile layout.
- Thumbnails for the cover option field (it stays a text field; the cover is one of the attachments, which can now be opened).

## Decisions

- **A plain `<a href="/media/{id}" target="_blank" rel="noopener">` around the thumbnail, not a `<dialog>` lightbox.** The browser's own image and video viewers already zoom, play video and render PDFs, and the composer state is never at risk because the page stays open. A lightbox would add code, focus handling and an Escape key handler for little gain. The request was "on click open should be enough".
- **Name the link with `aria-label="Open <name>"`.** The image inside keeps its alt text for the published post; the link label says what the link does.
- **Video thumbnail goes inside the link without `controls`.** It is a still preview (`preload="metadata"`, muted), so a click follows the link instead of starting playback in a 90 px box.
- **Fix `null` by passing `undefined`-free children**: filter the optional child out before calling `append` (or build the part with `el()`), so no literal text appears.

## Risks / Trade-offs

- [The session cookie must go with the new tab] → `/media/{id}` uses the same cookie auth as the page. A same-origin tab sends it, and the browser test checks that the file is served.
- [Opening many tabs] → Acceptable; the person chooses each one.
