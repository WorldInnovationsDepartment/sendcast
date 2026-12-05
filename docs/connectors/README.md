# Connectors

Each row is one platform Sendcast publishes to. Pick a platform, check what it needs before you start, then follow its guide. Every guide opens with what can stop or limit you on that platform.

**Verification label.** *Verified* means real posts published from a Sendcast instance are recorded in the guide. *Not yet verified in Sendcast* means the connector is built from the platform's documentation and the reference implementations that publish to it in production, and passes its tests against a local stand-in, but nobody has yet recorded real posts with it. A connector becomes verified when someone does.

| Connector | Login | What you need | Setup time | Platform review | Label |
|---|---|---|---|---|---|
| [LinkedIn](linkedin.md) | Browser login with your own app | A LinkedIn developer app associated with a Company Page you administer | 15 min | None for personal posts | Verified |
| [X](x.md) | Browser login with your own app | An X developer app with credits or a plan that allows posting | 15 min | None; X charges per request | Verified |
| [Site (git)](git-site.md) | Token | A static site in a GitHub repository and a fine-grained token | 10 min | None | Not yet verified in Sendcast |
| [WordPress](wordpress.md) | Site address, username and application password | A WordPress 5.6+ site over HTTPS with application passwords available | 5 min | None | Not yet verified in Sendcast |
| [DEV](dev.md) | API key (and Forem site address) | A DEV or other Forem account and an API key | 2 min | None | Not yet verified in Sendcast |
| [Skool](skool.md) | Browser session cookie | A Skool account in a group you can post to, and the `auth_token` and `client_id` cookies copied from your browser; no public API, and Skool may act against the account | 5 min | None; unofficial access | Not yet verified in Sendcast |
| [Moltbook](moltbook.md) | API key | An AI agent registered on Moltbook and claimed by its owner, and its API key | 10 min | The owner must claim the agent; one post every 30 minutes | Not yet verified in Sendcast |
| [Telegram](telegram.md) | Bot token and chat | A Telegram bot from @BotFather that is an admin of your channel or group | 5 min | None | Not yet verified in Sendcast |
| [Discord](discord.md) | Webhook address | A webhook in the channel (needs the Manage Webhooks permission) | 5 min | None | Not yet verified in Sendcast |
| [Slack](slack.md) | Bot token and channel id | A Slack app installed in your workspace, its bot invited to the channel | 10 min | None; a workspace admin may need to approve the app | Not yet verified in Sendcast |
| [Bluesky](bluesky.md) | Handle and app password | A Bluesky account (bsky.social or your own PDS) and an app password | 2 min | None; video needs a verified email | Not yet verified in Sendcast |
| [Farcaster](farcaster.md) | API key and signer | A Neynar API key (may need a paid plan) and a signer approved by your Farcaster account | 30 min | None; Neynar plan and credits | Not yet verified in Sendcast |
| [Mastodon](mastodon.md) | Server address and access token | An account on any Mastodon server and an access token from its Development settings | 5 min | None | Not yet verified in Sendcast |
| [Lemmy](lemmy.md) | Server address, username or email and password | An account on any Lemmy server that may post in the community | 5 min | None | Not yet verified in Sendcast |
| [LinkedIn Company Page](linkedin-page.md) | Browser login with your own app | A LinkedIn app approved for the Community Management API (registered organisations only), separate from the profile app, and an admin role on the Page | 30 min, plus LinkedIn's review | Community Management API review; Development tier limits | Not yet verified in Sendcast |
| [TikTok](tiktok.md) | Browser login with your own app | A TikTok developer app with Login Kit and the Content Posting API (Direct Post); videos only for now | 30 min, plus TikTok's review | App review; posts are visible only to you until TikTok audits the app | Not yet verified in Sendcast |
| [Pinterest](pinterest.md) | Browser login with your own app | A Pinterest business account and a Pinterest developer app | 15 min, plus Pinterest's review | Trial access creates sandbox pins visible only to you; Standard access needs a review | Not yet verified in Sendcast |

Setup times are estimates for someone doing it the first time.

## Never supported

Sendcast will never include a connector for a Russian platform. This covers VKontakte (VK), Odnoklassniki (OK), Dzen (formerly Yandex Zen), Rutube, Mail.ru and My World (Moy Mir), every Yandex service, and every other Russian platform.

This is project policy, not a technical limit, and changes that add any of them are not accepted. The test suite enforces it: it fails when a registered connector's identifier, name, API hosts, developer portal or default address belongs to one of these platforms or to the `.ru` or `.su` domains (`src/connectors/banned.rs`).

The policy is about which platforms Sendcast ships connectors for. It does not check the server addresses people enter for platforms that run on many servers, such as Mastodon or Lemmy.
