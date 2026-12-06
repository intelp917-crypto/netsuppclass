#!/usr/bin/env bash
# The classroom run over the network, not loopback (see tools/lan.ps1).
#
# Windows Firewall only opens a port for a program an administrator named, so
# this wrapper builds the agent, then asks Windows for that one elevation and
# runs the measurement in tools/lan.ps1.
#
#   bash tools/lan.sh [data-folder]

set -euo pipefail

DIR=${1:-.tmp/lan}
cargo build -p netsupp
powershell.exe -NoProfile -ExecutionPolicy Bypass \
    -File "$(pwd)/tools/lan.ps1" -Work "$(pwd)/$DIR" -Repo "$(pwd)"
