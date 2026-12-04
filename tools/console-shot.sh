#!/usr/bin/env bash
# The real console window with a real student: start the window as the teacher,
# read the class code it made, start an agent with that code in another folder,
# wait until the console has drawn one live picture, then screenshot the window
# over WebView2's debugging port and stop only the processes this script
# started (by the ids the programs themselves wrote).
#
#   bash tools/console-shot.sh [data-folder] [screenshot.png] [dark.png]

set -uo pipefail

DIR=${1:-.tmp/m3ui}
LIGHT=${2:-docs/screenshots/console-live.png}
DARK=${3:-docs/screenshots/console-live-dark.png}
UI=./target/debug/netsupp-ui.exe
CLI=./target/debug/netsupp.exe
PORT=9334

ui_pid=""
agent_pid=""

stop() {
    local pid=$1
    [ -n "$pid" ] || return 0
    taskkill //F //T //PID "$pid" >/dev/null 2>&1 || true
}

cleanup() {
    stop "$agent_pid"
    stop "$ui_pid"
}
trap cleanup EXIT

wait_for() {
    local file=$1
    local text=$2
    for _ in $(seq 1 300); do
        if [ -f "$file" ] && grep -qF -- "$text" "$file"; then
            return 0
        fi
        sleep 0.1
    done
    echo "console-shot: FAILED: '$text' never appeared in $file" >&2
    exit 1
}

[ -x "$UI" ] || { echo "console-shot: build first (cargo build -p netsupp-ui)" >&2; exit 2; }
[ -x "$CLI" ] || { echo "console-shot: build first (cargo build -p netsupp)" >&2; exit 2; }

# A console that is still listening from an earlier run would take the code
# the agent uses and the window would silently draw nothing; stop instead of
# starting a second console on the same ports.
if netstat -ano | grep -E '127\.0\.0\.1:(47821|47822)[[:space:]].*LISTENING' >/dev/null; then
    echo "console-shot: FAILED: a console is still listening on 47821/47822" >&2
    netstat -ano | grep -E '127\.0\.0\.1:(47821|47822)[[:space:]].*LISTENING' >&2
    exit 1
fi

rm -rf "$DIR"
mkdir -p "$DIR/teacher" "$DIR/agent"

# A first run writes default settings; the role is then set the way the first
# screen would set it, so the window opens straight into the console.
"$CLI" --data-dir "$DIR/teacher" run >"$DIR/default.out" 2>&1
sed -i 's/"role": null/"role": "teacher"/' "$DIR/teacher/settings.json"

NETSUPP_DATA_DIR="$(pwd)/$DIR/teacher" \
WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$PORT" \
    "$UI" >"$DIR/ui.out" 2>&1 &
for _ in $(seq 1 100); do
    [ -f "$DIR/teacher/ui.pid" ] && break
    sleep 0.05
done
ui_pid=$(cat "$DIR/teacher/ui.pid" 2>/dev/null || true)

wait_for "$DIR/teacher/console.log" "the console listens for students"

code=""
for _ in $(seq 1 200); do
    code=$(sed -n 's/.*"class_code": "\([A-Z0-9]*\)".*/\1/p' "$DIR/teacher/settings.json" 2>/dev/null | head -1)
    [ "${#code}" = 6 ] && break
    code=""
    sleep 0.1
done
[ -n "$code" ] || { echo "console-shot: FAILED: the console made no code" >&2; cat "$DIR/ui.out" >&2; exit 1; }
echo "console-shot: class code $code"

"$CLI" --data-dir "$DIR/agent" student --code "$code" >"$DIR/agent.out" 2>&1 &
for _ in $(seq 1 100); do
    [ -f "$DIR/agent/netsupp.pid" ] && break
    sleep 0.05
done
agent_pid=$(cat "$DIR/agent/netsupp.pid" 2>/dev/null || true)

wait_for "$DIR/teacher/console.log" "thumbnail"
echo "console-shot: the console drew a live picture"

for _ in $(seq 1 100); do
    curl -fsS "http://127.0.0.1:$PORT/json/version" >/dev/null 2>&1 && break
    sleep 0.2
done

node tools/screenshot.mjs --port "$PORT" --out "$LIGHT" --wait 1500
node tools/screenshot.mjs --port "$PORT" --out "$DARK" --scheme dark --wait 1200

stop "$agent_pid"
agent_pid=""
stop "$ui_pid"
ui_pid=""

echo "console-shot: ok"
