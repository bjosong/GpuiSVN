#!/usr/bin/env bash
# 从矢量母版重建应用图标资产。
#
# gpuisvn.svg 是浅色母版、gpuisvn-dark.svg 是深色母版，两份 PNG 供应用内跟随主题。
# icon.icns 和 icon.ico 是单图容器，macOS 与 Windows 不会按系统外观切换，
# 因此这里固定取深色母版。
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out="$root/gpui-app/assets/icons"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

render() {
  local svg="$1" prefix="$2"
  for size in 16 32 48 64 128 256 512 1024; do
    sips -s format png "$svg" --out "$tmp/$prefix-$size.png" -Z "$size" >/dev/null
  done
}

render "$out/gpuisvn.svg" light
render "$out/gpuisvn-dark.svg" dark

cp "$tmp/light-256.png" "$out/gpuisvn.png"
cp "$tmp/dark-256.png" "$out/gpuisvn-dark.png"

iconset="$tmp/GpuiSVN.iconset"
mkdir -p "$iconset"
cp "$tmp/dark-16.png" "$iconset/icon_16x16.png"
cp "$tmp/dark-32.png" "$iconset/icon_16x16@2x.png"
cp "$tmp/dark-32.png" "$iconset/icon_32x32.png"
cp "$tmp/dark-64.png" "$iconset/icon_32x32@2x.png"
cp "$tmp/dark-128.png" "$iconset/icon_128x128.png"
cp "$tmp/dark-256.png" "$iconset/icon_128x128@2x.png"
cp "$tmp/dark-256.png" "$iconset/icon_256x256.png"
cp "$tmp/dark-512.png" "$iconset/icon_256x256@2x.png"
cp "$tmp/dark-512.png" "$iconset/icon_512x512.png"
cp "$tmp/dark-1024.png" "$iconset/icon_512x512@2x.png"
iconutil -c icns "$iconset" -o "$out/icon.icns"

# ICO 容器沿用 PNG 压缩条目，与既有 icon.ico 结构一致。
/usr/bin/python3 - "$out/icon.ico" "$tmp" 16 32 48 64 128 256 <<'PY'
import struct
import sys

target, work, sizes = sys.argv[1], sys.argv[2], [int(s) for s in sys.argv[3:]]
blobs = [open('%s/dark-%d.png' % (work, s), 'rb').read() for s in sizes]
header = struct.pack('<HHH', 0, 1, len(sizes))
offset = len(header) + 16 * len(sizes)
entries, payload = b'', b''
for size, blob in zip(sizes, blobs):
    entries += struct.pack('<BBBBHHII', size % 256, size % 256, 0, 0, 1, 32, len(blob), offset)
    offset += len(blob)
    payload += blob
open(target, 'wb').write(header + entries + payload)
PY

echo "已重建 gpuisvn.png / gpuisvn-dark.png / icon.icns / icon.ico"
