# DEV: publish articles to DEV or another Forem site

The DEV connector publishes a target as an article on DEV (`https://dev.to`) or on another site running Forem, the software behind DEV. You connect with an API key, and with the site's address if it is not DEV. The target's text is the article's markdown body, sent as it is. The title, tags, canonical address, series and draft are options.

## Before you start

1. DEV's API cannot upload images. A cover image must already be online (the `main_image` option takes its address), and images in the body are markdown links to addresses that are already online.
2. DEV allows at most 10 new articles in 30 seconds per key, and an article carries at most 4 tags.

## Set up

1. On DEV open **Settings → Extensions**, find **DEV Community API Keys**, enter a description such as `Sendcast` and choose **Generate API Key**. On another Forem site the same page is under its own settings.
2. Copy the key and in Sendcast open **Accounts → Connect → DEV** and enter it. Leave the Forem site address as `https://dev.to` unless you publish to another Forem site.

Before saving the account, Sendcast reads `GET /api/users/me` with the key. An empty address means `https://dev.to`; `https://` is added to a bare host, a trailing `/` is removed, and anything other than an `https` address is refused before any request. Plain `http` is accepted only for this machine (`localhost`, `127.0.0.1`, `::1`), because the API key goes with every request. An account saved earlier with a plain `http` address for another machine gets a credentials error and must be reconnected with its `https` address. A refused key is a credentials error whose hint says where to create one. An address that does not answer as a Forem API is refused.

From the command line, keep the key out of shell history:

```sh
cat > dev.json <<'JSON'
{"connector": "dev", "fields": {"api_key": "..."}}
JSON
chmod 600 dev.json
sendcast connect-account --input @dev.json
rm dev.json
```

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Body | The target's text, required, markdown sent unchanged; up to 1,000,000 characters | `body_markdown`; DEV documents no limit, the cap is Sendcast's |
| Title | Required (`title` option) | Sendcast's article rule; the article's `title` |
| Tags | At most 4 | "up to 4 tags" in the API reference |
| Media | None: images are addresses, not uploads | The API has no upload endpoint |
| Threads | Not taken | |

### Options

| Option | Meaning |
|---|---|
| `title` | Required |
| `tags` | Up to 4 tags. A leading `#` and spaces around a tag are removed, and empty tags dropped |
| `canonical_url` | The address where the article was first published, for search engines. An `http` or `https` address |
| `series` | The name of a series; articles with the same series name are linked together |
| `draft` | `true` saves the article as a draft (unpublished) instead of publishing it |
| `description` | A one-line description for previews and lists |
| `main_image` | The address of a cover image that is already online |

### What validation checks

1. The title is present.
2. At most 4 tags; five fail with the limit of four.
3. `canonical_url` and `main_image`, when given, are `http` or `https` addresses.

A body that starts with a front matter block (`---` on the first line) gets a warning, not an error. DEV reads that block, and its title, tags and other fields replace the target's options.

## How publishing works

1. Sendcast saves that the article is being created, then sends `POST /api/articles` with the `api-key` header and `Accept: application/vnd.forem.api-v1+json`. The body is `{"article": {...}}` with `title`, `body_markdown`, `published` (`false` for a draft), `tags` as a comma-separated string, and `canonical_url`, `series`, `description` and `main_image` when given.
2. The article's id and `url` are saved, and the target records the address.

A retry or a restart after step 2 sends nothing. If DEV refuses the article (for example 422 "Canonical url has already been taken"), no article exists, so a retry may send it again; the error carries DEV's own message. If the answer is lost after the request was sent, the outcome is unknown: the target needs attention and is not retried on its own, so the article is never created twice. A 401 is a credentials error; 429 and 5xx are temporary and honour `Retry-After`.

## Decisions taken from Postiz and siar

Read for behaviour only; no code was copied. Files read on 2026-12-05:

1. Postiz `libraries/nestjs-libraries/src/integrations/social/dev.to.provider.ts` and `libraries/nestjs-libraries/src/dtos/posts/providers-settings/dev.to.settings.dto.ts` (commit b4b7d80).
2. siar `rust/src/providers/blogs.rs` and `rust/src/meta/platforms.json` (commit b77f938).

What they settled:

1. **Login check.** Both check the key with `GET /api/users/me` and the `api-key` header. siar takes an optional Forem address defaulting to `https://dev.to`, as Sendcast does; Postiz is fixed to DEV.
2. **The article request.** Both send `POST /api/articles` with `{"article": {title, body_markdown, published, tags, canonical_url, main_image}}`. siar also sends `series` and sets `published` to false for a draft, as Sendcast does.
3. **Tag limit.** Postiz refuses more than 4 tags; siar keeps the first 4. Sendcast refuses five at validation instead of dropping one silently.
4. **Cover image.** Both send `main_image` as an address that is already online (siar requires the attached image to have a public address). Sendcast stores media on the instance, which DEV cannot fetch, so it takes the cover as an address option and declares no media.
5. **Odd case.** Postiz singles out "Canonical url has already been taken". Sendcast shows DEV's message and adds a hint for it.

## Checked against DEV's documentation

Checked on 2026-12-05.

| Fact | Page |
|---|---|
| The `api-key` header carries the user's key; the `accept` header must be `application/vnd.forem.api-v1+json`; the key is generated on the user's settings page | https://developers.forem.com/api |
| Create an article: `POST /api/articles` with an `article` object holding `title`, `body_markdown`, `published` (default `false`, a draft), `series`, `main_image`, `canonical_url`, `description`, `tags`, `organization_id`; 201, 401 and 422 answers | https://developers.forem.com/api/v1 |
| Tags: "A comma-separated list of tags (up to 4 tags)" | https://developers.forem.com/api/v1 |
| `GET /api/users/me` needs a valid `api-key` and answers 200 or 401 | https://developers.forem.com/api/v1 |
| Creating articles is limited to 10 requests per 30 seconds, with 429 "Too Many Requests" | https://developers.forem.com/api/v0 |
| `body_markdown` may hold a front matter block, which takes precedence over the same fields in the request | https://developers.forem.com/api/v0 |

Not confirmed by the documentation, and where the value came from:

1. **The answer's `id` and `url`.** The v1 page describes the 201 answer only as "An Article"; the article list shows `id` and `url`, and both references read them from the create answer.
2. **The fields of `/api/users/me`** (`id`, `username`, `name`, `profile_image`). The v1 page shows an empty sample; the field names come from both references.
3. **Where the key is created** ("Settings → Extensions → DEV Community API Keys"). The documentation says only "their settings page"; the location comes from siar's setup help.
4. **The 10-per-30-seconds limit for v1.** Stated on the v0 page; the v1 page states no limit.
5. **The error body** (`{"error": "...", "status": 422}`). Not described; Sendcast reads `error` when present and keeps the raw answer otherwise.
6. **A body length limit.** None documented; 1,000,000 characters is Sendcast's cap.

**Contradiction.** The v1 reference documents `tags` as a comma-separated string; the v0 reference and both references send an array of strings. Sendcast uses API v1 (its `accept` header) and follows the v1 documentation, sending a comma-separated string.
