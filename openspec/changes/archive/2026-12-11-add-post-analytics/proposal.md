# Proposal

## Why

A person who publishes with Sendcast still has to open four platforms to see how their posts did. Sendcast already knows which posts it published and holds working logins for each account, so it can collect the numbers itself and show them in one place. Postiz, the closest open-source tool, fetches numbers live and keeps no history. It also shows nothing at all for personal LinkedIn profiles, which matter most to a solo creator.

## What Changes

1. **Track every post on an account, not only those Sendcast published.** Each tracked post records whether Sendcast published it and links to that target when it did.
2. **Collect numbers automatically from X, YouTube and Instagram.** Sendcast finds each account's posts, takes snapshots of their numbers as they age (about 1 hour, 1 day, 3 days, 7 days, 30 days and 90 days after publishing, then it stops), and collects daily account numbers such as followers. Snapshots are saved, so each post's growth can be seen over time.
3. **Import LinkedIn's creator analytics export (XLSX).** LinkedIn's API for member post statistics needs a separate, vetted developer app, and it cannot list a person's posts at all. The export is therefore how LinkedIn data gets in. Importing it adds per-post numbers and daily impressions, engagements and follower counts. Importing the same file twice changes nothing.
4. **Use the same core numbers on every platform:** views, reach, reactions, comments, shares and saves. Numbers that exist on only one platform, such as watch time or link clicks, are kept alongside.
5. **Make collection on X opt-in, per account.** X charges for every read, so collection stays off until the person turns it on. The switch shows an estimate of the monthly cost.
6. **Add analytics permissions to the YouTube and Instagram logins.** YouTube gains `yt-analytics.readonly`, and Instagram gains its insights permission. Accounts connected before this change keep publishing as before and show "reconnect to collect analytics" until the person reconnects them.
7. **Add a Performance screen** that lists posts across accounts with their latest numbers and filters by account, group and period. Each post opens to show its numbers over time. Every operation is also a CLI command and API operation (list, show, import, refresh now).
8. **Keep collection off the critical path.** Collection is scheduled with the existing wake-up logic, so an idle instance still sleeps until something is due. It never delays publishing, and a failure on one account does not affect others.

Out of scope:

1. LinkedIn's API (`r_member_postAnalytics`), which needs Community Management approval. This can be a follow-up for people who get approval.
2. LinkedIn Page, Facebook, Threads and the other connectors.
3. Audience demographics.
4. Exporting reports.
5. X's own CSV export. It isn't needed because X is automatic, and whether X still offers it is unconfirmed.

## Capabilities

### New Capabilities
- `post-analytics`: tracking an account's posts, numbers kept as snapshots, account-level daily numbers, the collection schedule and its limits, importing platform exports, the Performance screen and the analytics operations.

### Modified Capabilities
- `connector-contract`: a connector can declare analytics support (automatic collection, export import, or none) and the permissions it needs to collect.
- `x-connector`: finding the account's posts and collecting their numbers, opt-in collection with a cost estimate, and private numbers only within X's 30-day window.
- `linkedin-connector`: importing the creator analytics export and matching its posts to published targets.
- `google-connectors`: YouTube asks for the analytics permission and collects video and channel numbers.
- `meta-connectors`: both Instagram connectors ask for the insights permission and collect numbers chosen by media type.
- `resource-footprint`: an idle instance also wakes when an analytics check is due, and collection stays within the memory budget.

## Impact

1. **Storage:** a new migration with tables for tracked posts, post snapshots, daily account numbers and imports.
2. **Connector trait** (`src/connectors/mod.rs`): new optional methods for listing an account's posts, reading post numbers and reading account numbers. Each defaults to "not supported", so the other 30 connectors don't change.
3. **Scheduler** (`src/scheduler.rs`): one more kind of due work in `next_wake`, with its own concurrency limit that never takes a publishing slot.
4. **Connectors:**
   1. `x.rs`: new reads.
   2. `youtube.rs` and `google.rs`: new scope, plus calls to the YouTube Analytics API host.
   3. `instagram.rs` and `instagram_facebook.rs`: new scope and insights calls.
   4. `linkedin.rs`: the XLSX importer.
5. **Web and ops:** a new Performance screen and an analytics section on each account page, plus new operations in `src/ops`, which the CLI and API get automatically.
6. **Dependencies:** an XLSX file is a zip of XML files, so reading one needs a zip reader with deflate and an XML reader (`zip` and `quick-xml`, minimal features). This adds to the binary size, and the footprint budget will be re-measured.
7. **Docs:** an analytics section in the x, youtube, instagram and linkedin connector guides, `docs/cli.md`, and a GIF demo of the Performance screen in the pull request.
8. **Platform hosts:** `youtubeanalytics.googleapis.com` is added to the YouTube connector's declared hosts.
