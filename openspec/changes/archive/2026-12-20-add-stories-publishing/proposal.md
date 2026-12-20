# Proposal

## Why

Sendcast publishes feed posts, carousels and reels to Facebook Pages and Instagram professional accounts, but not Stories. Stories are a large part of day-to-day posting for small creators, so scheduling a post everywhere except Stories still means opening the apps by hand.

## What Changes

- A per-target option `post_as: feed | story` (default `feed`) on the Facebook Page, Instagram and Instagram through a Facebook Page connectors. Without it, nothing changes.
- Instagram (both logins): a story creates the media container with `media_type=STORIES` for one photo or one video, then follows the existing container polling and `media_publish` flow, with no caption, alternative text or first comment. The feed image aspect ratio check does not apply to a story; a story video lasts at most 60 seconds.
- Facebook Page: a photo story uploads the photo unpublished, then calls `POST /{page-id}/photo_stories`. A video story uses the `video_stories` start, upload and finish flow, mirroring reels; the finish `post_id` is recorded, and without one the video status is polled as for a reel.
- Validation refuses a story that does not carry exactly one photo or video, and a story with text, a first comment, a link, a video title, a carousel or `video_as: reel`. The media is sent as it is: nothing is cropped, padded or converted.
- Progress is saved after each step, so a retry never publishes a story twice; a lost answer to a publishing request needs attention, as with feed posts.
- Stories analytics stay out of scope.

## Capabilities

### Modified Capabilities
- `meta-connectors`: Facebook Page and Instagram targets can publish one photo or video as a story with `post_as: story`.

## Impact

- Code: `src/connectors/meta.rs` (the `PostAs` option), `src/connectors/facebook_page.rs`, `src/connectors/instagram.rs`, `src/connectors/instagram_facebook.rs` (summary) and tests.
- Docs: `docs/connectors/instagram.md`, `docs/connectors/facebook-page.md`, `docs/connectors/meta.md`.
- No new dependency, no new permission, no change for targets without the option.
