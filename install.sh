#!/bin/sh
# Install Sendcast: downloads the release binary for this machine to /usr/local/bin.
#   curl -fsSL https://raw.githubusercontent.com/WorldInnovationsDepartment/sendcast/main/install.sh | sh
#   ... | sh -s -- --service      also install and start the systemd service (Linux, needs root)
#   ... | sh -s -- --version v0.1.0
set -eu

REPO="WorldInnovationsDepartment/sendcast"
VERSION="latest"
SERVICE=0
BIN_DIR="${SENDCAST_BIN_DIR:-/usr/local/bin}"

while [ $# -gt 0 ]; do
  case "$1" in
    --service) SERVICE=1 ;;
    --version) VERSION="$2"; shift ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
  esac
  shift
done

os=$(uname -s)
arch=$(uname -m)
case "$os/$arch" in
  Linux/x86_64|Linux/amd64) asset="sendcast-x86_64-linux" ;;
  Linux/aarch64|Linux/arm64) asset="sendcast-aarch64-linux" ;;
  Darwin/arm64) asset="sendcast-aarch64-macos" ;;
  *) echo "No release for $os/$arch. Build from source: cargo build --release" >&2; exit 1 ;;
esac

if [ "$VERSION" = "latest" ]; then
  url="https://github.com/$REPO/releases/latest/download/$asset"
else
  url="https://github.com/$REPO/releases/download/$VERSION/$asset"
fi

sudo=""
if [ "$(id -u)" -ne 0 ] && [ ! -w "$BIN_DIR" ]; then sudo="sudo"; fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
echo "Downloading $url"
curl -fsSL "$url" -o "$tmp/sendcast"
curl -fsSL "$url.sha256" -o "$tmp/sendcast.sha256"
expected=$(cut -d' ' -f1 < "$tmp/sendcast.sha256")
if command -v sha256sum >/dev/null 2>&1; then
  actual=$(sha256sum "$tmp/sendcast" | cut -d' ' -f1)
else
  actual=$(shasum -a 256 "$tmp/sendcast" | cut -d' ' -f1)
fi
if [ "$expected" != "$actual" ]; then
  echo "Checksum mismatch: expected $expected, got $actual" >&2
  exit 1
fi
chmod 755 "$tmp/sendcast"
$sudo mkdir -p "$BIN_DIR"
$sudo mv "$tmp/sendcast" "$BIN_DIR/sendcast"
echo "Installed $BIN_DIR/sendcast ($("$BIN_DIR/sendcast" --version | tr -d " \n"))"

if [ "$SERVICE" = 1 ]; then
  if [ "$os" != Linux ] || ! command -v systemctl >/dev/null 2>&1; then
    echo "--service needs Linux with systemd" >&2; exit 1
  fi
  base="https://raw.githubusercontent.com/$REPO/main"
  curl -fsSL "$base/packaging/sendcast.service" -o "$tmp/sendcast.service"
  $sudo mv "$tmp/sendcast.service" /etc/systemd/system/sendcast.service
  if [ ! -f /etc/sendcast.env ]; then
    tz=$(timedatectl show -p Timezone --value 2>/dev/null || echo UTC)
    printf 'SENDCAST_TIME_ZONE=%s\n' "$tz" | $sudo tee /etc/sendcast.env >/dev/null
  fi
  $sudo systemctl daemon-reload
  $sudo systemctl enable --now sendcast
  sleep 2
  echo
  echo "Sendcast is running. The first-start setup link is in its log:"
  $sudo journalctl -u sendcast --no-pager -n 20 | grep -A1 'First start' || true
  echo "Next: publish it on your private network, see docs/install.md (Tailscale Serve)."
fi
