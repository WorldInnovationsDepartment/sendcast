# Discord: post to a channel through its webhook

The Discord connector publishes text, images and videos to one Discord channel through a webhook you create in that channel. It needs no Discord application, bot or review. In a forum or media channel, each post starts a new thread.

This connector is **not yet verified in Sendcast**: it is built from Discord's documentation and the reference implementations below, and passes its tests against a local stand-in, but nobody has recorded real posts with it yet.

## Before you start

1. You need the Manage Webhooks permission in the channel to create its webhook.
2. Anyone who has the webhook address can post to the channel; Sendcast stores it sealed, as a secret.
3. Each file may be up to 20 MiB unless the server's boost level allows more.

## Set up

1. In Discord, open the channel's settings (**Edit Channel**), then **Integrations → Webhooks → New Webhook**.
2. Give the webhook a name and picture; posts show them unless a target sets another display name.
3. Choose **Copy Webhook URL** and paste the address into Sendcast (**Accounts → Connect → Discord**).

The address looks like `https://discord.com/api/webhooks/<number>/<token>`. Sendcast accepts only addresses on `discord.com` (and `discordapp.com`, `ptb.discord.com`, `canary.discord.com`) of that shape, and sends every request to `https://discord.com/api/v10`, never to the host typed in. Before saving, it asks Discord for the webhook ("Get Webhook with Token") and saves the account with the webhook's name and channel. The address is stored sealed and is never shown again; error messages leave out request addresses, because they hold the webhook's token.

To connect another channel, create a webhook there and connect it as a second account.

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Text | 2,000 characters | Execute Webhook: `content`, "up to 2000 characters" |
| Attachments | Up to 10 images and videos, mixed freely | Sendcast's limit, from the spec (see below) |
| File size | 20 MiB per file, and at most 25 MiB for the whole message | Uploading Files: "The default limit is 20 MiB for all users"; Message: "The maximum request size when sending a message is 25 MiB" |
| Images | JPEG, PNG, GIF, WebP | Image Formatting |
| Video | MP4, MOV | Not stated by Discord (see below) |
| Alternative text | Up to 1,024 characters, sent as the attachment's `description` | Attachment object: "max 1024 characters" |
| Documents (PDF) | Attached like any file, beside images and video, within the same 10 attachments and 25 MiB per message | Webhook messages take any file as an attachment |
| Thread | No: one message per target | |
| Option `username` | The display name instead of the webhook's own name; up to 80 characters, not containing "discord" | Execute Webhook: `username`; Usernames and Nicknames ("discord" is refused) |
| Option `thread_name` | The title of the new thread in a forum or media channel; up to 100 characters | Execute Webhook: `thread_name`; Channel object: "1-100 characters" |

Mentions in the text (`@everyone`, `@here`, users, roles) are shown as written but notify nobody: Sendcast sends `allowed_mentions` with an empty `parse` list.

## How publishing works

1. **The message.** `POST https://discord.com/api/v10/webhooks/<id>/<token>?wait=true`, so Discord answers with the created message.
   1. Text alone goes as JSON: `content`, `allowed_mentions`, and `username` and `thread_name` when the target sets them.
   2. With attachments the request is `multipart/form-data`: a `payload_json` part with the same fields plus `attachments` (`id`, `filename`, `description`), and one `files[<n>]` part per file, streamed from disk.
2. **The address.** The target records `https://discord.com/channels/<server>/<channel>/<message>`. In a forum the message's channel is the new thread, so the address opens the thread.

There is one step that changes the channel. Sendcast saves `sending` just before the request and the message id and address right after the answer. A retry after success sends nothing.

1. **Deleted webhook.** Discord answers `404` (code 10015, Unknown Webhook), or `401` for a wrong token (code 50027). Sendcast reports a credentials error saying the account needs a new webhook, the target becomes `needs_attention`, and the account shows that it needs reconnecting. Discord asks clients not to use a webhook again after a `404`, and Sendcast does not.
2. **Forum without a title.** Discord answers `400` with code 220001; the error says to set the `thread_name` option. A title on a non-forum channel's webhook (code 220003) says to remove it.
3. **Rate limits.** A `429` is temporary, with Discord's `retry_after` (seconds, rounded up) or `Retry-After` header.
4. **Other refusals** (a file too large, code 40005) fail the target with Discord's message and code.
5. **A lost answer.** If the connection drops after the request left, the message may be in the channel. The target becomes `needs_attention` and nothing is sent again on its own.

## Decisions taken from Postiz and siar

Read: Postiz `libraries/nestjs-libraries/src/integrations/social/discord.provider.ts` (commit b4b7d80, read 2026-12-05) and siar `rust/src/providers/chat.rs` (commit b77f938, read 2026-12-05). Only behaviour was studied; no code was copied.

1. **Webhooks, not a bot.** Postiz posts through a bot installed on the server with its own OAuth application and picks a channel per post. siar posts through a channel webhook, which needs no application; Sendcast follows siar, as the spec asks.
2. **`wait=true`** so the answer carries the message id, as siar does.
3. **Attachments as `payload_json` plus `files[n]`, with `attachments` metadata** carrying the file name and description, as both projects do. Postiz writes a fixed "Picture n" description; siar and Sendcast send the person's alternative text.
4. **Mentions never notify** (`allowed_mentions.parse` empty), as siar does. Postiz converts its own mention markup and lets mentions notify.
5. **Error codes that need special handling** (10003, 40005, 50001, 50013 in Postiz) informed which codes Sendcast names; Sendcast also names 10015 and 220001, which only apply to webhooks.

## Checked against Discord's documentation

Checked on 2026-12-05.

| Fact | Page |
|---|---|
| Get Webhook with Token: `GET /webhooks/{id}/{token}`, no authentication, returns the webhook (`id`, `name`, `channel_id`, `guild_id`) | https://docs.discord.com/developers/resources/webhook |
| Execute Webhook: `POST /webhooks/{id}/{token}`, `wait`, `content` up to 2000 characters, `username`, `allowed_mentions`, `files[n]`, `payload_json`, `attachments`, `thread_name` ("requires the webhook channel to be a forum or media channel") | https://docs.discord.com/developers/resources/webhook |
| Uploading files: `files[n]` named parts, `payload_json`, the index `n` as the attachment id; "The default limit is 20 MiB for all users", per file | https://docs.discord.com/developers/reference |
| API base `https://discord.com/api/v{n}`; version 10 available | https://docs.discord.com/developers/reference |
| Image formats JPEG, PNG, WebP, GIF | https://docs.discord.com/developers/reference |
| Attachment `description` "max 1024 characters"; "The maximum request size when sending a message is 25 MiB"; no attachment count stated | https://docs.discord.com/developers/resources/message |
| Channel and thread names "1-100 characters", forum posts are threads | https://docs.discord.com/developers/resources/channel |
| Usernames "cannot contain" `discord` | https://docs.discord.com/developers/resources/user |
| `429` with `retry_after` (float seconds) and `Retry-After`; "If a webhook returns a 404 status you should not attempt to use it again" | https://docs.discord.com/developers/topics/rate-limits |
| Codes 10015 Unknown webhook, 50027 Invalid webhook token, 40005 Request entity too large, 220001 forum needs `thread_name` or `thread_id`, 220003 threads only in forum channels | https://docs.discord.com/developers/topics/opcodes-and-status-codes |

The documentation did not confirm:

1. **Ten attachments per message.** The webhook page states no file count. Ten is the spec's limit and Discord's long-standing limit in its clients; neither reference sets one.
2. **Video formats.** Discord accepts any file as an attachment; MP4 and MOV are what its clients play inline.
3. **The 80-character display name.** The user page limits usernames to 32 characters and the webhook page states no limit for `username`; 80 is the limit of a webhook's own name in Discord's clients. A longer name Discord refuses shows as its own error. The "discord" rule is the username rule applied to the display name.
4. **The 20 MiB default.** Older documentation said 10 MiB, and Postiz's error handling still mentions the size limit without a number. Sendcast follows the current page; a smaller limit on a server shows as Discord's own refusal (code 40005).
