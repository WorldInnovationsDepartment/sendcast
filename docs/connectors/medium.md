# Medium: publish stories to your Medium profile or a publication

The Medium connector publishes a story to your Medium profile, or submits it to a publication you write for, through Medium's API. You connect with an integration token; the target's text is the story's markdown body, and the title, tags, canonical address, status and publication are options.

## Before you start

1. Medium no longer issues integration tokens to new users and accepts no new API integrations. Only someone who already holds an integration token can connect.
2. Medium no longer supports its API: it may stop working without notice.
3. Attachments are not sent. Images inside the story must already be online, written as markdown images with their address.
4. In a publication where you are a writer, not an editor, Medium only accepts drafts, which wait for an editor.

Tokens you already hold keep working and do not expire, but you can revoke them on Medium at any time.

## Set up

1. On Medium open **Settings → Security and apps → Integration tokens** and copy a token you already hold (or create one, if Medium still offers it to your account).
2. In Sendcast open **Accounts → Connect → Medium** and enter the token.

If the **Integration tokens** section is missing from your settings, your account cannot use the API and this connector cannot work for you.

Before saving the account, Sendcast reads your profile with the token (`GET /v1/me`). If Medium refuses the token, connecting fails, says that Medium no longer issues new integration tokens, and links here. The token is stored sealed with the account, never in its settings.

## What a post can carry

| Part | Rule | Source |
|---|---|---|
| Text | The story's markdown body. Required. Up to 100,000 characters (Medium documents no limit; this is the limit Postiz uses) | Postiz |
| `title` | Required, up to 100 characters. It is also written as the story's first heading, because Medium shows the content as sent | Medium ignores longer titles |
| `tags` | At most 3, each up to 25 characters | Medium uses only the first three and ignores longer tags |
| `canonical_url` | Optional, a full `https://` address; sent as `canonicalUrl` | API documentation |
| `status` | `public` (default), `draft` or `unlisted` | `publishStatus` |
| `publication` | Optional publication id. The story goes to the publication instead of your profile | `POST /publications/{id}/posts` |

When a publication is set and the account's token is available, validation reads the publication's contributors: it fails if you are neither an editor nor a writer there, and fails a non-draft status if you are a writer.

No media, documents or threads: one target is one story.

## How publishing works

1. Sendcast saves that it is publishing, then sends the story in one request: `POST /v1/users/{your id}/posts`, or `POST /v1/publications/{id}/posts` with a publication. The body has `title`, `contentFormat: markdown`, the content (title heading, then the text), `tags`, `canonicalUrl` and `publishStatus`.
2. When the answer arrives it saves the story's id and address, and the target records the address.
3. **Restarts.** A retry after the story was saved returns it without sending again. If the answer was lost, the story may exist: the target goes to `needs_attention` instead of being retried, so check your stories and drafts before publishing again.

Errors keep Medium's own message (`{"errors":[{"message", "code"}]}`). 401 is a credentials error, with the note about tokens; other 4xx fail the target; 429 and 5xx are retried, waiting as long as `retry-after` asks.

## Decisions taken from Postiz and siar

Read for behaviour only; no code was copied.

Files read:

1. Postiz `libraries/nestjs-libraries/src/integrations/social/medium.provider.ts` and `libraries/nestjs-libraries/src/dtos/posts/providers-settings/medium.settings.dto.ts` (commit b4b7d80, read 2026-12-05).
2. siar `rust/src/providers/blogs.rs` (commit b77f938, read 2026-12-05).

What they settled:

1. **Login.** Both take a token and read `GET /v1/me` for the id, name, username and picture.
2. **Story.** Both send `title`, `contentFormat: markdown`, the content, `tags`, `canonicalUrl` and `publishStatus`, to the user's or the publication's posts endpoint, and read `data.id` and `data.url`.
3. **Title in the content.** siar writes the title as the first heading of the content; Postiz does not. Medium's own example content starts with the title as a heading, so Sendcast does as siar does.
4. **Publications.** Postiz always sends a story to a publication as a draft; siar sends the requested status. Sendcast sends the requested status and checks the person's role during validation instead, since editors may publish directly.

Where they contradict Medium's documentation, the connector follows the documentation:

1. **Tag count.** Postiz allows 4 tags and siar 5; the documentation says only the first three are used. Sendcast allows 3 and says so, rather than letting Medium drop tags silently. (The change's spec mentions up to 5; the documentation decides.)
2. **Statuses.** Neither reference offers `unlisted`; the documentation does, so Sendcast offers it.

## Checked against Medium's documentation

Checked on 2026-12-05.

| Fact | Page |
|---|---|
| The API is no longer supported, and Medium allows no new integrations | https://github.com/Medium/medium-api-docs |
| Medium will not issue new integration tokens; existing tokens keep working | https://help.medium.com/hc/en-us/articles/213480228-API-Importing |
| Base `https://api.medium.com/v1`, `Authorization: Bearer <token>`; `GET /me` returns `id`, `username`, `name`, `url`, `imageUrl`; 401 for an invalid or revoked token | https://github.com/Medium/medium-api-docs |
| `POST /users/{authorId}/posts`: `title` (longer than 100 characters ignored), `contentFormat` `html` or `markdown`, `content`, `tags` (first three used, longer than 25 characters ignored), `canonicalUrl`, `publishStatus` `public`, `draft` or `unlisted` (default `public`) | https://github.com/Medium/medium-api-docs |
| `POST /publications/{publicationId}/posts`: editors may use any status, writers only drafts; `GET /publications/{id}/contributors` returns `userId` and `role` (`editor` or `writer`) | https://github.com/Medium/medium-api-docs |

Not confirmed by the documentation, and where the declared value came from:

1. **The text limit.** Not documented; 100,000 characters is what Postiz declares.
2. **The error body.** The documentation lists statuses (400, 401, 403) but no body; the `{"errors":[{"message","code"}]}` shape the connector reads is what Medium returns in practice, and the connector falls back to the raw answer.
3. **Rate limits.** Not documented; the connector relies on 429 and `retry-after`.
4. **Where tokens appear in settings.** The documentation names "Integration tokens" in the settings page; the menu path Security and apps is from Medium's current settings screen.
5. **Image upload.** The documentation describes `POST /images`; the connector does not use it yet, so attachments are refused rather than placed in the story.
