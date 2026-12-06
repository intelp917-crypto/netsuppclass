#!/usr/bin/env bash
# Build the two MSIs of 2.0 from the release binaries: one per user and one
# per machine. The product version is the crate version plus the build
# count, so two builds of the same version still upgrade each other:
#
#   bash tools/msi.sh                       # both scopes
#   NETSUPP_MSI_SCOPES=perUser bash tools/msi.sh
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

VERSION=$(awk -F'"' '/^version = /{print $2; exit}' Cargo.toml)
BUILD=$(sed -n 's/.*BUILD_NUMBER: &str = "\([^"]*\)".*/\1/p' crates/netsupp-core/src/version.rs)
[ -n "$VERSION" ] && [ -n "$BUILD" ] || {
    echo "msi: could not read the version or the build number" >&2
    exit 2
}
COUNT=${BUILD##*.}
MSI_VERSION=${NETSUPP_MSI_VERSION:-$VERSION.$COUNT}
OUT=${NETSUPP_MSI_OUT:-dist/$MSI_VERSION}
SCOPES=${NETSUPP_MSI_SCOPES:-perUser perMachine}

export PATH="$PATH:$HOME/.dotnet/tools"
command -v wix >/dev/null 2>&1 || {
    echo "msi: WiX is missing: dotnet tool install --global wix" >&2
    exit 2
}

mkdir -p "$OUT"
for scope in $SCOPES; do
    name="NetSuppClassroom-$MSI_VERSION-$scope.msi"
    wix build -arch x64 \
        -d Scope="$scope" \
        -d ProductVersion="$MSI_VERSION" \
        -d BinDir="$(pwd -W)/$BIN" \
        packaging/netsupp.wxs \
        -o "$OUT/$name"
    echo "msi: $OUT/$name"
    # The Windows Installer ICE checks read the database we just built: a
    # component keyed by the wrong hive, a folder an uninstall would leave
    # behind, an upgrade that would remove the wrong product. Three rules are
    # suppressed, each for a written reason:
    #   ICE61 — two builds of one version must upgrade each other, so the
    #           Maximum reachable version is the current one on purpose;
    #   ICE91 — the per-user build installs under the user's profile on
    #           purpose, and ICE91 is that statement;
    #   ICE43/ICE57 — the per-machine build keys its shortcuts in HKLM (they
    #           land in the shared Desktop and Start Menu, measured by
    #           tools/msi-machine.ps1), which those two rules expect to be
    #           HKCU-only.
    if [ "$scope" = "perUser" ]; then
        wix msi validate "$OUT/$name" -sice ICE91 -sice ICE61 -sice ICE20 -sice ICE31
    else
        wix msi validate "$OUT/$name" -sice ICE43 -sice ICE57 -sice ICE61 -sice ICE20 -sice ICE31
    fi
done

# The installer a school downloads is checked against this list.
( cd "$OUT" && sha256sum *.msi > SHA256SUMS )
echo "msi: $OUT/SHA256SUMS"
