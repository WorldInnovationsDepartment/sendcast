# Proposal

## Why

Sendcast publishes to three places: a LinkedIn profile, X and a git-hosted site. Someone moving from Postiz or siar today loses most of the networks they post to, so the first question a new user asks, "does it post to mine?", is usually answered "no". Postiz runs about thirty platform integrations in production and siar has worked through most of the same platforms in Rust, so the platform behaviour each connector needs is already known and can be checked before it is written.

## What Changes

- **31 new connectors**, written from scratch against the platforms' own documentation. Postiz (production) and siar are read to confirm what works on each platform: endpoints, upload order, limits and odd cases. No code is copied from either.
  - Chat: Telegram, Discord, Slack.
  - Open networks: Bluesky, Mastodon, Lemmy, Nostr, Farcaster.
  - Blogs and newsletters: WordPress, DEV, Hashnode, Medium, Tumblr, Listmonk.
  - Meta: Facebook Page, Instagram through a Facebook Page, Instagram with Instagram Login, Threads.
  - Google: YouTube, Google Business Profile.
  - LinkedIn Company Page, TikTok, Pinterest.
  - Communities: Reddit, Skool, MeWe, Whop, Moltbook, Dribbble.
  - Streaming channels: Twitch, Kick.
- **Every connector carries a verification label.** `verified` means real posts from a Sendcast instance are recorded in its guide; `unverified` means it is built from the platform's documentation and the studied reference and passes its stand-in tests. The label is shown in the connection flow, in `list-connectors` and in the guides. The connectors in this change ship `unverified`; the author does not test them live. A connector becomes `verified` when someone records real posts.
- **A setup guide for every connector, checked by a test.** A connectors index lists each platform with its login type, what the person needs, the setup time, any platform review that limits it and its verification label. Each guide has fixed sections and opens with what can stop or limit the person before they start. A build test fails when a connector's guide is missing or lacks a section. Platforms that share one developer app (Meta, Google) share one setup page.
- **Russian platforms are never supported.** VKontakte (included in Postiz) and every other Russian platform (Odnoklassniki, Dzen, Rutube, Mail.ru and others) will never be part of Sendcast. The connectors index states this as project policy, and a build test fails if a registered connector's identifier or API host belongs to one of them.
- **Connector contract additions** needed by platforms in this list:
  - one developer app shared by several connectors (one Meta app for Facebook, both Instagram logins and Threads; one Google project for YouTube and Google Business Profile);
  - option values fetched from the platform for an account (Pinterest board, Reddit subreddit and flair, YouTube playlist, Hashnode tags);
  - a choice of accounts after a login that finds several (Facebook Pages, LinkedIn Pages, Google Business locations);
  - PDF documents as a media kind (LinkedIn carousels).
- **Scope reversal.** The first change listed LinkedIn Company Pages, WordPress and "other connectors" as out of scope. This change brings them in on purpose.
- **Platforms with known limits are included and labelled, not left out.** The guides say so plainly:
  - Skool has no public API; the connector uses a session cookie the person copies from their browser. Skool may treat this as a breach of its terms and act against the account.
  - MeWe needs an app id and API key that MeWe issues; approval for individuals is not guaranteed.
  - Dribbble only lets approved apps upload shots; the guide says how to ask for upload access.
  - Medium no longer issues integration tokens to new users; only people who already hold one can connect.
  - Twitch and Kick send a message or announcement to the person's channel chat, not a post.
  - YouTube, TikTok, Pinterest, LinkedIn Company Page and Google Business Profile limit what an app can do until the platform reviews it (for example, YouTube uploads stay private and TikTok posts are visible only to the author).
  - Farcaster goes through Neynar, which may need a paid plan.

## Capabilities

### New Capabilities

- `connector-guides`: the connectors index, the required sections of each guide, shared setup pages, and the test that keeps guides complete.
- `chat-connectors`: publishing to Telegram chats and channels, Discord through webhooks, and Slack channels.
- `open-network-connectors`: publishing to Bluesky, Mastodon, Lemmy, Nostr and Farcaster.
- `blog-connectors`: publishing articles and posts to WordPress, DEV, Hashnode, Medium, Tumblr and Listmonk campaigns.
- `meta-connectors`: publishing to Facebook Pages, Instagram (both logins) and Threads through one Meta app.
- `google-connectors`: publishing videos to YouTube and posts to Google Business Profile locations through one Google project.
- `linkedin-page-connector`: publishing to LinkedIn Company Pages the person administers.
- `tiktok-connector`: publishing videos and photo posts to TikTok.
- `pinterest-connector`: publishing pins to a chosen board.
- `community-connectors`: publishing to Reddit, Skool, MeWe, Whop, Moltbook and Dribbble.
- `streaming-connectors`: sending channel messages and announcements to Twitch and Kick.

### Modified Capabilities

These capabilities are defined by the `bootstrap-sendcast` change, which must be archived into `openspec/specs/` before this change is archived.

- `connector-contract`: adds the verification label and studied reference to every declaration, the shared developer app, options whose values come from the platform, and the rule and test that no Russian platform is ever registered.
- `accounts`: app keys stored once per shared developer app; choosing which of the accounts found by a login to save.
- `media`: PDF documents as a third media kind, with their own size and count rules.
- `web-composer`: option fields filled from the platform, the verification label on the connection screen, and the account choice screen after a login.
- `agent-interface`: commands to list an option's values for an account and to pick accounts after a login; the verification label in `list-connectors`.
- `linkedin-connector`: the LinkedIn profile connector also publishes one PDF document as a carousel.

## Impact

- Code: `src/connectors/` gains one module per connector (or per platform family); `src/connectors/mod.rs` gains the contract additions; `src/core/accounts.rs` and `src/core/oauth.rs` gain shared app keys and the account choice; `src/media.rs` gains the document kind; `src/links.rs` gives signed public links to media for platforms that fetch files; a new migration adds pending login choices and the document kind.
- Dependencies: Nostr needs Schnorr signing over secp256k1 (a pure-Rust crate) and a websocket client. The memory measurement must still pass with them.
- Documentation: `docs/connectors/` gains an index, two shared setup pages (Meta, Google) and one guide per connector. Each built-in connector's declaration points to its guide.
- Footprint: binary size grows with each connector. The memory budget in `resource-footprint` is unchanged and is re-measured after each group of connectors.
- External systems: each person who runs Sendcast still brings their own developer apps and keys for each platform.
