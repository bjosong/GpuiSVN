# macOS 构建与分发

[English](macos-distribution.md) | 简体中文

`scripts/package-gpui-macos.sh` 直接构建原生 GPUI 应用包，不依赖 Node 或 npm。未设置 `APPLE_SIGNING_IDENTITY` 时产物不带签名；生成 DMG 不需要苹果开发者账号或证书。两种情况都不提供经过苹果认证的开发者身份，安装包也未经过苹果公证，首次运行仍可能被 Gatekeeper 阻止。

## 安装与首次打开

1. 从项目 GitHub Releases 下载对应架构的 DMG：Intel 选择 `x64`，Apple Silicon 选择 `aarch64`。
2. 打开 DMG，将 GpuiSVN 拖入「应用程序」。
   窗口里另有 `Install Guide.html`，是面向未签名包的首次打开指引，可用顶部按钮在中英文之间切换，说明「隐私与安全性 → 仍要打开」的操作路径。只有先尝试打开应用并被系统阻止后，相应按钮才可能出现。
3. 尝试打开 GpuiSVN。如果系统阻止打开，确认安装包来自可信来源后，进入「系统设置 → 隐私与安全性」，点击「仍要打开」，再确认「打开」。系统会保存该应用的例外；更新版本后可能需要再次确认。
4. 安装本机 SVN CLI，并运行 `svn --version --quiet` 确认可用。使用 Homebrew 的用户可以运行 `brew install subversion`。GpuiSVN 会自动探测，也可以在设置中选择 SVN 可执行文件。

公司统一管理的 Mac 可能无法自行添加例外，需要 IT 管理员放行。无需关闭整个系统的 Gatekeeper。若提示应用已损坏，应重新下载并检查签名，不应直接视为普通的开发者身份提示。

## 本地构建

只需要 Rust 和 Xcode Command Line Tools。在 macOS 的项目根目录执行：

```bash
bash scripts/package-gpui-macos.sh
bash scripts/package-gpui-macos.sh --debug   # 使用 debug 配置的二进制
```

脚本按当前 Mac 架构构建，输出 `gpui-app/dist/GpuiSVN_<version>_<arch>.dmg` 以及解包后的 `gpui-app/dist/GpuiSVN.app`。应用包使用脚本生成的 `Info.plist` 和 `gpui-app/assets/icons/icon.icns`。

存在 `scripts/macos/background.tiff` 时（可用 `DMG_BACKGROUND` 覆盖路径），脚本先在暂存目录里放入应用包、`Applications` 软链接，以及由 `scripts/macos/dmg-guide.html` 渲染出的 `Install Guide.html`（`{{APP_NAME}}` 和 `{{VOLUME}}` 会被替换成卷标名），生成可读写镜像后再通过 Finder AppleScript 美化：窗口尺寸对齐图片、背景图取自 `.background/background.tiff`，三个条目分别摆到图里预留的标签底板上。背景图缺失、`osascript` 不可用、`GpuiSVN` 挂载点已被其他卷占用，或美化步骤失败时，脚本打印告警并回退到原来的 `hdiutil create` 简单布局，打包不会中断。中间产物放在 `gpui-app/target/dmg-work/`，背景图会让 DMG 增大约 2.5 MB。

未设置 `APPLE_SIGNING_IDENTITY` 时，脚本会输出 `unsigned build` 并跳过签名。需要在本地为发布版本签名时：

```bash
APPLE_SIGNING_IDENTITY="Developer ID Application: ..." bash scripts/package-gpui-macos.sh
```

可检查签名结果；未签名构建执行第一条命令会失败，属于预期行为：

```bash
codesign --verify --deep --strict --verbose=2 gpui-app/dist/GpuiSVN.app
codesign -dv --verbose=4 gpui-app/dist/GpuiSVN.app
```

签名验证成功不代表通过苹果公证或 Gatekeeper 信任检查；本机生成的应用也不能替代从浏览器下载后的首次安装测试。

## GitHub 发布

`.github/workflows/release.yml` 在对应的 macOS 运行器上调用 `scripts/package-gpui-macos.sh` 构建 Apple Silicon 与 Intel DMG。工作流未设置 `APPLE_SIGNING_IDENTITY`，因此已发布的 macOS 产物不带签名；在声明签名或公证之前需要先配置该身份。

发布版本号以 `gpui-app/Cargo.toml` 为准，打 tag 前需与 `crates/svn-core/Cargo.toml` 一起升级。在 `docs/releases/vX.Y.Z.md` 添加发布说明，并遵循[发布流程](releasing.zh-CN.md)；所有平台构建成功后才能发布。

参考：[苹果首次打开说明](https://support.apple.com/zh-cn/102445)。
