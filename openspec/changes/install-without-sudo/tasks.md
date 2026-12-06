# Tasks

## 1. Settings file read by the binary

- [x] 1.1 In `src/config.rs`, load `$XDG_CONFIG_HOME/sendcast/env` (or `~/.config/sendcast/env`) into the variable map under the process environment. Accept `NAME=value`, `#` comments and blank lines; report a bad line as a `ConfigError` naming the file and line. Verify with unit tests: value from file, environment wins, missing file ignored, bad line rejected
- [x] 1.2 Document the settings file and its precedence in `docs/configuration.md`; verify the doc names both paths and the precedence rule

## 2. `sendcast setup-link`

- [x] 2.1 Add a way to open an existing data folder without creating it (fail with a not-found error naming the folder when there is no database). Verify with a unit test that an empty folder is left untouched
- [x] 2.2 Add the `setup-link` command next to `token` and `backup` in `src/cli/mod.rs`: print `{"setup_link": ...}` from `core::auth::setup_link`; exit 5 when setup is done; exit 4 with the hint naming the folder and `sudo journalctl -u sendcast` when there is no instance. Verify with `tests/cli_binary.rs` cases: fresh link works and the earlier one stops, after-setup conflict, no-instance error creates nothing, public address from the settings file
- [x] 2.3 List `setup-link` in `docs/cli.md` and in the command list printed by `sendcast tools`; verify the existing `docs_list_every_command` test passes

## 3. Unit files

- [x] 3.1 Add `packaging/sendcast-user.service` (base sandbox from design decision 4, no `StateDirectory`, no `EnvironmentFile`, `ExecStart` placeholder for the binary path) and `packaging/sendcast-user-isolation.conf` (the drop-in). Verify with `systemd-analyze --user verify` in CI on ubuntu-latest
- [x] 3.2 Change `packaging/sendcast.service` to use the same `ExecStart` placeholder; verify `systemd-analyze verify` still passes after substitution

## 4. Installer

- [x] 4.1 Restructure `install.sh` into a `main()` called on the last line, POSIX sh, with flags `--user`, `--system`, `--service` (alias), `--yes`, `--dry-run`, `--version`. Verify with `shellcheck -s sh install.sh` and `sh install.sh --help`
- [x] 4.2 Implement mode detection (design decision 2) including the refusal of user mode next to a system unit; verify with a test script that runs `--dry-run` with a faked root id and a faked unit path and checks the chosen mode and message
- [x] 4.3 Implement the plan: collect steps, print them, `--dry-run` exits 0, sudo steps prompt via `/dev/tty`, stop without tty and without `--yes`. Verify `--dry-run` writes nothing (compare a temp HOME before and after) and that `</dev/null` without `--yes` stops before a sudo step
- [x] 4.4 Implement the user install: binary to `~/.local/bin` (PATH hint when missing), embedded user unit with the real path, `~/.config/sendcast/env` with the time zone when absent, isolation probe and drop-in, `daemon-reload`, `enable --now`, post-start `is-active` check with drop-in fallback, linger with its fallback message, no-user-bus fallback. Verify on an ubuntu-latest CI runner with a user session: service active, `loginctl show-user -p Linger` is yes, `sendcast setup-link` prints a link that `curl` gets a 200 from
- [x] 4.5 Implement the system install from the embedded system unit with the real binary path, the "why sudo" explanation before the first sudo step, and the old behaviour otherwise; verify in CI with `--system --yes` that the unit is active and its `ExecStart` matches `SENDCAST_BIN_DIR`
- [x] 4.6 Add a test that the heredocs in `install.sh` match `packaging/*` byte for byte (after placeholder substitution); verify it fails when one side is edited
- [ ] 4.7 Add a CI job running 4.1 to 4.6 (shellcheck, dry-run cases, user install, system install); verify the job passes on a branch push

## 5. Docs

- [x] 5.1 Rewrite the README quick start: two commands with no sudo (`curl ... | sh`, then `sendcast setup-link`), the pinned "download, read, then run" path with the suggestion to have an AI assistant review the script, and a short "Why sudo for `--system`?" note. Verify every command in it against a CI user install from 4.4
- [x] 5.2 Update `docs/install.md`: both modes, what each writes, upgrade, lingering, the system-to-user migration steps, and uninstall for both modes. Verify the uninstall steps leave no files in a CI run
- [x] 5.3 Add the user-mode trade-off (programs running as the user can read the secrets) to the limits in `docs/security.md`; verify the `--system` explanation in the installer uses the same wording

## 6. Integration

- [x] 6.1 On a Raspberry Pi OS bookworm machine, run the README quick start as written, reboot, and confirm the service comes back and the setup link works; record in `docs/footprint.md` whether `MemoryMax` takes effect
- [x] 6.2 Upgrade check: on a machine with today's system install, run the new installer without flags and confirm it stays in system mode with the data intact
