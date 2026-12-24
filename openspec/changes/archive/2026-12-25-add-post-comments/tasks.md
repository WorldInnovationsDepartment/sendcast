# Tasks

## 1. Store and contract

- [x] 1.1 Add `src/store/migrations/0006_comments.sql` (the `comments` table and its `(state, due_at)` index) and register it in `src/store/mod.rs`; verify the store migration tests pass and a fresh database has `user_version` 6 (after `0005_two_factor.sql` from main)
- [x] 1.2 Add `CommentRules`, `CommentCx` (with `sending()`), and the `comments`, `count_comment`, `check_comment` and `comment` trait methods with defaults to `src/connectors/mod.rs`, and add `comments` to `Declaration`; verify `cargo build` and that `every_builtin_declaration_is_complete` still passes

## 2. Comments core: input, validation, storage, output

- [x] 2.1 Add `CommentInput` to `TargetInput`, pass comments to validation as a map by account (`validate_with_comments`, leaving `Candidate` unchanged), and carry them through the `publish-now` re-save path; verify the JSON schema of `schedule-post` lists `targets[].comment.text`
- [x] 2.2 Create `src/core/comments.rs` with link parsing (`{link:<ref>}`), ref resolution against a post's targets, and the assumed-length substitution; verify unit tests for account and connector refs, unknown, ambiguous and self refs, and X counting a link as 23
- [x] 2.3 Validate comments in `validate_targets`: unsupported connector, empty text, length by `count_comment`, link problems, and connector problems and warnings at `targets[<acc>].comment.text`; also report comment counts in `TargetReport`; verify validation tests for each problem
- [x] 2.4 Save, replace and delete comment rows in `posts::save`, refuse a changed comment once it is posting or posted, and let a comment on a published target be added, replaced or removed until then, and add `comment` to the `Target` output; poke the scheduler on `cancel_target`; verify posts tests cover save, edit, removal and lock

## 3. Scheduling comments

- [x] 3.1 Implement `comments::promote` (waiting to scheduled or cancelled, with waiting reasons), the claim, the run with all outcome branches, and `retry`; wire promotion and claiming into `Scheduler::dispatch`, comment leases into `expire_leases` and recovery, and comment times into `next_wake`; verify scheduler tests in `src/scheduler_tests.rs` with the fake connector: posted after own target, waits for linked target and then has the resolved address, cancelled with a linked target, failed comment leaves the target published, rate limit reschedules, credentials refresh once, lost answer after restart needs attention, processing waits, a lost answer while sending needs attention, a site link waits until the page answers
- [x] 3.2 Add the `retry-comment` operation in `src/ops/defs.rs`, list it in `docs/cli.md`, and describe comments and `retry-comment` in `skills/sendcast/SKILL.md`; verify `cargo test --test cli_binary` and `--test skill_file` pass

## 4. Connectors

- [x] 4.1 Fake connector: comment rules and `POST /posts/{id}/comments` against the stand-in (`testing::fake_platform`); verify by the scheduler tests in 3.1
- [x] 4.2 X: reply to the last part of the target's thread, X counting with the long-post limit, and the link-price note on the comment; verify with X stand-in tests (request body, address, refusal clears `sending`); document in `docs/connectors/x.md`
- [x] 4.3 LinkedIn and LinkedIn Page: `socialActions/{urn}/comments` as person or organization, the opt-in comment permission (`SENDCAST_LINKEDIN_COMMENTS`) recorded at login and checked at validation, comment address, explained refusals; verify with stand-in tests for both actors; document in `docs/connectors/linkedin.md` and `docs/connectors/linkedin-page.md`
- [x] 4.4 YouTube: wait while processing, `commentThreads` insert, comment address, made-for-kids and private-video problems, `commentsDisabled` hint; verify with stand-in tests for processing, a posted comment and a disabled one; document in `docs/connectors/youtube.md`

## 5. Web screens

- [x] 5.1 Composer: the comment field per supporting card, its counter, problems and warnings, "Insert link to …" buttons, the preview with account names, comment state, reason, link and "Retry comment" on an edited post; switch the compose boot to declarations; verify with a new `tests/browser/comments.spec.mjs`
- [x] 5.2 Calendar list: the comment's state beside its target; verify with a web test in `src/web/tests.rs`

## 6. Demo and integration checks

- [x] 6.1 `examples/test_instance.rs --comments`: X, LinkedIn, LinkedIn Page and YouTube stand-ins with publish and comment endpoints, plus `GET /_received`; verify the browser test from 5.1 publishes to X and the site and sees the X reply with the site's address
- [x] 6.2 Run the whole suite (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, the browser tests) and confirm earlier features still pass
- [x] 6.3 Record `docs/demo/post-comments.gif` (about 15 s, under 3 MB) of writing a post for X and the site with a linked comment and seeing the comment posted with the site's address

## Workflow follow-up

- Open the pull request with the GIF and a Mermaid diagram of the comment flow.
- Archive the change and sync the specs after review.
