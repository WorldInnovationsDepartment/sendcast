<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="brand/logo/final/sendcast-wordmark-dark.svg">
  <img alt="Sendcast" src="brand/logo/final/sendcast-wordmark-light.svg" width="320">
</picture>

**A social media scheduler for one person, small enough to forget it is running.**<br>
34 platforms from one small program you run yourself: on a Raspberry Pi, a cheap server, or your Mac, where you will not notice it.<br>
A web composer for you, a CLI and an MCP server for your agents.

[![CI](https://github.com/WorldInnovationsDepartment/sendcast/actions/workflows/ci.yml/badge.svg)](https://github.com/WorldInnovationsDepartment/sendcast/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/WorldInnovationsDepartment/sendcast)](https://github.com/WorldInnovationsDepartment/sendcast/releases)
[![Licence: AGPL-3.0-only](https://img.shields.io/badge/licence-AGPL--3.0--only-blue)](LICENSE)

[Quick start](#quick-start-five-minutes) · [Platforms](docs/connectors/README.md) · [For agents](#for-agents) · [Compared](#how-it-compares) · [Security](#security) · [Docs](#documentation)

</div>

<p align="center">
  <a href="https://www.youtube.com/watch?v=L4JsoeZ8xt4">
    <img alt="Sendcast demo: one small Rust binary, 5.7 MB idle on a Raspberry Pi, 34 platforms" src="brand/launch/sendcast-demo.gif" width="720">
  </a>
  <br>
  <sub>Watch it with sound: <a href="https://www.youtube.com/watch?v=L4JsoeZ8xt4">the launch video on YouTube</a>, with a techno track made by hand for this release.</sub>
</p>

## What it does

1. **One binary, nothing else to run.** The web screens, an embedded SQLite database and the scheduler are inside. No Postgres, no Redis, no Node.
2. **Small enough to forget about.** The budget is 40 MB of memory idle and 96 MB while publishing a 500 MB video, and CI fails a release that goes over it. Measured: 5 to 12 MB idle, 25 to 27 MB at the peak ([docs/footprint.md](docs/footprint.md)).
3. **One post, many accounts.** Write once; any account can carry its own text, media and options. Groups ("Personal", "Music") pick their accounts in one click.
4. **No double posts.** Retries, token refresh, and no double posting after a crash or restart.
5. **34 platforms.** LinkedIn, X, Mastodon, Bluesky, Threads, Telegram, YouTube, WordPress, your own static site and more. LinkedIn and X are verified with real posts; the other 32 are waiting for their first. [The catalogue](docs/connectors/README.md) says what each platform needs before you start. Post through an unverified one, tell us how it went, and you are in the credits.
6. **Numbers for what you posted.** Sendcast collects views, reach, reactions, comments, shares and followers from YouTube and Instagram on a schedule, and from X when you turn it on (X charges for every read). For LinkedIn, import its creator analytics export. Ask for them with the `analytics-*` commands or the MCP tools ([docs/cli.md](docs/cli.md#analytics)).
7. **Keys you already know.** Linear's letters: `c` writes a post, `g` then `c` opens the calendar, `j` and `k` walk a list, ⌘↵ schedules, ⌘K finds any command, and `?` lists them all.
8. **Agents get the same powers as people.** Every operation of the web screens is also a CLI command with JSON in and out, and an MCP tool for Claude, Cursor and other clients.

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

## Quick start (five minutes)

On a Linux machine with systemd (a Raspberry Pi works). No sudo:

```sh
curl -fsSL https://raw.githubusercontent.com/WorldInnovationsDepartment/sendcast/main/install.sh | sh
```

The installer prints its plan, installs Sendcast for your user, starts it at boot, and prints a one-time link to choose your password. Lost it? `sendcast setup-link` prints a fresh one.

1. Open the link and choose a password. The instance listens on `127.0.0.1:8484`, so open it on that machine (`ssh -L 8484:127.0.0.1:8484 <machine>` from your laptop), or publish it on your private network with Tailscale Serve first (`docs/install.md`).
2. **Accounts → Connect**: follow the steps for LinkedIn, X or your site. Each platform's guide is in `docs/connectors/`.
3. **Compose**: pick accounts or a group, write, attach media, choose a time and schedule.

For agents: create an API token under **Settings**, then use the CLI (`docs/cli.md`) and the skill file `skills/sendcast/SKILL.md`.

On macOS, or without systemd, the same command installs only the program; run `sendcast serve`. To build from source: `cargo build --release`.

Don't want to host it yourself? [Tell me in Discussions](https://github.com/WorldInnovationsDepartment/sendcast/discussions).

### Read it before you run it

Piping a script from the internet into a shell asks for trust. The installer is one file with everything it writes inside it, so you can read it first, or have your AI assistant review it:

```sh
curl -fsSLO https://raw.githubusercontent.com/WorldInnovationsDepartment/sendcast/v0.5.0/install.sh
less install.sh
sh install.sh --dry-run   # prints the plan, changes nothing
sh install.sh
```

### Why sudo for `--system`?

`sh install.sh --system` installs a system service instead. Sendcast then runs as its own user, in a sandbox: your other programs cannot read its secret key and platform tokens, and it cannot see your files. Creating that user's service is what needs sudo, and the installer asks before it uses it. The default install needs no sudo but runs Sendcast as you. Details: `docs/install.md` and `docs/security.md`.

### Other ways to run it

With Docker, on `linux/amd64` or `linux/arm64`:

```sh
docker run -d --name sendcast -p 127.0.0.1:8484:8484 -v sendcast-data:/data \
  -e SENDCAST_TIME_ZONE=Europe/Kyiv ghcr.io/worldinnovationsdepartment/sendcast:latest
docker logs sendcast 2>&1 | grep -A1 'First start'
```

Or download a binary for Linux (x86_64, aarch64) or macOS (Apple silicon) from [Releases](https://github.com/WorldInnovationsDepartment/sendcast/releases).

## For agents

The CLI is generated from the same list of operations as the API, so it never falls behind the web screens. Every command prints JSON, and every error has a stable code, the path of the wrong input and a hint naming the command that fixes it.

```sh
sendcast tools                   # every command and what it does
sendcast help schedule-post      # inputs, defaults, an example, the output schema
```

Point it at an instance with `SENDCAST_URL` and keep the API token in `~/.config/sendcast/token` (`chmod 600`). The CLI never takes a token as an argument, so it never lands in shell history or an agent's transcript. Give your agent [skills/sendcast/SKILL.md](skills/sendcast/SKILL.md) and the [CLI reference](docs/cli.md).

### Works in Claude and Cursor

Every command is also an MCP tool. Add this to Claude Desktop or Cursor, with the token in `~/.config/sendcast/token`:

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

Or over HTTP, from Claude Code: `claude mcp add --transport http sendcast http://127.0.0.1:8484/mcp --header "Authorization: Bearer <token>"`. For an instance on a VM or another machine, use its [Tailscale Serve](docs/install.md#reach-it-from-your-phone-and-laptop-tailscale-serve) address, `https://<machine>.<tailnet>.ts.net`, in place of `http://127.0.0.1:8484`. The MCP server is on by default and can be turned off in Settings. See [docs/mcp.md](docs/mcp.md).

## Why Sendcast

I wanted to schedule my own posts without launching a monster. The open-source schedulers I found are built for teams and agencies, and they need their own machine: a database server, a cache and workers next to the app. That is overkill for one person. So the question became: what if it ran on a Raspberry Pi, or was so small that on a Mac it stays unnoticed, and it still works?

Sendcast is built for a solo creator, or a solo creator and their agents. It runs next to everything else, and keeps everything in one data folder you can back up with one command (`sendcast backup`).

It is not a team tool: one owner signs in, and there are no roles or approval flows. (It also suits a teal organisation, where nobody needs permission anyway.)

### How it compares

| | Sendcast | [Postiz](https://postiz.com) | [Mixpost](https://mixpost.app) | [Buffer](https://buffer.com) | [Typefully](https://typefully.com) |
|---|---|---|---|---|---|
| Built for | One person and their agents | People and teams, cloud or self-hosted | People, agencies and enterprises | Creators, brands and agencies | Writers and teams |
| Where it runs | Your machine | Your server or their cloud | Your server or their cloud | Their cloud | Their cloud |
| What you run to self-host | One binary; SQLite is inside | The app, Postgres, Redis, and Temporal with its own Postgres and Elasticsearch | PHP 8.3, MySQL or MariaDB, Redis, Supervisor and cron (or their Docker image) | Not self-hostable | Not self-hostable |
| Memory | 5 to 12 MB idle, measured on a Raspberry Pi | Tested on a 2 GB virtual machine | Not stated | Not your concern | Not your concern |
| Licence | AGPL-3.0-only | AGPL-3.0 | MIT for Lite; Pro is commercial | Proprietary | Proprietary |
| Teams | No | Yes | Yes | Yes | Yes |
| Analytics | YouTube, Instagram and X collected on a schedule; LinkedIn by import | Yes | Yes | Yes | Yes |

What we could check in their own docs, December 2026; corrections are welcome. If you need a team, or analytics from more platforms, one of the others is the better choice.

## Security

1. **Private by default.** The instance listens on `127.0.0.1` only. Reach it through an SSH tunnel, Tailscale Serve or your own `https` proxy; no platform needs to reach it.
2. **Secrets stay encrypted.** Platform tokens are encrypted with XChaCha20-Poly1305, the password is an Argon2id hash, and tokens never appear in logs or answers.
3. **Checked before every release.** A release is published only when the dependency audit, the secret scan, the workflow audit, the installer checks, the tests and the memory budget pass. Every binary and the image carry a signed build provenance attestation:

   ```sh
   gh attestation verify sendcast-aarch64-linux --repo WorldInnovationsDepartment/sendcast
   ```

4. **Known limits, written down.** One owner, no second factor, no built-in `https`, and API tokens with full control: [docs/security.md](docs/security.md).

Found a vulnerability? Please report it privately, as [SECURITY.md](SECURITY.md) describes.

## Documentation

| Guide | What it covers |
|---|---|
| [Install](docs/install.md) | User and system install, Tailscale Serve, container, upgrade and uninstall |
| [Configuration](docs/configuration.md) | Environment variables and the settings file |
| [Platforms](docs/connectors/README.md) | All 34 connectors, what each needs and how to set it up |
| [Command line](docs/cli.md) | Every command, for people and agents |
| [MCP server](docs/mcp.md) | Using Sendcast from Claude, Cursor and other MCP clients |
| [Backup](docs/backup.md) | What an instance is made of, backup and moving |
| [Security](docs/security.md) | The security limits of this version |
| [Footprint](docs/footprint.md) | Binary size and measured memory |
| [Adding a connector](docs/connectors/authoring.md) | How a platform is added |
| [Releasing](docs/releasing.md) | How a version is checked and published |

## Status

Version 0.1. What Sendcast does is specified in `openspec/specs/`, one folder per capability; finished changes are in `openspec/changes/archive/`. Releases follow [docs/releasing.md](docs/releasing.md).

## Contributing

Bug reports and real-world reports are welcome, especially a first real post through a connector that is not yet verified: open an issue with what you did and what happened. To work on the code: `cargo test`, and [docs/connectors/authoring.md](docs/connectors/authoring.md) for a new platform.

## Credits

Thanks to everyone who helped make Sendcast better:

1. [Yurii Paniv](https://github.com/robinhad): pointed out that the installer asked for sudo to write a system service straight from a script on the internet. Sendcast now installs without sudo.

<!-- Add people below: N. [Name](https://github.com/login): what they helped with. -->

## Licence

AGPL-3.0-only. Sendcast is written from scratch;

The web screens embed a Latin subset of [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) (regular and semibold), licensed under the SIL Open Font License 1.1; the licence text ships beside the fonts in `static/fonts/OFL.txt`.
