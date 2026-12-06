# Tasks

## 1. Project setup

- [x] 1.1 Create the Rust crate `sendcast` with the module layout from design decision 1, add the AGPL-3.0 `LICENSE`, a `.gitignore` and a short `README.md`; verify `cargo build` succeeds and `sendcast --version` prints a version
- [x] 1.2 Add the core dependencies (tokio, axum, reqwest with rustls, rusqlite bundled, serde, schemars, askama, clap) with only the features in use; verify `cargo build --release` succeeds and record the release binary's size in `docs/footprint.md`
- [x] 1.3 Add CI (GitHub Actions) that runs `cargo fmt --check`, `cargo clippy` and `cargo test` on every push; verify a pushed commit shows all three passing
- [x] 1.4 Add configuration loading (data directory, listening address, public address, time zone, grace period, storage limit) from environment variables with defaults, documented in `docs/configuration.md`; verify unit tests cover defaults and overrides

## 2. Storage and secrets

- [x] 2.1 Implement the SQLite store (WAL mode, capped cache, one writer and a reader pool) with embedded numbered migrations and the tables from design decision 2; verify a test opens an empty directory, migrates, and reopens without re-running migrations
- [x] 2.2 Implement the vault (key file created at first start with owner-only permissions, or key from the environment; authenticated encryption per value); verify tests cover round trip, a wrong key and a tampered value
- [x] 2.3 Implement the log filter that drops authorization headers and secret fields; verify a test logs a request with a token and the output does not contain it
- [x] 2.4 Implement the `backup` command that writes a consistent copy of the database while the instance runs, and document the files of an instance in `docs/backup.md`; verify a test backs up during writes and the copy opens cleanly

## 3. Connector contract and operations

- [x] 3.1 Define the connector trait, descriptor, options schema, progress and the four error classes from design decision 3, plus the static registry; verify a test fails when a registered connector's descriptor is incomplete
- [x] 3.2 Build a fake connector and a reusable stand-in HTTP server for platform tests; verify a test publishes through the fake connector with no network access
- [x] 3.3 Implement the operation registry (name, description, input and output types, example, handler) and the single error shape (`code`, `path`, `message`, `hint`) that collects all validation errors; verify a test submits two problems and receives both
- [x] 3.4 Implement declaration-based validation (text limits, media kinds, counts and sizes, unknown options) plus the connector's own `validate`; verify tests for too-long text, an unknown option and a valid post
- [x] 3.5 Write `docs/connectors/authoring.md`, the guide to adding a connector, using the fake connector as the worked example; verify every code sample in it compiles as a doc test

## 4. Posts, groups and accounts core

- [x] 4.1 Implement posts and targets (shared content, per-target override, one target per account, the nine target states, the derived post summary); verify tests for the override, the duplicate account and the mixed-outcome summary scenarios in `specs/posts/spec.md`
- [x] 4.2 Implement drafts, editing, rescheduling and cancelling with the state rules, and reject times without an offset; verify tests for each scenario in `specs/posts/spec.md`
- [x] 4.3 Implement account groups (create, rename, delete, membership, expansion at post creation, empty-group error); verify tests for each scenario in `specs/account-groups/spec.md`
- [x] 4.4 Implement accounts and platform app keys (store encrypted, list without secrets, health states, check, disconnect with confirmation count); verify tests for the storage, listing and disconnect scenarios in `specs/accounts/spec.md`
- [x] 4.5 Implement the browser-login flow shared by OAuth connectors (state stored with expiry, redirect address built from the public address, callback, errors mapped to setup steps); verify a test completes a login against the stand-in server and a test for a redirect mismatch shows the address to register

## 5. Scheduler

- [x] 5.1 Implement the single-timer scheduler with atomic claims and at most two targets publishing at once; verify a test with two schedulers on one data directory publishes a due target exactly once
- [x] 5.2 Implement the retry rules, the one-refresh rule for credential errors and manual retry; verify tests for each scenario under "Temporary failures are retried" and "Expired credentials trigger one refresh"
- [x] 5.3 Implement processing polls with the connector's time limit; verify tests for the ready and the timed-out scenarios
- [x] 5.4 Implement start-up recovery (interrupted targets, the grace period for overdue targets); verify tests for short downtime, long downtime and a stop during upload
- [x] 5.5 Implement token refresh ahead of expiry and the `reconnect_soon` warning; verify tests for both scenarios in `specs/accounts/spec.md`
- [x] 5.6 Verify an idle instance with nothing scheduled makes no timer wake-ups for 10 minutes in a test with a mocked clock

## 6. Media

- [x] 6.1 Implement streamed upload to a temporary file with hashing, content-based type detection and storage under the hash; verify tests for the wrong-extension and unsupported-file scenarios
- [x] 6.2 Implement image dimension and video duration reading from file headers without decoding whole files; verify tests against sample JPEG, PNG, WebP, MP4 and MOV files
- [x] 6.3 Implement the bounded chunk reader used by connectors and staging from a path or a web address; verify a test reads a 200 MB generated file while the process's memory stays flat
- [x] 6.4 Implement alternative text, sign-in protected media serving, the storage limit and the daily cleanup; verify tests for each remaining scenario in `specs/media/spec.md`

## 7. Access and sign-in

- [x] 7.1 Implement first start (create data, print address and one-time setup link) and the setup screen (password, time zone); verify tests for the first-start, second-start and setup-without-link scenarios
- [x] 7.2 Implement password sign-in with Argon2id, sessions, sign-out and the growing delay after failures; verify tests for the wrong-password and sign-out scenarios
- [x] 7.3 Implement API tokens (create, name, list, revoke; shown once, stored hashed) and token or session checks on every API route; verify tests for the revoked-token and no-token scenarios
- [x] 7.4 Implement the local-only default, the explicit listen setting with its start-up warning, cookie settings from the public address and origin checks on state-changing requests; verify tests for the default-start, exposed-without-https and forged-request scenarios
- [x] 7.5 Write `docs/security.md` with the limits listed in `specs/instance-access/spec.md` and the recommended setups, and link it from the settings screen with the current listening address; verify the settings screen test finds the link and both values

## 8. HTTP API and CLI

- [x] 8.1 Generate the HTTP routes under `/api/v1` and the OpenAPI document from the operation registry; verify a test checks every registered operation has a route and appears in the document
- [x] 8.2 Define the operations for posts, drafts, validation, publishing, retry, cancel, accounts, groups, media staging, connectors and status; verify a test compares the list with the web screen actions and finds none missing
- [x] 8.3 Generate the CLI commands from the registry (JSON on standard output, JSON errors on standard error, non-zero exit on failure, `tools` and `help <command>`); verify tests for the successful, failed, discovery and help scenarios in `specs/agent-interface/spec.md`
- [x] 8.4 Implement remote mode (`SENDCAST_URL` and `SENDCAST_API_TOKEN` from the environment or a protected file, token refused as an argument) and local mode without a scheduler; verify tests for both modes and the token-as-argument scenario
- [x] 8.5 Implement `@file` text inputs and `stage-media` from a path or a web address with streamed upload to a remote instance; verify tests for the text-from-file and stage-and-attach scenarios
- [x] 8.6 Write `skills/sendcast/SKILL.md` and `docs/cli.md`; verify a test runs every command in the skill file against a test instance and each succeeds

## 9. Web screens

- [x] 9.1 Build the page shell, embedded styles and scripts, sign-in and the first screen with targets and accounts that need attention; verify a browser test loads it with all other network access blocked
- [x] 9.2 Build the accounts screens (platform app keys, guided connection with the redirect address to copy, check, disconnect) driven by connector declarations; verify a browser test connects an account of the fake connector from start to finish
- [x] 9.3 Build the groups screen (create, rename, delete, membership); verify a browser test for the add-account-to-group scenario
- [x] 9.4 Build the composer: account and group selection, shared text, media upload with progress, schedule, publish now and save draft; verify browser tests for the schedule-to-a-group and save-a-draft scenarios
- [x] 9.5 Add per-target own content, connector-declared option fields, thread parts, live counters and errors from the validation operation, and the plain preview; verify browser tests for the different-text, site-fields, thread, over-the-limit and blocked-schedule scenarios
- [x] 9.6 Build the calendar (month and list views, filters by account and group, open in composer, target states with retry); verify browser tests for the scenarios under "Calendar of posts"
- [x] 9.7 Verify the composer on a 390-pixel-wide screen: a post can be written, given media and scheduled without horizontal scrolling

## 10. LinkedIn connector

- [x] 10.1 Confirm the login products and scopes, the Posts API version header, the image and video upload steps and their limits against LinkedIn's current documentation, and write `docs/connectors/linkedin.md` with the setup steps for a person's own app; verify the document cites the pages it was checked against with the date
- [x] 10.2 Implement the descriptor, login, account lookup, refresh when a token is issued and the `reconnect_soon` path; verify stand-in tests for the connect, missing-product and no-refresh-token scenarios
- [x] 10.3 Implement text and image posts with alternative text and the mixed-media validation; verify stand-in tests for the text, too-long, single-image, several-images and video-plus-image scenarios
- [x] 10.4 Implement video posts (upload in parts with saved progress, finalise, poll, then create the post); verify stand-in tests for the video-post and video-rejected scenarios, and for a restart in the middle of the upload
- [ ] 10.5 Publish one text post, one image post and one video post to a real LinkedIn profile and record the results in `docs/connectors/linkedin.md`

## 11. X connector

- [x] 11.1 Confirm the login scopes, the post and media upload endpoints, the counting rules and the current access levels against X's current documentation, and write `docs/connectors/x.md` with the setup steps for a person's own app; verify the document cites the pages it was checked against with the date
- [x] 11.2 Implement the descriptor, the login with PKCE and refresh with replaced refresh tokens saved in one transaction; verify stand-in tests for the connect, cannot-post and renewed-twice scenarios
- [x] 11.3 Implement X's weighted length counting with the long-posts account flag; verify the published test vectors for the counting rules pass, including the link scenario
- [x] 11.4 Implement single posts and hand-written threads with per-part validation, saved progress per part, the `partial` state and continue-on-retry; verify stand-in tests for each scenario under the thread requirements
- [x] 11.5 Implement image and video upload (chunked upload, status poll) for posts and thread parts; verify stand-in tests for the four-images, video and five-images scenarios
- [ ] 11.6 Publish one post, one three-part thread, one image post and one video post to a real X account and record the results in `docs/connectors/x.md`

## 12. git-site connector

- [x] 12.1 Confirm the fine-grained token permissions, the Git Data API steps and the size limit for a single file against GitHub's current documentation, and write `docs/connectors/git-site.md` with the setup steps and the author's site as the worked layout; verify the document cites the pages it was checked against with the date
- [x] 12.2 Implement the descriptor, the connection check (read and write on the repository) and the layout settings with placeholder validation and a "test connection" that shows the paths of a sample article; verify stand-in tests for the connected, cannot-write, own-layout and unknown-placeholder scenarios
- [x] 12.3 Implement the article fields (title, slug from title, description, tags, cover, date) and the header template filled through a YAML encoder; verify tests for the slug, missing-title, header-filled and special-characters scenarios
- [x] 12.4 Implement publishing as one commit (streamed base64 blobs, tree, commit, branch move, rebuild when the branch moved, never forced) with the per-file size limit and the existing-file check and update mode; verify stand-in tests for each scenario under the commit, size-limit and overwrite requirements
- [x] 12.5 Implement "insert into text" for images and video in the composer using the site's public media prefix; verify a browser test inserts a video element with the expected address
- [ ] 12.6 Publish one article with an image and a video to a test branch of the author's site repository, build the site locally from that branch, and record the result in `docs/connectors/git-site.md`

## 13. Footprint and releases

- [x] 13.1 Write the memory measurement script (1,000 posts idle for 10 minutes; a 500 MB video uploaded and published to a stand-in) and run it in CI on Linux; verify it fails when the budget in `specs/resource-footprint/spec.md` is exceeded and publish the numbers in `docs/footprint.md`
- [ ] 13.2 Add release builds for 64-bit ARM Linux and x86-64 Linux (static), macOS ARM, and a two-architecture container image; verify a tagged release produces all artifacts
- [ ] 13.3 Add the install script, the systemd unit and the Tailscale Serve steps to `docs/install.md`, and expand `README.md` with a five-minute quick start; verify a fresh Linux machine reaches the setup screen by following the quick start alone

## 14. End-to-end check on the author's instance

- [x] 14.1 Install the ARM release on the Raspberry Pi as a systemd service, publish it with Tailscale Serve and complete the first-run setup; verify the setup screen opens from another device on the private network and idle memory on the Pi is within the budget
- [ ] 14.2 Connect the LinkedIn account, the X account and the site repository, and create the groups; verify each account reports `ok`
- [ ] 14.3 From the composer, schedule one post to a group with a different text on X; verify every target is published at its time with its own content
- [ ] 14.4 From the Hermes agent with the CLI and the skill file, stage an image, validate and schedule a post; verify it is published and the agent's transcript contains no token
- [ ] 14.5 Restart the service while a video target is uploading; verify nothing is published twice and the target's state matches `specs/scheduling/spec.md`

## Workflow follow-up

- Stop the Postiz project on Railway after group 14 passes, keeping its data until then.
- Archive this change once the review is done.
