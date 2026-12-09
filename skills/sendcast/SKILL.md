---
name: sendcast
description: Schedule and publish posts to social networks, chat channels, blogs and websites (LinkedIn, X, Mastodon, Bluesky, Telegram, WordPress and more) through a Sendcast instance with the `sendcast` command. Use when asked to post, schedule, draft, cross-post, reschedule or cancel social media posts or site articles, to attach images or video to them, to generate a cover image for a post, or to check why a post did not go out.
---

# Posting with Sendcast

Sendcast publishes one post to several accounts at a set time. You drive it with the `sendcast` command. Every command prints JSON on standard output and exits 0, or prints `{"errors": [...]}` on standard error and exits non-zero. Each error has a `code`, the `path` of the wrong input, a `message` and usually a `hint` with the command that fixes it. Read the hint before trying again.

## Before you start

The command talks to the instance named by `SENDCAST_URL`, with the API token from `SENDCAST_API_TOKEN` or the file `~/.config/sendcast/token` (mode 600). **Never pass a token as an argument and never print it**: the command refuses `--token` and `--api-token`.

When you are unsure about a command, ask the command itself:

```sh
sendcast tools
sendcast help schedule-post
```

`help` lists every input with its type, whether it is required, its allowed values and an example.

## The workflow

### 1. Find the accounts and groups

```sh
sendcast list-accounts
sendcast list-groups
```

Use account ids (`acc_…`) from `list-accounts`, and group names from `list-groups`. An account with `"state": "reconnect_required"` cannot publish; tell the person to reconnect it on the accounts screen.

What each platform accepts (text limit, media, threads, options) is in:

```sh
sendcast list-connectors
```

Some options take their values from the platform for each account: a board, a list, a subreddit, a community. `list-connectors` marks them with `x-choices`. List an account's values before using one:

```sh
sendcast list-option-values --account-id $ACCOUNT --option board
```

Use a `value` from the answer. A value that is not listed is refused at validation, unless the option is also marked `x-choices-open`: then the list only suggests values. When an option's values depend on another option (a subreddit's flairs), pass it: `--options '{"subreddit": "rust"}'`.

When the person connects an account on a platform where one login finds several accounts (Facebook Pages, YouTube channels, Tumblr blogs), the login waits up to 15 minutes for a choice. Ask the person which ones to keep, then:

```sh
sendcast list-pending-logins
sendcast pick-accounts --pending $PENDING --accounts $FOUND
```

`list-pending-logins` names each found account by `external_id` and name, without credentials. Only the picked accounts are saved.

### 2. Stage media (optional)

Files are uploaded first, then attached by id. A path is read on your machine and streamed to the instance; `--url` downloads from a web address instead.

```sh
sendcast stage-media --path ./cover.png --alt "The album cover: a red guitar on a white wall"
```

The answer has an `id` (`med_…`). Always give images alternative text that describes them.

To make an image instead, such as a cover for a site article, generate it with the instance's image provider (OpenAI, Google, or the codex or agy CLI on the instance's machine). See which one is ready first:

```sh
sendcast list-image-providers
sendcast generate-image --prompt "Flat illustration of paper planes over a teal sea, no text" --shape wide --alt "Paper planes over a teal sea"
```

It waits for the image (a CLI provider takes one to two minutes) and answers with the job; `media.id` is the stored image, used like a staged file. For a site article, also set it as the cover: `"options": {"cover": "<media id>"}` in its target. Only the prompt is sent to the provider, so write it from the post yourself. With codex, `--skill <name>` makes it follow one of its skills, listed under codex's `skills` (for example the person's own cover style); use one only when the person names it or it clearly fits. If no provider is ready (`no_image_provider`), tell the person to set one up in Settings > Image generation; do not ask for their key.

### 3. Validate

Check the post for every target before saving it. Nothing is created.

```sh
sendcast validate-post --text "New single out Friday" --accounts $ACCOUNT --media $MEDIA_ID
```

`"ok": true` means every target can be scheduled. Otherwise each problem's `path` names the target (`targets[acc_…]`) and the field. Each target also reports `counts`: the counted length and the limit of each part.

Long text is easier from a file: `--text @post.md`.

### 4. Schedule, publish now or save a draft

Times always carry a UTC offset. A time without one is refused, so you never schedule in the wrong time zone.

```sh
sendcast schedule-post --text "New single out Friday" --accounts $ACCOUNT --media $MEDIA_ID --at $AT
```

Post to a whole group with `--groups Music` instead of (or as well as) `--accounts`.

Different text for one account, options, or a thread go in `--targets`, a JSON list (or `@targets.json`):

```sh
sendcast validate-post --text "Shared text" --accounts $ACCOUNT --targets '[{"account": "'$ACCOUNT'", "parts": [{"text": "Part one"}, {"text": "Part two"}]}]'
```

To keep a post unfinished, save it as a draft; a draft is never published:

```sh
sendcast save-draft --text "Idea for next week" --accounts $ACCOUNT
```

`publish-now` publishes at once; use it only when the person asked for that.

### 5. Follow up

```sh
sendcast get-post --post-id $POST_ID
sendcast list-attention
sendcast reschedule-post --post-id $POST_ID --at $AT
sendcast cancel-post --post-id $POST_ID
```

A post's `summary.status` is one word for all its targets; each target has its own `state`. `published` targets have a `url`. A `failed` or `needs_attention` target has a `reason`. Retry a target with `sendcast retry-target --target-id tgt_…` only after the reason is dealt with. A `needs_attention` target might already be on the platform: check its `url` or the platform before retrying.

## Rules

1. Validate before you schedule, and fix every problem it reports.
2. Never schedule or publish without the person's go-ahead on the text, the accounts and the time.
3. Report each target's state honestly. A post is only fully published when `summary.fully_published` is true.
4. Never show, log or pass an API token.
