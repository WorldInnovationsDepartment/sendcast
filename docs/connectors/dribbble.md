# Dribbble: publish shots to your profile

The Dribbble connector publishes a shot to your Dribbble profile: a title, one image, a description and tags. You log in with your own Dribbble app. Dribbble only lets apps with upload access create shots, so read "Upload access" below before you set anything up.

## Before you start

1. Dribbble only lets approved apps create shots: a new app gets read access (the `public` scope) and must ask Dribbble for upload access before Sendcast can publish. Approval is Dribbble's decision and is not guaranteed; see "Upload access" below.
2. Your Dribbble account must be allowed to upload shots (a player or a team account; Dribbble shows this as `can_upload_shot`). Sendcast warns on targets of accounts that cannot.
3. Every shot needs exactly one image of 400×300 or 800×600 pixels, at most 8 MB, in JPEG, PNG or GIF. Video shots cannot be created through the API.
4. Dribbble allows 60 requests a minute and 1,440 a day for each user.

## Upload access

Creating a shot needs a token with the `upload` scope. Dribbble's API documentation lists the scope but does not describe how an app gets it. Reference implementations and client libraries for Dribbble's API say that uploads only work for apps Dribbble has approved, and that the way to get approval is to contact Dribbble. In practice:

1. Register the app first (step 1 and 2 of "Set up"), so you have its name and Client ID to quote.
2. Write to Dribbble through its support and contact pages, linked from https://help.dribbble.com and from https://developer.dribbble.com. Say that the app publishes shots to your own account from a self-hosted scheduler, at times you choose, and give the app's name and Client ID. Dribbble's terms allow posting a shot at a time the person asks for ("an authenticated user may request that you post a shot at a certain time in the future").
3. Wait for Dribbble's answer. Dribbble's help centre says it does not troubleshoot or answer API questions, so an answer may take long or not come.

How to tell whether the app has upload access: when you connect, Sendcast checks that Dribbble granted the `upload` scope and refuses the login otherwise. When Dribbble refuses a shot with `403 Forbidden`, the target fails with Dribbble's message and a link to this section.

## Set up

1. Open https://dribbble.com/account/applications and choose **Register a new application**.
2. Enter a name, a description and your Sendcast address as the website, and enter the redirect address Sendcast shows (`https://<your Sendcast>/connect/dribbble/callback`) as the **Callback URL**.
3. Ask Dribbble for upload access for the app (see "Upload access" above) and wait for the answer.
4. Copy the **Client ID** and the **Client Secret** from the application's page into Sendcast (**Accounts → Connect → Dribbble**), then connect.

Sendcast asks for the scopes `public upload`. Dribbble's tokens do not expire and come without a refresh token, so the account stays connected until you revoke the app in your Dribbble settings; then it shows `reconnect required`.

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Image | Exactly 1, 400×300 or 800×600 pixels, at most 8 MB, JPEG, PNG or GIF | Create a shot |
| Video | None: video shots cannot be created through the API | Create a shot |
| Text | The shot's description, optional, up to 40,000 characters | Sendcast's own cap (Dribbble states none; see below) |
| `title` | Required | Create a shot |
| `tags` | Up to 12 | Create a shot |
| `low_profile` | `true` publishes the shot as Low Profile | Create a shot |
| Thread | No: one shot per target | |

A target without an image fails validation with "A Dribbble shot needs one image". An image whose size is known and is not 400×300 or 800×600 fails validation too.

## How publishing works

1. **The shot.** One multipart request, `POST https://api.dribbble.com/v2/shots`, with `image` (streamed from disk), `title`, `description`, `tags[]` and `low_profile`. Just before it is sent, Sendcast saves that a shot is being sent.
2. **The answer.** Dribbble answers `202 Accepted` with a `Location` header pointing at the new shot. Sendcast saves the shot's id from it and records `https://dribbble.com/shots/<id>`. Dribbble finishes processing the shot after it answers; the API address returns `404` until then, but the shot exists.

**Restarts.** A retry after the shot was saved publishes nothing new. If the connection breaks after the request was sent, Sendcast cannot know whether the shot was created: the error is `unknown`, the target becomes `needs_attention`, and nothing is sent again on its own. Check your profile before you publish again.

**Errors.** Each error carries Dribbble's own message (`message` and each `errors[].attribute message`, such as `Validation failed. image must be…`). A `401` is a credentials error. A `403` fails the target and links to "Upload access". A `429` (`API rate limit exceeded`) is temporary and waits for `Retry-After` when Dribbble sends it. Other refusals (`422`) fail the target.

## Decisions taken from Postiz and siar

Read: Postiz `libraries/nestjs-libraries/src/integrations/social/dribbble.provider.ts` (commit b4b7d80, read on 2026-12-06). siar has no Dribbble provider in `rust/src/providers/` (commit b77f938, checked on 2026-12-06), so there was nothing to read there. Only behaviour was studied; no code was copied.

1. **Scopes `public upload`, and a check that `upload` was granted.** Postiz asks for the same scopes and checks the granted scopes after the token exchange.
2. **One image of 400×300 or 800×600, no video.** Postiz refuses anything else before posting. Dribbble's documentation says the same.
3. **The shot's id from the `Location` header.** Postiz reads the last segment of `Location`, as Sendcast does.
4. **No token renewal.** Postiz's Dribbble provider has a `refreshToken` that calls Pinterest's sandbox token address (`api-sandbox.pinterest.com/v5/oauth/token`) with Pinterest's app keys, then Pinterest's `user_account`. That is a copy left over from the Pinterest provider and cannot renew a Dribbble token. Dribbble's documentation describes no refresh grant and no expiry, and Postiz itself stores no refresh token and a near-infinite expiry for Dribbble. Sendcast follows the documentation: no renewal, `refresh` reports that the platform cannot renew, and the token is kept until it is revoked.
5. **Tags and Low Profile.** Postiz sends only the title, description and image. Sendcast also sends `tags` and `low_profile`, which Dribbble's documentation lists.
6. **Teams.** Postiz lists the user's teams. Sendcast does not post to teams yet (`team_id`), because no reference does and nothing was tested.

## Checked against Dribbble's documentation

Checked on 2026-12-06.

| Fact | Page |
|---|---|
| `GET https://dribbble.com/oauth/authorize` with `client_id`, `redirect_uri`, `scope` (space-separated, default `public`), `state`; `POST https://dribbble.com/oauth/token` with `client_id`, `client_secret`, `code`, `redirect_uri`; answer `access_token`, `token_type`, `scope`; scopes `public` and `upload` ("create, update, and delete shots"); `Authorization: Bearer`; suspended apps get `application_suspended` | https://developer.dribbble.com/v2/oauth/ |
| `POST /shots`: needs the `upload` scope and a player or team; `image` exactly 400×300 or 800×600, at most 8 MB, GIF, JPG or PNG; `title` required; `description`, `low_profile`, `rebound_source_id`, `scheduled_for`, `tags` (at most 12), `team_id`; `202 Accepted` with `Location`; the location answers `404` until processing finishes; video shots "not yet supported by the API" | https://developer.dribbble.com/v2/shots/ |
| `GET /user`: `id`, `name`, `login`, `avatar_url`, `can_upload_shot`, `pro`, `teams` | https://developer.dribbble.com/v2/user/ |
| 60 requests a minute and 1,440 a day per authenticated user; `X-RateLimit-*` headers; `429 API rate limit exceeded`; `422 Validation failed.` with `errors[].attribute` and `message` | https://developer.dribbble.com/v2/ |
| Posting a shot at a time the person asks for is permitted automation | https://developer.dribbble.com/terms/ |

The documentation did not confirm:

1. **That upload access needs Dribbble's approval, and how to ask for it.** Neither the OAuth page, the shots page, the overview nor the terms say so. The statement comes from the proposal, the jribbble client library's README ("contact Dribbble support to get an approved app") and third-party guides. The contact route in "Upload access" is the general contact form; Dribbble's help centre says it does not answer API questions.
2. **Token lifetime.** The OAuth page mentions neither expiry nor refresh tokens. Sendcast treats the token as lasting until revoked, as Postiz does.
3. **What Dribbble answers when the app lacks upload access.** The shots page documents no error responses. Sendcast treats `403` as that refusal and links here; the exact body is unknown.
4. **The description's length.** Not documented. The 40,000-character cap is Postiz's.
5. **`tags[]` as the multipart field name for the array.** The page lists `tags` as an array without saying how it is encoded in a multipart request. Sendcast sends one `tags[]` field per tag, the usual Rails form encoding.
6. **`Retry-After` on a `429`.** Dribbble documents `X-RateLimit-Reset`, not `Retry-After`; Sendcast reads `Retry-After` when present and otherwise retries with its usual waits.
