# MeWe: post to your timeline or a group

The MeWe connector publishes text and photos to your MeWe timeline or to one of the groups you belong to. It uses MeWe's browser login for standalone apps, with the app id and API key that MeWe issues to you, stored in Sendcast as the app keys.

## Before you start

1. MeWe must approve you before you can use its API: you apply to the MeWe Developer Program with your MeWe account, MeWe reviews the application, and only then can you create an app and get its app id and API key. Approval for individuals is not guaranteed, and without the keys this connector cannot connect.
2. Each login must also be approved by you in MeWe. If you come back to Sendcast before approving it, Sendcast says so and you connect again after approving.
3. MeWe's API token expires (at the time MeWe gives at login) and cannot be renewed: the account then shows "reconnect" and you log in again.
4. Posts carry text and photos only; MeWe's API takes no video uploads.

## Set up

1. Apply to MeWe's developer program at https://dev.mewe.com and wait until MeWe approves you.
2. In MeWe's developer portal create a **Standalone** app with the permissions `user_profile`, `user_groups` and `post_content`, and add `{redirect_uri}` as its redirect address. Sendcast shows the exact redirect address on the connection screen.
3. Copy the app id and the API key MeWe issued and enter them in Sendcast as the **App ID** and **API key**.
4. Connect MeWe in Sendcast, sign in on MeWe and approve the request; then come back to Sendcast.

How the login works: Sendcast opens `https://mewe.com/login?client_id=<app id>&redirect_uri=…&state=…`. MeWe sends the browser back with `loginRequestToken` and the same `state` in the query string, and Sendcast checks the state as for every browser login. Sendcast then exchanges the token with `GET /api/dev/token?loginRequestToken=…`, sending `X-App-Id` and `X-Api-Key`. An answer with `apiToken` and `expiresAt` saves the account, named from `GET /api/dev/me`. An answer with `pending: true` means you have not approved the request yet: nothing is saved and nothing fails on MeWe, and Sendcast says to approve the request in MeWe and connect again.

The API key is used only for this exchange and stays with the app keys. The account keeps only the API token and the app id, which every later request sends as `X-App-Id`.

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Text | Required, up to 63,206 characters | Not documented by MeWe; the value Postiz uses |
| Photos | Up to 10 per post, JPEG, PNG or GIF, up to 20 MB each | Not documented by MeWe; Sendcast's own caps |
| Video, documents | Not accepted | MeWe's API has photo upload only |
| `group` | One of your groups, listed from MeWe (`GET /api/dev/groups`); left out, the post goes to your timeline | Group posting |

The `group` option takes its values from MeWe for each account (`sendcast list-option-values --option group`), and a group that is not among yours fails validation.

## How publishing works

1. **Photos.** Each photo is sent with `POST /api/dev/photo/upload` as multipart (field `file`), streamed from disk. The photo id is saved after each upload, so a retry does not upload it again.
2. **The post.** Sendcast saves `posting`, then sends `{"text": …, "uploadedPhotoIds": "id1,id2"}` to:
   1. `POST /api/dev/group/<groupId>/post` for a group. The target records the group's address, `https://mewe.com/group/<groupId>`.
   2. `POST /api/dev/me/post` for your timeline. The target records `https://mewe.com/<handle>/posts`.
3. MeWe answers `204` with no post id, so the target's id is `group:<groupId>:<target>` or `timeline:<target>`.

**A lost answer.** If the connection breaks after the post request was sent, Sendcast cannot know whether the post went out. The error is `unknown`, the target becomes `needs_attention`, and nothing is posted again on its own. Uploaded photos alone are not public.

**Errors.** Each error carries MeWe's own `message`. `401` is a credentials error, and since MeWe tokens cannot be renewed, the account shows "reconnect". `420 Enhance Your Calm` is MeWe's rate limit and is temporary. A `403` naming `requiredPermissions` fails the target with those permissions in the hint.

## Decisions taken from Postiz and siar

Read: Postiz `libraries/nestjs-libraries/src/integrations/social/mewe.provider.ts` (commit b4b7d80, read on 2026-12-06), with the MeWe parts of Postiz's frontend callback handling. siar has no MeWe provider (checked at commit b77f938 on 2026-12-06). Only behaviour was studied; no code was copied.

1. **The redirect login.** Postiz opens `/login` with the app id and reads `loginRequestToken` from the redirect address's query string. MeWe's documentation says the same. Sendcast's callback accepts `loginRequestToken` (and MeWe's `errorDescription`) as the code and error description.
2. **The pending answer.** Postiz returns "still pending, approve on MeWe and try again" when the exchange answers `pending: true`. Sendcast says the same and saves nothing.
3. **No renewal.** Postiz's refresh returns empty tokens; MeWe offers none. Sendcast reports that it cannot renew, so the account shows "reconnect soon" before `expiresAt`.
4. **The photo ids as one comma-separated string.** Postiz sends an array. MeWe's API reference describes `uploadedPhotoIds` as a string of comma-separated ids, and Sendcast follows the reference. This contradiction is recorded here.
5. **The text limit of 63,206.** Postiz's value; MeWe documents none.
6. **`420` is temporary**, as in Postiz.
7. **The timeline address.** Postiz records `https://mewe.com/<profile>/posts`; Sendcast does the same with the handle.

## Checked against MeWe's documentation

Checked on 2026-12-06.

| Fact | Page |
|---|---|
| Standalone apps: redirect to `{MEWE_HOST}/login?client_id&redirect_uri&state`; MeWe answers in the query string with `loginRequestToken` and `state`, or `error` and `errorDescription` (`access_denied`, `invalid_request`); exchange with `GET /api/dev/token?loginRequestToken`; answer `apiToken` and `expiresAt` (ISO 8601); `pending: true` until the person approves | https://dev.mewe.com/authentication |
| Every request carries `X-App-Id`; `X-Api-Key` only when getting the token; `Authorization: Bearer <apiToken>` after that; production host `https://mewe.com`; requests only from a backend server | https://dev.mewe.com/api-communication |
| `GET /api/dev/me` (`userId`, `name`, `firstName`, `lastName`, `handle`, `profilePhoto`); `GET /api/dev/groups` (`groups[].groupId`, `name`, `nextPage`); `POST /api/dev/photo/upload` (multipart, answer `id`); `POST /api/dev/me/post` and `POST /api/dev/group/{groupId}/post` (`text`, `uploadedPhotoIds` as comma-separated ids, `204`); errors `{id, message}` with `400`, `401`, `403` (`requiredPermissions`), `404`, `420`; permissions `user_profile`, `user_groups`, `post_content` | https://dev.mewe.com/api/docs/openapi/docs.yaml (the OpenAPI document behind the developer site's API pages) |
| You join the MeWe Developer Program from your developer settings; MeWe reviews and approves the application before you can create apps; each app has its own API key | https://dev.mewe.com/quickstart |

The documentation did not confirm:

1. **That the app id is the `client_id` of `/login`.** The authentication page calls it "your registered Standalone app"; Postiz uses the app id for both.
2. **The multipart field name `file`** for photo uploads. The reference gives the body as binary without a name; the name comes from Postiz.
3. **Text, photo count, size and type limits.** None are documented. The text limit comes from Postiz; the photo caps are Sendcast's own.
4. **`X-Api-Key` on the token exchange.** The authentication page shows only `X-App-Id`; the OpenAPI reference requires `X-Api-Key` too, and Sendcast sends both.
5. **A wait time on `420`.** None is documented; Sendcast waits 60 seconds unless MeWe sends `Retry-After`.
6. **The timeline and group addresses** recorded on the target. Not documented; they follow MeWe's web addresses as Postiz builds them.
7. **How long the review takes and who is approved.** MeWe gives no timeline or criteria; that individuals may not be approved is the proposal's own caution.
