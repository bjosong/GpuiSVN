# macOS builds and distribution

English | [简体中文](macos-distribution.zh-CN.md)

`scripts/package-gpui-macos.sh` builds the native GPUI bundle without Node or npm. The app is unsigned unless `APPLE_SIGNING_IDENTITY` is set; producing a DMG needs no Apple developer account or certificate. Neither case establishes an Apple-verified developer identity, and installers are not notarized, so Gatekeeper may block the first launch.

## Installation and first launch

1. Download the DMG for your architecture from GitHub Releases: `x64` for Intel, `aarch64` for Apple Silicon.
2. Open the DMG and drag GpuiSVN into Applications. The window also offers `Install Guide.html`, a first-launch guide for unsigned builds that switches between Simplified Chinese and English. Open Anyway may appear only after a blocked launch attempt.
3. Try opening GpuiSVN. If blocked, verify the download source, open System Settings → Privacy & Security → Open Anyway, and confirm Open. The system remembers the exception; updates may require confirmation again.
4. Install the SVN CLI and verify `svn --version --quiet`. Homebrew users can run `brew install subversion`. GpuiSVN detects SVN or lets you select its executable in Settings.

Managed Macs may require IT approval. Do not disable Gatekeeper globally. A damaged-app warning calls for a new download and signature checks; do not assume it is the ordinary developer-identity prompt.

## Local build

Rust and the Xcode Command Line Tools are the only requirements. From the repository root on macOS:

```bash
bash scripts/package-gpui-macos.sh
bash scripts/package-gpui-macos.sh --debug   # debug-profile binary
```

The script builds for the current Mac architecture and writes `gpui-app/dist/GpuiSVN_<version>_<arch>.dmg` together with the unpacked `gpui-app/dist/GpuiSVN.app`. The bundle is assembled from the generated `Info.plist` and `gpui-app/assets/icons/icon.icns`.

When `scripts/macos/background.tiff` exists (override the path with `DMG_BACKGROUND`), the script assembles a staging folder with the app bundle, an `Applications` symlink and `Install Guide.html` rendered from `scripts/macos/dmg-guide.html` (`{{APP_NAME}}` and `{{VOLUME}}` are replaced with the volume name), builds a read-write image, then styles it through Finder AppleScript: the window is sized to the image, the background picture is set from `.background/background.tiff`, and the three items are positioned on the label plates baked into the artwork. If the image is missing, `osascript` is unavailable, another volume already claims the `GpuiSVN` mount point, or the styling step fails, the script prints a warning and falls back to the plain `hdiutil create` layout, so packaging never breaks. Intermediate files stay in `gpui-app/target/dmg-work/` and the background adds roughly 2.5 MB to the DMG.

Without `APPLE_SIGNING_IDENTITY` the script prints `unsigned build` and skips codesigning. To sign a release build locally:

```bash
APPLE_SIGNING_IDENTITY="Developer ID Application: ..." bash scripts/package-gpui-macos.sh
```

Check the result, keeping in mind that the first command fails for unsigned builds:

```bash
codesign --verify --deep --strict --verbose=2 gpui-app/dist/GpuiSVN.app
codesign -dv --verbose=4 gpui-app/dist/GpuiSVN.app
```

Successful signature verification does not imply notarization or Gatekeeper trust. A local build does not replace testing the first installation of a browser-downloaded installer.

## GitHub releases

`.github/workflows/release.yml` builds the Apple Silicon and Intel DMGs with `scripts/package-gpui-macos.sh` on matching macOS runners. The workflow does not set `APPLE_SIGNING_IDENTITY`, so published macOS artifacts are unsigned. Add the identity before claiming signature or notarization.

The release version comes from `gpui-app/Cargo.toml`. Bump it together with `crates/svn-core/Cargo.toml` before tagging. Add notes at `docs/releases/vX.Y.Z.md` and follow the [release workflow](releasing.md); all platforms must build successfully before publication.

References: [Apple first-launch guidance](https://support.apple.com/102445).
