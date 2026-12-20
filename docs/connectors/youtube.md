# YouTube: upload videos to your channel

The YouTube connector uploads one video per target to your channel, with its title, description, tags, privacy, category, the made-for-kids setting, an optional thumbnail and an optional playlist. It logs in through your own Google Cloud project, shared with Google Business Profile ([shared setup](google.md)). The upload is resumable: Sendcast saves the last byte YouTube confirmed after every piece, so a restart continues where it stopped.

## Before you start

1. YouTube and Google Business Profile share one Google Cloud project of your own. Its keys are entered once; the second Google connector only needs its redirect address added to the same project (see [google.md](google.md)).
2. A project whose OAuth consent screen is left in testing mode loses access seven days after each login, and the account then shows "reconnect". Publish the app on the consent screen to avoid this; Google then shows an "unverified app" warning on the login, which you can pass for your own channel.
3. YouTube's API audit: uploads from unaudited projects were kept private until YouTube lifted that rule on 2 November 2026. Sendcast still warns on public and unlisted targets, because the channel's own upload defaults can keep a video private.
4. Each Google project can upload about 100 videos a day by default; a refused upload over the quota says when to try again. Custom thumbnails need a channel with verified features (youtube.com/verify).
5. The login covers the channel of the Google account or brand account you pick on Google's screen. To connect another channel, connect again and pick it.

## Set up

1. Set up the shared Google project once, following [google.md](google.md): a project, its OAuth consent screen and an OAuth client of type Web application. Skip this if you did it for Google Business Profile.
2. In **APIs & Services → Library**, enable **YouTube Data API v3** for the project, and **YouTube Analytics API** if you want analytics.
3. Open the OAuth client (**Google Auth Platform → Clients**) and add `{redirect_uri}` (your Sendcast address followed by `/connect/youtube/callback`) under **Authorized redirect URIs**.
4. On the consent screen's **Data access** page, add the scopes `youtube.upload`, `youtube.force-ssl` and `yt-analytics.readonly` (the last only for analytics). While the app is in testing, add your Google account under **Audience → Test users**.
5. Enter the client's **Client ID** and **Client secret** in Sendcast (once for both Google connectors), connect YouTube and pick your channel on Google's screen.

When the login covers one channel, it is saved at once. When it covers several, Sendcast shows the choice screen (or `sendcast pick-accounts`) and saves only the channels you choose. A Google account without a channel is refused with a hint to create one.

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Video | Exactly one per target, MP4 or MOV, up to 256 GiB | `videos.insert`: `video/*`, 256 GiB |
| Thumbnail | One JPEG or PNG image attached next to the video, up to 50 MiB | `thumbnails.set` (2 MiB for videos in the Movies category) |
| Description | The target's text, up to 5,000 characters, without `<` or `>` | `videos` resource, `snippet.description` |
| `title` (required) | Up to 100 characters, without `<` or `>` | `snippet.title` |
| `made_for_kids` (required) | `true` or `false` | `status.selfDeclaredMadeForKids` |
| `privacy` | `public` (default), `unlisted` or `private` | `status.privacyStatus` |
| `tags` | 500 characters in total, counting a separator between tags and two quote marks around a tag with a space | `snippet.tags` |
| `category` | A category YouTube lets you assign in your channel's country, listed from YouTube; People & Blogs (22) when left out | `videoCategories.list`, `assignable` |
| `playlist` | One of your channel's playlists, listed from YouTube | `playlists.list?mine=true` |
| `notify_subscribers` | `true` (default) or `false` | `videos.insert` parameter |

`category` and `playlist` are filled from your channel when the composer opens the target (`sendcast list-option-choices`), and a value not among them is refused at validation. A target with no video fails validation with "YouTube needs one video".

Every public or unlisted target carries a warning (it does not stop scheduling): uploads from projects that had not passed YouTube's audit were kept private until YouTube lifted that rule on 2 November 2026, and the channel's own upload defaults can still keep the video private, so check its privacy in YouTube Studio after it is published.

## How publishing works

1. **Session.** `POST https://www.googleapis.com/upload/youtube/v3/videos?uploadType=resumable&part=snippet,status` with the title, description, tags, category, privacy and made-for-kids setting, and the file's size and type in `X-Upload-Content-Length` and `X-Upload-Content-Type`. The session address from the `Location` header is saved. Nothing is on the channel yet.
2. **Pieces.** The video is read from disk and sent in pieces of 8 MiB with `Content-Range: bytes first-last/total`. Each `308` answer carries `Range: bytes=0-N`; `N + 1` is saved as the confirmed offset before the next piece is sent. The last piece is answered with the created video, whose id is saved.
3. **Thumbnail.** When an image is attached, the target waits (`processing`) until `videos.list?part=processingDetails` no longer says `processing`, or at most 10 minutes, then sends the image to `thumbnails/set`. YouTube may ignore a thumbnail set on a Short before processing ends.
4. **Playlist.** `POST /youtube/v3/playlistItems` with the playlist and the video. A flag is saved before the request; if its answer is lost, the retry first asks `playlistItems.list` whether the video is already in the playlist.
5. The target records `https://www.youtube.com/watch?v=<id>`.

**A restart mid-upload.** The video exists only once the last byte arrives, so an interrupted upload has published nothing: the target is scheduled again. Before sending anything, Sendcast asks the session what it holds (an empty `PUT` with `Content-Range: bytes */total`). A `308` gives the last byte YouTube confirmed, and the upload continues from the next one, even if that is later than the offset saved before the stop. A `200` or `201` means the upload finished before the stop: the video is taken from that answer, and nothing is sent twice. A `404` or `410` means the session expired: a new one starts from the first byte.

**After the video exists.** If the thumbnail or the playlist step fails, the target becomes `partial` with YouTube's reason, and **Retry** continues with the missing step; the video is never uploaded twice.

**Errors.** Every error carries YouTube's own message and reason. `401` and missing permissions are credentials errors (Sendcast renews access once, then shows "reconnect"). `rateLimitExceeded` and `5xx` answers are temporary; an interrupted piece is temporary too, because the session can always be asked where to continue. `quotaExceeded` and `uploadLimitExceeded` fail the target with a note that the quota renews at midnight Pacific time. `uploadStatus: rejected` fails it with YouTube's rejection reason. Renewal is described in [google.md](google.md).

## Comments

A video or Short can carry a comment (`targets[].comment.text`, up to 10,000 characters), posted as a top-level comment once the video is published (`commentThreads.insert`, with the `youtube.force-ssl` permission Sendcast already asks for). Sendcast waits while YouTube is still processing the video. YouTube takes no comments on videos made for kids or on private videos, so such a comment is refused at validation. If comments are turned off for the video, the comment fails with the setting to change in YouTube Studio. The comment's address is the video's address with `&lc=<comment id>`.

## Analytics

Sendcast collects your channel's numbers automatically when the login granted read-only YouTube Analytics (`yt-analytics.readonly`). A channel connected before Sendcast asked for it, or with that box unticked on Google's screen, keeps publishing; its page says "reconnect to collect analytics". Connect it again and leave every box ticked. The Google project also needs the **YouTube Analytics API** enabled.

What Sendcast collects:

1. Every video on the channel, found once a day through the channel's uploads playlist, whether or not Sendcast uploaded it. The first run looks back 90 days, up to 200 videos.
2. Each video's views, likes (shown as reactions) and comments from the Data API (`videos.list`, 50 videos per request), about 1 hour, 1 day, 3 days, 7 days, 30 days and 90 days after it was published.
3. From the Analytics API (`reports.query`), at the same times: shares, watch time in minutes, average view duration, average view percentage and engaged views. YouTube's analytics run a day or two behind, so a new video's first check may lack them; they are left empty rather than 0.
4. Channel days: views, subscribers gained and lost per day, and the subscriber count on the day of collection. A channel that hides its subscriber count has none.

**Quota.** `videos.list` costs 1 unit per 50 videos and each page of the uploads playlist 1 unit, so collecting a channel with 500 tracked videos takes about 10 units of the default 10,000 a day. A video upload costs about 1,600. The Analytics API has its own quota and takes none of these units.

To fill in older videos, press **Scan all posts** on the channel's settings page, or run `sendcast analytics-scan --account <id>`. It finds every video the channel ever published (up to 5,000), collects each one's numbers once, and asks for a year of channel numbers. Videos newer than 90 days stay on their usual schedule. It uses about one Data API quota unit per 50 videos.

## Decisions taken from Postiz and siar

Read: Postiz `libraries/nestjs-libraries/src/integrations/social/youtube.provider.ts` (commit b4b7d80) and siar `rust/src/providers/youtube.rs` with the `youtube` entry of `rust/src/meta/platforms.json` (commit b77f938), both on 2026-12-06. Only behaviour was studied; no code was copied.

1. **Resumable upload, asking the session first.** Postiz moved to the resumable protocol so that a retried upload never leaves a second video behind, and asks the session (`bytes */size`) before sending anything. Sendcast does the same, and saves the confirmed offset after each piece as the spec asks. siar sends the whole file in one `PUT` and cannot resume.
2. **Pieces of 8 MiB**, a multiple of 256 KiB, as in Postiz.
3. **Thumbnail after processing.** Postiz waits up to 10 minutes for `processingDetails` before setting the thumbnail, because YouTube ignores a Short's thumbnail set earlier. Sendcast does the same. Both references keep the video published when the thumbnail fails; Sendcast marks the target `partial` so the person sees it.
4. **Title and made-for-kids are required.** siar refuses a post without them ("ask the user, never assume"). Sendcast makes both required options.
5. **Default category 22** (People & Blogs), as siar. Neither reference lists categories from YouTube; Sendcast does, for the channel's country.
6. **Scopes.** Postiz asks for eight scopes (including analytics), siar for five. Sendcast asks for `youtube.upload` and `youtube.force-ssl`, which publishing needs: upload and thumbnail, then channel, playlist and category reads and the playlist insert. It also asks for `yt-analytics.readonly`, but does not require it: a channel connected without it publishes and only its analytics wait for a reconnect.
7. **Channels.** Both references list `channels?mine=true` and connect each channel found; Sendcast lets the person choose when there are several.
8. **Error reasons** (`uploadLimitExceeded`, `invalidTitle`, `invalidTags`, `youtubeSignupRequired`, the thumbnail refusal for unverified channels) follow Postiz's list of what YouTube answers.

## Checked against YouTube's documentation

Checked on 2026-12-06.

1. The resumable protocol: session start, `X-Upload-Content-Length` and `X-Upload-Content-Type`, the `Location` header, pieces in multiples of 256 KB, `308` with `Range`, the status question with `Content-Range: bytes */total`, `201` with the video, `404` for an expired session, resuming after `5xx`: https://developers.google.com/youtube/v3/guides/using_resumable_upload_protocol
2. `videos.insert`: `video/*`, 256 GiB, scopes, the Video Uploads quota of 100 uploads a day by default: https://developers.google.com/youtube/v3/docs/videos/insert
3. Title up to 100 characters and description up to 5,000, both without `<` and `>`; the 500-character tag rule; privacy values; `selfDeclaredMadeForKids`: https://developers.google.com/youtube/v3/docs/videos
4. Thumbnails: JPEG or PNG, 50 MiB (2 MiB for Movies): https://developers.google.com/youtube/v3/docs/thumbnails/set
5. Playlist items: `snippet.playlistId` and `snippet.resourceId`, scopes `youtube` or `youtube.force-ssl`: https://developers.google.com/youtube/v3/docs/playlistItems/insert
6. Categories by `regionCode`: https://developers.google.com/youtube/v3/docs/videoCategories/list
7. The audit: on 28 July 2020 uploads from unverified projects created after that date were restricted to private until an audit; on 2 November 2026 YouTube lifted that restriction, adding that some uploads may still default to private based on the creator's account settings; on 3 November 2026 `thumbnails.set` gained custom thumbnails for Shorts after processing: https://developers.google.com/youtube/v3/revision_history

The documentation did not confirm:

1. **The spec's audit statement.** The spec asks for a warning that uploads from unaudited projects stay private. YouTube's revision history says that restriction ended on 2 November 2026. The connector follows the documentation: the warning is still shown on public and unlisted targets, as the spec asks, but says the rule was lifted and what can still keep a video private.
2. **Custom thumbnails need a verified channel.** Not on the `thumbnails.set` page; it comes from Postiz's error handling and YouTube's help pages.
3. **`processingDetails` timing for thumbnails.** The 10-minute wait comes from Postiz.
4. **Longest video.** YouTube's help pages give 15 minutes for unverified channels and 12 hours otherwise; the API pages do not, so the declaration sets no duration limit and YouTube's refusal is shown.
5. **Several channels in one login.** `channels.list?mine=true` returns the channel of the identity picked on Google's screen; a login covering several is handled with the choice screen but was not observed.

## First real posts

Published by the author from their own Sendcast instances, each channel connected with its own login through one Google project.

| Date | Post | Result |
|---|---|---|
| 2026-12-08 | Sendcast 0.2.1: one 46-second 1920×1080 MP4 (7.1 MB) with a title and a description, privacy `private`, made for kids `false`, subscribers not notified, to two of the author's channels in one post | Both targets published on the first attempt, each in one resumable upload; Sendcast stored each video's id and watch address. The videos are private, so there is no public link |
| 2026-12-10 | Sendcast 0.1.0: Short (vertical video) | Published: https://youtube.com/shorts/CumyI2uuUzo. The author confirmed it worked; the exact commit and publish time were not recorded |
| | Regular video with thumbnail and playlist | Not yet run |

Thumbnails, playlists, categories, tags and unlisted privacy are not yet checked against a real channel.
