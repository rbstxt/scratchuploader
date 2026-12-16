<p align="center">
  <img src="assets/icon.svg" width="88" height="88" alt="ScratchUploader のアイコン">
</p>

<h1 align="center">ScratchUploader</h1>
<p align="center"><strong>Scratch の作品を、もっと手軽に。</strong></p>

ScratchUploader は、Scratch にログインして、共有・非共有・ゴミ箱の作品をファイルエクスプローラー感覚で整理し、一括 ZIP エクスポートや一括アップロードができる Rune 製デスクトップアプリです。macOS / Windows / Linux での動作を予定しています。

UI は Anomaly の **OpenCode / Hex** のデザイン言語（ミニマルな黒・白・グレー）に沿って設計しています。黒一色のサイドバー（アカウント切り替えは左下）＋浮き上がった角丸パネルの中に、グリッド / リストを切り替えられる作品一覧と、選んだときだけ開く詳細パネルを備え、既定の外観は **システム追従**（ライト / ダークは設定で切り替え可能）です。

> これは Scratch 公式のクライアントではありません。Scratch / Scratch Team とは関係のない非公式ツールです。

## 主な機能

- **ログイン**: ユーザー名＋パスワード、またはセッションID（`scratchsessionsid`）の 2 方式。
- **複数アカウント**: アカウントを保存して切り替え。シークレット（セッションID）は OS の資格情報ストア（macOS キーチェーン / Windows 資格情報マネージャー / Linux Secret Service）に Rune の `credentials` 経由で保存します。
- **作品一覧**: 「すべて / 共有 / 非共有 / ゴミ箱」を切り替え。Hex/OpenCode 風のリスト＋詳細ビュー（サムネイル・タイトル・状態タグ・ID・更新日時、右側に詳細・統計・操作）で表示します。サムネイルがない作品には、作品 ID から安定して決まる低彩度のプレースホルダーアート（グラデーション＋グリフ）を表示します。
- **選択・検索・並び替え**: チェックボックスによる複数選択と「すべて選択」（⌘/Ctrl+A、一部選択時は mixed / indeterminate 表示）、一覧のすぐ上にあるタイトル・ID の検索、ドロップダウンから選ぶ並び替え（更新日時 / タイトル / ID / 閲覧数、昇順・降順）、リスト表示では列見出しをクリックしても並び替えできます。
- **並列リクエスト**: Scratch へのリクエストはアプリ全体で 1 秒 200 件までにそろえ、その範囲で並列に送ります。作品一覧は 10 ページずつ同時に読み込み、ダウンロードではアセットを同時 64 本、ZIP エクスポートでは 12 作品を同時に取得し、作品どうしで同じアセットは 1 回だけ取りに行きます。429 が返ったら全リクエストをまとめて待たせ、1 秒から倍々に延ばしながら再送します（Scratch の CDN は常に `Retry-After: 0` を返すため、0 は無視します）。5xx や接続エラーは、繰り返しても安全なリクエスト（GET / PUT / アセット送信）だけ指数バックオフで再試行します。まとめてアップロードするときも、作品どうしで同じアセットは 1 回だけ送ります。
- **どの時代の作品でも保存**: [sc-dlp](https://github.com/rbstxt/sc-dlp) と同じく、Scratch 3.0 の作品は `.sb3`、2.0 の作品は `.sb2`（ファイル番号を振り直して）、1.4 の作品は `.sb` で保存します。手で編集された作品で厳密な JSON として読めない `project.json`（対になっていないサロゲート、`\b` のエスケープ、`Infinity` など）も、中身を書き換えずにそのまま保存します。プロジェクトサーバーが `project.json` だけの ZIP を返す作品は足りない画像や音を取り足し、トークンが拒否されたら取り直し、壊れて届いた画像や音は取り直します。Scratch にもう残っていない画像や音は、作品ごと失敗にはせず、件数を知らせて保存します。yukku さんと nembence さんの共有作品 528 本（1.4 が 1 本、2.0 が 22 本）すべてで確認しています。
- **URL から保存**: サイドバーの「URL から保存」に作品の URL か ID を貼ると、ほかの人の共有作品も保存できます。空白で区切って複数入れると、ひとつの ZIP にまとめます。
- **一括 ZIP エクスポート**: 選択した作品を `<ID>_<タイトル>.sb3` と `meta.json` にまとめて ZIP で書き出します。個別の `.sb3` ダウンロードにも対応。
- **一括アップロード**: ZIP または個別の `.sb3` をアップロード。ドラッグ＆ドロップ対応。エクスポートした ZIP の `meta.json` にある ID を見て「新規作成」か「既存を更新」を選べます。上書き前に対象一覧を確認でき、タイトル重複も警告します。
- **処理キュー**: ZIP エクスポート、`.sb3` のダウンロード、アップロードはキューに積まれ、ウィンドウ右下のパネルで進み具合を確認できます。ダウンロードとアップロードは別々の列で 1 件ずつ順に進み、その間も一覧の閲覧や共有などほかの操作はそのまま続けられます。待機中の処理は取り消せ、実行中の処理もキャンセルできます（送信途中の 1 リクエストだけは最後まで送り、Scratch 側に作品が中途半端に残らないようにしています）。アップロードを終えた処理からは作品ごとの結果を開き、失敗した分だけ送り直せます。
- **作品作成の制限への対応**: Scratch は新規作成だけを特に厳しく制限します。2026 年 12 月の実測では、短時間に続けると 7 件目で 403、1 分に 6 件を超えると CDN が 429 を返し、そこから 10 分間は何をしても作成できません。そのため作成は 1 件ずつ、最短 3 秒間隔・62 秒に 5 件までに抑えます（68 作品で約 14 分）。それでも止められたら、解けるまで待って自動で続け、待機中であることを処理キューに表示します。既存作品の更新にはこの制限はありません。
- **セッション切れの判定**: 「送りすぎ」と「ログイン切れ」で Scratch が返す 403 はまったく同じなので、403 だけではログイン切れと見なしません。`/session/` に問い合わせて、本当に無効だったときだけ再ログインを求めます。
- **一括操作**: 共有 / 非共有 / ゴミ箱へ移動 / 復元 / 完全削除を確認ダイアログ付きで実行。アップロードやタイトル変更も含め、Scratch 側に影響する操作は必ず対象の作品と件数を見せて確認してから実行します。
- **作品の詳細パネル**: サムネイル、説明、ID、作者、各種日時、統計、Scratch で開くリンク、タイトル編集。
- **オフラインキャッシュとバックアップ履歴**: 作品一覧・サムネイルをキャッシュしてオフラインでも閲覧可能。バックアップ履歴から再アップロードしたり、フォルダで表示したりできます。
- **表示設定**: 日本語 / English の UI 切り替え、ライト / ダーク / システム外観（既定はシステム追従）。
- **キーボードショートカット**: ⌘/Ctrl+F 検索、⌘/Ctrl+R 更新、⌘/Ctrl+O アップロード、⌘/Ctrl+E 選択を ZIP エクスポート、⌘/Ctrl+A すべて選択、⌫ ゴミ箱へ、Esc 選択解除（選択がなければ検索をクリア）。一覧は ↑↓ で移動、Home/End で先頭・末尾、Space で選択の切り替え、Shift+↑↓ や Shift+クリックで範囲選択、⌘/Ctrl+クリックで個別に追加できます。

## ダウンロード

[Releases](https://github.com/rbstxt/scratchuploader/releases/latest) に、`main` へのプッシュごとに自動でビルドしたアプリを置いています。

- **macOS (Apple silicon):** `ScratchUploader-macos-arm64.zip`
- **Windows (x64):** `ScratchUploader-windows-x64.zip`
- **Linux (x64):** `ScratchUploader-linux-x64.tar.gz`

macOS 版は公証（notarize）していないため、初回は右クリックから「開く」を選ぶか、`xattr -dr com.apple.quarantine ScratchUploader.app` を実行してください。

## スクリーンショット

以下は CI 上でデモデータを使ってヘッドレスレンダリングしたシーンスナップショットです（実際のウィンドウのスクリーンショットではありません）。

![ダーク: エクスプローラー＋詳細](docs/screenshots/selected-dark.png)

| ダーク: 一覧 | ダーク: ログイン |
| --- | --- |
| ![ダーク: 一覧](docs/screenshots/explorer-dark.png) | ![ダーク: ログイン](docs/screenshots/login-dark.png) |
| **ダーク: アップロード** | **ダーク: アップロード完了** |
| ![ダーク: アップロード](docs/screenshots/upload-dark.png) | ![ダーク: アップロード完了](docs/screenshots/upload-done-dark.png) |
| **ライト: エクスプローラー＋詳細** | **ライト: 一覧** |
| ![ライト: エクスプローラー＋詳細](docs/screenshots/selected.png) | ![ライト: 一覧](docs/screenshots/explorer.png) |

利用できるシーン（ライト・23 シーン）: `login`, `gate`, `explorer`, `selected`, `list`, `sort-menu`, `trash`, `confirm-delete`, `confirm-share`, `upload`, `upload-done`, `jobs`, `jobs-collapsed`, `accounts`, `history`, `settings`, `edit`, `from-url`, `offline`, `empty`, `search-empty`, `auth-error`, `toast`

ダークテーマのバリアント（8 シーン）: `login-dark`, `explorer-dark`, `selected-dark`, `upload-dark`, `upload-done-dark`, `jobs-dark`, `accounts-dark`, `toast-dark`

## アーキテクチャ

- **ルートクレート `scratchuploader`**: Rune 製の UI（`src/`）。状態管理、ビュー、アーカイブ処理、ローカルストアを含みます。
- **`crates/scapi`**: [kakeruzoku/scapi](https://github.com/kakeruzoku/scapi) の Rust ポート。認証、作品一覧、ダウンロード / アップロード / 新規作成、共有・非共有、ゴミ箱・復元・完全削除、メタデータ更新、サムネイル取得を担当します。プロジェクトサーバーは project.json だけを持ち、コスチュームと音は別のアセットサーバーにあるため、`.sb3` の書き出しでは project.json と各アセットを取得して ZIP にまとめ、アップロードでは各アセットを先に送ってから project.json を保存します（`crates/scapi/src/sb3.rs`）。すべてのリクエストはプロセス全体で共有する速度制限（`crates/scapi/src/limiter.rs`、1 秒 200 件・同時 96 件）と接続プールを通ります。HTTP は `reqwest` + `rustls` を使用し、`wiremock` によるリクエスト形状のテストを備えています。
- **非同期処理**: ネットワーク・ディスク I/O・資格情報ストア・アーカイブ生成はバックエンド側の tokio ランタイムで実行し、UI スレッドは `AppHandle::update` 経由のイベント更新だけを行います。
- **保存場所**: Rune の `dirs::AppDirs`（アプリ ID `com.scratchuploader.app`）配下のデータ / キャッシュ / 設定ディレクトリに JSON ファイルやサムネイルを保存します。
- **デザインシステム**: [Rune](https://github.com/anomalyco/rune) の `rune-kit`（`default-features = false`）と `rune-theme-opencode` を直接利用しています。カラートークン・コンポーネントは OpenCode ブランドガイドライン（単一のニュートラルグレースケール、ink プライマリボタン、選択・フォーカスに link-blue アクセント）に従い、[Hex](https://github.com/anomalyco/hex) のデザインシステム（サイドバー＋浮き上がったパネル、リスト / 詳細の分割、静止時は隠れるスクロールバー）を参考にしています。ダークテーマの背景とサイドバーはグラデーションなしの #000 です。
- **フォント**: Inter（本文・UI）、IBM Plex Mono（数値・メタ情報）、Noto Sans JP（日本語フォールバック）。Rune の `AppSpec` でフォントを埋め込み、`Hani` / `Hrkt` スクリプトのフォールバックも Noto Sans JP に設定しています。いずれも SIL Open Font License 1.1 です。
- **Rune の固定**: `rune`、`rune-kit`、`rune-theme-opencode` および `[patch.crates-io]` のエントリは Rune `dev` の特定リビジョン（`21b8b993dd96148fcda3d74081eb30c9cf01a5e6`）に固定しています。`Cargo.lock` もこの新しい固定に解決済みです。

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
cargo run -- --scene explorer --snap target/explorer.png --theme light --scale 2 --settle
cargo run -- --scene login --snap target/login.png --theme light --scale 2 --settle
cargo run -- --scene selected --snap target/selected-dark.png --theme dark --scale 2 --settle
```

テーマは `--theme light` / `--theme dark` で切り替えられます。`--scale 2` で 2 倍解像度、`--settle` でアニメーション・レイアウトが落ち着くまで待ってから撮影します。その他のシーンは「スクリーンショット」の一覧を参照してください。

### テストと CI

```sh
cargo test -p scapi
cargo test --workspace
```

CI で検証（GitHub Actions）: `.github/workflows/ci.yml` が Ubuntu 上で `scapi` クレートとワークスペース全体のテストを実行し（解決済みの `Cargo.lock` を成果物としてアップロード）、macOS / Windows 上で `cargo check --workspace --all-targets` を実行します。

`.github/workflows/release.yml` は `main` へのプッシュごとにテストを通したうえで macOS / Windows / Linux 向けにリリースビルドし、GitHub Release を作成します。タグは `v<Cargo.toml のバージョン>-build.<実行番号>`（例: `v0.1.0-build.12`）です。

`.github/workflows/real-downloads.yml` は、指定したユーザーの共有作品をすべて本物のサーバーからダウンロードし、失敗・欠けた素材・読めないファイルを一覧にします（Actions から手動で実行でき、`claude/` ブランチでダウンロード処理を変えたときにも動きます）。手元では `cargo run -p scapi --release --example download_user -- OUT_DIR USER...` で同じことができます。

Snapshots ジョブ（Ubuntu）では、ソフトウェア Vulkan の Lavapipe（`mesa-vulkan-drivers` + `libvulkan1`、`VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json`）を使って、21 シーンを `--theme light --scale 2 --settle`、8 シーンのダークバリアントを `--theme dark --scale 2 --settle` でヘッドレスレンダリングし、`scratchuploader-snapshots` アーティファクトとして PNG をアップロードします。

## 既知の制限と注意

- **Scratch 2.0 / 1.4 の作品のアップロード**: 保存はできますが、アップロードできるのは Scratch 3.0 の `.sb3` だけです。
- **完全削除は best-effort**: Scratch の旧 Web エンドポイントを利用しているため、サーバー側のポリシー変更により失敗または無視されることがあります。
- **実アカウントでのテスト**: 実アカウントを使った認証付きの手動テストは未実施です。CI は `wiremock` によるリクエスト形状の検証、ユニットテスト、ヘッドレス描画までを対象としています。
- **トースト表示**: モーダル表示中にトーストが重なる場合があります（軽微な表示上の問題）。
- **ログインの制限**: ネットワーク環境によっては Scratch が captcha やログイン検証を要求することがあります。その場合はブラウザでログインして取得したセッションID でログインしてください。
- **非公式 API**: Scratch の API 変更により予告なく動作しなくなる可能性があります。

## ライセンスとクレジット

このプロジェクトは MIT ライセンスです。

- [Hex](https://github.com/anomalyco/hex) — Anomaly, MIT（OpenCode デザイン言語の Rune 実装・UI 構成の参考）
- [OpenCode](https://github.com/anomalyco/opencode) / [OpenCode brand](https://opencode.ai/brand) — Anomaly, MIT（デザインガイドライン・カラースケールの参考）
- [Rune](https://github.com/anomalyco/rune) — Anomaly, MIT（`rune-kit` / `rune-theme-opencode` を含む Rust 製 UI フレームワーク）
- [scapi](https://github.com/kakeruzoku/scapi) — kakeruzoku, MIT（`crates/scapi` はその Rust ポートです）
- [sc-dlp](https://github.com/rbstxt/sc-dlp) — 並列取得・再試行・アセットの使い回しの設計を参考にしました
- Fonts: Inter (SIL OFL 1.1, `assets/fonts/OFL-Inter.txt`), IBM Plex Mono (SIL OFL 1.1, `assets/fonts/OFL-IBMPlexMono.txt`), Noto Sans JP (SIL OFL 1.1, `assets/fonts/OFL-NotoSansJP.txt`)

## 開発レイアウト

```text
scratchuploader/
├── Cargo.toml              # ルートクレートと workspace 設定（Rune の固定を含む）
├── Cargo.lock              # 新しい Rune 固定に解決済みのロックファイル
├── LICENSE                 # MIT ライセンス
├── rune.toml               # rune dev 用の設定（ホットパッチ対象と bin）
├── assets/
│   ├── icon.svg            # アプリアイコン（モノクログラデーションのアップロードマーク）
│   └── fonts/              # InterVariable / IBMPlexMono / NotoSansJP と OFL ライセンス
├── docs/
│   └── screenshots/        # CI でレンダリングしたヘッドレススナップショット（ライト / ダーク）
├── src/
│   ├── main.rs             # エントリポイント
│   ├── app.rs              # アプリ状態とイベント処理
│   ├── view/               # Rune の画面・コンポーネント
│   │   ├── explorer.rs     # サイドバー＋グリッド / リスト＋詳細のエクスプローラー
│   │   ├── jobs.rs         # 右下の処理キュー（ダウンロード / アップロードの進捗とキャンセル）
│   │   ├── login.rs        # ログイン / アカウント選択
│   │   ├── modals.rs       # アップロード・設定・履歴などのモーダル
│   │   └── widgets.rs      # 共有ウィジェット（ボタン・チェックボックス等）
│   ├── backend.rs          # tokio ランタイム上のバックグラウンド処理
│   ├── archive.rs          # ZIP エクスポート / インポート計画と .sb3 検証
│   ├── model.rs            # 共有データモデルとフィルタ・並び替え
│   ├── store.rs            # 設定・キャッシュ・履歴の永続化
│   ├── theme.rs            # OpenCode キットのトークン・タイポグラフィ・Paint
│   ├── icons.rs            # OpenCode アイコンカタログとカスタム 16pt グリフ
│   ├── i18n.rs             # 日本語 / English 文字列
│   └── lib.rs
├── crates/
│   └── scapi/              # Scratch API クライアント（Rust ポート）
└── .github/
    └── workflows/
        └── ci.yml          # GitHub Actions の CI
```

## English Summary

**ScratchUploader** is an unofficial desktop app built with [Rune](https://github.com/anomalyco/rune) for managing your Scratch projects. It lets you sign in with a username/password or a session ID, store multiple accounts (session IDs live in the OS credential store), browse shared, unshared and trashed projects in an OpenCode/Hex-inspired minimal black/white/grey explorer with a thumbnail grid or a dense list view and a detail panel that opens on selection, search above the list, a sort dropdown, and multi-select (with an indeterminate "select all" state), bulk-export to ZIP (`<ID>_<title>.sb3` + `meta.json`; requests run in parallel under a shared 200-per-second limit, with project-list pages, assets and projects fetched side by side, assets shared between projects downloaded once, and a process-wide back-off on 429), download individual `.sb3` files, and bulk-upload ZIP or `.sb3` files with drag and drop, choosing between creating new projects or updating existing ones. Exports, downloads and uploads go into a queue shown in the bottom-right corner (downloads and uploads each run one at a time, side by side, while the rest of the app stays usable), and any of them can be cancelled; a request already on the wire finishes so nothing is left half-written on Scratch. Project creation is paced separately because Scratch limits it tightly (more than about six a minute closes it for ten minutes): one at a time, at least 3 seconds apart and at most 5 per 62 seconds, waiting out the limit and carrying on by itself if it is hit anyway. A 403 is never taken for an expired session until `/session/` confirms it, since Scratch sends the same 403 for both. It also supports bulk share/unshare/trash/restore/permanent-delete with confirmation dialogs (every action that changes something on Scratch, including uploads and title edits, asks first), a project detail panel, offline caching, backup history, Japanese/English UI, light/dark/system themes (defaults to following the system), and keyboard shortcuts. The UI uses `rune-kit` and `rune-theme-opencode` with OpenCode brand tokens (single neutral grey scale, ink primary buttons, link-blue accent for selection/focus), a flat #000 background in dark mode, a Hex-style sidebar (account switcher at the bottom left) plus raised panel layout and hidden-at-rest scrollbars, and embedded Inter, IBM Plex Mono and Noto Sans JP fonts (SIL OFL 1.1, Japanese script fallback configured).

The Scratch API client lives in `crates/scapi`, a Rust port of [kakeruzoku/scapi](https://github.com/kakeruzoku/scapi). Passwords are used once to obtain a session ID and are never stored; only the session ID is kept in the OS credential store. Data and caches are plain JSON/image files in the app directories (`com.scratchuploader.app`).

Build with `cargo run` (first build is heavy because Rune is pinned to git revision `21b8b993dd96148fcda3d74081eb30c9cf01a5e6`; `Cargo.lock` is resolved to it; see the Japanese sections above for snapshot and test commands). CI renders 19 light and 8 dark headless snapshots on Ubuntu with software Vulkan (Lavapipe: `mesa-vulkan-drivers` + `VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json`) and uploads them as the `scratchuploader-snapshots` artifact; the test job also uploads the resolved `Cargo.lock`. Permanent deletion is best-effort against Scratch's old web endpoint, live authenticated tests require a real Scratch account, and Scratch may require captcha/login verification on some networks. Prebuilt macOS, Windows and Linux builds are published to GitHub Releases on every push to `main` (tag `v<version>-build.<run>`). This project is not affiliated with Scratch or the Scratch Team and is provided as-is under the MIT license. Credits to Anomaly (Hex, OpenCode / OpenCode brand, Rune with `rune-kit` and `rune-theme-opencode`, all MIT), kakeruzoku (scapi, MIT), and the Inter, IBM Plex Mono and Noto Sans JP fonts (SIL OFL 1.1).
