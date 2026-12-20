# LinkedIn Company Page: post as the Pages you administer

The LinkedIn Company Page connector publishes text, images, one video or one PDF document shown as a carousel to LinkedIn Pages, posting as the Page. It needs its own LinkedIn app with the Community Management API, which LinkedIn approves only for registered organisations. When one login finds several Pages, you choose which to save; each becomes its own account in Sendcast.

For your personal profile, use the [LinkedIn](linkedin.md) connector and its own app.

## Before you start

1. LinkedIn must approve your app for the Community Management API before it can post to Pages. LinkedIn grants it only to registered legal organisations for commercial use, checks a business email address, the organisation's website and its Page, and refuses individuals. A refused app cannot apply again; you create a new app.
2. The Community Management API must be the only product on its app, so this connector needs a new LinkedIn app, separate from the app the LinkedIn (profile) connector uses. Its keys are stored separately.
3. An approved app starts on the Development tier, which allows a small number of requests (500 per app and 100 per member). The Standard tier needs a second review with a screen recording.
4. You can only post to Pages where you are an administrator or content administrator.

## Set up

1. Open https://www.linkedin.com/developers/apps and choose **Create app**. Associate it with your organisation's LinkedIn Page; a super admin of that Page must verify the app (**Settings** tab). Add no other product to this app.
2. On the **Products** tab request **Community Management API** (Development tier) and fill in the access form with your business email address, your organisation's legal name, address, website and privacy policy. Wait for LinkedIn's approval email.
3. On the **Auth** tab add `{redirect_uri}` under **Authorized redirect URLs**. Sendcast shows the exact address on the connection screen: `<your Sendcast address>/connect/linkedin_page/callback`.
4. Copy the **Client ID** and the **Primary Client Secret** from the **Auth** tab into Sendcast, connect, and choose the Pages to save.

Sendcast asks for the scopes `rw_organization_admin` (to list the Pages you administer) and `w_organization_social` (to post as them). If LinkedIn sends the browser back with `unauthorized_scope_error`, or grants the login without `w_organization_social`, the app does not have the Community Management API yet: the connection fails and says so, with a link to this guide.

After the login, Sendcast lists your Pages with `GET /rest/organizationAcls?q=roleAssignee&state=APPROVED` and keeps those where your role is `ADMINISTRATOR` or `CONTENT_ADMINISTRATOR`, named with `GET /rest/organizations/{id}`. With one Page it is saved at once; with several, the choice screen (or `sendcast pick-accounts`) asks which to save. The others are discarded with their tokens.

Community Management apps receive a refresh token, so Sendcast renews access before it expires. If LinkedIn refuses the renewal, the account shows `reconnect required` with LinkedIn's reason.

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Text | 3,000 characters | Posts API (`commentary`), same as the profile connector |
| Images | Up to 20 per post; JPEG, PNG or GIF; up to 10 MB each | Images API and multi-image posts, same as the profile connector |
| Video | 1 per post, MP4, 3 s to 30 min, up to 500 MB | Videos API, same as the profile connector |
| Document | 1 PDF per post, up to 100 MB (LinkedIn allows 300 pages), shown as a carousel | Documents API |
| Mixing | A post carries either one document, images or one video | Posts API content types |
| Visibility | Always public: Page posts are seen by everyone | Posts API |
| `video_title` | A title for a video post | Posts API `content.media.title` |
| `document_title` | The title shown on the carousel; the file name when not set | Posts API `content.media.title` |

Hashtags written as `#word` become LinkedIn hashtags; other reserved characters are escaped, exactly as in the profile connector.

## How publishing works

The Page connector uses the profile connector's code for uploads, posts and recovery, with the Page (`urn:li:organization:{id}`) as the owner of every upload and as the post's author.

1. **Images.** Each image is initialised with `POST /rest/images?action=initializeUpload` (owner: the Page) and sent to the upload address LinkedIn returns, streamed from disk. Each image's id is saved after its upload. The post then waits one polling interval for LinkedIn to process them.
2. **Video.** `POST /rest/videos?action=initializeUpload` returns the parts LinkedIn wants; each part is sent and its ETag saved, then `finalizeUpload` is called. The target is `processing` until `GET /rest/videos/{urn}` says `AVAILABLE`; `PROCESSING_FAILED` fails the target with LinkedIn's reason.
3. **Document.** `POST /rest/documents?action=initializeUpload`, then the PDF is sent. The target is `processing` until `GET /rest/documents/{urn}` says `AVAILABLE`.
4. **Post.** `POST /rest/posts` with the Page as `author`, `visibility: PUBLIC` and the uploaded media. Just before the request Sendcast saves that a post is under way; the post id from `x-restli-id` is saved after the answer.

**Restarts.** Uploads are invisible until a post refers to them, so a restart during an upload continues from the next file or part. Once the post request has been sent, a restart cannot know whether the post exists: the target becomes `needs_attention` and is not posted again on its own. A refused post (an error answer) clears that mark, so **Retry** may post.

**Errors.** Each error carries LinkedIn's message. A `401` is a credentials error. A `403` that names the organization permissions, or `ACCESS_DENIED`, adds the step that fixes it: the Community Management API on the app and an administrator or content administrator role on the Page.

## Comments

A target can carry a comment (`targets[].comment.text`, up to 1,250 characters) posted as the Page under the Page's post once it is published. It needs the permission `w_organization_social_feed`: with the Community Management API product already on the app, start Sendcast with `SENDCAST_LINKEDIN_COMMENTS=1` and connect the Page again. See [LinkedIn](linkedin.md#comments).

## Decisions taken from Postiz and siar

Read: Postiz `libraries/nestjs-libraries/src/integrations/social/linkedin.page.provider.ts` and `linkedin.provider.ts` (commit b4b7d80), and siar `rust/src/providers/linkedin.rs` (commit b77f938), all read on 2026-12-06. Only behaviour was taken; no code was copied.

1. **A separate app with organization scopes only.** siar uses a second app for Pages with `r_organization_social`, `w_organization_social` and `rw_organization_admin`, and notes it holds only the Community Management API. Postiz asks one app for both member and organization scopes (`openid`, `profile`, `w_member_social`, `r_basicprofile`, `rw_organization_admin`, `w_organization_social`, `r_organization_social`). LinkedIn's documentation says the Community Management API is only granted to apps with no other product, so Sendcast follows siar and asks for organization scopes only.
2. **Listing Pages.** siar reads `organizationAcls?q=roleAssignee&role=ADMINISTRATOR&state=APPROVED`, then each organization. Postiz reads the older `organizationalEntityAcls` and keeps `ADMINISTRATOR` and `CONTENT_ADMINISTRATOR`. Sendcast uses the versioned `organizationAcls` and keeps both roles, because a content administrator may post.
3. **Posting as the Page** uses the same Posts API, uploads and document carousels as the profile connector, with `urn:li:organization:{id}` as author and owner, as both references do.
4. **Refresh tokens.** Postiz renews Page tokens with the refresh token; Sendcast does the same through the profile connector's renewal.

## Checked against LinkedIn's documentation

Checked on 2026-12-06, LinkedIn Marketing API version 202611.

| Fact | Page |
|---|---|
| Community Management API: Development and Standard tiers; Development tier only for new apps that have no other API product; rate limits of 500 requests per app and 100 per member on the Development tier | https://learn.microsoft.com/en-us/linkedin/marketing/community-management/community-management-overview |
| Access only for registered legal organisations with a commercial use case; business email verified, organisation website and Page checked, the app verified by the Page's super admin; a refused app cannot reapply; Standard tier needs a screen recording | https://learn.microsoft.com/en-us/linkedin/marketing/community-management-app-review |
| `GET /rest/organizationAcls?q=roleAssignee` with `role` and `state`, Restli 2.0.0; roles `ADMINISTRATOR`, `CONTENT_ADMINISTRATOR` and others; elements carry `organization` (or `organizationTarget`) URNs; permission `rw_organization_admin` or `r_organization_admin` | https://learn.microsoft.com/en-us/linkedin/marketing/community-management/organizations/organization-access-control-by-role |
| Posts API, images, video and document uploads, as cited in the profile guide | [linkedin.md](linkedin.md) |

The documentation did not confirm:

1. **The exact scope set an approved app receives.** The pages above name `rw_organization_admin`; `w_organization_social` for posting as a Page comes from the Posts API page used by the profile connector and from both references.
2. **The period of the Development-tier rate limits** (per day is LinkedIn's usual window). The guide gives the numbers only.
3. **That Community Management apps always receive a refresh token.** Sendcast renews when LinkedIn gives one and otherwise shows `reconnect soon` before access ends.
4. **Image, video and document limits for Pages.** They are the same endpoints as for members; the limits are the profile connector's, cited in its guide.
