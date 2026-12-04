# GpuiSVN

[公式サイト](https://stonesvn.github.io)

[English](README.md) | [简体中文](README.cn.md) | [繁體中文](README.zh-TW.md) | 日本語 | [한국어](README.ko.md)

GpuiSVN は、MIT ライセンスで公開されている Windows、macOS、Linux 向けのオープンソース SVN デスクトップクライアントです。「変更を確認 → 差分を確認 → コミット対象を選択」という流れで日常作業をまとめ、複数の作業コピーを同じウィンドウで切り替えられます。

Rust と GPUI でネイティブに構築され、ローカルの SVN CLI を呼び出します。SVN 連携はフレームワーク非依存の `crates/svn-core` に集約され、SVN の集中型バージョン管理モデルを維持します。

[インストーラーをダウンロード](https://github.com/bjosong/GpuiSVN/releases) · [クイックスタート](QUICKSTART.md)

![GpuiSVN アプリケーション画面](docs/images/screenshots/ja-workspace-light.png)

画面は架空のプロジェクト、パス、差分を使用しており、実際のリポジトリや個人情報は含まれていません。[ダークテーマ](docs/images/screenshots/ja-workspace-dark.png)。

現在の安定版は **1.3.1** です。[リリースノート](docs/releases/v1.3.1.md)をご覧ください。

## 主な機能

- **ネイティブでクロスプラットフォーム：** Windows、macOS、Linux で同じ Rust/GPUI アプリケーションを使用。MIT ライセンスのソース、ライト／ダークテーマ、簡体字中国語と英語のインターフェースに対応します。
- **複数の作業コピー：** サイドバーに開いた作業コピーを保持し、いつでも切り替えられます。
- **変更の確認：** 変更済み、バージョン管理外、競合、欠落で絞り込み、パス検索も利用できます。ファイルを選ぶとテキスト差分を表示します。
- **コミット対象の選択：** Commit ページでファイルごとにチェックし、全選択・解除してメッセージ付きでコミットします。
- **チェックアウトと更新：** リポジトリ URL とローカルフォルダーを指定してチェックアウトします。更新前に受信リビジョンを確認し、更新後は変更されたファイルを確認できます。
- **競合の解決：** テキスト、プロパティ、ツリー競合を確認します。テキスト競合はブロック単位でマージするか、ファイル全体でローカル／リポジトリ側を選ぶか、アプリ内でマージ結果を編集できます。
- **ローカル一時保存：** 変更したファイルをパッチとして保存するか、バージョン管理外のファイルをスナップショットし、後で復元または削除できます。
- **プロパティと blame：** プロジェクトツリーを検索し、リビジョン、ステータス、サイズ、リンク先を確認して SVN プロパティを追加・編集・削除できます。Blame ページは行ごとにリビジョン、作者、内容を表示します。
- **認証プロンプト：** アプリ内で SVN の認証情報を入力し、サーバーごとに旧 TLS と証明書の例外を記憶します。

## Cornerstone との比較

GpuiSVN は作業コピーの確認、選択コミット、未完了の変更の保存を中心とした日常作業に向いています。ブランチのマージや画像の差分比較には他の SVN ツールが必要です。

| 機能 | GpuiSVN の現状 | Cornerstone 4 の公式説明 |
| --- | --- | --- |
| プラットフォーム | Windows、macOS、Linux | macOS |
| 作業コピーとコミット | ワークスペースのサイドバー、ステータス絞り込み、ファイル単位の選択 | 作業コピーのブラウズ、コミット時の差分確認 |
| テキストと画像 | テキスト差分のみ | テキストと画像の比較 |
| 履歴 | 変更パス付きのコミットログ、行単位の blame | Log、Timeline、行単位の注釈 |
| 未完了の変更の保存 | ファイル単位のパッチ保存とバージョン管理外スナップショット | Shelving、Checkpointing |
| ブランチのマージ | Merge UI は未提供 | 複数のマージ戦略と変更プレビュー |

出典：[Cornerstone の機能紹介](https://cornerstone.assembla.com/)と [Shelving／Checkpointing ガイド](https://cornerstone.assembla.com/cornerstone/helpbook/pages/working/shelving.html)、確認日は 2026-10-17 です。公開ドキュメントと現在の GpuiSVN ソースの比較であり、両クライアントの性能測定ではありません。

GpuiSVN は画像のリビジョン比較を提供しません。ローカル一時保存はアプリ内にパッチとバージョン管理外の内容を保持するもので、SVN ネイティブの Shelf とは相互運用せず、Cornerstone のようなバージョン付きチェックポイントも提供しません。

Switch と汎用の Merge は引き続き他の SVN クライアントまたはコマンドラインで行い、GpuiSVN で再読み込みしてください。

## インストール

[GitHub Releases](https://github.com/bjosong/GpuiSVN/releases) から最新版をダウンロードします。

| プラットフォーム | ファイル |
| --- | --- |
| macOS（Apple Silicon） | `GpuiSVN_<version>_aarch64.dmg` |
| macOS（Intel） | `GpuiSVN_<version>_x64.dmg` |
| Windows x64 | `GpuiSVN_<version>_x64.zip`（ポータブル版、展開して実行） |
| Linux x64 | `GpuiSVN_<version>_amd64.deb` または `.tar.gz` |

macOS 版は署名されていません。GpuiSVN を「アプリケーション」に移動し、初回起動がブロックされた場合は「システム設定 → プライバシーとセキュリティ → このまま開く」で許可してください。管理対象の Mac では IT 管理者の許可が必要な場合があります。

GpuiSVN は SVN を同梱していません。先に SVN CLI をインストールしてください（例：macOS の `brew install subversion`、Debian/Ubuntu の `apt install subversion`、Windows の SlikSVN）。Linux パッケージはディストリビューションの `subversion` に依存します。Settings → SVN executable で検出されたパスを確認でき、独自の実行ファイルも指定できます。

## クイックスタート

1. GpuiSVN を開き、ローカル作業コピーを追加するか、リポジトリをチェックアウトします。
2. ワークスペースで変更済み、バージョン管理外、競合、欠落により絞り込み、検索欄でパスを探します。
3. ファイルを選択して差分を確認し、Commit ページでファイルにチェックを入れてコミットします。
4. コミット前に受信リビジョンを確認して Update を実行し、競合を先に解決します。

詳しい操作方法は [QUICKSTART.md](QUICKSTART.md) を参照してください。

## プロパティと blame

Properties ページではプロジェクトツリーと再帰検索を利用できます。ファイルやディレクトリを選ぶとリビジョン、ステータス、サイズ、リンク先が表示され、SVN プロパティの追加・編集・削除ができます。プロパティの変更はローカルに保持され、別途コミットが必要です。

「Blame」ページでは作業コピー内の相対パス（例：`src/main.rs`）を入力すると、行ごとにリビジョン、作者、内容を表示します。

![架空のデータを使用したプロパティ画面](docs/images/screenshots/ja-properties.png)

同じ架空データのプロパティ画面です。[ダークテーマ](docs/images/screenshots/ja-properties-dark.png)。

## ローカル開発

必要な環境：

- 最新の安定版 Rust ツールチェーン
- SVN CLI 1.10 以降
- Linux では `.github/workflows/ci.yml` に記載された X11／Wayland、Vulkan、フォントの開発パッケージ

```bash
cargo run --manifest-path gpui-app/Cargo.toml
cargo build --release --manifest-path gpui-app/Cargo.toml
```

変更を提出する前に、次のコマンドを実行してください。

```bash
cargo fmt --manifest-path crates/svn-core/Cargo.toml -- --check
cargo fmt --manifest-path gpui-app/Cargo.toml -- --check
cargo test --manifest-path crates/svn-core/Cargo.toml
cargo test --manifest-path gpui-app/Cargo.toml
```

統合テストで SVN を実際に実行するには、`svn` と `svnadmin` の両方が利用できる必要があります。

デスクトップアプリのビルドとパッケージングには cargo と `scripts/` のスクリプトを使用します。Node.js ツールチェーンは必要ありません。

環境設定とトラブルシューティングについては [SETUP.md](SETUP.md)、コントリビューションのガイドラインについては [CONTRIBUTING.md](CONTRIBUTING.md) を参照してください。

## プロジェクト構成

```text
gpui-app/src/           ネイティブ GPUI クライアント（リリース版）
  app.rs                アプリケーションの状態、操作、レイアウト
  views/                ワークスペース、コミット、ログ、プロパティ、一時保存、
                        blame、設定、チェックアウト、更新の各画面
crates/svn-core/
  src/svn/              フレームワーク非依存の SVN CLI コア：プロセス実行、
                        引数構築、結果解析、ステータス、プロパティ、競合
scripts/                パッケージング（macOS DMG、Linux deb/tar.gz、Windows zip）
.github/workflows/      Rust CI とリリースワークフロー
```

## 設計原則

- **予測可能：** UI 操作は、可能な限り明確な SVN コマンドに対応します。
- **変更前に確認：** コミットや取り消しの前に、ステータスと差分を表示します。
- **安全な引数境界：** `--` を使用して、ファイル対象とコマンドオプションを分離します。
- **明確なフィードバック：** 診断しやすいよう、エラーには元の SVN コンテキストを保持します。

## ライセンス

[MIT](LICENSE)
