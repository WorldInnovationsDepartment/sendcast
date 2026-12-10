# Tasks

## 1. Storage and model

- [x] 1.1 Add migration `0004_analytics.sql` with `tracked_posts`, `post_snapshots`, `account_days`, `account_analytics` and `analytics_imports` as in design §1. Verify by migrating a copy of a pre-change database in a store test: existing posts and accounts are unchanged and the new tables exist.
- [x] 1.2 Add store functions to upsert tracked posts by `(account_id, external_id)`, insert snapshots (ignoring a duplicate `(post, taken_at, source)`), upsert account days (newer import wins), and record imports by sha256. Verify with unit tests for each, including a duplicate snapshot and a repeated import.
- [x] 1.3 Add the per-connector `external_id` normalisation (LinkedIn `share:N`/`ugcPost:N` from both URN and URL, plain ids elsewhere), and link a tracked post to the target whose `result_id` normalises to the same value. Verify with a unit test that matches a LinkedIn target URN to an export URL.

## 2. Connector contract

- [x] 2.1 Add `Analytics` to the declaration (a defaulted `analytics()` trait method, design §2) (auto: paid and needed permissions; import kind) and the optional trait methods `analytics_permitted`, `discover_posts`, `post_numbers`, `account_numbers` and `import_export`, all defaulting to not supported (design §2). Verify `cargo test` passes with no change to any other connector.
- [x] 2.2 Show analytics support in the connector declaration output and the catalogue (`docs/connectors/README.md` column). Verify the catalogue test lists none for Telegram and paid automatic collection for X.

## 3. Scheduler

- [x] 3.1 Extend `next_wake` with the earliest `next_check_at` and `next_discovery_at` of enabled, permitted accounts. Verify with a scheduler test that an instance with analytics on and nothing due for an hour sleeps until then, and with the existing idle test.
- [x] 3.2 Claim analytics work per account with a lease and run it on its own one-slot semaphore. Verify with a test where two schedulers share one store and collect an account only once, and a test where a target due during a slow collection starts publishing within 30 s.
- [x] 3.3 Implement the age-based check points (1 h, 1 d, 3 d, 7 d, 30 d, 90 d, then stop), grouping checks due within 30 minutes into one run. Verify with tests for a post found 10 days late (checked on discovery, then at 30 d and 90 d) and for a post after 90 d (`next_check_at` is NULL).
- [x] 3.4 Run daily discovery, the 90-day / 200-post first backfill, and immediate tracking when a target is published. Verify with a test where publishing a target creates its tracked post without any platform call.
- [x] 3.5 Handle failures: retry at the next point, report the last error after three in a row, use the existing refresh/reconnect flow for credentials, and send no requests while the permission is missing. Verify with fake-connector tests for each case.

## 4. Operations and CLI

- [x] 4.1 Add the operations (each post in `analytics.posts` and `analytics.post` carries its Sendcast post id and target id when it has them) `analytics.posts`, `analytics.post`, `analytics.accounts`, `analytics.set` and `analytics.collect` (refused within 15 minutes, with the next allowed time). Verify with CLI tests (`tests/cli_binary.rs`) that each prints JSON and that `sendcast help analytics.posts` describes its inputs.
- [x] 4.2 Add `analytics.import` taking a file the same way media uploads do, capped at 10 MB, and reporting matched, added, skipped and already-imported. Verify with a CLI test that imports a fixture file twice and gets "already imported" the second time.
- [x] 4.3 Document the analytics commands in `docs/cli.md` and the agent skill file. Verify that `tests/skill_file.rs` passes and that the documented commands run as written against a test instance.

## 5. X

- [x] 5.1 Implement discovery (`/2/users/:id/tweets` excluding replies and retweets, stopping at the newest tracked id) and batched checks (`/2/tweets?ids=`, up to 100 ids), mapping to the common numbers. Verify against the X stand-in: a reply is not tracked, and a snapshot holds views, reactions, comments, shares and saves.
- [x] 5.2 Request private and organic numbers only for posts under 30 days old, falling back to public numbers on a permission error. Verify with stand-in tests for a 10-day and a 90-day post.
- [x] 5.3 Collect the daily follower count, keep X analytics off by default, and show the dated monthly cost estimate (design §4) on the account page and in `analytics.set`. Verify with a unit test of the estimate and a web test showing it before the switch is turned on.
- [x] 5.4 Add an "Analytics" section to `docs/connectors/x.md` (what is collected, the cost, the 30-day private-numbers window). Verify the guides test passes.

## 6. YouTube

- [x] 6.1 Add `yt-analytics.readonly` to the login, record granted scopes in the account secret, implement `analytics_permitted`, and add `youtubeanalytics.googleapis.com` to the declared hosts. Verify with stand-in tests that a channel connected without the scope shows "reconnect to collect analytics" and still publishes.
- [x] 6.2 Implement discovery through the uploads playlist and checks through `videos.list` (50 per call) plus Analytics `reports.query` for shares, watch time, average view duration, average view percentage and engaged views. Verify against the stand-in, including a count showing 500 videos use at most 100 Data API units.
- [x] 6.3 Collect channel days (subscriber count, gained, lost, views). Verify with a stand-in test that stores one `account_days` row per day.
- [x] 6.4 Update `docs/connectors/youtube.md` setup steps (the new scope on the consent screen) and add an Analytics section. Verify the guides test passes.

## 7. Instagram

- [x] 7.1 Add the insights permission to both Instagram logins (`instagram_business_manage_insights` and `instagram_manage_insights`) and record granted scopes. Verify with stand-in tests that an account without it shows "reconnect to collect analytics" and still publishes.
- [x] 7.2 Implement shared discovery and per-type insights for feed posts, reels and albums (design §6), treating a withheld metric (error 10) as absent and marking snapshots under 48 h as partial. Verify with stand-in tests for a reel, an album and a withheld metric.
- [x] 7.3 Collect the daily follower count and reach. Verify with a stand-in test.
- [x] 7.4 Update `docs/connectors/instagram.md` and `docs/connectors/meta.md` (new permission, collected numbers, stories not tracked). Verify the guides test passes.

## 8. LinkedIn export import

- [x] 8.1 Add the `zip` (deflate only) and `quick-xml` dependencies with minimal features, and pass `cargo deny check`. Verify the build and `deny.toml` checks pass.
- [x] 8.2 Write a minimal streaming XLSX reader (workbook, rels, shared strings, sheet cells). Verify with unit tests on a fixture built from the real export's structure with fake values and no personal data, committed under `tests/fixtures/linkedin-export.xlsx`.
- [x] 8.3 Implement `import_export` for LinkedIn: sheets by name, headers by text, TOP POSTS split into its two tables, `M/D/YYYY` dates, `%` values, durations such as `12m 20s`, empty cells as absent, demographics ignored, unreadable values counted as skipped. Verify with unit tests for each format and for a file missing MOST RECENT POSTS.
- [x] 8.4 Wire the import to the store: match posts to targets, add new tracked posts, write account days and the follower total, and record the import. Verify with an integration test where one fixture post matches a published target and the others are added.
- [x] 8.5 Add an "Analytics" section to `docs/connectors/linkedin.md` covering how to export, which sheets are used, that the data is only as fresh as the last export, and weekly exports. Verify the guides test passes.

## 9. Web screens

- [x] 9.1 Add the Performance page `/performance` with a post list (account, date, excerpt, latest common numbers, Sendcast badge), filters for account, group and period, sorting, and account totals for the period. Add a nav item. Verify with a browser test in `tests/browser/` that filters by group and sorts by views.
- [x] 9.2 Add the post page `/performance/{id}` with the snapshot table (time, source, partial mark), a server-rendered SVG line of views over time, and links to the platform and the Sendcast post. Verify with a browser test.
- [x] 9.3 On the account settings page, add the analytics switch, status (last collected, last error, "reconnect to collect analytics"), the X cost estimate, the LinkedIn import upload with its result, and "Collect now". Verify with a browser test that imports the fixture.
- [x] 9.4 Record a GIF demo of the Performance screen and an import (`docs/demo/post-analytics.gif`, about 10–15 s, under 3 MB). Verify the file exists and is within size.

## 10. Integration

- [x] 10.1 Run the footprint measurement with analytics on for four stand-in accounts and during a 10 MB import. Verify that idle and peak memory stay within the published budget and update `docs/footprint.md`.
- [x] 10.2 Run the full suite (`cargo test`, browser tests, `openspec validate add-post-analytics --strict`). Verify all pass.
- [ ] 10.3 Collect from real accounts on a test instance (X, YouTube and Instagram) and import a real LinkedIn export. Verify that the numbers match each platform's own screens within their reporting delay, then record the check in each connector guide.
  - Progress at release (2026-12-11): a real LinkedIn export imported on the test instance; YouTube collection ran on one channel. X (paid reads, left untried on purpose) and Instagram not yet checked.

## Workflow follow-up

- Open the pull request with the GIF and a Mermaid diagram of the collection and import flow, as AGENTS.md asks.
- Archive the change after review.
