# Slack: post to a channel with your app's bot

The Slack connector publishes messages with images and videos to one Slack channel through the bot of a Slack app you create in your workspace. Each Sendcast instance uses its owner's own app and bot token.

This connector is **not yet verified in Sendcast**: it is built from Slack's documentation and the reference implementations below, and passes its tests against a local stand-in, but nobody has recorded real posts with it yet.

## Before you start

1. You need permission to install apps in the Slack workspace, or a workspace admin who approves your app.
2. The bot must be invited to the channel before you connect it, or Sendcast refuses to connect.
3. The workspace's own file rules apply: an admin may have turned off file uploads or limited their size.

## Set up

1. Create a Slack app at https://api.slack.com/apps (**Create New App → From scratch**) in your workspace.
2. Under **OAuth & Permissions**, add the bot token scopes `chat:write`, `files:write`, `files:read`, `channels:read` and `groups:read`.
   1. `chat:write` posts messages and `files:write` uploads and shares files.
   2. `files:read` finds the message the shared files belong to.
   3. `channels:read` and `groups:read` let Sendcast check the bot is in a public or private channel.
3. Install the app to the workspace and copy the **Bot User OAuth Token** (`xoxb-…`).
4. In the channel, type `/invite @your-app` to add the bot, and copy the channel id from the channel's details (at the bottom of **About**, like `C0123456789`).
5. Enter the bot token and the channel id in Sendcast (**Accounts → Connect → Slack**).

Before saving, Sendcast calls `auth.test` to check the token and `conversations.info` to check the channel. It refuses to connect when the bot is not in the channel (or cannot see a private channel it was not invited to) and says to invite it, and when the channel is archived. When Slack reports the token's scopes, a token without `chat:write` and `files:write` is refused too. The account is saved as "<workspace> #<channel>". The token is stored sealed and is never shown again.

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Text | 4,000 characters | `chat.postMessage`: limit text "to 4,000 characters"; longer text is truncated at 40,000 |
| Files | Up to 10 images, videos and PDFs, mixed freely, shared as one message | Sendcast's limit, from the spec (see below) |
| Images | JPEG, PNG, GIF, WebP, up to 1 GB | Slack takes any file; see below |
| Video | MP4, MOV, up to 1 GB | Slack takes any file; see below |
| Alternative text | Up to 1,000 characters per file, sent as `alt_txt` | `files.getUploadURLExternal`: `alt_txt_too_large` |
| Documents (PDF) | Shared like any file, beside images and video, within the same 10 files | Slack takes any file through the external upload |
| Thread | No: one message per target | |
| Options | None | |

Text is sent as Slack's `text`, so Slack's own formatting (`*bold*`, links in `<…>`) applies as typed.

## How publishing works

**Text alone.**

1. `POST https://slack.com/api/chat.postMessage` with `channel` and `text`. Sendcast saves `sending` just before and the message's `ts` right after.
2. `GET chat.getPermalink?channel=…&message_ts=…`; the target records the permalink. This step changes nothing in the channel, so a retry after step 1 only repeats this lookup.

**With files** (the external upload flow):

1. For each file, `POST files.getUploadURLExternal` with `filename`, `length` and `alt_txt` returns an `upload_url` and a `file_id`.
2. The file's bytes go to `upload_url` as one `POST` with `application/octet-stream`, streamed from disk with a known length. The bot token is never sent there. The file id is saved after each upload. Uploaded files stay private until shared, so an interrupted upload is safe to repeat: a retry uploads the files not yet saved.
3. One `POST files.completeUploadExternal` with every file (`id`, `title`), `channel_id` and the text as `initial_comment` shares them as one message. Sendcast saves `sending` just before and `shared` right after.
4. Slack shares files in the background, and its answer may not yet say where the message is. When the answer has no share, the target becomes `processing`. Sendcast then asks `files.info` for the first file every 3 seconds until its `shares` name the message's `ts` in the channel, and records the message's permalink from `chat.getPermalink`. After 10 tries it records the file's own permalink instead, so a published message is never reported as failed.

**Errors.** Slack answers most refusals with HTTP 200 and `{"ok": false, "error": "…"}`; the error carries Slack's code.

1. **Rate limits.** HTTP `429` (`ratelimited`) is temporary, with the wait from Slack's `Retry-After` header.
2. **Credentials.** `invalid_auth`, `not_authed`, `token_revoked`, `token_expired` and `account_inactive` are credentials errors: the account needs reconnecting.
3. **Channel.** `not_in_channel` and `channel_not_found` say to invite the bot. `is_archived` says the channel is archived. `missing_scope` names the scope Slack says is needed.
4. **Slack's own failures.** `internal_error` and `service_unavailable` are temporary. `fatal_error` and `request_timeout` may have done part of the work, so they are treated as unknown.
5. **A lost answer.** If the connection drops after the message or the share was requested, the message may be in the channel. The target becomes `needs_attention` and nothing is sent again on its own.

## Decisions taken from Postiz and siar

Read: Postiz `libraries/nestjs-libraries/src/integrations/social/slack.provider.ts` (commit b4b7d80, read 2026-12-05) and siar `rust/src/providers/chat.rs` (commit b77f938, read 2026-12-05). Only behaviour was studied; no code was copied.

1. **A bot token and a channel id, checked with `auth.test` and `conversations.info`**, as siar does. Postiz uses a shared Slack app with a browser login and picks the channel per post; a self-hosted instance has no shared app.
2. **Files through the external upload flow**, as siar does: `getUploadURLExternal`, the bytes to the upload address, one `completeUploadExternal` with the text as `initial_comment`. Postiz instead posts image blocks pointing at public file addresses, which cannot carry video and needs Sendcast's files to be public; the spec asks for the upload flow.
3. **The permalink is the message's, not the file's.** siar records the first file's permalink. The spec asks for the message's permalink, so Sendcast finds the message through the file's `shares`, and falls back to the file's permalink only when Slack never says.
4. **Every answer is checked for `ok`.** Postiz notes that Slack answers `200` with `ok: false`, and classifies `invalid_auth`, `token_revoked`, `token_expired` and `account_inactive` as needing reconnection and `ratelimited` as a retry; Sendcast does the same.
5. **The bot does not join the channel by itself.** Postiz calls `conversations.join` before each post (scope `channels:join`). Sendcast asks the person to invite the bot, which also works for private channels, and checks it at connect, as the spec asks.

## Checked against Slack's documentation

Checked on 2026-12-05.

| Fact | Page |
|---|---|
| The external upload flow: `files.getUploadURLExternal` (`filename`, `length`), raw bytes `POST`ed to `upload_url`, `files.completeUploadExternal` (`files` with `id` and `title`, `channel_id`, `initial_comment`) | https://docs.slack.dev/messaging/working-with-files |
| `files.getUploadURLExternal`: scope `files:write`, `alt_txt` optional, `alt_txt_too_large` over 1,000 characters, `file_upload_size_restricted` | https://docs.slack.dev/reference/methods/files.getUploadURLExternal |
| `files.completeUploadExternal`: scope `files:write`; "If not specified the file will be private"; example answer `{"ok": true, "files": [{"id", "title"}]}` without shares; errors include `not_in_channel`, `channel_not_found`, `ratelimited`, `fatal_error` | https://docs.slack.dev/reference/methods/files.completeUploadExternal |
| The shared file's `shares.public[<channel>][0].ts` is the message's timestamp; file objects carry `permalink` | https://docs.slack.dev/messaging/working-with-files |
| `chat.postMessage`: scope `chat:write`, limit text to 4,000 characters, truncation at 40,000, answer `ts` and `channel`, errors `not_in_channel`, `channel_not_found`, `is_archived` | https://docs.slack.dev/reference/methods/chat.postMessage |
| `chat.getPermalink`: `GET`, `channel` and `message_ts`, answer `permalink` | https://docs.slack.dev/reference/methods/chat.getPermalink |
| `conversations.info`: scopes `channels:read`, `groups:read`; `channel_not_found`; conversation fields `is_member`, `is_archived`, `name` | https://docs.slack.dev/reference/methods/conversations.info, https://docs.slack.dev/reference/objects/conversation-object |
| `auth.test`: no scope needed; answer `team`, `team_id`, `user_id`, `bot_id`; errors `invalid_auth`, `not_authed`, `token_revoked`, `token_expired`, `account_inactive` | https://docs.slack.dev/reference/methods/auth.test |
| Rate limits: HTTP `429` with `Retry-After` in seconds | https://docs.slack.dev/apis/web-api/rate-limits |

The documentation did not confirm:

1. **Ten files per message.** `files.completeUploadExternal` states no maximum. Ten is the spec's limit and the number Slack's own clients allow in one message.
2. **The 1 GB file size.** No method page states a limit; 1 GB is the limit in Slack's help center. A workspace limit shows as Slack's `file_upload_size_restricted`.
3. **The `x-oauth-scopes` header.** None of the pages mentions it. Slack sends it on Web API answers today; Sendcast reads it at connect when present and skips the scope check when absent.
4. **When the share appears.** The documentation does not say whether `completeUploadExternal` waits for the share. Its example answer has no `shares`, so Sendcast reads them from `files.info` (scope `files:read`), and polls.
5. **`files.info`'s scope and fields** were not fetched for this check; they follow the file object shown on the working-with-files page.

## First real posts

Published from the author's instance (Sendcast 0.2.0, aarch64 Linux) to a channel of the author's company workspace, with a bot token and the channel id.

| Date | Post | Result |
|---|---|---|
| 2026-12-08 | Text message, no files | Published on the first attempt; Sendcast stored the message's `ts` and its permalink from `chat.getPermalink`. The workspace is private, so the link is not public |

Files (`files.getUploadURLExternal` and `files.completeUploadExternal`) were not part of this post and are not yet checked against a real workspace.
