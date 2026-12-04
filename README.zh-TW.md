# GpuiSVN

[官方網站](https://stonesvn.github.io)

[English](README.md) | [简体中文](README.cn.md) | 繁體中文 | [日本語](README.ja.md) | [한국어](README.ko.md)

GpuiSVN 是一款採用 MIT 授權的開源 SVN 桌面用戶端，支援 Windows、macOS 和 Linux。圍繞「檢視變更 → 審閱差異 → 選擇提交」組織日常工作，多個工作副本可在同一視窗切換。

以 Rust 與 GPUI 原生打造，呼叫本機 SVN CLI，SVN 整合邏輯位於與介面框架無關的 `crates/svn-core`，保留 SVN 的集中式版本控制模式。

[下載安裝程式](https://github.com/bjosong/GpuiSVN/releases) · [快速開始](QUICKSTART.md)

![GpuiSVN 軟體介面](docs/images/screenshots/zh-TW-workspace-light.png)

截圖使用虛構的專案、路徑與差異資料，不含真實儲存庫或個人資訊。[深色主題](docs/images/screenshots/zh-TW-workspace-dark.png)。

目前正式版本為 **1.3.1**，更新內容見[發布說明](docs/releases/v1.3.1.md)。

## 核心功能

- **原生跨平台**：同一套 Rust/GPUI 應用執行於 Windows、macOS 和 Linux，原始碼採用 MIT 授權；提供淺色／深色主題與簡體中文、英文介面。
- **多工作副本**：側欄保留已開啟的工作副本，可隨時切換。
- **集中檢視變更**：依變更、未納入版本控制、衝突或遺失狀態篩選，支援路徑搜尋；選取檔案即可檢視文字差異。
- **選擇提交**：在 Commit 頁逐一勾選檔案、全選或清空，填寫提交說明後提交。
- **簽出與更新**：依儲存庫位址與本機資料夾簽出；更新前檢查待更新版本，更新後檢視變更檔案。
- **衝突處理**：檢視文字、屬性與樹狀衝突；文字衝突可逐塊合併、整檔取本機或儲存庫版本，或在應用程式內編輯合併結果。
- **本機貯藏**：將修改檔案儲存為補丁，或快照未納入版本控制的檔案，之後再還原或刪除。
- **屬性與追溯**：在專案樹中搜尋檔案，檢視版本、狀態、大小與連結目標，新增、修改或刪除 SVN 屬性；追溯頁逐行顯示版本、作者與內容。
- **驗證提示**：在應用程式內輸入 SVN 認證，並依伺服器記住舊版 TLS 與憑證例外。

## 與 Cornerstone 的功能對照

GpuiSVN 適合以工作副本審閱、選擇提交和臨時保存修改為主的日常工作。涉及分支合併或圖片差異比較時，需要搭配其他 SVN 工具。

| 能力 | GpuiSVN 目前實作 | Cornerstone 4 官方說明 |
| --- | --- | --- |
| 平台 | Windows、macOS、Linux | macOS |
| 工作副本與提交 | 工作區側欄、狀態篩選、按檔案選擇提交 | 工作副本瀏覽、提交時審閱差異 |
| 文字與圖片 | 僅文字差異 | 文字與圖片差異比較 |
| 歷史 | 提交日誌與變更路徑、逐行追溯 | Log、Timeline、逐行 Annotations |
| 臨時保存修改 | 整檔補丁貯藏與未納管檔案快照 | Shelving、Checkpointing |
| 分支合併 | 尚無 Merge 介面 | 多種合併策略與變更預覽 |

對照依據：[Cornerstone 官方功能介紹](https://cornerstone.assembla.com/)與 [Shelving／Checkpointing 指南](https://cornerstone.assembla.com/cornerstone/helpbook/pages/working/shelving.html)，核對日期為 2026-10-17。以上為公開文件與目前原始碼的功能對照，未進行兩款用戶端的效能實測。

GpuiSVN 不提供圖片版本差異比較。本機貯藏是應用程式保存的補丁與未納管檔案快照，不與 SVN 原生 Shelf 互通，也不提供 Cornerstone 式的多版本 Checkpoint 管理。

Switch 與一般 Merge 仍需使用其他 SVN 用戶端或命令列，再回到 GpuiSVN 重新整理。

## 安裝

從 [GitHub Releases](https://github.com/bjosong/GpuiSVN/releases) 下載最新版本。

| 平台 | 檔案 |
| --- | --- |
| macOS（Apple Silicon） | `GpuiSVN_<version>_aarch64.dmg` |
| macOS（Intel） | `GpuiSVN_<version>_x64.dmg` |
| Windows x64 | `GpuiSVN_<version>_x64.zip`（可攜版，解壓後執行） |
| Linux x64 | `GpuiSVN_<version>_amd64.deb` 或 `.tar.gz` |

macOS 版本未簽署。將 GpuiSVN 拖入「應用程式」後，首次開啟若遭阻擋，請前往「系統設定 → 隱私權與安全性 → 強制打開」並確認。公司管理的 Mac 可能需要 IT 核准。

GpuiSVN 不內建 SVN，請先安裝 SVN CLI，例如 macOS 的 `brew install subversion`、Debian/Ubuntu 的 `apt install subversion`，或 Windows 的 SlikSVN。Linux 套件相依於發行版提供的 `subversion`。在 Settings → SVN executable 可檢視偵測到的路徑，或指定自訂程式。

## 快速開始

1. 開啟 GpuiSVN，新增本機副本開啟既有工作副本，或簽出遠端副本。
2. 在工作區依變更、未納入版本控制、衝突或遺失狀態篩選檔案，或以搜尋框定位路徑。
3. 選取檔案檢視差異，再到 Commit 頁勾選檔案並提交。
4. 提交前先檢查待更新版本並執行 Update，優先解決衝突。

更多操作說明請參閱 [QUICKSTART.md](QUICKSTART.md)。

## 屬性與追溯

Properties 頁提供專案檔案樹與遞迴搜尋。選取檔案或目錄後可檢視版本、狀態、大小與連結目標，並新增、修改或刪除 SVN 屬性。屬性修改保存在本機，需另行提交。

Blame 頁輸入工作副本內的相對路徑（例如 `src/main.rs`），依行顯示版本、作者與內容。

![GpuiSVN 屬性頁](docs/images/screenshots/zh-TW-properties.png)

同一組虛構資料的屬性頁。[深色主題](docs/images/screenshots/zh-TW-properties-dark.png)。

## 本機開發

需求：

- 最新穩定版 Rust 工具鏈
- SVN CLI 1.10 或更新版本
- Linux 需安裝 `.github/workflows/ci.yml` 列出的 X11／Wayland、Vulkan 與字型開發套件

```bash
cargo run --manifest-path gpui-app/Cargo.toml
cargo build --release --manifest-path gpui-app/Cargo.toml
```

提交變更前請執行：

```bash
cargo fmt --manifest-path crates/svn-core/Cargo.toml -- --check
cargo fmt --manifest-path gpui-app/Cargo.toml -- --check
cargo test --manifest-path crates/svn-core/Cargo.toml
cargo test --manifest-path gpui-app/Cargo.toml
```

整合測試需要 `svn` 與 `svnadmin` 可用，才會實際執行 SVN 操作。

建置與封裝桌面應用使用 cargo 與 `scripts/` 下的腳本，無需 Node.js 工具鏈。

環境設定與疑難排解請參閱 [SETUP.md](SETUP.md)，貢獻規範請參閱 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 專案結構

```text
gpui-app/src/           原生 GPUI 用戶端（發布版本）
  app.rs                應用程式狀態、操作與版面
  views/                工作區、提交、日誌、屬性、貯藏、追溯、設定、
                        簽出與更新頁面
crates/svn-core/
  src/svn/              與介面框架無關的 SVN CLI 核心：程序執行、
                        參數建構、結果解析、狀態、屬性與衝突
scripts/                封裝腳本（macOS DMG、Linux deb/tar.gz、Windows zip）
.github/workflows/      Rust CI 與發布流程
```

## 設計原則

- **可預期：** 介面操作盡可能對應明確的 SVN 命令。
- **變更前先檢視：** 預設先顯示狀態和差異，再提交或還原變更。
- **安全的參數邊界：** 使用 `--` 將檔案目標與命令選項分隔。
- **清楚的回饋：** 錯誤訊息保留原始 SVN 上下文，便於診斷。

## 授權條款

[MIT](LICENSE)
