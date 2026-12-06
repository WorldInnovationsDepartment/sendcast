# Whop: post to a forum of your company

The Whop connector publishes forum posts with text and images to a forum of a Whop company you own or manage. You connect through a browser login with your own Whop app (OAuth 2.1 with PKCE), and Sendcast renews access with the refresh token. On each target you choose the forum from a list Sendcast fetches from your companies.

## Before you start

1. You need a Whop company (business account) that you own or manage, with at least one Forum app added to it; posts go to those forums, not to a personal profile.
2. Whop asks for no app review: your own app in Whop's developer dashboard is enough. Use a production app (whop.com), not a sandbox one, since the two share no accounts.

## Set up

1. Open Whop's developer dashboard (https://whop.com/dashboard/developer) and create an app, or select one you have.
2. In the app's **OAuth** section add `{redirect_uri}` as a redirect URI, and select the scopes `openid`, `profile`, `company:basic:read`, `forum:read` and `forum:post:create`. Sendcast shows the exact redirect address on the connection screen.
3. Copy the **Client ID** (it looks like `app_…`) and the client secret into Sendcast.
4. Connect Whop in Sendcast, sign in on Whop and approve the permissions; then choose a forum on each target from the list Sendcast fetches.

The account is saved as the Whop user from `GET https://api.whop.com/oauth/userinfo` (`sub`, `name`, `preferred_username`, `picture`).

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Text | Required, Markdown, up to 50,000 characters | `content` is Markdown (Create forum post); the limit is not documented, the value Postiz uses |
| Images | Up to 10 per post, JPEG, PNG, GIF or WebP, up to 25 MB each | Attachments are documented; the counts and sizes are Sendcast's own caps |
| Video, documents | Not accepted | The spec covers images |
| `forum` | Required: one forum of the companies you manage, listed from Whop | List accounts and List forums |
| `title` | Optional; shown above the text | Create forum post |

The forum list is built from `GET /api/v1/accounts` (your companies) and, for each, `GET /api/v1/forums?account_id=…`. Each value is the forum's experience id (`exp_…`) and its label is "Company: Forum". A forum that is not among them fails validation.

## How publishing works

1. **Images.** For each image not uploaded yet:
   1. `POST /api/v1/files` with the file name creates the file record. Its id is saved.
   2. The bytes are sent with `PUT` to the presigned `upload_url`, with the `upload_headers` Whop gives and no Whop token, streamed from disk. That the upload finished is saved.
   3. `GET /api/v1/files/<id>` is asked until `upload_status` is `ready`. While a file is processing, the target is `processing` and Sendcast asks again every 5 seconds. A `failed` file fails the target and is dropped from the progress, so **Retry** uploads it again.
2. **The post.** Sendcast saves `posting`, then sends `POST /api/v1/forum_posts` with `experience_id`, `content`, `title` and `attachments` (the file ids). The post id and the address `https://whop.com/experiences/<experience>/<post>` are saved. A retry of a finished target posts nothing.

Every API request carries `Api-Version-Date: 2026-12-04-3`, the version checked for this guide.

**Interruptions.** A file record whose bytes may not have arrived is left behind and a new one is made. If the connection breaks after the post request was sent, the error is `unknown`, the target becomes `needs_attention`, and nothing is posted again on its own.

**Errors.** Each error carries Whop's own message (`error.message`, or OAuth's `error_description`). `401`, `invalid_grant` and `insufficient_scope` are credentials errors. `429` and `rate_limit_exceeded` are temporary, with `Retry-After`. A `403` from the presigned upload (an expired address) is temporary and the file is uploaded again. Other refusals fail the target.

**Renewal.** Access tokens last an hour. Sendcast renews them with `POST /oauth/token` (`grant_type=refresh_token`, `client_id`) and saves the new refresh token, since Whop's refresh tokens rotate on each use. A refused refresh is a credentials error, and the account shows "reconnect".

## Decisions taken from Postiz and siar

Read: Postiz `libraries/nestjs-libraries/src/integrations/social/whop.provider.ts` and its options type `libraries/nestjs-libraries/src/dtos/posts/providers-settings/whop.dto.ts` (commit b4b7d80, read on 2026-12-06). siar has no Whop provider (checked at commit b77f938 on 2026-12-06). Only behaviour was studied; no code was copied.

1. **The forum is the experience id.** Postiz posts with `experience_id` taken from each forum's `experience.id`. Sendcast does the same, and builds the list from all of the account's companies at once, so there is one option instead of Postiz's company and forum pair.
2. **Upload, then poll the file until it is ready.** Postiz creates the file record, streams the bytes to `upload_url` with `upload_headers`, then polls `upload_status` every 5 seconds. Sendcast follows the same order but returns to the scheduler while it waits instead of holding the request open.
3. **A public client token exchange.** Postiz sends no client secret to `/oauth/token`, and neither does Whop's OAuth guide. Sendcast follows them; the client secret is stored with the app keys but not sent.
4. **Companies are listed with `/accounts`, forums with `account_id`.** Postiz calls `/api/v1/companies` and passes `company_id` to `/forums`. Whop's current reference has neither: companies are listed by `GET /accounts` and `/forums` takes `account_id`. Sendcast follows the reference. This contradiction is recorded here.
5. **`invalid_grant` and `insufficient_scope` ask to reconnect**, as in Postiz.
6. **The post address** `https://whop.com/experiences/<experience>/<post>` comes from Postiz.

## Checked against Whop's documentation

Checked on 2026-12-06.

| Fact | Page |
|---|---|
| OAuth 2.1 with PKCE and OpenID Connect at `https://api.whop.com/oauth/authorize` and `/oauth/token` (JSON body, `client_id`, `code_verifier`, no secret); `nonce`; access tokens last 1 hour; refresh tokens rotate; `/oauth/userinfo` (`sub`, `name`, `preferred_username`, `picture`); errors `invalid_grant`, `invalid_client`, `insufficient_scope`, `rate_limit_exceeded` with `Retry-After` | https://docs.whop.com/developer/guides/oauth |
| `POST /forum_posts`: `experience_id` (required), `content` (Markdown), `title`, `attachments[].id`; permission `forum:post:create`; errors `{"error": {"code", "message", "param", "type"}}` | https://docs.whop.com/api-reference/forum-posts/create-forum-post |
| `GET /forums?account_id=…` (required), `first`, `after`; `data[].experience.id` and `name`; permission `forum:read` | https://docs.whop.com/api-reference/forums/list-forums |
| `GET /accounts`: with a user token, the user's business accounts; `data[].id`, `title`; permission `company:basic:read` | https://docs.whop.com/api-reference/companies/list-companies (now "List Accounts") |
| `POST /files` (`filename`), then `PUT` the bytes to `upload_url` with `upload_headers` and no Whop token, then poll `GET /files/{id}` until `upload_status` is `ready` (`pending`, `processing`, `ready`, `failed`); presigned addresses expire after an hour; the files endpoints need `Api-Version-Date` 2026-08-21-1 or later | https://docs.whop.com/developer/guides/direct-file-uploads |
| Base address `https://api.whop.com/api/v1`; API version 2026-12-04-3 | https://api.whop.com/api/v1/openapi.json |

The documentation did not confirm:

1. **A limit on the text of a forum post.** None is documented; 50,000 comes from Postiz.
2. **Limits on image attachments** (count, size, types). None are documented; the caps are Sendcast's own.
3. **The post's web address.** Not documented; the form comes from Postiz.
4. **The upload host.** Whop's guide shows `upload.whop.com`; Sendcast sends the bytes to whatever `upload_url` Whop returns.
5. **The scope names in the dashboard.** The OAuth guide says to pick scopes under "View available scopes"; the names used here are the permissions the API reference lists for each endpoint, and `openid` and `profile` from the OAuth guide.
