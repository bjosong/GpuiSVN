# GpuiSVN

[English](README.md) | 简体中文

[![CI](https://github.com/sn01r/GpuiSVN/actions/workflows/ci.yml/badge.svg)](https://github.com/sn01r/GpuiSVN/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Release](https://img.shields.io/github/v/release/sn01r/GpuiSVN)](https://github.com/sn01r/GpuiSVN/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/sn01r/GpuiSVN/total)](https://github.com/sn01r/GpuiSVN/releases)

GpuiSVN 是采用 MIT 许可证的开源 SVN 桌面客户端，支持 Windows、macOS 和 Linux。围绕「查看变更 → 审阅差异 → 选择提交」组织日常操作，多个工作副本可在同一窗口切换。

采用 Rust 与 GPUI 原生构建，调用本机 SVN CLI，SVN 集成逻辑位于与界面框架无关的 `crates/svn-core`，保留 SVN 的集中式版本控制语义。

[下载安装包](https://github.com/sn01r/GpuiSVN/releases) · [快速使用](QUICKSTART.zh-CN.md) · [用户手册](docs/user-guide.zh-CN.md) · [与 Cornerstone 的功能对照](#与-cornerstone-的功能对照)

![GpuiSVN 软件界面](docs/images/screenshots/en-workspace-light.png)

当前正式版本为 **1.8.2**，更新内容见 [发布说明](docs/releases/v1.8.2.zh-CN.md)。

## 主要特性

- **原生跨平台**：同一套 Rust/GPUI 应用运行于 Windows、macOS 和 Linux，源码采用 MIT 许可证；提供浅色／深色主题与简体中文、英文界面。
- **多工作副本**：侧栏保留已打开的工作副本，可随时切换。
- **集中审阅变更**：按变更、未跟踪、冲突、缺失筛选，支持路径搜索；选择文件即可查看文本差异或图片预览。
- **图片预览**：PNG、JPEG、GIF、WebP、BMP、ICO、SVG、AVIF 直接渲染工作副本内容；日志与更新结果按所选修订取图，删除路径回退到上一个修订。
- **外部工具**：用自选编辑器打开文件；文本差异无法呈现的图片与二进制变化，可在日志页与更新页把两个修订交给外部比对工具。
- **选择提交**：在 Commit 页逐个勾选文件、全选或清空，填写提交说明后提交。
- **检出与更新**：按仓库地址和本地目录检出；更新前检查待更新版本，更新后查看变更文件。
- **冲突处理**：查看文本、属性与树冲突；文本冲突可逐块合并、整文件取本地或仓库版本，或在应用内编辑合并结果。
- **本地暂存**：将修改文件保存为补丁，或快照未纳管文件，之后恢复或删除记录。
- **分支与合并**：创建分支／标签并可选切换，Switch 到指定分支 URL，按版本区间或分支未合并版本执行合并，应用前可先预览。
- **属性与追溯**：在项目树中搜索文件，查看版本、状态、大小与链接目标，增删改 SVN 属性；追溯页按行显示版本号、作者与内容。
- **迁移到 Git**：六步向导或命令行参数可把仓库历史转成一个全新的本地 Git 仓库，底层走 `git fast-import`；支持完整历史、从指定修订开始或仅当前快照。迁移是单向的、不会 push，合并历史会被线性化。详见[把 SVN 仓库迁移到 Git](docs/migration-to-git.zh-CN.md)。
- **认证提示**：在应用内输入 SVN 凭据，并按服务器记住旧版 TLS 与证书例外。

## 与 Cornerstone 的功能对照

GpuiSVN 适合以工作副本审阅、选择提交和临时保存修改为主的日常工作。涉及图片并排差异比较或删除分支／标签时，需要结合其他 SVN 工具。

| 能力 | GpuiSVN 当前实现 | Cornerstone 4 官方介绍 |
| --- | --- | --- |
| 平台 | Windows、macOS、Linux | macOS |
| 工作副本与提交 | 工作区侧栏、状态筛选、按文件选择提交 | 工作副本浏览、提交时审阅差异 |
| 文本与图片 | 文本差异，外加按修订显示的单张图片预览（PNG、JPEG、GIF、WebP、BMP、ICO、SVG、AVIF） | 文本与图片差异比较 |
| 历史 | 提交日志与变更路径、逐行追溯 | Log、Timeline、逐行 Annotations |
| 临时保存修改 | 整文件补丁暂存与未纳管文件快照 | Shelving、Checkpointing |
| 分支合并 | 创建分支／标签、Switch、按版本区间或分支合并（支持预览与未合并版本推算） | 多种合并策略与变更预览 |

对照依据：[Cornerstone 官方功能介绍](https://cornerstone.assembla.com/)与 [Shelving／Checkpointing 指南](https://cornerstone.assembla.com/cornerstone/helpbook/pages/working/shelving.html)，核对日期为 2026-10-17。以上为公开文档与当前源码的功能对照，未进行两款客户端的性能实测。

GpuiSVN 一次只显示一个修订的图片，不做两个版本并排比对，也不计算像素差异。需要并排查看时交给配置的外部比对工具，两个修订按原始字节导出给它。本地暂存基于应用保存的补丁与未纳管文件快照，不与 SVN 原生 Shelf 互通，也不提供 Cornerstone 式的多版本 Checkpoint 管理。

Switch 与 Merge 已提供应用内界面；删除分支／标签和 svn:mergeinfo 可视化仍需命令行或其他客户端。

## 安装

从 [GitHub Releases](https://github.com/sn01r/GpuiSVN/releases) 下载最新版本。

| 平台 | 文件 |
| --- | --- |
| macOS（Apple Silicon） | `GpuiSVN_<version>_aarch64.dmg` |
| macOS（Intel） | `GpuiSVN_<version>_x64.dmg` |
| Windows x64 | `GpuiSVN_<version>_x64-setup.exe`（当前用户安装器）或 `.zip`（便携版，解压后运行） |
| Linux x64 | `GpuiSVN_<version>_amd64.deb` 或 `.tar.gz` |

macOS 版本未签名。将 GpuiSVN 拖入「应用程序」后，首次打开若被阻止，请进入「系统设置 → 隐私与安全性 → 仍要打开」并确认。公司管理的 Mac 可能需要 IT 放行。

Windows 安装器同样未签名，首次运行会被 SmartScreen 拦截，需展开「更多信息」后选择「仍要运行」。安装器只为当前用户安装到 `%LOCALAPPDATA%\Programs\GpuiSVN`，不需要管理员权限。

GpuiSVN 不内置 SVN，请先安装 SVN CLI，例如 macOS 的 `brew install subversion`、Debian/Ubuntu 的 `apt install subversion`，或 Windows 的 SlikSVN。Linux 安装包依赖发行版提供的 `subversion`。在「设置 → SVN 可执行文件」可查看检测到的路径，或指定自定义程序。

只有「迁移到 Git」还需要本机 `git` 命令；应用只在迁移时探测它是否存在，同样不内置。

## 快速开始

1. 打开 GpuiSVN，添加本地副本打开已有工作副本，或检出远程副本。
2. 在工作区按变更、未跟踪、冲突、缺失筛选文件，或用搜索框定位路径。
3. 选择文件查看差异，然后到 Commit 页勾选文件并提交。
4. 提交前先检查待更新版本并执行 Update，优先解决冲突。

完整操作见 [快速使用](QUICKSTART.zh-CN.md) 与 [用户手册](docs/user-guide.zh-CN.md)。

## 本地开发

要求：

- 最新稳定版 Rust
- SVN CLI 1.10 或更高版本
- Git 命令行（仅「迁移到 Git」功能与其测试需要）
- Linux 需安装 `.github/workflows/ci.yml` 中列出的 X11／Wayland、Vulkan 与字体开发包

```bash
cargo run --manifest-path gpui-app/Cargo.toml
cargo build --release --manifest-path gpui-app/Cargo.toml
```

提交改动前运行：

```bash
cargo fmt --manifest-path crates/svn-core/Cargo.toml -- --check
cargo fmt --manifest-path gpui-app/Cargo.toml -- --check
cargo test --manifest-path crates/svn-core/Cargo.toml
cargo test --manifest-path gpui-app/Cargo.toml
```

集成测试需要 `svn` 与 `svnadmin` 可用才会实际执行 SVN 操作，迁移回归还需要本机 `git`；缺少对应工具的用例会直接跳过，因此测试全绿并不等于这些路径已被覆盖。

构建与打包桌面应用使用 cargo 和 `scripts/` 下的脚本，无需 Node.js 工具链。

详细环境配置和常见问题见 [SETUP.md](SETUP.zh-CN.md)，贡献约定见 [CONTRIBUTING.md](CONTRIBUTING.zh-CN.md)，发布步骤见 [发布流程](docs/releasing.zh-CN.md)。

## 项目结构

```text
gpui-app/src/           原生 GPUI 客户端（发布版本）
  app.rs                应用状态、操作与布局
  migrate.rs            迁移到 Git：命令行入口、向导状态与校验
  views/                工作区、提交、日志、属性、暂存、追溯、设置、
                        检出与更新、迁移向导页面
crates/svn-core/
  src/svn/              与界面框架无关的 SVN CLI 核心：进程执行、
                        参数构造、结果解析、状态、属性与冲突
  src/git/              Git 可执行文件探测与 fast-import 管道
  src/migrate/          迁移规划、导入流、断点进度与报告
scripts/                打包脚本（macOS DMG、Linux deb/tar.gz、Windows setup.exe/zip）
.github/workflows/      Rust CI 与发布流水线
```

## 设计原则

- **可预测**：界面操作尽量对应明确的 SVN 命令。
- **先审阅后变更**：默认先展示状态和差异，再执行提交或还原。
- **安全参数边界**：文件目标使用 `--` 与命令选项隔离。
- **清晰反馈**：错误保留 SVN 原始上下文，便于诊断。

## 致谢

GpuiSVN 基于 [StoneSVN](https://github.com/firzen/StoneSVN)（firzen 维护的 Tauri + Rust + Vue SVN 客户端）的 v1.3.1 版本 fork，再改为 Rust/GPUI 原生实现。fork 之前各版本的发行说明由上游维护，见 [StoneSVN Releases](https://github.com/firzen/StoneSVN/releases)。感谢 StoneSVN 的作者与贡献者打下的基础。StoneSVN 本身派生自 [OrcaSVN](https://github.com/wustites/OrcaSVN)，其版权声明保留在 [LICENSE](LICENSE) 中。

## 许可证

[MIT](LICENSE)
