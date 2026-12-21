# macOS 构建与分发

[English](macos-distribution.md) | 简体中文

`scripts/package-gpui-macos.sh` 直接构建原生 GPUI 应用包，不依赖 Node 或 npm。未设置 `APPLE_SIGNING_IDENTITY` 时产物不带签名；生成 DMG 不需要苹果开发者账号或证书。两种情况都不提供经过苹果认证的开发者身份，安装包也未经过苹果公证，首次运行仍可能被 Gatekeeper 阻止。

## 安装与首次打开

1. 从项目 GitHub Releases 下载对应架构的 DMG：Intel 选择 `x64`，Apple Silicon 选择 `aarch64`。
2. 打开 DMG，将 GpuiSVN 拖入「应用程序」。
   窗口里另有 `Install Guide.html`，是面向未签名包的首次打开指引，可用顶部按钮在中英文之间切换，说明「隐私与安全性 → 仍要打开」的操作路径。只有先尝试打开应用并被系统阻止后，相应按钮才可能出现。
3. 尝试打开 GpuiSVN。如果系统阻止打开，确认安装包来自可信来源后，进入「系统设置 → 隐私与安全性」，点击「仍要打开」，再确认「打开」。系统按代码身份保存例外：签名绑 cdhash 的未签名/ad-hoc 包每换一个版本都要重新确认一次，改用固定签名身份后同一台机器上的授权与已授予的权限不再随版本重置，详见[没有开发者证书也要固定签名](#没有开发者证书也要固定签名)。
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

## 没有开发者证书也要固定签名

未签名的构建只有 linker 打的 ad-hoc 签名，它的 designated requirement 绑的是本次二进制的 cdhash，因此每一次重新打包在系统眼里都是「另一个应用」：已授予的权限、钥匙串例外、Gatekeeper 判定都会作废。这跟重签名无关，是 ad-hoc 的机制，改参数绕不过去。

手上没有开发者证书时，可以用一枚长期有效的自签身份代替。首次执行（会生成私钥、导入登录钥匙串并设为代码签名根证书）：

```bash
bash scripts/macos/create-signing-identity.sh
```

脚本把密钥材料放在仓库外的 `~/Library/Application Support/gpuisvn-signing/`，**永远不要提交这个目录**。之后签名构建：

```bash
APPLE_SIGNING_IDENTITY="GpuiSVN Code Signing" bash scripts/package-gpui-macos.sh
```

带上 `APPLE_SIGNING_IDENTITY` 后，脚本额外传 `--identifier com.gpuisvn.desktop`，codesign 于是按证书生成 DR，形如 `identifier "com.gpuisvn.desktop" and certificate root = H"…"`，并在签名后自动执行 `codesign --verify`；DR 不一致或签名损坏时打包直接失败。实测换版本号重打，cdhash 改变而 DR 保持不变，签名也完整保留在 DMG 内。

自签只解决身份稳定，不解决苹果信任：产物不能公证，别人首次下载仍要走「隐私与安全性 → 仍要打开」。要彻底免提示只能上付费的 Developer ID + 公证，届时把 `CODESIGN_TIMESTAMP=on` 打开——苹果要求公证签名带安全时间戳，而该域名在部分网络下不可达，所以脚本默认 `--timestamp=none`。

可检查签名结果；未签名构建执行第一条命令会失败，属于预期行为：

```bash
codesign --verify --deep --strict --verbose=2 gpui-app/dist/GpuiSVN.app
codesign -dv --verbose=4 gpui-app/dist/GpuiSVN.app
```

签名验证成功不代表通过苹果公证或 Gatekeeper 信任检查；本机生成的应用也不能替代从浏览器下载后的首次安装测试。

## GitHub 发布

`.github/workflows/release.yml` 在对应的 macOS 运行器上调用 `scripts/package-gpui-macos.sh` 构建 Apple Silicon 与 Intel DMG。`package` 作业在 `runner.os == 'macOS'` 且配置了 `MACOS_SIGNING_P12` 时，会把证书导入一次性钥匙串并导出 `APPLE_SIGNING_IDENTITY`（取自仓库变量 `APPLE_SIGNING_IDENTITY`），随后由打包脚本完成签名；三项配置缺失时该步骤跳过，产物回到未签名状态。已发布的历史版本产物均未签名，在声明签名或公证之前需要先配置这些身份。

GitHub 侧需要准备：

| 名称 | 类型 | 取值 |
| --- | --- | --- |
| `MACOS_SIGNING_P12` | Secret | `base64 -i "$HOME/Library/Application Support/gpuisvn-signing/GpuiSVN Code Signing.p12" \| tr -d '\n'` |
| `MACOS_SIGNING_P12_PASSWORD` | Secret | 同目录 `.p12-password` 文件内容 |
| `APPLE_SIGNING_IDENTITY` | Variable | `GpuiSVN Code Signing` |

Secret 需要仓库的 Actions 写权限，CLI 拿不到时就在 Settings → Secrets and variables → Actions 页面手工添加。

发布版本号以 `gpui-app/Cargo.toml` 为准，打 tag 前需与 `crates/svn-core/Cargo.toml` 一起升级。在 `docs/releases/vX.Y.Z.md` 添加发布说明，并遵循[发布流程](releasing.zh-CN.md)；所有平台构建成功后才能发布。

参考：[苹果首次打开说明](https://support.apple.com/zh-cn/102445)。
