# Sendcast

Schedule posts to LinkedIn, X and your own static site from one small program you run yourself, on a Raspberry Pi or a cheap server. People use the web composer; agents use the CLI. Both go through the same operations.

- One binary with the web screens, an embedded SQLite database and the scheduler inside. No other services.
- One post, one target per account; any target can carry its own text, media and options.
- Account groups ("Personal", "Music") select their accounts in one step.
- Retries, token refresh, and no double posting after a crash or restart.
- Media is streamed from disk in small pieces; the memory budget is 40 MB idle and 96 MB while publishing a 500 MB video.

Launch video: [brand/launch/sendcast-launch.mp4](brand/launch/sendcast-launch.mp4) (vertical cut: [brand/launch/sendcast-launch-vertical.mp4](brand/launch/sendcast-launch-vertical.mp4)).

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

### Read it before you run it

Piping a script from the internet into a shell asks for trust. The installer is one file with everything it writes inside it, so you can read it first, or have your AI assistant review it:

```sh
curl -fsSLO https://raw.githubusercontent.com/WorldInnovationsDepartment/sendcast/v0.1.0/install.sh
less install.sh
sh install.sh --dry-run   # prints the plan, changes nothing
sh install.sh
```

### Why sudo for `--system`?

`sh install.sh --system` installs a system service instead. Sendcast then runs as its own user, in a sandbox: your other programs cannot read its secret key and platform tokens, and it cannot see your files. Creating that user's service is what needs sudo, and the installer asks before it uses it. The default install needs no sudo but runs Sendcast as you. Details: `docs/install.md` and `docs/security.md`.

## Status

Version 0.1. The planning artifacts live in `openspec/changes/bootstrap-sendcast/`.

## Documentation

- `docs/install.md`: install script (user and system install), Tailscale Serve, container, upgrade and uninstall
- `docs/configuration.md`: environment variables and the settings file
- `docs/security.md`: the security limits of this version
- `docs/cli.md`: the command line, for people and agents
- `docs/connectors/git-site.md`: publishing articles to a static site
- `docs/backup.md`: what an instance is made of, backup and moving
- `docs/connectors/authoring.md`: adding a connector

## Credits

Thanks to everyone who helped make Sendcast better:

1. [Yurii Paniv](https://github.com/robinhad): pointed out that the installer asked for sudo to write a system service straight from a script on the internet. Sendcast now installs without sudo.

<!-- Add people below: N. [Name](https://github.com/login): what they helped with. -->

## Licence

AGPL-3.0-only. Sendcast is written from scratch; [Postiz](https://github.com/gitroomhq/postiz-app) and [siar](https://github.com/dzulfikar08/siar) were studied for architecture and platform behaviour only.

The web screens embed a Latin subset of [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) (regular and semibold), licensed under the SIL Open Font License 1.1; the licence text ships beside the fonts in `static/fonts/OFL.txt`.
