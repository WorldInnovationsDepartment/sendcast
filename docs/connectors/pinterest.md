# Pinterest: pin images, carousels and videos to your boards

The Pinterest connector creates a pin on a board you choose from your account: one image, a carousel of 2 to 5 images, or a video with a cover. The text becomes the pin's description; the title, destination link and alternative text are options. You connect with your own Pinterest developer app.

## Before you start

1. A new Pinterest app starts with Trial access: its pins are created in Pinterest's sandbox and are visible only to you. Public pins need Standard access, which Pinterest grants after reviewing a video of the app's login and posting; see "Apply for Standard access" below.
2. Pinterest reviews the app before it gets Trial access at all; you need a Pinterest business account to create one.

## Set up

1. Open https://developers.pinterest.com/apps/ with a Pinterest business account, choose **Connect app**, and describe the app (a self-hosted scheduler for your own account). Wait for Pinterest to approve Trial access.
2. In the app's settings add `{redirect_uri}` as a redirect URI. Sendcast shows the exact address on the connection screen: `<your Sendcast address>/connect/pinterest/callback`.
3. Copy the **App ID** and the **App secret key** into Sendcast and connect.
4. To make pins public, apply for Standard access with a video of Sendcast logging in and creating a pin (see "Apply for Standard access" below).

The login goes to `https://www.pinterest.com/oauth/` with the scopes `boards:read`, `boards:write`, `pins:read`, `pins:write` and `user_accounts:read`. Sendcast exchanges the code at `https://api.pinterest.com/v5/oauth/token` with the app keys as HTTP basic authentication, and names the account from `GET /v5/user_account` (business name, else username).

Access lasts 30 days and is renewed with the refresh token (Pinterest's continuous refresh token, valid 60 days and renewed each time). A refused renewal shows the account as `reconnect required` with Pinterest's reason.

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Media | Required: one image, 2 to 5 images as a carousel, or one video with at most one image as its cover | `PinMediaSource` in the API reference |
| Description (the text) | Up to 800 characters | `PinCreate.description` |
| `board` | Required: one of the account's boards, listed by name from `GET /v5/boards` | `PinCreate.board_id` |
| `title` | Up to 100 characters | `PinCreate.title` |
| `link` | An http or https address up to 2,048 characters | `PinCreate.link` |
| Alternative text | Up to 500 characters, from the first file that has one | `PinCreate.alt_text` |
| Images | JPEG or PNG, up to 20 MB each | `ContentType` (`image/jpeg`, `image/png`); size from Pinterest's help |
| Video | 1; MP4 or MOV; up to 2 GB; 4 seconds to 15 minutes | Pinterest's help (see below) |

A target without a board is refused with "Pinterest needs a board" on the `board` option. A target without media is refused with "A pin needs an image or a video".

## How publishing works

1. **Images and carousels.** One request, `POST /v5/pins`, carries the images as base64 (`image_base64`, or `multiple_image_base64` with one item per image). Sendcast encodes each file while reading it from disk and streams the request, so a large image is never held in memory whole.
2. **Video: register.** `POST /v5/media` with `media_type: video` returns a `media_id`, an upload address and the storage parameters. They are saved.
3. **Video: upload.** The file is sent to the upload address as `multipart/form-data` with every storage parameter and the file, streamed from disk. Sendcast saves that the upload is done.
4. **Video: processing.** The target is `processing`, and Sendcast asks `GET /v5/media/{media_id}` every 10 seconds: `registered` or `processing` waits, `failed` fails the target, `succeeded` goes on.
5. **Video: pin.** `POST /v5/pins` with `media_source` of type `video_id`, the `media_id`, and the cover image sent as base64 (`cover_image_data`), or the first frame (`cover_image_key_frame_time: 0`) without one.

Before each `POST /v5/pins` Sendcast saves that a pin is under way, and the pin's id after the answer. The target records `https://www.pinterest.com/pin/<id>/`.

**Restarts.** A registered or uploaded video is invisible until a pin uses it, so a restart before the pin request starts over or continues the upload. Once the pin request was sent without a saved answer, a restart cannot know whether the pin exists: the target becomes `needs_attention` and is not pinned again on its own. A refused pin (an error answer) clears the mark, so **Retry** may pin.

**Errors.** Pinterest answers errors as `{"code", "message"}`; each error carries Pinterest's message. A `401` is a credentials error, `429` and `5xx` are temporary, other refusals fail the target. A refusal mentioning Trial access fails with a link to the section below.

## Apply for Standard access

Apps with Trial access may not create pins in production. Pinterest answers such a pin with `403` and a message that Trial apps must use the sandbox (`https://api-sandbox.pinterest.com`), and pins made in the sandbox are visible only to you. Sendcast publishes to production, so with Trial access the target fails with that message.

To apply:

1. Make sure the app follows Pinterest's developer guidelines and has a privacy policy address.
2. Record a short video of Sendcast connecting your Pinterest account (the whole login) and publishing a pin. Even if you are the only user, Pinterest asks for the login in the video.
3. Open **My apps** at https://developers.pinterest.com/apps/, choose **Upgrade** on the app's card, check the details, upload the video and submit.
4. Pinterest answers by email. Once approved, the same app keys create public pins; nothing changes in Sendcast.

## Decisions taken from Postiz and siar

Read: Postiz `libraries/nestjs-libraries/src/integrations/social/pinterest.provider.ts` (commit b4b7d80) and siar `rust/src/providers/pinterest.rs` (commit b77f938), both read on 2026-12-06. Only behaviour was taken; no code was copied.

1. **Images inline as base64.** siar sends images as `image_base64` and `multiple_image_base64`; Postiz sends public image addresses (`image_url`). Sendcast cannot offer public addresses, so it follows siar, but encodes while streaming instead of reading the whole file.
2. **Video upload order.** Both register with `POST /v5/media`, post the file as multipart with every `upload_parameters` entry, wait for `succeeded`, then pin with `video_id`. Sendcast does the same, with the wait as its `processing` state.
3. **The cover.** Postiz requires a cover image and sends its address; siar sends a cover address or the first frame. Sendcast sends the attached image as base64 (`cover_image_data`), which the API reference allows, or the first frame.
4. **A pin is never created twice.** Postiz arms and confirms before creating the pin because Pinterest has no idempotency key. Sendcast saves a mark before the request and treats a lost answer as unknown.
5. **Scopes.** Postiz asks for `boards:write` as well as the read and pin scopes; siar does not. Pinterest's community reports that pin creation can require `boards:write`, so Sendcast asks for it.
6. **Boards.** siar stores the boards at login; Postiz lists them when asked. Sendcast lists them when asked, following bookmarks, as the spec says values are not stored.
7. **Error messages.** Postiz recognises "Board not found" and "You are not permitted to access that resource"; Sendcast adds a hint for those, and one for Trial access.

## Checked against Pinterest's documentation

Checked on 2026-12-06 against Pinterest's OpenAPI description of API v5 (https://github.com/pinterest/api-description, `v5/openapi.yaml`), which the reference at https://developers.pinterest.com/docs/api/v5/ is built from, and Pinterest's access tiers page.

| Fact | Page |
|---|---|
| `POST /v5/pins`: `board_id` (digits), `title` up to 100, `description` up to 800, `link` up to 2,048, `alt_text` up to 500, `media_source` | OpenAPI `PinCreate` |
| `image_base64` (`content_type`, `data`); `multiple_image_base64` with 2 to 5 items (`content_type`, `data`, `title`, `description`, `link`); `video_id` (`media_id`, `cover_image_url`, `cover_image_content_type`, `cover_image_data`, `cover_image_key_frame_time`); content types `image/jpeg` and `image/png` | OpenAPI `PinMediaSource*`, `ContentType` |
| `POST /v5/media` with `media_type: video` returns `media_id`, `upload_url`, `upload_parameters`; status `registered`, `processing`, `succeeded`, `failed` | OpenAPI `MediaUpload`, `MediaUploadStatus` |
| `POST /v5/oauth/token` with basic authentication, `grant_type`, `code`, `redirect_uri`, `refresh_token`; continuous refresh tokens (60 days, renewable) for apps created from 25 September 2025; authorize address `https://www.pinterest.com/oauth/`; scopes | OpenAPI `/oauth/token`, `securitySchemes` |
| Errors as `{code, message}` | OpenAPI `Pinterest.Lib.Error` |
| Trial access: pins and boards visible only to their creator; Standard access after a video of the app and its OAuth flow, through **Upgrade** in My apps | https://developers.pinterest.com/docs/key-concepts/access-tiers/ |

The documentation did not confirm:

1. **The exact Trial-access error.** "Apps with Trial access may not create Pins in production … use API Sandbox https://api-sandbox.pinterest.com instead" (code 29, status 403) comes from Pinterest's developer community, not the reference.
2. **Image and video file limits.** 20 MB images and 2 GB, 4 s to 15 min MP4 or MOV videos come from Pinterest's help centre and the references, not the API reference.
3. **That pin creation needs `boards:write`.** Reported in Pinterest's community and requested by Postiz.
4. **The storage host** (`pinterest-media-upload.s3-accelerate.amazonaws.com`) listed in hosts is the API reference's example `upload_url`; Sendcast uploads to whatever address Pinterest returns.
5. **The access token lifetime of 30 days.** Sendcast uses whatever `expires_in` Pinterest returns.
6. **The business account requirement** for creating an app, and the review before Trial access. They come from Pinterest's developer portal as commonly described.
7. **Carousel images of the same size.** Postiz refuses carousels whose images differ in size; the reference does not say so, and Sendcast does not check it.
