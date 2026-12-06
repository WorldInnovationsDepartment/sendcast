#!/bin/sh
# Check the unit files in packaging/ with systemd-analyze verify, after filling in their
# placeholders the way install.sh does. Needs Linux with systemd (CI runs it on ubuntu-latest).
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

bin="$work/bin"
mkdir -p "$bin" "$work/data" "$work/config" "$work/system" "$work/user/sendcast.service.d"
printf '#!/bin/sh\n' > "$bin/sendcast"
chmod 755 "$bin/sendcast"

fill() {
  sed -e "s|@BIN_DIR@|$bin|g" -e "s|@DATA_DIR@|$work/data|g" -e "s|@CONFIG_DIR@|$work/config|g" "$1"
}

fill "$root/packaging/sendcast.service" > "$work/system/sendcast.service"
fill "$root/packaging/sendcast-user.service" > "$work/user/sendcast.service"
fill "$root/packaging/sendcast-user-isolation.conf" > "$work/user/sendcast.service.d/isolation.conf"

# verify exits non-zero only for errors and merely warns about unknown keys, so treat any
# output as a failure. Without a system bus (containers) it says so; that line is not a problem.
check() {
  out=$("$@" 2>&1) || { printf '%s\n' "$out" >&2; exit 1; }
  out=$(printf '%s\n' "$out" | grep -v '^Failed to connect to system bus' || true)
  if [ -n "$out" ]; then printf '%s\n' "$out" >&2; exit 1; fi
}
check systemd-analyze verify --man=no "$work/system/sendcast.service"
# The drop-in is read from <unit>.d next to the unit file. --user needs a runtime folder,
# which containers and CI runners without a login session lack.
if [ -z "${XDG_RUNTIME_DIR:-}" ]; then
  XDG_RUNTIME_DIR="$work/run"
  mkdir -m 700 "$XDG_RUNTIME_DIR"
  export XDG_RUNTIME_DIR
fi
check systemd-analyze --user verify --man=no "$work/user/sendcast.service"
echo "units ok"
