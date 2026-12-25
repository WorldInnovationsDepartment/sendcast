# Design

1. **An edit is a full save underneath.** The post is turned back into the input that would save it unchanged, the edit is applied to that, and the normal checks run. There is one set of rules for a valid post.
2. **Prepare, then commit.** Checks may ask a platform, so they run before the write. The write is one transaction for all posts. In it, each target's state (and, for edits, the post's revision) is compared with what the check saw.
3. **The revision is a hash**, not a counter: 12 hex digits over the content, time, options, comments and target states. It needs no column and also changes when the scheduler acts.
4. **`list-queue` is a new command.** Changing the shape of `list-posts` would break scripts that read it.
5. **The first screen asks no platform.** It uses only the checks that need the database; `check-queue` adds validation.
6. **Alerts run in their own task**, told after each look of the scheduler, so a slow address never delays a post. A problem has a key; keys already sent are stored, and dropped when the problem is gone.
7. **The alert address is a secret** (an ntfy topic, a webhook): sealed like tokens, shown only as its host, left out of errors.
