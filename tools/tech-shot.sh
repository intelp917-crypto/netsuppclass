#!/usr/bin/env bash
# The technician window with this computer's real inventory: the same
# collector a student sends, the audit file and the device table. No teacher
# console and no admin service is involved; this is the honest local view.
#
#   bash tools/tech-shot.sh [photo.png]

set -uo pipefail

OUT=${1:-docs/screenshots/technician.png}
DIR=.tmp/tech-ui
UI=./target/debug/netsupp-ui.exe
CLI=./target/debug/netsupp.exe
PORT=9335

[ -x "$UI" ] || { echo "tech-shot: build first (cargo build -p netsupp-ui)" >&2; exit 2; }
[ -x "$CLI" ] || { echo "tech-shot: build first (cargo build -p netsupp)" >&2; exit 2; }

rm -rf "$DIR"
mkdir -p "$DIR"
"$CLI" --data-dir "$DIR" run >"$DIR/default.out" 2>&1
sed -i 's/"role": null/"role": "technician"/' "$DIR/settings.json"

NETSUPP_DATA_DIR="$(pwd)/$DIR" \
WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$PORT" \
    "$UI" >"$DIR/ui.out" 2>&1 &
ui_pid=""
for _ in $(seq 1 100); do
    [ -f "$DIR/ui.pid" ] && ui_pid=$(cat "$DIR/ui.pid" 2>/dev/null || true)
    [ -n "$ui_pid" ] && break
    sleep 0.05
done

for _ in $(seq 1 100); do
    curl -fsS "http://127.0.0.1:$PORT/json/version" >/dev/null 2>&1 && break
    sleep 0.2
done

node tools/screenshot.mjs --port "$PORT" --out "$OUT" --wait 1200
status=$?

[ -n "$ui_pid" ] && taskkill //F //T //PID "$ui_pid" >/dev/null 2>&1 || true
exit "$status"
