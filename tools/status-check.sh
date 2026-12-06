#!/usr/bin/env bash
# Check the numbers the documents tell against the tree. `docs/STATUS.md` is
# the only honest list of what works, and a stale number there is a claim
# nobody can trust: this script compares the claims that can be checked
# mechanically — every screenshot the documents show, every release binary
# size they state, and the MSI folder they name.
#
#   bash tools/status-check.sh

set -uo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"

STATUS=docs/STATUS.md
README=README.md
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
fail=0

echo 'status-check: the screenshots the documents show'
grep -rho 'docs/screenshots/[A-Za-z0-9._-]*\.png' "$STATUS" "$README" | sort -u > "$WORK/shots.txt"
while IFS= read -r shot; do
    [ -f "$shot" ] || { echo "status-check: $shot is shown but is not in the tree" >&2; fail=1; }
done < "$WORK/shots.txt"
echo "status-check: $(wc -l < "$WORK/shots.txt") screenshot(s) named"

echo 'status-check: the binary sizes the status table states'
actual_window=$(stat -c %s target/release/netsupp-ui.exe 2>/dev/null || echo missing)
actual_agent=$(stat -c %s target/release/netsupp.exe 2>/dev/null || echo missing)
grep -n 'binary size' "$STATUS" > "$WORK/sizes.txt" || true
while IFS= read -r row; do
    line=${row%%:*}
    listed=$(printf '%s' "$row" | grep -oE '[0-9]{1,3}(,[0-9]{3})+ bytes' | sed 's/ bytes//' | tr -d ',')
    window=$(printf '%s' "$listed" | sed -n 1p)
    agent=$(printf '%s' "$listed" | sed -n 2p)
    if [ -n "$window" ] && [ "$window" != "$actual_window" ]; then
        echo "status-check: line $line says the window is $window bytes; it is $actual_window" >&2
        fail=1
    fi
    if [ -n "$agent" ] && [ "$agent" != "$actual_agent" ]; then
        echo "status-check: line $line says the agent is $agent bytes; it is $actual_agent" >&2
        fail=1
    fi
done < "$WORK/sizes.txt"

echo 'status-check: the MSI folder the table names'
msi=$(grep -oE 'dist/[0-9.]+/NetSuppClassroom-[0-9.]+-perUser\.msi' "$STATUS" | head -1)
if [ -z "$msi" ] || [ ! -f "$msi" ]; then
    echo "status-check: ${msi:-no MSI is named} is not in the tree" >&2
    fail=1
else
    machine=${msi/-perUser.msi/-perMachine.msi}
    [ -f "$machine" ] || { echo "status-check: $machine is missing" >&2; fail=1; }
    [ -f "$(dirname "$msi")/SHA256SUMS" ] || { echo "status-check: SHA256SUMS is missing" >&2; fail=1; }
fi

if [ "$fail" -ne 0 ]; then
    echo 'status-check: the documents and the tree disagree' >&2
    exit 1
fi
echo 'status-check: ok'
