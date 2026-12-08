#!/usr/bin/env bash
# Build the native macOS bundle and DMG without Node or npm.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

VERSION="$(sed -n 's/^version = "\([^"]*\)".*/\1/p' gpui-app/Cargo.toml | head -n 1)"
[ -n "$VERSION" ] || { echo "cannot read version from gpui-app/Cargo.toml" >&2; exit 1; }

DEBUG=false
[ "${1:-}" = "--debug" ] && DEBUG=true
if $DEBUG; then
  PROFILE=debug
  cargo build --manifest-path gpui-app/Cargo.toml
else
  PROFILE=release
  cargo build --release --manifest-path gpui-app/Cargo.toml
fi

BIN="gpui-app/target/$PROFILE/GpuiSVN"
[ -f "$BIN" ] || { echo "missing binary: $BIN" >&2; exit 1; }

DIST="$ROOT/gpui-app/dist"
APP="$DIST/GpuiSVN.app"
rm -rf "$DIST"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
install -m 755 "$BIN" "$APP/Contents/MacOS/GpuiSVN"
if [ -f gpui-app/assets/icons/icon.icns ]; then
  install -m 644 gpui-app/assets/icons/icon.icns "$APP/Contents/Resources/icon.icns"
fi

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>zh_CN</string>
  <key>CFBundleExecutable</key><string>GpuiSVN</string>
  <key>CFBundleIconFile</key><string>icon.icns</string>
  <key>CFBundleIdentifier</key><string>com.gpuisvn.desktop</string>
  <key>CFBundleName</key><string>GpuiSVN</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
PLIST

if [ -n "${APPLE_SIGNING_IDENTITY:-}" ] && ! $DEBUG; then
  echo "[gpui] codesigning with $APPLE_SIGNING_IDENTITY"
  codesign --force --options runtime --sign "$APPLE_SIGNING_IDENTITY" "$APP"
else
  echo "[gpui] unsigned build (set APPLE_SIGNING_IDENTITY to sign)"
fi

case "$(uname -m)" in
  arm64) ARCH=aarch64 ;;
  *) ARCH=x64 ;;
esac
DMG="$DIST/GpuiSVN_${VERSION}_${ARCH}.dmg"
hdiutil create -volname GpuiSVN -srcfolder "$APP" -ov -format UDZO "$DMG" >/dev/null
echo "[gpui] app: $APP"
echo "[gpui] dmg: $DMG"
