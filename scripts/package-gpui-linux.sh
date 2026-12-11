#!/usr/bin/env bash
# Build a Debian package and portable tarball for the GPUI client (no Node).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

VERSION="$(sed -n 's/^version = "\([^"]*\)".*/\1/p' gpui-app/Cargo.toml | head -n 1)"
[ -n "$VERSION" ] || { echo "cannot read version from gpui-app/Cargo.toml" >&2; exit 1; }

cargo build --release --manifest-path gpui-app/Cargo.toml
BIN="gpui-app/target/release/GpuiSVN"
[ -f "$BIN" ] || { echo "missing binary: $BIN" >&2; exit 1; }

DIST="$ROOT/gpui-app/dist"
rm -rf "$DIST"
mkdir -p "$DIST"
ARCH="$(dpkg --print-architecture)"

STAGE="$DIST/GpuiSVN"
mkdir -p "$STAGE/usr/bin" "$STAGE/usr/share/applications" \
  "$STAGE/usr/share/icons/hicolor/256x256/apps" "$STAGE/DEBIAN"
install -m 755 "$BIN" "$STAGE/usr/bin/GpuiSVN"
install -m 644 gpui-app/assets/icons/256x256.png "$STAGE/usr/share/icons/hicolor/256x256/apps/gpuisvn.png"

cat > "$STAGE/usr/share/applications/gpuisvn.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=GpuiSVN
Comment=Subversion working copy client
Exec=GpuiSVN %F
Icon=gpuisvn
Terminal=false
Categories=Development;RevisionControl;
DESKTOP

cat > "$STAGE/DEBIAN/control" <<CONTROL
Package: gpuisvn
Version: $VERSION
Section: devel
Priority: optional
Architecture: $ARCH
Maintainer: GpuiSVN <noreply@example.com>
Depends: subversion, git, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libvulkan1, libfontconfig1, libdbus-1-3
Description: Native GPUI Subversion client
CONTROL

dpkg-deb --build --root-owner-group "$STAGE" "$DIST/GpuiSVN_${VERSION}_${ARCH}.deb" >/dev/null

PORTABLE_STAGE="$DIST/portable/GpuiSVN"
mkdir -p "$PORTABLE_STAGE"
install -m 755 "$BIN" "$PORTABLE_STAGE/GpuiSVN"
install -m 644 gpui-app/assets/icons/256x256.png "$PORTABLE_STAGE/gpuisvn.png"
PORTABLE="$DIST/GpuiSVN_${VERSION}_${ARCH}.tar.gz"
tar -czf "$PORTABLE" -C "$DIST/portable" GpuiSVN
rm -rf "$DIST/portable"

echo "[gpui] deb: $DIST/GpuiSVN_${VERSION}_${ARCH}.deb"
echo "[gpui] tar: $PORTABLE"
