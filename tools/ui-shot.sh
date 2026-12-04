#!/usr/bin/env bash
# Start headless Edge with a debugging port, screenshot one page, then stop the
# browser this script started: by the pid it recorded, and by the unique profile
# path in the command line, never by a process name.
#
# tools/ui-shot.sh <out.png> [url] [extra screenshot.mjs arguments...]

set -u

EDGE="/c/Program Files (x86)/Microsoft/Edge/Application/msedge.exe"
PORT=9222
OUT=${1:-.tmp/ui.png}
URL=${2:-file:///C:/Projects/netsupp/apps/netsupp-ui/web/index.html}
shift 2 2>/dev/null || true
PROFILE="$(pwd)/.tmp/edge-ui-$$"

if [ ! -x "$EDGE" ]; then
  echo "Edge was not found at $EDGE" >&2
  exit 2
fi

"$EDGE" --headless=new --disable-gpu --no-first-run --no-default-browser-check \
  --remote-debugging-port="$PORT" --user-data-dir="$PROFILE" "$URL" >/dev/null 2>&1 &
PID=$!

for _ in $(seq 1 50); do
  if curl -fsS "http://127.0.0.1:$PORT/json/version" >/dev/null 2>&1; then
    break
  fi
  sleep 0.2
done

node tools/screenshot.mjs --port "$PORT" --url "$URL" --out "$OUT" "$@"
STATUS=$?

taskkill //F //PID "$PID" //T >/dev/null 2>&1
powershell.exe -NoProfile -Command 'Get-CimInstance Win32_Process -Filter "Name = '"'"'msedge.exe'"'"'" | Where-Object { $_.CommandLine -like "*edge-ui-'"$$"'*" } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }' >/dev/null 2>&1
rm -rf "$PROFILE" 2>/dev/null
exit "$STATUS"
