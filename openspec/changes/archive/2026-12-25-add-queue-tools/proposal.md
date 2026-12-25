# Queue tools: partial edits, a readable queue, a look ahead, alerts

## Why

Sendcast is mostly driven by agents that keep a queue of a hundred or so posts and revise it until air time. A review of past agent sessions (5 to 24 December 2026) showed where that hurts:

1. 144 of 213 `schedule-post` calls over MCP changed an existing post, each sending the whole post again. Agents wrote their own scripts to swap one file.
2. 39 of 81 `list-posts` answers were too long for the agent to read.
3. 23 of 31 `stage-media` calls failed because the file was on another machine; 287 single-file upload links were made instead.
4. A login died hours before a post was due, and a video went out without its thumbnail. Both were noticed late.

Saving also had a race: a post the scheduler started while its edit was being checked was put back to `scheduled` and could be published twice.

## What changes

1. `edit-posts`: change part of up to 200 posts, saved together or not at all, with a dry run and an optional revision check.
2. `list-queue`: short rows with search and pages.
3. `check-queue`, and "Before it goes out" on the first screen.
4. `set-alerts` and `test-alert`, off by default.
5. `create-upload-link` takes `files`.
6. Saving refuses a post that started meanwhile (`post_moved_on`).

## Not included

1. Recurring slots and automatic evergreen reposts: the owner plans dates with an agent, and X restricts repeated posts.
2. Best time to post: the accounts post at one fixed hour, so their own numbers cannot compare hours yet.
3. Approval steps: these live in the owner's review board.
