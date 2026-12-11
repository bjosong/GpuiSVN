# Contributing

English | [简体中文](CONTRIBUTING.zh-CN.md)

Thank you for contributing to GpuiSVN. Keep changes focused and verifiable, and keep interface semantics consistent with SVN CLI behavior.

Coding agents must read [AGENTS.md](AGENTS.md), which records the reply-language and working conventions.

## Development workflow

1. Create a short-lived branch from `main`.
2. Build and run the native client:

   ```bash
   cargo run --manifest-path gpui-app/Cargo.toml
   cargo run --manifest-path gpui-app/Cargo.toml -- /path/to/working-copy
   ```

3. Implement the change and add tests for pure logic such as argument construction and output parsing.
4. Run the local checks:

   ```bash
   cargo fmt --manifest-path crates/svn-core/Cargo.toml -- --check
   cargo fmt --manifest-path gpui-app/Cargo.toml -- --check
   cargo test --manifest-path crates/svn-core/Cargo.toml
   cargo test --manifest-path gpui-app/Cargo.toml
   ```

5. Describe user-visible behavior, risks, and validation in the pull request.

Complete SVN integration tests require both `svn` and `svnadmin`; the SVN→Git migration tests additionally require a local `git`, because they feed `git fast-import` and verify the resulting repository. Some Rust tests return early when a tool is unavailable. Native USN tests also require permission to read an NTFS volume. A passing test run alone does not establish that this path was exercised.

Performance measurements live in the [performance optimization record](docs/performance-optimization.md). See the [release workflow](docs/releasing.md) for releases, version validation, and retries.

## Code conventions

- Write the desktop client in Rust (edition 2021) with `gpui-kit`, which re-exports GPUI as `gpui_kit::*` and provides styled components through `gpui_kit::component`. Put pages in `gpui-app/src/views/` and shared colors, badges, and helpers in `gpui-app/src/ui.rs`.
- Keep SVN integration in `crates/svn-core` and free of GPUI or window types.
- Put file-path arguments after SVN's `--` argument boundary.
- Update both interface languages in `gpui-app/src/i18n.rs` when adding user-visible text, and keep release notes paired as `docs/releases/vX.Y.Z.md` plus `docs/releases/vX.Y.Z.zh-CN.md`.
- Set language-dependent input placeholders in `AppView::sync_placeholders` (`gpui-app/src/app.rs`) rather than on the input builder: a placeholder set once at construction keeps the language it was created with after the interface language changes.
- Do not commit `gpui-app/target/` or `crates/*/target/`.

## Documentation languages

- Unsuffixed Markdown files, including `README.md`, `QUICKSTART.md`, and documents under `docs/`, are English by default.
- Keep Simplified Chinese translations in sibling `.zh-CN.md` files and provide reciprocal language links. Chinese documents should link to Chinese counterparts where available.
- The English README is `README.md`; its Simplified Chinese counterpart is `README.cn.md`. Other Simplified Chinese documents use `.zh-CN.md`. Traditional Chinese, Japanese, and Korean localizations were retired on 2026-12-07; do not reintroduce them without a decision to maintain those languages.
- Update the English and Simplified Chinese documents together, including language-specific heading links. Preserve historical benchmark data and validation limits when translating technical records.
- The docs carry a single screenshot: `docs/images/screenshots/en-workspace-light.png`, a 1440 px wide light-theme workspace view shared by the top of `README.md` and `README.cn.md`. `QUICKSTART.md` and the user guides have no images, and dark-theme captures are not maintained. Retake it with `GPUISVN_DATA_DIR` isolating the settings, and `GPUISVN_DEBUG` with `GPUISVN_DEBUG_PAGE` and `GPUISVN_DEBUG_FILE` opening a chosen page and file. Use fictional repositories and paths; never capture a real working copy.

## Commit messages

Prefer concise Conventional Commits:

```text
feat: add conflict status filter
fix: separate svn file targets from options
docs: clarify local development workflow
```
