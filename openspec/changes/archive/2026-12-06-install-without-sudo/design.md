# Design

## Context

Motivation: see proposal.md (Why).

The current state, as read from the code:

1. `install.sh` defaults `BIN_DIR` to `/usr/local/bin`, so even a plain install uses sudo on most machines. `--service` fetches `packaging/sendcast.service` from `main` with no checksum, writes `/etc/sendcast.env`, and enables the unit.
2. The system unit hardcodes `ExecStart=/usr/local/bin/sendcast`, runs with `DynamicUser=yes`, keeps its data in `/var/lib/private/sendcast`, and applies a full sandbox.
3. `src/config.rs` reads only the process environment. The default data folder is `$XDG_DATA_HOME/sendcast` or `~/.local/share/sendcast`, and the default listen address is `127.0.0.1:8484`. Neither needs root.
4. The CLI's local mode (no `SENDCAST_URL`) opens the default data folder with `App::open`, which creates it if missing. On a system install, that means a CLI run in a shell opens a second, empty instance.
5. `core::auth::setup_link` stores only the hash of a fresh token and returns the link. Calling it again replaces the token.

A second opinion from another model (Fable) agreed with this design. It also raised items 6 to 9 under Decisions and the risks below.

## Goals / Non-Goals

**Goals:**
- A quick start with no sudo and no `journalctl`.
- An installer short and self-contained enough to read in one sitting, or to paste into an AI assistant for review.
- The service, the CLI and `setup-link` see the same data folder and settings in the default mode.

**Non-Goals:**
- Automatic migration from a system install to a user install. It is documented as manual steps instead.
- Platforms without systemd (macOS launchd, OpenRC, Windows). On these the binary installs and `sendcast serve` is printed, as today.
- Signing releases. The checksum stays a guard against corruption, not tampering, and the docs say so.

## Decisions

1. **The user install is the default and `--system` is opt-in.**
   - First impressions and trust at install time matter more for a new project than sandbox depth, and much of the sandbox survives in a user unit (decision 4).
   - The user install also removes the trap in Context item 4, because the CLI and the service share one folder.
   - Alternative: keep system mode as the default and add user mode as an option. Rejected: the first command people see would still ask for sudo, which is exactly the complaint.

2. **Mode detection rules, in order:**
   1. `--system` or `--user` given: use it.
   2. Running as root: system.
   3. `/etc/systemd/system/sendcast.service` exists: system (an upgrade).
   4. Otherwise: user.

   `--user` together with an existing system unit is refused, with a pointer to the migration steps, to avoid a port clash and an empty second instance. `--service` stays a no-op alias for "install the service in the chosen mode". Without `--service` in system mode, the installer only replaces the binary, which is today's upgrade path.

3. **Paths in user mode:**
   - `~/.local/bin/sendcast`;
   - `~/.config/systemd/user/sendcast.service`;
   - `~/.config/sendcast/env`, created with `SENDCAST_TIME_ZONE` taken from `timedatectl`, the same as today;
   - data in the binary's default folder.

   The unit sets no `SENDCAST_DATA_DIR` and no `StateDirectory=`. In user units, `StateDirectory=` maps to `$XDG_STATE_HOME`, not the binary's default data folder.

4. **The user-unit sandbox has two layers.**
   - The base unit holds what needs no namespaces: `NoNewPrivileges`, `RestrictAddressFamilies`, `RestrictNamespaces`, `LockPersonality`, `MemoryDenyWriteExecute`, `SystemCallArchitectures`, `MemoryMax`, `Restart`, `TimeoutStopSec`.
   - A drop-in (`sendcast.service.d/isolation.conf`) adds `PrivateUsers=yes`, `ProtectSystem=strict`, `ProtectHome=tmpfs`, `BindPaths=<data folder>`, `BindReadOnlyPaths=<binary folder> <config folder>`, `PrivateTmp`, `PrivateDevices`, and `ProtectKernel*`. `PrivateUsers=yes` is written out because systemd before version 254 does not imply it in user units.
   - The installer writes the drop-in only if `systemd-run --user --wait -p PrivateUsers=yes -p ProtectHome=tmpfs true` succeeds, and reports "full isolation" or "basic sandbox".
   - Alternative: always write the full unit. Rejected: on machines that restrict unprivileged user namespaces, such as Ubuntu 24.04's AppArmor rule, the service would fail to start instead of running with less isolation.

5. **Lingering:** `loginctl enable-linger "$USER"`, confirmed with `loginctl show-user "$USER" -p Linger`. Upstream polkit allows enabling lingering for yourself, so a failure comes from a distro policy. On failure the install continues and prints the sudo command and what happens without lingering.

6. **Plan and confirmation:**
   - The script builds a list of steps and prints it first.
   - It prompts with `read answer < /dev/tty` only when a step needs sudo. With no readable tty and no `--yes`, it stops before that step.
   - `--dry-run` prints the plan and exits 0.
   - A user install does not prompt. It writes only to the user's home, and stopping a `curl | sh` to ask "are you sure?" teaches people to press Enter.

7. **One reviewable file:**
   - Both units, and the drop-in, are embedded as heredocs. `packaging/*.service` stay as reference copies, and a test checks they match the heredocs byte for byte.
   - The whole body is a `main()` function called on the last line.
   - `ExecStart=` is written from the real `BIN_DIR`.
   - The README pins the two-step install URL to a release tag.

8. **`sendcast setup-link` is a CLI command outside the API, next to `token` and `backup`.**
   - It opens the local data folder **without creating it**. If there is no database there, it fails with exit 4 and a hint naming the folder and `sudo journalctl -u sendcast` for system installs.
   - Otherwise it calls `setup_link` and prints `{"setup_link": "..."}` per the CLI's JSON output rule. If setup is done, it fails with a conflict (exit 5).
   - Alternative: write the link to a file in the data folder at start. Rejected: it keeps a live secret on disk, and a file cannot make a fresh link once the first one is lost.
   - Running `setup-link` against a system install is out of scope. Its data folder belongs to a dynamic user, and opening the SQLite database as root could leave root-owned WAL files. Those users keep `journalctl`.

9. **The settings file is read by the binary.**
   - `Config::from_env` loads `$XDG_CONFIG_HOME/sendcast/env`, or `~/.config/sendcast/env`, into the variable map before the process environment, so the environment wins.
   - The format is the `EnvironmentFile` subset: `NAME=value`, `#` comments and blank lines. A bad line is a config error naming the file and line.
   - The user unit does not use `EnvironmentFile=`, so there is one source of truth. The system unit keeps `EnvironmentFile=/etc/sendcast.env`. A dynamic user has no home folder, so the user file is never found there.

## Risks / Trade-offs

- [In user mode, any program running as the user can read `secret.key` and the database, and with them every platform token] → `docs/security.md` and the `--system` explanation say this plainly, and the README's "Why sudo?" note offers `--system` to anyone who wants that boundary.
- [Lingering refused by distro policy, so the service stops at logout] → The install never fails on it; it prints the exact command and the consequence.
- [No user bus after `su`, or in a container] → The installer detects it with `systemctl --user show-environment`, installs the binary, and prints `sendcast serve` and `--system`.
- [Existing users run the old README command with `--service`] → Mode detection keeps them in system mode and upgrades in place.
- [The isolation probe passes but a directive still fails at runtime on an unusual kernel] → After starting, the installer checks `systemctl --user is-active`. If the service is not active, it removes the drop-in, restarts, and reports "basic sandbox".
- [`MemoryMax` is a no-op where the memory cgroup controller is off, as on some Raspberry Pi kernels] → This is today's behaviour in both modes. The open question below covers it.
- [Shell differences (dash, busybox)] → Keep to POSIX sh and run `shellcheck -s sh` in CI.

## Migration Plan

1. Existing system installs: rerunning the installer detects the unit and upgrades in place. Nothing changes for them.
2. Moving from system to user mode is documented in `docs/install.md`:
   1. stop and disable the system unit;
   2. copy `/var/lib/private/sendcast` (including `secret.key`) to `~/.local/share/sendcast` and give it to the user;
   3. move `/etc/sendcast.env` to `~/.config/sendcast/env`;
   4. remove the system unit;
   5. run the installer.
3. Rollback: rerun the previous release's `install.sh --service`. The data format does not change.

## Open Questions

- Does `MemoryMax=256M` take effect on Raspberry Pi OS bookworm? One check on a Pi; the outcome only changes a note in `docs/footprint.md`.
