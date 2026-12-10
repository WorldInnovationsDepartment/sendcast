#!/usr/bin/env bash
# Measures Sendcast's resident memory against the budget in
# openspec/specs/resource-footprint/spec.md:
#   idle with 1,000 stored posts for 10 minutes  <= 40 MB
#   receiving and publishing a 500 MB video      <= 96 MB peak
#   importing a 10 MB LinkedIn export            <= 96 MB peak
# Analytics are on for four accounts of the stand-in platform during the idle phase (each has 60
# posts to discover and check). Exits non-zero when either is exceeded. Runs the release binary as a real server, talks to it
# over its HTTP API, and publishes to the fake connector's stand-in platform (a separate process).
#
# Settings: IDLE_SECS (600), POSTS (1000), VIDEO_MB (500), PORT (18484), ACCOUNTS (4), SENDCAST_BIN (built here),
# REPORT (a file to write a markdown table to).
set -euo pipefail

IDLE_SECS=${IDLE_SECS:-600}
POSTS=${POSTS:-1000}
VIDEO_MB=${VIDEO_MB:-500}
PORT=${PORT:-18484}
ACCOUNTS=${ACCOUNTS:-4}
IDLE_BUDGET_MB=${IDLE_BUDGET_MB:-40}
PEAK_BUDGET_MB=${PEAK_BUDGET_MB:-96}

cd "$(dirname "$0")/.."
cargo build --release --locked --bin sendcast --example fake_platform --example measure_import >&2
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

# Connect accounts of the fake platform (its login approves at once, a new account each time).
# Analytics are on for each by default, so the scheduler discovers and checks their posts.
api set-platform-app '{"connector": "fake", "client_id": "id", "client_secret": "secret"}' > /dev/null
for _ in $(seq "$ACCOUNTS"); do
  login=$(api connect-account '{"connector": "fake"}' | json 'd.get("url") or d["browser"]["url"]')
  curl -sf -L -o /dev/null "$login"
done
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
collected=$(api analytics-accounts '{}' | json 'sum(1 for a in d if a["status"].get("last_collected_at"))')
tracked=$(api analytics-posts '{"limit": 1000}' | json 'len(d)')
echo "Analytics collected for $collected of $ACCOUNTS accounts, $tracked posts tracked" >&2
[ "$collected" -eq "$ACCOUNTS" ] || { echo "Analytics did not collect every account"; exit 1; }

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

# A LinkedIn export just under 10 MB whose posts carry random text, so it barely compresses: the
# largest file an import accepts (at most 20,000 rows a sheet). It is imported into a fresh instance by a separate process.
python3 - "$work/export.xlsx" <<'PY'
import base64, os, sys, zipfile
path = sys.argv[1]
def sheet(rows):
    out = ['<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>']
    for r in rows:
        out.append("<row>" + "".join(
            f'<c t="inlineStr"><is><t>{v}</t></is></c>' if isinstance(v, str) else f"<c><v>{v}</v></c>" for v in r) + "</row>")
    out.append("</sheetData></worksheet>")
    return "".join(out)
def build(n):
    head = ["Post URL", "Post publish date", "Post type", "Impressions", "Members reached", "Reactions", "Comments", "Reposts"]
    rows = [head] + [[f"https://www.linkedin.com/posts/x_{base64.urlsafe_b64encode(os.urandom(450)).decode()}-share-{7000000000000000000 + i}-ab",
                      f"{1 + i % 12}/{1 + i % 28}/2026", "Text", 1000 + i, 500 + i, i % 90, i % 20, i % 7] for i in range(n)]
    sheets = {"DISCOVERY": [["Overall Performance", "1/1/2026 - 12/31/2026"]], "MOST RECENT POSTS": rows}
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("[Content_Types].xml", '<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>')
        z.writestr("xl/workbook.xml", '<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets>'
                   + "".join(f'<sheet name="{k}" sheetId="{i+1}" r:id="rId{i+1}"/>' for i, k in enumerate(sheets)) + "</sheets></workbook>")
        z.writestr("xl/_rels/workbook.xml.rels", '<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
                   + "".join(f'<Relationship Id="rId{i+1}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet{i+1}.xml"/>' for i, k in enumerate(sheets)) + "</Relationships>")
        for i, rows in enumerate(sheets.values()):
            z.writestr(f"xl/worksheets/sheet{i+1}.xml", sheet(rows))
    return os.path.getsize(path)
# Under the 20,000-row limit of a sheet, with posts long enough to fill 10 MB.
n = 5000
size = build(n)
n = min(19_990, int(n * (10 * 1024 * 1024 - 64 * 1024) / size))
size = build(n)
print(f"{n} posts, {size} bytes", file=sys.stderr)
PY
IMPORT=target/release/examples/measure_import
"$IMPORT" "$work/export.xlsx" > "$work/import.json" &
ipid=$!
echo 0 > "$work/ipeak"
# The process may end between the check and ps: ps then fails, which must not end this script.
while kill -0 "$ipid" 2>/dev/null; do
  r=$(ps -o rss= -p "$ipid" 2>/dev/null | tr -d ' ' || true)
  p=$(cat "$work/ipeak"); [ "${r:-0}" -gt "$p" ] && echo "$r" > "$work/ipeak"; sleep 0.05
done
wait "$ipid" || { echo "The import process failed"; exit 1; }
cat "$work/import.json" >&2
grep -q '"error"' "$work/import.json" && { echo "The import failed"; exit 1; }
import_peak=$(json 'd["vmhwm_kb"] or 0' < "$work/import.json")
[ "$import_peak" -gt 0 ] || import_peak=$(cat "$work/ipeak")
import_size=$(wc -c < "$work/export.xlsx" | tr -d ' ')

mb() { awk "BEGIN { printf \"%.1f\", $1 / 1024 }"; }
table="| Measurement | Result | Budget |
|---|---|---|
| Idle RSS, $POSTS posts, analytics on for $ACCOUNTS accounts ($tracked posts tracked), after $IDLE_SECS s | $(mb "$idle_kb") MB | $IDLE_BUDGET_MB MB |
| CPU time while idle | ${idle_cpu} s | negligible |
| Peak RSS, $VIDEO_MB MB video uploaded and published | $(mb "$peak") MB | $PEAK_BUDGET_MB MB |
| Peak RSS, LinkedIn export of $import_size bytes imported | $(mb "$import_peak") MB | $PEAK_BUDGET_MB MB |"
echo "$table"
[ -n "${REPORT:-}" ] && echo "$table" > "$REPORT"

fail=0
[ "$idle_kb" -le $(( IDLE_BUDGET_MB * 1024 )) ] || { echo "Idle memory is over the budget" >&2; fail=1; }
[ "$peak" -le $(( PEAK_BUDGET_MB * 1024 )) ] || { echo "Peak memory is over the budget" >&2; fail=1; }
[ "$import_peak" -le $(( PEAK_BUDGET_MB * 1024 )) ] || { echo "Peak memory of the import is over the budget" >&2; fail=1; }
[ "$idle_cpu" -le 5 ] || { echo "The idle instance used ${idle_cpu} s of CPU" >&2; fail=1; }
exit $fail
