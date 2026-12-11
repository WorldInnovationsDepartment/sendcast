# Design

## Context

Instagram's content publishing API fetches a JPEG from a signed Sendcast link (`links.rs`) and refuses an image outside 4:5 to 1.91:1 (IG User Media reference, Image Specifications; checked 2026-12-11: format JPEG, 8 MB, ratio 4:5 to 1.91:1, width 320 to 1440). Today `Core::validate` in `instagram.rs` reports `aspect_ratio` and the descriptor's `image_types` is JPEG only, so a PNG is refused by the declaration check. Sendcast has no image decoder: `media.rs` reads sizes from headers.

## Goals / Non-Goals

**Goals:**
- A 3:4 design, a PNG or a WebP can be scheduled to Instagram without a manual editing step, by people, the CLI and agents alike.
- Behaviour without the option stays exactly as it is, apart from clearer hints.
- The original file and every other target of the post are unaffected.
- A retry or a poll never produces a second copy or a different media id.

**Non-Goals:**
- Fitting for other platforms (the module is written so another connector can use it, but only Instagram does).
- Video. Reels accept ratios from 0.01:1 to 10:1.
- Colour management. Instagram converts to sRGB itself.
- Smart cropping (faces, saliency) and blurred backgrounds.

## Decisions

### 1. Prepare at publish time, in the scheduler, not at upload or save
The copy is made just before the connector runs, from the media the target already references. Alternative: convert when the file is uploaded. Rejected: the same file goes to many platforms, and a ratio that is wrong for Instagram is fine for others; the choice also belongs to the target (`pad` or `crop`). Alternative: a new `fit-image` operation the person calls first. Rejected for now: it adds a step the person and the agent must remember, and the composer would need a place for it. It could be added later on top of the same module.

### 2. A defaulted trait method, `Connector::image_fit(options)`
It returns the platform's `Limits` and the target's `Plan`, or `None`. The scheduler calls it, and only a connector that answers gets its images prepared. Alternative: put the work in the connector's `publish`. Rejected: the connector has no access to the media store, and `PublishCx` is built by hand in many tests.

### 3. The copy is ordinary media, found again by content
`MediaStore::ingest_path` stores by SHA-256. The encoder is deterministic, so the same source and plan give the same bytes, the same media record and the same id. A connector that keys its progress by media id (the Instagram ones do) therefore sees the same id on every retry. A small in-memory cache keyed by source id and plan only saves redoing the work on each 30 s poll. The copy is not attached to the post, so the existing cleanup removes it after 7 days like any unused file; a late retry makes it again.

### 4. Pad and crop, with geometry as pure arithmetic
`imagefit::geometry` computes the crop, the scaled size and the canvas from the source size and the limits. It is tested on a grid of sizes (including 1 px sides and 9999 px) to always end inside the accepted ratio. `pad` keeps the whole image on a canvas of the nearest accepted ratio. `crop` keeps the middle. Padding is the default choice in the docs because it never loses content such as text on a design.

### 5. Validation
The declaration check is connector-agnostic and only knows `image_types` and `max_image_bytes`. The Instagram descriptor now lists JPEG, PNG, WebP and GIF with a 50 MB ceiling (what Sendcast will prepare), and the connector's own `validate` holds an image that would be sent as it is to JPEG, 8 MB and the ratio, with the same codes (`media_type_not_supported`, `media_too_large`, `aspect_ratio`) as before. With `fit_images` set none of these is reported. The check runs only when the declaration has no problems, as before.

### 6. A dependency, and its cost
Decoding and encoding need a codec library. `image` 0.25 with `default-features = false` and the four codecs is pure Rust (`zune-jpeg`, `png`, `gif`, `image-webp`, `moxcms`). The release binary and build time grow; the measured numbers are in the pull request. Memory: an image is decoded whole. A synthetic 3504×4672 JPEG (16 MP) peaked at about 154 MB resident and took 0.7 s in a release build on a 2026 x86-64 server, so preparation runs one image at a time (a mutex on `App`) on a blocking thread; the peak falls back once the image is scaled to at most 1440 px wide. Sendcast refuses to prepare more than 64 million pixels. This is above the 96 MB budget of `resource-footprint` for publishing a video, but only while an image is being prepared and only when `fit_images` is set; see Open questions.

### Open questions for the maintainer
- Is a transient ~150 MB peak acceptable on the smallest targets (Raspberry Pi)? If not, a lower pixel cap (for example 24 MP) or a codec that scales by DCT while decoding are the options. Alternatives: scaling by decode (DCT scaling) would cut the peak but needs a different codec crate; shelling out to ImageMagick adds an installed dependency, which the project avoids.

### 7. Orientation and colour
The camera's rotation (EXIF orientation) is applied before the ratio is worked out. The ratio check at save time uses the stored dimensions, which ignore orientation, so an image whose stored ratio is in range but whose displayed ratio is not is still sent as it is; a conservative follow-up could probe the orientation.
