# Proposal

## Why

Instagram through a Facebook Page sends a reel by creating a container with `upload_type=resumable` and streaming the file to `rupload.facebook.com`. Meta processes the video inside that upload request and gives up after about 35 seconds, so longer reels fail with `400 ProcessingFailedError`, and a retry fails the same way. Instagram with Instagram Login already creates the container with `video_url` and polls its status, which has no such window.

## What Changes

- Both Instagram connectors create video containers with `video_url`, a signed link to Sendcast's public address. Meta fetches and processes the video in the background; Sendcast polls the container every 30 seconds up to the connector's 20 minutes, as it already does.
- A container that an earlier version made for a resumable upload (progress saved before the upgrade) still gets its upload, so a post in flight is not duplicated.
- Through a Facebook Page, video now needs `SENDCAST_PUBLIC_URL` to be https, like images. A target with video and no https address is refused with `public_address_needed`.

## Capabilities

### Modified Capabilities
- `meta-connectors`: reels through a Facebook Page are fetched by Meta from a signed link.

## Impact

- Code: `src/connectors/instagram.rs` (container creation, an `Item.by_url` marker), `src/connectors/instagram_facebook.rs` (descriptor `public_links`, guide text) and tests.
- Docs: `docs/connectors/instagram.md`.
- No new dependency, no schema change: progress JSON gains one defaulted field.
