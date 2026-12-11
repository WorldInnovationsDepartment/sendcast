# Proposal

## Why

Instagram takes images in JPEG only, from 4:5 to 1.91:1, up to 8 MB. Sendcast checks that when a post is saved and refuses an image outside it. A 3:4 portrait, the shape of many phone photos and posters (for example 3504×4672), is narrower than 4:5, so it is refused, and so is every PNG. The person has to open an editor, pad or crop each image and convert it, then upload it again, for every post. An agent that schedules posts through MCP has no editor to open and can only fail.

## What Changes

- New Instagram target option `fit_images`: `off` (default, today's behaviour), `pad` or `crop`. With `pad` or `crop`, an image Instagram would refuse (not a JPEG, ratio outside 4:5 to 1.91:1, over 8 MB) is not refused. Just before publishing, Sendcast makes a JPEG copy inside the accepted ratio and publishes that.
- New option `fit_background`: the colour `pad` fills with, and shows through transparent areas (`white`, `black`, `auto` for the image's edge colour, or `#rrggbb`).
- The copy is stored as its own media file. The original is never changed, so other targets of the same post still get the original.
- An image Instagram already takes is sent as it is, byte for byte.
- Without the option, the refusal says what is wrong and names `fit_images`.
- New option `allow_3_4` (default off): treat 3:4 as accepted, because the Instagram app takes it and some schedulers report that the API does too, although Meta's reference says 4:5. Off keeps Meta's documented range.
- Invalid values of the new options are refused at validation.
- New dependency: `image` with only the JPEG, PNG, GIF and WebP codecs.

## Capabilities

### New Capabilities
<!-- none -->

### Modified Capabilities
- `meta-connectors`: Instagram targets can ask for images to be fitted.
- `media`: a connector can have images prepared for it before publishing.

## Impact

- Code: new `src/imagefit.rs`; `src/connectors/instagram.rs` and `instagram_facebook.rs` (options, validation, `image_fit`); a defaulted `Connector::image_fit` method in `src/connectors/mod.rs`; one call in `src/scheduler.rs`; one field on `App` (a small cache of prepared copies).
- API: two new optional target options of the two Instagram connectors; nothing existing changes. The two connectors now list image/png, image/webp and image/gif as accepted types, and refuse them in their own validation unless `fit_images` is set, with the same error codes as before.
- Docs: `docs/connectors/instagram.md`.
- Dependency: `image` 0.25 with `jpeg`, `png`, `gif`, `webp` (pure Rust). See design for the size and memory cost.
