# Telegram: post to a channel or group with your bot

The Telegram connector publishes text, photos and videos to a Telegram channel or group through a bot you create with @BotFather. Each Sendcast instance uses its owner's own bot. Telegram's Bot API needs no developer app, review or payment.

This connector is **not yet verified in Sendcast**: it is built from Telegram's documentation and the reference implementations below, and passes its tests against a local stand-in, but nobody has recorded real posts with it yet.

## Before you start

1. The bot must be an admin of the channel with the right to post messages (or a member of the group), or Sendcast refuses to connect.
2. Files are uploaded through the Bot API: photos up to 10 MB, videos up to 50 MB.
3. With photos or videos the text is a caption, which Telegram limits to 1,024 characters; text alone may have 4,096.

## Set up

1. In Telegram, open @BotFather, send `/newbot`, choose a name and a username, and copy the bot token it gives you.
2. Add the bot to your channel or group as an admin, with the right to post messages.
   1. In a channel: **Channel info → Administrators → Add Admin**, find the bot by its username, and keep **Post Messages** on.
   2. In a group, adding the bot as a member is enough unless the group stops members from sending messages.
3. Enter the bot token and the chat in Sendcast (**Accounts → Connect → Telegram**).
   1. A public channel or group: its name, as `@name` or `https://t.me/name`.
   2. A private one: its numeric id, such as `-1001234567890`. One way to find it is to forward a message from the chat to a bot such as @userinfobot.

Before saving, Sendcast asks Telegram who the bot is (`getMe`), whether it can see the chat (`getChat`), and what the bot may do there (`getChatMember`). It refuses to connect when the bot is not in the chat, or is a channel admin without the right to post, and says to add the bot as an admin. The account is saved with the chat's title. The token is stored sealed and is never shown again or written to logs; error messages leave out request addresses, because Telegram puts the token in them.

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Text alone | 4,096 characters | `sendMessage`: "1-4096 characters after entities parsing" |
| Text with photos or videos | 1,024 characters, as the caption; refused at validation with the limit and the actual length | `sendPhoto`, `sendVideo`, `InputMedia*`: "0-1024 characters after entities parsing" |
| Photos and videos | 1 to 10 per post, mixed freely, sent as one album when there are two or more | `sendMediaGroup`: "must include 2-10 items" |
| Photo | JPEG, PNG or WebP, up to 10 MB; width plus height at most 10,000, ratio at most 20 | `sendPhoto`; "Sending files" (10 MB for photos) |
| Video | MP4, up to 50 MB | "Sending files" (50 MB for other files); `sendVideo` ("Telegram clients support MPEG4 videos") |
| Documents (PDF) | One PDF per post, up to 50 MB, with the text as its caption; not together with photos or videos | `sendDocument`; "Sending files" (50 MB for other files); albums mix documents only with documents |
| Thread | No: one message (or album) per target | |
| Options | `silent`: send without a notification sound (`disable_notification`) | `sendMessage` and the send methods |

Text is sent as plain text, without a parse mode, so `*`, `_` and `<` show as typed. Sendcast counts length in UTF-16 code units, as Telegram does; most text counts one per character, and emoji outside the basic plane count two.

## How publishing works

1. **Text alone.** `POST /bot<token>/sendMessage` with `chat_id` and `text`.
2. **One photo, video or PDF.** `POST /bot<token>/sendPhoto`, `sendVideo` or `sendDocument` as `multipart/form-data`, the file streamed from disk, the text as `caption`.
3. **Two to ten files.** `POST /bot<token>/sendMediaGroup` as `multipart/form-data`. The `media` field lists each file as `{"type": "photo" | "video", "media": "attach://file<n>"}`, with the text as the first item's caption; each file is a part named `file<n>`, streamed from disk. Telegram answers with every message of the album; the first one stands for the target.

There is one step that changes the chat, so progress is simple. Sendcast saves `sending` just before the request and the message id and address right after the answer. A retry after success sends nothing.

1. **Address.** In a public chat the target records `https://t.me/<name>/<message id>`. In a private supergroup or channel it records `https://t.me/c/<id>/<message id>`, which opens for the chat's members. A small private group has no message address.
2. **Refusals.** Telegram answers `{"ok": false, "error_code", "description"}`, and the error carries Telegram's description.
   1. `429`: temporary, with Telegram's `parameters.retry_after`.
   2. `401`: the token no longer works. `403` or "chat not found": the bot was removed from the chat, which needs fixing. A group that became a supergroup (`migrate_to_chat_id`) needs reconnecting with its new id. All of these are credentials errors, so the account shows that it needs attention.
   3. Other `400` answers (for example a caption Telegram refuses) fail the target with Telegram's reason.
3. **A lost answer.** If the connection drops after the request left, the message may be in the chat. The target becomes `needs_attention` and nothing is sent again on its own.

## Decisions taken from Postiz and siar

Read: Postiz `libraries/nestjs-libraries/src/integrations/social/telegram.provider.ts` (commit b4b7d80, read 2026-12-05) and siar `rust/src/providers/chat.rs` (commit b77f938, read 2026-12-05). Only behaviour was studied; no code was copied.

1. **One file uses `sendPhoto`/`sendVideo`, several use `sendMediaGroup`** with the caption on the first item, as both projects do.
2. **Connecting with a token and a chat id, checked with `getChat`**, follows siar. Postiz instead pairs a chat by having the person send `/connect <code>` to a shared Postiz bot; a self-hosted instance has no shared bot, so Sendcast does not.
3. **The bot's right to post is checked before saving.** Postiz checks admin status with `getChatMember` (for deleting its pairing message); siar checks nothing beyond `getChat`. Sendcast checks `getChatMember` so the spec's "bot cannot post" case fails at connect, not at the first post.
4. **Private chat addresses use `t.me/c/<id without -100>/<message id>`**, as both projects do.
5. **A caption longer than 1,024 is refused at validation.** siar instead sends the media without a caption and the text as a second message, and Postiz sends the long caption and lets Telegram refuse it. The spec asks for a validation error.
6. **Albums of more than ten files are refused**, not split into several albums as Postiz does, so a target is always one message.
7. **Plain text, no parse mode.** Postiz converts its editor's HTML to Telegram HTML and siar passes a `parse_mode` option. Sendcast's composer writes plain text.

## Checked against Telegram's documentation

Checked on 2026-12-05 against the Bot API page, https://core.telegram.org/bots/api (Bot API 10.5, November 22, 2026).

| Fact | Section |
|---|---|
| Requests as `https://api.telegram.org/bot<token>/<method>`; answers carry `ok`, `description`, `error_code` and `parameters` (`retry_after`, `migrate_to_chat_id`) | Making requests; ResponseParameters |
| `getMe` (returns `BotFullInfo` since 10.5), `getChat` (returns `ChatFullInfo` with `id`, `type`, `title`, `username`) | getMe; getChat; ChatFullInfo |
| `getChatMember` is "only guaranteed to work for other users if the bot is an administrator"; statuses `creator`, `administrator`, `member`, `restricted`, `left`, `kicked`; `can_post_messages` "for channels only" | getChatMember; ChatMember* |
| `chat_id` takes a numeric id or `@username` | sendMessage |
| Text 1-4096 characters; captions 0-1024 characters | sendMessage; sendPhoto; sendVideo; InputMediaPhoto |
| Albums of 2-10 items, returning an array of messages; photos and videos may be mixed, documents and audio only with their own kind | sendMediaGroup |
| `attach://<file_attach_name>` for files in a multipart request | InputFile; Sending files |
| Photos up to 10 MB, other files up to 50 MB by multipart; photo width plus height at most 10,000, ratio at most 20 | Sending files; sendPhoto |
| `disable_notification` | sendMessage, sendPhoto, sendVideo, sendMediaGroup |

The documentation did not confirm:

1. **Counting in UTF-16 code units.** The page says "characters". Telegram's message entities use UTF-16 offsets, siar counts captions in UTF-16, and Sendcast does the same.
2. **Photo formats.** The page does not list them. Sendcast takes JPEG, PNG and WebP; Postiz sends every `image/*` file through `sendPhoto` in production. GIFs are left out because an album cannot carry an animation (`InputMediaAnimation` is not among `sendMediaGroup`'s types).
3. **Whether 10 MB and 50 MB are decimal or binary megabytes.** Sendcast uses the smaller, decimal values (10,000,000 and 50,000,000 bytes).
4. **HTTP status codes of refusals** (401 for a bad token, 403 for a removed bot). The page documents `error_code` only as "subject to change"; Sendcast reads `error_code` and falls back to the HTTP status.
