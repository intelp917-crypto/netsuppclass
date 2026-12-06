#!/usr/bin/env bash
# The real console window with a real student: start the window as the teacher,
# start a real agent in another folder,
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
agent2_pid=""

stop() {
    local pid=$1
    [ -n "$pid" ] || return 0
    taskkill //F //T //PID "$pid" >/dev/null 2>&1 || true
}

cleanup() {
    stop "$agent2_pid"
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

# The student waits at the door until the teacher approves it, exactly as the
# window would; this run has no one to click, so the same CLI command does it.
approve_waiting() {
    local id=""
    local log="${1:-$DIR/agent}/agent.log"
    for _ in $(seq 1 100); do
        id=$(awk -F'device=' '/the agent started device=/{id=$2} END{print id}' "$log" 2>/dev/null)
        [ -n "$id" ] && "$CLI" --data-dir "$DIR/teacher" approve "$id" >/dev/null 2>&1 && return 0
        sleep 0.1
    done
    echo "console-shot: FAILED: no student was approved" >&2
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

# The tray icon belongs to the student's desktop; a script stops the agent
# with a kill and would leave a dead icon, so this run keeps it away.
NETSUPP_NO_TRAY=1 NETSUPP_NO_OVERLAY=1 NETSUPP_NO_BROWSER=1 "$CLI" --data-dir "$DIR/agent" student >"$DIR/agent.out" 2>&1 &
for _ in $(seq 1 100); do
    [ -f "$DIR/agent/netsupp.pid" ] && break
    sleep 0.05
done
agent_pid=$(cat "$DIR/agent/netsupp.pid" 2>/dev/null || true)
approve_waiting

wait_for "$DIR/teacher/console.log" "thumbnail"
echo "console-shot: the console drew a live picture"

node tools/screenshot.mjs --port "$PORT" --out docs/screenshots/console-drawer.png --wait 500 \
    --eval "(async () => { for (let i = 0; i < 50; i++) { const card = document.getElementById('devices').firstElementChild; if (card) { card.click(); return 'clicked'; } await new Promise((next) => setTimeout(next, 100)); } throw new Error('no device card to open'); })()"
node tools/screenshot.mjs --port "$PORT" --out "$DIR/live.png" --wait 250 \
    --eval "document.getElementById('drawer-close').click()"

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
NETSUPP_NO_TRAY=1 NETSUPP_NO_OVERLAY=1 NETSUPP_NO_BROWSER=1 "$CLI" --data-dir "$DIR/agent" student >"$DIR/agent-2.out" 2>&1 &
for _ in $(seq 1 100); do
    [ -f "$DIR/agent/netsupp.pid" ] && break
    sleep 0.05
done
agent_pid=$(cat "$DIR/agent/netsupp.pid" 2>/dev/null || true)
approve_waiting
wait_for "$DIR/teacher/console.log" "help request device=$device"
echo "console-shot: the window got a help request"

node tools/screenshot.mjs --port "$PORT" --out docs/screenshots/console-reports.png --wait 400 \
    --eval "document.querySelector('[data-page=\"reports\"]').click()"
node tools/screenshot.mjs --port "$PORT" --out docs/screenshots/console-devices.png --wait 400 \
    --eval "document.querySelector('[data-page=\"devices\"]').click()"
node tools/screenshot.mjs --port "$PORT" --out docs/screenshots/console-content.png --wait 400 \
    --eval "document.querySelector('[data-page=\"content\"]').click()"

# The PDF reader, on a real three-page file: the console shows it, the file
# goes to the student, and the student's loopback reader is asked what page
# and mode it is on.
node tools/sample-pdf.mjs "$DIR/sample.pdf"
pdf="$(pwd -W)/$DIR/sample.pdf"
node tools/screenshot.mjs --port "$PORT" --out "$DIR/pdf-send.png" --wait 400 \
    --eval "window.__TAURI__.core.invoke('send_file_to_online', { path: '$pdf' })"
wait_for "$DIR/teacher/console.log" "file delivered"
node tools/screenshot.mjs --port "$PORT" --out docs/screenshots/console-pdf.png --wait 1400 \
    --eval "(async () => { await setFile('pdf', '$pdf'); openPdfReader(); })()"
node tools/screenshot.mjs --port "$PORT" --out "$DIR/pdf-sync.png" --wait 400 \
    --eval "window.__TAURI__.core.invoke('pdf_to_online', { path: '$pdf', page: 2, locked: true })"

reader_port=""
for _ in $(seq 1 100); do
    reader_port=$(cat "$DIR/agent/reader.port" 2>/dev/null || true)
    [ -n "$reader_port" ] && break
    sleep 0.1
done
[ -n "$reader_port" ] || { echo "console-shot: FAILED: the student started no reader" >&2; exit 1; }
reader_state=$(curl -fsS "http://127.0.0.1:$reader_port/state.json" || true)
case "$reader_state" in
    *'"page":2'*'"locked":1'*) ;;
    *) echo "console-shot: FAILED: the reader is not on page 2, locked ($reader_state)" >&2; exit 1 ;;
esac
curl -fsS "http://127.0.0.1:$reader_port/pdf" -o "$DIR/reader.pdf" \
    || { echo "console-shot: FAILED: the reader served no pdf" >&2; exit 1; }
cmp -s "$DIR/sample.pdf" "$DIR/reader.pdf" || {
    echo "console-shot: FAILED: the reader served different bytes" >&2
    exit 1
}
curl -fsS "http://127.0.0.1:$reader_port/" | grep -q 'خوانندهٔ PDF' \
    || { echo "console-shot: FAILED: the reader page is not the reader" >&2; exit 1; }
echo "console-shot: the student reader follows page 2, locked"

# A device that is set up after the share started must still receive the file
# and the page, without another click: the console replays its running share
# to every device that comes online.
NETSUPP_NO_TRAY=1 NETSUPP_NO_OVERLAY=1 NETSUPP_NO_BROWSER=1 \
    "$CLI" --data-dir "$DIR/agent2" student >"$DIR/agent2.out" 2>&1 &
for _ in $(seq 1 100); do
    [ -f "$DIR/agent2/netsupp.pid" ] && break
    sleep 0.05
done
agent2_pid=$(cat "$DIR/agent2/netsupp.pid" 2>/dev/null || true)
approve_waiting "$DIR/agent2"
reader2=""
for _ in $(seq 1 300); do
    reader2=$(cat "$DIR/agent2/reader.port" 2>/dev/null || true)
    [ -n "$reader2" ] && break
    sleep 0.1
done
[ -n "$reader2" ] || {
    echo "console-shot: FAILED: a device that joined after the share got no reader" >&2
    cat "$DIR/agent2/agent.log" >&2 2>/dev/null || true
    exit 1
}
late_state=$(curl -fsS "http://127.0.0.1:$reader2/state.json" || true)
case "$late_state" in
    *'"page":2'*'"locked":1'*) ;;
    *) echo "console-shot: FAILED: the late device missed the share ($late_state)" >&2; exit 1 ;;
esac
cmp -s "$DIR/sample.pdf" "$DIR/agent2/received/sample.pdf" || {
    echo "console-shot: FAILED: the late device did not receive the file" >&2
    exit 1
}
echo "console-shot: a device that joined late got the running share (page 2, locked)"

node tools/screenshot.mjs --port "$PORT" --out "$DIR/pdf-stop.png" --wait 400 \
    --eval "window.__TAURI__.core.invoke('pdf_stop')"
late_state=$(curl -fsS "http://127.0.0.1:$reader2/state.json" || true)
case "$late_state" in
    *'"stopped":1'*) ;;
    *) echo "console-shot: FAILED: the reader was not told the share ended ($late_state)" >&2; exit 1 ;;
esac
echo "console-shot: ending the share reaches the reader"
node tools/screenshot.mjs --port "$PORT" --out "$DIR/pdf-again.png" --wait 400 \
    --eval "window.__TAURI__.core.invoke('pdf_to_online', { path: '$pdf', page: 2, locked: true })"

node tools/screenshot.mjs --port "$PORT" --out "$DIR/pdf-free.png" --wait 400 \
    --eval "window.__TAURI__.core.invoke('pdf_to_online', { path: '$pdf', page: 2, locked: false })"
reader_state=$(curl -fsS "http://127.0.0.1:$reader_port/state.json" || true)
case "$reader_state" in
    *'"page":2'*'"locked":0'*) ;;
    *) echo "console-shot: FAILED: the reader did not switch to a free scroll ($reader_state)" >&2; exit 1 ;;
esac
echo "console-shot: the student reader can scroll freely"

node tools/screenshot.mjs --port "$PORT" --out "$DIR/live.png" --wait 300 \
    --eval "const reader = document.getElementById('pdf-reader'); if (reader.open) reader.close(); document.querySelector('[data-page=\"live\"]').click()"

# The teacher's screen: a picture leaves when it changed (at most four a
# second), and the student draws it in a window of its own until the empty
# frame ends the share. The check is on both logs: the console sent a frame
# and the student wrote it down. Last, so the viewer windows do not stand
# over the pictures taken before it.
node tools/screenshot.mjs --port "$PORT" --out "$DIR/screen-on.png" --wait 600 \
    --eval "(async () => { document.getElementById('share-screen').click(); await new Promise((next) => setTimeout(next, 400)); return document.getElementById('share-screen').getAttribute('aria-pressed'); })()"
wait_for "$DIR/teacher/console.log" "screen: frames="
wait_for "$DIR/agent/audit.jsonl" '"action":"screen"'
echo "console-shot: the teacher's screen went to the student"
node tools/screenshot.mjs --port "$PORT" --out "$DIR/screen-off.png" --wait 600 \
    --eval "(async () => { document.getElementById('share-screen').click(); await new Promise((next) => setTimeout(next, 400)); return document.getElementById('share-screen').getAttribute('aria-pressed'); })()"
wait_for "$DIR/teacher/console.log" "screen share: stopped after"
wait_for "$DIR/agent/audit.jsonl" '"action":"screen_stopped"'
echo "console-shot: ending the share closed the student's viewer"

node tools/screenshot.mjs --port "$PORT" --out "$LIGHT" --wait 1500
node tools/screenshot.mjs --port "$PORT" --out "$DARK" --scheme dark --wait 1200

# Last: the reader page itself, as the student's browser draws it.
node tools/screenshot.mjs --port "$PORT" --url "http://127.0.0.1:$reader_port/" \
    --out docs/screenshots/reader.png --wait 1800

stop "$agent_pid"
agent_pid=""
stop "$ui_pid"
ui_pid=""

echo "console-shot: ok"
