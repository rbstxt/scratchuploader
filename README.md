<p align="center">
  <img src="assets/icon.svg" width="88" height="88" alt="ScratchUploder のアイコン">
</p>

<h1 align="center">ScratchUploder</h1>
<p align="center"><strong>Scratch の作品を、もっと手軽に。</strong></p>

ScratchUploder は、Scratch にログインして、共有・非共有・ゴミ箱の作品をファイルエクスプローラー感覚で整理し、一括 ZIP エクスポートや一括アップロードができる Rune 製デスクトップアプリです。macOS / Windows / Linux での動作を予定しています。

> これは Scratch 公式のクライアントではありません。Scratch / Scratch Team とは関係のない非公式ツールです。

## 主な機能

- **ログイン**: ユーザー名＋パスワード、またはセッションID（`scratchsessionsid`）の 2 方式。
- **複数アカウント**: アカウントを保存して切り替え。シークレット（セッションID）は OS の資格情報ストア（macOS キーチェーン / Windows 資格情報マネージャー / Linux Secret Service）に Rune の `credentials` 経由で保存します。
- **作品一覧**: 「すべて / 共有 / 非共有 / ゴミ箱」を切り替え。サムネイル・タイトル・バッジ・更新日時・ID をコンパクトなグリッドで表示します。
- **選択・検索・並び替え**: チェックボックスによる複数選択と「すべて選択」（⌘/Ctrl+A）、タイトル・ID の検索、更新日時 / タイトル / ID / 閲覧数での昇順・降順並び替え。
- **一括 ZIP エクスポート**: 選択した作品を `<ID>_<タイトル>.sb3` と `meta.json` にまとめて ZIP で書き出します。個別の `.sb3` ダウンロードにも対応。
- **一括アップロード**: ZIP または個別の `.sb3` をアップロード。ドラッグ＆ドロップ対応。エクスポートした ZIP の `meta.json` にある ID を見て「新規作成」か「既存を更新」を選べます。上書き前に対象一覧を確認でき、タイトル重複も警告します。
- **一括操作**: 共有 / 非共有 / ゴミ箱へ移動 / 復元 / 完全削除を確認ダイアログ付きで実行。
- **作品の詳細パネル**: サムネイル、説明、ID、作者、各種日時、統計、Scratch で開くリンク、タイトル編集。
- **オフラインキャッシュとバックアップ履歴**: 作品一覧・サムネイルをキャッシュしてオフラインでも閲覧可能。バックアップ履歴から再アップロードしたり、フォルダで表示したりできます。
- **表示設定**: 日本語 / English の UI 切り替え、ライト / ダーク / システム外観。
- **キーボードショートカット**: ⌘/Ctrl+F 検索、⌘/Ctrl+R 更新、⌘/Ctrl+O アップロード、⌘/Ctrl+E 選択を ZIP エクスポート、⌘/Ctrl+A すべて選択、⌫ ゴミ箱へ、Esc 選択解除。

## スクリーンショット

以下は CI 上でデモデータを使ってレンダリングした、Rune のヘッドレスシーンスナップショットです（実際のウィンドウのスクリーンショットではありません）。

| エクスプローラー（選択と詳細パネル） | エクスプローラー（一覧） |
| --- | --- |
| ![エクスプローラー（選択と詳細パネル）](docs/screenshots/selected.png) | ![エクスプローラー](docs/screenshots/explorer.png) |
| 一括アップロードと競合解決 | ダークテーマ |
| ![一括アップロードと競合解決](docs/screenshots/upload.png) | ![ダークテーマ](docs/screenshots/explorer-dark.png) |
| ログイン | 複数アカウント |
| ![ログイン](docs/screenshots/login.png) | ![複数アカウント](docs/screenshots/accounts.png) |

利用できるシーン（ライト）: `login`, `gate`, `explorer`, `selected`, `trash`, `confirm-delete`, `upload`, `upload-uploading`, `upload-done`, `accounts`, `history`, `settings`, `edit`, `offline`, `empty`, `search-empty`, `auth-error`, `toast`

ダークテーマのバリアント: `login-dark`, `explorer-dark`, `selected-dark`, `upload-dark`, `upload-done-dark`, `accounts-dark`

## アーキテクチャ

- **ルートクレート `scratchuploader`**: Rune 製の UI（`src/`）。状態管理、ビュー、アーカイブ処理、ローカルストアを含みます。
- **`crates/scapi`**: [kakeruzoku/scapi](https://github.com/kakeruzoku/scapi) の Rust ポート。認証、作品一覧、ダウンロード / アップロード / 新規作成、共有・非共有、ゴミ箱・復元・完全削除、メタデータ更新、サムネイル取得を担当します。HTTP は `reqwest` + `rustls` を使用し、`wiremock` によるリクエスト形状のテストを備えています。
- **非同期処理**: ネットワーク・ディスク I/O・資格情報ストア・アーカイブ生成はバックエンド側の tokio ランタイムで実行し、UI スレッドは `AppHandle::update` 経由のイベント更新だけを行います。
- **保存場所**: Rune の `dirs::AppDirs`（アプリ ID `com.scratchuploader.app`）配下のデータ / キャッシュ / 設定ディレクトリに JSON ファイルやサムネイルを保存します。
- **Rune の固定**: `rune` および `[patch.crates-io]` のエントリは Rune `dev` の特定リビジョン（`a87b9ea...`）に固定しています。

## セキュリティとデータの扱い

- パスワードはセッションIDを取得するために一度だけ使用し、**保存しません**。
- OS の資格情報ストアに保存するのはセッションIDのみです。
- アカウントのメタデータ（ユーザー名や ID など）、設定、作品キャッシュ、サムネイル、バックアップ履歴は、シークレットではない JSON / 画像ファイルとしてアプリのディレクトリに保存されます。
- Scratch API は非公式であり、仕様変更により動作しなくなる可能性があります。自己責任でご利用ください。

## ビルドと実行

### 必要なもの

- Rust 1.99+（edition 2024 に対応した stable ツールチェーン）
- Git（Rune を固定リビジョンの git 依存として取得するため）
- macOS / Windows / Linux それぞれで Rune が必要とする OS の依存パッケージ

Rune を git から取得するため、**初回ビルドは非常に重くなります**。

```sh
cargo run
```

`cargo run` でデスクトップアプリが起動します。

### ヘッドレススナップショット

ウィンドウを開かずに各シーンの PNG を生成できます。

```sh
cargo run -- --scene explorer --snap target/explorer.png
cargo run -- --scene login --snap target/login.png
cargo run -- --scene explorer --snap target/explorer-dark.png --theme dark
```

テーマは `--theme light` / `--theme dark` で切り替えられます。その他のシーンは「スクリーンショット」の一覧を参照してください。

### テストと CI

```sh
cargo test -p scapi
cargo test --workspace
```

CI で検証（GitHub Actions）: `.github/workflows/ci.yml` が Ubuntu 上で `scapi` クレートとワークスペース全体のテストを実行し、macOS / Windows 上で `cargo check --workspace --all-targets` を実行します。

Snapshots ジョブ（Ubuntu）では、全シーンを `--theme light --scale 2 --settle` で、ダークバリアントを `--theme dark --scale 2 --settle` でヘッドレスレンダリングし、`scratchuploader-snapshots` アーティファクトとして PNG をアップロードします。

## 既知の制限と注意

- **完全削除は best-effort**: Scratch の旧 Web エンドポイントを利用しているため、サーバー側のポリシー変更により失敗または無視されることがあります。
- **実アカウントでのテスト**: 実アカウントを使った認証付きの手動テストは未実施です。CI は `wiremock` によるリクエスト形状の検証、ユニットテスト、ヘッドレス描画までを対象としています。
- **トースト表示**: モーダル表示中にトーストが重なる場合があります（軽微な表示上の問題）。
- **ログインの制限**: ネットワーク環境によっては Scratch が captcha やログイン検証を要求することがあります。その場合はブラウザでログインして取得したセッションID でログインしてください。
- **非公式 API**: Scratch の API 変更により予告なく動作しなくなる可能性があります。

## ライセンスとクレジット

このプロジェクトは MIT ライセンスです。

- [scapi](https://github.com/kakeruzoku/scapi) — kakeruzoku 氏による MIT ライセンスの Scratch API クライアント（`crates/scapi` はその Rust ポートです）
- [Rune](https://github.com/anomalyco/rune) — Anomaly による MIT ライセンスの Rust 製 UI フレームワーク
- [Noto Sans JP](https://github.com/google/fonts/tree/main/ofl/notosansjp) — Google / Adobe による SIL Open Font License 1.1 の日本語フォント（`assets/fonts/NotoSansJP-VariableFont_wght.ttf`、ライセンス全文は `assets/fonts/OFL-NotoSansJP.txt`）

## 開発レイアウト

```text
scratchuploader/
├── Cargo.toml              # ルートクレートと workspace 設定（Rune の固定を含む）
├── Cargo.lock
├── LICENSE                 # MIT ライセンス
├── rune.toml               # rune dev 用の設定（ホットパッチ対象と bin）
├── assets/
│   ├── icon.svg            # アプリアイコン
│   └── fonts/              # Noto Sans JP フォントと OFL ライセンス
├── docs/
│   └── screenshots/        # CI でレンダリングしたヘッドレススナップショット
├── src/
│   ├── main.rs             # エントリポイント
│   ├── app.rs              # アプリ状態とイベント処理
│   ├── view/               # Rune の画面・コンポーネント
│   ├── backend.rs          # tokio ランタイム上のバックグラウンド処理
│   ├── archive.rs          # ZIP エクスポート / インポート計画と .sb3 検証
│   ├── model.rs            # 共有データモデルとフィルタ・並び替え
│   ├── store.rs            # 設定・キャッシュ・履歴の永続化
│   ├── theme.rs            # テーマ定義
│   ├── icons.rs            # アイコン
│   ├── i18n.rs             # 日本語 / English 文字列
│   └── lib.rs
├── crates/
│   └── scapi/              # Scratch API クライアント（Rust ポート）
└── .github/
    └── workflows/
        └── ci.yml          # GitHub Actions の CI
```

## English Summary

**ScratchUploder** is an unofficial desktop app built with [Rune](https://github.com/anomalyco/rune) for managing your Scratch projects. It lets you sign in with a username/password or a session ID, store multiple accounts (session IDs live in the OS credential store), browse shared, unshared and trashed projects with thumbnails, search, sort and multi-select, bulk-export to ZIP (`<ID>_<title>.sb3` + `meta.json`), download individual `.sb3` files, and bulk-upload ZIP or `.sb3` files with drag and drop, choosing between creating new projects or updating existing ones. It also supports bulk share/unshare/trash/restore/permanent-delete with confirmation dialogs, a project detail panel, offline caching, backup history, Japanese/English UI, light/dark/system themes, and keyboard shortcuts.

The Scratch API client lives in `crates/scapi`, a Rust port of [kakeruzoku/scapi](https://github.com/kakeruzoku/scapi). Passwords are used once to obtain a session ID and are never stored; only the session ID is kept in the OS credential store. Data and caches are plain JSON/image files in the app directories (`com.scratchuploader.app`).

Build with `cargo run` (first build is heavy because Rune is pinned to a git revision; see the Japanese sections above for snapshot and test commands). Permanent deletion is best-effort against Scratch's old web endpoint, live authenticated tests require a real Scratch account, and Scratch may require captcha/login verification on some networks. This project is not affiliated with Scratch or the Scratch Team and is provided as-is under the MIT license. Credits to kakeruzoku (scapi, MIT) and Anomaly (Rune, MIT).
