# 发布 GpuiSVN

发布流水线只发布原生 **GPUI** 客户端。

## 1. 准备版本

1. 从干净的 `main` 开始，确认当前版本。
2. 编写 `docs/releases/vX.Y.Z.md` 与对应的简体中文译文 `docs/releases/vX.Y.Z.zh-CN.md`。
3. 将 `gpui-app/Cargo.toml` 与 `crates/svn-core/Cargo.toml` 的版本号都改为 `X.Y.Z`。
4. 把 `README.md` 与 `README.cn.md` 里的「当前正式版本」行指向新的发布说明。
5. 检查改动并运行本地校验：

   ```sh
   cargo fmt --manifest-path crates/svn-core/Cargo.toml -- --check
   cargo fmt --manifest-path gpui-app/Cargo.toml -- --check
   cargo test --manifest-path crates/svn-core/Cargo.toml
   cargo test --manifest-path gpui-app/Cargo.toml
   ```

   需要本机存在 `svn` 与 `svnadmin`，迁移相关用例还需要 `git`，否则这些集成测试会被跳过。

6. 提交并推送到 `main`。

## 2. 构建草稿

```sh
gh workflow run release.yml --repo bjosong/GpuiSVN --ref main -f tag=vX.Y.Z
```

`release.yml` 会：

- 校验 `gpui-app/Cargo.toml` 版本与 tag 一致；
- 在 Ubuntu 上运行格式检查与测试；
- 打包四类产物：
  - `GpuiSVN_<version>_aarch64.dmg`（Apple Silicon）
  - `GpuiSVN_<version>_x64.dmg`（Intel）
  - `GpuiSVN_<version>_amd64.deb` 与 `.tar.gz`（Linux）
  - `GpuiSVN_<version>_x64.zip` 与 `GpuiSVN_<version>_x64-setup.exe`（Windows）
- 创建 **草稿** Release，发布 Latest 需要人工确认。

## 3. 验证并发布

```sh
gh run watch <RUN_ID> --repo bjosong/GpuiSVN --exit-status
gh release view vX.Y.Z --repo bjosong/GpuiSVN
```

本地下载并启动每个产物后再发布：

```sh
gh release edit vX.Y.Z --repo bjosong/GpuiSVN --draft=false --latest
```

- macOS 产物当前**未签名**，直到配置 `APPLE_SIGNING_IDENTITY` 与证书为止；不要声称已签名或已公证。
- Windows 提供便携 zip 与 `scripts/windows/GpuiSVN.iss` 生成的 Inno Setup 安装器；安装器按当前用户装到 `%LOCALAPPDATA%\Programs\GpuiSVN`，不需要管理员权限。安装器未签名，签名启用前 SmartScreen 会给出警告。
- Linux 提供 deb 与便携 tar.gz。
- 签名启用前，macOS 用户需要按 Gatekeeper 提示手动放行（右键应用选择**打开**）。
