#!/bin/sh
# Install Sendcast. This one file is everything that runs: it downloads only the release
# binary and its checksum, and the service files it writes are in it, below. Read it first,
# or ask your AI assistant to review it.
#
#   curl -fsSL https://raw.githubusercontent.com/WorldInnovationsDepartment/sendcast/main/install.sh | sh
#
# Without sudo (the default for a regular user), it installs:
#   ~/.local/bin/sendcast                     the program
#   ~/.config/systemd/user/sendcast.service   a user service that starts at boot (Linux, systemd)
#   ~/.config/sendcast/env                    settings, starting with your time zone
#   ~/.local/share/sendcast/                  data, made by Sendcast on its first start
#
# With --system it installs a system service instead: Sendcast runs as its own user in a
# sandbox, so your other programs cannot read its secret key or platform tokens. That needs
# sudo, and the installer asks before using it.
#
# Options:
#   --user          user install, no sudo (the default for a regular user)
#   --system        system service under its own user, sandboxed; uses sudo
#   --service       kept for older instructions: also install the service in system mode
#   --no-service    install only the program
#   --version TAG   a release tag such as v0.1.0 instead of the latest release
#   --yes           go ahead with sudo steps without asking (for scripts)
#   --dry-run       print what would happen and change nothing
#   -h, --help      show this help
#
# SENDCAST_BIN_DIR sets the folder for the program.
set -eu

REPO="WorldInnovationsDepartment/sendcast"
SYSTEM_UNIT="/etc/systemd/system/sendcast.service"
DOCS="https://github.com/$REPO/blob/main/docs/install.md"

say() { printf '%s\n' "$*"; }
die() { printf 'sendcast install: %s\n' "$*" >&2; exit 1; }

usage() {
  cat <<'HELP'
Install Sendcast.

  install.sh [--user | --system] [--service | --no-service] [--version TAG] [--yes] [--dry-run]

  --user          user install, no sudo (the default for a regular user)
  --system        system service under its own user, sandboxed; uses sudo
  --service       kept for older instructions: also install the service in system mode
  --no-service    install only the program
  --version TAG   a release tag such as v0.1.0 instead of the latest release
  --yes           go ahead with sudo steps without asking (for scripts)
  --dry-run       print what would happen and change nothing

SENDCAST_BIN_DIR sets the folder for the program. Details: docs/install.md
HELP
}

# ----------------------------------------------------------------------------------------
# Service files. These are byte for byte the files in packaging/ (scripts/test-install.sh
# checks it). @BIN_DIR@, @DATA_DIR@ and @CONFIG_DIR@ are filled in when they are written.

user_unit() {
  cat <<'SENDCAST_USER_UNIT'
# systemd user unit for Sendcast, the default install (no sudo). install.sh writes it to
# ~/.config/systemd/user/sendcast.service with @BIN_DIR@ replaced by the binary's folder.
# Settings go in ~/.config/sendcast/env, which sendcast reads itself (docs/configuration.md).
# Data stays in the binary's default folder, ~/.local/share/sendcast.
[Unit]
Description=Sendcast post scheduler
Documentation=https://github.com/WorldInnovationsDepartment/sendcast

[Service]
ExecStart=@BIN_DIR@/sendcast serve
Restart=on-failure
RestartSec=5
# Sendcast stops cleanly on SIGTERM; give an upload in progress time to save its progress.
TimeoutStopSec=30

# The sandbox that works without privileges. install.sh adds isolation.conf on top when
# this machine allows it (packaging/sendcast-user-isolation.conf).
NoNewPrivileges=yes
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX
RestrictNamespaces=yes
LockPersonality=yes
MemoryDenyWriteExecute=yes
SystemCallArchitectures=native
MemoryMax=256M

[Install]
WantedBy=default.target
SENDCAST_USER_UNIT
}

isolation_conf() {
  cat <<'SENDCAST_ISOLATION_CONF'
# Drop-in for the user unit: hides the rest of the home folder and the system from Sendcast.
# install.sh writes it to ~/.config/systemd/user/sendcast.service.d/isolation.conf, with the
# placeholders filled in, only after checking that this machine allows it.
[Service]
PrivateUsers=yes
ProtectSystem=strict
ProtectHome=tmpfs
BindPaths=@DATA_DIR@
BindReadOnlyPaths=@BIN_DIR@ -@CONFIG_DIR@
PrivateTmp=yes
PrivateDevices=yes
ProtectKernelTunables=yes
ProtectKernelModules=yes
ProtectControlGroups=yes
SENDCAST_ISOLATION_CONF
}

system_unit() {
  cat <<'SENDCAST_SYSTEM_UNIT'
# systemd system unit for Sendcast. Installed by install.sh --system, with @BIN_DIR@ replaced
# by the binary's folder. By hand: replace @BIN_DIR@, copy it to
# /etc/systemd/system/sendcast.service, then: systemctl enable --now sendcast
# Settings go in /etc/sendcast.env (see docs/configuration.md).
[Unit]
Description=Sendcast post scheduler
Documentation=https://github.com/WorldInnovationsDepartment/sendcast
After=network-online.target
Wants=network-online.target

[Service]
ExecStart=@BIN_DIR@/sendcast serve
EnvironmentFile=-/etc/sendcast.env
Environment=SENDCAST_DATA_DIR=/var/lib/sendcast
DynamicUser=yes
StateDirectory=sendcast
StateDirectoryMode=0700
Restart=on-failure
RestartSec=5
# Sendcast stops cleanly on SIGTERM; give an upload in progress time to save its progress.
TimeoutStopSec=30

NoNewPrivileges=yes
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes
PrivateDevices=yes
ProtectKernelTunables=yes
ProtectKernelModules=yes
ProtectControlGroups=yes
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX
RestrictNamespaces=yes
LockPersonality=yes
MemoryDenyWriteExecute=yes
SystemCallArchitectures=native
MemoryMax=256M

[Install]
WantedBy=multi-user.target
SENDCAST_SYSTEM_UNIT
}

fill() {
  sed -e "s|@BIN_DIR@|$BIN_DIR|g" -e "s|@DATA_DIR@|$DATA_DIR|g" -e "s|@CONFIG_DIR@|$CONFIG_DIR|g"
}

# ----------------------------------------------------------------------------------------
# The plan. install_steps runs twice: first to print every step (PHASE=plan), then to do
# them (PHASE=run). step returns non-zero in the plan phase, so the action after it is skipped.

step() { # step <needs root: 0|1> <description>
  n=$((n + 1))
  d=$2
  if [ "$1" = 1 ] && [ -n "$SUDO" ]; then
    NEEDS_SUDO=1
    d="$d  [sudo]"
  fi
  printf '  %d. %s\n' "$n" "$d"
  [ "$PHASE" = run ]
}

root() { # run a command as root: through sudo unless we are root already
  if [ -n "$SUDO" ]; then sudo "$@"; else "$@"; fi
}

sha256_of() { # sha256_of <root: 0|1> <file>
  if command -v sha256sum >/dev/null 2>&1; then sum=sha256sum; else sum="shasum -a 256"; fi
  # shellcheck disable=SC2086 # two words on macOS
  if [ "$1" = 1 ]; then root $sum "$2"; else $sum "$2"; fi | cut -d' ' -f1
}

# Put a file in its place as root's, with its mode, whoever made it. In one move, so a program
# that runs can be replaced and nobody sees half a file.
root_install() { # root_install <mode> <file> <destination>
  root install -o 0 -g 0 -m "$1" "$2" "$3.new"
  root mv -f "$3.new" "$3"
}

download() {
  if step 0 "Download $url and check its SHA-256"; then
    curl -fsSL "$url" -o "$tmp/sendcast"
    curl -fsSL "$url.sha256" -o "$tmp/sendcast.sha256"
    expected=$(cut -d' ' -f1 <"$tmp/sendcast.sha256")
    actual=$(sha256_of 0 "$tmp/sendcast")
    [ "$expected" = "$actual" ] || die "checksum mismatch: expected $expected, got $actual"
    chmod 755 "$tmp/sendcast"
  fi
}

install_binary() { # install_binary <needs root: 0|1>
  if step "$1" "Write $BIN_DIR/sendcast"; then
    if [ "$1" = 1 ]; then
      root mkdir -p "$BIN_DIR"
      root install -o 0 -g 0 -m 755 "$tmp/sendcast" "$BIN_DIR/sendcast.new"
      # Checked again now that only root can change it.
      actual=$(sha256_of 1 "$BIN_DIR/sendcast.new")
      if [ "$expected" != "$actual" ]; then
        root rm -f "$BIN_DIR/sendcast.new"
        die "the downloaded program changed before it was installed"
      fi
      root mv -f "$BIN_DIR/sendcast.new" "$BIN_DIR/sendcast"
    else
      mkdir -p "$BIN_DIR"
      mv "$tmp/sendcast" "$BIN_DIR/sendcast"
    fi
  fi
}

# Wait until the instance answers on its port, so `setup-link` comes after its own link.
wait_for_port() {
  listen=127.0.0.1:8484
  if [ -f "$1" ]; then
    l=$(sed -n 's/^SENDCAST_LISTEN=//p' "$1" | tail -n 1 | tr -d "\"'")
    if [ -n "$l" ]; then listen=$(printf '%s' "$l" | sed 's/^0\.0\.0\.0:/127.0.0.1:/'); fi
  fi
  i=0
  while [ $i -lt 30 ]; do
    curl -s -o /dev/null "http://$listen/" && return 0
    sleep 1
    i=$((i + 1))
  done
  return 1
}

user_steps() {
  download
  install_binary 0
  [ "$SERVICE" = 1 ] || return 0

  if step 0 "Write $UNIT_DIR/sendcast.service (the user service, below in this script)"; then
    mkdir -p "$UNIT_DIR"
    user_unit | fill >"$UNIT_DIR/sendcast.service"
  fi
  if [ ! -f "$ENV_FILE" ]; then
    if step 0 "Write $ENV_FILE with your time zone ($TZ_NAME)"; then
      mkdir -p "$CONFIG_DIR"
      {
        say "# Sendcast settings, read by sendcast itself. See docs/configuration.md."
        say "SENDCAST_TIME_ZONE=$TZ_NAME"
        if [ "$DATA_DIR" != "$HOME/.local/share/sendcast" ]; then say "SENDCAST_DATA_DIR=$DATA_DIR"; fi
      } >"$ENV_FILE"
      chmod 600 "$ENV_FILE"
    fi
  fi
  if step 0 "Create $DATA_DIR (mode 700) for the data"; then
    mkdir -p "$DATA_DIR"
    chmod 700 "$DATA_DIR"
  fi
  if step 0 "Check whether this machine can hide the rest of your home folder from the service; if so, write $UNIT_DIR/sendcast.service.d/isolation.conf"; then
    if systemd-run --user --wait --quiet --collect -p PrivateUsers=yes -p ProtectHome=tmpfs true >/dev/null 2>&1; then
      mkdir -p "$UNIT_DIR/sendcast.service.d"
      isolation_conf | fill >"$UNIT_DIR/sendcast.service.d/isolation.conf"
      ISOLATION=full
    else
      rm -f "$UNIT_DIR/sendcast.service.d/isolation.conf"
      ISOLATION=basic
    fi
  fi
  if step 0 "Run: systemctl --user daemon-reload, enable sendcast, restart sendcast"; then
    systemctl --user daemon-reload
    systemctl --user enable --quiet sendcast
    systemctl --user restart sendcast
    sleep 2
    if ! systemctl --user is-active --quiet sendcast && [ "$ISOLATION" = full ]; then
      say "     The service did not start with isolation; starting it with the basic sandbox."
      rm -f "$UNIT_DIR/sendcast.service.d/isolation.conf"
      ISOLATION=basic
      systemctl --user daemon-reload
      systemctl --user restart sendcast
      sleep 2
    fi
    systemctl --user is-active --quiet sendcast ||
      die "the service did not start. See: journalctl --user -u sendcast -n 50"
  fi
  if step 0 "Run: loginctl enable-linger $USER_NAME (start at boot, keep running after you log out)"; then
    loginctl enable-linger "$USER_NAME" >/dev/null 2>&1 || true
    if [ "$(loginctl show-user "$USER_NAME" -p Linger --value 2>/dev/null)" = yes ]; then
      LINGER=yes
    else
      LINGER=no
    fi
  fi
}

# Installers up to v0.8.0 left the settings to the installing user, readable by everyone.
own_settings() {
  if step 1 "Make /etc/sendcast.env readable by root only (mode 600)"; then
    root chown 0:0 /etc/sendcast.env
    root chmod 600 /etc/sendcast.env
  fi
}

system_steps() {
  download
  # A program the system service runs belongs to root, also in a folder this user can write to.
  if [ "$SERVICE" = 1 ] || [ -f "$SYSTEM_UNIT" ]; then
    install_binary 1
  elif [ -w "$BIN_DIR" ] || { [ ! -e "$BIN_DIR" ] && [ -w "$(dirname "$BIN_DIR")" ]; }; then
    install_binary 0
  else
    install_binary 1
  fi
  if [ "$SERVICE" = 1 ]; then
    if step 1 "Write $SYSTEM_UNIT (the system service, below in this script)"; then
      system_unit | fill >"$tmp/sendcast.service"
      root_install 644 "$tmp/sendcast.service" "$SYSTEM_UNIT"
    fi
    if [ ! -f /etc/sendcast.env ]; then
      if step 1 "Write /etc/sendcast.env with your time zone ($TZ_NAME)"; then
        printf 'SENDCAST_TIME_ZONE=%s\n' "$TZ_NAME" >"$tmp/sendcast.env"
        root_install 600 "$tmp/sendcast.env" /etc/sendcast.env
      fi
    else
      own_settings
    fi
    if step 1 "Run: systemctl daemon-reload, enable sendcast, restart sendcast"; then
      root systemctl daemon-reload
      root systemctl enable --quiet sendcast
      root systemctl restart sendcast
    fi
  elif [ -f "$SYSTEM_UNIT" ]; then
    if step 1 "Make root the owner of $SYSTEM_UNIT (mode 644)"; then
      root chown 0:0 "$SYSTEM_UNIT"
      root chmod 644 "$SYSTEM_UNIT"
    fi
    if [ -f /etc/sendcast.env ]; then own_settings; fi
    if step 1 "Run: systemctl restart sendcast, so the service uses the new program"; then
      root systemctl restart sendcast
    fi
  fi
}

install_steps() {
  n=0
  if [ "$MODE" = user ]; then user_steps; else system_steps; fi
}

# ----------------------------------------------------------------------------------------

main() {
  WANT=""
  SERVICE_FLAG=""
  VERSION="latest"
  YES=0
  DRY=0
  while [ $# -gt 0 ]; do
    case "$1" in
      --user) WANT=user ;;
      --system) WANT=system ;;
      --service) SERVICE_FLAG=1 ;;
      --no-service) SERVICE_FLAG=0 ;;
      --version)
        [ $# -ge 2 ] || die "--version needs a tag, for example --version v0.1.0"
        VERSION="$2"
        shift
        ;;
      --yes | -y) YES=1 ;;
      --dry-run) DRY=1 ;;
      -h | --help)
        usage
        exit 0
        ;;
      *)
        usage >&2
        printf 'sendcast install: unknown option %s\n' "$1" >&2
        exit 2
        ;;
    esac
    shift
  done

  os=$(uname -s)
  arch=$(uname -m)
  case "$os/$arch" in
    Linux/x86_64 | Linux/amd64) asset="sendcast-x86_64-linux" ;;
    Linux/aarch64 | Linux/arm64) asset="sendcast-aarch64-linux" ;;
    Darwin/arm64) asset="sendcast-aarch64-macos" ;;
    *) die "no release for $os/$arch. Build from source: cargo build --release" ;;
  esac
  if [ "$VERSION" = latest ]; then
    url="https://github.com/$REPO/releases/latest/download/$asset"
  else
    url="https://github.com/$REPO/releases/download/$VERSION/$asset"
  fi

  # Which mode, and why. Never switch an existing system install to a user one.
  uid=$(id -u)
  if [ -n "$WANT" ]; then
    MODE=$WANT
    why="you asked for it"
  elif [ "$uid" -eq 0 ]; then
    MODE=system
    why="it runs as root"
  elif [ -f "$SYSTEM_UNIT" ]; then
    MODE=system
    why="one already exists at $SYSTEM_UNIT, so it is upgraded"
  else
    MODE=user
    why="the default for a regular user"
  fi
  if [ "$MODE" = user ] && [ "$uid" -eq 0 ]; then
    die "--user installs for the user who runs the script; run it as that user, without sudo"
  fi
  if [ "$MODE" = user ] && [ -f "$SYSTEM_UNIT" ]; then
    die "a system install exists ($SYSTEM_UNIT). A user install next to it would be a second, empty instance on the same port.
To move it to a user install, follow 'Move from a system install to a user install' in $DOCS
To upgrade it, run the installer without --user."
  fi

  SUDO=sudo
  if [ "$uid" -eq 0 ]; then SUDO=""; fi
  USER_NAME=$(id -un)
  TZ_NAME=$(timedatectl show -p Timezone --value 2>/dev/null || true)
  if [ -z "$TZ_NAME" ]; then TZ_NAME=UTC; fi
  HAS_SYSTEMD=0
  if [ "$os" = Linux ] && command -v systemctl >/dev/null 2>&1; then HAS_SYSTEMD=1; fi

  if [ "$MODE" = user ]; then
    BIN_DIR="${SENDCAST_BIN_DIR:-$HOME/.local/bin}"
    CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/sendcast"
    DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/sendcast"
    UNIT_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
    ENV_FILE="$CONFIG_DIR/env"
    SERVICE=1
    if [ "$SERVICE_FLAG" = 0 ]; then SERVICE=0; fi
    NO_SERVICE_WHY=""
    if [ "$SERVICE" = 1 ] && [ "$HAS_SYSTEMD" = 0 ]; then
      SERVICE=0
      NO_SERVICE_WHY="this machine has no systemd"
    elif [ "$SERVICE" = 1 ] && ! systemctl --user show-environment >/dev/null 2>&1; then
      SERVICE=0
      NO_SERVICE_WHY="systemctl --user cannot reach your service manager (common after su, or in a container)"
    fi
  else
    BIN_DIR="${SENDCAST_BIN_DIR:-/usr/local/bin}"
    CONFIG_DIR=/etc
    DATA_DIR=/var/lib/sendcast
    SERVICE=0
    if [ "$WANT" = system ] || [ "$SERVICE_FLAG" = 1 ]; then SERVICE=1; fi
    if [ "$SERVICE_FLAG" = 0 ]; then SERVICE=0; fi
    if [ "$SERVICE" = 1 ] && [ "$HAS_SYSTEMD" = 0 ]; then
      die "the system service needs Linux with systemd. Install only the program with --no-service."
    fi
  fi

  if [ "$MODE" = user ]; then
    say "Sendcast: user install, no sudo ($why)."
  else
    say "Sendcast: system install ($why)."
  fi
  say "Plan:"
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  NEEDS_SUDO=0
  ISOLATION=""
  LINGER=""
  PHASE=plan
  install_steps
  if [ -n "${NO_SERVICE_WHY:-}" ]; then say "  No service: $NO_SERVICE_WHY."; fi
  say ""

  if [ "$DRY" = 1 ]; then
    say "Dry run: nothing was changed."
    exit 0
  fi

  if [ "$NEEDS_SUDO" = 1 ]; then
    say "Why sudo: the system install runs Sendcast as its own user, in a sandbox. Your other"
    say "programs cannot read its secret key and platform tokens, and it cannot see your files."
    say "Writing that service and its program to system folders is what needs sudo."
    if [ "$YES" != 1 ]; then
      if ! (: </dev/tty) 2>/dev/null; then
        die "the steps marked [sudo] need your confirmation and there is no terminal to ask. Rerun with --yes to go ahead."
      fi
      printf 'Go ahead? [y/N] ' >/dev/tty
      answer=""
      read -r answer </dev/tty || true
      case "$answer" in
        y | Y | yes | Yes | YES) ;;
        *)
          say "Nothing was changed."
          exit 1
          ;;
      esac
    fi
  fi

  say "Installing:"
  PHASE=run
  install_steps
  say ""
  version=$("$BIN_DIR/sendcast" --version | sed -n 's/.*"version": *"\([^"]*\)".*/\1/p')
  say "Installed $BIN_DIR/sendcast $version."

  case ":$PATH:" in
    *":$BIN_DIR:"*) ;;
    *)
      say "$BIN_DIR is not on your PATH. Add it, for example:"
      say "  echo 'export PATH=\"$BIN_DIR:\$PATH\"' >> ~/.profile && . ~/.profile"
      ;;
  esac

  if [ "$MODE" = user ] && [ "$SERVICE" = 1 ]; then
    if [ "$ISOLATION" = full ]; then
      say "Sandbox: full. The service sees only its own data, settings and program in your home folder."
    else
      say "Sandbox: basic. This machine does not allow hiding your home folder from the service;"
      say "for full isolation, use the system install (--system)."
    fi
    if [ "$LINGER" = yes ]; then
      say "Sendcast starts at boot and keeps running after you log out."
    else
      say "Could not turn on lingering. Without it Sendcast stops when you log out and does not"
      say "start at boot. Turn it on with: sudo loginctl enable-linger $USER_NAME"
    fi
    if wait_for_port "$ENV_FILE"; then
      if link=$("$BIN_DIR/sendcast" setup-link 2>/dev/null); then
        link=$(printf '%s' "$link" | sed -n 's/.*"setup_link": *"\([^"]*\)".*/\1/p')
        say ""
        say "Open this one-time link to choose your password:"
        say "  $link"
        say "(Print a new one any time with: sendcast setup-link)"
      else
        say "Sendcast is running; setup is already done."
      fi
    else
      say "Sendcast has not answered yet. Print the setup link once it has: sendcast setup-link"
      say "Its log: journalctl --user -u sendcast -n 50"
    fi
  elif [ "$MODE" = system ] && [ "$SERVICE" = 1 ]; then
    sleep 2
    say ""
    say "Sendcast is running. The first-start setup link is in its log:"
    root journalctl -u sendcast --no-pager -n 20 | grep -A1 'First start' || true
  else
    say "Start it with: sendcast serve"
    if [ "$os" = Linux ]; then say "Or install it as a sandboxed system service: rerun with --system"; fi
  fi
  if [ "$SERVICE" = 1 ]; then
    say "Next: publish it on your private network, see $DOCS (Tailscale Serve)."
  fi
}

main "$@"
