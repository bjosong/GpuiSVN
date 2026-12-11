# Releasing GpuiSVN

The release pipeline publishes the native **GPUI** client.

## 1. Prepare the version

1. Start from a clean `main` and confirm the current version.
2. Write `docs/releases/vX.Y.Z.md` and its Simplified Chinese translation
   `docs/releases/vX.Y.Z.zh-CN.md`.
3. Bump the version to `X.Y.Z` in both `gpui-app/Cargo.toml` and
   `crates/svn-core/Cargo.toml`.
4. Point the stable-version line in `README.md` and `README.cn.md` at the new release notes.
5. Review the diff and run the local checks:

   ```sh
   cargo fmt --manifest-path crates/svn-core/Cargo.toml -- --check
   cargo fmt --manifest-path gpui-app/Cargo.toml -- --check
   cargo test --manifest-path crates/svn-core/Cargo.toml
   cargo test --manifest-path gpui-app/Cargo.toml
   ```

   Both `svn` and `svnadmin` must be available so the integration tests run, plus `git` for the
   SVN→Git migration tests.

6. Commit and push to `main`.

## 2. Build a draft

```sh
gh workflow run release.yml --repo bjosong/GpuiSVN --ref main -f tag=vX.Y.Z
```

`release.yml`:

- rejects the run when the `gpui-app/Cargo.toml` version and tag differ;
- runs formatting and tests on Ubuntu;
- packages four artifacts:
  - `GpuiSVN_<version>_aarch64.dmg` (Apple Silicon)
  - `GpuiSVN_<version>_x64.dmg` (Intel)
  - `GpuiSVN_<version>_amd64.deb` and `.tar.gz` (Linux)
  - `GpuiSVN_<version>_x64.zip` and `GpuiSVN_<version>_x64-setup.exe` (Windows)
- creates a **draft** GitHub release. Publishing Latest is manual.

## 3. Verify and publish

```sh
gh run watch <RUN_ID> --repo bjosong/GpuiSVN --exit-status
gh release view vX.Y.Z --repo bjosong/GpuiSVN
```

Download and start each artifact locally before publishing.

```sh
gh release edit vX.Y.Z --repo bjosong/GpuiSVN --draft=false --latest
```

- macOS builds are **unsigned** until `APPLE_SIGNING_IDENTITY` and a signing
  certificate are configured in the workflow. Never describe an unsigned build
  as signed or notarized.
- Windows ships a portable zip plus an Inno Setup installer built by
  `scripts/windows/GpuiSVN.iss`. It installs per user under
  `%LOCALAPPDATA%\Programs\GpuiSVN` and needs no administrator rights.
  The installer is unsigned, so SmartScreen shows a warning until signing is set up.
- Linux artifacts are a Debian package and a portable tarball.
- macOS users of an unsigned build need the usual Gatekeeper override (right-click
  the app and choose **Open**) until signing is enabled.
