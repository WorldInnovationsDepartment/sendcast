# Instagram: post to professional accounts, through a Facebook Page or with Instagram Login

Two connectors publish to Instagram professional accounts (Business or Creator). They publish the same posts: one image, a carousel of up to 10 images and videos, or a single video as a reel, with a caption and an optional first comment. They differ in how you log in:

| | Instagram through a Facebook Page (`instagram_facebook`) | Instagram with Instagram Login (`instagram`) |
|---|---|---|
| Login | Facebook Login, choosing the Pages linked to your Instagram accounts | Instagram's own login |
| Needs a Facebook Page | Yes, linked to the Instagram account | No |
| Keys | The Meta app's App ID and App Secret, shared with Facebook Page | The Instagram App ID and Instagram App Secret of the same Meta app |
| API host | `graph.facebook.com` with the Page token | `graph.instagram.com` with the Instagram user token |
| Video | Uploaded directly to `rupload.facebook.com` | Fetched by Meta from a signed link to Sendcast's public address |
| Images | Fetched by Meta from a signed link to Sendcast's public address | Fetched by Meta from a signed link to Sendcast's public address |
| Access | Page token, does not expire | 60-day token, renewed by Sendcast at about 50 days |

Both are set up in one Meta app: see [the shared Meta setup](meta.md).

## Before you start

1. Only Instagram professional accounts (Business or Creator) can be published to; personal accounts are refused. Through a Facebook Page, the account must also be linked to a Page you manage.
2. You need your own Meta app. In development mode it publishes only for people with a role on the app (Instagram Login: accounts added as Instagram testers); publishing for anyone else needs Meta's App Review. Through a Facebook Page, if you got your Page role through a Business portfolio, Meta also asks for `ads_management` and `ads_read`.
3. Meta fetches images (and, with Instagram Login, video) from Sendcast's public address through signed links valid for 2 days, so `SENDCAST_PUBLIC_URL` must be an `https` address Meta can reach ([how](meta.md#media-fetched-from-sendcasts-public-address)). Through a Facebook Page, video is uploaded directly.
4. Instagram allows 100 API-published posts per account in 24 hours (a carousel counts as one), takes images in JPEG only, and has no text-only posts.

## Set up

1. Create the Meta app as described in [the shared Meta setup](meta.md):
   1. Through a Facebook Page: add Facebook Login for Business (reuse it if you set it up for Facebook Page).
   2. With Instagram Login: add the Instagram use case and open **API setup with Instagram login**.
2. Add the redirect address Sendcast shows (`{redirect_uri}`):
   1. Through a Facebook Page: `<public address>/connect/instagram_facebook/callback` in **Facebook Login for Business → Settings → Valid OAuth Redirect URIs**.
   2. With Instagram Login: `<public address>/connect/instagram/callback` under **API setup with Instagram login → Set up Instagram business login**.
3. Add the permissions:
   1. Through a Facebook Page: `instagram_basic`, `instagram_content_publish`, `instagram_manage_comments`, `instagram_manage_insights` (for analytics), `pages_show_list`, `pages_read_engagement`.
   2. With Instagram Login: `instagram_business_basic`, `instagram_business_content_publish`, `instagram_business_manage_comments`, `instagram_business_manage_insights` (for analytics), and add your Instagram account as an Instagram tester (**App roles**) while the app is in development mode.
4. Copy the keys into Sendcast:
   1. Through a Facebook Page: the **App ID** and **App Secret** (**App settings → Basic**). Sendcast does not ask again if you entered them for Facebook Page.
   2. With Instagram Login: the **Instagram App ID** and **Instagram App Secret** shown on the Instagram login page (not the Meta App ID).
5. Check that `SENDCAST_PUBLIC_URL` is this instance's `https` address, reachable from the internet, then connect:
   1. Through a Facebook Page: Facebook asks which Pages to share; choose the Pages linked to your Instagram accounts, then choose which accounts to save in Sendcast.
   2. With Instagram Login: log in with the Instagram account itself.

A login that finds no professional account fails and says to switch the account to a professional one (Instagram app: **Settings → Account type and tools**) and, through a Facebook Page, to link it to a Page (**Page settings → Linked accounts**).

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Caption | 2,200 characters, at most 30 hashtags and 20 @ tags | IG User Media reference ("Maximum 2200 characters, 30 hashtags, and 20 @ tags") |
| Media | At least 1; a post without media is refused at validation ("Instagram needs at least one image or video") | Content publishing: every post is a media container |
| One image | JPEG, up to 8 MB, aspect ratio 4:5 to 1.91:1; other types and ratios are accepted with the option `fit_images`, which prepares a JPEG copy | IG User Media reference, image specifications |
| One video | Published as a reel; MP4 or MOV, 3 seconds to 15 minutes, up to 300 MB | IG User Media reference, reel specifications; single feed videos are reels |
| Carousel | 2 to 10 images and videos mixed; the caption is set on the carousel, not on its items | Connector catalogue specification (Meta now allows 20; see below) |
| Alternative text | On images, up to 1,000 characters (`alt_text`) | IG User Media reference |
| Option `share_to_feed` | For a reel: also show it in the main feed (default) or only in the Reels tab | IG User Media reference |
| Option `first_comment` | A comment added by the account right after publishing | IG Media comments endpoint |
| Option `fit_images` | `off` (default), `pad` or `crop`: what Sendcast does with an image Instagram would refuse (not a JPEG, a ratio outside 4:5 to 1.91:1, over 8 MB). See [Images Instagram would refuse](#images-instagram-would-refuse) | Sendcast's own; the limits are the image specifications above |
| Option `fit_background` | The colour `pad` fills with, and shows through transparent areas: `white` (default), `black`, `auto` (the image's average edge colour) or `#rrggbb` | Sendcast's own |
| Option `allow_3_4` | `true` treats 3:4 (0.75) as the tallest accepted ratio instead of 4:5 (0.8): 3:4 images are sent as they are and `fit_images` pads or crops to 3:4. Default off. Meta's reference still says 4:5; see [Is 3:4 accepted?](#is-34-accepted) | Sendcast's own |
| Public links | Images (and, with Instagram Login, video) are fetched by Meta from signed links to Sendcast's public address, valid for 2 days. A target with such media is refused with `public_address_needed` unless `SENDCAST_PUBLIC_URL` is `https` | [meta.md](meta.md#media-fetched-from-sendcasts-public-address) |

## Images Instagram would refuse

Instagram's API takes JPEG only, from 4:5 (0.8) to 1.91:1, up to 8 MB. A common design is 3:4 (a 3504×4672 phone photo or a portrait poster), which is narrower than 4:5. By default Sendcast refuses such an image when the post is saved, with the reason (`aspect_ratio`, `media_type_not_supported` or `media_too_large`) and a hint naming `fit_images`.

Set the target option `fit_images` and Sendcast prepares the image instead:

| `fit_images` | What happens to an image Instagram would refuse |
|---|---|
| `off` (default) | The post is refused, as above |
| `pad` | The whole image is kept, centred on a canvas of the nearest accepted ratio (4:5 for a portrait, 1.91:1 for a banner), with bands of `fit_background` on the short sides |
| `crop` | The long side is cut from both ends to the nearest accepted ratio; the image fills the frame |

In both modes the result is a JPEG at quality 90, scaled down to 1440 px wide (Instagram's maximum; never scaled up), transparency flattened onto `fit_background`, and the camera's rotation applied. An image Instagram already takes (a JPEG within the ratios and under 8 MB) is sent as it is, untouched.

The preparation happens just before publishing, once per file and setting. The prepared copy is stored as its own file next to the original (`design-fitted.jpg`) and cleaned up like any media that no post uses. The original is never changed, so the same post sent to other platforms publishes the original. Colour profiles are not converted: Instagram converts to sRGB itself. Animated GIFs and WebP use their first frame. Sendcast decodes images of up to 64 million pixels (about 8000×8000); a 16-megapixel photo (3504×4672) takes about 150 MB of memory for under a second while it is prepared, and images are prepared one at a time.

### Is 3:4 accepted?

Meta's reference says 4:5 to 1.91:1, and error 36003 / 2207009 refuses anything outside. The Instagram app itself takes 3:4 (Instagram Help Center, "Image resolution of photos you share on Instagram": 1.91:1 to 3:4), and some scheduler vendors report that the API takes 3:4 too, while others report it refuses it; Sendcast has not confirmed it against its own accounts. So the default follows Meta's reference. To try 3:4, set `allow_3_4` on a target and read the result: if Instagram answers 2207009, turn it off and use `fit_images`.

## How publishing works

Requests carry the token in the `Authorization` header. Containers stay invisible until they are published, and Meta deletes unpublished ones after 24 hours.

1. **Containers.** For each file not yet in progress, `POST /v27.0/{ig-user-id}/media`:
   1. An image: `image_url` (a signed link to the file on Sendcast's public address), `alt_text`.
   2. A single video: `media_type=REELS`, `share_to_feed`; a video in a carousel: `media_type=VIDEO`.
   3. In a carousel each item gets `is_carousel_item=true`; a single item gets the `caption`.
   4. Video through a Facebook Page: `upload_type=resumable`, then the file is streamed to `rupload.facebook.com/ig-api-upload/v27.0/{container-id}` with `offset` and `file_size`. With Instagram Login: `video_url`, a signed link like `image_url`.

   Each container id, and each finished upload, is saved before the next step.
2. **Processing.** Sendcast reads `GET /{container-id}?fields=status_code,status` for every container. While any is `IN_PROGRESS`, the target is `processing` and Sendcast asks again every 30 seconds. `ERROR` or `EXPIRED` fails the target with Meta's reason, and nothing is published.
3. **Carousel.** When every item is `FINISHED`, `POST /{ig-user-id}/media` with `media_type=CAROUSEL`, the `children` ids and the caption; its id is saved and its status read the same way.
4. **Publish.** `POST /{ig-user-id}/media_publish` with `creation_id`. A "posting" mark is saved first: if the answer is lost, the target needs attention instead of publishing twice.
5. **Address.** `GET /{media-id}?fields=permalink` gives the address the target records.
6. **First comment.** `POST /{media-id}/comments` with `message`. If it fails, the post stays, the target becomes `partial`, and **Retry** adds only the comment.

## Analytics

Both logins collect your Instagram numbers automatically when the login granted the insights permission: `instagram_manage_insights` through a Facebook Page, `instagram_business_manage_insights` with Instagram Login. An account connected without it keeps publishing; its page says "reconnect to collect analytics". Connect it again and allow every permission.

What Sendcast collects:

1. Every feed post, reel and album on the account, found once a day (`GET /{ig-user}/media`), whether or not Sendcast published it. The first run looks back 90 days, up to 200 posts.
2. Each post's insights about 1 hour, 1 day, 3 days, 7 days, 30 days and 90 days after it was published: views, reach, likes (shown as reactions), comments, shares and saves. Reels also give the average watch time and the total watch time.
3. Instagram's numbers settle over the first two days, so a snapshot taken within 48 hours of publishing is marked partial.
4. When Instagram withholds one number for a post (error code 10), that number is left empty rather than 0 and the rest are still collected.
5. Account days: reach and new followers per day, and the follower count on the day of collection. Instagram gives new followers only for accounts with at least 100 followers.

**Stories are not tracked.** Their numbers last only 24 hours and Instagram sends them through webhooks, which Sendcast does not receive.

## Decisions taken from Postiz and siar

Read: Postiz `libraries/nestjs-libraries/src/integrations/social/instagram.provider.ts` and `instagram.standalone.provider.ts` at commit b4b7d80, and siar `rust/src/providers/instagram.rs` and `rust/src/providers/facebook.rs` at commit b77f938, all on 2026-12-06. Only behaviour was studied; no code was copied.

1. **Two logins, separate keys for Instagram Login.** Postiz configures `INSTAGRAM_APP_ID` and `INSTAGRAM_APP_SECRET` for Instagram Login and `FACEBOOK_APP_ID` for the Facebook path; siar does the same. This matches Meta's documentation, so only the Facebook path shares the `meta` family.
2. **Accounts from the Pages' `instagram_business_account`.** Both read `/me/accounts` with that field and use the Page token. Postiz also reads Business portfolio Pages; Sendcast does not (no `business_management`).
3. **Containers, status, then `media_publish`.** Both create containers, poll `status_code` and publish; Postiz waits a few seconds between checks, Sendcast lets the scheduler poll every 30 seconds.
4. **Public addresses for media.** Both pass `image_url` and `video_url` from their own public file hosting; siar refuses files without one. Sendcast serves the file itself through a signed link on its own public address, valid for 2 days, and the core refuses such media when `SENDCAST_PUBLIC_URL` is not `https`. On the Facebook path it uploads video to `rupload.facebook.com`, where Meta documents resumable upload.
5. **Single videos as reels.** Postiz publishes a single video as `REELS`, as Meta requires now.
6. **Carousel size.** Postiz allows 20 items, as Meta now does. Sendcast keeps 10, the number in the connector catalogue's specification.
7. **Errors.** Postiz maps about 40 `2207xxx` subcodes to its own messages. Sendcast keeps Meta's `error_user_msg` and classifies by code ([meta.md](meta.md#errors)); 2207042 and 2207051 (publishing limits) are retried later.

## Checked against Meta's documentation

Checked on 2026-12-06.

| Fact | Page |
|---|---|
| Hosts and tokens per login (Facebook Login: `graph.facebook.com`, `rupload.facebook.com`, Page token; Instagram Login: `graph.instagram.com`, Instagram user token); permissions `instagram_basic`, `instagram_content_publish`, `pages_read_engagement` (plus `ads_management`, `ads_read` for Business portfolio roles) and `instagram_business_basic`, `instagram_business_content_publish`; JPEG only; container states `EXPIRED`, `ERROR`, `FINISHED`, `IN_PROGRESS`, `PUBLISHED`; containers expire after 24 hours; 100 posts per 24 hours; `content_publishing_limit` | https://developers.facebook.com/docs/instagram-platform/content-publishing |
| Instagram Login: `upload_type=resumable` only with Facebook Login; media must be on a public server; examples on `graph.instagram.com/v27.0` | https://developers.facebook.com/docs/instagram-platform/instagram-api-with-instagram-login/content-publishing |
| Business Login for Instagram: Instagram App ID and Secret; `www.instagram.com/oauth/authorize`; `POST api.instagram.com/oauth/access_token`; `GET graph.instagram.com/access_token?grant_type=ig_exchange_token`; `GET graph.instagram.com/refresh_access_token?grant_type=ig_refresh_token` (token at least 24 hours old); 60-day tokens; the `instagram_business_*` scope names | https://developers.facebook.com/docs/instagram-platform/instagram-api-with-instagram-login/business-login |
| Caption 2,200 characters, 30 hashtags, 20 @ tags; images JPEG, 8 MB, 4:5 to 1.91:1; reels MOV or MP4, 3 s to 15 min, 300 MB; `alt_text` up to 1,000 characters on images; `share_to_feed`; resumable upload for reels and carousel videos | https://developers.facebook.com/docs/instagram-platform/instagram-graph-api/reference/ig-user/media |
| Graph API v27.0 | https://developers.facebook.com/docs/graph-api/changelog |

The documentation did not confirm these facts:

1. **The posting limit.** The content publishing guide says 100 posts per 24 hours in one section and 50 in its carousel section. Sendcast states 100 and lets Instagram's own refusal (2207042) retry later.
2. **The carousel size.** Meta's pages now say up to 20 items; Sendcast declares 10 from the connector catalogue's specification.
3. **`instagram_manage_comments` and `instagram_business_manage_comments` for the first comment**, and `POST /{media-id}/comments`, are from the comment moderation pages, not the pages listed above.
4. **The `account_type` field** used to refuse a personal account at Instagram Login is from the IG User reference; Meta's login is meant for professional accounts and may refuse personal ones itself.
5. **What Meta needs from the file's address beyond being public.** Meta documents only that the address must be public; Sendcast's links end in the file's extension and are served with the file's type.
