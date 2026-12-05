# Kick: chat messages in your channel

The Kick connector sends chat messages, not posts. Each target becomes a message in your own Kick channel's chat, which suits stream reminders and links. You connect through a browser login with your own Kick app, and Sendcast renews access with the refresh token.

## Before you start

1. A Kick target is sent as a chat message in your own channel's chat. It is not a post on a profile: it shows in chat like any message, and people who are not in the chat then do not see it.
2. Creating a Kick app needs two-factor authentication turned on for your Kick account, and the app must follow Kick's Developer Terms. There is no app review.

## Set up

1. Turn on two-factor authentication in your Kick account settings, then open **Settings → Developer** (https://kick.com/settings/developer) and create an app.
2. Add `{redirect_uri}` as the app's redirect URL and turn on the scopes **Read user information** (`user:read`), **Read channel information** (`channel:read`) and **Write to chat** (`chat:write`). Sendcast shows the exact redirect address on the connection screen.
3. Copy the app's **Client ID** and **Client Secret** and enter both in Sendcast.
4. Connect Kick in Sendcast and sign in as the channel's owner.

When you connect, Sendcast reads your user id, name and picture (`GET /public/v1/users`) and your channel's address (`GET /public/v1/channels`, its `slug`).

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Text | Required, up to 500 characters counted as Kick counts them (grapheme clusters: an emoji made of several code points counts once), and at most 2,048 bytes of UTF-8 | Post Chat Message |
| Media | None; a target with images, video or documents is refused at validation | Kick chat takes text only |
| Threads | None; one message per target | |
| Options | None | |

## How publishing works

1. Sendcast saves `sending` in the target's progress, then sends `POST https://api.kick.com/public/v1/chat` with `{"type": "user", "content": …, "broadcaster_user_id": <your user id>}` and `Authorization: Bearer …`.
2. After the answer, the `message_id` and the channel's address `https://kick.com/<slug>` are saved, and the target records the address. A retry of a finished target sends nothing.

**Refusals.** If Kick answers `is_sent: false` or refuses the request, nothing reached the chat: the target fails with Kick's own `message`, and **Retry** sends it again.

**A lost answer.** If the connection breaks after the request was sent, Sendcast cannot know whether the message went out. The error is `unknown`, the target becomes `needs_attention`, and nothing is sent again on its own.

**Errors.** `401` is a credentials error; Sendcast renews the token once and asks you to reconnect if that fails. `429` and `5xx` are temporary (Sendcast waits for `Retry-After` when Kick sends it). Other `4xx` answers fail the target.

**Renewal.** Sendcast renews access with `POST https://id.kick.com/oauth/token` (`grant_type=refresh_token`, with the client id and secret) and saves the new access and refresh tokens. A refused refresh token is a credentials error, and the account shows "reconnect".

## Decisions taken from Postiz and siar

Read: Postiz `libraries/nestjs-libraries/src/integrations/social/kick.provider.ts` (commit b4b7d80, read on 2026-12-06). siar has no Kick provider (checked at commit b77f938 on 2026-12-06). Only behaviour was studied; no code was copied.

1. **Send as the user, to the user's own channel.** Postiz sends `type: "user"` with the connected user's id as `broadcaster_user_id`. Sendcast does the same; a bot message (`type: "bot"`) would need a separate bot account.
2. **PKCE with the client secret.** Postiz sends both the verifier and the secret to the token endpoint, as Kick's documentation requires.
3. **The channel address comes from the channel's slug.** Postiz builds the address from the profile name. Sendcast reads the slug from `GET /public/v1/channels`, because the slug can differ from the display name; this is why it also asks for `channel:read`.
4. **Text is not cut.** Postiz truncates text to 500 characters. Sendcast refuses longer text at validation instead, and counts graphemes and bytes as Kick's documentation says.
5. **`is_sent: false` is a failure**, as in Postiz.

## Checked against Kick's documentation

Checked on 2026-12-06.

| Fact | Page |
|---|---|
| `POST https://api.kick.com/public/v1/chat`: `type` (`user` or `bot`), `content` (500 grapheme clusters, at most 2,048 bytes of UTF-8), `broadcaster_user_id` required when sending as a user; scope `chat:write`; answer `data.is_sent`, `data.message_id`; `400`, `401`, `403`, `404`, `429`, `500` | https://docs.kick.com/apis/chat |
| `GET /public/v1/users` without ids returns the signed-in user: `user_id`, `name`, `profile_picture` (scope `user:read`) | https://docs.kick.com/apis/users |
| `GET /public/v1/channels` without parameters returns the signed-in user's channel with its `slug` (scope `channel:read`) | https://docs.kick.com/apis/channels |
| OAuth 2.1 at `id.kick.com`: `/oauth/authorize` with `code_challenge` and `S256` (required), `/oauth/token` with `client_id`, `client_secret`, `code_verifier`; refresh with `grant_type=refresh_token` | https://docs.kick.com/getting-started/generating-tokens-oauth2-flow |
| Scopes `user:read`, `channel:read`, `chat:write` | https://docs.kick.com/getting-started/scopes |
| Creating an app needs two-factor authentication, under **Settings → Developer** | https://docs.kick.com/getting-started/kick-apps-setup |

The documentation did not confirm:

1. **The error body of the token endpoint** beyond `{"error": "Invalid request"}`, and which status a refused refresh token gets. Sendcast treats any refusal of a refresh as a credentials error.
2. **`Retry-After` on `429`.** Not documented; Sendcast uses it when present.
3. **`expires_in` as a number.** The documentation shows it as a string in an example; Sendcast reads either.
4. **The labels of the scopes in Kick's app form** (step 2). They are the consent texts from the scopes page.
