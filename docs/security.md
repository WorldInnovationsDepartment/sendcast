# Security limits of this version

Sendcast's first version is built for one person running their own instance on a private network. Read these limits before you make an instance reachable from anywhere else.

## The limits

1. **One owner, no separate users.** Whoever signs in with the password, or holds an API token, can do everything.
2. **One second factor, in the browser only.** Two-step sign-in is on by default: after the password, the web sign-in asks for a 6-digit code from an authenticator app (TOTP, as Google Authenticator makes). API tokens are not covered by it; guard them like passwords. Wrong passwords and codes share one slow-down (after 5 failures each attempt waits longer: 1 s, 2 s, 4 s and so on), but there is no lockout. `SENDCAST_TWO_FACTOR=off` turns the second step off.
3. **No built-in `https`.** Sendcast speaks plain `http`. Encryption must come from the network in front of it (Tailscale Serve, or your own reverse proxy).
4. **The secret key sits on the same machine as the database.** Tokens and app secrets are encrypted at rest, but the key that decrypts them is the file `secret.key` in the data directory. Anyone who can read the whole data directory, or who controls the machine, can read every token. Supplying the key through `SENDCAST_SECRET_KEY` instead keeps database backups that leave the machine unreadable without it.
5. **In the user install, your other programs can read Sendcast's secrets.** The default install (no sudo) runs Sendcast as you, so any program running as you can read its secret key and platform tokens. The system install (`install.sh --system`, needs sudo) runs it as its own user in a sandbox: your other programs cannot read its secret key and platform tokens, and it cannot see your files. Choose it on a machine where you run software you trust less than Sendcast. See `docs/install.md`.
6. **API tokens grant full control.** A token can publish, cancel and disconnect, through the API, the CLI and the MCP server (`/mcp`, `sendcast mcp`) alike. Turning the MCP server off in Settings does not close the API to a token; revoke the token to shut a client out. Tokens are named, revocable, shown once and stored only as hashes, but there are no narrower tokens (for example draft-only) yet.
7. **Alerts leave the machine.** Alerts are off until you set an address. A message names accounts and posts and gives the reason of a failure, and whoever runs that address can read it. A public ntfy topic is readable by anyone who knows its name, so use a long random one or your own server. Sendcast stores the address encrypted and shows only its host. Plain `http` is accepted only for your own network.
8. **No outside review.** The code has not been reviewed by an independent security party.

## What is protected

- Credentials (access and refresh tokens, app secrets, entered tokens) are encrypted with XChaCha20-Poly1305 before they are stored and are never returned by any operation or written to logs.
- The password is stored only as an Argon2id hash.
- Two-step sign-in: the authenticator's secret is encrypted like the tokens; each code works once, within 30 seconds either side of now. A password-only session opens nothing but the code screen and ends after 10 minutes. Sessions from before two-step sign-in existed must set up an authenticator before they open anything, and setting one up ends every other session. `sendcast reset-two-factor`, run on the machine, removes the authenticator and ends every session.
- Session cookies are `HttpOnly`, `SameSite=Strict`, and `Secure` when the public address uses `https`.
- State-changing requests from the browser are accepted only from the instance's own pages.
- Media files are served to the signed-in owner (or an API token) only.
- Only the front page (`/` when signed out, and `/about`), the privacy policy (`/privacy`), the terms (`/terms`) and their styles and icons are open to everyone. They show what `SENDCAST_OPERATOR` and `SENDCAST_CONTACT` say and nothing from the database.
- By default the instance listens on `127.0.0.1:8484` and cannot be reached from another machine.

## Recommended setups

| Setup | How | Notes |
|---|---|---|
| On your laptop | Defaults. Open `http://127.0.0.1:8484` | Platform logins work: the redirect happens in your own browser |
| Always-on machine, private network (recommended) | Keep the default listening address. Run `tailscale serve --bg 8484` on the machine and set `SENDCAST_PUBLIC_URL=https://<machine>.<tailnet>.ts.net` | `https` on a private address; only your own devices can reach it |
| Public address for platform reviews | A Cloudflare Tunnel to `127.0.0.1:8484`, with Cloudflare Access in front of everything but `/about`, `/privacy`, `/terms`, `/static/`, `/favicon.ico` and `/public/media/`. See [the install guide](install.md#a-public-address-for-platform-reviews-cloudflare-tunnel) | Needed for TikTok's app review and photo posts. Without Access, the password and the authenticator code are the only locks on a page anyone can find |
| Behind your own reverse proxy | Proxy `https://posts.example.com` to `127.0.0.1:8484` and set `SENDCAST_PUBLIC_URL` to the `https` address | You are responsible for the proxy's `https` and for who can reach it |

If you set `SENDCAST_LISTEN` to an address other than `127.0.0.1` without an `https` public address, Sendcast still starts but prints a warning naming the risk.

None of the three first connectors needs a platform to reach your instance, so it never has to be open to the internet.
