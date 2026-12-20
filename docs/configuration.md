# Configuration

Sendcast reads its settings from environment variables when it starts. Every variable is optional.

## The settings file

Variables can also be set in a settings file, which `sendcast` reads itself, both when it runs the instance and when it runs as a command in a shell:

1. `$XDG_CONFIG_HOME/sendcast/env` when `XDG_CONFIG_HOME` is set, else `~/.config/sendcast/env`.
2. Each line is `NAME=value`, a `#` comment or blank. A value may be wrapped in quotes. Any other line stops the start with a message naming the file and the line.
3. A variable set in the environment wins over the same variable in the file.
4. A missing file is fine.

The user install (`install.sh` without `--system`) writes this file with your time zone. The system install (`--system`) keeps its settings in `/etc/sendcast.env` instead, which systemd passes to the service.

## Variables

| Variable | Default | Meaning |
|---|---|---|
| `SENDCAST_DATA_DIR` | `$XDG_DATA_HOME/sendcast`, else `~/.local/share/sendcast` | Folder for the database, the secret key and media |
| `SENDCAST_LISTEN` | `127.0.0.1:8484` | Address and port to listen on. The default accepts connections from this machine only |
| `SENDCAST_PUBLIC_URL` | `http://<listen address>` | The one address people use to reach the instance. Redirect addresses for platform logins and cookie settings come from it. Use an `https` address whenever the instance is reached from another device. Instagram, Threads, TikTok photo posts and Google Business Profile fetch media from it through signed links that last two days, so for those it must be an `https` address the platform can reach |
| `SENDCAST_TIME_ZONE` | `UTC` | IANA time zone the composer shows times in until setup stores one, for example `Europe/Kyiv` |
| `SENDCAST_GRACE_HOURS` | `12` | On start, scheduled posts missed by less than this are still published; older ones need attention |
| `SENDCAST_STORAGE_LIMIT_MB` | `10240` | Upper bound for stored media. Uploads beyond it are refused |
| `SENDCAST_MEDIA_RETENTION_DAYS` | `30` | Days after its last post is published or cancelled before a media file is deleted |
| `SENDCAST_SECRET_KEY` | none | 32-byte key (64 hex characters or base64) used instead of the key file. Keeps database backups unreadable without it |
| `SENDCAST_OPERATOR` | none | Who runs the instance (your name or company), named on the public pages `/about`, `/privacy` and `/terms`. Without it they say "the owner of this Sendcast instance" |
| `SENDCAST_CONTACT` | none | How to reach you about privacy (an email address or a URL), linked on those pages. Platform reviews such as TikTok's expect one |
| `SENDCAST_TWO_FACTOR` | `on` | Two-step sign-in: after the password, the web sign-in asks for a 6-digit code from an authenticator app such as Google Authenticator. `off` signs in with the password alone. API tokens, the CLI and MCP clients are not affected |
| `SENDCAST_LOG` | `info` | Log level: `error`, `warn`, `info`, `debug` or `trace` |

For the CLI talking to a running instance, see `docs/cli.md` (`SENDCAST_URL`, `SENDCAST_API_TOKEN`).

A value that cannot be read stops the start with a message that names the variable, for example:

```
SENDCAST_TIME_ZONE: 'Mars/Olympus' is not an IANA time zone, for example Europe/Kyiv
```
