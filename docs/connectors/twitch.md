# Twitch: chat messages and announcements in your channel

The Twitch connector sends chat messages, not posts. Each target becomes a message in your own Twitch channel's chat, or a highlighted announcement with a colour. It suits stream reminders and links. You connect through a browser login with your own Twitch app, and Sendcast renews access with the refresh token.

## Before you start

1. A Twitch target is sent as a chat message, or as an announcement, in your own channel's chat. It is not a post on a profile: it shows in chat like any message, and people who are not in the chat then do not see it.
2. Registering a Twitch app needs two-factor authentication turned on for your Twitch account. There is no app review.
3. Your channel's chat settings still apply: slow mode, followers-only or subscribers-only chat, AutoMod and a message identical to one sent less than 30 seconds earlier can stop a message, and Sendcast reports Twitch's reason.

## Set up

1. Turn on two-factor authentication for your Twitch account (**Settings → Security and Privacy**), then open the Twitch developer console (https://dev.twitch.tv/console/apps) and choose **Register Your Application**.
2. Name the app (the name must be unique on Twitch), add `{redirect_uri}` as an **OAuth Redirect URL**, choose the category **Chat Bot** and the client type **Confidential**, and create it. Sendcast shows the exact redirect address on the connection screen.
3. Open the app with **Manage**, copy the **Client ID**, choose **New Secret** and copy the **Client Secret**, and enter both in Sendcast.
4. Connect Twitch in Sendcast and sign in as the channel's owner; Twitch asks to let the app send chat messages and announcements.

Sendcast asks only for `user:write:chat` and `moderator:manage:announcements`. The account is saved with the channel's display name, login and picture from `GET /helix/users`.

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Text | Required, up to 500 characters | Send Chat Message and Send Chat Announcement: "limited to a maximum of 500 characters" |
| Media | None; a target with images, video or documents is refused at validation | Twitch chat takes text only |
| Threads | None; one message per target | |
| `announcement` | `true` sends the text as an announcement instead of a chat message | Send Chat Announcement |
| `color` | `primary` (the default), `blue`, `green`, `orange` or `purple`; only with `announcement` | Send Chat Announcement |

Emote names in the text (without colons) become emotes, as in any chat message.

## How publishing works

1. Sendcast saves `sending` in the target's progress, then sends one request:
   1. A chat message: `POST https://api.twitch.tv/helix/chat/messages` with `broadcaster_id` and `sender_id` both set to your user id, and `message`.
   2. An announcement: `POST https://api.twitch.tv/helix/chat/announcements?broadcaster_id=…&moderator_id=…` (both your user id) with `message` and `color`.
2. Every request carries `Authorization: Bearer …` and the app's `Client-Id`.
3. After the answer, the message id (or, for an announcement, which answers `204` with no id, `announcement:<target>`) and the channel address `https://www.twitch.tv/<login>` are saved. A retry of a finished target sends nothing.

**Dropped messages.** Twitch can accept a chat message request and still not send it (`is_sent: false`). The target then fails with Twitch's `drop_reason` code and message (for example `followers_only_mode`). Nothing reached the chat, so **Retry** sends it again. An announcement can also be dropped after `204` (for example by AutoMod), and Twitch does not say so in the answer.

**A lost answer.** If the connection breaks after the request was sent, Sendcast cannot know whether the message went out. The error is `unknown`, the target becomes `needs_attention`, and nothing is sent again on its own.

**Errors.** Each error carries Twitch's own `message`. `401` is a credentials error; Sendcast renews the token once and asks you to reconnect if that fails. `429` is temporary, and Sendcast waits for `Retry-After` or Twitch's `Ratelimit-Reset` time. `400`, `403` and `422` fail the target.

**Renewal.** Twitch's access tokens last a few hours. Sendcast renews them with `POST https://id.twitch.tv/oauth2/token` (`grant_type=refresh_token`) and saves the new tokens. `400 Invalid refresh token` (you changed your password or disconnected the app) is a credentials error, and the account shows "reconnect".

## Decisions taken from Postiz and siar

Read: Postiz `libraries/nestjs-libraries/src/integrations/social/twitch.provider.ts` (commit b4b7d80, read on 2026-12-06). siar has no Twitch provider (checked at commit b77f938 on 2026-12-06). Only behaviour was studied; no code was copied.

1. **The broadcaster sends to their own chat.** Postiz sets `broadcaster_id`, `sender_id` and `moderator_id` all to the connected user, so no bot account or moderator role is needed. Sendcast does the same.
2. **Announcements answer `204`.** Postiz makes up an id for them. Sendcast records `announcement:<target>` instead, so the id says what it is.
3. **`is_sent: false` is a failure.** Postiz marks such a message as an error. Sendcast fails the target with Twitch's drop reason.
4. **Scopes.** Postiz also asks for `user:read:chat`, which reading is not needed for. Sendcast asks only for the two scopes that send, as the spec requires.
5. **No 2-second pause.** Postiz waits 2 seconds before each message. Sendcast sends one message per target, so there is nothing to space out; Twitch's `429` and `Ratelimit-Reset` are honoured instead.
6. **PKCE.** Postiz uses the plain authorization code flow. Twitch documents PKCE, and a confidential app may also send its secret, so Sendcast uses both.

## Checked against Twitch's documentation

Checked on 2026-12-06.

| Fact | Page |
|---|---|
| `POST /helix/chat/messages`: `broadcaster_id`, `sender_id` (must match the token's user), `message` up to 500 characters; scope `user:write:chat`; answer `data[].message_id`, `is_sent`, `drop_reason.code` and `message`; `401`, `403`, `422` (message too large), `429` | https://dev.twitch.tv/docs/api/reference/#send-chat-message |
| `POST /helix/chat/announcements?broadcaster_id&moderator_id`: `message` up to 500 characters, `color` one of `blue`, `green`, `orange`, `purple`, `primary` (default); scope `moderator:manage:announcements`; `204 No Content`; one announcement every 2 seconds | https://dev.twitch.tv/docs/api/reference/#send-chat-announcement |
| `GET /helix/users` with a user token returns the token's user: `id`, `login`, `display_name`, `profile_image_url` | https://dev.twitch.tv/docs/api/reference/#get-users |
| PKCE authorization code flow at `id.twitch.tv/oauth2/authorize` and `/oauth2/token` (`code_challenge_method=S256`); a confidential app also sends `client_secret` | https://dev.twitch.tv/docs/authentication/getting-tokens-oauth/ |
| Refresh with `grant_type=refresh_token`; a bad token answers `400 Invalid refresh token`; refresh tokens of confidential apps do not expire | https://dev.twitch.tv/docs/authentication/refresh-tokens/ |
| Registering an app needs two-factor authentication; client secrets come from **New Secret** | https://dev.twitch.tv/docs/authentication/register-app/ |

The documentation did not confirm:

1. **The `Ratelimit-Reset` header** on the chat endpoints. The chat reference does not mention it; Sendcast reads it, as an epoch second, when `Retry-After` is absent.
2. **The category "Chat Bot"** in step 2. Any category works; the name comes from the developer console.
3. **The channel address** `https://www.twitch.tv/<login>`. It is the public channel page, not stated in the API reference.
