# Contributing

English | [简体中文](CONTRIBUTING.zh-CN.md)

Thank you for contributing to GpuiSVN. Keep changes focused and verifiable, and keep interface semantics consistent with SVN CLI behavior.

Coding agents must read [AGENTS.md](AGENTS.md), including the release and website completion checklist.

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

Complete SVN integration tests require both `svn` and `svnadmin`; some Rust tests return early when either tool is unavailable. Native USN tests also require permission to read an NTFS volume. A passing test run alone does not establish that this path was exercised.

Performance measurements live in the [performance optimization record](docs/performance-optimization.md). See the [release workflow](docs/releasing.md) for releases, version validation, and retries.

## Code conventions

- Write the desktop client in Rust (edition 2021) with `gpui-kit`, which re-exports GPUI as `gpui_kit::*` and provides styled components through `gpui_kit::component`. Put pages in `gpui-app/src/views/` and shared colors, badges, and helpers in `gpui-app/src/ui.rs`.
- Keep SVN integration in `crates/svn-core` and free of GPUI or window types.
- Put file-path arguments after SVN's `--` argument boundary.
- Update both interface languages in `gpui-app/src/i18n.rs` when adding user-visible text, and all five website locales when changing release notes or site copy.
- Do not commit `gpui-app/target/` or `crates/*/target/`.

## Documentation languages

- Unsuffixed Markdown files, including `README.md`, `QUICKSTART.md`, and documents under `docs/`, are English by default.
- Keep Simplified Chinese translations in sibling `.zh-CN.md` files and provide reciprocal language links. Chinese documents should link to Chinese counterparts where available.
- The English README is `README.md`; its Simplified Chinese counterpart is `README.cn.md`. Other Simplified Chinese documents use `.zh-CN.md`. Existing `.zh-TW.md`, `.ja.md`, and `.ko.md` files retain their languages.
- Update affected translations and language-specific heading links together. Preserve historical benchmark data and validation limits when translating technical records.

## Commit messages

Prefer concise Conventional Commits:

```text
feat: add conflict status filter
fix: separate svn file targets from options
docs: clarify local development workflow
```
