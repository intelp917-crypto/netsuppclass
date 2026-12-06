#!/usr/bin/env bash
# The student's lock and message windows, in real Win32: the example draws
# each one and captures that window (never the desktop) into a BMP, and this
# script turns the BMP into the PNG the docs keep.
#
#   bash tools/overlay-shot.sh [work-folder] [lock.png] [message.png]

set -uo pipefail

DIR=${1:-.tmp/overlay}
LOCK=${2:-docs/screenshots/lock.png}
MESSAGE=${3:-docs/screenshots/message.png}
EXAMPLE=./target/debug/examples/overlay-shot.exe

[ -x "$EXAMPLE" ] || {
    echo "overlay-shot: build first (cargo build -p netsupp-win --example overlay-shot)" >&2
    exit 2
}
mkdir -p "$DIR" "$(dirname "$LOCK")" "$(dirname "$MESSAGE")"

shot() {
    local mode=$1
    local text=$2
    local bmp=$3
    local png=$4
    "$EXAMPLE" "$bmp" "$mode" "$text" || {
        echo "overlay-shot: FAILED: $mode could not be drawn" >&2
        exit 1
    }
    powershell.exe -NoProfile -Command "
        Add-Type -AssemblyName System.Drawing
        \$image = [System.Drawing.Image]::FromFile('$(pwd -W)/$bmp')
        \$image.Save('$(pwd -W)/$png', [System.Drawing.Imaging.ImageFormat]::Png)
        \$image.Dispose()
    " || {
        echo "overlay-shot: FAILED: $bmp could not be turned into a PNG" >&2
        exit 1
    }
    echo "overlay-shot: $png"
}

shot lock "تمرین ۳ تا ساعت ۱۰ صبح" "$DIR/lock.bmp" "$LOCK"
shot message "لطفاً تمرین ۳ را دوباره بخوانید." "$DIR/message.bmp" "$MESSAGE"

echo "overlay-shot: ok"
