# Development environment

English | [简体中文](SETUP.zh-CN.md)

## Prerequisites

- Latest stable Rust toolchain with `cargo` and `rustfmt`
- SVN CLI 1.10 or later; `svnadmin` is required for the integration tests
- Linux: X11/Wayland, Vulkan, and font development packages, as listed in the `Install Linux dependencies` step of `.github/workflows/ci.yml`
- Windows: Visual Studio C++ Build Tools with the MSVC toolchain
- macOS: Xcode Command Line Tools

```bash
rustc --version
cargo --version
svn --version --quiet
svnadmin --version --quiet
```

## Run the application

```bash
cargo run --manifest-path gpui-app/Cargo.toml
```

To open a working copy immediately, pass its path after `--`:

```bash
cargo run --manifest-path gpui-app/Cargo.toml -- /path/to/working-copy
```

## Validate changes

```bash
cargo fmt --manifest-path crates/svn-core/Cargo.toml -- --check
cargo fmt --manifest-path gpui-app/Cargo.toml -- --check
cargo test --manifest-path crates/svn-core/Cargo.toml
cargo test --manifest-path gpui-app/Cargo.toml
```

Both `svn` and `svnadmin` must be available so the integration tests exercise SVN. CI runs the same checks on Linux, macOS, and Windows.

## Package a build

```bash
bash scripts/package-gpui-macos.sh      # gpui-app/dist/*.dmg
bash scripts/package-gpui-linux.sh      # gpui-app/dist/*.deb and *.tar.gz
pwsh scripts/package-gpui-windows.ps1   # gpui-app/dist/*.zip and *-setup.exe (needs Inno Setup 6)
```

The [release workflow](docs/releasing.md) builds these artifacts and creates a draft GitHub release.

## Troubleshooting

### SVN cannot be found

GpuiSVN does not bundle SVN. At startup it validates the executable configured in Settings first. With the field blank it searches PATH and common locations:

- Windows: standard SlikSVN, TortoiseSVN, VisualSVN, and CollabNet directories, plus Chocolatey, Scoop, and user installation directories.
- macOS: Homebrew (`/opt/homebrew/bin/svn`, `/usr/local/bin/svn`), MacPorts (`/opt/local/bin/svn`), and system directories.
- Linux: `/usr/bin/svn`, `/usr/local/bin/svn`, `/bin/svn`, `/snap/bin/svn`, `/opt/subversion/bin/svn`, and `~/.local/bin/svn`.

If detection fails, the SVN setup overlay appears. Install the CLI, then enter the full executable path or retry detection. An installation directory or workspace directory is not valid. The same path can be set later in Settings → SVN executable.

### Windows compilation fails

Use the Rust MSVC toolchain and install Visual Studio's Desktop development with C++ workload.

### No window appears on Linux

Install the X11/Wayland, Vulkan, and font packages listed in Prerequisites. The window cannot start without them.
