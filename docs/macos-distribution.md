# macOS builds and distribution

English | [简体中文](macos-distribution.zh-CN.md)

`scripts/package-gpui-macos.sh` builds the native GPUI bundle without Node or npm. The app is unsigned unless `APPLE_SIGNING_IDENTITY` is set; producing a DMG needs no Apple developer account or certificate. Neither case establishes an Apple-verified developer identity, and installers are not notarized, so Gatekeeper may block the first launch.

## Installation and first launch

1. Download the DMG for your architecture from GitHub Releases: `x64` for Intel, `aarch64` for Apple Silicon.
2. Open the DMG and drag GpuiSVN into Applications. The window also offers `Install Guide.html`, a first-launch guide for unsigned builds that switches between Simplified Chinese and English. Open Anyway may appear only after a blocked launch attempt.
3. Try opening GpuiSVN. If blocked, verify the download source, open System Settings → Privacy & Security → Open Anyway, and confirm Open. Exceptions are stored per code identity: unsigned or ad-hoc builds are keyed to the cdhash, so every release asks again, while a pinned signing identity keeps the grant and the permissions on the same machine. See [Pinning a signing identity without a developer certificate](#pinning-a-signing-identity-without-a-developer-certificate).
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

## Pinning a signing identity without a developer certificate

An unsigned build carries only the linker's ad-hoc signature, whose designated requirement is the cdhash of that exact binary. Every rebuild therefore looks like a different application to macOS: granted permissions, keychain exceptions and Gatekeeper decisions all reset. That is inherent to ad-hoc signing and cannot be steered with flags.

Without a developer certificate, use a long-lived self-signed identity. The first run generates the private key, imports it into the login keychain and marks it a code signing root:

```bash
bash scripts/macos/create-signing-identity.sh
```

Key material stays outside the repository in `~/Library/Application Support/gpuisvn-signing/`; never commit that directory. Sign release builds with it afterwards:

```bash
APPLE_SIGNING_IDENTITY="GpuiSVN Code Signing" bash scripts/package-gpui-macos.sh
```

With `APPLE_SIGNING_IDENTITY` set, the script also passes `--identifier com.gpuisvn.desktop`, so codesign derives a requirement on the certificate, such as `identifier "com.gpuisvn.desktop" and certificate root = H"…"`, and runs `codesign --verify` afterwards; a mismatch or a broken seal fails the build. Rebuilding with a new version changes the cdhash while the requirement stays identical, and the signature survives DMG packaging.

Self-signing only stabilizes the identity, not Apple's trust: artifacts cannot be notarized, and a fresh machine still needs Privacy & Security → Open Anyway. Only a paid Developer ID plus notarization removes that, and it needs `CODESIGN_TIMESTAMP=on`, because Apple requires a secure timestamp for notarization. That service is unreachable on some networks and codesign then waits indefinitely, so the script defaults to `--timestamp=none`.

Check the result, keeping in mind that the first command fails for unsigned builds:

```bash
codesign --verify --deep --strict --verbose=2 gpui-app/dist/GpuiSVN.app
codesign -dv --verbose=4 gpui-app/dist/GpuiSVN.app
```

Successful signature verification does not imply notarization or Gatekeeper trust. A local build does not replace testing the first installation of a browser-downloaded installer.

## GitHub releases

`.github/workflows/release.yml` builds the Apple Silicon and Intel DMGs with `scripts/package-gpui-macos.sh` on matching macOS runners. When `runner.os == 'macOS'` and `MACOS_SIGNING_P12` exists, the `package` job imports the certificate into a throwaway keychain and exports `APPLE_SIGNING_IDENTITY` (from the repository variable `APPLE_SIGNING_IDENTITY`) before packaging; without those three settings the step is skipped and artifacts stay unsigned. Published artifacts to date are unsigned.

Prepare on GitHub:

| Name | Kind | Value |
| --- | --- | --- |
| `MACOS_SIGNING_P12` | Secret | `base64 -i "$HOME/Library/Application Support/gpuisvn-signing/GpuiSVN Code Signing.p12" \| tr -d '\n'` |
| `MACOS_SIGNING_P12_PASSWORD` | Secret | contents of `.p12-password` in the same folder |
| `APPLE_SIGNING_IDENTITY` | Variable | `GpuiSVN Code Signing` |

Adding secrets needs Actions write permission on the repository; use Settings → Secrets and variables → Actions when the CLI token cannot do it.

The release version comes from `gpui-app/Cargo.toml`. Bump it together with `crates/svn-core/Cargo.toml` before tagging. Add notes at `docs/releases/vX.Y.Z.md` and follow the [release workflow](releasing.md); all platforms must build successfully before publication.

References: [Apple first-launch guidance](https://support.apple.com/102445).
