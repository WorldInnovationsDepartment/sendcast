# Connectors

Each row is one platform Sendcast publishes to. Pick a platform, check what it needs before you start, then follow its guide. Every guide opens with what can stop or limit you on that platform.

**Analytics.** *Automatic* means Sendcast collects each post's numbers from the platform on a schedule; *paid reads* means the platform charges for them, so collection stays off until you turn it on for the account. *Import* means you download the platform's export and upload it to Sendcast. *None* means the connector collects no numbers.

**Verification label.** *Verified* means real posts published from a Sendcast instance are recorded in the guide. *Not yet verified in Sendcast* means the connector is built from the platform's documentation and the reference implementations that publish to it in production, and passes its tests against a local stand-in, but nobody has yet recorded real posts with it. A connector becomes verified when someone does.

| Connector | Login | What you need | Setup time | Platform review | Analytics | Label |
|---|---|---|---|---|---|---|
| [LinkedIn](linkedin.md) | Browser login with your own app | A LinkedIn developer app associated with a Company Page you administer | 15 min | None for personal posts | Import (creator analytics export) | Verified |
| [X](x.md) | Browser login with your own app | An X developer app with credits or a plan that allows posting | 15 min | None; X charges per request | Automatic (paid reads) | Verified |
| [Site (git)](git-site.md) | Token | A static site in a GitHub repository and a fine-grained token | 10 min | None | None | Verified |
| [WordPress](wordpress.md) | Site address, username and application password | A WordPress 5.6+ site over HTTPS with application passwords available | 5 min | None | None | Not yet verified in Sendcast |
| [DEV](dev.md) | API key (and Forem site address) | A DEV or other Forem account and an API key | 2 min | None | None | Not yet verified in Sendcast |
| [Skool](skool.md) | Browser session cookie | A Skool account in a group you can post to, and the `auth_token` and `client_id` cookies copied from your browser; no public API, and Skool may act against the account | 5 min | None; unofficial access | None | Not yet verified in Sendcast |
| [Moltbook](moltbook.md) | API key | An AI agent registered on Moltbook and claimed by its owner, and its API key | 10 min | The owner must claim the agent; one post every 30 minutes | None | Not yet verified in Sendcast |
| [Telegram](telegram.md) | Bot token and chat | A Telegram bot from @BotFather that is an admin of your channel or group | 5 min | None | None | Not yet verified in Sendcast |
| [Discord](discord.md) | Webhook address | A webhook in the channel (needs the Manage Webhooks permission) | 5 min | None | None | Not yet verified in Sendcast |
| [Slack](slack.md) | Bot token and channel id | A Slack app installed in your workspace, its bot invited to the channel | 10 min | None; a workspace admin may need to approve the app | None | Verified |
| [Bluesky](bluesky.md) | Handle and app password | A Bluesky account (bsky.social or your own PDS) and an app password | 2 min | None; video needs a verified email | None | Not yet verified in Sendcast |
| [Farcaster](farcaster.md) | API key and signer | A Neynar API key (may need a paid plan) and a signer approved by your Farcaster account | 30 min | None; Neynar plan and credits | None | Not yet verified in Sendcast |
| [Mastodon](mastodon.md) | Server address and access token | An account on any Mastodon server and an access token from its Development settings | 5 min | None | None | Not yet verified in Sendcast |
| [Lemmy](lemmy.md) | Server address, username or email and password | An account on any Lemmy server that may post in the community | 5 min | None | None | Not yet verified in Sendcast |
| [Hashnode](hashnode.md) | Token | A Hashnode blog with a Pro plan and a personal access token | 5 min | None; the API needs a Pro plan | None | Not yet verified in Sendcast |
| [Medium](medium.md) | Token | An integration token you already hold; Medium no longer issues new ones | 5 min | None; no new integrations or tokens | None | Not yet verified in Sendcast |
| [Listmonk](listmonk.md) | Address, API user and token | Your own Listmonk instance and an API user that may manage campaigns | 10 min | None | None | Not yet verified in Sendcast |
| [Reddit](reddit.md) | Browser login with your own app | A Reddit app approved for API access, and an account that has joined the subreddits | 20 min, plus Reddit's approval | Reddit must approve new apps (Responsible Builder Policy); subreddit rules apply | None | Not yet verified in Sendcast |
| [Tumblr](tumblr.md) | Browser login with your own app | A Tumblr app registered under your account | 10 min | None | None | Not yet verified in Sendcast |
| [Dribbble](dribbble.md) | Browser login with your own app | A Dribbble app with upload access, and an account that can upload shots | 10 min, plus Dribbble's answer | Dribbble must grant the app upload access | None | Not yet verified in Sendcast |
| [Facebook Page](facebook-page.md) | Browser login with your own Meta app ([shared setup](meta.md)) | A Facebook Page on which you have the Create content task | 20 min | Development mode covers your own Pages; others need Meta App Review | None | Not yet verified in Sendcast |
| [Instagram (through a Facebook Page)](instagram.md) | Browser login with your own Meta app ([shared setup](meta.md)) | An Instagram professional account linked to a Facebook Page you manage, and an https public address for this instance (images) | 30 min | Development mode covers your own accounts; others need Meta App Review | Automatic | Not yet verified in Sendcast |
| [Instagram (Instagram Login)](instagram.md) | Browser login with the Instagram keys of your own Meta app ([shared setup](meta.md)) | An Instagram professional account and an https public address for this instance | 30 min | Development mode covers Instagram testers of the app; others need Meta App Review | Automatic | Not yet verified in Sendcast |
| [Threads](threads.md) | Browser login with the Threads keys of your own Meta app ([shared setup](meta.md)) | A Threads account added as a tester, and an https public address for this instance to post media | 20 min | Threads testers only until Meta App Review grants advanced access | None | Not yet verified in Sendcast |
| [LinkedIn Company Page](linkedin-page.md) | Browser login with your own app | A LinkedIn app approved for the Community Management API (registered organisations only), separate from the profile app, and an admin role on the Page | 30 min, plus LinkedIn's review | Community Management API review; Development tier limits | None | Not yet verified in Sendcast |
| [TikTok](tiktok.md) | Browser login with your own app | A TikTok developer app with Login Kit and the Content Posting API (Direct Post); for photo posts, an https public address for this instance, verified with TikTok | 30 min, plus TikTok's review | App review; posts are visible only to you until TikTok audits the app | None | Not yet verified in Sendcast |
| [Pinterest](pinterest.md) | Browser login with your own app | A Pinterest business account and a Pinterest developer app | 15 min, plus Pinterest's review | Trial access creates sandbox pins visible only to you; Standard access needs a review | None | Not yet verified in Sendcast |
| [Whop](whop.md) | Browser login with your own app | A Whop company you own or manage with a Forum app, and a Whop developer app | 10 min | None | None | Not yet verified in Sendcast |
| [MeWe](mewe.md) | Browser login with the app id and API key MeWe issues | Approval into the MeWe Developer Program, then a Standalone app's app id and API key | 15 min, after MeWe's approval | MeWe must approve you first; approval is not guaranteed | None | Not yet verified in Sendcast |
| [Twitch](twitch.md) | Browser login with your own app | A Twitch app (two-factor authentication needed); sends chat messages and announcements, not posts | 10 min | None | None | Not yet verified in Sendcast |
| [Kick](kick.md) | Browser login with your own app | A Kick app (two-factor authentication needed); sends chat messages, not posts | 10 min | None | None | Not yet verified in Sendcast |
| [YouTube](youtube.md) | Browser login with your own Google project | A Google Cloud project with YouTube Data API v3 and an OAuth client (shared with Google Business Profile, see [google.md](google.md)), and a YouTube channel | 20 min | Testing-mode projects lose access after 7 days; the audit's private-only rule was lifted on 2026-11-02 | Automatic | Verified |
| [Google Business Profile](google-business.md) | Browser login with your own Google project | The shared Google project, Business Profile API access granted by Google, and a profile verified for 60+ days; for images, an https public address for this instance | 20 min, plus Google's approval | Google must approve API access (quota 0 until then) | None | Not yet verified in Sendcast |
| [Nostr](nostr.md) | Private key and relays | Your Nostr private key (`nsec1…` or hex) and the addresses of the relays to publish to | 5 min | None; each relay decides what it accepts | None | Not yet verified in Sendcast |

Setup times are estimates for someone doing it the first time.

**Proof for each verified connector.** A real post published from a Sendcast instance:

1. LinkedIn: https://www.linkedin.com/feed/update/urn:li:share:7535081260172578817/
2. X: https://x.com/DanyloVorvul/status/2129315570591899972
3. Site (git): https://danylovorvul.com/blog/meet-sendcast/, the article "4 GB of RAM to Schedule a Post", committed by Sendcast as 0951f7d in the site's repository
4. Slack: a text message in a channel of the author's company workspace, published on 2026-12-08. The workspace is private, so there is no public link; see [First real posts](slack.md#first-real-posts)

## Never supported

Sendcast will never include a connector for a Russian platform. This covers VKontakte (VK), Odnoklassniki (OK), Dzen (formerly Yandex Zen), Rutube, Mail.ru and My World (Moy Mir), every Yandex service, and every other Russian platform.

This is project policy, not a technical limit, and changes that add any of them are not accepted. The test suite enforces it: it fails when a registered connector's identifier, name, API hosts, developer portal or default address belongs to one of these platforms or to the `.ru` or `.su` domains (`src/connectors/banned.rs`).

The policy is about which platforms Sendcast ships connectors for. It does not check the server addresses people enter for platforms that run on many servers, such as Mastodon or Lemmy.
