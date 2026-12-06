#!/usr/bin/env bash
# The classroom run: one teacher's console and one student's agent, two real
# processes on this machine, discovery on loopback, the real TCP control port
# and the real SQLite file. It checks what the programs logged, not what they
# were supposed to log.
#
#   bash tools/e2e.sh [data-folder]
#
# The console listens on loopback unless NETSUPP_LAN names this machine's own
# address; then it binds every address and the run must hear the student's
# announcement arrive from that address, which is what tools/lan.sh measures.

set -euo pipefail

BIN=${NETSUPP_BIN:-./target/debug/netsupp.exe}
DIR=${1:-.tmp/m2}
LAN_IP=${NETSUPP_LAN:-}
WINDOWS=0
case "$(uname -s)" in
    MINGW* | MSYS* | CYGWIN*) WINDOWS=1 ;;
esac

teacher_pid=""
agent_pid=""

stop() {
    local pid=$1
    [ -n "$pid" ] || return 0
    if [ "$WINDOWS" = 1 ]; then
        taskkill //F //T //PID "$pid" >/dev/null 2>&1 || true
        for _ in $(seq 1 50); do
            if ! tasklist //FI "PID eq $pid" 2>/dev/null | grep -q "$pid"; then
                return 0
            fi
            sleep 0.1
        done
    else
        kill "$pid" >/dev/null 2>&1 || true
    fi
}

cleanup() {
    stop "$agent_pid"
    stop "$teacher_pid"
}
trap cleanup EXIT

wait_for() {
    wait_count "$1" "$2" 1 "${3:-200}"
}

wait_count() {
    local file=$1
    local text=$2
    local wanted=$3
    local tries=${4:-200}
    for _ in $(seq 1 "$tries"); do
        if [ -f "$file" ] && [ "$(grep -cF -- "$text" "$file" || true)" -ge "$wanted" ]; then
            return 0
        fi
        sleep 0.1
    done
    echo "e2e: FAILED: '$text' never appeared in $file" >&2
    echo "--- console.out ---" >&2
    cat "$DIR/console.out" >&2 || true
    echo "--- console.log ---" >&2
    cat "$DIR/console/console.log" >&2 || true
    echo "--- agent.log ---" >&2
    cat "$DIR/agent/agent.log" >&2 || true
    exit 1
}

BIN=$(cd "$(dirname "$BIN")" && pwd)/$(basename "$BIN")
[ -f "$BIN" ] || { echo "e2e: FAILED: $BIN does not exist; run cargo build -p netsupp" >&2; exit 1; }

rm -rf "$DIR"
mkdir -p "$DIR/console" "$DIR/agent"

console_cmd=("$BIN" --data-dir "$DIR/console" teacher)
if [ -n "$LAN_IP" ]; then
    console_cmd+=(--bind 0.0.0.0)
fi
"${console_cmd[@]}" >"$DIR/console.out" 2>&1 &
for _ in $(seq 1 100); do
    [ -f "$DIR/console/netsupp.pid" ] && break
    sleep 0.05
done
teacher_pid=$(cat "$DIR/console/netsupp.pid" 2>/dev/null || true)

wait_for "$DIR/console/console.log" "the console listens for students"

# The tray icon belongs to the student's desktop; a script stops the agent
# with a kill and would leave a dead icon, so the tests keep it away.
NETSUPP_NO_TRAY=1 NETSUPP_NO_OVERLAY=1 "$BIN" --data-dir "$DIR/agent" student >"$DIR/agent.out" 2>&1 &
for _ in $(seq 1 100); do
    [ -f "$DIR/agent/netsupp.pid" ] && break
    sleep 0.05
done
agent_pid=$(cat "$DIR/agent/netsupp.pid" 2>/dev/null || true)
# A first-seen computer waits at the door. The script makes the same decision
# the teacher makes on the card, so the rest of the run exercises an approved
# student instead of the old open door.
wait_for "$DIR/console/console.log" "waiting for approval"
"$BIN" --data-dir "$DIR/console" approve >"$DIR/approve.out" 2>&1 || {
    echo "e2e: FAILED: the waiting device was not approved" >&2
    cat "$DIR/approve.out" >&2 || true
    exit 1
}
wait_for "$DIR/agent/agent.log" "joined the class"
wait_for "$DIR/console/console.log" "device reconnected"
if [ -n "$LAN_IP" ]; then
    # The student's own copy on loopback is not the measurement: this waits for
    # a copy that arrived from an address, and names it.
    heard=""
    for _ in $(seq 1 200); do
        heard=$(grep -oE 'from ([0-9]{1,3}\.){3}[0-9]{1,3}:' "$DIR/console/console.log" 2>/dev/null \
            | grep -v '127\.0\.0\.1:' | head -1 || true)
        if [ -n "$heard" ]; then
            break
        fi
        sleep 0.1
    done
    if [ -z "$heard" ]; then
        echo "e2e: FAILED: no announcement arrived over the network" >&2
        cat "$DIR/console/console.log" >&2 || true
        exit 1
    fi
    echo "e2e: an announcement crossed the network ${heard%:}"
fi
wait_for "$DIR/console/console.log" "health"
echo "e2e: the student joined and reported health"

wait_for "$DIR/console/console.log" "thumbnail"
echo "e2e: the teacher sees a live picture"

devices=$("$BIN" --data-dir "$DIR/console" devices)
echo "$devices" | grep -q " student " || {
    echo "e2e: FAILED: the console does not remember the student" >&2
    echo "$devices" >&2
    exit 1
}
echo "e2e: the console remembers the student"

old_pid=$agent_pid
stop "$old_pid"
agent_pid=""
wait_for "$DIR/console/console.log" "device offline"
echo "e2e: the console saw the student leave"

NETSUPP_NO_TRAY=1 NETSUPP_NO_OVERLAY=1 "$BIN" --data-dir "$DIR/agent" student >"$DIR/agent-2.out" 2>&1 &
for _ in $(seq 1 100); do
    pid=$(cat "$DIR/agent/netsupp.pid" 2>/dev/null || true)
    if [ -n "$pid" ] && [ "$pid" != "$old_pid" ]; then
        break
    fi
    sleep 0.05
done
agent_pid=$(cat "$DIR/agent/netsupp.pid" 2>/dev/null || true)
wait_for "$DIR/console/console.log" "device reconnected"
wait_count "$DIR/agent/agent.log" "joined the class" 2 400
echo "e2e: the student reconnected by itself"

# A help request made while the teacher is away waits on the student's own
# disk and leaves on the next join; the tray will be the real caller.
ASK=./target/debug/examples/ask.exe
[ -f "$ASK" ] || {
    echo "e2e: FAILED: $ASK is not built; run cargo build -p netsupp-classroom --example ask" >&2
    exit 1
}
old_pid=$agent_pid
stop "$old_pid"
agent_pid=""
wait_for "$DIR/console/console.log" "device offline"
"$ASK" "$DIR/agent" "کمک در تمرین" >/dev/null
"$ASK" "$DIR/agent" "پرینتر کار نمی‌کند" >/dev/null
[ -f "$DIR/agent/asks.queue" ] || {
    echo "e2e: FAILED: the help requests did not wait" >&2
    exit 1
}
NETSUPP_NO_TRAY=1 NETSUPP_NO_OVERLAY=1 "$BIN" --data-dir "$DIR/agent" student >"$DIR/agent-3.out" 2>&1 &
for _ in $(seq 1 100); do
    pid=$(cat "$DIR/agent/netsupp.pid" 2>/dev/null || true)
    if [ -n "$pid" ] && [ "$pid" != "$old_pid" ]; then
        break
    fi
    sleep 0.05
done
agent_pid=$(cat "$DIR/agent/netsupp.pid" 2>/dev/null || true)
wait_for "$DIR/agent/agent.log" "the waiting help requests were sent"
wait_for "$DIR/console/console.log" "help request"
wait_for "$DIR/console/console.log" "پرینتر کار نمی‌کند"
if [ -s "$DIR/agent/asks.queue" ]; then
    echo "e2e: FAILED: the queue was not emptied" >&2
    exit 1
fi
echo "e2e: the help requests waited and reached the console"

stop "$agent_pid"
agent_pid=""
stop "$teacher_pid"
teacher_pid=""

# The audit trail is the file the program wrote, not a count in memory:
# `doctor` reads it back and verifies the chain entry by entry.
for side in console agent; do
    audit="$DIR/$side/audit.jsonl"
    [ -f "$audit" ] || {
        echo "e2e: FAILED: the $side wrote no audit trail" >&2
        exit 1
    }
    report=$("$BIN" --data-dir "$DIR/$side" doctor 2>/dev/null | tr -d '\r' || true)
    echo "$report" | grep -q "Audit trail: intact" || {
        echo "e2e: FAILED: the $side audit trail is not intact" >&2
        echo "$report" >&2
        exit 1
    }
    echo "e2e: the $side audit trail is intact"
done

grep -q "session opened device=" "$DIR/console/console.log" || {
    echo "e2e: FAILED: the console logged no session" >&2
    exit 1
}
grep -q "session closed device=" "$DIR/console/console.log" || {
    echo "e2e: FAILED: no session was closed when the student left" >&2
    exit 1
}
attendance=$("$BIN" --data-dir "$DIR/console" attendance 2>/dev/null | tr -d '\r' || true)
echo "$attendance" | grep -q "minutes=" || {
    echo "e2e: FAILED: attendance printed no session" >&2
    echo "$attendance" >&2
    exit 1
}
echo "e2e: attendance kept $(echo "$attendance" | grep -c 'minutes=') session(s)"

# The institute gets a CSV from the same table, through the same command.
csv="$(pwd -W)/$DIR/attendance.csv"
"$BIN" --data-dir "$DIR/console" attendance --days 7 --csv "$csv" >"$DIR/attendance.out" 2>&1 || {
    echo "e2e: FAILED: the CSV report was not written" >&2
    cat "$DIR/attendance.out" >&2
    exit 1
}
head -1 "$csv" | grep -qx 'device_id,name,sessions,minutes' || {
    echo "e2e: FAILED: the CSV header is wrong" >&2
    head -1 "$csv" >&2
    exit 1
}
[ "$(wc -l < "$csv")" -ge 2 ] || {
    echo "e2e: FAILED: the CSV has no device row" >&2
    exit 1
}
grep -q 'DESKTOP-3U3020C' "$csv" || {
    echo "e2e: FAILED: the CSV lost the device name" >&2
    exit 1
}
echo "e2e: the report has $(($(wc -l < "$csv") - 1)) device row(s)"

echo "--- console log ---"
cat "$DIR/console/console.log"
echo "--- agent log ---"
cat "$DIR/agent/agent.log"
echo "--- settings.json (agent) ---"
cat "$DIR/agent/settings.json"
echo
echo "e2e: ok"
