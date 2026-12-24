---
name: sendcast
description: Schedule and publish posts to social networks, chat channels, blogs and websites (LinkedIn, X, Mastodon, Bluesky, Telegram, WordPress and more) through a Sendcast instance with the `sendcast` command. Use when asked to post, schedule, draft, cross-post, reschedule or cancel social media posts or site articles, to attach images or video to them, to check why a post did not go out, or to see how posts performed (views, reactions, comments, followers).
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

What a platform accepts (text limit, media, threads, options) is in its connector, named in `list-accounts`:

```sh
sendcast get-connector --connector $CONNECTOR
```

`list-connectors` prints all of them, which is long; use it only to compare platforms.

Some options take their values from the platform for each account: a board, a list, a subreddit, a community. `get-connector` marks them with `x-choices`. List an account's values before using one:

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

Through the HTTP MCP server, `stage-media` reads a path on the instance's machine, not yours. For a local file, call `create-upload-link` (with `alt` for an image) and run the `command` it returns with your file's path in place of `<file>`. It prints the stored media; use its `id`. For several files, ask for one link with `files` set to their number and run the command once per file.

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

### 5. Find and change scheduled posts

```sh
sendcast list-queue --search "single" --limit 20
sendcast edit-posts --dry-run --edits '[{"post_id": "'$POST_ID'", "shift_minutes": 60}]'
sendcast edit-posts --edits '[{"post_id": "'$POST_ID'", "shift_minutes": 60, "text": "New single out this Friday"}]'
```

`list-queue` gives short rows, soonest first; `next_offset` leads to the next page. Prefer it to `list-posts`, which returns whole posts and is too long for a full queue.

`edit-posts` changes only what you give, so never send a whole post again to change one thing. An entry takes `at` or `shift_minutes`, `text`, `media`, `swap_media` (`[{"from": "med_old", "to": "med_new"}]`) and `targets` (`[{"account": "acc_…", "options": {"title": "…"}}]`, also `text`, `parts` and `comment`). Edit many posts in one call: they are saved together, or none if one has a problem. Show the person the dry run before a large change.

Give `if_revision` (the row's `revision`) when others may work on the same queue. `stale_revision` means the post changed since you read it: read it again and decide anew. `post_moved_on` means it started publishing: leave it alone and look at it with `get-post`.

After planning or changing several posts, look for mistakes:

```sh
sendcast check-queue --days 7
```

Each `problem` stops a post from going out; each `warning` may be a mistake, such as the same video twice. `accounts` lists the days without a post. Tell the person about every problem.

### 6. Follow up

```sh
sendcast get-post --post-id $POST_ID
sendcast list-attention
sendcast reschedule-post --post-id $POST_ID --at $AT
sendcast cancel-post --post-id $POST_ID
```

A post's `summary.status` is one word for all its targets; each target has its own `state`. `published` targets have a `url`. A `failed` or `needs_attention` target has a `reason`. Retry a target with `sendcast retry-target --target-id tgt_…` only after the reason is dealt with. A `needs_attention` target might already be on the platform: check its `url` or the platform before retrying. If the problem was fixed by hand on the platform, take the target off the attention list with `sendcast dismiss-target --target-id tgt_…` instead; it shows again if its state changes later.

#### Comments under a published post

On X, LinkedIn, LinkedIn Pages and YouTube a target can carry a comment that is posted under the post once it is published (`list-connectors` shows each connector's `comments` limit). Put it in `targets[].comment.text`. `{link:<account id>}` or `{link:<connector id>}` in the comment becomes the address of the same post on another of its accounts, once that one is published. For example, an X reply links to the website copy:

```json
{"text": "New article", "accounts": ["acc_x", "acc_site"],
 "targets": [{"account": "acc_x", "comment": {"text": "Full article: {link:acc_site}"}}]}
```

The comment waits for every post it links to and, for a website, until the page answers. Each target's `comment` has its own `state` (`waiting`, `scheduled`, `posting`, `posted`, `failed`, `needs_attention`, `cancelled`), `reason` and `url`; a failed comment never changes its post's state. Retry it with `sendcast retry-comment --target-id tgt_…`. A `needs_attention` comment may already be on the platform: check before retrying.

### 7. See how posts did

Sendcast tracks every post on accounts whose platform gives numbers, whether or not Sendcast published it, and keeps snapshots as each post ages.

```sh
sendcast analytics-posts --days 7 --sort views --limit 5
sendcast analytics-accounts --days 30
sendcast analytics-set --account $ACCOUNT --enabled true
sendcast analytics-collect --account $ACCOUNT
```

`analytics-posts` lists each post's `account_id`, `url`, `published_at` and `latest` numbers (`views`, `reach`, `reactions`, `comments`, `shares`, `saves`), plus `post_id` and `target_id` when Sendcast published it. A number the platform does not give is absent, not 0. `sendcast analytics-post --tracked-post-id tp_…` shows every snapshot of one post. `analytics-accounts` gives each account's followers, follower change and totals for the period, and its analytics `status`: `needs` says "reconnect to collect analytics" when the login lacks the permission.

`analytics-collect` is refused within 15 minutes of the last collection; the error says when the next one is allowed. X charges for every read, so its analytics are off until turned on with `analytics-set`; that answer carries the monthly `cost` estimate. Ask the person before turning X analytics on. LinkedIn numbers come from LinkedIn's export: `sendcast analytics-import --account acc_… --path Content.xlsx`.

## Rules

1. Validate before you schedule, and fix every problem it reports.
2. Never schedule or publish without the person's go-ahead on the text, the accounts and the time.
3. Report each target's state honestly. A post is only fully published when `summary.fully_published` is true.
4. Never show, log or pass an API token.
5. Never turn on analytics that cost money (X) without the person's go-ahead on the estimate.
