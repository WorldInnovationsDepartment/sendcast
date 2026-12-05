# Connectors

Each row is one platform Sendcast publishes to. Pick a platform, check what it needs before you start, then follow its guide. Every guide opens with what can stop or limit you on that platform.

**Verification label.** *Verified* means real posts published from a Sendcast instance are recorded in the guide. *Not yet verified in Sendcast* means the connector is built from the platform's documentation and the reference implementations that publish to it in production, and passes its tests against a local stand-in, but nobody has yet recorded real posts with it. A connector becomes verified when someone does.

| Connector | Login | What you need | Setup time | Platform review | Label |
|---|---|---|---|---|---|
| [LinkedIn](linkedin.md) | Browser login with your own app | A LinkedIn developer app associated with a Company Page you administer | 15 min | None for personal posts | Verified |
| [X](x.md) | Browser login with your own app | An X developer app with credits or a plan that allows posting | 15 min | None; X charges per request | Verified |
| [Site (git)](git-site.md) | Token | A static site in a GitHub repository and a fine-grained token | 10 min | None | Not yet verified in Sendcast |
| [Telegram](telegram.md) | Bot token and chat | A Telegram bot from @BotFather that is an admin of your channel or group | 5 min | None | Not yet verified in Sendcast |
| [Discord](discord.md) | Webhook address | A webhook in the channel (needs the Manage Webhooks permission) | 5 min | None | Not yet verified in Sendcast |
| [Slack](slack.md) | Bot token and channel id | A Slack app installed in your workspace, its bot invited to the channel | 10 min | None; a workspace admin may need to approve the app | Not yet verified in Sendcast |

Setup times are estimates for someone doing it the first time.

## Never supported

Sendcast will never include a connector for a Russian platform. This covers VKontakte (VK), Odnoklassniki (OK), Dzen (formerly Yandex Zen), Rutube, Mail.ru and My World (Moy Mir), every Yandex service, and every other Russian platform.

This is project policy, not a technical limit, and changes that add any of them are not accepted. The test suite enforces it: it fails when a registered connector's identifier, name, API hosts, developer portal or default address belongs to one of these platforms or to the `.ru` or `.su` domains (`src/connectors/banned.rs`).

The policy is about which platforms Sendcast ships connectors for. It does not check the server addresses people enter for platforms that run on many servers, such as Mastodon or Lemmy.
