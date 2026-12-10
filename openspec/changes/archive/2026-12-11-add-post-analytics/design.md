# Design

## Context

1. **Targets keep the platform's identifier of what they published** (`targets.result_id`, `result_url`). The identifier depends on the connector:
   1. LinkedIn returns a URN (`urn:li:share:N` or `urn:li:ugcPost:N`).
   2. X returns the tweet id.
   3. YouTube returns the video id.
   4. Instagram returns the media id.
2. **The scheduler wakes only on events.** `next_wake` takes the earliest of due targets, leases, token refresh and cleanup. Publishing runs in a semaphore of `MAX_CONCURRENT` slots. Two processes can share one data directory, so work is *claimed* in SQLite before it runs.
3. **The connector trait** has optional methods with "not supported" defaults (`poll`, `choices`). The `Descriptor` drives the composer, the guides and the declared hosts.
4. **Logins and permissions:**
   1. YouTube asks for `youtube.upload` and `youtube.force-ssl`. YouTube Analytics also needs `yt-analytics.readonly`.
   2. Instagram (both logins) has no insights permission.
   3. X's `tweet.read` and `users.read` already cover reading the account's own posts and their numbers.
   4. LinkedIn's member analytics API needs a separate, vetted app, so it is not used (see proposal).
5. **The LinkedIn export** (checked against a real file from 2026-11):
   1. The file has 7 sheets.
   2. DISCOVERY holds the period in B1, plus total impressions and members reached.
   3. ENGAGEMENT holds Date, Impressions and Engagements per day.
   4. MOST RECENT POSTS has 18 columns per post: Post URL, Post Publish Date, Post type, Impressions, in-/out-of-network %, Members reached, Views, Watch time, Avg watch time, Followers gained, Profile viewers, Reactions, Comments, Reposts, Saves, Sends, Custom button engagements. It only lists the most recent posts, which can be dated after the export's period.
   5. TOP POSTS has a notice row and then, from row 3, two side-by-side tables: URL, date and Engagements, then URL, date and Impressions. It holds at most 50 posts.
   6. FOLLOWERS holds "Total followers on <date>" in A1/B1, then Date and New followers per day.
   7. The two demographics sheets are not used.
   8. Dates are `M/D/YYYY`, percentages are text such as `62%`, and durations are text such as `12m 20s`.
   9. Post URLs have the form `linkedin.com/posts/<slug>_<words>-share-<N>-<suffix>`, or `ugcPost-<N>`.

## Goals / Non-Goals

**Goals:**
1. A single data model that serves both automatic collection and imports.
2. Collection with a bounded, predictable cost, which matters for X.
3. No new background process and no fixed polling.

**Non-Goals:**
1. Charts drawn with a JavaScript library. The post view uses a table plus a small server-rendered SVG line.
2. Collecting numbers in real time.
3. Backfilling more than 90 days on first enable.
4. Showing paid-promotion numbers.

## Decisions

### 1. Data model: tracked posts, separate from targets

New migration `0004_analytics.sql`:

```
tracked_posts                          post_snapshots
  id            TEXT PK                   tracked_post_id  FK -> tracked_posts ON DELETE CASCADE
  account_id    TEXT  (not FK: kept       taken_at         INTEGER
                 after disconnect, like   source           'collected' | 'imported'
                 targets)                 import_id        NULL | FK -> analytics_imports
  connector     TEXT                      partial          INTEGER (0/1, e.g. IG < 48 h)
  external_id   TEXT  (platform id)       views, reach, reactions, comments, shares, saves
  url, kind, excerpt (<= 140 chars)                        INTEGER NULL each
  published_at  INTEGER                   extra            TEXT JSON (watch_time_s, link_clicks..)
  target_id     TEXT NULL -> targets      PK (tracked_post_id, taken_at, source)
  discovered_at INTEGER
  next_check_at INTEGER NULL (NULL = done)
  UNIQUE (account_id, external_id)

account_days                           account_analytics
  account_id, day (YYYY-MM-DD, UTC)       account_id PK
  followers, followers_gained,            enabled, started_at
  followers_lost, views, reach,           next_discovery_at, last_collected_at
  engagements    INTEGER NULL each        failures, last_error, last_error_at
  source, updated_at                      claimed_by, claimed_at
  PK (account_id, day)
                                        analytics_imports
                                          id, account_id, sha256, filename,
                                          period_from, period_to, imported_at,
                                          matched, added, skipped
                                          UNIQUE (account_id, sha256)
```

1. **Why columns for the six common numbers and JSON for the rest.** The Performance screen sorts and sums the common numbers in SQL. Everything else is only displayed.
2. **Why `tracked_posts` instead of new columns on `targets`.** Most tracked posts will not be Sendcast targets, because every post on the account is tracked.
3. **Alternative rejected: one long "metrics" table** (post, name, value). It needs pivoting for every list and sort.
4. **`external_id` is normalised per connector** so that a target's `result_id` and the import or discovery identifier compare equal. For LinkedIn the numeric id is extracted from both the URN and the URL. `urn:li:share:N` and `urn:li:ugcPost:N` are different id spaces, so the type is stored with the number (`share:N`).

### 2. Connector trait additions

The declaration gains `Analytics { auto: Option<AutoAnalytics { paid: bool, needs: Vec<String> }>, import: Option<ImportKind> }`. It comes from a trait method `analytics()` that defaults to none, not from a `Descriptor` field, because every connector builds its `Descriptor` as a struct literal and a new field would change all of them. `list-connectors` and `get-connector` show it beside the descriptor. The trait also gains these optional methods, each defaulting to "not supported":

```
analytics_permitted(secret) -> bool                 // scope recorded at login
discover_posts(cx, since, cursor) -> Page<FoundPost>
post_numbers(cx, &[TrackedRef]) -> Vec<(external_id, Numbers)>   // batched
account_numbers(cx, from_day, to_day) -> Vec<AccountDay>
import_export(cx, bytes) -> Imported { posts, snapshots, days, skipped }
```

1. **Batching is the connector's job.** X takes up to 100 ids per lookup, YouTube 50, and Instagram one media per call. The core passes everything that is due for the account in one call.
2. **Permissions.** On login, YouTube and Instagram record the scopes they were granted in the account's secret. `analytics_permitted` reads that record. Accounts connected before this change have no record, so they show "reconnect to collect analytics" without any request being sent.
3. **Imports are pure.** `import_export` parses bytes into a neutral `Imported` value, and the core writes it. That keeps the XLSX parsing testable without a database.

### 3. Scheduling: another kind of due work, its own slot

1. **Waking.** `next_wake` also takes `MIN(next_check_at)` over tracked posts of enabled accounts, and `MIN(next_discovery_at)`.
2. **Dispatching.** `dispatch` claims one *account* that has analytics work due, using the same claim pattern as targets (`claimed_by` and `claimed_at` with a lease). It then runs that account's discovery and due checks as one job.
3. **One slot, not taken from publishing.** Analytics jobs use their own semaphore of 1, so publishing's `MAX_CONCURRENT` slots never wait for analytics.
4. **Check points.** Ages are measured from `published_at`: 1 h, 1 d, 3 d, 7 d, 30 d and 90 d. After a check, `next_check_at` becomes the next point after *now*, or NULL after 90 d. A check that is due is never skipped, but points already passed are skipped, so a post discovered late is checked once and then joins the schedule.
5. **Collecting batches.** Checks for one account that fall due within 30 minutes of each other are collected in a single run. This cuts wake-ups and lets the connector batch the API calls.
6. **Discovery** runs every 24 h from `started_at`. The scheduler also nudges it right after a target on that account becomes `published`. In that case the core inserts the tracked post straight from the target's result without calling the platform, and discovery later fills in the excerpt and type.
7. **First enable** discovers back 90 days, capped at 200 posts per account, newest first.
8. **Alternative rejected: Postiz-style live fetch on page view.** It keeps no history, a page view would cost money on X, and it needs a cache.
9. **Alternative rejected: a fixed 2–3 h cron (Mixpost).** It breaks the idle rule and collects old posts far more often than they change.

### 4. X cost control

1. **Discovery** uses `GET /2/users/:id/tweets`, excluding replies and retweets, and stops at the newest already-tracked id. Steady state is therefore about one read per new post.
2. **Checks** use `GET /2/tweets?ids=…`, with up to 100 ids per call. Each post is read at most 6 times over its life.
3. **The cost estimate.** Posts per month comes from the last 30 days of tracked posts, or 30 when there are none yet. It is multiplied by 7 reads (1 discovery plus 6 checks), plus 30 user reads for the daily follower count. The rates are constants in the connector with the date they were checked, shown as "estimate at X's published rate on <date>".
4. **Private numbers.** `non_public_metrics` and `organic_metrics` are requested only for posts under 30 days old. A permission error on those fields falls back to `public_metrics`, so the check still succeeds.

### 5. YouTube

1. **Discovery** finds the uploads playlist through `channels.list part=contentDetails`, then pages `playlistItems.list`. Both cost 1 unit.
2. **Numbers.** `videos.list part=statistics`, 50 ids per call at 1 unit, gives views, likes and comments. The YouTube Analytics API `reports.query` gives shares (the common `shares` number), watch time, average view duration, average view percentage and engaged views (kept in `extra`; engaged views is how YouTube now counts Shorts views, and `views` stays the Data API count) per video with `filters=video==a,b,…` (up to 200 ids), and channel-level days: subscribersGained, subscribersLost and views.
3. **Quota.** For 500 videos this is about 10 + 10 Data API units, well under the 100-unit requirement. The Analytics API has its own quota.
4. **The subscriber count** for the day comes from `channels.list part=statistics`.

### 6. Instagram

1. **Hosts.** One implementation serves both logins with different hosts (`graph.instagram.com` and `graph.facebook.com`), mirroring how the connectors already share `meta.rs`.
2. **Discovery** uses `GET /{ig-user}/media?fields=id,media_type,media_product_type,permalink,timestamp,caption`.
3. **Numbers** come from `GET /{media}/insights`, with the metric list chosen by `media_product_type`:
   1. Feed posts: views, reach, likes, comments, shares, saved.
   2. Reels: the same plus `ig_reels_avg_watch_time` and `ig_reels_video_view_total_time`.
4. **Account numbers.** `follower_count` and `reach` with period=day.
5. **Withheld values.** Error code 10 on a single metric marks that number absent. The connector retries without that metric instead of failing the whole check.
6. **Stories are not tracked.** Their numbers last 24 hours and need webhooks. This is a known gap, noted in the guide.

### 7. LinkedIn XLSX import

1. **Reading the file.** An XLSX is a zip archive. Sendcast adds `zip` (deflate only) and `quick-xml`, and reads `xl/workbook.xml`, `xl/_rels/workbook.xml.rels`, `xl/sharedStrings.xml` and the needed sheets through `quick-xml`'s streaming reader. Cells are resolved by shared-string index or inline value.
2. **Alternative rejected: `calamine`.** It is much larger, supports formats we don't need, and would cost binary size on a Raspberry Pi target.
3. **Finding things by label, not position.** Sheets are found by name, case-insensitively. Header rows are found by scanning for a row whose first cell is "Post URL" or "Date". TOP POSTS is split at its empty column into two tables.
4. **Snapshot times.**
   1. For MOST RECENT POSTS and TOP POSTS, the snapshot's `taken_at` is the import time, because the numbers are lifetime totals as of the download. That is the best time the file gives.
   2. For ENGAGEMENT and FOLLOWERS, each day goes into `account_days` for that date. The FOLLOWERS total sets `followers` on the period's last day.
   3. Days that already exist are overwritten by a newer import, the latest export wins, and the source is set to `imported`.
5. **Duplicate imports** are detected by the file's sha256 per account (`analytics_imports`).
6. **Limits.** The upload is capped at 10 MB. The zip is read from a temporary file, not held in memory twice, and each sheet is parsed as it is inflated, never held whole. A sheet may hold at most 20,000 rows: a 10 MB file of incompressible posts reaches about 20,000, a year of a real export a few hundred, and the measurement showed a 10 MB file past that limit going over the 96 MB budget (100 MB for 59,000 posts). A file past it is refused with the limit.

### 8. Screens, operations and the CLI

1. **New operations** in `src/ops`, which the CLI and API get automatically. Operation names are kebab-case like every other operation (a test enforces it), so `analytics.posts` is the command `analytics-posts`, and so on:
   1. `analytics.posts`: filters for account, group, from, to, sort and limit.
   2. `analytics.post`: one post with its snapshots.
   3. `analytics.accounts`: per-account period totals and days.
   4. `analytics.import`: account plus a file, uploaded like media.
   5. `analytics.collect`: collect one account now.
   6. `analytics.set`: turn analytics on or off for an account.
2. **Web.** A new `/performance` page (list plus account totals) and `/performance/{tracked_post_id}` (post detail with a snapshot table and an SVG sparkline). The account settings page gets the analytics switch, its status, the X cost estimate and the LinkedIn import upload. Nav gets a "Performance" item. Both pages use the existing Askama templates and the visual identity.
3. **Collect now** is allowed at most once per 15 minutes per account, enforced from `last_collected_at`.

## Risks / Trade-offs

1. **LinkedIn changes the export layout** (sheet names, columns). → Look things up by name and header, test against a fixture copied from the real file's structure with fake values, and make the error name what was missing so it gets reported.
2. **LinkedIn data is only as fresh as the last export, and older posts may only appear in TOP POSTS.** → Say so in the LinkedIn guide and on the account's analytics status ("last import: <date>, covers <period>"). Recommend exporting weekly.
3. **X changes its prices.** → Collection is opt-in, the dated rate is shown, and checks per post are capped at 6.
4. **YouTube and Instagram users must reconnect to grant the new permission.** → Posting keeps working, the account shows a clear status, and the guides add the scope to their setup steps.
5. **Instagram numbers within 48 h are incomplete.** → Those snapshots are marked partial, and later snapshots supersede them on the list.
6. **Two processes on one data directory.** → Analytics work is claimed per account with a lease, the same way targets are, so paid reads are never doubled.
7. **Binary size grows** with `zip` and `quick-xml`. → Use minimal features and re-run the footprint measurement in CI. The budget is memory, not disk.

## Migration Plan

1. Migration `0004_analytics.sql` creates the new tables, and existing data is untouched. On upgrade, `account_analytics` rows are created lazily, the first time an account's analytics are read or enabled:
   1. Enabled by default for YouTube and Instagram, which only start collecting once the permission is present.
   2. Disabled by default for X.
   3. LinkedIn has no switch, only import.
2. Rollback: an older binary ignores the new tables, and nothing else changes.

## Open Questions

1. Whether LinkedIn lets you export a single post's analytics with all columns for older posts. If so, the same importer could accept it later without changing the model.
