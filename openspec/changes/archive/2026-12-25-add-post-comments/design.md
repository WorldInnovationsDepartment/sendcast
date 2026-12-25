# Design

## Context

- A post has one target per account. Each target moves through its own states (`draft` … `published`), and the scheduler claims due targets with one conditional update, so a target is never published twice (`src/scheduler.rs`). Connectors save progress before every request that makes something public, and the scheduler uses that progress after a restart.
- The Meta connectors already add a "first comment" inside their publish step. That only works because the comment needs nothing from other targets. If the comment fails, the target reports an error even though the post is public.
- The site connector (`git_site`) and others return the published address in `Outcome::Published { url }`, stored as `targets.result_url`. That address is the value a link needs.
- See proposal.md for why, and specs/post-comments for the behaviour.

## Goals / Non-Goals

**Goals:**
- One comment per target, posted by the target's own account under the target's own published post.
- Links between targets of one post, resolved at posting time.
- The same safety as publishing: claimed once, progress before the public request, a lost answer needs attention, temporary errors back off, a credentials refusal triggers one refresh.
- X, LinkedIn (profile and Page), YouTube, and the fake connector, with stand-in tests.

**Non-Goals:**
- Several comments per target, replies to other people, editing or deleting a posted comment.
- Comments on posts Sendcast did not publish.
- Moving the Meta connectors' `first_comment` option onto this mechanism (possible later; it would change their spec).
- A delay before the comment ("comment 10 minutes after"). The comment goes out as soon as it can.
- Listing failed comments on the home screen's attention list (they show on the post and in `get-post`).

## Decisions

### 1. A comment is its own scheduled item, in a new `comments` table
Migration `0006_comments.sql` adds `comments`, keyed by `target_id` (one comment per target, `ON DELETE CASCADE`). It holds `text`, `state`, `due_at`, `attempts`, `claimed_by`, `claimed_at`, `progress`, `processing_deadline`, `result_id`, `result_url`, `posted_at`, `reason` and `updated_at`, plus an index on `(state, due_at)`.

*Why not inside the connector's publish step (the Meta way)?* The comment may need another target's address, which can arrive minutes or hours later. Holding the target in `processing` that long would block nothing useful and would misreport the post. A failed comment would also turn a public post into a failed target. *Why not columns on `targets`?* They would double that table's state machine and its queries. A separate row keeps the target's meaning unchanged and leaves the old tables alone, as the analytics migration did.

### 2. States and transitions
```
            save (any mode)                 own + linked targets published
 (none) ---------------------> waiting ------------------------------------> scheduled
                                  |  own or linked target cancelled               | claim
                                  v                                               v
                              cancelled          Processing / Temporary  <---- posting ----> posted
                                                 (back to scheduled, due later)   |
                                                                                  +--> failed | needs_attention
```
- `waiting`: saved and not yet postable. Its `reason` names the targets it waits for ("waiting for Site (publishing)"). If a linked target failed, the reason says the target failed and can be retried.
- Promotion runs at the start of every scheduler dispatch (`comments::promote`). Every finished target already pokes the scheduler, so a comment becomes `scheduled` right after the last target it needs. No hooks are added to the publish path.
- `retry-comment` moves `failed` or `needs_attention` back to `waiting`, with fresh attempts and empty progress. Promotion then schedules it.
- A draft's comment is `waiting` too. It cannot be promoted, because its target is not published.

### 3. Connector contract: three optional methods
In `src/connectors/mod.rs`:
- `fn comments(&self) -> Option<CommentRules>`, where `CommentRules { max, counting }`. The default is `None`. `Declaration` gains `comments`, so `list-connectors`, `get-connector` and the composer boot all see it.
- `fn count_comment(&self, text, account) -> Count`. The default counts by `CommentRules.counting` (characters, or X's weighting). X overrides it to reuse its per-account limit (long posts).
- `fn check_comment(&self, account, content, text) -> (problems, warnings)`. The default returns none. YouTube refuses made-for-kids and private videos. LinkedIn refuses a login not granted the comment permission. X adds its link-price note.
- `fn published_address_lags(&self) -> bool`. The default is `false`. The git site says `true`: its host builds the page after the commit, so a comment linking to it waits until the page answers.
- `async fn comment(&self, cx: &mut CommentCx) -> Result<Outcome, ConnectorError>`. The default is "takes no comments". `CommentCx` has `http`, `account`, `secret`, `app`, the target's `post_id` / `post_url` / `post_progress` / `options`, the resolved `text`, `progress` and a sink. `cx.sending()` records `{"sending": true}` before the request that makes the comment public. `Outcome::Processing` means "ask again later".

Connectors that do not implement these need no change.

### 4. Platform calls
- **X**: `POST /2/tweets {"text", "reply": {"in_reply_to_tweet_id": <last part's id>}}`. The last part comes from the target's progress, so a reply to a thread reads after the whole thread instead of forking the conversation under its first part; a single post's last part is itself. The address comes from `post_url(handle, id)`. Rules: `XWeighted`, 280, or the long-post limit through `count`.
- **LinkedIn / Page**: `POST /rest/socialActions/{urlencoded post urn}/comments {"actor", "object": urn, "message": {"text"}}`. The actor is the person URN, or the organization URN for a Page. The id is the body's `commentUrn`, else its `id`, else the bare id in `x-restli-id`. The address is `post_url(urn)` with `?commentUrn=<encoded comment urn>` when LinkedIn gives one. Rules: characters, 1,250, plain text. Errors go through each connector's existing `explain`, and a permission refusal names the product.
- **LinkedIn permission**: LinkedIn's Comments API asks for `w_member_social_feed` / `w_organization_social_feed`, which come with the vetted Community Management API product, not with "Share on LinkedIn". LinkedIn refuses a login asking for a scope the app lacks, so asking for them is opt-in: `SENDCAST_LINKEDIN_COMMENTS=1`. Logins record the granted scopes in `settings.granted`; validation refuses a comment on an account without the scope (`linkedin_comment_permission`), with the steps in its hint.
- **YouTube**: first `videos.list?part=processingDetails`. While the status is `processing`, the call returns `Processing { 60 }`. Then `POST /youtube/v3/commentThreads?part=snippet {"snippet": {"videoId", "topLevelComment": {"snippet": {"textOriginal"}}}}`. The address is `https://www.youtube.com/watch?v=<id>&lc=<comment id>`. Rules: characters, 10,000. `commentsDisabled` gets a hint to turn comments on in YouTube Studio. Shorts and videos share this path, because a Short is an uploaded video.
- **Fake**: `POST /posts/{id}/comments` on the stand-in, returning `{id, url}`.

### 5. Links: `{link:<ref>}` in the text, resolved twice
- The text is stored as written. `<ref>` is an account id or a connector id, matched against the post's other targets: by account id first, then by a connector id that exactly one other target uses.
- **At validation**, `validate_targets` already gets every candidate of the post. After each target's own checks, it checks each comment's links: unknown, ambiguous or self links are problems at `targets[<acc>].comment.text`. It then counts the text with each link replaced by a stand-in address of the assumed length: 23 on X (`https://t.co/` plus 10 characters, which X weighs at 23 anyway), and 100 characters elsewhere.
- **At posting**, the links are resolved against the stored targets of the post. Each link is replaced with that target's `result_url`. A published target without an address fails the comment with a reason naming the target.

*Alternative considered:* a structured `links: [account]` field with positional `{1}` placeholders. That is harder to write by hand, in a CLI or by an agent, and harder to read in the composer. `{link:git_site}` reads as what it does.

### 6. Execution in the scheduler
- `dispatch`: `comments::promote(app, now)`, then claim due targets (unchanged), then claim due comments with the free publishing slots (`MAX_CONCURRENT` stays 2 in total).
- The claim is `UPDATE comments SET state='posting', claimed_by, claimed_at, attempts=attempts+1, due_at=NULL WHERE target_id=? AND state='scheduled' AND due_at<=now`, and only the process whose update changed the row posts.
- The run mirrors `attempt()`. It loads the comment, the target's connector, account, `result_id`, `result_url` and options, and resolves the links. It calls `comment()` in its own task, so a panic fails only that comment, and renews the claim every 60 s. Outcomes:
  - Published → `posted`.
  - Processing → `scheduled` at the asked time, inside `processing_deadline` (the connector's processing timeout). Past the deadline → `needs_attention`.
  - Credentials → one refresh through `refresh_account`, then one repeat. If that fails → `needs_attention`, and the account is marked to reconnect.
  - Temporary → backoff `30 s << (attempts-1)`, honouring `retry_after`, up to `MAX_ATTEMPTS`, then `failed`.
  - Anything else → `failed`.
  - Connectors send the public request with `errors::send_creating`. Only an answer from the platform, or a failure before the request left (connect, build), is an ordinary error, and then `sending` is cleared so a retry may post. A lost answer after the request left is `maybe_sent`: the comment becomes `needs_attention` and is never sent again on its own.
  - A linked target whose connector's address lags (the site): the address is fetched first. Until it answers 2xx, the comment goes back to `scheduled` a minute later without using an attempt, for up to 30 minutes (`processing_deadline`); then it fails saying the page did not answer.
- The claim writes a per-claim token into `claimed_by`. The progress sink, the heartbeat and every outcome write are conditional on `claimed_by = token AND state = 'posting'`, so a stale task of the same process (after a suspend, when the lease was reclaimed) cannot record an outcome.
- `Processing` and the site wait use no attempt (`attempts - 1` when rescheduled).
- Lease expiry (`expire_leases`, which also runs at start): a stale `posting` comment whose progress has `sending` → `needs_attention` ("check the post before retrying"). Without it → `scheduled` now.
- `next_wake` adds `MIN(due_at)` of scheduled comments and `MIN(claimed_at)+LEASE` of posting comments.

### 7. Saving with the post
- `TargetInput.comment: Option<CommentInput { text }>`, schema-described, so the API, CLI (`--targets` JSON) and MCP get it with no other change. `Candidate.comment` carries it into validation.
- `posts::save`, for each editable candidate: a comment upserts the row as `waiting`, clearing its attempts, progress, reason and result unless the row is `posted` or `posting`. No comment deletes the row.
- A comment's editability follows its own state, not its target's: a comment on a published target can still be added, replaced or removed until it is `posting` or `posted` (then `comment_not_editable`). Such comments are validated on their own, with every target of the post as link peers. This lets a person drop a link to a site that keeps failing, stop a comment that is backing off, or dismiss one that needs attention.
- `{link:` that does not parse as a link is refused in a comment (`comment_link_malformed`), and any link in a post's own text is refused (`link_outside_comment`), so a mistyped placeholder is never published as text.
- `Target` output gains `comment: Option<CommentView>`, with text, state, attempts, due_at, posted_at, url, result_id and reason.
- `cancel` and `cancel_target` poke the scheduler, so promotion cancels the dependent comments at once.

### 8. Web
- The composer card gets a `<details>` "Comment under the post" with a textarea (`data-comment`), its counter and errors, and one button per other selected account: "Insert link to <name>", which inserts `{link:<account id>}`. The preview shows the comment with `{link:…}` replaced by "→ <account name>". The card shows nothing when the connector has no comment rules.
- On an edited post, the card shows the comment's state badge, its reason, a link to the posted comment, and "Retry comment" (`retry-comment`) when it is failed or needs attention.
- The calendar list row shows "comment: <state>" beside the target's state.

### 9. Test instance and demo
`examples/test_instance.rs --comments` connects X, LinkedIn, LinkedIn Page and YouTube accounts against local stand-ins that answer the publish and comment endpoints, plus the site (`--site`). Every stand-in answers `GET /_received`, so the browser tests and the demo can show what each platform received. The GIF is recorded with Playwright's video, converted with ffmpeg, and saved to `docs/demo/post-comments.gif`.

## Risks / Trade-offs

- [YouTube may refuse a comment right after upload, even when processing reports done] → Its errors are classified. A temporary one is retried with back-off. `processingFailure` and `commentsDisabled` fail with a reason, and the person can `retry-comment`.
- [LinkedIn's Comments API version or response shape differs from the docs] → The id is read from the header and both body shapes. Without a comment id the address falls back to the post's address. This stays unverified until a real run, as the guides state.
- [A comment waits forever on a linked target that stays failed] → It stays `waiting` with a reason naming the failed target and offering its retry. Nothing is posted without the link. Cancelling the post cancels the comment.
- [A lost answer is treated as "may be posted"] → The comment needs attention rather than risking a duplicate (X refuses a duplicate, LinkedIn and YouTube keep both). The person checks and retries.
- [LinkedIn comments need a vetted product] → Off by default, documented, refused at validation with the steps; unverified against a real app until one has the product.
- [The site check fetches the published address] → Only for connectors that declare a lagging address (the site), with a 15 s timeout.
- [100 characters is a guess for a non-X link] → It is only a validation estimate. The platform's own limit is the final check, and a refusal fails the comment with the platform's reason.
- [Comments share the two publishing slots] → A comment is one short request, and targets are claimed first in each dispatch.

## Migration Plan

- `0006_comments.sql` only adds a table, and runs on start like the earlier migrations. An older binary skips migrations newer than it knows and runs as before, ignoring the table; comments saved by the newer binary then simply are not posted until it is back.
- With no comments saved, nothing changes: promotion and the comment claim find no rows.
