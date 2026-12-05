# Sendcast

Schedule posts to LinkedIn, X and your own static site from one small program you run yourself, on a Raspberry Pi or a cheap server. People use the web composer; agents use the CLI. Both go through the same operations.

- One binary with the web screens, an embedded SQLite database and the scheduler inside. No other services.
- One post, one target per account; any target can carry its own text, media and options.
- Account groups ("Personal", "Music") select their accounts in one step.
- Retries, token refresh, and no double posting after a crash or restart.
- Media is streamed from disk in small pieces; the memory budget is 40 MB idle and 96 MB while publishing a 500 MB video.

## Status

Under construction. The planning artifacts live in `openspec/changes/bootstrap-sendcast/`.

## Build

```
cargo build --release
./target/release/sendcast --version
```

## Documentation

- `docs/configuration.md`: environment variables
- `docs/backup.md`: what an instance is made of, backup and moving
- `docs/connectors/authoring.md`: adding a connector

## Licence

AGPL-3.0-only. Sendcast is written from scratch; [Postiz](https://github.com/gitroomhq/postiz-app) and [siar](https://github.com/dzulfikar08/siar) were studied for architecture and platform behaviour only.
