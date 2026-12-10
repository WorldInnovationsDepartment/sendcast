# git-site: publish an article to a static site on GitHub

The git-site connector publishes an article by committing a markdown file, with its images and video, to the site's GitHub repository. Everything goes into one commit on the branch the site builds from, and the site's own build (GitHub Pages, Netlify, Cloudflare Pages, a workflow) publishes it. Sendcast does not wait for that build. The target becomes `published` when GitHub accepts the commit, and records the commit and the address the article will have.

## Before you start

1. The site's repository must be on GitHub, and you need a fine-grained personal access token that can write its contents. Other git hosts are not supported.
2. Sendcast commits the article and does not wait for the site's own build. A target is `published` when GitHub accepts the commit; a failing site build does not show in Sendcast.

## Set up the token

1. On GitHub open **Settings → Developer settings → Personal access tokens → Fine-grained tokens** and choose **Generate new token**.
2. **Repository access:** choose **Only select repositories** and pick the site's repository.
3. **Repository permissions:** set **Contents** to **Read and write**. **Metadata** becomes Read-only by itself. Add nothing else.
4. Pick an expiry you will remember, generate the token, and in Sendcast open **Accounts → Connect → Site**. Enter the repository (`owner/name` or its address), the branch (default `main`), the token and the site's address (for example `https://danylovorvul.com`).
5. After connecting, open the account's **Settings** to match the site's layout (below) and use **Test connection** to see where a sample article would go.

When the token expires, the account shows `reconnect required`.

Before saving the account, Sendcast checks that the token can read the repository and the branch, then stores an empty blob to prove it can write. A blob that no commit refers to never appears on the site. If the token can only read, the account is not saved and the error names the missing permission.

From the command line, put the fields in a file readable only by you, so the token never appears in shell history:

```sh
cat > site.json <<'JSON'
{"connector": "git_site", "fields": {"repository": "owner/site", "branch": "main", "token": "github_pat_...", "site_address": "https://example.com"}}
JSON
chmod 600 site.json
sendcast connect-account --input @site.json
rm site.json
```

## The layout

Each site account has its own layout, edited on the account's **Settings** screen or with `sendcast update-account-settings`. **Test connection** checks the token again and lists the exact paths a sample article named "Hello World", with an image `cover.webp` and a video `demo.mp4`, would get.

| Setting | Default | Placeholders |
|---|---|---|
| Article path | `content/blog/{slug}.md` | `{slug}` `{year}` `{month}` `{day}` |
| Image path | `static/images/{slug}-{name}` | `{slug}` `{name}` `{stem}` `{ext}` `{year}` `{month}` `{day}` |
| Video path | `static/video/{slug}-{name}` | same as the image path |
| Public media prefix | `/static/` | none |
| Header template | see below | `{title}` `{slug}` `{date}` `{tags}` `{description}` `{cover}` `{cover_alt}` |
| Commit message | `Publish "{title}"` | `{title}` `{slug}` |
| Article address | `<site address>/blog/{slug}/` | `{slug}` `{year}` `{month}` `{day}` |
| Size limit per file | 25 MB | at most 100 MB |

Rules:

1. A layout that uses an unknown placeholder is refused, and the error names it. So is an article path without `{slug}`, a media path without `{name}` or `{stem}`, a path with `..` or a leading `/`, or a size limit above 100 MB.
2. `{name}` is the file name as staged (spaces and unusual characters become hyphens). `{stem}` is the name without its extension, and `{ext}` is the extension.
3. **Public media prefix:** a media file is served at the prefix followed by its path without the first folder. With the defaults, `static/images/hello-cover.webp` is served at `/static/images/hello-cover.webp`. For a Hugo or Astro site that serves `static/` or `public/` at the root, set the prefix to `/`.
4. **Header template:** write the placeholders without quotes. Each value goes through a YAML encoder, so a title with quotation marks or a colon still gives a valid header. A line whose placeholder has no value (no description, no cover) is left out.
5. Changing one setting through the API keeps the others.

The default header:

```yaml
---
title: {title}
date: {date}
tags: {tags}
description: {description}
cover_image: {cover}
cover_alt: {cover_alt}
---
```

## What a post can carry

A site post is an article: the target's text is its markdown body, with the options below and any images and video attached. Each file may be up to the account's size limit (25 MB by default, at most 100 MB, GitHub's limit for one file).

### Article fields

A site target takes these options; in the composer they appear under **Options** on the site's card.

| Option | Meaning |
|---|---|
| `title` | Required |
| `slug` | Made from the title when left out: "Technically My Father" gives `technically-my-father` |
| `description` | One sentence for the header |
| `tags` | A list |
| `cover` | The attached image to use as the cover: its media id or file name. In the composer, **Use as cover** fills it |
| `cover_alt` | The cover's alternative text. Defaults to the image's own alternative text |
| `date` | `YYYY-MM-DD`. Defaults to the publish day in the instance's time zone |
| `update` | `true` replaces an existing article at the same path |

The target's text is written after the header unchanged, as markdown. In the composer, **Insert** on a site card puts an attached file into the article's own text: a markdown image for an image, a `<video>` element for a video. Each points at the address the file will have on the site. Inserting gives the site its own text, so the other accounts keep the shared text. An attached file that is neither the cover nor already in the text is added after the text, in the order it was attached, so nothing is committed without being shown.

### What validation checks

1. The title is present and the slug is usable.
2. Every attached file is within the site's size limit. The error gives the file's size and the limit.
3. No file exists yet at the article's path. If one does, validation fails and suggests changing the slug or setting `update`. The same check runs again just before the commit.
4. The cover, if given, is one of the attached images.

## How publishing works

1. Each file is sent as a blob. Images and video are encoded to base64 while they are read in chunks, so a video never sits in memory. The id of each blob is saved as soon as GitHub returns it, so a retry does not send the file again.
2. Sendcast reads the branch head, creates a tree on top of the head's tree with the article and its files, and creates a commit with the head as its only parent.
3. It moves the branch to the new commit with `force: false`. If GitHub refuses because the branch moved in the meantime, Sendcast reads the new head and builds the tree and commit again on top of it, up to five times. It never forces the branch, so someone else's commit is never overwritten.
4. If the answer to the move was lost (a crash or a network error), the retry finds the article at the head with the same content and records it as published, without a second commit.

GitHub's rate limit (403 or 429 with `x-ratelimit-remaining: 0`) is treated as temporary, and Sendcast waits until the limit resets.

## The author's site as the worked layout

`danylovorvul.com` (repository `WorldInnovationsDepartment/danylovorvul.com`, branch `main`, built by its own `build.py`) uses the defaults, plus a `template: post` line:

```yaml
---
title: {title}
date: {date}
tags: {tags}
description: {description}
template: post
cover_image: {cover}
cover_alt: {cover_alt}
---
```

| Setting | Value |
|---|---|
| Article path | `content/blog/{slug}.md` |
| Image path | `static/images/{slug}-{name}` |
| Video path | `static/video/{slug}-{name}` |
| Public media prefix | `/static/` |
| Article address | `https://danylovorvul.com/blog/{slug}/` |

An article "Mind the Mug" with `cover.webp` and `launch.mp4` becomes `content/blog/mind-the-mug.md`, `static/images/mind-the-mug-cover.webp` and `static/video/mind-the-mug-launch.mp4`. The video is inserted as `<video controls playsinline preload="metadata" src="/static/video/mind-the-mug-launch.mp4"></video>`, matching how the site's existing articles embed video. The site's videos are 3 to 7 MB, well inside the 25 MB default.

## Decisions taken from Postiz and siar

None. Neither Postiz nor siar publishes to a git-hosted site, so there was nothing to read for this connector. Its behaviour comes from GitHub's documentation alone.

## Checked against GitHub's documentation

Checked on 2026-12-05. The pages showed no last-updated date.

| Fact | Page |
|---|---|
| Fine-grained tokens: one repository, Contents read and write, Metadata read | https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/managing-your-personal-access-tokens and https://docs.github.com/en/rest/authentication/permissions-required-for-fine-grained-personal-access-tokens |
| Create a blob: `content` and `encoding` (`utf-8` or `base64`), answers with `sha` | https://docs.github.com/en/rest/git/blobs |
| Create a tree: `base_tree`, entries with `path`, `mode` `100644`, `type` `blob`, `sha` | https://docs.github.com/en/rest/git/trees |
| Create a commit: `message`, `tree`, `parents` | https://docs.github.com/en/rest/git/commits |
| Read and update a reference: `GET git/ref/heads/{branch}`, `PATCH git/refs/heads/{branch}` with `sha` and `force` | https://docs.github.com/en/rest/git/refs |
| Read a file's blob id: `GET contents/{path}?ref=`, 404 when missing | https://docs.github.com/en/rest/repos/contents |
| Read a repository | https://docs.github.com/en/rest/repos/repos#get-a-repository |
| A file above 50 MiB gets a warning; above 100 MiB it is blocked | https://docs.github.com/en/repositories/working-with-files/managing-large-files/about-large-files-on-github |
| `X-GitHub-Api-Version: 2026-03-10`, `Accept: application/vnd.github+json`, a `User-Agent` is required | https://docs.github.com/en/rest/about-the-rest-api/api-versions and https://docs.github.com/en/rest/using-the-rest-api/getting-started-with-the-rest-api |
| 5,000 requests an hour for a token; secondary limits on content creation (80 a minute, 500 an hour); `x-ratelimit-*` headers | https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api |

The status GitHub returns when a branch update is not a fast-forward is not stated on the refs page. The connector treats both 409 and 422 from the move as "the branch moved" and rebuilds, which is safe because it never forces.

## First real posts

Recorded for task 12.6 of the first change.

Published from the author's instance on a Raspberry Pi (aarch64, Debian 13, Sendcast 78381f0) to the `main` branch of the site's repository.

| Date | Post | Result |
|---|---|---|
| 2026-12-06 | Article with a cover image and a video | Published: https://danylovorvul.com/blog/meet-sendcast/ (commit 0951f7d in WorldInnovationsDepartment/danylovorvul.com) |

The token login and the commit through the Git Data API worked as described above: one commit added the article, its cover and its video.
