# 开发环境

[English](SETUP.md) | 简体中文

## 前置依赖

- 最新稳定版 Rust 工具链，包含 `cargo` 与 `rustfmt`
- SVN CLI 1.10 或更高版本；集成测试还需要 `svnadmin`
- Linux：X11／Wayland、Vulkan 与字体开发包，见 `.github/workflows/ci.yml` 的 Install Linux dependencies 步骤
- Windows：Visual Studio C++ 生成工具（MSVC 工具链）
- macOS：Xcode Command Line Tools

```bash
rustc --version
cargo --version
svn --version --quiet
svnadmin --version --quiet
```

## 启动应用

```bash
cargo run --manifest-path gpui-app/Cargo.toml
```

需要在启动时直接打开工作副本，可在 `--` 后传入路径：

```bash
cargo run --manifest-path gpui-app/Cargo.toml -- /path/to/working-copy
```

## 验证改动

```bash
cargo fmt --manifest-path crates/svn-core/Cargo.toml -- --check
cargo fmt --manifest-path gpui-app/Cargo.toml -- --check
cargo test --manifest-path crates/svn-core/Cargo.toml
cargo test --manifest-path gpui-app/Cargo.toml
```

集成测试需要 `svn` 与 `svnadmin` 可用，才会实际执行 SVN 操作。CI 在 Linux、macOS 和 Windows 上运行同一组检查。

## 打包构建

```bash
bash scripts/package-gpui-macos.sh      # gpui-app/dist/*.dmg
bash scripts/package-gpui-linux.sh      # gpui-app/dist/*.deb 与 *.tar.gz
pwsh scripts/package-gpui-windows.ps1   # gpui-app/dist/*.zip 与 *-setup.exe（需 Inno Setup 6）
```

[发布流程](docs/releasing.zh-CN.md)使用这些脚本构建产物并创建 GitHub 草稿 Release。

## 排查问题

### 找不到 SVN

GpuiSVN 不内置 SVN。启动时优先验证「设置」中配置的可执行文件；留空时探测 PATH 和以下常见位置：

- Windows：SlikSVN、TortoiseSVN、VisualSVN、CollabNet 的标准安装目录，以及 Chocolatey、Scoop 和用户安装目录。
- macOS：Homebrew（`/opt/homebrew/bin/svn`、`/usr/local/bin/svn`）、MacPorts（`/opt/local/bin/svn`）及系统目录。
- Linux：`/usr/bin/svn`、`/usr/local/bin/svn`、`/bin/svn`、`/snap/bin/svn`、`/opt/subversion/bin/svn` 和 `~/.local/bin/svn`。

探测失败时显示 SVN 配置窗口。先安装 SVN CLI，再填写完整的可执行文件路径或重新探测；选择安装目录、工作区目录均无效。之后也可在「设置 → SVN 可执行文件」中修改。

### Windows 编译失败

确认 Rust 使用 MSVC 工具链，并安装 Visual Studio 的“使用 C++ 的桌面开发”工作负载。

### Linux 无法打开窗口

请先安装前置依赖中列出的 X11／Wayland、Vulkan 与字体开发包，缺少这些库时窗口无法启动。
