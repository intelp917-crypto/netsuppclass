#!/usr/bin/env bash
# Measure the per-machine install of the same single MSI, the one thing
# `tools/msi-e2e.sh` cannot do without an administrator: install for every
# user, check Program Files, the shared shortcuts, the firewall rules and the
# machine login entry, then uninstall with the shipped uninstaller and check
# the machine is clean.
#
#   bash tools/msi-machine.sh [work-folder]
#
# It needs elevation; the caller asks for it (`request_elevation`), and the
# PowerShell half refuses to run half-measured if it is not elevated.

set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"
WORK=${1:-.tmp/msi-machine}

VERSION=$(awk -F'"' '/^version = /{print $2; exit}' Cargo.toml)
BUILD=$(sed -n 's/.*BUILD_NUMBER: &str = "\([^"]*\)".*/\1/p' crates/netsupp-core/src/version.rs)
COUNT=${BUILD##*.}
MSI_VERSION=$VERSION.$COUNT

[ -f "dist/$MSI_VERSION/NetSuppClassroom-$MSI_VERSION.msi" ] || {
    echo "msi-machine: build the MSIs first: bash tools/msi.sh" >&2
    exit 2
}

mkdir -p "$WORK"
powershell.exe -NoProfile -ExecutionPolicy Bypass \
    -File tools/msi-machine.ps1 \
    -Work "$(pwd -W)/$WORK" \
    -Version "$MSI_VERSION"
