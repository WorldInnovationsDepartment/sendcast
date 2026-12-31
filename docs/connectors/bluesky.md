# Bluesky: post to your Bluesky account

The Bluesky connector publishes posts, hand-written threads, images and video to your Bluesky account. It logs in with an app password. It works with accounts hosted by Bluesky (`bsky.social`) and with accounts on another server (a PDS). It needs no developer app.

## Before you start

1. Sendcast logs in with an app password, not your account's password. Create one in Bluesky's settings before you connect. If you enter your account's password, Sendcast refuses it and does not keep it.
2. Bluesky only takes video from accounts whose email is verified, and it limits how many videos an account may post each day. A refused video fails its target with Bluesky's reason.

## Set up

1. In Bluesky, open **Settings → Privacy and security → App passwords** and add an app password named `Sendcast`. Leave **Allow access to your direct messages** off; Sendcast does not need it.
2. In Sendcast, open **Accounts → Connect → Bluesky** and enter your handle (such as `alice.bsky.social`) or your email, and the app password. Leave **Server address** as `https://bsky.social` if Bluesky hosts your account. If your account is on another PDS, enter that server's address, such as `https://pds.example.com`.

Sendcast checks the login with Bluesky before it saves the account, and saves the account with its handle, display name and avatar. A leading `@` in the handle is dropped, because Bluesky would read it as part of an email address.

**Staying logged in.** Bluesky's login returns a short-lived access token and a refresh token. Sendcast renews the access token before it expires. If the refresh token has also expired or was revoked, Sendcast logs in again with the stored app password, so you are not asked again. The app password is sealed with the rest of the session and never shown. If you revoke the app password in Bluesky, the account shows **reconnect**.

**Your own PDS.** Requests other than the login go to the server named in your account's DID document. Bluesky's login returns that document, so for `bsky.social` accounts Sendcast talks to the Bluesky server that actually hosts the account (`*.host.bsky.network`), as Bluesky recommends. The server address must start with `https://`. For an entered server, Sendcast asks the account's public identity document (`plc.directory`, or the domain of a `did:web` identity) which server hosts the account, and refuses a server that is not that one. A PDS address on a private network is used only when it is on the host you entered.

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Text | 300 graphemes and 3,000 bytes per post or part | `app.bsky.feed.post` lexicon (`maxGraphemes: 300`, `maxLength: 3000`) |
| Images | 1 to 4 per post or part; JPEG, PNG, WebP or GIF up to 2,000,000 bytes each | `app.bsky.embed.images` lexicon (`maxLength: 4`, `maxSize: 2000000`) |
| Video | 1 per post or part, MP4, up to 300,000,000 bytes and 3 minutes | `app.bsky.embed.video` lexicon (`accept: video/mp4`, `maxSize: 300000000`); 3 minutes, see below |
| Images and video together | Refused at validation | The post record takes one embed: images or a video |
| Alternative text | On every image and on a video; sent empty when left out | `app.bsky.embed.images` (`alt` required), `app.bsky.embed.video` (`alt`) |
| Links, mentions, hashtags | Sent as rich-text facets, so they are clickable | `app.bsky.richtext.facet` |
| Languages | Option `langs`, at most 3 language codes | `app.bsky.feed.post` (`langs`, `maxLength: 3`) |
| Thread | Up to 25 parts, each validated on its own | Sendcast's own cap |

**Graphemes.** Bluesky counts what a reader sees as one character. An emoji made of several code points counts as one, such as a thumbs-up with a skin tone, a family or a flag. So 300 such emoji fit, as long as the text stays within 3,000 bytes. The composer counter shows graphemes.

**Rich text.** Bluesky has no markup. Clickable parts are given as ranges of the text, measured in UTF-8 bytes (start included, end excluded). Sendcast finds them when it publishes:

1. Links start with `http://` or `https://`. Trailing punctuation such as `.`, `,` or a `)` without its opening `(` is left out of the link.
2. Mentions look like `@handle.domain`. Each handle is resolved to its DID with `com.atproto.identity.resolveHandle`. A handle that does not resolve stays plain text, as in Bluesky's own app.
3. Hashtags start with `#` followed by something other than a digit, up to 64 graphemes. Trailing punctuation is left out.

Links, mentions and tags must start the text or follow a space or `(`. They never overlap: a `#` inside a link is part of the link.

Sendcast never splits text into parts on its own. A thread is the parts you write.

## How publishing works

Each part is handled in order. Its media is uploaded just before the part is posted, because Bluesky deletes uploads that no post references within minutes.

1. **Images.** Each image is streamed from disk to `com.atproto.repo.uploadBlob` on the account's PDS. The blob reference Bluesky returns is saved before the next step.
2. **Video.** Bluesky's recommended path, through its video service:
   1. `com.atproto.server.getServiceAuth` gets a token for the account's PDS (`aud` `did:web:<PDS host>`, `lxm` `com.atproto.repo.uploadBlob`, valid 30 minutes).
   2. The video is streamed to `https://video.bsky.app/xrpc/app.bsky.video.uploadVideo?did=…&name=…` with that token. The job id is saved, and the target becomes `processing`.
   3. Sendcast asks `app.bsky.video.getJobStatus` every few seconds until the job returns the video's blob, then saves it. A failed job fails the target with Bluesky's message. If the video service answers `already_exists`, Sendcast uses the blob it returns.
3. **Post.** Sendcast chooses the record key first (a TID) and saves it with the part's number. Then it calls `com.atproto.repo.createRecord` with the text, the facets, the languages and the embed. From the second part on, the record also has a `reply` with the first part as `root` and the previous part as `parent` (each as `uri` and `cid`). The new post's `uri` and `cid` are saved before the next part is sent.

The target records the first part's address, `https://bsky.app/profile/<handle>/post/<record key>`.

**A thread that stops midway.** If a part fails after earlier parts were published, the target becomes `partial`, and the reason names the failing part ("part 2 of 3: …"). **Retry** continues from the first unpublished part, as a reply to the last published one. Published parts are never posted again.

**A lost answer while posting.** If the connection drops after a post was sent, or a gateway times out, Sendcast cannot know whether the post went out. The target becomes `needs_attention`, or `partial` when earlier parts are public. Its progress keeps the record key. On **Retry**, Sendcast first looks the post up under that key with `com.atproto.repo.getRecord`. If it exists, the part counts as published. If not, it is posted under the same key. So a retry never makes a duplicate.

**Expired uploads.** If Bluesky answers that an uploaded blob cannot be found, Sendcast forgets that part's uploads and retries later. The retry uploads them again.

**Errors.** Bluesky's error name and message are kept in the reason. `ExpiredToken`, `InvalidToken` and `AuthenticationRequired` are credentials errors: Sendcast renews the session once and repeats the request. `RateLimitExceeded` and `429` wait until the time in Bluesky's `ratelimit-reset` header.

## Decisions taken from Postiz and siar

Read: Postiz `libraries/nestjs-libraries/src/integrations/social/bluesky.provider.ts` at commit b4b7d80, and siar `rust/src/providers/bluesky.rs` at commit b77f938, both on 2026-12-05. Only behaviour was studied; no code was copied.

1. **App password, service address `https://bsky.social` by default.** Both projects log in with `createSession` against an entered service address. Postiz notes that a leading `@` breaks the login, so Sendcast drops it.
2. **Video through the video service.** Postiz uses `video.bsky.app` with a service token for the PDS, valid 30 minutes, and polls the job, as Bluesky's documentation recommends. siar uploads video with `uploadBlob` to the PDS instead. Bluesky's documentation names that the simple method and says the post then shows a missing video until processing ends. Sendcast follows the documentation and Postiz.
3. **Replies carry `root` and `parent`.** siar keeps the first post as root and the previous one as parent, which matches the documentation.
4. **Unresolved mentions stay plain text.** siar skips a mention whose handle does not resolve, as the documentation's example does.
5. **Sessions.** Both projects log in with the password before every post. Bluesky limits `createSession` to 30 per 5 minutes and 300 per day per account, so Sendcast keeps the session and renews it with the refresh token, and only logs in again when that fails.
6. **Images are not shrunk.** Postiz shrinks images to under about 1 MB. The lexicon now allows 2,000,000 bytes, and Sendcast refuses larger images at validation instead of changing them.
7. **Not in either reference.** Sendcast chooses the record key before posting so a lost answer can be checked, and refuses an account password that logs in, by reading the session's scope.

## Checked against Bluesky's documentation

Checked on 2026-12-05. The Bluesky documentation site (`docs.bsky.app`, now redirecting to `bsky.network`) renders its pages with JavaScript, so the pages were read from their source in the `bluesky-social/bsky-docs` repository. The lexicons were read from `bluesky-social/bsky` (`app.bsky.*`) and `bluesky-social/atproto` (`com.atproto.*`).

| Fact | Page |
|---|---|
| Text: `maxGraphemes: 300`, `maxLength: 3000`; `langs` at most 3; `reply` with `root` and `parent` strong references | `app.bsky.feed.post` lexicon, https://github.com/bluesky-social/bsky/blob/main/lexicons/app/bsky/feed/post.json |
| Facets: UTF-8 byte offsets, start inclusive, end exclusive; `#link`, `#mention` (a DID), `#tag` (no `#`, at most 64 graphemes); facets must not overlap | `app.bsky.richtext.facet` lexicon; https://docs.bsky.app/docs/advanced-guides/post-richtext |
| Images: at most 4, up to 2,000,000 bytes ("formerly limited to 1 MB"), `alt` required, `aspectRatio` | `app.bsky.embed.images` lexicon; https://docs.bsky.app/docs/advanced-guides/posts |
| Video: MP4, up to 300,000,000 bytes ("formerly limited to 100mb"), `alt`, `aspectRatio` | `app.bsky.embed.video` lexicon |
| Video service: service token with `aud` `did:web:<PDS host>`, `lxm` `com.atproto.repo.uploadBlob`, 30 minutes; `uploadVideo` with `did` and `name`; `getJobStatus` until a blob; `already_exists` returns the earlier blob; verified email and daily limits | https://docs.bsky.app/docs/tutorials/video; `app.bsky.video.*` lexicons |
| Uploads are deleted if no record references them within minutes | `com.atproto.repo.uploadBlob` lexicon |
| `createSession` (identifier, password, `AuthFactorTokenRequired`), `refreshSession` with the refresh token (`ExpiredToken`, `InvalidToken`) | `com.atproto.server.*` lexicons |
| The account's PDS is in the DID document returned at login; most requests may go to either the entryway or the PDS | https://docs.bsky.app/docs/advanced-guides/entryway |
| `createSession` limited to 30 per 5 minutes and 300 per day per account; `429` when a limit is crossed | https://docs.bsky.app/docs/advanced-guides/rate-limits |
| Reply post structure, `langs` | https://docs.bsky.app/docs/advanced-guides/posts |

The documentation did not confirm these facts:

1. **The 3-minute video length.** No page or lexicon gives a duration. Bluesky's app has allowed videos up to 3 minutes since 2025, so Sendcast declares 3 minutes.
2. **The scope of an app-password session.** The documentation does not describe the access token's contents. Sendcast reads `com.atproto.appPass` for an app password and `com.atproto.access` for the account's password, as Bluesky's servers issue them today. It refuses only the latter.
3. **The `ratelimit-reset` header.** The rate-limit page points to the IETF draft headers without naming them. Sendcast reads `ratelimit-reset` as a Unix time, as Bluesky's servers send it, and falls back to `retry-after`.
4. **The answer of `uploadVideo`.** The lexicon says it returns `{jobStatus}`, but the documentation's example reads the job status from the top level. Sendcast accepts both.
5. **The error for an expired upload.** Not documented. Sendcast treats a refusal whose message says a blob was not found as an expired upload.
6. **The location of App passwords in Bluesky's settings** (Settings → Privacy and security → App passwords) is from Bluesky's app, not the developer documentation.
