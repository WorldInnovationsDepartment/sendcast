# Lemmy: post to a community on any Lemmy server

The Lemmy connector publishes a post (a title, a markdown body, and an optional link or image) to a community, from your account on any Lemmy server. You enter the server's address, your username or email and your password. Sendcast signs in once and keeps only the login token the server gives back.

The connector speaks Lemmy's API v3, the API of Lemmy 0.19, which most servers run. Lemmy 1.0 introduces API v4 with different paths; see [Checked against Lemmy's documentation](#checked-against-lemmys-documentation).

## Before you start

1. Every Lemmy post needs a title and a community; Sendcast refuses a target without them. The community is chosen from those you subscribe to and your server's own, or typed by name (`technology`, or `technology@lemmy.world`).
2. Each server sets its own rules: some only let members or moderators post in a community, some limit image uploads or turn them off, and every server limits how often you may post.

## Set up

1. Make sure you can sign in to your account on the Lemmy server's website, and note the server's address (for example `https://lemmy.world`).
2. In Sendcast (**Accounts → Connect → Lemmy**), enter these, then connect:
   1. The server's address.
   2. Your username or email and your password.
   3. The current two-factor code, if the account uses two-factor authentication.

   Sendcast signs in once and keeps only the login token.

Sendcast signs in with `POST /api/v3/user/login`, then confirms the token with `GET /api/v3/site`, which names the signed-in person. Only then is the account saved. A wrong password (`incorrect_login`) or a missing or wrong two-factor code (`missing_totp_token`, `incorrect_totp_token`) is a credentials error. An account still waiting for email verification or approval is refused with that reason. The password is not stored, and it never appears in an error.

The address may be typed without `https://`. The address must be `https` (plain `http` is accepted only on this machine, because your password and token are sent to it), and only the server part is kept.

The login token stays valid until you log out of all sessions or change your password on the server. Then the account shows `reconnect required`. Connect it again with your password.

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| `title` (required) | One line, up to 200 characters | `CreatePost.name` is required; the 200 limit is Lemmy's source |
| `community` (required) | A name on your server, or `name@server` for a community elsewhere; a leading `!` is dropped. When the account's token is available, validation asks the server whether the community exists | `GET /api/v3/community?name=` |
| Body | The target's text, as markdown, up to 10,000 characters; optional | `CreatePost.body`; the limit is Lemmy's source |
| `link` | An `http` or `https` address the post shares | `CreatePost.url` |
| Image | 1 JPEG, PNG, GIF or WebP, up to 10 MB, with alternative text | `POST /pictrs/image`; `CreatePost.alt_text` |
| `nsfw` | Marks the post as not safe for work | `CreatePost.nsfw` |
| Threads, video | Not supported | |

A target needs text or an image. A post with only a title and a link needs at least a line of text, because Sendcast's shared validation refuses a part with neither text nor media.

The composer lists the communities the account subscribes to, then the server's own communities, most active first (50 of each, `GET /api/v3/community/list` with `type_=Subscribed` and `type_=Local`). Communities on other servers are listed as `name@server`. The list is open: any other community can be typed, and validation asks the server whether it exists. Agents read the same list with `sendcast list-option-values --account-id … --option community`.

## How publishing works

1. **Image.** If the target has an image, it is uploaded with `POST /pictrs/image` as multipart (`images[]`), streamed from disk. The request carries the token as a bearer header and as the `jwt` cookie, which older 0.19 servers read for uploads. The image's address is saved: the `url` in the answer, or `<server>/pictrs/image/<file>`.
2. **Community.** `GET /api/v3/community?name=…` gives the community's id. This only reads, so nothing is saved.
3. **Post.** `POST /api/v3/post` with `name` (the title), `community_id`, `body`, `url`, `alt_text` and `nsfw`:
   1. With an image and no link, the image's address is the post's `url`, so the post is an image post.
   2. With a link and an image, the link is the `url` and the image is the `custom_thumbnail`.

   The post's id and address (`<server>/post/<id>`) are saved, and the target records the address.

**Restarts.** A retry skips an image already uploaded and a post already published. If the connection breaks after the post request was sent, Sendcast cannot know whether the post went out. The error is `unknown`, and the target becomes `needs_attention`; nothing is posted again on its own. An uploaded image alone is not a post, so an interruption before the post request is simply retried.

**Errors.** Lemmy answers most refusals with an error code, and Sendcast's message carries it (for example `Lemmy answered 404: couldnt_find_community`). `not_logged_in` and `incorrect_login` are credentials errors. `rate_limit_error` is temporary and retried later. Other codes fail the target with the code.

## Decisions taken from Postiz and siar

Read: Postiz `libraries/nestjs-libraries/src/integrations/social/lemmy.provider.ts` (commit b4b7d80), and siar `rust/src/providers/blogs.rs` (the Lemmy section) and the `lemmy` entry of `rust/src/meta/platforms.json` (commit b77f938). Both read on 2026-12-05. Only behaviour was studied; no code was copied.

1. **Endpoints.** Both use `POST /api/v3/user/login` with `username_or_email` and `password`, a bearer token, and `POST /api/v3/post` with `name`, `community_id`, `body` and `url`. siar also sends `totp_2fa_token`, which Sendcast offers as an optional field.
2. **Community by name.** siar resolves the community's id from its name with `GET /api/v3/community?name=` at publish time. Postiz searches communities and stores the id. Sendcast resolves the name at publish time, so a typed name works today.
3. **Image upload.** siar uploads to `/pictrs/image` (field `images[]`, token as a bearer header and a cookie) and uses the image as the post's `url` when there is no link. Postiz sends its own storage address as `custom_thumbnail`, without uploading to Lemmy. Sendcast uploads to the server, as siar does. When there is a link too, it sets the image as the link's thumbnail.
4. **The password is not stored.** Both references store the password and sign in again before every post. Sendcast keeps only the token. A Lemmy 0.19 token stays valid until logout or a password change, and Postiz notes that Lemmy rate-limits logins. The trade-off: after a logout or a password change, the account must be reconnected.
5. **Error codes.** Postiz maps `rate_limit_error` to a retry, `not_logged_in` and `incorrect_login` to a new login, and `couldnt_find_community` to a refusal. Sendcast classifies them the same way.
6. **Limits.** Both use 10,000 characters for the body and one image.

## Checked against Lemmy's documentation

Checked on 2026-12-05.

| Fact | Page |
|---|---|
| API v3 belongs to Lemmy 0.19; API v4 comes with Lemmy 1.0, where login moves to `/api/v4/account/auth/login` and `my_user` moves from `/site` to `/account` | https://join-lemmy.org/docs/contributors/09-api-v4.html |
| Image upload `POST /pictrs/image`, multipart field `images[]`, answer `{"msg": "ok", "files": [{"file", "delete_token"}]}`; images served at `/pictrs/image/{file}` | https://join-lemmy.org/docs/contributors/04-api.html |
| `login` is `POST /user/login`, `createPost` is `POST /post`, `getCommunity` is `GET /community`, `getSite` is `GET /site` | https://join-lemmy.org/lemmy-js-client-docs/v0.19/classes/LemmyHttp.html |
| `Login`: `username_or_email`, `password`, optional `totp_2fa_token` | https://join-lemmy.org/lemmy-js-client-docs/v0.19/interfaces/Login.html |
| `CreatePost`: `name` and `community_id` required; optional `url`, `body`, `alt_text`, `nsfw`, `language_id`, `custom_thumbnail` | https://join-lemmy.org/lemmy-js-client-docs/v0.19/interfaces/CreatePost.html |
| `GetCommunity`: optional `id` or `name` | https://join-lemmy.org/lemmy-js-client-docs/v0.19/interfaces/GetCommunity.html |
| `GetSiteResponse.my_user` (`MyUserInfo.local_user_view`), `Person` with `id`, `name`, `display_name`, `avatar`, `actor_id` | https://join-lemmy.org/lemmy-js-client-docs/v0.19/interfaces/GetSiteResponse.html, https://join-lemmy.org/lemmy-js-client-docs/v0.19/interfaces/Person.html |
| `UploadImageResponse`: `msg`, optional `files`, `url`, `delete_url` | https://join-lemmy.org/lemmy-js-client-docs/v0.19/interfaces/UploadImageResponse.html |
| Rate limits apply per client IP | https://join-lemmy.org/docs/contributors/04-api.html |

The documentation did not confirm:

1. **The bearer header.** The API page shows the token in the request body (`auth`), the older style. The 0.19 client only says headers "can be used to set the auth header". `Authorization: Bearer <jwt>` comes from both references.
2. **The 200-character title and the 10,000-character body.** Not in the docs. They come from Lemmy's source, and both references use 10,000.
3. **The 10 MB image limit.** Each server configures its own upload limit, and the docs give no default. 10 MB is Sendcast's cautious choice.
4. **How long a login token lasts.** Not in the docs. That it lasts until logout or a password change comes from Lemmy 0.19's behaviour.
5. **The error codes** (`incorrect_login`, `missing_totp_token`, `couldnt_find_community`, `rate_limit_error`, `not_logged_in`). They come from the references and Lemmy's source.
6. **Whether Lemmy 1.0 servers still answer API v3.** The upgrade guide does not say. If yours does not, the connector cannot publish to it yet.
