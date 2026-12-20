# X: post to your X account

The X connector publishes posts, hand-written threads, images and video to your X account through an X developer app you create. Each Sendcast instance uses its owner's own app, so X bills your app, not anyone else's.

## Before you start

1. X charges per request, and your app needs credits or a plan that allows creating posts, or X refuses every post. A post with a link costs more than ten times as much as one without (see [Access and prices](#access-and-prices)).
2. Posts longer than 280 counted characters need an X Premium subscription on the account (see [Long posts](#long-posts)).

## Set up your app

1. Open the X developer console at https://console.x.com and create a project and an app. X sells API access per request. Give the app credits or a plan that allows creating posts, or X refuses every post (see [Access and prices](#access-and-prices)).
2. In the app's **User authentication settings**:
   1. Choose **OAuth 2.0**.
   2. For the app type, choose **Web App, Automated App or Bot**. This makes it a confidential client, which has a client secret.
   3. For app permissions, choose **Read and write**.
3. Add Sendcast's redirect address as the **Callback URI / Redirect URL**. Sendcast shows the exact address in **Accounts → Connect → X**; it is `<SENDCAST_PUBLIC_URL>/connect/x/callback`. X also asks for a website address; any address you own will do.
4. Copy the **OAuth 2.0 Client ID** and **Client Secret** into Sendcast, choose **Start login**, and approve on X.

Sendcast asks for `tweet.read`, `tweet.write`, `users.read`, `media.write` and `offline.access`. With `offline.access`, X issues a refresh token, so the account renews itself: access lasts two hours and Sendcast renews it when needed. X may issue a new refresh token on each renewal. Sendcast stores the new refresh token and the new access token in the same database transaction, so a crash between the two cannot lose the only working refresh token.

If the app's permissions are not **Read and write**, X grants the login without `tweet.write`. Sendcast then refuses the account and says which setting to change.

## Long posts

X counts up to 280 per post. Accounts with an X Premium subscription may post longer text; Sendcast then allows 25,000. At login Sendcast reads the account's `subscription_type` and `verified_type`. A subscription other than `None`, or a blue check, sets the account's **Long posts** setting. You can change the setting under **Accounts → X → Settings** if X's answer was wrong.

## How length is counted

Sendcast counts the way X counts (twitter-text, configuration v3):

1. Text is normalised to Unicode NFC first.
2. Latin script, most punctuation and a few general punctuation ranges weigh 1. Everything else, including CJK, weighs 2.
3. An emoji weighs 2, however many code points it is made of: skin tones, joined family emoji, flags and keycaps.
4. A link weighs 23, whatever its length, because X shortens it to `t.co`. A link has `http://` or `https://` in front, or is a bare address with a known ending such as `example.com`.

The counter in the composer and validation use the same code. It is checked against the 22 weighted-length test vectors from twitter-text's conformance suite (`src/connectors/x/vectors.json`, from `conformance/validate.yml`). The vectors cover the emoji, CJK and link cases, including long links and internationalised domain names.

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Text | 280 counted characters, or 25,000 for long posts | Counting characters; Create post |
| Images | 1 to 4 per post or part; JPEG, PNG, WebP up to 5 MB, GIF up to 15 MB | Media introduction |
| Animated GIF | 1, on its own | Create post ("up to 4 photos, 1 animated GIF, or 1 video") |
| Video | 1 per post or part, MP4 or MOV, up to 20 min and 8 GB | Media introduction (`tweet_video` default; Premium accounts may post longer, not yet used) |
| Images and video together | Refused at validation | Create post |
| Alternative text | Up to 1,000 characters per image | Create media metadata |
| Thread | Up to 25 parts, each validated on its own | Sendcast's own cap |

Sendcast never splits text into parts on its own. A thread is the parts you write. Each part has its own counter and its own media, and an error names the part it is about.

## How publishing works

1. **Media.** Each file goes through X's chunked upload:
   1. `POST /2/media/upload/initialize` sends the media type, the size and a category (`tweet_image`, `tweet_gif` or `tweet_video`).
   2. `POST /2/media/upload/{id}/append` sends the file as multipart pieces of 4 MB, read from disk one piece at a time. X recommends 5 MB or less.
   3. `POST /2/media/upload/{id}/finalize` ends the upload.
   4. Each image's alternative text is then set with `POST /2/media/metadata`.

   Progress is saved after every piece, so a restart continues from the next piece.
2. **Processing.** When X answers `finalize` with `processing_info` (video, GIF), the target is `processing`. Sendcast asks `GET /2/media/upload?command=STATUS&media_id=…` after X's `check_after_secs`:
   1. `succeeded` goes on to posting.
   2. `failed` fails the target with X's reason.
3. **Posts.** Each part is posted with `POST /2/tweets` (`text`, `media.media_ids`, and from the second part on `reply.in_reply_to_tweet_id` of the previous part). The id and address (`https://x.com/<handle>/status/<id>`) of every published part are saved before the next part is sent. The target records the first part's address.

**A thread that stops midway.** If a part fails after earlier parts were published, the target becomes `partial`. Its progress lists the published parts with their addresses, and the reason names the failing part ("part 3 of 5: …"). **Retry** continues from the first unpublished part, as a reply to the last published one. Published parts are never posted again.

**A restart while a post request was in flight.** Sendcast cannot know whether that post went out. The target becomes `needs_attention`, or `partial` when earlier parts are public, and nothing is posted twice. Uploads alone are not public, so a restart during an upload simply continues.

**Rate limits.** X's `x-rate-limit-reset` header tells Sendcast when to retry a `429`.

## Comments

A target can carry a comment (`targets[].comment.text`); Sendcast posts it as a reply once the post is published. A thread's reply goes under its last part, so it reads after the whole thread. The reply follows the same limit as a post (280, or 25,000 with long posts) and the same counting; a `{link:…}` to another account counts as 23 characters, as X counts every link. A reply with a link costs more on X, like a post with one: Sendcast warns about it at `comment.text`. If X's answer is lost after the reply was sent, the comment needs attention instead of being sent again (X refuses the same text twice).

## Access and prices

X sells API access per request, and X sets the prices. At the time of checking, X's pricing page listed:

1. Create a post: $0.015.
2. Create a post with a link: $0.200.
3. Set media metadata (alternative text): $0.005.

Prices change. Read the current ones at https://docs.x.com/x-api/getting-started/pricing.

Because a link costs more than ten times as much, the composer shows a note on any X part that contains a link. The note does not stop the post.

If X refuses a request because the app is not enrolled, lacks the needed access, or has no credits left, the error says so. X answers `403` with a problem type ending in `client-forbidden`, or `402`. The error also links to this guide. Fix it in the developer console and retry the target.

## Analytics

X analytics are **off** for every X account until you turn them on, because X charges for every read. The switch is on the account's page in Sendcast, or `sendcast analytics-set --account <id> --enabled true`. Both show the monthly estimate first.

What Sendcast collects:

1. Your own posts, found daily through your timeline (`GET /2/users/:id/tweets`, replies and reposts excluded). Discovery stops at the newest post it already knows, so a steady day costs about one read per new post. The first run looks back 90 days, up to 200 posts.
2. Each post's numbers about 1 hour, 1 day, 3 days, 7 days, 30 days and 90 days after it was published, then never again. Up to 100 posts are read in one request (`GET /2/tweets?ids=…`). Impressions are shown as views, likes as reactions, replies as comments, reposts plus quotes as shares, and bookmarks as saves. X gives no reach, so it is shown as not available.
3. **Private numbers for 30 days.** X gives a post's private and organic numbers (profile clicks, link clicks, engagements, organic impressions) only in the first 30 days after it was published. Sendcast asks for them only in that window; later checks read the public numbers only. If X refuses the private numbers, the check falls back to the public ones and still succeeds.
4. Your follower count once a day (`GET /2/users/me`).

**What it costs.** Each post is read at most 7 times over its life (1 discovery and 6 checks), plus 30 user reads a month for the follower count. At X's published rate on 2026-12-10, $0.005 per post read and $0.010 per user read, an account that posts 30 times a month costs about 240 reads, or $1.35 a month. Sendcast bases the estimate on your last 30 days of posts (30 when there are none yet). X does not charge again for a post read twice in the same UTC day, and reads of your own timeline cost less when you own the developer app, so the real cost is usually lower. Prices change: check the current ones in the X developer console (https://console.x.com).

"Collect now" reads every post still on its schedule, so it costs more than a scheduled run. Sendcast allows it once every 15 minutes per account.

## Decisions taken from Postiz and siar

1. **Alternative text goes through `POST /2/media/metadata`** after the upload is finalised, as siar does. The post body has no field for it.
2. **Images use the same chunked upload as video.** One upload path covers every media type and keeps memory flat for 15 MB GIFs.
3. **Threads are reply chains.** Each part replies to the previous part's id, as both projects do. Postiz also posts long text as several parts; Sendcast does not, because the spec says Sendcast never splits text.

Only behaviour was studied; no code was copied.

## Checked against X's documentation

Checked on 2026-12-05.

| Fact | Page |
|---|---|
| Authorize at `https://x.com/i/oauth2/authorize`, PKCE with `S256`, the scopes used, access tokens valid two hours, refresh tokens only with `offline.access` | https://docs.x.com/fundamentals/authentication/oauth-2-0/authorization-code |
| Token endpoint `https://api.x.com/2/oauth2/token`, confidential clients authenticate with HTTP Basic, the refresh request | https://docs.x.com/fundamentals/authentication/oauth-2-0/user-access-token |
| Weighted counting: weights 1 and 2, emoji 2, links 23 | https://docs.x.com/fundamentals/counting-characters |
| `POST /2/tweets`: `text`, `media.media_ids`, `reply.in_reply_to_tweet_id`, `data.id`; up to 4 photos, 1 GIF or 1 video | https://docs.x.com/x-api/posts/create-post |
| `GET /2/users/me` with `profile_image_url`, `verified_type`, `subscription_type` | https://docs.x.com/x-api/users/get-my-user |
| Chunked upload: initialize, append (multipart, `segment_index`), finalize, STATUS, `processing_info`, pieces of 5 MB or less | https://docs.x.com/x-api/media/quickstart/media-upload-chunked |
| Alternative text, `POST /2/media/metadata` | https://docs.x.com/x-api/media/create-media-metadata |
| Media types and sizes: images 5 MB, GIF 15 MB, post video 20 min / 8 GB | https://docs.x.com/x-api/media/introduction |
| Prices per request | https://docs.x.com/x-api/getting-started/pricing |
| `client-forbidden`: "App not enrolled or lacks required access" | https://docs.x.com/x-api/fundamentals/response-codes-and-errors |

The docs did not confirm three things:

1. **Refresh-token rotation.** The refresh example shows no answer. Sendcast stores whatever refresh token X returns and keeps the old one only if none comes back.
2. **The 25,000 limit for long posts.** The create-post page only says that Premium accounts may post more than 280. 25,000 is what X's apps allow today.
3. **The 1,000-character limit for alternative text.** It appears only in the schema summary.

The first real posts (below) settle them.

## First real posts

Recorded for task 11.6 of the first change.

Published from the author's instance on a Raspberry Pi (aarch64, Debian 13, Sendcast 7d2f898), reached through Tailscale Serve.

| Date | Post | Result |
|---|---|---|
| 2026-12-05 | Text post | Published: https://x.com/DanyloVorvul/status/2129315570591899972 |
| | Three-part thread | Not yet run |
| | Image post with alternative text | Not yet run |
| | Video post | Not yet run |

The PKCE login with the author's own app (confidential client, Read and write, pay-per-use credits) worked as described above.
