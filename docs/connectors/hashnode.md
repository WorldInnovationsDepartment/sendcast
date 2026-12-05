# Hashnode: publish articles to your Hashnode blog

The Hashnode connector publishes an article to one of your Hashnode publications (blogs) through Hashnode's GraphQL API. You connect with a personal access token and name the blog; the target's text is the article's markdown body, and the title, subtitle, tags and canonical address are options. An attached image becomes the cover.

## Before you start

1. Hashnode's API needs a Pro plan on the publication (since 2026-05-13): without it every request is refused, so Sendcast cannot connect or publish.
2. An attached image becomes the article's cover; images inside the article must already be online, written as markdown images with their address.

## Set up

1. On Hashnode open **Account settings → Developer** and choose **Generate new token**. Copy the token.
2. Note your blog's address (like `yourblog.hashnode.dev` or your own domain), or its publication id from the address of the blog's dashboard (`hashnode.com/<publication id>/dashboard`).
3. In Sendcast open **Accounts → Connect → Hashnode** and enter the token and the blog's address or id.

Before saving the account, Sendcast reads the token's user and that user's publications (the first 50), finds the one you named by its address or id, and reads that publication, which Hashnode only allows for Pro publications. If the blog is not one of yours, connecting fails, lists the publications it found and says where to find the id. If the publication has no Pro plan, connecting fails with Hashnode's own message. Each connected blog is its own account; connect again with another address for another blog.

The token is stored sealed with the account, never in its settings.

## What a post can carry

| Part | Rule | Source |
|---|---|---|
| Text | The article's markdown body, sent as is. Required. Up to 96 KB, because Hashnode refuses request bodies above 100 KB | Hashnode's limits page |
| `title` | Required | `PublishPostInput.title` is required |
| `subtitle` | Optional | `PublishPostInput.subtitle` |
| `tags` | A list of tag names or slugs, at most 15. Each becomes `{slug, name}`: "Web Development" is sent as slug `web-development` with that name | Hashnode's limits page; tags are matched by slug |
| `canonical_url` | Optional, a full `https://` address; sent as `originalArticleURL` | `PublishPostInput.originalArticleURL` |
| Cover | One attached image: JPEG, PNG, GIF or WebP, up to 8 MB. SVG is refused | Hashnode's image upload rules |

Hashnode's API has no list of all tags: tags are read only from articles. The composer therefore offers the tags of the blog's 20 most recent articles, most used first (`publication(id).posts(first: 20)` with each post's `tags`), and any other tag can be typed. Agents read the same suggestions with `sendcast list-option-values --account-id … --option tags`.

Video and PDF documents are not accepted. Threads are not: one target is one article.

## How publishing works

1. **Cover, when an image is attached.** `createImageUploadURL` returns an upload address, a CDN address and a key. Sendcast sends the image's bytes to the upload address with a `PUT`, read from disk in chunks, and saves the key and CDN address. Then `confirmImageUpload` checks the image; Sendcast saves that it was confirmed. A retry skips each finished step. If Hashnode refuses the image (too large, not an image), the target fails with that reason.
2. **Article.** Sendcast saves that it is publishing, then calls `publishPost` with the publication, title, markdown, subtitle, tags, `originalArticleURL` and the cover's CDN address as `coverImage`. When the answer arrives it saves the article's id and address; the target records the address.
3. **Restarts.** A retry after the article was saved returns it without publishing again. If the answer to `publishPost` was lost, the article may exist: the target goes to `needs_attention` instead of being retried, so check the blog before publishing again. An uploaded cover alone is not an article, so a target interrupted before step 2 is scheduled again.

Errors: Hashnode answers GraphQL errors with status 200 and a code. `UNAUTHENTICATED` is a credentials error (the account shows "reconnect"); `FORBIDDEN`, `NOT_FOUND` and `BAD_USER_INPUT` fail the target with Hashnode's message (a missing Pro plan says how to upgrade); `INTERNAL_SERVER_ERROR`, status 429 and 5xx are retried, waiting as long as `retry-after` asks. An unknown code is treated as an unknown outcome.

## Decisions taken from Postiz and siar

Read for behaviour only; no code was copied.

Files read:

1. Postiz `libraries/nestjs-libraries/src/integrations/social/hashnode.provider.ts`, `hashnode.tags.ts` and `libraries/nestjs-libraries/src/dtos/posts/providers-settings/hashnode.settings.dto.ts` (commit b4b7d80, read 2026-12-05).
2. siar `rust/src/providers/blogs.rs` (commit b77f938, read 2026-12-05).

What they settled:

1. **A token and a publication.** Both log in with a token alone and check it with the `me` query. siar also asks for the publication id at login and reads it; Postiz picks the publication per post from `me.publications(first: 50)`. Sendcast takes the publication at login, like siar, and finds it among `me.publications` like Postiz, so it can also say which blogs the token does have.
2. **Article fields.** Both send `title`, `contentMarkdown`, `subtitle`, `tags` as slugs and `originalArticleURL` through `publishPost`, and read back the post's `id` and `url`.
3. **Tags.** Postiz ships a fixed list of about 1,000 Hashnode tags with their slugs; siar makes a slug from the tag's name and sends the name too. Sendcast does what siar does, and suggests the tags of the blog's recent articles instead of a fixed list that goes stale.
4. **Errors arrive with status 200.** Both read the `errors` array; Postiz fails the post on any error, siar treats every error as permanent. Sendcast classifies them by code instead, so a refused token asks for a reconnect and a server error is retried.
5. **Cover.** Postiz sends a public address as `coverImage`; siar sends it as `coverImageOptions.coverImageURL` and needs the image to be publicly reachable. Sendcast's media are not public, so it uploads the image to Hashnode first (see below).

Where they contradict Hashnode's documentation, the connector follows the documentation:

1. **Endpoint.** siar calls `gql.hashnode.com`; Postiz and Hashnode's own API reference use `gql-beta.hashnode.com`, and `apidocs.hashnode.com` redirects there. Sendcast uses `gql-beta.hashnode.com`.
2. **Authorization header.** Both references send the bare token as `Authorization`; Hashnode's API reference sends `Authorization: Bearer <token>`. Sendcast sends `Bearer`.
3. **Cover field.** siar's `coverImageOptions` belongs to `createDraft`; `PublishPostInput` has `coverImage`, which Postiz uses. Sendcast uses `coverImage`.
4. **Tags required.** Postiz requires at least one tag; the schema makes `tags` optional, so Sendcast does too.

## Checked against Hashnode's documentation

Checked on 2026-12-05. Hashnode's API reference is now the `gql-skill` repository that Hashnode publishes (`apidocs.hashnode.com` redirects to the GraphQL endpoint itself).

| Fact | Page |
|---|---|
| Endpoint `https://gql-beta.hashnode.com`, `POST /`, `Authorization: Bearer <token>`; `me` and every mutation need a token | https://github.com/Hashnode/gql-skill/blob/main/skills/gql-api/SKILL.md |
| Every API request needs a Pro plan on the publication; the refusal is `FORBIDDEN` "Publication does not have an active Pro plan…" | https://hashnode.com/changelog/2026-05-13-graphql-api-paid-access and SKILL.md above |
| Error codes `UNAUTHENTICATED`, `FORBIDDEN`, `NOT_FOUND`, `BAD_USER_INPUT`, `INTERNAL_SERVER_ERROR`; request body up to 100 KB; images up to 8 MB; at most 15 tags | https://github.com/Hashnode/gql-skill/blob/main/skills/gql-api/references/errors-and-limits.md |
| Tags are readable only through posts and drafts (`Post.tags`, `Draft.tags`) and one at a time with `tag(slug)`; there is no query listing tags | https://github.com/Hashnode/gql-skill/blob/main/skills/gql-api/references/schema.graphql (checked 2026-12-06) |
| `PublishPostInput`: `publicationId`, `title`, `contentMarkdown` required; `subtitle`, `coverImage`, `tags` (`slug`, `name`), `originalArticleURL` optional; `publication(id, host)`; `me.publications(first)` | https://github.com/Hashnode/gql-skill/blob/main/skills/gql-api/references/schema.graphql |
| Image upload: `createImageUploadURL(contentType)` returns `presignedPut { url cdnUrl key }`; `PUT` the bytes with a matching `Content-Type`; `confirmImageUpload(key)` returns `ok` and `cdnUrl`; SVG is refused | https://github.com/Hashnode/gql-skill/blob/main/skills/gql-api/references/recipes.md and https://hashnode.com/changelog/2026-09-01-presigned-post-deprecated |

Not confirmed by the documentation, and where the declared value came from:

1. **Where to find the publication id.** The documentation does not say. That the dashboard's address is `hashnode.com/<publication id>/dashboard` comes from Hashnode's dashboard itself, not from a documented page.
2. **Where tokens are created.** Account settings → Developer is where Hashnode's settings show it; the API reference only says to use a personal access token.
3. **What a tag slug Hashnode does not know does.** Not stated; the connector sends the name with the slug, as siar does.
4. **Rate limits.** The limits page gives targets of 500 mutations a minute and says they are not enforced; the connector relies on 429 and `retry-after` if they ever are.
5. **The host of the image upload address.** Not stated; the connector uses whatever address `createImageUploadURL` returns and sends no token to it.
6. **Title and subtitle lengths.** Not documented, so the connector declares no limit and passes Hashnode's refusal on.
7. **Whether `me.publications` needs a Pro plan.** Not stated; the connector reads `publication` afterwards to check the plan either way.
