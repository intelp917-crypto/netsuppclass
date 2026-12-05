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

# The tray icon belongs to the student's desktop; a script stops the agent
# with a kill and would leave a dead icon, so this run keeps it away.
NETSUPP_NO_TRAY=1 NETSUPP_NO_OVERLAY=1 "$CLI" --data-dir "$DIR/agent" student --code "$code" >"$DIR/agent.out" 2>&1 &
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

# One command and one file, through the same window commands the buttons
# call, against the real student; the checks are on what arrived.
device=$("$CLI" --data-dir "$DIR/teacher" devices | head -1 | cut -d' ' -f1)
[ -n "$device" ] || { echo "console-shot: FAILED: no device in the database" >&2; exit 1; }
printf 'درس نمونه — نتساپ کلاس ۲.۰.۰\n' > "$DIR/lesson.txt"

node tools/screenshot.mjs --port "$PORT" --out "$DIR/command.png" --wait 400 \
    --eval "window.__TAURI__.core.invoke('device_command', { device: '$device', kind: 'info' })"
wait_for "$DIR/teacher/console.log" "command result device=$device"
echo "console-shot: the console got an answer to a command"

# The path reaches the Rust side, which is a Windows program: a Git Bash
# `/c/...` path is not a file Windows can read, so the Windows form is sent.
lesson="$(pwd -W)/$DIR/lesson.txt"
node tools/screenshot.mjs --port "$PORT" --out "$DIR/file.png" --wait 400 \
    --eval "window.__TAURI__.core.invoke('send_file_to_online', { path: '$lesson' })"
wait_for "$DIR/teacher/console.log" "file delivered device=$device"
cmp -s "$DIR/lesson.txt" "$DIR/agent/received/lesson.txt" || {
    echo "console-shot: FAILED: the received file differs" >&2
    ls -la "$DIR/agent/received" >&2 || true
    cat "$DIR/agent/agent.log" >&2 || true
    exit 1
}
echo "console-shot: the student received the same bytes"

# One lesson, through the window command the button calls; the check is on
# the file the student wrote and on the answer the console read back.
node tools/screenshot.mjs --port "$PORT" --out "$DIR/lesson.png" --wait 400 \
    --eval "window.__TAURI__.core.invoke('lesson_to_online', { title: 'تمرین ۳', text: 'این درس با یک فرمان به همهٔ دانش‌آموزان آنلاین رفت.' })"
wait_for "$DIR/teacher/console.log" "lesson result device=$device"
lesson_file=$(ls "$DIR/agent/lessons"/*.txt 2>/dev/null | head -1)
if [ -z "$lesson_file" ] || ! grep -qF 'این درس با یک فرمان' "$lesson_file"; then
    echo "console-shot: FAILED: the student saved no lesson" >&2
    ls -la "$DIR/agent/lessons" >&2 || true
    cat "$DIR/agent/agent.log" >&2 || true
    exit 1
fi
echo "console-shot: the student saved the lesson as $(basename "$lesson_file")"

# One assignment with a deadline, through the same window command; the
# check is on the file the student wrote and on the late/on-time answer.
node tools/screenshot.mjs --port "$PORT" --out "$DIR/assignment.png" --wait 400 \
    --eval "window.__TAURI__.core.invoke('assignment_to_online', { title: 'تکلیف ۴', text: 'این تکلیف تا پایان هفته فرستاده شد.', dueMs: Date.now() + 3600000 })"
wait_for "$DIR/teacher/console.log" "assignment result device=$device"
assignment_file=$(ls "$DIR/agent/assignments"/*.txt 2>/dev/null | head -1)
if [ -z "$assignment_file" ] || ! grep -qF 'due_ms=' "$assignment_file"; then
    echo "console-shot: FAILED: the student saved no assignment" >&2
    ls -la "$DIR/agent/assignments" >&2 || true
    cat "$DIR/agent/agent.log" >&2 || true
    exit 1
fi
echo "console-shot: the student saved the assignment as $(basename "$assignment_file")"

# The tray will queue a help request while the teacher is away; this puts
# one in the same queue while the agent is stopped, then restarts it.
ASK=./target/debug/examples/ask.exe
[ -f "$ASK" ] || {
    echo "console-shot: build first (cargo build -p netsupp-classroom --example ask)" >&2
    exit 2
}
stop "$agent_pid"
agent_pid=""
rm -f "$DIR/agent/netsupp.pid"
"$ASK" "$DIR/agent" "پرینتر کار نمی‌کند" >/dev/null
NETSUPP_NO_TRAY=1 NETSUPP_NO_OVERLAY=1 "$CLI" --data-dir "$DIR/agent" student >"$DIR/agent-2.out" 2>&1 &
for _ in $(seq 1 100); do
    [ -f "$DIR/agent/netsupp.pid" ] && break
    sleep 0.05
done
agent_pid=$(cat "$DIR/agent/netsupp.pid" 2>/dev/null || true)
wait_for "$DIR/teacher/console.log" "help request device=$device"
echo "console-shot: the window got a help request"

node tools/screenshot.mjs --port "$PORT" --out "$LIGHT" --wait 1500
node tools/screenshot.mjs --port "$PORT" --out "$DARK" --scheme dark --wait 1200

stop "$agent_pid"
agent_pid=""
stop "$ui_pid"
ui_pid=""

echo "console-shot: ok"
