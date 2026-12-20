<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="brand/logo/final/sendcast-wordmark-dark.svg">
  <img alt="Sendcast" src="brand/logo/final/sendcast-wordmark-light.svg" width="320">
</picture>

**A social media scheduler for one person, small enough to forget it is running.**<br>
Write once, post to 34 platforms, see how each post did.<br>
One small program on a Raspberry Pi, a cheap server or your Mac. A web composer for you; a CLI and an MCP server for your agents.

[![CI](https://github.com/WorldInnovationsDepartment/sendcast/actions/workflows/ci.yml/badge.svg)](https://github.com/WorldInnovationsDepartment/sendcast/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/WorldInnovationsDepartment/sendcast)](https://github.com/WorldInnovationsDepartment/sendcast/releases)
[![Licence: AGPL-3.0-only](https://img.shields.io/badge/licence-AGPL--3.0--only-blue)](LICENSE)

[Quick start](#quick-start-five-minutes) · [Platforms](docs/connectors/README.md) · [For agents](#for-agents) · [Compared](#how-it-compares) · [Docs](#documentation) · [Not self-hosting?](#dont-want-to-host-it-yourself)

</div>

<p align="center">
  <a href="https://www.youtube.com/watch?v=L4JsoeZ8xt4">
    <img alt="Sendcast demo: one small Rust binary, 5.7 MB idle on a Raspberry Pi, 34 platforms" src="brand/launch/sendcast-demo.gif" width="720">
  </a>
  <br>
  <sub>With sound: <a href="https://www.youtube.com/watch?v=L4JsoeZ8xt4">the launch video on YouTube</a>.</sub>
</p>

## What you get

1. **One binary, nothing else to run.** The web screens, the scheduler and an SQLite database are inside. No Postgres, no Redis, no Node.
2. **Small enough to forget.** 5 to 12 MB of memory idle, 20 to 27 MB while publishing a 500 MB video. CI fails any release over its 40 MB idle budget ([measurements](docs/footprint.md)).
3. **One post, many accounts.** Write once; any account can carry its own text, media and options. Groups ("Personal", "Music") pick their accounts in one click.
4. **See how each post did.** Views, reach, reactions, comments, shares and saves, collected from YouTube, Instagram and X at 1 hour up to 90 days after publishing, and imported from LinkedIn's export. One **Performance** page, sortable by any number.
5. **No double posts.** Retries, token refresh, and no duplicate after a crash or restart.
6. **34 platforms.** LinkedIn, X, YouTube, Instagram, Threads, Mastodon, Bluesky, Telegram, Slack, WordPress, your own static site and more. Five are verified with real posts; [the catalogue](docs/connectors/README.md) says what each needs before you start.
7. **Keys you already know.** Linear's letters: `c` writes a post, `g` then `c` opens the calendar, `j` and `k` walk a list, ⌘↵ schedules, ⌘K finds any command, and `?` lists them all.
8. **Agents get the same powers as you.** Every action in the web screens is also a CLI command (JSON in and out) and an MCP tool for Claude, Cursor and other clients.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/composer-dark.png">
  <img alt="The composer: the Personal group selects X and a static site, one text for every account, a live preview per platform" src="docs/images/composer-light.png">
</picture>

<details>
<summary>The calendar</summary>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/calendar-dark.png">
  <img alt="The calendar: a month of scheduled posts, each with its time and the accounts it goes to" src="docs/images/calendar-light.png">
</picture>

</details>

<details>
<summary>Post analytics</summary>

<img alt="The Performance page: posts sorted by views, filtered by account, and one post's numbers over time" src="docs/demo/post-analytics.gif">

</details>

## Quick start (five minutes)

On Linux with systemd (a Raspberry Pi works), no sudo:

```sh
curl -fsSL https://raw.githubusercontent.com/WorldInnovationsDepartment/sendcast/main/install.sh | sh
```

It prints its plan, installs Sendcast for your user, starts it at boot, and prints a one-time setup link.

1. **Open the link, choose a password and scan the QR code** with an authenticator app (two-step sign-in is on by default). Sendcast listens on `127.0.0.1:8484` only. From your laptop, tunnel to it with `ssh -L 8484:127.0.0.1:8484 <machine>`, or put it on your private network with [Tailscale Serve](docs/install.md#reach-it-from-your-phone-and-laptop-tailscale-serve). Lost the link? Run `sendcast setup-link`.
2. **Accounts → Connect.** Follow the steps for each platform; [the guides](docs/connectors/README.md) list what you need first.
3. **Write.** Pick accounts or a group, write, attach media, choose a time, schedule.

On macOS, or without systemd, the same command installs only the program; then run `sendcast serve`.

Prefer to read the installer first, or want the sandboxed system service (`--system`)? See [docs/install.md](docs/install.md#read-it-before-you-run-it).

<details>
<summary>Docker, binaries, or from source</summary>

Docker, on `linux/amd64` or `linux/arm64`:

```sh
docker run -d --name sendcast -p 127.0.0.1:8484:8484 -v sendcast-data:/data \
  -e SENDCAST_TIME_ZONE=Europe/Kyiv ghcr.io/worldinnovationsdepartment/sendcast:latest
docker logs sendcast 2>&1 | grep -A1 'First start'
```

Binaries for Linux (x86_64, aarch64) and macOS (Apple silicon) are on [Releases](https://github.com/WorldInnovationsDepartment/sendcast/releases). From source: `cargo build --release`.

</details>

### Don't want to host it yourself?

[Tell me in Discussions](https://github.com/WorldInnovationsDepartment/sendcast/discussions) which platforms you post to.

## For agents

Create an API token under **Settings** and save it in `~/.config/sendcast/token` (`chmod 600`). The CLI never takes a token as an argument, so it never lands in shell history or an agent's transcript.

```sh
export SENDCAST_URL=http://127.0.0.1:8484
sendcast tools                   # every command and what it does
sendcast help schedule-post      # inputs, defaults, an example, the output schema
```

Every error has a stable code, the path of the wrong input and a hint naming the command that fixes it. Give your agent [skills/sendcast/SKILL.md](skills/sendcast/SKILL.md) and the [CLI reference](docs/cli.md).

**MCP.** Every command is also an MCP tool. For Claude Desktop or Cursor:

```json
{
  "mcpServers": {
    "sendcast": {
      "command": "sendcast",
      "args": ["mcp"],
      "env": { "SENDCAST_URL": "http://127.0.0.1:8484" }
    }
  }
}
```

From Claude Code, over HTTP:

```sh
claude mcp add --transport http sendcast http://127.0.0.1:8484/mcp --header "Authorization: Bearer <token>"
```

On another machine, use its Tailscale Serve address in place of `http://127.0.0.1:8484`. More in [docs/mcp.md](docs/mcp.md).

## Why Sendcast

I wanted to schedule my own posts without launching a monster. The open-source schedulers I found are built for teams and agencies, and need a database server, a cache and workers next to the app. So the question became: what if it ran on a Raspberry Pi, or was so small that on a Mac you never notice it, and it still worked?

Sendcast is for a solo creator and their agents. Everything lives in one data folder you back up with one command (`sendcast backup`). One owner signs in; there are no roles or approval flows. (It also suits a teal organisation, where nobody needs permission anyway.)

### How it compares

| | Sendcast | [Postiz](https://postiz.com) | [Mixpost](https://mixpost.app) | [Buffer](https://buffer.com) | [Typefully](https://typefully.com) |
|---|---|---|---|---|---|
| Built for | One person and their agents | People and teams | People, agencies and enterprises | Creators, brands and agencies | Writers and teams |
| Where it runs | Your machine | Your server or their cloud | Your server or their cloud | Their cloud | Their cloud |
| What you run to self-host | One binary; SQLite is inside | The app, Postgres, Redis, and Temporal with its own Postgres and Elasticsearch | PHP 8.3, MySQL or MariaDB, Redis, Supervisor and cron (or their Docker image) | Not self-hostable | Not self-hostable |
| Memory | 5 to 12 MB idle, measured on a Raspberry Pi | Tested on a 2 GB virtual machine | Not stated | Not your concern | Not your concern |
| Analytics | YouTube, Instagram, X; LinkedIn by import | Yes | Yes | Yes | Yes |
| Teams | No | Yes | Yes | Yes | Yes |
| Licence | AGPL-3.0-only | AGPL-3.0 | MIT for Lite; Pro is commercial | Proprietary | Proprietary |

From their own docs, December 2026; corrections welcome. If you need a team, one of the others is the better choice.

## Security

1. **Private by default.** Listens on `127.0.0.1` only. Reach it through an SSH tunnel, Tailscale Serve or your own `https` proxy; no platform needs to reach it.
2. **Secrets stay encrypted.** Platform tokens use XChaCha20-Poly1305, the password is an Argon2id hash, and tokens never appear in logs or answers.
3. **Checked before every release.** Dependency audit, secret scan, workflow audit, installer checks, tests and the memory budget must pass. Every binary and image carries a signed build attestation: `gh attestation verify sendcast-aarch64-linux --repo WorldInnovationsDepartment/sendcast`.
4. **Known limits, written down.** One owner, no second factor, no built-in `https`, API tokens with full control: [docs/security.md](docs/security.md).

Found a vulnerability? Report it privately, as [SECURITY.md](SECURITY.md) describes.

## Documentation

| Guide | What it covers |
|---|---|
| [Install](docs/install.md) | User and system install, Tailscale Serve, container, upgrade and uninstall |
| [Configuration](docs/configuration.md) | Environment variables and the settings file |
| [Platforms](docs/connectors/README.md) | All 34 connectors: what each needs, how to set it up, which collect analytics |
| [Command line](docs/cli.md) | Every command, for people and agents |
| [MCP server](docs/mcp.md) | Using Sendcast from Claude, Cursor and other MCP clients |
| [Backup](docs/backup.md) | What an instance is made of, backup and moving |
| [Security](docs/security.md) | The security limits of this version |
| [Footprint](docs/footprint.md) | Binary size and measured memory |
| [Adding a connector](docs/connectors/authoring.md) | How a platform is added |
| [Releasing](docs/releasing.md) | How a version is checked and published |

## Contributing

The most useful report is a first real post through a platform that is not verified yet: open an issue with what you did and what happened, and you go in the credits. To work on the code: `cargo test`, and [docs/connectors/authoring.md](docs/connectors/authoring.md) for a new platform. What Sendcast does is specified in `openspec/specs/`, one folder per capability.

## Credits

Thanks to everyone who helped make Sendcast better:

1. [Yurii Paniv](https://github.com/robinhad): pointed out that the installer asked for sudo to write a system service straight from a script on the internet. Sendcast now installs without sudo.

<!-- Add people below: N. [Name](https://github.com/login): what they helped with. -->

## Licence

AGPL-3.0-only. Sendcast is written from scratch.

The web screens embed a Latin subset of [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) (regular and semibold) under the SIL Open Font License 1.1; the licence text ships in `static/fonts/OFL.txt`.
