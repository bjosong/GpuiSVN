# 发布 GpuiSVN

发布流水线只发布原生 **GPUI** 客户端。

## 1. 准备版本

1. 从干净的 `main` 开始，确认当前版本。
2. 编写 `docs/releases/vX.Y.Z.md` 与 `docs/releases/vX.Y.Z.website.json`
   （需要 `en`、`zh-CN`、`zh-TW`、`ja`、`ko` 五种语言）。
3. 将 `gpui-app/Cargo.toml` 与 `crates/svn-core/Cargo.toml` 的版本号都改为 `X.Y.Z`。

4. 检查改动并运行本地校验：

   ```sh
   cargo fmt --manifest-path crates/svn-core/Cargo.toml -- --check
   cargo fmt --manifest-path gpui-app/Cargo.toml -- --check
   cargo test --manifest-path crates/svn-core/Cargo.toml
   cargo test --manifest-path gpui-app/Cargo.toml
   ```

   需要本机存在 `svn` 与 `svnadmin`，否则集成测试会被跳过。

5. 提交并推送到 `main`。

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
  - `GpuiSVN_<version>_x64.zip`（Windows）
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
- Windows 目前是便携 zip，没有安装器。
- Linux 提供 deb 与便携 tar.gz。

## 4. 网站

`stonesvn/stonesvn.github.io` 会定时同步 Latest。网站仓库需要改为匹配新的
`GpuiSVN_*` 资产名；应用仓库无法直接修改网站仓库。签名启用前，macOS 用户需要
按 Gatekeeper 提示手动放行。
