#!/bin/sh
# Tests for install.sh. Fakes `id` and `curl` through PATH, so the installer itself has no
# test hooks.
#
#   scripts/test-install.sh               embedded units match packaging/, flags, mode choice,
#                                         plan, dry run, no-terminal refusal, truncated script.
#                                         Needs Linux with systemctl; the "system install
#                                         exists" cases also need root or passwordless sudo.
#   scripts/test-install.sh user <bin>    a real user install of the Linux binary <bin>, then
#                                         setup-link and the web page. Run as a regular user
#                                         with a systemd user manager.
#   scripts/test-install.sh system <bin>  a real system install with SENDCAST_BIN_DIR=/opt/sc/bin.
#                                         Needs passwordless sudo.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
installer="$root/install.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fails=0

fail() {
  printf 'FAIL: %s\n' "$*" >&2
  fails=$((fails + 1))
}
pass() { printf 'ok: %s\n' "$*"; }

# as_root <command...>: run as root, through sudo when needed. Fails if neither works.
as_root() {
  if [ "$(id -u)" -eq 0 ]; then "$@"; else sudo -n "$@"; fi
}

# A PATH with a fake `id` that says uid 1000 and user "tester".
fake_user_path() {
  mkdir -p "$work/fakeid"
  real_id=$(command -v id)
  cat >"$work/fakeid/id" <<EOF
#!/bin/sh
case "\${1:-}" in
  -u) echo 1000 ;;
  -un) echo tester ;;
  *) exec $real_id "\$@" ;;
esac
EOF
  chmod 755 "$work/fakeid/id"
  printf '%s' "$work/fakeid:$PATH"
}

# A fake `curl` that serves the release binary and its checksum from a local file.
fake_curl_path() { # fake_curl_path <binary>
  mkdir -p "$work/fakecurl"
  real_curl=$(command -v curl)
  sum=$(sha256sum "$1" | cut -d' ' -f1)
  cat >"$work/fakecurl/curl" <<EOF
#!/bin/sh
url=""; out=""
prev=""
for a in "\$@"; do
  case "\$prev" in -o) out=\$a ;; esac
  case "\$a" in https://github.com/*/releases/*) url=\$a ;; esac
  prev=\$a
done
case "\$url" in
  *.sha256) echo "$sum  sendcast" >"\$out" ;;
  ?*) cp "$1" "\$out" ;;
  *) exec $real_curl "\$@" ;;
esac
EOF
  chmod 755 "$work/fakecurl/curl"
}

snapshot() { find "$1" -exec ls -ld {} + 2>/dev/null | sort; }

# ------------------------------------------------------------------------------------------
static_tests() {
  # The service files in install.sh are byte for byte the ones in packaging/.
  for pair in "SENDCAST_USER_UNIT sendcast-user.service" \
    "SENDCAST_ISOLATION_CONF sendcast-user-isolation.conf" \
    "SENDCAST_SYSTEM_UNIT sendcast.service"; do
    marker=${pair%% *}
    file=${pair#* }
    sed -n "/<<'$marker'\$/,/^$marker\$/p" "$installer" | sed '1d;$d' >"$work/embedded"
    if cmp -s "$work/embedded" "$root/packaging/$file"; then
      pass "install.sh embeds packaging/$file unchanged"
    else
      fail "install.sh and packaging/$file differ"
      diff "$root/packaging/$file" "$work/embedded" >&2 || true
    fi
  done

  home="$work/home"
  mkdir -p "$home"
  user_path=$(fake_user_path)
  run_as_user() { env -i HOME="$home" PATH="$user_path" sh "$installer" "$@" </dev/null 2>&1; }

  # Unknown option: exit 2.
  if run_as_user --frobnicate >/dev/null; then fail "unknown option accepted"; else
    code=$?
    if [ "$code" = 2 ]; then pass "unknown option exits 2"; else fail "unknown option exits $code"; fi
  fi

  # Help prints the options.
  if run_as_user --help | grep -q -- '--dry-run'; then pass "--help lists the options"; else fail "--help"; fi

  # Regular user, no flags: user mode, no sudo in the plan, nothing written.
  before=$(snapshot "$home")
  out=$(run_as_user --dry-run)
  case "$out" in *"user install, no sudo (the default"*) pass "regular user gets the user install" ;;
    *) fail "regular user mode: $out" ;; esac
  case "$out" in *"[sudo]"*) fail "user install plan uses sudo: $out" ;; *) pass "user install plan has no sudo step" ;; esac
  case "$out" in *"Write $home/.local/bin/sendcast"*) pass "user install writes to ~/.local/bin" ;;
    *) fail "user bin dir: $out" ;; esac
  case "$out" in *"Dry run: nothing was changed."*) pass "dry run says so" ;; *) fail "dry run: $out" ;; esac
  if [ "$before" = "$(snapshot "$home")" ]; then pass "dry run changes nothing in HOME"; else fail "dry run wrote to HOME"; fi

  # --version pins the download.
  case "$(run_as_user --dry-run --version v9.9.9)" in
    *"/releases/download/v9.9.9/"*) pass "--version pins the release" ;; *) fail "--version" ;; esac

  # Custom binary folder.
  case "$(env -i HOME="$home" PATH="$user_path" SENDCAST_BIN_DIR=/opt/x sh "$installer" --dry-run 2>&1)" in
    *"Write /opt/x/sendcast"*) pass "SENDCAST_BIN_DIR is honoured" ;; *) fail "SENDCAST_BIN_DIR" ;; esac

  # --system from a regular user without a terminal and without --yes: stops before anything.
  bin_before=$(snapshot "$home")
  if out=$(run_as_user --system); then fail "--system without a terminal went ahead: $out"; else
    case "$out" in *"Rerun with --yes"*) pass "--system without a terminal asks for --yes" ;;
      *) fail "--system without a terminal: $out" ;; esac
  fi
  case "$out" in *"Why sudo:"*) pass "the system plan explains why sudo" ;; *) fail "no sudo explanation: $out" ;; esac
  case "$out" in *"Write /etc/systemd/system/sendcast.service (the system service"*"[sudo]"*) pass "the system plan marks sudo steps" ;;
    *) fail "system plan: $out" ;; esac
  if [ "$bin_before" = "$(snapshot "$home")" ]; then pass "the refused run wrote nothing"; else fail "the refused run wrote files"; fi

  # A truncated download runs nothing.
  size=$(wc -c <"$installer")
  for cut in $((size / 3)) $((size / 2)) $((size - 20)); do
    out=$(head -c "$cut" "$installer" | env -i HOME="$home" PATH="$user_path" sh 2>&1 || true)
    case "$out" in *"Plan:"* | *"Downloading"*) fail "truncated at $cut bytes ran: $out" ;; *) pass "truncated at $cut bytes runs nothing" ;; esac
  done

  # Root or an existing system install means system mode; --user next to it is refused.
  if [ "$(id -u)" -eq 0 ] || sudo -n true 2>/dev/null; then
    out=$(as_root env HOME=/root PATH="$PATH" sh "$installer" --dry-run 2>&1)
    case "$out" in *"system install (it runs as root)"*) pass "root gets the system install" ;; *) fail "root: $out" ;; esac

    if [ -e /etc/systemd/system/sendcast.service ]; then
      fail "a real /etc/systemd/system/sendcast.service exists; skipping the upgrade cases"
    else
      as_root mkdir -p /etc/systemd/system
      as_root touch /etc/systemd/system/sendcast.service
      out=$(run_as_user --dry-run)
      case "$out" in *"system install (one already exists at /etc/systemd/system/sendcast.service"*) pass "an existing system install is upgraded" ;;
        *) fail "upgrade mode: $out" ;; esac
      case "$out" in *"Write /etc/systemd/system/sendcast.service"*) fail "upgrade rewrites the unit without --service" ;;
        *) pass "upgrade without --service keeps the unit" ;; esac
      case "$out" in *"systemctl restart sendcast"*"[sudo]"*) pass "upgrade restarts the service" ;; *) fail "upgrade restart: $out" ;; esac
      if out=$(run_as_user --user --dry-run); then fail "--user next to a system install went ahead"; else
        case "$out" in *"Move from a system install to a user install"*) pass "--user next to a system install is refused" ;;
          *) fail "--user refusal: $out" ;; esac
      fi
      as_root rm -f /etc/systemd/system/sendcast.service
    fi
  else
    printf 'skip: root and upgrade cases (needs root or passwordless sudo)\n'
  fi
}

# ------------------------------------------------------------------------------------------
live_user() { # live_user <binary>
  fake_curl_path "$1"
  out=$(PATH="$work/fakecurl:$PATH" sh "$installer" </dev/null 2>&1) || {
    printf '%s\n' "$out" >&2
    fail "user install failed"
    return
  }
  printf '%s\n' "$out"
  case "$out" in *"[sudo]"*) fail "user install used sudo" ;; *) pass "user install had no sudo step" ;; esac
  if systemctl --user is-active --quiet sendcast; then pass "user service is active"; else fail "user service is not active"; fi
  exec_start=$(systemctl --user show sendcast -p ExecStart --value)
  case "$exec_start" in *"$HOME/.local/bin/sendcast"*) pass "unit starts ~/.local/bin/sendcast" ;; *) fail "ExecStart: $exec_start" ;; esac
  if [ "$(loginctl show-user "$(id -un)" -p Linger --value)" = yes ]; then pass "lingering is on"; else fail "lingering is off"; fi
  link=$(printf '%s\n' "$out" | sed -n 's/^  \(http[^ ]*setup?token=[^ ]*\)$/\1/p' | head -n 1)
  if [ -n "$link" ]; then pass "installer printed a setup link"; else fail "no setup link printed"; fi
  if [ -n "$link" ] && [ "$(curl -s -o /dev/null -w '%{http_code}' "$link")" = 200 ]; then
    pass "the printed setup link opens the setup page"
  else
    fail "the printed setup link does not open"
  fi
  link2=$("$HOME/.local/bin/sendcast" setup-link | sed -n 's/.*"setup_link": *"\([^"]*\)".*/\1/p')
  if [ "$(curl -s -o /dev/null -w '%{http_code}' "$link2")" = 200 ]; then pass "sendcast setup-link prints a working link"; else fail "setup-link link"; fi
  if [ -n "$link" ] && [ "$(curl -s -o /dev/null -w '%{http_code}' "$link")" != 200 ]; then
    pass "the earlier link stopped working"
  else
    fail "the earlier link still works"
  fi
  if [ -f "$HOME/.config/systemd/user/sendcast.service.d/isolation.conf" ]; then
    printf 'note: full isolation on this machine\n'
  else
    printf 'note: basic sandbox on this machine\n'
  fi
  # A second run upgrades in place and keeps the service running.
  PATH="$work/fakecurl:$PATH" sh "$installer" </dev/null >/dev/null 2>&1 || fail "second user install failed"
  if systemctl --user is-active --quiet sendcast; then pass "rerun keeps the service active"; else fail "rerun stopped the service"; fi
  # Uninstall as docs/install.md says, and check nothing is left.
  systemctl --user disable --now sendcast
  rm -rf "$HOME/.config/systemd/user/sendcast.service" "$HOME/.config/systemd/user/sendcast.service.d" \
    "$HOME/.local/bin/sendcast" "$HOME/.config/sendcast" "$HOME/.local/share/sendcast"
  systemctl --user daemon-reload
  if [ -z "$(find "$HOME/.config" "$HOME/.local" -name 'sendcast*' 2>/dev/null)" ]; then
    pass "the documented user uninstall leaves no files"
  else
    fail "files left after uninstall: $(find "$HOME/.config" "$HOME/.local" -name 'sendcast*')"
  fi
}

live_system() { # live_system <binary>
  fake_curl_path "$1"
  out=$(PATH="$work/fakecurl:$PATH" SENDCAST_BIN_DIR=/opt/sc/bin sh "$installer" --system --yes </dev/null 2>&1) || {
    printf '%s\n' "$out" >&2
    fail "system install failed"
    return
  }
  printf '%s\n' "$out"
  if systemctl is-active --quiet sendcast; then pass "system service is active"; else fail "system service is not active"; fi
  exec_start=$(systemctl show sendcast -p ExecStart --value)
  case "$exec_start" in *"/opt/sc/bin/sendcast"*) pass "unit starts the binary from SENDCAST_BIN_DIR" ;; *) fail "ExecStart: $exec_start" ;; esac
  for want in "root:root 755 /opt/sc/bin/sendcast" "root:root 644 /etc/systemd/system/sendcast.service" \
    "root:root 600 /etc/sendcast.env"; do
    file=${want##* }
    got=$(as_root stat -c '%U:%G %a %n' "$file")
    if [ "$got" = "$want" ]; then pass "$want"; else fail "wanted $want, got $got"; fi
  done
  case "$out" in *"First start"*) pass "the setup link is shown from the log" ;; *) fail "no setup link from the log" ;; esac
  # An upgrade repairs the owner and mode earlier installers left.
  as_root chown nobody /etc/systemd/system/sendcast.service /etc/sendcast.env
  as_root chmod 644 /etc/sendcast.env
  PATH="$work/fakecurl:$PATH" SENDCAST_BIN_DIR=/opt/sc/bin sh "$installer" --yes </dev/null >/dev/null 2>&1 ||
    fail "system upgrade failed"
  got=$(as_root stat -c '%U %a' /etc/systemd/system/sendcast.service /etc/sendcast.env | tr '\n' ' ')
  if [ "$got" = "root 644 root 600 " ]; then pass "an upgrade repairs owner and mode"; else fail "after upgrade: $got"; fi
  # Uninstall as docs/install.md says.
  as_root systemctl disable --now sendcast
  as_root rm -f /etc/systemd/system/sendcast.service /opt/sc/bin/sendcast /etc/sendcast.env
  as_root rm -rf /var/lib/private/sendcast
  as_root systemctl daemon-reload
  if [ ! -e /etc/systemd/system/sendcast.service ] && [ ! -e /var/lib/private/sendcast ]; then
    pass "the documented system uninstall leaves no files"
  else
    fail "files left after system uninstall"
  fi
}

case "${1:-}" in
  "") static_tests ;;
  user) live_user "$2" ;;
  system) live_system "$2" ;;
  *)
    echo "usage: $0 [user <binary> | system <binary>]" >&2
    exit 2
    ;;
esac

if [ "$fails" -gt 0 ]; then
  printf '%d failed\n' "$fails" >&2
  exit 1
fi
echo "all passed"
