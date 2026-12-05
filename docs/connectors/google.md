# Google: one project for YouTube and Google Business Profile

YouTube and Google Business Profile log in through the same Google Cloud project of your own. You create the project and its OAuth client once, enter its Client ID and Client secret in Sendcast once, and both connectors use them (app family `google`). Each connector asks only for its own permissions when you connect it, and each has its own redirect address, so you add one address per connector to the same OAuth client.

Connector guides: [YouTube](youtube.md), [Google Business Profile](google-business.md).

## What can stop or limit you

1. **Testing mode lasts seven days.** While the project's consent screen is in testing ("Audience → Publishing status: Testing"), Google issues refresh tokens that end seven days after each login. Sendcast then cannot renew access, and the account shows `reconnect required` with the message "Google projects left in testing mode lose access seven days after connecting". Publish the app (**Audience → Publish app**) to get refresh tokens that last.
2. **The unverified app screen.** A published app that asks for YouTube or Business Profile permissions (sensitive scopes) and has not been through Google's verification shows "Google hasn't verified this app" before the consent screen. For your own channel or business you can continue past it (**Advanced → Go to …**). Google limits such apps to 100 new users in total, which does not matter for a personal instance.
3. **YouTube's API audit.** Uploads from projects that had not passed YouTube's audit were kept private until YouTube lifted that rule on 2 November 2026. See [YouTube](youtube.md).
4. **Business Profile API access.** The Business Profile APIs work only after Google approves an access request for the project; until then their quota is 0. See [Google Business Profile](google-business.md).
5. **100 refresh tokens.** Google keeps at most 100 refresh tokens per Google account and OAuth client; the 101st login silently ends the oldest. Each Sendcast login uses one.

## Set up the project once

1. Open https://console.cloud.google.com/, create a project (for example `sendcast`) and select it.
2. Open **Google Auth Platform** (APIs & Services → OAuth consent screen) and choose **Get started**. Give an app name and your email, choose **External** as the audience, and finish.
3. Under **Audience**, add your own Google account as a test user. Come back later and choose **Publish app** to avoid the seven-day limit.
4. Under **Clients**, choose **Create client**, type **Web application**, and add the redirect address of each Google connector you will use under **Authorized redirect URIs**. Sendcast shows them in each connector's setup steps:
   1. YouTube: `<your Sendcast address>/connect/youtube/callback`.
   2. Google Business Profile: `<your Sendcast address>/connect/google_business/callback`.
5. Copy the **Client ID** and **Client secret** and enter them in Sendcast when you connect the first Google connector. The second connector does not ask for them again. Changing them later changes them for both connectors; the app-keys form names both.
6. Enable each connector's APIs and add its scopes under **Data access**, as its guide says.

## How the login works

1. Sendcast sends you to `https://accounts.google.com/o/oauth2/v2/auth` with `access_type=offline` (so Google issues a refresh token), `prompt=consent` (so Google issues one again on a reconnect), `include_granted_scopes=true` and a PKCE challenge.
2. The code is exchanged at `https://oauth2.googleapis.com/token`. If a permission was unticked on the consent screen, the connection is refused and names it.
3. Access tokens last about an hour. Sendcast renews them with the refresh token ten minutes before they end (`grant_type=refresh_token`). Google answers without a new refresh token, so the stored one is kept.
4. A refused renewal (`invalid_grant`) marks the account `reconnect required`, with Google's message and the testing-mode reason. A Google server error is retried later and does not mark the account.

The tokens are sealed in Sendcast's vault; the client secret and the tokens never appear in progress, settings or error messages.

## Checked against Google's documentation

Checked on 2026-12-06.

1. Authorization and token endpoints, `access_type=offline`, `prompt=consent`, `include_granted_scopes`, the refresh request and its answer (no new refresh token): https://developers.google.com/identity/protocols/oauth2/web-server
2. Refresh tokens of an External project in testing expire in 7 days; the limit of 100 refresh tokens per account and client; other reasons a refresh token stops working: https://developers.google.com/identity/protocols/oauth2
3. Unverified apps, the unverified app screen and the 100-user cap: https://support.google.com/cloud/answer/7454865

The documentation did not confirm:

1. **PKCE for Web application clients.** The web-server page does not mention `code_challenge`. Google accepts it (siar sends it for both Google providers); Sendcast sends it because the login flow always has a verifier.
2. **The console's menu names** (Google Auth Platform, Audience, Clients, Data access). They come from the current Cloud console, not from the API pages, and Google renames them from time to time.
