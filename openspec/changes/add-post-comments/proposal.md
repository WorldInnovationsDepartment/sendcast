# Proposal

## Why

People who cross-post often add a comment under their own post: the link they kept out of the post body (X charges more for a post with a link, and LinkedIn and X show posts with links to fewer people), or a pointer to the full version on their own site. Sendcast publishes the post but not the comment, so the person still opens each app afterwards. The pointer to the site is the hardest part: the site's address only exists once the site has published, so the person has to wait for it and then come back.

## What Changes

- A target can carry a **comment**: text that the account posts under its own published post. It is part of the target input (`targets[].comment.text`) in the API, CLI and MCP, and has its own field on each target card in the composer.
- The comment text can contain **links to other targets of the same post**: `{link:<account id>}`, or `{link:<connector id>}` when the post has one account of that connector (for example `{link:git_site}`). Each link is replaced with the address of that target's published post when the comment is posted.
- A comment is posted **after its own target is published and every target it links to is published**. It waits as long as needed. A comment whose own or linked target is cancelled is cancelled too, and says why.
- A comment has its own state (`waiting`, `scheduled`, `posting`, `posted`, `failed`, `needs_attention`, `cancelled`), address, reason and attempts, shown with its target. A failed comment never changes its target's state. Temporary failures are retried with back-off. A comment whose answer was lost needs attention and is never posted twice. A new operation, `retry-comment`, posts a failed comment again.
- Connectors declare whether they take comments and with what text rules. Supported in this change: **X** (a reply to the post), **LinkedIn** profile and **LinkedIn Company Page** (a comment on the post), and **YouTube** (a comment on the video, for both Shorts and longer videos; it waits while YouTube is still processing the video). A comment for a connector that takes none is refused at validation.
- Validation checks the comment's length by the connector's rules, counting each link as X counts a link (23) on X, or as a 100-character address elsewhere. It also refuses links to unknown, ambiguous or self targets, and comments on made-for-kids YouTube videos. A link in an X comment carries X's link-price note.
- No new permission is needed: X's `tweet.write`, LinkedIn's `w_member_social` and `w_organization_social`, and YouTube's `youtube.force-ssl` already cover comments.
- The Meta connectors keep their own `first_comment` option unchanged.

## Capabilities

### New Capabilities
- `post-comments`: comments under published posts. What a comment is, links between targets, when a comment is posted, its states, retries and recovery, and how it is reported and retried.

### Modified Capabilities
- `connector-contract`: a connector can declare that it takes comments, with text rules, and post one under its own published post.
- `x-connector`: comments as replies to the published post.
- `linkedin-connector`: comments on the published profile post.
- `linkedin-page-connector`: comments on the published Page post, as the Page.
- `google-connectors`: comments on the uploaded YouTube video or Short.
- `web-composer`: a comment field per target with "Insert link to …" buttons, and the comment's state on the post.

## Impact

- Store: a new migration adds a `comments` table (one row per target with a comment). Existing tables are untouched.
- Code: `src/connectors/mod.rs` (contract), `src/connectors/{x,linkedin,linkedin_page,youtube,fake}.rs`, a new `src/core/comments.rs`, `src/core/posts.rs` and `src/core/validation.rs` (input, validation, output), `src/scheduler.rs` (dispatch and wake), `src/ops/defs.rs` (`retry-comment`), `static/composer.js`, `src/web/mod.rs` and templates, and `examples/test_instance.rs` (stand-ins for the demo and browser tests).
- Docs: `docs/connectors/{x,linkedin,linkedin-page,youtube}.md`, `docs/cli.md`, `skills/sendcast/SKILL.md`.
- No new dependency and no change for posts without a comment.
