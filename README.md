# GpuiSVN

English | [简体中文](README.cn.md)

[![CI](https://github.com/sn01r/GpuiSVN/actions/workflows/ci.yml/badge.svg)](https://github.com/sn01r/GpuiSVN/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Release](https://img.shields.io/github/v/release/sn01r/GpuiSVN)](https://github.com/sn01r/GpuiSVN/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/sn01r/GpuiSVN/total)](https://github.com/sn01r/GpuiSVN/releases)

GpuiSVN is an open-source SVN desktop client for Windows, macOS, and Linux, released under the MIT license. It organizes daily work around reviewing changes, inspecting diffs, and choosing what to commit, with several working copies in one window.

It is written natively in Rust with GPUI, calls the local SVN CLI, and keeps the SVN integration in the framework-independent `crates/svn-core` crate. It preserves SVN's centralized version-control model.

[Download installers](https://github.com/sn01r/GpuiSVN/releases) · [Quick start](QUICKSTART.md) · [User guide](docs/user-guide.md) · [Compare with Cornerstone](#comparison-with-cornerstone)

![GpuiSVN application interface](docs/images/screenshots/en-workspace-light.png)

Current stable version: **1.8.2**. See the [release notes](docs/releases/v1.8.2.md) and [release workflow](docs/releasing.md).

## Highlights

- **Native and cross-platform:** One Rust/GPUI application for Windows, macOS, and Linux, with MIT-licensed source, light and dark themes, and Simplified Chinese and English interface copy.
- **Multiple working copies:** A persistent sidebar keeps the workspaces you have opened and switches between them.
- **Review changes:** Filter by changed, unversioned, conflicted, or missing status, search for a path, and inspect a diff or an image preview before acting on the file.
- **Image previews:** PNG, JPEG, GIF, WebP, BMP, ICO, SVG, and AVIF files render from the working copy. Log and update entries fetch the content of the revision being viewed, falling back to the previous revision for deleted paths.
- **External tools:** Open files in your own editor, and on the Log and Update pages send both revisions to an external compare tool when a text diff cannot show the change.
- **Selective commits:** Tick individual files on the Commit page, select or clear everything, and commit with one message.
- **Checkout and update:** Check out a repository by URL and local folder, inspect incoming revisions before updating, and review which files the update changed.
- **Conflict resolution:** Review text, property, and tree conflicts. Merge text blocks one by one, take the whole local or repository version, or edit the merged result in the app.
- **Local stashes:** Save a modified file as a patch, or snapshot unversioned files, then restore or delete the record later.
- **Branching and merging:** Create branches and tags (optionally switching to the new branch), switch to a branch URL, and merge a revision range or a branch's unmerged revisions with a preview before applying.
- **Properties and blame:** Search the project tree, inspect file metadata, add or delete SVN properties, and read line-by-line blame with revision and author.
- **SVN to Git migration:** A six-step wizard, or a command-line flag, converts repository history into a new local Git repository through `git fast-import` — full history, from a chosen revision, or a single snapshot. One-way, never pushed, and merge history is linearized. See [Migrating an SVN repository to Git](docs/migration-to-git.md).
- **Authentication:** Enter SVN credentials in the app and remember legacy TLS and certificate exceptions per server.

## Comparison with Cornerstone

GpuiSVN focuses on working-copy review, selective commits, and keeping unfinished changes. Side-by-side image comparison and deleting branches or tags still require other SVN tools.

| Capability | GpuiSVN today | Cornerstone 4 official description |
| --- | --- | --- |
| Platforms | Windows, macOS, Linux | macOS |
| Working copies and commits | Workspace sidebar, status filters, per-file selection | Working-copy browser, commit diff review |
| Text and images | Text diffs, plus a single-revision image preview (PNG, JPEG, GIF, WebP, BMP, ICO, SVG, AVIF) | Text and image comparison |
| History | Commit log with changed paths, line blame | Log, Timeline, line annotations |
| Save unfinished changes | Whole-file stashes and unversioned snapshots | Shelving, Checkpointing |
| Branch merging | Branch/tag creation, Switch, merge by revision range or unmerged branch revisions, with preview | Multiple merge strategies and change previews |

Sources: [Cornerstone features](https://cornerstone.assembla.com/) and its [Shelving / Checkpointing guide](https://cornerstone.assembla.com/cornerstone/helpbook/pages/working/shelving.html), checked on 2026-10-17. This compares official documentation with the current GpuiSVN source; it is not a performance benchmark between the two clients.

GpuiSVN shows one revision of an image at a time; it does not place two revisions side by side or report pixel differences. Side-by-side review moves to the configured external compare tool, which receives both revisions as raw bytes. Local stashes store patches and unversioned file content in the application; they do not interoperate with native SVN shelves or provide Cornerstone-style versioned checkpoints.

Switch and Merge now have in-app dialogs; deleting branches or tags and visualizing `svn:mergeinfo` still require the command line or another client.

## Installation

Download the latest build from [GitHub Releases](https://github.com/sn01r/GpuiSVN/releases).

| Platform | Artifact |
| --- | --- |
| macOS (Apple Silicon) | `GpuiSVN_<version>_aarch64.dmg` |
| macOS (Intel) | `GpuiSVN_<version>_x64.dmg` |
| Windows x64 | `GpuiSVN_<version>_x64-setup.exe` (per-user installer) or `.zip` (portable) |
| Linux x64 | `GpuiSVN_<version>_amd64.deb` or `.tar.gz` |

macOS builds are unsigned. Drag GpuiSVN into Applications. If the first launch is blocked, go to System Settings → Privacy & Security → Open Anyway, then confirm Open. Managed Macs may require IT approval.

The Windows installer is also unsigned, so SmartScreen warns on the first run; expand **More info** and choose **Run anyway**. It installs for the current user under `%LOCALAPPDATA%\Programs\GpuiSVN` and needs no administrator rights.

GpuiSVN does not bundle SVN. Install the SVN CLI first, for example `brew install subversion`, `apt install subversion`, or SlikSVN on Windows. The Linux package depends on the distribution's `subversion` package. Settings → SVN executable shows the detected path and accepts a custom executable.

Only the SVN→Git migration additionally needs a local `git` command; it is probed when a migration starts and is still not bundled.

## Quick Start

1. Open GpuiSVN and add a local working copy, or check out a repository from a URL.
2. Filter the workspace by changed, unversioned, conflicted, or missing status, or search for a path.
3. Select a file to inspect its diff, then tick files on the Commit page and commit them.
4. Check incoming revisions and run Update before committing, and resolve conflicts first.

For usage instructions, see the [quick start](QUICKSTART.md) and [user guide](docs/user-guide.md).

## Local Development

Requirements:

- Latest stable Rust toolchain
- SVN CLI 1.10 or later
- Git command line, for the SVN→Git migration and its tests
- On Linux, the X11/Wayland, Vulkan, and font development packages listed in `.github/workflows/ci.yml`

```bash
cargo run --manifest-path gpui-app/Cargo.toml
cargo build --release --manifest-path gpui-app/Cargo.toml
```

Before submitting changes, run:

```bash
cargo fmt --manifest-path crates/svn-core/Cargo.toml -- --check
cargo fmt --manifest-path gpui-app/Cargo.toml -- --check
cargo test --manifest-path crates/svn-core/Cargo.toml
cargo test --manifest-path gpui-app/Cargo.toml
```

Both `svn` and `svnadmin` must be available so the integration tests exercise SVN, and `git` must be available so the migration round-trip tests run; tests that need a missing tool return early, so a green run does not prove that path was covered.

Building and packaging the desktop app uses cargo and the scripts in `scripts/`; no Node.js toolchain is required.

See [SETUP.md](SETUP.md) for environment setup and troubleshooting, and [CONTRIBUTING.md](CONTRIBUTING.md) for contribution guidelines.

## Project Structure

```text
gpui-app/src/           Native GPUI client (published app)
  app.rs                Application state, actions, and layout
  migrate.rs            SVN to Git migration: CLI entry, wizard state, validation
  views/                Workspace, commit, log, properties, stash, blame,
                        settings, checkout, update, and migration wizard pages
crates/svn-core/
  src/svn/              Framework-independent SVN CLI core: execution,
                        arguments, parsing, status, properties, conflicts
  src/git/              Git executable detection and the fast-import pipe
  src/migrate/          Migration planning, import stream, progress, report
scripts/                Packaging for macOS DMG, Linux deb/tar.gz, Windows setup.exe/zip
.github/workflows/      Rust CI and release workflows
```

## Design Principles

- **Predictable:** UI actions map to explicit SVN commands whenever possible.
- **Review before change:** Status and diffs are shown before committing or reverting changes.
- **Safe argument boundaries:** File targets are separated from command options with `--`.
- **Clear feedback:** Errors retain the original SVN context to make diagnosis easier.

## Acknowledgments

GpuiSVN is forked at v1.3.1 from [StoneSVN](https://github.com/firzen/StoneSVN), firzen's Tauri, Rust, and Vue SVN client, and rebuilt as a native Rust/GPUI app. Release notes for the versions before this fork are maintained upstream; see the [StoneSVN releases](https://github.com/firzen/StoneSVN/releases). Thanks to the StoneSVN author and contributors for the foundation. StoneSVN in turn descends from [OrcaSVN](https://github.com/wustites/OrcaSVN), whose copyright notice is preserved in [LICENSE](LICENSE).

## License

[MIT](LICENSE)
