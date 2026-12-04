#!/usr/bin/env bash
# The installer measurement of 2.0: build the per-user and the per-machine
# MSI, install the per-user one, repair it, upgrade it, uninstall it, and
# try the per-machine one without elevation where Windows Installer must
# refuse it instead of installing half a program.
#
#   bash tools/msi-e2e.sh [work-folder]
#
# The Windows Installer calls run in PowerShell (`tools/msi-e2e.ps1`) because
# they need registry paths and exit codes, not a shell.

set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"
WORK=${1:-.tmp/msi}

VERSION=$(awk -F'"' '/^version = /{print $2; exit}' Cargo.toml)
BUILD=$(sed -n 's/.*BUILD_NUMBER: &str = "\([^"]*\)".*/\1/p' crates/netsupp-core/src/version.rs)
COUNT=${BUILD##*.}
MSI_VERSION=$VERSION.$COUNT
UPGRADE_VERSION=$VERSION.$((COUNT + 1))

for exe in netsupp.exe netsupp-ui.exe; do
    [ -x "target/release/$exe" ] || {
        echo "msi-e2e: build first: cargo build --release -p netsupp -p netsupp-ui" >&2
        exit 2
    }
done

mkdir -p "$WORK"
bash tools/msi.sh
NETSUPP_MSI_VERSION=$UPGRADE_VERSION NETSUPP_MSI_SCOPES=perUser \
    NETSUPP_MSI_OUT="$WORK/upgrade" bash tools/msi.sh

powershell.exe -NoProfile -ExecutionPolicy Bypass \
    -File tools/msi-e2e.ps1 \
    -Work "$(pwd -W)/$WORK" \
    -Version "$MSI_VERSION" \
    -UpgradeVersion "$UPGRADE_VERSION" \
    -BinDir "$(pwd -W)/target/release"
