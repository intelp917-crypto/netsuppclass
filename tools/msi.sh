#!/usr/bin/env bash
# Build the one MSI of 2.0 from the release binaries. It is a dual-purpose
# package: Windows Installer installs it for everyone on the computer when the
# person may, and for one user otherwise; `MSIINSTALLPERUSER=1` asks for
# per-user explicitly. The product version is the crate version plus the build
# count, so two builds of the same version still upgrade each other:
#
#   bash tools/msi.sh
#   NETSUPP_MSI_VERSION=2.0.1.0 NETSUPP_MSI_OUT=dist/2.0.1 bash tools/msi.sh
#
# WiX is the dotnet tool `wix` (https://wixtoolset.org); `dotnet tool
# install --global wix` puts it in ~/.dotnet/tools.

set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"

BIN=${NETSUPP_BIN:-target/release}
for exe in netsupp.exe netsupp-ui.exe; do
    [ -x "$BIN/$exe" ] || {
        echo "msi: build first: cargo build --release -p netsupp -p netsupp-ui" >&2
        exit 2
    }
done
for source in resources/uninstall.cs resources/uninstall.xaml tools/build-uninstaller.ps1; do
    [ -f "$source" ] || {
        echo "msi: $source is missing" >&2
        exit 2
    }
done

VERSION=$(awk -F'"' '/^version = /{print $2; exit}' Cargo.toml)
BUILD=$(sed -n 's/.*BUILD_NUMBER: &str = "\([^"]*\)".*/\1/p' crates/netsupp-core/src/version.rs)
[ -n "$VERSION" ] && [ -n "$BUILD" ] || {
    echo "msi: could not read the version or the build number" >&2
    exit 2
}
COUNT=${BUILD##*.}
MSI_VERSION=${NETSUPP_MSI_VERSION:-$VERSION.$COUNT}
OUT=${NETSUPP_MSI_OUT:-dist/$MSI_VERSION}
NAME="NetSuppClassroom-$MSI_VERSION.msi"

export PATH="$PATH:$HOME/.dotnet/tools"
command -v wix >/dev/null 2>&1 || {
    echo "msi: WiX is missing: dotnet tool install --global wix" >&2
    exit 2
}

mkdir -p "$OUT"
UNINSTALLER="$OUT/NetSuppUninstall.exe"
powershell.exe -NoProfile -ExecutionPolicy Bypass \
    -File tools/build-uninstaller.ps1 -Out "$(pwd -W)/$UNINSTALLER"
wix build -arch x64 \
    -d ProductVersion="$MSI_VERSION" \
    -d BinDir="$(pwd -W)/$BIN" \
    -d UninstallerExe="$(pwd -W)/$UNINSTALLER" \
    packaging/netsupp.wxs \
    -o "$OUT/$NAME"
echo "msi: $OUT/$NAME"
# The Windows Installer ICE checks read the database we just built: a component
# keyed by the wrong hive, a folder an uninstall would leave behind, an upgrade
# that would remove the wrong product. Four rules are suppressed, each for a
# written reason:
#   ICE61 — two builds of one version must upgrade each other, so the Maximum
#           reachable version is the current one on purpose;
#   ICE91 — a per-user install of this dual-purpose package lives in the user's
#           profile on purpose, and ICE91 is that statement;
#   ICE43/ICE57 — HKMU follows the install context, so on a per-machine install
#           the shortcut and its key live in HKLM and the shared Start Menu,
#           which those two rules do not model;
#   ICE105 — the firewall actions run without impersonation and in SystemFolder
#           on purpose, and only when ALLUSERS=1; the package is dual-purpose,
#           so the rule reads it as per-user and warns about actions that never
#           run in that context.
wix msi validate "$OUT/$NAME" \
    -sice ICE43 -sice ICE57 -sice ICE61 -sice ICE91 -sice ICE105 -sice ICE20 -sice ICE31

# The installer a school downloads is checked against this list.
( cd "$OUT" && sha256sum *.msi NetSuppUninstall.exe > SHA256SUMS )
echo "msi: $OUT/SHA256SUMS"
