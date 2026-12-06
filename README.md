# Sendcast

Schedule posts to LinkedIn, X and your own static site from one small program you run yourself, on a Raspberry Pi or a cheap server. People use the web composer; agents use the CLI. Both go through the same operations.

- One binary with the web screens, an embedded SQLite database and the scheduler inside. No other services.
- One post, one target per account; any target can carry its own text, media and options.
- Account groups ("Personal", "Music") select their accounts in one step.
- Retries, token refresh, and no double posting after a crash or restart.
- Media is streamed from disk in small pieces; the memory budget is 40 MB idle and 96 MB while publishing a 500 MB video.

Launch video: [brand/launch/sendcast-launch.mp4](brand/launch/sendcast-launch.mp4) (vertical cut: [brand/launch/sendcast-launch-vertical.mp4](brand/launch/sendcast-launch-vertical.mp4)).

## Quick start (five minutes)

On a Linux machine with systemd (a Raspberry Pi works):

```sh
curl -fsSL https://raw.githubusercontent.com/WorldInnovationsDepartment/sendcast/main/install.sh | sh -s -- --service
sudo journalctl -u sendcast | grep -A1 'First start'
```

1. Open the one-time link from the log and choose a password. The instance listens on `127.0.0.1:8484`, so open it on that machine (`ssh -L 8484:127.0.0.1:8484 <machine>` from your laptop), or publish it on your private network with Tailscale Serve first (`docs/install.md`).
2. **Accounts → Connect**: follow the steps for LinkedIn, X or your site. Each platform's guide is in `docs/connectors/`.
3. **Compose**: pick accounts or a group, write, attach media, choose a time and schedule.

For agents: create an API token under **Settings**, then use the CLI (`docs/cli.md`) and the skill file `skills/sendcast/SKILL.md`.

On macOS, or without systemd, drop `--service` and run `sendcast serve`. To build from source: `cargo build --release`.

## Status

Version 0.1. The planning artifacts live in `openspec/changes/bootstrap-sendcast/`.

## Documentation

- `docs/install.md`: install script, systemd, Tailscale Serve, container
- `docs/configuration.md`: environment variables
- `docs/security.md`: the security limits of this version
- `docs/cli.md`: the command line, for people and agents
- `docs/connectors/git-site.md`: publishing articles to a static site
- `docs/backup.md`: what an instance is made of, backup and moving
- `docs/connectors/authoring.md`: adding a connector

## Licence

AGPL-3.0-only. Sendcast is written from scratch; [Postiz](https://github.com/gitroomhq/postiz-app) and [siar](https://github.com/dzulfikar08/siar) were studied for architecture and platform behaviour only.

The web screens embed a Latin subset of [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) (regular and semibold), licensed under the SIL Open Font License 1.1; the licence text ships beside the fonts in `static/fonts/OFL.txt`.
