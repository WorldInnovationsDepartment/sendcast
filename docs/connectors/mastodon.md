# Mastodon: post to your account on any Mastodon server

The Mastodon connector publishes statuses, hand-written threads, images and video to your account on any Mastodon server. You enter your server's address and an access token you create on that server. Sendcast reads the server's own limits when you connect, so a server that allows 5,000 characters gets 5,000, not 500.

## Before you start

1. Nothing on Mastodon's side limits this connector: no review and no paid plan. Each server sets its own limits (characters, files and sizes), which Sendcast reads when you connect.

## Set up

1. Sign in to your Mastodon server on the web and open **Preferences → Development → New application**.
2. Name it (for example Sendcast) and tick only these scopes, then submit. Leave the redirect address as it is.
   1. `profile`. On servers older than Mastodon 4.3, tick `read:accounts` instead.
   2. `write:statuses`.
   3. `write:media`.
3. Open the new application, copy **Your access token**, and enter it in Sendcast (**Accounts → Connect → Mastodon**) with your server's address, for example `https://mastodon.social`.

Before saving the account, Sendcast checks the token with `GET /api/v1/accounts/verify_credentials` and reads the server's limits. A refused token, a disabled login or a token without the scopes above is a credentials error, and the account is not saved. The address may be typed without `https://`. The address must be `https` (plain `http` is accepted only on this machine, because the token goes with every request), and only the server part is kept (`https://social.example/about` becomes `https://social.example`).

The token does not expire. If you revoke it on the server, the account shows `reconnect required`.

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Text | The server's `max_characters`, 500 by default | `GET /api/v2/instance`, read when connecting |
| Links | Each counts as the server's `characters_reserved_per_url` (23 by default), however long | Instance API; Mastodon's counting |
| Mentions of accounts on other servers | Count only the `@username` part | Mastodon's counting (not in the API docs) |
| Images | Up to 4 per status, or the server's `max_media_attachments` if lower; up to 16 MB, or the server's `image_size_limit` | Instance API |
| Video | 1 per status, not with images; up to 99 MB, or the server's `video_size_limit` | Instance API; one video per status is Mastodon's rule |
| File types | JPEG, PNG, GIF, WebP, AVIF, HEIC; MP4, MOV, WebM; and only types the server lists in `supported_mime_types` | Instance API |
| Alternative text | Up to the server's `description_limit`, 1,500 by default | Instance API |
| Thread | Up to 25 parts, each counted on its own | Sendcast's own cap |
| `visibility` | `public`, `unlisted`, `private` or `direct`. Left out: the first part is public, later parts unlisted | Create status |
| `content_warning` | Text the status is collapsed behind. It counts toward the character limit together with the text | Create status |
| `language` | An ISO 639 code such as `en` or `uk` | Create status |

The limits are kept in the account's settings (**Accounts → Mastodon → Settings**): characters per status, files per status, characters a link counts as, largest image and video, longest alternative text. If the server changes its limits later, edit them there. Reconnecting keeps the values already stored.

The server can allow more than 4 files or larger files than the defaults above. Sendcast still stops at the defaults for files, because media limits in a declaration are the same for every account. The server's text limit is used in full.

## How publishing works

1. **Media.** Each file is sent with `POST /api/v2/media` as multipart (`file`, and `description` for the alternative text), streamed from disk. The attachment id is saved after each upload.
   1. An answer of `200` with a `url` means the file is ready.
   2. An answer of `202` with `url: null` means the server is still processing it (video, GIF, audio).
2. **Processing.** While any file is processing, the target is `processing`, and Sendcast asks `GET /api/v1/media/:id` every 5 seconds:
   1. `206` means still processing.
   2. `200` means ready.
   3. `422` or `404` fails the target with the server's reason. The upload is dropped from the progress, so **Retry** uploads the file again.

   No status is posted until every file is ready, because Mastodon refuses a status with a file it has not finished processing.
3. **Statuses.** Each part is posted with `POST /api/v1/statuses` (`status`, `media_ids`, `visibility`, `spoiler_text`, `language`, and from the second part on `in_reply_to_id` of the previous part). The id and address of each published part are saved before the next part is sent. The target records the first part's address.

Each status request carries an `Idempotency-Key` made from the target, the part number and the text. Mastodon keeps these keys for an hour, so a repeat of the same request within that hour returns the status already created instead of a second one.

**A thread that stops midway.** If a part fails after earlier parts were published, the target becomes `partial`, and the reason names the part ("part 2 of 3: …"). **Retry** continues from the first unpublished part, as a reply to the last published one.

**A lost answer.** If the connection breaks after a status request was sent, Sendcast cannot know whether the status went out. The error is `unknown`, and the target becomes `needs_attention` (or `partial` when earlier parts are public). Nothing is posted again on its own. Uploads alone are not public, so an interrupted upload is simply retried.

**Errors.** Each error carries the server's own message (`{"error": "…"}`). A `401`, `Your login is currently disabled`, `This method requires an authenticated user` or a missing scope is a credentials error. A `429` is temporary, and Sendcast waits until the time in `X-RateLimit-Reset` or `Retry-After`. Other refusals (`422 Validation failed: …`) fail the target.

## Decisions taken from Postiz and siar

Read: Postiz `libraries/nestjs-libraries/src/integrations/social/mastodon.provider.ts` and `mastodon.custom.provider.ts` (commit b4b7d80), and siar `rust/src/providers/mastodon.rs` and the `mastodon` entry of `rust/src/meta/platforms.json` (commit b77f938). Both read on 2026-12-05. Only behaviour was studied; no code was copied.

1. **Upload with `/api/v2/media` and wait for a `url`.** Both treat a `202` (or a missing `url`) as processing, and Postiz reads `206` from `GET /api/v1/media/:id` as "still processing". Postiz falls back to the deprecated `/api/v1/media` when v2 fails. Sendcast does not, because v2 has existed since Mastodon 3.1.3.
2. **Idempotency keys on statuses.** Both send one. Postiz learned that a key made only from the post id returns the old status when an edited post is published again, so Sendcast's key includes the text.
3. **Later parts of a thread are unlisted** unless the person chose a visibility, as siar does. A thread then shows once on public timelines, not once per part.
4. **The token is entered, not obtained through a browser login.** siar does the same with the scopes `write:statuses`, `write:media` and `read:accounts`. Postiz registers an app on each server and uses a browser login. A token needs no redirect address, and it works the same on every server.
5. **The account's id includes the server** (`host:id`), as siar does, because two servers can give out the same account id.
6. **The server's limits.** Neither reference reads them: both use 500 characters and 4 files. Sendcast reads them from the instance API, as the spec asks.
7. **Errors.** Postiz treats "Your login is currently disabled" as a credentials problem and "not finished processing" as a media still processing. Sendcast does the same.

## Checked against Mastodon's documentation

Checked on 2026-12-05.

| Fact | Page |
|---|---|
| `POST /api/v1/statuses`: `status`, `media_ids[]`, `in_reply_to_id`, `sensitive`, `spoiler_text`, `visibility` (`public`, `unlisted`, `private`, `direct`), `language` (ISO 639); scope `write:statuses`; `Idempotency-Key` kept for up to 1 hour; `422 Validation failed: …` | https://docs.joinmastodon.org/methods/statuses/ |
| `POST /api/v2/media`: `file`, `description`, `focus`; scope `write:media`; `200` when processed, `202` with `url` null while processing; `GET /api/v1/media/:id` answers `206` while processing, `200` when done, `404`, `422` | https://docs.joinmastodon.org/methods/media/ |
| `GET /api/v2/instance` (Mastodon 4.0, no token): `configuration.statuses.max_characters` (500), `max_media_attachments` (4), `characters_reserved_per_url` (23); `configuration.media_attachments.supported_mime_types`, `image_size_limit` (16,777,216), `video_size_limit` (103,809,024), `description_limit` (1,500). `GET /api/v1/instance` is deprecated since 4.0 | https://docs.joinmastodon.org/methods/instance/ |
| `GET /api/v1/accounts/verify_credentials`: scope `profile` (4.3 and later) or `read:accounts`; `id`, `username`, `acct`, `display_name`, `avatar`, `url`; `401 The access token is invalid`, `403 Your login is currently disabled`, `422 This method requires an authenticated user` | https://docs.joinmastodon.org/methods/accounts/ |
| 300 requests per 5 minutes per account; 30 media uploads per 30 minutes; `X-RateLimit-Reset` | https://docs.joinmastodon.org/api/rate-limits/ |

The documentation did not confirm:

1. **The Development page.** The token page describes registering an app through the API, not **Preferences → Development**. The steps come from Mastodon's web interface and from siar's setup text.
2. **One video per status, not combined with images.** Not stated in the API pages. It is Mastodon's server rule; the declaration follows it.
3. **How links and remote mentions are counted.** The instance API gives `characters_reserved_per_url`, but the docs do not say that a remote mention counts only its username. This comes from Mastodon's own counter.
4. **The content warning counting toward the limit.** Not stated in the docs. It comes from Mastodon's server validation.
5. **The format of `X-RateLimit-Reset`** and what a server answers when a limit is reached. Sendcast reads an ISO 8601 time and treats `429` as temporary.
6. **`max_toot_chars`.** Some servers that are not Mastodon (Pleroma, Akkoma) answer `GET /api/v1/instance` with it. Sendcast reads it when `/api/v2/instance` is missing.
7. **The 25-part thread cap.** Mastodon has none; it is Sendcast's own, the same as X.
