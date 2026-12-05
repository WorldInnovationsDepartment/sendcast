# Connectors

Each row is one platform Sendcast publishes to. Pick a platform, check what it needs before you start, then follow its guide. Every guide opens with what can stop or limit you on that platform.

**Verification label.** *Verified* means real posts published from a Sendcast instance are recorded in the guide. *Not yet verified in Sendcast* means the connector is built from the platform's documentation and the reference implementations that publish to it in production, and passes its tests against a local stand-in, but nobody has yet recorded real posts with it. A connector becomes verified when someone does.

| Connector | Login | What you need | Setup time | Platform review | Label |
|---|---|---|---|---|---|
| [LinkedIn](linkedin.md) | Browser login with your own app | A LinkedIn developer app associated with a Company Page you administer | 15 min | None for personal posts | Verified |
| [X](x.md) | Browser login with your own app | An X developer app with credits or a plan that allows posting | 15 min | None; X charges per request | Verified |
| [Site (git)](git-site.md) | Token | A static site in a GitHub repository and a fine-grained token | 10 min | None | Not yet verified in Sendcast |
| [Hashnode](hashnode.md) | Token | A Hashnode blog with a Pro plan and a personal access token | 5 min | None; the API needs a Pro plan | Not yet verified in Sendcast |
| [Medium](medium.md) | Token | An integration token you already hold; Medium no longer issues new ones | 5 min | None; no new integrations or tokens | Not yet verified in Sendcast |
| [Listmonk](listmonk.md) | Address, API user and token | Your own Listmonk instance and an API user that may manage campaigns | 10 min | None | Not yet verified in Sendcast |

Setup times are estimates for someone doing it the first time.

## Never supported

Sendcast will never include a connector for a Russian platform. This covers VKontakte (VK), Odnoklassniki (OK), Dzen (formerly Yandex Zen), Rutube, Mail.ru and My World (Moy Mir), every Yandex service, and every other Russian platform.

This is project policy, not a technical limit, and changes that add any of them are not accepted. The test suite enforces it: it fails when a registered connector's identifier, name, API hosts, developer portal or default address belongs to one of these platforms or to the `.ru` or `.su` domains (`src/connectors/banned.rs`).

The policy is about which platforms Sendcast ships connectors for. It does not check the server addresses people enter for platforms that run on many servers, such as Mastodon or Lemmy.
