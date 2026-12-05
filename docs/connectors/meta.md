# Meta: one app for Facebook, Instagram and Threads

Sendcast's four Meta connectors run on one Meta developer app that you create and own:

| Connector | Guide | Login | Keys it uses | App family in Sendcast |
|---|---|---|---|---|
| Facebook Page (`facebook_page`) | [facebook-page.md](facebook-page.md) | Facebook Login for Business | The app's **App ID** and **App Secret** | `meta` |
| Instagram through a Facebook Page (`instagram_facebook`) | [instagram.md](instagram.md) | Facebook Login for Business | The app's **App ID** and **App Secret** | `meta` |
| Instagram with Instagram Login (`instagram`) | [instagram.md](instagram.md) | Business Login for Instagram | The **Instagram App ID** and **Instagram App Secret** shown in the same app | `instagram` (its own) |
| Threads (`threads`) | [threads.md](threads.md) | Threads login | The **Threads App ID** and **Threads App Secret** shown in the same app | `threads` (its own) |

## Which connectors share keys

Sendcast stores app keys once per app family. A family is one pair of keys, not one app in Meta's dashboard.

1. **Facebook Page and Instagram through a Facebook Page share the `meta` family.** Both log in with Facebook Login and the app's own App ID and App Secret. You enter them once, while connecting either one; the other then starts its login without asking. Changing the secret in Sendcast changes it for both, and the form names both before saving.
2. **Instagram with Instagram Login has its own keys.** Meta's documentation for Business Login for Instagram says to use the *Instagram App ID* and *Instagram App Secret* from *App Dashboard → Instagram → API setup with Instagram login → Set up Instagram business login → Business login settings*. They differ from the Meta App ID, so Sendcast asks for them separately, even though they belong to the same app.
3. **Threads has its own keys.** Meta's Threads documentation says that an app with the Threads use case "has 2 app IDs and app secrets", and that the Threads API uses the Threads app ID and its secret. Sendcast asks for those.

The connector catalogue's design first planned one `meta` family for all four. The documentation checked on 2026-12-06 shows that only the two Facebook Login connectors can share one pair of keys, so the families above follow the documentation.

## Create the app

1. Open the Meta App Dashboard (https://developers.facebook.com/apps) with the Facebook account that manages your Pages, and create an app. Meta asks for use cases:
   1. For Facebook Page and Instagram through a Facebook Page, choose **Manage everything on your Page** (Pages API) and **Manage messaging & content on Instagram** (Instagram API, with Facebook Login for Business).
   2. For Instagram with Instagram Login, add the **Instagram** product and open **API setup with Instagram login**.
   3. For Threads, choose **Access the Threads API**. Meta may create a separate app for this use case; that does not matter to Sendcast, because Threads uses its own keys anyway.
2. In **App settings → Basic**, fill in a privacy policy address and a category. Meta asks for them before an app can go live.
3. Add each connector's redirect address (below) where that login asks for it.
4. Add yourself (and anyone else whose accounts you will connect while the app is in development mode) in **App roles**: an admin or developer for Facebook, an *Instagram tester* for Instagram Login, a *Threads tester* for Threads. Testers must accept the invitation in the Instagram or Threads app.
5. Copy the keys each connector asks for into Sendcast when you first connect it.

## Redirect addresses

Each connector has its own redirect address, built from your instance's public address (`SENDCAST_PUBLIC_URL`). Sendcast shows the exact address on each connection screen. Register every one you will use in the same app:

| Connector | Redirect address | Where it goes in the app |
|---|---|---|
| Facebook Page | `<public address>/connect/facebook_page/callback` | Facebook Login for Business → Settings → Valid OAuth Redirect URIs |
| Instagram through a Facebook Page | `<public address>/connect/instagram_facebook/callback` | Facebook Login for Business → Settings → Valid OAuth Redirect URIs |
| Instagram with Instagram Login | `<public address>/connect/instagram/callback` | Instagram → API setup with Instagram login → Business login settings → OAuth redirect URIs |
| Threads | `<public address>/connect/threads/callback` | Use cases → Access the Threads API → Settings → Redirect Callback URLs |

Meta requires `https` redirect addresses for apps in live mode.

## Development mode and App Review

While the app is in development mode it works only for people who have a role on the app (and, for Instagram Login and Threads, for accounts added as testers). That is enough to publish to your own Pages and accounts. Publishing for other people needs Meta's App Review of every permission Sendcast asks for, and Meta asks for business verification first. Each connector's guide lists its permissions.

## API versions

Sendcast pins the versions in one place, `src/connectors/meta.rs`:

1. Facebook and Instagram Graph API: **v27.0** (released 2026-11-04, the latest on 2026-12-06), on `graph.facebook.com`, `graph-video.facebook.com`, `rupload.facebook.com` and `graph.instagram.com`.
2. Threads API: **v1.0**, on `graph.threads.com`.

## Tokens and renewal

| Connector | What Sendcast stores | How long it lasts | Renewal |
|---|---|---|---|
| Facebook Page | The Page access token, read with a long-lived user token | Does not expire while the person keeps their role and the app keeps its permissions | Not needed; a revoked token shows the account as "reconnect" |
| Instagram through a Facebook Page | The linked Page's access token | As above | As above |
| Instagram with Instagram Login | A long-lived Instagram user token | 60 days | `GET graph.instagram.com/refresh_access_token?grant_type=ig_refresh_token`, done by Sendcast about 10 days before expiry |
| Threads | A long-lived Threads user token | 60 days | `GET graph.threads.com/refresh_access_token?grant_type=th_refresh_token`, done by Sendcast about 10 days before expiry |

The login exchanges each short-lived token for a long-lived one at once (`fb_exchange_token`, `ig_exchange_token`, `th_exchange_token`). Sendcast tells its scheduler that a 60-day token expires 10 days early, so it is renewed when it is about 50 days old. A refused renewal marks the account "reconnect" with Meta's reason.

## The public media address

Instagram and Threads do not take file uploads for images: Meta downloads each image (and, for Instagram Login and Threads, each video) from a public `https` address at the moment of publishing. Sendcast runs on your own machine and does not publish its files to the internet itself, so these connectors build each file's address from a setting you give each account:

1. Serve Sendcast's media folder (`<data folder>/media`) read-only over `https`, for example with Caddy's `file_server` behind your domain or Tailscale Funnel, without directory listings. File names are the SHA-256 of their content, so addresses cannot be guessed.
2. The server must send the file's real type (`image/jpeg`, `video/mp4`). Files in the folder have no extension; Go-based servers such as Caddy detect the type from the file's first bytes.
3. In Sendcast, open the account's settings and enter the folder's public address as **Public media address**, such as `https://files.example.com/sendcast-media`. Sendcast then gives Meta `https://files.example.com/sendcast-media/<file name>`.

Without the setting, validation refuses posts that need it and says why. Facebook Page needs no address: it uploads every file directly. Instagram through a Facebook Page uploads video directly and needs the address only for images. Threads text posts need nothing.

## Errors

Meta answers errors as `{"error": {"message", "code", "error_subcode", "error_user_msg", ...}}`. Every Meta connector keeps Meta's message, code and subcode in the reason and classifies it the same way (`src/connectors/meta.rs`):

1. Code 190 (invalid or expired token) and 102: credentials; the account shows "reconnect".
2. Codes 4, 17, 32, 613 and 80001 to 80014, and Instagram's publishing-limit subcodes 2207042 and 2207051: rate limits, retried after the wait Meta gives in its usage headers, or 15 minutes.
3. Code 10 and 200 to 299: a permission is missing or was declined; the reason says to reconnect and allow every permission.
4. Codes 1 and 2, or `is_transient`: temporary, except on a request that publishes, where the outcome is unknown and the target needs attention instead of a blind retry.
5. Anything else follows the HTTP status.
