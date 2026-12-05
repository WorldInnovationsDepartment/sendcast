# Google Business Profile: local posts to your locations

The Google Business Profile connector publishes local posts ("updates") to the business locations you manage: text, an optional image and an optional call-to-action button. It logs in through your own Google Cloud project, shared with YouTube ([shared setup](google.md)), lists every location your Google account manages, and saves the ones you choose.

## Before you start

1. Google grants Business Profile API access on request only: your Google project's quota is 0 until Google approves the "Application for Basic API Access" form. Google asks for a business profile verified and active for 60 days or more, with a website, and approval can take days or weeks.
2. Google Business Profile and YouTube share one Google Cloud project of your own. Its keys are entered once; the second Google connector only needs its redirect address added to the same project (see [google.md](google.md)).
3. A project whose OAuth consent screen is left in testing mode loses access seven days after each login, and the account then shows "reconnect". Publish the app on the consent screen to avoid this.
4. Google fetches a post's image itself, from Sendcast's public address through signed links valid for 2 days, so to post images `SENDCAST_PUBLIC_URL` must be an https address Google can reach. Text-only posts need nothing more.

## Set up

1. Set up the shared Google project once, following [google.md](google.md): a project, its OAuth consent screen and an OAuth client of type Web application. Skip this if you did it for YouTube.
2. Request Business Profile API access at https://support.google.com/business/contact/api_default: choose **Application for Basic API Access**, give the project number (from the project's dashboard), and write from an email that owns or manages the profile. Wait for Google's approval email.
3. Once approved, in **APIs & Services → Library** enable **My Business Account Management API**, **My Business Business Information API** and **Google My Business API**.
4. Open the OAuth client (**Google Auth Platform → Clients**) and add `{redirect_uri}` (your Sendcast address followed by `/connect/google_business/callback`) under **Authorized redirect URIs**. On the consent screen's **Data access** page, add the scope `business.manage`.
5. Enter the client's **Client ID** and **Client secret** in Sendcast if you have not already for YouTube, connect Google Business Profile and choose the locations to save.

**If access was not granted.** While the project has no API access, Google refuses the location list (a quota of 0 requests per minute, or "API has not been used in project … or it is disabled"). Connecting then fails with Google's message and says to request API access, linking to this guide. Nothing is saved.

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Text | Required, up to 1,500 characters | Postiz and siar; Google's pages give no number |
| Image | Optional: one attached JPEG or PNG, up to 5 MB. Google does not document a size limit for post images; 5 MB is the limit of its profile photo guidelines. Google fetches the image from a signed link to Sendcast's public address (valid for 2 days), so a target with an image is refused with `public_address_needed` unless `SENDCAST_PUBLIC_URL` is https | `localPosts`: "sourceUrl is the only supported data field for a LocalPost MediaItem" |
| `call_to_action` | `book`, `order`, `shop`, `learn_more`, `sign_up` or `call` | `ActionType` (`GET_OFFER` is deprecated) |
| `call_to_action_url` | An https address; required for every button except `call` | `callToAction.url` |
| `language` | A language code such as `en` or `uk`; `en` when left out | `languageCode` |

A button without its address fails validation and names `call_to_action_url`. Posts are of the standard kind (`topicType: STANDARD`); events and offers are not offered.

## How publishing works

1. **Login.** After the code exchange, Sendcast lists `GET https://mybusinessaccountmanagement.googleapis.com/v1/accounts`, then for each account `GET https://mybusinessbusinessinformation.googleapis.com/v1/accounts/{id}/locations?readMask=name,title,storefrontAddress`, following `nextPageToken`. Each location becomes a found account with the id `accounts/{account}/locations/{location}`, its title as the name and its address as the handle. With more than one, you choose which to save; with one, it is saved at once.
2. **Post.** A flag is saved, then `POST https://mybusiness.googleapis.com/v4/accounts/{account}/locations/{location}/localPosts` with `languageCode`, `summary`, `topicType`, `callToAction` and, with an image, `media: [{"mediaFormat": "PHOTO", "sourceUrl": <signed link>}]`, where the link is `<SENDCAST_PUBLIC_URL>/public/media/<expiry>/<signature>/<media id>.<ext>`. The post's `name` and `searchUrl` are saved, and the target records the `searchUrl`.

**A lost answer.** If the connection breaks after the post request was sent, Sendcast cannot know whether the post exists: the error is `unknown`, the target becomes `needs_attention`, and nothing is posted again on its own. A post Google refused (any `4xx`) clears the flag, so a retry may post.

**Errors.** Every error carries Google's message and status (`INVALID_ARGUMENT`, `PERMISSION_DENIED`, `NOT_FOUND`). `401` is a credentials error. `429` and `5xx` are temporary. A post Google answers with `state: REJECTED` fails the target as a content policy refusal. Renewal is described in [google.md](google.md).

## Decisions taken from Postiz and siar

Read: Postiz `libraries/nestjs-libraries/src/integrations/social/gmb.provider.ts` (commit b4b7d80) and siar `rust/src/providers/gbp.rs` with the `google-business` entry of `rust/src/meta/platforms.json` (commit b77f938), both on 2026-12-06. Only behaviour was studied; no code was copied.

1. **Locations through the v1 account and business information APIs, posts through v4.** Both references list accounts, then each account's locations, and post to `v4/accounts/{a}/locations/{l}/localPosts`. Sendcast keeps the full `accounts/…/locations/…` path as the account id, as Postiz does.
2. **The image is fetched from a public address.** Both send `sourceUrl`: Postiz its stored file's address, siar only when the file has a public address. Sendcast takes the image as an attached file and sends a signed link to it on its own public address, valid for 2 days; the core refuses an image when `SENDCAST_PUBLIC_URL` is not https.
3. **1,500 characters** for the text, from both.
4. **The buttons** BOOK, ORDER, SHOP, LEARN_MORE, SIGN_UP and CALL, as siar offers. Postiz sends a button only when it has an address; siar sends CALL without one. Sendcast requires the address for every button but `call`.
5. **`state: REJECTED`** is a content policy refusal, as in Postiz.
6. **Events and offers** (Postiz) are left out: the spec asks for standard posts with a button.
7. **API access.** Neither reference explains the 0 quota before approval; Sendcast turns that refusal into the request-access message.

## Checked against Google Business Profile's documentation

Checked on 2026-12-06.

1. The access request form, the 0 QPM quota before approval and 300 after, and the requirement of a profile verified for 60 days with a website: https://developers.google.com/my-business/content/prereqs
2. The APIs to enable and the scope `https://www.googleapis.com/auth/business.manage`: https://developers.google.com/my-business/content/basic-setup
3. The local post resource: `languageCode`, `summary`, `callToAction`, `media` with only `sourceUrl`, `topicType`, `state` including `REJECTED`, `searchUrl`, the `ActionType` values: https://developers.google.com/my-business/reference/rest/v4/accounts.locations.localPosts
4. The create address `v4/accounts/{accountId}/locations/{locationId}/localPosts` and a body with a call to action and a photo: https://developers.google.com/my-business/content/posts-data

The documentation did not confirm:

1. **The 1,500-character limit.** No number on Google's pages; it comes from both references.
2. **`call` without an address.** Google's page says a user-provided address is added to the button; siar sends CALL without one, and Sendcast follows siar.
3. **The exact refusal before access is granted.** Google says the quota is 0; whether the API answers `429 RESOURCE_EXHAUSTED` or `403 PERMISSION_DENIED` was not shown, so Sendcast treats both, and a disabled API, as missing access.
4. **Image size and type limits for posts.** Not stated for local posts. Sendcast takes JPEG and PNG up to 5 MB, the limits of Google's profile photo guidelines (not a page read on this date); Google fetches the image itself and its refusal is shown.
