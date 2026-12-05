# Tumblr: post to the blogs you choose

The Tumblr connector publishes text, images and video with tags to your Tumblr blogs. You log in with your own Tumblr app. When your account has several blogs, Sendcast lists them after the login and you choose which to connect; each chosen blog becomes its own account.

## Before you start

1. Tumblr does not review apps: any Tumblr account can register one, and it works at once.
2. Tumblr limits each account to 250 posts, 250 images, 20 videos and 60 minutes of video a day, and each app to 1,000 requests an hour and 5,000 a day.
3. Access lasts about 40 minutes and Sendcast renews it with a refresh token. Tumblr replaces the refresh token at each renewal, so if you connect several blogs from one login and one blog's renewal fails, reconnect and choose all those blogs again.

## Set up

1. Open https://www.tumblr.com/oauth/apps and choose **Register application**.
2. Fill in the application name, website, description and email, and enter your Sendcast address as the **Default callback URL**.
3. Enter the redirect address Sendcast shows (`https://<your Sendcast>/connect/tumblr/callback`) as the **OAuth2 redirect URLs**, then register the application.
4. Copy the **OAuth Consumer Key** and the **Secret Key** into Sendcast (**Accounts → Connect → Tumblr**), then connect and choose your blogs.

Sendcast asks for the scopes `basic write offline_access` and refuses a login that did not grant `write`.

**Several blogs.** Tumblr's `GET /v2/user/info` lists every blog the account can post to. With one blog, it is saved at once. With more, Sendcast shows the choice screen (or `list-pending-logins` and `pick-accounts` in the CLI) for 15 minutes; the blogs you do not choose are dropped with their tokens. Each blog is stored by its `uuid`, which stays the same when the blog is renamed.

**Renewal.** Every connected blog of one login holds the same tokens. Tumblr answers each renewal with a new refresh token, and the old one may stop working. Sendcast cannot yet share one token between accounts, so renewing one blog can leave the others with a spent refresh token. Their next renewal then fails as a credentials error with that explanation, and the account shows `reconnect required`. Connecting one blog per login avoids this.

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Text | Up to 100,000 characters, sent as paragraphs (split on blank lines), each block at most 4,096 code points | NPF post content limits (4,096 per text block, 1 MB per post); the 100,000 cap is Sendcast's |
| Images | Up to 30 per post, at most 10 MB each, JPEG, PNG or GIF, with alternative text | 10 MB: legacy post docs; 30: Postiz (see below) |
| Video | 1 per post, at most 500 MB and 10 minutes, MP4; may be combined with images | Legacy post docs; daily limits in Rate Limits |
| `title` | A heading (`heading1` text block) above the text | NPF text subtypes |
| `tags` | Any number, without `#`; a tag cannot hold a comma | Create a post: `tags` is a comma-separated string |
| `state` | `published` (default), `draft`, `private` or `queue` | Create a post: post states |
| Thread | No: one post per target | |

The text is sent as plain text: markdown is not converted, because NPF formatting is a list of ranges, not markup.

## How publishing works

1. **The post.** One request, `POST https://api.tumblr.com/v2/blog/<blog uuid>/posts`, with the NPF `content` blocks, `state` and `tags`. With media, it is a multipart request: the first part, `json`, holds the post, and each file follows as its own part named by the `identifier` its block refers to (`media-0`, `media-1`…), streamed from disk. Just before it is sent, Sendcast saves that a post is being sent.
2. **The answer.** Tumblr answers `201 Created` with the post's `id`. Sendcast saves it and records `https://www.tumblr.com/<blog>/<id>`.

**Restarts.** A retry after the post was saved publishes nothing new. If the connection breaks after the request was sent, Sendcast cannot know whether the post was created: the error is `unknown`, the target becomes `needs_attention`, and nothing is sent again on its own. A refused request leaves nothing on the blog, so it may be sent again.

**Errors.** Each error carries Tumblr's own words: each `errors[].title` with its subcode, for example `Daily posting limit reached (8023)`. A `401` is a credentials error. A `429` is temporary and waits for `Retry-After` when Tumblr sends it. Subcode `8010` (another video still transcoding) is temporary. The daily limits (`8004`, `8011`, `8023`) and the full queue (`8022`) fail the target with a hint. Other refusals (`8001` invalid NPF, `8005` media format) fail the target.

## Decisions taken from Postiz and siar

Read: Postiz `libraries/nestjs-libraries/src/integrations/social/tumblr.provider.ts` (commit b4b7d80, read on 2026-12-06). siar has no Tumblr provider in `rust/src/providers/` (commit b77f938, checked on 2026-12-06), so there was nothing to read there. Only behaviour was studied; no code was copied.

1. **OAuth 2 with `write offline_access`.** Postiz uses Tumblr's OAuth 2 and checks the granted scopes; Sendcast adds `basic`, which Tumblr lists for reading `user/info`.
2. **One multipart request for media.** Postiz sends the NPF JSON as the `json` part and each file as `media-<index>`, streamed with its known length, exactly as Tumblr's documentation describes. Sendcast does the same.
3. **Text split into blocks of at most 4,096 code points**, paragraphs on blank lines, as Postiz does and as NPF requires.
4. **Blog choice.** Postiz lists the blogs from `user/info` and lets the person pick one. Sendcast lets the person pick several, each its own account, and stores the blog's `uuid` (Postiz stores the name, which changes when a blog is renamed).
5. **Error subcodes.** Postiz maps `8001`–`8023` to messages and treats `8006` and `8009` as retryable. Sendcast treats every `5xx` as temporary and `8010` as temporary as well, because a transcoding video clears on its own.
6. **Up to 30 images and one video.** Postiz checks these before posting. Tumblr's current documentation gives no count limit, so 30 comes from Postiz.
7. **Video size.** Postiz falls back to 540×405 when a video's size is unknown. Sendcast sends width and height only when it knows them, since NPF marks them optional.

## Checked against Tumblr's documentation

Checked on 2026-12-06, from Tumblr's API documentation at https://www.tumblr.com/docs/en/api/v2 (source: https://github.com/tumblr/docs, `api.md` and `npf-spec.md`).

| Fact | Section |
|---|---|
| OAuth 2: `GET www.tumblr.com/oauth2/authorize` with `client_id`, `response_type=code`, `scope` (space-delimited; `basic`, `write`, `offline_access`), `state`, `redirect_uri`; `POST api.tumblr.com/v2/oauth2/token` with `grant_type`, `code`, `client_id`, `client_secret`, `redirect_uri`; answer `access_token`, `expires_in` (2520 in the example), `refresh_token` (with `offline_access`); the refresh grant returns "a new OAuth2 access token and refresh token"; `401` when the refresh token has expired | OAuth2 Authorization |
| A consistent `User-Agent` is required | Request User Agent |
| 1,000 calls an hour and 5,000 a day per consumer key; 250 posts, 250 images, 20 videos and 60 minutes of video a day per user; 1,000 queued posts per blog; `429 Limit Exceeded` | Rate Limits |
| `GET /v2/user/info`: `name`, `blogs[]` with `name`, `url`, `title`, `primary`; each is a blog the user can post to | `/user/info` |
| `POST /v2/blog/{blog-identifier}/posts`: `content`, `layout`, `state` (`published`, `queue`, `draft`, `private`), `tags` (comma-separated), `source_url`; multipart with a `json` part and media parts named by `identifier`; video `provider` assumed `tumblr`; `201 Created` with `response.id`; subcodes `8001`, `8004`, `8005`, `8010`, `8011`, `8022`, `8023`, `8006`, `8009`; `503` when posting is disabled | `/posts` - Create/Reblog a Post (Neue Post Format) |
| Blog identifiers: name, hostname or `uuid`; the `uuid` stays when a blog is renamed | Blog Identifiers |
| Text blocks at most 4,096 code points; at most 1,000 blocks; 1 MB per post; image `alt_text` at most 4,096; media `width`/`height` optional | NPF: Post Content Limits, Media Objects, Image blocks |
| Images at most 10 MB; video at most 500 MB and 10 minutes | Legacy `/post` - Create a New Blog Post |

The documentation did not confirm:

1. **The image count per post.** NPF sets no number below its 1,000 blocks; 30 comes from Postiz.
2. **Size limits for NPF uploads.** The 10 MB image and 500 MB, 10-minute video limits are stated for the legacy post endpoint; Sendcast assumes they hold for NPF uploads.
3. **`uuid` in `user/info`.** The `user/info` table does not list `uuid` for blogs (blog objects elsewhere carry it). Sendcast uses it when present and the blog name otherwise.
4. **Whether the old refresh token stops working after a renewal.** The docs say a renewal returns a new refresh token, not that the old one is revoked. Sendcast always saves the new one and warns about several blogs from one login.
5. **PKCE.** Not mentioned, so Sendcast does not send a code challenge.
6. **The 100,000-character text cap.** Sendcast's own, well under the 1 MB post limit.
7. **Accepted image formats.** Not listed for NPF; JPEG, PNG and GIF follow the legacy photo post.
