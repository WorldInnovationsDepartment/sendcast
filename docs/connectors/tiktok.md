# TikTok: post videos and photo posts to your TikTok account

The TikTok connector publishes a video with a caption, or a photo post of up to 35 images, to your TikTok account, with TikTok's privacy choice and creator settings, through your own TikTok developer app. The privacy levels come from TikTok for each account, so the composer offers only what TikTok allows right now.

## Before you start

1. TikTok must audit your app before its posts can be public. Until then every post is visible only to you ("Only me"), the TikTok account must be private when posting, and at most 5 accounts can post through the app in 24 hours. Sendcast shows the privacy levels TikTok offers, so an unaudited app shows only "Only me".
2. TikTok reviews the app itself (Login Kit and the Content Posting API with Direct Post) before accounts other than its testers can log in; the review asks for a description and a demo video and can take several days.
3. TikTok limits posting: about 15 posts a day per account through the API, shared by every app, and 6 post requests a minute. When TikTok says the limit is reached, Sendcast tries again later.
4. TikTok pulls the photos of a photo post from Sendcast's public address through signed links valid for 2 days, so `SENDCAST_PUBLIC_URL` must be an https address TikTok can reach, and its domain or URL prefix must be verified in your TikTok app. Videos are uploaded directly and need neither.

## Set up

1. Give Sendcast a public `https` address on a domain you own, and set `SENDCAST_OPERATOR` and `SENDCAST_CONTACT`: [a Cloudflare Tunnel](../install.md#a-public-address-for-platform-reviews-cloudflare-tunnel) does both on a Raspberry Pi. TikTok's review needs a public website with visible privacy policy and terms links, not a sign-in page, and Sendcast serves them: `<SENDCAST_PUBLIC_URL>/about`, `/privacy` and `/terms`.
2. Open https://developers.tiktok.com/apps, choose **Connect an app**, and fill in the app details: icon, category, the website `<SENDCAST_PUBLIC_URL>/about`, the terms of service `<SENDCAST_PUBLIC_URL>/terms` and the privacy policy `<SENDCAST_PUBLIC_URL>/privacy`. Name the app after your site, not after TikTok.
3. Verify those addresses (TikTok asks for apps made after 9 September 2024): in **URL properties**, in Production mode, choose **Verify properties → Domain**, enter your domain and add the TXT record TikTok shows to its DNS. Verifying the base domain (`example.com`) covers `sendcast.example.com` and every path under it, including the photo links of step 6. A **URL prefix** is verified with a signature file instead, which Sendcast does not serve, so use **Domain**.
4. Add the products **Login Kit** and **Content Posting API**, turn on **Direct Post** in the Content Posting API settings, and add the scopes `user.info.basic`, `user.info.profile` and `video.publish`.
5. Under **Login Kit** add `{redirect_uri}` as a redirect URI (TikTok needs an https address). Sendcast shows the exact address on the connection screen: `<your Sendcast address>/connect/tiktok/callback`.
6. For photo posts, the domain verified in step 3 must cover Sendcast's public address, since TikTok downloads the photos from `<SENDCAST_PUBLIC_URL>/public/media/`. Without it TikTok refuses photo posts with `url_ownership_unverified`.
7. Submit the app for review, with a demo video recorded on the same address as the website. TikTok asks apps never approved before to show the integration in a sandbox first. Once it is approved, copy the **Client key** and **Client secret** into Sendcast and connect. To make posts public, apply for TikTok's Content Posting API audit.

The login goes to `https://www.tiktok.com/v2/auth/authorize/` with your client key and the three scopes. Sendcast exchanges the code at `https://open.tiktokapis.com/v2/oauth/token/` and reads your name, username and avatar with `GET /v2/user/info/`. If you did not allow `video.publish`, the connection fails and says so.

Access lasts about 2 hours and is renewed with the refresh token, which TikTok replaces at every renewal; Sendcast saves the new one each time. A refused renewal (`invalid_grant`) shows the account as `reconnect required` with TikTok's reason.

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Media | Required: one video, or up to 35 images for a photo post. Photos are pulled by TikTok from signed links to Sendcast's public address (valid for 2 days), so a photo target is refused with `public_address_needed` unless `SENDCAST_PUBLIC_URL` is https; videos are uploaded | Direct Post and photo post references |
| Text | Up to 2,200 characters, counted in UTF-16 units; it is the video's caption | Direct Post (`title`, 2,200 UTF-16 runes) |
| Video | 1; MP4, WebM or MOV; up to 4 GB; up to 10 minutes, and no longer than the account's own maximum from TikTok's creator info | Media transfer guide; creator info |
| Images | JPEG or WebP, up to 20 MB each | Media transfer guide |
| `privacy_level` | Required, no default: one of the levels TikTok offers for the account (`PUBLIC_TO_EVERYONE`, `MUTUAL_FOLLOW_FRIENDS`, `FOLLOWER_OF_CREATOR`, `SELF_ONLY`) | Creator info; content sharing guidelines |
| `allow_comments`, `allow_duet`, `allow_stitch` | Off unless turned on; a setting the creator turned off in TikTok stays off. Duet and stitch apply to videos only | Direct Post; content sharing guidelines |
| `your_brand`, `branded_content` | Commercial content disclosure; branded content cannot be "Only me" | Direct Post; content sharing guidelines |
| `ai_generated` | Labels the post as AI-generated | Direct Post (`is_aigc`) |
| `cover_timestamp_ms` | The frame used as the video's cover | Direct Post (`video_cover_timestamp_ms`) |
| `title`, `auto_add_music` | Photo posts only: a title up to 90 characters and TikTok's music | Photo post reference |

A target without media is refused with "TikTok needs a video or images". A target whose privacy level TikTok does not offer for the account is refused and the allowed levels are listed. A target set to "Only me" shows a warning that this is what apps TikTok has not audited are limited to.

## How publishing works

1. **Creator info.** `POST /v2/post/publish/creator_info/query/` reads the account's privacy levels and interaction settings right before posting, as TikTok asks. If TikTok says the account reached its daily limit, the attempt is retried later with TikTok's message.
2. **Start the post.** `POST /v2/post/publish/video/init/` with the caption and settings (`post_info`) and `source_info` of type `FILE_UPLOAD`: the size, the piece size and the number of pieces. Before the request Sendcast saves that a post is starting; after the answer it saves the `publish_id` and the upload address.
3. **Upload in pieces.** A video up to 64 MB goes in one piece; a larger one in 10 MB pieces, the last taking the remaining bytes (TikTok allows 5 to 64 MB pieces, a last piece up to 128 MB, and at most 1,000). Each piece is a `PUT` with `Content-Range` and `Content-Type`, streamed from disk, and the count of pieces sent is saved after each. TikTok answers `206` for each piece and `201` for the last.
4. **Processing.** The target is `processing`. Sendcast asks `POST /v2/post/publish/status/fetch/` every 10 seconds. `PUBLISH_COMPLETE` records the post: its public id and address (`https://www.tiktok.com/@<username>/video/<id>`) once TikTok gives one, which it does only for public posts that passed moderation; otherwise the `publish_id` and your profile address. `FAILED` fails the target with TikTok's `fail_reason`, except `internal`, which starts again.

**Restarts.** Nothing is published until TikTok has every piece, so a restart during the upload continues from the next piece with the saved address (valid for an hour). Once the post request was sent without a saved answer, or the last piece was sent, a restart cannot know whether TikTok publishes: the target becomes `needs_attention` and is not posted again on its own. A refused request (an error answer) clears the mark, so **Retry** may post.

**Errors.** TikTok answers `{"data": …, "error": {"code", "message"}}`; each error carries TikTok's code and message. `access_token_invalid` and `scope_not_authorized` are credentials errors. `rate_limit_exceeded`, `spam_risk_too_many_posts`, `spam_risk_too_many_pending_share`, `reached_active_user_cap` and server errors are temporary; the daily limits wait at least an hour. `unaudited_client_can_only_post_to_private_accounts` fails with a pointer to the audit. Other codes, such as `privacy_level_option_mismatch` or `spam_risk_text`, fail the target.

**Photo posts.** TikTok's photo posts have no file upload: TikTok pulls each photo from an address on a domain or prefix you verified (`PULL_FROM_URL`). Sendcast sends `POST /v2/post/publish/content/init/` with `media_type: PHOTO` and, in `photo_images`, one signed link per image: `<SENDCAST_PUBLIC_URL>/public/media/<expiry>/<signature>/<media id>.<ext>`. A link names one file and stops working after 2 days, which covers TikTok pulling the photos while it processes the post. The post is then followed with the same status poll as a video; TikTok publishes it on its own, so once the request is sent it is not sent again. `url_ownership_unverified` means the prefix or domain is not verified yet (step 6 of "Set up").

## Decisions taken from Postiz and siar

Read: Postiz `libraries/nestjs-libraries/src/integrations/social/tiktok.provider.ts` (commit b4b7d80) and siar `rust/src/providers/tiktok.rs` (commit b77f938), both read on 2026-12-06. Only behaviour was taken; no code was copied.

1. **Pieces.** Both send a file up to 64 MB in one piece and larger files in 10 MB pieces, the last taking the rest. Sendcast does the same, which fits TikTok's rules.
2. **Status poll instead of waiting.** Postiz returns after the upload and polls `status/fetch` separately so a retry never starts the post again; Sendcast does the same with its `processing` state.
3. **A lost answer to the last piece.** Postiz treats a network error on the upload as unknown and lets the status poll decide. Sendcast does this for the last piece; earlier pieces are simply sent again.
4. **Privacy from the creator info.** siar checks the target's privacy against `privacy_level_options` before posting; Postiz defaults to `PUBLIC_TO_EVERYONE`. TikTok's guidelines forbid a default, so Sendcast requires the choice and offers TikTok's list.
5. **Interactions start off.** Postiz sends `disable_comment` and the others from yes/no settings; Sendcast sends them off unless turned on, and keeps a setting off when the creator turned it off, as TikTok's guidelines ask.
6. **The public post id.** Postiz reads `publicaly_available_post_id` from the raw body because JavaScript rounds large integers; Sendcast reads it as a 64-bit integer, which needs no workaround. Both fall back to the profile address while there is none.
7. **Photo posts.** Both references pull photos from public addresses (siar checks the address is public first). Sendcast gives TikTok signed links to its own public address, valid for 2 days, and the core refuses photo targets when `SENDCAST_PUBLIC_URL` is not https; see "How publishing works".
8. **Error codes.** Postiz's list of TikTok codes (`spam_risk_*`, `reached_active_user_cap`, `unaudited_client_can_only_post_to_private_accounts`, `url_ownership_unverified`) matches TikTok's references. Postiz treats `spam_risk_too_many_posts` as a failure; the Sendcast spec makes it temporary, so it is retried.
9. **No PKCE.** Neither reference uses PKCE for TikTok's web login, and TikTok's web login page does not describe it.

## Checked against TikTok's documentation

Checked on 2026-12-06.

| Fact | Page |
|---|---|
| `POST /v2/post/publish/video/init/`: `post_info` (`privacy_level` required and from creator info, `title` up to 2,200 UTF-16 runes, `disable_duet`, `disable_stitch`, `disable_comment`, `video_cover_timestamp_ms`, `brand_content_toggle`, `brand_organic_toggle`, `is_aigc`), `source_info` (`FILE_UPLOAD`, `video_size`, `chunk_size`, `total_chunk_count`); 6 requests a minute; unaudited clients post privately; error codes and statuses | https://developers.tiktok.com/doc/content-posting-api-reference-direct-post |
| Pieces of 5 to 64 MB, the last up to 128 MB, 1 to 1,000 pieces, sequential; `Content-Range`; `206` and `201`; videos MP4, WebM, MOV, up to 4 GB and 10 minutes; images JPEG or WebP up to 20 MB | https://developers.tiktok.com/doc/content-posting-api-media-transfer-guide |
| `POST /v2/post/publish/creator_info/query/`: `privacy_level_options`, `comment_disabled`, `duet_disabled`, `stitch_disabled`, `max_video_post_duration_sec`; daily limits answered with `200` and an error code | https://developers.tiktok.com/doc/content-posting-api-reference-query-creator-info |
| `POST /v2/post/publish/status/fetch/`: `PROCESSING_UPLOAD`, `PROCESSING_DOWNLOAD`, `SEND_TO_USER_INBOX`, `PUBLISH_COMPLETE`, `FAILED`; `fail_reason` values; `publicaly_available_post_id` only for public, moderated posts | https://developers.tiktok.com/doc/content-posting-api-reference-get-video-status |
| Photo posts: `POST /v2/post/publish/content/init/`, `media_type: PHOTO`, only `PULL_FROM_URL`, up to 35 verified addresses, `title` up to 90 and `description` up to 4,000 UTF-16 runes | https://developers.tiktok.com/doc/content-posting-api-reference-photo-post |
| No default privacy; interactions unchecked by default; branded content not private; unaudited clients limited to `SELF_ONLY`, 5 users in 24 hours, private accounts; about 15 posts a day per creator | https://developers.tiktok.com/doc/content-sharing-guidelines |
| Web, terms and privacy addresses must be verified for apps made after 9 September 2024; Domain or URL prefix verification under URL properties; the website cannot be a landing or sign-in page and must show active privacy and terms links without a menu; apps never approved show the integration in a sandbox (checked 2026-12-18) | https://developers.tiktok.com/doc/getting-started-create-an-app, https://developers.tiktok.com/doc/app-review-guidelines |
| A verified domain covers its subdomains and every path under them; domain verification adds TikTok's string to the DNS records; media addresses must be https and must not redirect (checked 2026-12-18) | https://developers.tiktok.com/doc/content-posting-api-media-transfer-guide |
| Authorize address, comma-separated scopes, `client_key`, `state`, callback `error` and `error_description` | https://developers.tiktok.com/doc/login-kit-web |
| Access tokens last 2 hours (`expires_in`), refresh tokens 180 days (`refresh_expires_in`); a new refresh token at every renewal | https://developers.tiktok.com/doc/oauth-user-access-token-management |
| Token errors: `error`, `error_description`, `log_id`; `invalid_grant` and others | https://developers.tiktok.com/doc/oauth-error-handling |

The documentation did not confirm:

1. **The token endpoint's address and parameters.** The pages read describe them only by link. `https://open.tiktokapis.com/v2/oauth/token/` with `client_key`, `client_secret`, `code`, `grant_type`, `redirect_uri` (or `refresh_token`) comes from both references.
2. **The HTTP status of a refused token request.** Sendcast handles both an error status and `200` with an `error` field.
3. **The upload host** (`open-upload.tiktokapis.com`) listed in the declaration's hosts. Sendcast sends pieces to whatever `upload_url` TikTok returns; the host name comes from TikTok's examples as remembered, not from a page read on this date.
4. **The app review steps** (description, demo video, review time) in "Before you start" item 2 and "Set up". They come from TikTok's developer portal as commonly described, not from a page read on this date.
5. **That `video.publish` alone allows Direct Post** without `video.upload`. Both references also request `video.upload` and `video.list`; Sendcast asks only for what it uses.
6. **`user.info.profile` for the username.** The username is used for post addresses; without it the address falls back to the publish id.
7. **Where URL properties are verified.** The photo post reference says the photo addresses must be on a verified domain or URL prefix; the name and place of the **URL properties** page in the developer portal (step 6 of "Set up") and its verification steps come from the references and TikTok's portal as commonly described, not from a page read on this date.
