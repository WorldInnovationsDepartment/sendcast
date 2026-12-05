#!/usr/bin/env bash
# Measures Sendcast's resident memory against the budget in
# openspec/changes/bootstrap-sendcast/specs/resource-footprint/spec.md:
#   idle with 1,000 stored posts for 10 minutes  <= 40 MB
#   receiving and publishing a 500 MB video      <= 96 MB peak
# Exits non-zero when either is exceeded. Runs the release binary as a real server, talks to it
# over its HTTP API, and publishes to the fake connector's stand-in platform (a separate process).
#
# Settings: IDLE_SECS (600), POSTS (1000), VIDEO_MB (500), PORT (18484), SENDCAST_BIN (built here),
# REPORT (a file to write a markdown table to).
set -euo pipefail

IDLE_SECS=${IDLE_SECS:-600}
POSTS=${POSTS:-1000}
VIDEO_MB=${VIDEO_MB:-500}
PORT=${PORT:-18484}
IDLE_BUDGET_MB=${IDLE_BUDGET_MB:-40}
PEAK_BUDGET_MB=${PEAK_BUDGET_MB:-96}

cd "$(dirname "$0")/.."
cargo build --release --locked --bin sendcast --example fake_platform >&2
BIN=${SENDCAST_BIN:-target/release/sendcast}
PLATFORM=target/release/examples/fake_platform

work=$(mktemp -d)
pids=()
cleanup() {
  for p in "${pids[@]}"; do { kill "$p" && wait "$p"; } 2>/dev/null || true; done
  rm -rf "$work"
}
trap cleanup EXIT

"$PLATFORM" > "$work/platform.txt" &
pids+=($!)
for _ in $(seq 50); do [ -s "$work/platform.txt" ] && break; sleep 0.1; done
base=$(head -1 "$work/platform.txt")

export SENDCAST_DATA_DIR="$work/data"
URL="http://127.0.0.1:$PORT"
SENDCAST_LISTEN="127.0.0.1:$PORT" SENDCAST_PUBLIC_URL="$URL" SENDCAST_FAKE_CONNECTOR="$base" SENDCAST_LOG=warn \
  "$BIN" serve 2> "$work/serve.log" &
pid=$!
pids+=($pid)
for _ in $(seq 100); do curl -sf -o /dev/null "$URL/signin" && break; sleep 0.1; done

# Finish setup with the one-time link the server logged (platform logins need it).
setup_token=$(grep -o 'setup?token=[A-Za-z0-9_-]*' "$work/serve.log" | head -1 | cut -d= -f2)
curl -sf -o /dev/null -H "Origin: $URL" --data-urlencode "token=$setup_token" \
  --data-urlencode "password=measure-memory-$$" --data-urlencode "time_zone=UTC" "$URL/setup"

json() { python3 -c "import json,sys; d=json.load(sys.stdin); print(eval(sys.argv[1]))" "$1"; }
TOKEN=$("$BIN" token create measure | json 'd["token"]')
api() { curl -sf -H "Authorization: Bearer $TOKEN" -H 'content-type: application/json' -d "$2" "$URL/api/v1/$1"; }
rss_kb() { ps -o rss= -p "$pid" | tr -d ' '; }
cpu_secs() { ps -o time= -p "$pid" | awk -F'[:.]' '{ if (NF>=4) print $1*60+$2; else print $1*3600+$2*60+$3 }'; }
peak_kb() {
  if [ -r "/proc/$pid/status" ]; then awk '/VmHWM/ {print $2}' "/proc/$pid/status"; else cat "$work/peak"; fi
}

# Connect an account of the fake platform (its login approves at once).
api set-platform-app '{"connector": "fake", "client_id": "id", "client_secret": "secret"}' > /dev/null
login=$(api connect-account '{"connector": "fake"}' | json 'd.get("url") or d["browser"]["url"]')
curl -sf -L -o /dev/null "$login"
acc=$(api list-accounts '{}' | json 'd[0]["id"]')

echo "Storing $POSTS posts" >&2
for i in $(seq "$POSTS"); do
  day=$(( (i % 28) + 1 )); month=$(( (i / 28) % 12 + 1 ))
  at=$(printf '2031-%02d-%02dT%02d:%02d:00+00:00' "$month" "$day" $(( i % 24 )) $(( i % 60 )))
  api schedule-post "{\"text\": \"Stored post $i\", \"accounts\": [\"$acc\"], \"at\": \"$at\"}" > /dev/null
done

echo "Idle for $IDLE_SECS s" >&2
cpu_before=$(cpu_secs)
sleep "$IDLE_SECS"
idle_kb=$(rss_kb)
idle_cpu=$(( $(cpu_secs) - cpu_before ))

# A video of VIDEO_MB: an MP4 header the server can read, then a large mdat.
python3 - "$work/big.mp4" "$VIDEO_MB" <<'PY'
import struct, sys
path, mb = sys.argv[1], int(sys.argv[2])
box = lambda t, b: struct.pack(">I", len(b) + 8) + t + b
mvhd = bytearray(100); mvhd[12:16] = struct.pack(">I", 1000); mvhd[16:20] = struct.pack(">I", 30000)
tkhd = bytearray(84); tkhd[76:80] = struct.pack(">I", 1280 << 16); tkhd[80:84] = struct.pack(">I", 720 << 16)
moov = box(b"moov", box(b"mvhd", bytes(mvhd)) + box(b"trak", box(b"tkhd", bytes(tkhd))))
mdat_len = mb * 1024 * 1024 - 64 - len(moov)
with open(path, "wb") as f:
    f.write(box(b"ftyp", b"isom" + bytes([0, 0, 2, 0]) + b"isommp41"))
    f.write(struct.pack(">I", mdat_len + 8) + b"mdat")
    chunk = bytes(1024 * 1024)
    left = mdat_len
    while left:
        n = min(left, len(chunk)); f.write(chunk[:n]); left -= n
    f.write(moov)
PY

# Sample memory while the video is received and published (VmHWM is used where /proc exists).
echo 0 > "$work/peak"
( while kill -0 "$pid" 2>/dev/null; do
    r=$(rss_kb); p=$(cat "$work/peak"); [ "${r:-0}" -gt "$p" ] && echo "$r" > "$work/peak"; sleep 0.2
  done ) &
pids+=($!)

echo "Uploading and publishing a $VIDEO_MB MB video" >&2
media=$(curl -sf -H "Authorization: Bearer $TOKEN" -H 'content-type: application/octet-stream' \
  -X POST -T "$work/big.mp4" "$URL/api/v1/media/upload?name=big.mp4" | json 'd["id"]')
post=$(api publish-now "{\"text\": \"A big video\", \"accounts\": [\"$acc\"], \"media\": [{\"id\": \"$media\"}]}" \
  | json 'd["post"]["id"] if "post" in d else d["id"]')
state=""
for _ in $(seq 300); do
  state=$(api get-post "{\"post_id\": \"$post\"}" | json 'd["targets"][0]["state"]')
  [ "$state" = published ] && break
  case "$state" in failed|needs_attention) break;; esac
  sleep 1
done
sleep 0.5
peak=$(peak_kb)
[ "$state" = published ] || { echo "The video post ended as '$state'"; cat "$work/serve.log"; exit 1; }

mb() { awk "BEGIN { printf \"%.1f\", $1 / 1024 }"; }
table="| Measurement | Result | Budget |
|---|---|---|
| Idle RSS, $POSTS posts, after $IDLE_SECS s | $(mb "$idle_kb") MB | $IDLE_BUDGET_MB MB |
| CPU time while idle | ${idle_cpu} s | negligible |
| Peak RSS, $VIDEO_MB MB video uploaded and published | $(mb "$peak") MB | $PEAK_BUDGET_MB MB |"
echo "$table"
[ -n "${REPORT:-}" ] && echo "$table" > "$REPORT"

fail=0
[ "$idle_kb" -le $(( IDLE_BUDGET_MB * 1024 )) ] || { echo "Idle memory is over the budget" >&2; fail=1; }
[ "$peak" -le $(( PEAK_BUDGET_MB * 1024 )) ] || { echo "Peak memory is over the budget" >&2; fail=1; }
[ "$idle_cpu" -le 5 ] || { echo "The idle instance used ${idle_cpu} s of CPU" >&2; fail=1; }
exit $fail
