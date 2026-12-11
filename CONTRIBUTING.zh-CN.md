# Contributing

[English](CONTRIBUTING.md) | 简体中文

感谢参与 GpuiSVN。请保持改动聚焦、可验证，并确保界面语义与 SVN CLI 行为一致。

Codex 等代码代理应先阅读 [AGENTS.md](AGENTS.md)，其中记录了回答语言与沟通约定。

## 开发流程

1. 从 `main` 创建短生命周期分支。
2. 构建并运行原生客户端：

   ```bash
   cargo run --manifest-path gpui-app/Cargo.toml
   cargo run --manifest-path gpui-app/Cargo.toml -- /path/to/working-copy
   ```

3. 实现改动，并为参数构造、输出解析等纯逻辑补充测试。
4. 运行本地检查：

   ```bash
   cargo fmt --manifest-path crates/svn-core/Cargo.toml -- --check
   cargo fmt --manifest-path gpui-app/Cargo.toml -- --check
   cargo test --manifest-path crates/svn-core/Cargo.toml
   cargo test --manifest-path gpui-app/Cargo.toml
   ```

5. 在 Pull Request 中说明用户可见行为、风险和验证方式。

完整 SVN 集成测试需要同时提供 `svn` 和 `svnadmin`；SVN→Git 迁移相关用例还额外依赖本机 `git`，因为它们要喂给 `git fast-import` 并校验生成的仓库。缺少工具时部分 Rust 用例会提前返回。原生 USN 测试还依赖 NTFS 卷读取权限，不能只凭测试显示通过就认定该路径已验证。

性能测量记录见 [性能优化记录](docs/performance-optimization.zh-CN.md)。发布步骤、版本校验及失败重跑见 [发布流程](docs/releasing.zh-CN.md)。

## 代码约定

- 桌面客户端使用 Rust（2021 edition）与 `gpui-kit`；它以 `gpui_kit::*` 重导出 GPUI，并通过 `gpui_kit::component` 提供样式化组件。页面放在 `gpui-app/src/views/`，共享配色、徽标和辅助函数放在 `gpui-app/src/ui.rs`。
- SVN 集成保留在 `crates/svn-core`，不得引入 GPUI 或窗口类型。
- 文件路径参数必须放在 SVN 的 `--` 参数边界之后。
- 新增用户可见文本时同步更新 `gpui-app/src/i18n.rs` 中的中英文；发布说明保持 `docs/releases/vX.Y.Z.md` 与 `docs/releases/vX.Y.Z.zh-CN.md` 成对维护。
- 与界面语言相关的输入框占位符写在 `gpui-app/src/app.rs` 的 `AppView::sync_placeholders` 里，不要写在构造链上：构造时设定的占位符在切换语言后仍保留原来的语言。
- 不提交 `gpui-app/target/` 或 `crates/*/target/`。

## 文档语言

- `README.md`、`QUICKSTART.md` 和 `docs/` 下不带语言后缀的 Markdown 默认使用英文。
- 简体中文译文保存在同目录的 `.zh-CN.md` 文件中，双方提供语言切换链接。中文文档优先链接已有中文对应版本。
- 英文 README 为 `README.md`，简体中文版为 `README.cn.md`；其他简体中文文档继续使用 `.zh-CN.md`。繁体中文、日文、韩文版本已于 2026-12-07 停用，未经维护决定不要重新引入。
- 同步维护受影响译文及对应的章节锚点，翻译技术记录时保留历史数据和验证边界。
- 文档只保留一张截图：`docs/images/screenshots/en-workspace-light.png`，宽 1440 px 的浅色工作区界面，由 `README.md` 与 `README.cn.md` 顶部共用。`QUICKSTART.md` 与用户手册不放图，深色界面截图不再维护。重拍时用 `GPUISVN_DATA_DIR` 隔离配置，`GPUISVN_DEBUG` 配合 `GPUISVN_DEBUG_PAGE`、`GPUISVN_DEBUG_FILE` 可打开指定页面和文件。截图只使用虚构仓库与路径，禁止截取真实工作副本。

## 提交信息

推荐使用简洁的 Conventional Commits 风格：

```text
feat: add conflict status filter
fix: separate svn file targets from options
docs: clarify local development workflow
```
