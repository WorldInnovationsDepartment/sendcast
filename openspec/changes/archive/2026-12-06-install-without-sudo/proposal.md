# Proposal

## Why

The quick start asks for sudo twice: once when `install.sh` writes a system unit into `/etc/systemd/system`, and again for `sudo journalctl` to find the setup link. A developer who tried it called out a script from the internet quietly writing into systemd as a reason not to trust it. Sendcast itself needs no root: it listens on `127.0.0.1:8484` and already keeps its data in `~/.local/share/sendcast` by default. Only the installer asks for sudo.

## What Changes

- The installer's default becomes a **no-sudo user install**:
  - the binary goes to `~/.local/bin`;
  - a `systemd --user` unit goes to `~/.config/systemd/user`;
  - settings go in `~/.config/sendcast/env`;
  - linger is turned on so the service starts at boot and keeps running after logout.
- A new `--system` flag keeps today's hardened system service: a dynamic user, a sandbox and sudo. Before asking for sudo, the installer explains why it is needed: to lock Sendcast inside its own user and to keep its secrets away from the person's other programs.
- The installer picks system mode by itself when it runs as root or when a system install already exists. It never switches between modes silently. `--service` keeps working and means "install the service in the mode in use".
- The installer prints its plan before writing anything. It asks for confirmation only when a step needs sudo, reading the answer from the terminal; `--yes` answers for non-interactive runs. A new `--dry-run` prints the plan and stops.
- The installer becomes one self-contained file you can review:
  - the unit is embedded in the script instead of fetched from `main`;
  - the script body is wrapped in a function, so a truncated download runs nothing;
  - the unit points at the binary's real install path. Today the unit hardcodes `/usr/local/bin`, which breaks a custom `SENDCAST_BIN_DIR`.
- A new `sendcast setup-link` command prints a fresh one-time setup link, so the quick start no longer needs `journalctl`.
- `sendcast` reads `~/.config/sendcast/env` itself, so the service, the CLI and `setup-link` share one configuration, including `SENDCAST_PUBLIC_URL`.
- The README quick start becomes two commands with no sudo. It also shows a "download, read, then run" path with a URL pinned to a release tag, suggests asking an AI assistant to review the roughly 100-line script, and adds a short "Why sudo for `--system`?" note.
- **BREAKING (docs only):** the quick start no longer installs a system service. Existing system installs keep working and are upgraded in place.

## Capabilities

### New Capabilities
- `installation`: how Sendcast is installed and run as a service on a machine. Covers the user and system modes, the plan and confirmation, mode detection and upgrades, and the reviewable installer.

### Modified Capabilities
- `instance-access`: adds a command to print a fresh one-time setup link, and a settings file that the binary reads itself, so the service and the CLI see the same public address. The capability is defined in the in-progress `bootstrap-sendcast` change, so these are added requirements.

## Impact

- `install.sh`: rewritten around the two modes, the plan, the flags and the embedded unit files.
- `packaging/sendcast.service`: stays the reference copy of the system unit. A new `packaging/sendcast-user.service` is the reference copy of the user unit. The installer embeds both, and a test keeps them in sync.
- `src/config.rs`: reads the user settings file. The process environment still wins.
- `src/cli/mod.rs`: adds the `setup-link` command. `docs/cli.md` lists it.
- `README.md`, `docs/install.md`, `docs/security.md`: new quick start, both modes, a migration guide from system to user mode, and the security trade-off.
- CI: `shellcheck` and installer dry-run checks are added.
