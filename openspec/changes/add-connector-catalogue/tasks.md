# Tasks

Every connector task follows the rules in `docs/connectors/authoring.md` (save progress after each step that changes the platform; classify every error) and design decision 6. "Confirm" tasks read the platform's current documentation and the Postiz and siar code for that platform (behaviour only, no code copied) and write the guide's sections; "stand-in tests" run with no network access.

## 1. Foundation: labels, guides and the ban

- [x] 1.1 Add `verification`, `references` and `hosts` to the declaration and require them in `missing_parts`; label LinkedIn and X verified and git-site unverified, and fill their references and hosts; verify `every_builtin_declaration_is_complete` passes and a declaration without hosts is caught
- [x] 1.2 Add `src/connectors/banned.rs` with the banned names and host suffixes from design decision 8 and a test over every registered connector's id, name, hosts, developer portal and address defaults; verify a test connector declaring `api.vk.com` makes it fail and the built-in connectors pass
- [x] 1.3 Add the guide test: guide file exists, the seven sections are present in order, the "Set up" step count equals `setup_steps`, and the label agrees with "First real posts"; verify it fails on a guide missing "Before you start" and on a verified label without a recorded post
- [x] 1.4 Restructure `docs/connectors/linkedin.md`, `x.md` and `git-site.md` into the seven sections, keeping their content; verify the guide test passes for all three
- [x] 1.5 Write `docs/connectors/README.md` (index table and "Never supported" section) and the index test that every built-in connector has a row with its declared label; verify the test passes with three rows and fails when a row is removed
- [x] 1.6 Show the verification label in `list-connectors`, the connection screen (with "Before you start" before the setup steps) and account details; verify the scenarios under "Connector listings carry the verification label", "The connection screen shows the verification label and limits first" and "Accounts of unverified connectors say so"
- [x] 1.7 Update `docs/connectors/authoring.md` with the label, references, hosts, guide sections and the ban; verify `cargo test --doc` passes with the new declaration fields in its examples

## 2. Chat connectors

- [x] 2.1 Confirm Telegram, Discord and Slack and write `docs/connectors/telegram.md`, `discord.md` and `slack.md` with index rows; verify the guide and index tests pass for all three
- [x] 2.2 Implement the Telegram connector (bot and chat check, text, album up to 10, caption limit); verify stand-in tests for every scenario under the Telegram requirements in `specs/chat-connectors/spec.md`
- [x] 2.3 Implement the Discord connector (webhook check, text, attachments, display name, forum thread title); verify stand-in tests for every Discord scenario, including a deleted webhook reported as a credentials error
- [x] 2.4 Implement the Slack connector (bot and channel check, external file upload flow, rate-limit wait); verify stand-in tests for every Slack scenario

## 3. Open network connectors (without Nostr)

- [x] 3.1 Confirm Bluesky and write `docs/connectors/bluesky.md` with its index row; implement login with app password, session renewal, grapheme counting, rich-text facets, images and video with alternative text, and threads with `partial`; verify stand-in tests for every Bluesky scenario
- [x] 3.2 Confirm Mastodon and write `docs/connectors/mastodon.md` with its index row; implement login with server address and token, reading the server's limits at connect, statuses with media, video processing wait, threads, visibility, content warning and language; verify stand-in tests for every Mastodon scenario including the longer server limit
- [x] 3.3 Confirm Lemmy and write `docs/connectors/lemmy.md` with its index row; implement login, posts with required title, link and image, and community as a typed value; verify stand-in tests for the no-title scenario and a published post
- [x] 3.4 Confirm Farcaster through Neynar and write `docs/connectors/farcaster.md` (paid plan noted in "Before you start") with its index row; implement connect with API key and signer, casts with embeds, threads and channel; verify stand-in tests for the signer-not-approved scenario, a cast and a thread

## 4. Blog connectors (credentials)

- [x] 4.1 Add the shared article handling (required title, markdown body, conversion to HTML where the platform needs it); verify unit tests for headings, lists, links and code blocks
- [x] 4.2 Confirm WordPress and write `docs/connectors/wordpress.md` with its index row; implement login with application password, posts with status, categories, tags, excerpt and featured image; verify stand-in tests for every WordPress scenario
- [x] 4.3 Confirm DEV and write `docs/connectors/dev.md` with its index row; implement API key login with Forem address, articles with tags (at most 4), canonical address, series and draft; verify stand-in tests for every DEV scenario
- [x] 4.4 Confirm Hashnode and write `docs/connectors/hashnode.md` with its index row; implement token and publication check, articles with typed tags, subtitle, canonical address and cover; verify stand-in tests for every Hashnode scenario
- [x] 4.5 Confirm Medium and write `docs/connectors/medium.md` (no new tokens noted in "Before you start") with its index row; implement token login and stories with tags, canonical address, status and publication; verify stand-in tests for every Medium scenario
- [x] 4.6 Confirm Listmonk and write `docs/connectors/listmonk.md` with its index row; implement login, campaigns with subject and typed lists, sent or draft; verify stand-in tests for every Listmonk scenario

## 5. Community connectors (credentials)

- [x] 5.1 Confirm Skool and write `docs/connectors/skool.md` ("Before you start" states no public API, the cookie and the account risk; "Set up" says which cookie values to copy and how) with its index row; implement cookie connect and check, posts with title, text and images to a typed group and category; verify stand-in tests for every Skool scenario
- [x] 5.2 Confirm Moltbook and write `docs/connectors/moltbook.md` with its index row; implement API key connect with the claimed-agent check and posts with title and text to a typed community; verify stand-in tests for every Moltbook scenario
- [x] 5.3 Run the memory measurement with every connector from groups 2 to 5 registered; verify it stays within the budget in `resource-footprint` and record the numbers in `docs/footprint.md`

## 6. Contract additions

- [x] 6.1 Add the app family to the declaration and look up app keys by family in `core/accounts.rs` and the app-keys form, listing the family's connectors before keys change; verify tests for the keys-reused, keys-changed and existing-keys-kept scenarios in `specs/accounts/spec.md`
- [x] 6.2 Add the `choices` method, the `x-choices` schema mark, the list-option-values operation (API and CLI) and validation against fetched values; verify tests for every scenario under "An option can take its values from the platform" and "An agent can list an option's platform values" using the fake connector
- [x] 6.3 Show options with platform values as lists in the composer, with typed values when the list cannot be fetched; verify browser tests for the choose-a-board and values-unavailable scenarios with the fake connector
- [x] 6.4 Add migration `0002` with `pending_logins`, the choose-accounts flag, the choice screen and the list-pending-logins and pick-accounts operations; verify tests for every scenario under "The person chooses which found accounts to save", "Choose accounts after a login" and "An agent can finish an account choice", including the 15-minute expiry and no credentials in output
- [x] 6.5 Add the document media kind (PDF signature, size, document rules in media rules, mixed-media checks); verify tests for every scenario in `specs/media/spec.md`
- [x] 6.6 Add document carousels to the LinkedIn profile connector with the `document_title` option; verify stand-in tests for the document-post and document-with-video scenarios and update `docs/connectors/linkedin.md`
- [x] 6.7 Switch the typed options of Lemmy, Hashnode, Listmonk, Skool and Moltbook to platform values, and add documents to Telegram, Discord and Slack; verify each connector's stand-in tests for listing values and for a document attachment
- [x] 6.8 Show non-blocking connector warnings next to their target in the composer; verify a browser test with the fake connector's warning
- [x] 6.9 Document the new operations in `docs/cli.md`, `docs/connectors/authoring.md` and `skills/sendcast/SKILL.md`; verify the skill-file test runs the new commands against a test instance
- [x] 6.10 Add signed public media links (`src/links.rs`, `MediaRules.public_links`, `PublishCx.links`, the `/public/media/...` route, refusal without an https public address) and move Instagram, Threads, TikTok photo posts and Google Business Profile images onto them; verify the link, expiry, forgery and validation tests and each connector's stand-in tests

## 7. Meta connectors

- [x] 7.1 Confirm the Meta app setup, permissions, Graph API version, token exchange and renewal for each connector, including whether Instagram Login shares the Meta app, and write `docs/connectors/meta.md` plus `facebook-page.md`, `instagram.md` (both logins) and `threads.md` with index rows; verify the guide and index tests pass
- [x] 7.2 Add the shared Meta client (version pin, token exchange, renewal, container polling, error mapping); verify unit tests for the error mapping and the renewal scenario
- [x] 7.3 Implement the Facebook Page connector (login, Page choice, text, images, feed video and reel, link, first comment); verify stand-in tests for every Facebook scenario in `specs/meta-connectors/spec.md`
- [x] 7.4 Implement the two Instagram connectors (professional account check, feed post, carousel, reel, first comment, processing failure); verify stand-in tests for every Instagram scenario for both logins
- [x] 7.5 Implement the Threads connector (login, text, media, carousel, threads with `partial`, reply control, renewal); verify stand-in tests for every Threads scenario

## 8. Google connectors

- [x] 8.1 Confirm the Google project setup, scopes, offline access, the testing-mode seven-day limit, the YouTube audit and Business Profile API access, and write `docs/connectors/google.md`, `youtube.md` and `google-business.md` with index rows; verify the guide and index tests pass
- [x] 8.2 Add the shared Google client (refresh, resumable upload with saved offset); verify unit tests for the testing-mode refresh refusal and for resuming from the last confirmed byte
- [x] 8.3 Implement the YouTube connector (channel choice, resumable upload, title, description, tags, privacy, category, made-for-kids, thumbnail, playlist values, audit warning); verify stand-in tests for every YouTube scenario including a restart mid-upload
- [x] 8.4 Implement the Google Business Profile connector (location choice, local post, image, call to action); verify stand-in tests for every Google Business Profile scenario

## 9. Other OAuth connectors

- [x] 9.1 Confirm LinkedIn Company Page (including that the Community Management API needs its own app) and write `docs/connectors/linkedin-page.md` with its index row; implement Page choice and publishing of text, images, video and document carousels with the profile connector's recovery rules; verify stand-in tests for every scenario in `specs/linkedin-page-connector/spec.md`
- [x] 9.2 Confirm TikTok and write `docs/connectors/tiktok.md` with its index row; implement login and renewal, privacy levels from the creator info as platform values, video upload in pieces, photo posts, creator options, processing poll and daily-limit errors; verify stand-in tests for every scenario in `specs/tiktok-connector/spec.md`
- [x] 9.3 Confirm Pinterest and write `docs/connectors/pinterest.md` with its index row; implement login and renewal, board values, image, carousel and video pins with processing wait; verify stand-in tests for every scenario in `specs/pinterest-connector/spec.md`
- [x] 9.4 Confirm Reddit and write `docs/connectors/reddit.md` with its index row; implement login, subreddit and flair values, text, link and image posts, required-flair check; verify stand-in tests for every Reddit scenario
- [x] 9.5 Confirm Tumblr and write `docs/connectors/tumblr.md` with its index row; implement login, blog choice, text, image and video posts with tags; verify stand-in tests for every Tumblr scenario
- [x] 9.6 Confirm Dribbble (including upload access, and checking Postiz's token renewal against Dribbble's docs) and write `docs/connectors/dribbble.md` with its index row; implement login and shots with title, image, description and tags; verify stand-in tests for every Dribbble scenario
- [x] 9.7 Confirm Whop and write `docs/connectors/whop.md` with its index row; implement login, forum values from the account's companies and forum posts with images; verify stand-in tests for every Whop scenario
- [x] 9.8 Confirm MeWe and write `docs/connectors/mewe.md` (key approval noted in "Before you start") with its index row; implement MeWe's browser login with the app id and API key as app keys, the pending-approval case, and timeline and group posts with images; verify stand-in tests for every MeWe scenario
- [x] 9.9 Confirm Twitch and Kick and write `docs/connectors/twitch.md` and `kick.md` (chat messages stated first) with index rows; implement login and renewal, chat messages and Twitch announcements; verify stand-in tests for every scenario in `specs/streaming-connectors/spec.md`
- [ ] 9.10 Run the memory measurement with every connector so far registered; verify it stays within budget and record the numbers in `docs/footprint.md`

## 10. Nostr

- [x] 10.1 Confirm Nostr (event format, signing, relay messages) and write `docs/connectors/nostr.md` with its index row; verify the guide and index tests pass
- [x] 10.2 Add the signing and websocket dependencies and implement key import (`nsec` and hex), local signing, sending to every relay with per-relay results, threads and media links; verify stand-in tests against a local relay for every Nostr scenario and a test that the key never appears in requests or logs
- [ ] 10.3 Run the memory measurement and record the binary size with Nostr added; verify both stay within the budget in `resource-footprint`

## 11. Integration

- [ ] 11.1 Run the full test suite with no network access; verify every connector's publishing path runs against its stand-in and all tests pass
- [x] 11.2 From the composer, schedule one post to the fake connector plus one account each of a credentials connector, a connector with platform values and a connector with an account choice, all against stand-ins; verify every target is published with its own content
- [x] 11.3 Check `docs/connectors/README.md` against `list-connectors`; verify 34 connectors are listed, LinkedIn and X are verified, every other connector is unverified, and the "Never supported" section is present

## Workflow follow-up

- Archive `bootstrap-sendcast` before this change, so the `media` delta's MODIFIED requirement and the other deltas apply to existing specs.
- A connector moves to verified only when someone records real posts in its guide; that is outside this change.
