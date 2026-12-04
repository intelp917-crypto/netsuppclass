#!/usr/bin/env bash
# Start the NetSupp window, screenshot it over the WebView2 debugging port,
# then stop the process this script started (by its own pid).
#
# tools/app-shot.sh <first.png> [extra screenshot.mjs arguments...]
#   --out2 <after.png>  capture again after --eval

set -u

APP=./target/debug/netsupp-ui.exe
PORT=9333
OUT=${1:-.tmp/app-1.png}
shift 1 2>/dev/null || true
DATA="$(pwd)/.tmp/ui-data"

if [ ! -x "$APP" ]; then
  echo "the program is not built: run cargo build -p netsupp-ui" >&2
  exit 2
fi

NETSUPP_DATA_DIR="$DATA" \
WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$PORT" \
  "$APP" > .tmp/ui-app.log 2>&1 &
PID=$!

for _ in $(seq 1 100); do
  if curl -fsS "http://127.0.0.1:$PORT/json/version" >/dev/null 2>&1; then
    break
  fi
  sleep 0.2
done

node tools/screenshot.mjs --port "$PORT" --out "$OUT" "$@"
STATUS=$?

taskkill //F //PID "$PID" //T >/dev/null 2>&1
exit "$STATUS"
