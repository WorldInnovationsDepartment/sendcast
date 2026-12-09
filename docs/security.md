# Security limits of this version

Sendcast's first version is built for one person running their own instance on a private network. Read these limits before you make an instance reachable from anywhere else.

## The limits

1. **One owner, no separate users.** Whoever signs in with the password, or holds an API token, can do everything.
2. **No second sign-in factor.** The password alone signs you in. Wrong passwords are slowed down (after 5 failures each attempt waits longer: 1 s, 2 s, 4 s and so on), but there is no lockout and no second factor.
3. **No built-in `https`.** Sendcast speaks plain `http`. Encryption must come from the network in front of it (Tailscale Serve, or your own reverse proxy).
4. **The secret key sits on the same machine as the database.** Tokens and app secrets are encrypted at rest, but the key that decrypts them is the file `secret.key` in the data directory. Anyone who can read the whole data directory, or who controls the machine, can read every token. Supplying the key through `SENDCAST_SECRET_KEY` instead keeps database backups that leave the machine unreadable without it.
5. **In the user install, your other programs can read Sendcast's secrets.** The default install (no sudo) runs Sendcast as you, so any program running as you can read its secret key and platform tokens. The system install (`install.sh --system`, needs sudo) runs it as its own user in a sandbox: your other programs cannot read its secret key and platform tokens, and it cannot see your files. Choose it on a machine where you run software you trust less than Sendcast. See `docs/install.md`.
6. **API tokens grant full control.** A token can publish, cancel and disconnect, through the API, the CLI and the MCP server (`/mcp`, `sendcast mcp`) alike. Turning the MCP server off in Settings does not close the API to a token; revoke the token to shut a client out. Tokens are named, revocable, shown once and stored only as hashes, but there are no narrower tokens (for example draft-only) yet.
7. **Image generation can run a CLI agent on this machine.** When `codex` or `agy` is set up as an image provider, the owner or any API token can start it with a prompt. It runs as the user that runs Sendcast, with that user's sign-in to the CLI, inside its own sandbox and an empty folder, one run at a time and for at most 5 minutes. Only a file named `codex` or `agy` can be set as its path. Use a key provider instead if that is too much. See `docs/images.md`.
8. **No outside review.** The code has not been reviewed by an independent security party.

## What is protected

- Credentials (access and refresh tokens, app secrets, entered tokens, image provider keys) are encrypted with XChaCha20-Poly1305 before they are stored and are never returned by any operation or written to logs.
- The password is stored only as an Argon2id hash.
- Session cookies are `HttpOnly`, `SameSite=Strict`, and `Secure` when the public address uses `https`.
- State-changing requests from the browser are accepted only from the instance's own pages.
- Media files are served to the signed-in owner (or an API token) only.
- By default the instance listens on `127.0.0.1:8484` and cannot be reached from another machine.

## Recommended setups

| Setup | How | Notes |
|---|---|---|
| On your laptop | Defaults. Open `http://127.0.0.1:8484` | Platform logins work: the redirect happens in your own browser |
| Always-on machine, private network (recommended) | Keep the default listening address. Run `tailscale serve --bg 8484` on the machine and set `SENDCAST_PUBLIC_URL=https://<machine>.<tailnet>.ts.net` | `https` on a private address; only your own devices can reach it |
| Behind your own reverse proxy | Proxy `https://posts.example.com` to `127.0.0.1:8484` and set `SENDCAST_PUBLIC_URL` to the `https` address | You are responsible for the proxy's `https` and for who can reach it |

If you set `SENDCAST_LISTEN` to an address other than `127.0.0.1` without an `https` public address, Sendcast still starts but prints a warning naming the risk.

None of the three first connectors needs a platform to reach your instance, so it never has to be open to the internet.
