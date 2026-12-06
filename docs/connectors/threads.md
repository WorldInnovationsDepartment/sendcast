# Threads: post to your Threads account

The Threads connector publishes text posts, an image, a video or a carousel, and hand-written threads (each part a reply to the previous one), with a choice of who may reply. It logs in with Threads through your own Meta app, using the Threads app id and secret that app shows, and renews its 60-day access on its own. See [the shared Meta setup](meta.md).

## Before you start

1. You need your own Meta app with the Threads use case. Until Meta grants advanced access to `threads_content_publish` through App Review, it can publish only for Threads accounts added as testers of the app.
2. Meta fetches every image and video from Sendcast's public address through signed links valid for 2 days, so to post media `SENDCAST_PUBLIC_URL` must be an `https` address Meta can reach ([how](meta.md#media-fetched-from-sendcasts-public-address)). Text posts need nothing more.
3. Threads allows 250 API-published posts and 1,000 replies per account in 24 hours. Meta asks people with private profiles to log in again every 90 days, whatever Sendcast renews.

## Set up

1. Create the Meta app with the **Access the Threads API** use case as described in [the shared Meta setup](meta.md).
2. In the Threads use case settings, add `{redirect_uri}` (shown on Sendcast's connection screen, `<public address>/connect/threads/callback`) as the **Redirect Callback URL**, and as the uninstall and delete callback addresses if Meta asks for them.
3. Add the permissions `threads_basic`, `threads_content_publish` and `threads_manage_replies`, invite your Threads account as a **Threads tester** (**App roles**), then accept the invitation in Threads (**Settings → Account → Website permissions**).
4. Copy the **Threads App ID** and **Threads App Secret** from the Threads use case settings (not the Meta App ID) into Sendcast.
5. If you will post images or video, check that `SENDCAST_PUBLIC_URL` is this instance's `https` address, reachable from the internet, then connect.

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Text | 500 per post or part; an emoji counts as its UTF-8 bytes (a 👋 counts 4) | Threads posts guide ("Text posts are limited to 500 characters", emojis by UTF-8 byte size) |
| Media | One image, one video, or a carousel of 2 to 20 images and videos mixed | Threads posts guide (carousels "at least 2 and no more than 20") |
| Images | JPEG or PNG, up to 8 MB | See below |
| Video | MP4 or MOV, up to 1 GB and 5 minutes | See below |
| Alternative text | Sent as `alt_text` on images | Threads media reference |
| Thread | Up to 20 parts, each a reply to the previous one | Sendcast's own cap |
| Option `reply_control` | `everyone`, `accounts_you_follow`, `mentioned_only`, `parent_post_author_only` or `followers_only`; applied to every part | Threads reply management guide |
| Public links | Images and video are fetched by Meta from signed links to Sendcast's public address, valid for 2 days. A part with media is refused with `public_address_needed` unless `SENDCAST_PUBLIC_URL` is `https` | [meta.md](meta.md#media-fetched-from-sendcasts-public-address) |

A part needs text, an image or a video.

## How publishing works

Each part is handled in order, with the token in the `Authorization` header:

1. **Carousel items.** For a part with several files, each file becomes a container: `POST /v1.0/{threads-user-id}/threads` with `is_carousel_item=true`, `media_type` `IMAGE` or `VIDEO`, and `image_url` or `video_url`, a signed link to the file on Sendcast's public address. Each id is saved, and Sendcast waits until every item's `GET /{id}?fields=status,error_message` says `FINISHED`.
2. **The post's container.** `POST /{threads-user-id}/threads` with `media_type` `TEXT`, `IMAGE`, `VIDEO` or `CAROUSEL` (with `children`), the `text`, `reply_control`, and from the second part on `reply_to_id` with the previous part's id. Its id is saved, and its status read the same way. While a container is `IN_PROGRESS`, the target is `processing` and Sendcast asks again every 30 seconds; `ERROR` or `EXPIRED` fails it with Threads' reason (such as `FAILED_PROCESSING_VIDEO`).
3. **Publish.** A "posting" mark with the part's number is saved, then `POST /{threads-user-id}/threads_publish` with `creation_id`. The new post's id is saved, then its `permalink` is read for the target's address.

**A thread that stops midway.** If a part fails after earlier parts were published, the target becomes `partial` and the reason names the part ("part 2 of 3: …"). **Retry** continues from that part, reusing its container if it was created, and replies to the last published part.

**A lost answer while publishing.** If the answer to `threads_publish` is lost or Threads reports an unexplained server error, the post may exist. The target needs attention, or is `partial` when earlier parts are public; Sendcast does not publish that part again on its own.

**Renewal.** The login exchanges the short-lived token for a 60-day one (`GET /access_token?grant_type=th_exchange_token`). Sendcast renews it with `GET /refresh_access_token?grant_type=th_refresh_token` when it is about 50 days old, and saves the new token. A refused renewal marks the account "reconnect" with Threads' reason.

## Decisions taken from Postiz and siar

Read: Postiz `libraries/nestjs-libraries/src/integrations/social/threads.provider.ts` at commit b4b7d80, and siar `rust/src/providers/threads.rs` at commit b77f938, both on 2026-12-06. Only behaviour was studied; no code was copied.

1. **Separate Threads keys.** Postiz uses `THREADS_APP_ID` and `THREADS_APP_SECRET`, apart from its Facebook keys, which matches Meta's documentation; Threads therefore has its own keys in Sendcast.
2. **Hosts.** Both call `graph.threads.net` and log in at `threads.net`. Meta's documentation checked now uses `graph.threads.com` and `threads.com`; Sendcast follows the documentation.
3. **Containers, status, publish.** Both create a container, read `status,error_message` until `FINISHED`, then call `threads_publish`. Postiz sleeps about two seconds between checks; Sendcast lets the scheduler poll.
4. **Threads as reply chains with `reply_to_id`.** siar replies to the previous part; Postiz replies to the first post for comments. Sendcast replies to the previous part, so the parts read in order.
5. **`reply_control` on the container.** siar passes `reply_control` on creation, as the documentation says; Sendcast applies it to every part.
6. **Public addresses.** Both send `image_url` and `video_url` from their own hosting; Sendcast sends signed links to its own public address, valid for 2 days, and the core refuses media when `SENDCAST_PUBLIC_URL` is not `https`.

## Checked against Meta's documentation

Checked on 2026-12-06.

| Fact | Page |
|---|---|
| Two app ids and secrets per app; use the Threads app id; scopes `threads_basic`, `threads_content_publish`, `threads_manage_replies`; `GET /refresh_access_token` | https://developers.facebook.com/docs/threads/get-started |
| `threads.com/oauth/authorize` (`client_id`, `redirect_uri`, `scope`, `response_type`, `state`); `POST graph.threads.com/oauth/access_token` with `grant_type=authorization_code`; codes valid 1 hour | https://developers.facebook.com/docs/threads/get-started/get-access-tokens-and-permissions |
| Long-lived tokens: `GET graph.threads.com/access_token?grant_type=th_exchange_token`, 60 days; `GET graph.threads.com/refresh_access_token?grant_type=th_refresh_token`, token at least 24 hours old; grants last 90 days, extended on refresh only for public profiles | https://developers.facebook.com/documentation/threads/get-started/long-lived-tokens.md |
| Containers `POST /{threads-user-id}/threads` (`media_type`, `text`, `image_url`, `video_url`, `is_carousel_item`, `children`); `threads_publish` with `creation_id`; 500-character text, emojis by UTF-8 bytes; carousels of 2 to 20; version `v1.0` on `graph.threads.com` | https://developers.facebook.com/docs/threads/posts |
| `reply_control` values | https://developers.facebook.com/docs/threads/reply-management |
| Replies with `reply_to_id`; `threads_manage_replies`; you must own the root post | https://developers.facebook.com/documentation/threads/retrieve-and-manage-replies/create-replies.md |
| Container status values and `error_message` values; 250 posts and 1,000 replies per 24 hours (`threads_publishing_limit`) | https://developers.facebook.com/documentation/threads/troubleshooting.md |

The documentation did not confirm these facts:

1. **Image and video limits** (JPEG or PNG up to 8 MB; MP4 or MOV up to 1 GB and 5 minutes). The pages read do not state them; they come from Meta's Threads media specifications as published before this check.
2. **The 20-part thread cap.** No reply-depth limit is documented; 20 is Sendcast's own cap.
3. **Which characters count as emoji.** The documentation says emojis count by their UTF-8 bytes without listing them; Sendcast counts characters from U+1F000 up, the U+2600–U+27BF and U+2B00–U+2BFF blocks, the zero-width joiner and variation selectors that way.
4. **`alt_text` and `permalink`.** From the Threads media reference, not the pages listed above.
5. **The 250-post limit's meaning.** The troubleshooting example labels it as publishing quota without saying whether replies are counted there too.
