# LinkedIn: post to your personal profile

The LinkedIn connector posts text, images and video to your own LinkedIn profile, through a LinkedIn developer app you create. Company Pages have their own connector, LinkedIn Company Page, because they need a separately approved LinkedIn product.

## Before you start

1. This connector posts to your personal profile only. Company Pages need the LinkedIn Company Page connector and an app of their own.
2. LinkedIn asks for a Company Page to associate with the developer app, and a page admin must verify the app before products can be added. Any page you administer works, including a small one made for this.
3. LinkedIn gives most apps no refresh token: access lasts about 60 days, and Sendcast shows **reconnect soon** a week before it ends.

## Set up your app

1. Open https://www.linkedin.com/developers/apps and choose **Create app**. LinkedIn asks for a Company Page to associate the app with. Any page you administer works, including a small one made for this. A page admin must verify the app (**Settings → Verify**) before products can be added.
2. On the **Products** tab add **Sign In with LinkedIn using OpenID Connect** and **Share on LinkedIn**. Both are self-serve and granted at once.
3. On the **Auth** tab add Sendcast's redirect address under **Authorized redirect URLs for your app**. Sendcast shows the exact address in **Accounts → Connect → LinkedIn**; it is `<SENDCAST_PUBLIC_URL>/connect/linkedin/callback`.
4. Copy the **Client ID** and the **Primary Client Secret** from the Auth tab into Sendcast, then choose **Start login** and approve.

Sendcast asks for `openid`, `profile` and `w_member_social`, nothing more. If the app lacks **Share on LinkedIn**, LinkedIn refuses the login and Sendcast says which product to add.

Access lasts 60 days. LinkedIn gives refresh tokens only to approved partner apps, so for a personal app the account shows **reconnect soon** a week before access ends; reconnecting takes one click. If LinkedIn does issue a refresh token, Sendcast uses it and the account renews itself.

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Text | 3,000 characters | Not stated in the current docs; the limit Postiz and LinkedIn's own composer use. LinkedIn's "text too long" answer is shown as is if it differs |
| Images | 1 to 20 per post, JPEG, PNG or GIF, up to 10 MB each | 2 to 20 for a multi-image post (multiImage API). The 10 MB cap is Sendcast's own until the first real posts confirm LinkedIn's |
| Video | 1 per post, MP4, 3 s to 30 min, up to 500 MB | The Videos API page gives both 500 MB and 5 GB; the lower is used |
| Document (carousel) | 1 PDF per post, up to 100 MB and 300 pages | Documents API. LinkedIn also takes PPT, PPTX, DOC and DOCX; Sendcast stores PDFs only |
| Images and video together | Refused at validation | A post carries either images or one video |
| A document with images or video | Refused at validation | A post carries either one document, images or one video |

Each image's alternative text is sent as `altText`. Text is sent in LinkedIn's "little" text format: `\ | { } @ [ ] ( ) < > # * _ ~` are escaped, and `#word` becomes a clickable hashtag (a tag of digits only, like `#1`, stays plain text).

Options per target: `visibility` (`public`, the default, or `connections`), `video_title`, and `document_title`, the title shown on a document carousel (the file name when not set).

## How publishing works

1. **Images:** each is registered (`POST /rest/images?action=initializeUpload`), then sent with one `PUT` to the address LinkedIn returns, streamed from disk. A personal token cannot ask whether an image is processed, so the post is created one polling interval (5 s) later; the target is `processing` meanwhile.
2. **Video:** registered with its size (`POST /rest/videos?action=initializeUpload`). LinkedIn answers with the byte ranges to send; each range is sent with a `PUT` and its `ETag` is saved before the next one. After the last part, the upload is finalised with the ETags in order. The target is `processing` while Sendcast polls `GET /rest/videos/{urn}` every 10 s: `AVAILABLE` creates the post; `PROCESSING_FAILED` fails the target with LinkedIn's `processingFailureReason`.
3. **Document:** registered (`POST /rest/documents?action=initializeUpload`) and sent with one `PUT` to the address LinkedIn returns. The URN is saved, and the target is `processing` while Sendcast polls `GET /rest/documents/{urn}` every 10 s: `AVAILABLE` creates the post with `content.media` holding the title and the document URN; `PROCESSING_FAILED` fails the target.
4. **Post:** `POST /rest/posts` with the author `urn:li:person:<id>`, the text, the visibility and the media. LinkedIn returns the post's id in the `x-restli-id` header. The target records it and its address, `https://www.linkedin.com/feed/update/<id>/`.

Uploads are invisible on LinkedIn until a post refers to them. A restart in the middle of an upload therefore continues from the next part instead of stopping. Only once the post request has been sent does a restart put the target in `needs_attention`, so nothing is posted twice.

Every request carries `LinkedIn-Version: 202611` and `X-Restli-Protocol-Version: 2.0.0`.

## Comments

A target can carry a comment (`targets[].comment.text`, up to 1,250 characters) posted under the post once it is published (`POST /rest/socialActions/{post URN}/comments`, with the member as actor). LinkedIn allows comments only with the permission `w_member_social_feed`, which comes with the **Community Management API** product, not with "Share on LinkedIn":

1. Add the Community Management API product to your app (LinkedIn reviews the request).
2. Start Sendcast with `SENDCAST_LINKEDIN_COMMENTS=1`: logins then also ask for `w_member_social_feed` (and `w_organization_social_feed` for Pages). Without the product LinkedIn refuses a login asking for it, so the setting is off by default.
3. Connect the account again. Sendcast records what LinkedIn granted, and a comment on an account without the permission is refused at validation (`linkedin_comment_permission`).

The comment's address is the post's address with `?commentUrn=…`.

## Analytics

LinkedIn's API gives a personal profile's post numbers only to developer apps approved for its Community Management program, and it cannot list a person's posts at all. Sendcast therefore takes LinkedIn's own export instead of collecting numbers itself.

How to export:

1. On LinkedIn, open your profile, then **Analytics** (or *Show all analytics*), and choose **Content**.
2. Pick the period: the last 7, 14, 28, 90 or 365 days.
3. Select **Export** and save the XLSX file. Do not open and re-save it in a spreadsheet app.
4. In Sendcast, open the LinkedIn account's page and upload the file under **Analytics**, or run `sendcast analytics-import --account <id> --path <file>`.

What Sendcast reads from the file:

1. **MOST RECENT POSTS:** each post's address, publish date and type, and its impressions (shown as views), members reached (reach), reactions, comments, reposts (shares) and saves. Video views, watch time, average watch time, followers gained, profile viewers, sends, custom button engagements and the in-network and out-of-network shares of impressions are kept beside them.
2. **TOP POSTS:** up to 50 posts with their engagements and impressions. A post that is only here gets just those numbers; the others stay empty rather than 0.
3. **ENGAGEMENT:** impressions and engagements per day.
4. **FOLLOWERS:** new followers per day, and the total on the last day of the period.
5. **DISCOVERY:** the period the file covers.

The two demographics sheets are never read or stored.

Each post's address carries its LinkedIn id (`share-…`, `ugcPost-…` or `activity-…`). A post Sendcast published is matched to it by that id, so its numbers appear next to the Sendcast post. Every other post is added as a post made on LinkedIn. The import reports how many posts were matched, added and updated, and any value it could not read.

The numbers are only as fresh as your last export, and a post's numbers are its lifetime totals on the day you exported. Importing the same file again changes nothing. **Export once a week** to see each post's numbers grow over time; a newer export replaces the daily numbers it overlaps. Files over 10 MB, and files with a sheet of more than 20,000 rows, are refused.

## Decisions taken from Postiz and siar

LinkedIn's current docs left four details open. Both projects publish to LinkedIn in production, so their behaviour settled them:

1. **The member id from `/v2/userinfo` (`sub`) is the person id for posting.** Both build the author as `urn:li:person:{sub}`.
2. **Images go up in one `PUT` of the whole file** to `uploadUrl`. Postiz notes that splitting an image corrupts it. **Videos go in the parts LinkedIn dictates**, with the ETag of each part passed to `finalizeUpload` (siar reads the `firstByte`/`lastByte` ranges; Postiz uses 2 MB parts).
3. **Images uploaded with a personal token cannot be polled**, so the post waits a short grace period (Postiz).
4. **The 3,000-character limit** (Postiz).

Only behaviour was studied; no code was copied.

## Checked against LinkedIn's documentation

Checked on 2026-12-05.

| Fact | Page |
|---|---|
| Authorization code flow, `/oauth/v2/authorization` and `/oauth/v2/accessToken`, 60-day access tokens | https://learn.microsoft.com/en-us/linkedin/shared/authentication/authorization-code-flow |
| Refresh tokens only for approved partners | https://learn.microsoft.com/en-us/linkedin/shared/authentication/programmatic-refresh-tokens |
| OpenID Connect: `openid` `profile`, `/v2/userinfo` with `sub`, `name`, `picture` | https://learn.microsoft.com/en-us/linkedin/consumer/integrations/self-serve/sign-in-with-linkedin-v2 |
| Share on LinkedIn, `w_member_social` | https://learn.microsoft.com/en-us/linkedin/consumer/integrations/self-serve/share-on-linkedin |
| Posts API, `x-restli-id`, `commentary`, `content.media.altText` | https://learn.microsoft.com/en-us/linkedin/marketing/community-management/shares/posts-api |
| Version header `LinkedIn-Version: YYYYMM` | https://learn.microsoft.com/en-us/linkedin/marketing/versioning |
| Images API, `initializeUpload` | https://learn.microsoft.com/en-us/linkedin/marketing/community-management/shares/images-api |
| Multi-image posts, 2 to 20 images | https://learn.microsoft.com/en-us/linkedin/marketing/community-management/shares/multiimage-post-api |
| Documents API: `initializeUpload`, one `PUT`, `status` (`PROCESSING`, `AVAILABLE`, `PROCESSING_FAILED`), 100 MB and 300 pages, `content.media` with `title` and `id` | https://learn.microsoft.com/en-us/linkedin/marketing/community-management/shares/documents-api |
| Videos API: initialise, upload parts, finalise with `uploadedPartIds`, `status`, `processingFailureReason`, 3 s to 30 min, MP4 | https://learn.microsoft.com/en-us/linkedin/marketing/community-management/shares/videos-api |

Not confirmed by the docs:

1. The image upload method: the Vector Asset API page that describes it returned 404.
2. The text limit.
3. The video size limit: the Videos API page gives both 500 MB and 5 GB.
4. Whether a personal token (`w_member_social`) may read a document's status with `GET /rest/documents/{urn}`. The page lists `w_member_social` for the API; if LinkedIn refuses the read, the target fails with LinkedIn's message and the guide is corrected.
5. Documents were not part of the first real posts below; a document post is still to be recorded.

The first real posts (below) settle them.

## First real posts

Recorded for task 10.5 of the first change.

Published from the author's instance on a Raspberry Pi (aarch64, Debian 13, Sendcast 7d2f898), reached through Tailscale Serve.

| Date | Post | Result |
|---|---|---|
| 2026-12-05 | Text post | Published: https://www.linkedin.com/feed/update/urn:li:share:7535081260172578817/ |
| | Image post | Not yet run |
| | Video post | Not yet run |

The login with the author's own app (both products added) worked as described above; LinkedIn issued no refresh token, as expected for a personal app.
