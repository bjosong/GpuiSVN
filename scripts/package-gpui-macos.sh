#!/usr/bin/env bash
# Build the native macOS bundle and DMG without Node or npm.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

VERSION="$(sed -n 's/^version = "\([^"]*\)".*/\1/p' gpui-app/Cargo.toml | head -n 1)"
[ -n "$VERSION" ] || { echo "cannot read version from gpui-app/Cargo.toml" >&2; exit 1; }

DEBUG=false
[ "${1:-}" = "--debug" ] && DEBUG=true

BUNDLE_ID="${APP_BUNDLE_ID:-com.gpuisvn.desktop}"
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
  <key>CFBundleIdentifier</key><string>$BUNDLE_ID</string>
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
  # --identifier fixes the code identity to the bundle id, so codesign derives a
  # designated requirement on the certificate instead of the per-build cdhash.
  # Without it an unsigned/ad-hoc build looks like a new app on every release.
  # Apple requires a secure timestamp for notarization; on a self-signed build it
  # only extends the signature past the certificate expiry, so it stays opt-in.
  CS_TIMESTAMP="--timestamp=none"
  [ "${CODESIGN_TIMESTAMP:-off}" = "on" ] && CS_TIMESTAMP="--timestamp"
  codesign --force --options runtime "$CS_TIMESTAMP" \
    --identifier "$BUNDLE_ID" --sign "$APPLE_SIGNING_IDENTITY" "$APP"
  codesign --verify --verbose=2 "$APP"
  codesign -d --verbose=4 "$APP" 2>&1 | grep -E '^(Identifier|Authority|CDHash|TeamIdentifier)' || true
  codesign -d -r- "$APP" 2>&1 | grep '^designated' || true
else
  echo "[gpui] unsigned build (set APPLE_SIGNING_IDENTITY to sign)"
fi

case "$(uname -m)" in
  arm64) ARCH=aarch64 ;;
  *) ARCH=x64 ;;
esac
DMG="$DIST/GpuiSVN_${VERSION}_${ARCH}.dmg"

# Staging lives outside dist/ so the release glob dist/*.dmg never matches the
# intermediate read-write image.
WORK="$ROOT/gpui-app/target/dmg-work"
ASSETS="$ROOT/scripts/macos"
BG="${DMG_BACKGROUND:-$ASSETS/background.tiff}"
GUIDE="${DMG_GUIDE:-$ASSETS/dmg-guide.html}"
GUIDE_NAME="Install Guide.html"
VOLNAME="GpuiSVN"

build_plain_dmg() {
  hdiutil create -volname "$VOLNAME" -srcfolder "$APP" -ov -format UDZO "$DMG" >/dev/null
}

build_styled_dmg() {
  local staging="$WORK/staging" rw="$WORK/dmg-rw.dmg" mount guide_line=""

  rm -rf "$staging" "$rw"
  mkdir -p "$staging/.background" || return 1
  cp -R "$APP" "$staging/GpuiSVN.app" || return 1
  ln -s /Applications "$staging/Applications" || return 1
  install -m 644 "$BG" "$staging/.background/background.tiff" || return 1

  if [ -f "$GUIDE" ]; then
    sed -e "s/{{APP_NAME}}/$VOLNAME/g" -e "s/{{VOLUME}}/$VOLNAME/g" "$GUIDE" > "$staging/$GUIDE_NAME" || return 1
    guide_line="    set position of item \"$GUIDE_NAME\" of container window to {$GUIDE_X, $ICON_Y}"
  fi

  if [ -d "/Volumes/$VOLNAME" ]; then
    # Finder would resolve `disk "$VOLNAME"` to the already-mounted volume and the
    # layout would be applied to the wrong window.
    echo "[gpui] WARNING: /Volumes/$VOLNAME is mounted, eject it to style the DMG" >&2
    return 1
  fi

  hdiutil create -volname "$VOLNAME" -srcfolder "$staging" -ov -format UDRW "$rw" >/dev/null || return 1

  mount="$(hdiutil attach -readwrite -noverify -noautoopen -nobrowse "$rw" | awk -F'\t' '/\/Volumes\//{print $NF; exit}')"
  [ -d "$mount" ] || return 1

  if ! osascript <<APPLESCRIPT
tell application "Finder"
  tell disk "$VOLNAME"
    open
    set current view of container window to icon view
    set toolbar visible of container window to false
    set statusbar visible of container window to false
    set the bounds of container window to {100, 100, $((100 + BG_W)), $((100 + BG_H + 28))}
    set viewOptions to the icon view options of container window
    set arrangement of viewOptions to not arranged
    set icon size of viewOptions to $ICON_SIZE
    set background picture of viewOptions to file ".background:background.tiff"
    set position of item "GpuiSVN.app" of container window to {$APP_X, $ICON_Y}
    set position of item "Applications" of container window to {$APPS_X, $ICON_Y}
$guide_line
    update without registering applications
    delay 2
    close
  end tell
end tell
APPLESCRIPT
  then
    hdiutil detach "$mount" -force >/dev/null 2>&1
    return 1
  fi

  sync
  hdiutil detach "$mount" -force >/dev/null || return 1
  hdiutil convert "$rw" -format UDZO -imagekey zlib-level=9 -o "$DMG" >/dev/null || return 1
  rm -rf "$staging" "$rw"
}

if [ ! -f "$BG" ]; then
  echo "[gpui] no $BG, using plain DMG layout"
  build_plain_dmg
elif ! command -v osascript >/dev/null 2>&1; then
  echo "[gpui] WARNING: osascript unavailable, using plain DMG layout" >&2
  build_plain_dmg
else
  BG_W="$(sips -g pixelWidth "$BG" 2>/dev/null | awk '/pixelWidth/{print $2}')"
  BG_H="$(sips -g pixelHeight "$BG" 2>/dev/null | awk '/pixelHeight/{print $2}')"
  if ! printf '%s %s\n' "$BG_W" "$BG_H" | grep -Eq '^[0-9]+ [0-9]+$'; then
    echo "[gpui] WARNING: cannot read $BG dimensions, using plain DMG layout" >&2
    build_plain_dmg
  else
    ICON_SIZE=72
    # Positions below are tuned for background.tiff: cream label plates at y 400-426
    # centred on x 130 (app), x 525 (Applications) and x 636 (guide). Finder reports
    # the position as the icon centre, whose label sits ~55px lower.
    APP_X=130
    APPS_X=525
    GUIDE_X=636
    ICON_Y=362
    echo "[gpui] styling DMG with $BG (${BG_W}x${BG_H})"
    if build_styled_dmg; then
      echo "[gpui] styled DMG ready"
    else
      echo "[gpui] WARNING: styled DMG failed, falling back to plain layout" >&2
      build_plain_dmg
    fi
  fi
fi

echo "[gpui] app: $APP"
echo "[gpui] dmg: $DMG"
