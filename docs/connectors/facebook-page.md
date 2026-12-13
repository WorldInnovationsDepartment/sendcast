# Facebook Page: post to the Pages you manage

The Facebook Page connector publishes text posts, link posts, posts with up to 10 images, feed videos and reels to Facebook Pages you manage, with an optional first comment. With the option `post_as: story`, one photo or video is published as a story instead, with no text; it disappears after 24 hours. It logs in with Facebook Login through your own Meta app, then lets you choose which of your Pages to save; each Page becomes one account with its own Page access token. The Meta app is shared with Instagram through a Facebook Page: see [the shared Meta setup](meta.md).

## Before you start

1. You need your own Meta app. While it is in development mode it can publish only to Pages of people who have a role on the app (you); publishing for anyone else needs Meta's App Review of each permission and a verified business.
2. Only Facebook Pages can be published to, not personal profiles or groups, and your Facebook user needs the Create content task on each Page.
3. Meta allows 30 reels per Page in 24 hours through the API.
4. A story (`post_as: story`) takes one photo or a vertical video of 3 to 60 seconds, carries no text, link or first comment, and disappears after 24 hours. It needs no permission beyond the ones above.

## Set up

1. Create the Meta app and add Facebook Login for Business as described in [the shared Meta setup](meta.md).
2. In **Facebook Login for Business → Settings**, add `{redirect_uri}` (shown on Sendcast's connection screen, `<public address>/connect/facebook_page/callback`) to **Valid OAuth Redirect URIs**.
3. Add the permissions `pages_show_list`, `pages_read_engagement`, `pages_manage_posts` and `pages_manage_engagement` (**Use cases → Customize**).
4. Copy the **App ID** and **App Secret** (**App settings → Basic**) into Sendcast. Instagram through a Facebook Page uses the same keys, so Sendcast does not ask for them again.
5. Connect, choose the Pages to share with the app when Facebook asks, then choose which of them to save in Sendcast.

When the login finds one Page, Sendcast saves it at once. When it finds several, Sendcast holds them, sealed, for 15 minutes and shows the choice screen (`pick-accounts` in the CLI). Each saved Page is named after the Page. Pages on which your user lacks the Create content task are left out. A login that finds no Page fails with "a Facebook Page is required".

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Text | 63,206 characters | Not in Meta's documentation; see below |
| Images | Up to 10, JPEG, PNG, GIF or WebP, up to 4 MB each | Up to 10 from the connector catalogue's specification; 4 MB from Meta's Page photo error (subcode 1366046, "smaller than 4 MB"), see below |
| Video | 1 per post, MP4 or MOV, up to 1 GB and 20 minutes, as a feed video or a reel | Non-resumable video upload limits; see below |
| Images and video together | Refused | A Page feed post attaches photos; a video is its own post |
| Story | Option `post_as: story`: exactly one photo, or one vertical (9:16) video of 3 to 60 seconds; no text, link, video title or first comment; checked at validation. The photo or video must not have been used in a previously published post | Facebook Stories API guide |
| Reel | Option `video_as: reel`: vertical (9:16), 3 to 90 seconds; checked at validation | Reels publishing guide |
| Link | Option `link`: an http(s) address shown with a preview; only on posts without images or video | Pages API `/{page-id}/feed` `link` |
| Video title | Option `video_title` | Video and reels APIs `title` |
| First comment | Option `first_comment`: added by the Page right after the post | Pages API `/{object-id}/comments` |

A post needs text, a link, an image or a video; an empty one is refused at validation.

## How publishing works

Requests use the Page access token in the `Authorization` header, never in an address.

1. **Text and link posts.** `POST /v27.0/{page-id}/feed` with `message` and `link`. Sendcast sets a "posting" mark in the target's progress first; if the answer is lost, the target needs attention instead of posting twice.
2. **Images.** Each image is streamed from disk to `POST /v27.0/{page-id}/photos` with `published=false`, and its photo id is saved. Unpublished photos are invisible. Then one `POST /{page-id}/feed` with `attached_media` lists every photo, so the images appear as one post.
3. **Feed video.** The video is streamed in one request to `POST graph-video.facebook.com/v27.0/{page-id}/videos` with `description` and `title`. A lost answer needs attention, because Facebook may have created the video.
4. **Reel.** `POST /{page-id}/video_reels` with `upload_phase=start` returns a video id (saved). The file is streamed to `rupload.facebook.com/video-upload/v27.0/{video-id}` with the `offset` and `file_size` headers (saved as uploaded). Then `upload_phase=finish` with `video_state=PUBLISHED` and the description asks Facebook to publish it once processed. The target becomes `processing`, and Sendcast reads `GET /{video-id}?fields=status` until the publishing phase is complete; a processing error fails the target with Facebook's reason.
5. **Story.** A photo story uploads the photo unpublished as in step 2, then `POST /{page-id}/photo_stories` with its `photo_id`; the answer's `post_id` is the story. A video story starts, uploads and finishes on `/{page-id}/video_stories` like a reel (step 4), except the finish takes only `video_id` and answers with the story's `post_id`; if it does not, Sendcast polls the video status as for a reel. The recorded address is `https://www.facebook.com/stories/{post_id}`.
6. **Address.** Sendcast reads the post's `permalink_url` and records it (a reel's address is `https://www.facebook.com/reel/{id}`, a feed video's `https://www.facebook.com/{page-id}/videos/{id}`).
7. **First comment.** `POST /{post-id}/comments` with the comment. If it fails, the post stays published, the target becomes `partial` and the reason says the comment failed; **Retry** adds only the comment.

Progress is saved after each upload, each publish request and the comment, so a retry or a restart never repeats a finished step.

## Decisions taken from Postiz and siar

Read: Postiz `libraries/nestjs-libraries/src/integrations/social/facebook.provider.ts` at commit b4b7d80, and siar `rust/src/providers/facebook.rs` at commit b77f938, both on 2026-12-06. Only behaviour was studied; no code was copied.

1. **Pages from `/me/accounts` after a long-lived token.** Both exchange the code, then exchange the user token with `fb_exchange_token` before reading Pages, so the Page tokens do not expire. Postiz also reads Pages owned through Business portfolios (`/me/businesses`), which needs `business_management`; Sendcast does not ask for that permission and reads `/me/accounts` only.
2. **Photos uploaded unpublished, then one feed post.** Both attach unpublished photos with `attached_media`. They send photos by public address (`url`); Sendcast streams the file as `source`, because it has no public address.
3. **Feed video in one request to graph-video.** siar streams the file to `graph-video.facebook.com/{page}/videos` as `source`; Postiz sends a public address. Sendcast streams the file.
4. **Reels.** siar starts, uploads by `file_url` and finishes with `video_state=PUBLISHED`; Sendcast uploads the bytes to `rupload.facebook.com`, as the reels guide allows for local files.
5. **First comment on the new post id.** Both comment on the returned id. Postiz retries nothing after a comment fails; Sendcast keeps the post and lets a retry add only the comment.
6. **Errors.** Postiz maps many subcodes to messages (1366046 photo size, 1390008 temporarily blocked, 190 and 490 re-authentication). Sendcast keeps Meta's own message and classifies by code (see [meta.md](meta.md)); subcode 1390008 is retried after an hour, as Postiz does.
7. **Text limit 63,206.** From Postiz's `maxLength`.

## Checked against Meta's documentation

Checked on 2026-12-06; the story facts on 2026-12-13.

| Fact | Page |
|---|---|
| Graph API v27.0 is the latest version (2026-11-04) | https://developers.facebook.com/docs/graph-api/changelog |
| Login dialog `www.facebook.com/v27.0/dialog/oauth` (`client_id`, `redirect_uri`, `state`, `response_type`, `scope`); code exchange `GET graph.facebook.com/v27.0/oauth/access_token` with `client_id`, `redirect_uri`, `client_secret`, `code`; no PKCE parameters documented | https://developers.facebook.com/docs/facebook-login/guides/advanced/manual-flow |
| Publishing needs a Page token from a person with the `CREATE_CONTENT` task and `pages_show_list`, `pages_read_engagement`, `pages_manage_posts` | https://developers.facebook.com/docs/video-api/guides/publishing |
| Stories: photo uploaded unpublished, then `POST /{page-id}/photo_stories` with `photo_id`; video through `/{page-id}/video_stories` start, upload to `rupload.facebook.com`, finish with `video_id`; both answers carry `post_id`; permissions `pages_manage_posts`, `pages_read_engagement`, `pages_show_list` and the `CREATE_CONTENT` task, already asked for; photo up to 10 MB; video 9:16, at most 60 seconds; media must not have been used in a previously published post | https://developers.facebook.com/documentation/video-api |
| Reels: `video_reels` start, upload to `rupload.facebook.com/video-upload/{version}/{video-id}` with `Authorization: OAuth`, `offset`, `file_size`, finish with `video_state=PUBLISHED`, `description`, `title`; status phases; 3 to 90 seconds, 9:16; 30 reels per Page per 24 hours | https://developers.facebook.com/docs/video-api/guides/reels-publishing |

The documentation did not confirm these facts:

1. **The 63,206-character text limit.** Not stated; taken from Postiz.
2. **The 4 MB image limit.** Not stated on the pages read; taken from the Page photo error Postiz maps (subcode 1366046).
3. **The 1 GB and 20-minute feed video limit for a one-request upload.** The video publishing guide read now describes only the Resumable Upload API with a user token; Sendcast stores only Page tokens, so it uses the one-request `source` upload siar uses, with the limits Meta gave for it in earlier Video API documentation.
4. **Up to 10 images per post.** No limit for `attached_media` is stated; 10 comes from the connector catalogue's specification.
5. **`pages_manage_engagement` for the first comment**, and Page tokens not expiring when read with a long-lived user token, are from Meta's access token and Pages documentation as it stood before this check, not from the pages listed above.
