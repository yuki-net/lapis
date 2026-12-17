# 00. 全体概要・要件定義・フェーズ方針

## 1. プロダクトビジョン

**Lapis** は、プライバシーとデータ所有権を手元に残せるセルフホスト環境で、人間と外部 AI Agent が同じファイル上でリアルタイム共同執筆できる軽量メモアプリです。

- **構造モデル:** Obsidian と同じ「保管庫（Vault）＋ファイル／フォルダツリー」
- **体験モデル:** Notion のシンプル・軽量 OSS 版 ＋ Figma / スプレッドシートのようなリアルタイム共同編集
- **AI 連携方針:** アプリ単体には AI 機能を一切内蔵せず、MCP / API / WebSocket で外部 AI Agent へ権限を開放する
- **データ保護方針:** 実行時は DB ＋ CRDT（`yrs`）で高速同期し、ローカル Vault およびバックアップ時は通常エディタで開ける汎用ファイル構成を維持する

## 2. 対応フォーマット（確定）

| 種別 | 形式 | 運用ルール |
| :--- | :--- | :--- |
| テキストメモ | `.md`（GFM / CommonMark） | YAML フロントマターは任意（`title`, `tags`, `created`, `updated` 推奨）。独自ブロック ID の大量付与は禁止。 |
| お絵描き・図解 | `.excalidraw`（JSON v2） | 未対応フィールドや `files` / `appState` を保持してロスレス保存する。定期バックアップ時に `.excalidraw.svg` を併記生成可能（デフォルト ON）。 |
| 添付ファイル | 画像（`.png`, `.jpg`, `.webp`, `.gif`）、PDF 等 | デフォルト保存先は `<vault>/assets/`（同名衝突時は連番付与）。読み取り時は任意相対パスを許容。 |

## 3. 確定デフォルト一覧（実装時ブロッカー解消用）

| 論点 | 確定デフォルト仕様 |
| :--- | :--- |
| ライセンス | Apache License 2.0 |
| デフォルトブランチ / 仕様正本 | `main` ブランチ / `docs/` ディレクトリを SSOT とする |
| クライアント / UI | KMP / CMP ＋ Material 3 Expressive（M3E）。UI は Desktop 実機で確定させる |
| プラットフォーム順序 | Step 1: Desktop（`jvm("desktop")`）・Android → Step 2: Web（Remote Vault 専用） → Step 3: iOS（CMP＋将来の SwiftUI 置換境界維持） |
| サーバーフレームワーク | Kotlin / Ktor（REST `/api/v1/`・WS `/ws/v1/`・MCP `POST /mcp`） |
| リアルタイム同期エンジン | `yrs`（Rust / Yjs 互換プロトコル） |
| DB / マイグレーション | Exposed ＋ Flyway（Docker 単体: SQLite / k8s: PostgreSQL） |
| Pod 間同期 / ストレージ | Redis Pub/Sub（cluster モード） / `StorageProvider`（`local` or S3 互換 `s3`） |
| 環境変数プレフィックス / ポート | `LAPIS_*` / デフォルト `8080` |
| Cloudflare Access 対応 | Web: `Cf-Access-Jwt-Assertion` 署名検証 / Desktop・Mobile・MCP: Service Token（`CF-Access-Client-Id` / `CF-Access-Client-Secret`） |
| Vault 履歴・削除 | 履歴件数上限なし（最終利用順）、削除はゴミ箱移動（Local: `.lapis/trash/`、Remote: `deleted_at` 論理削除） |
| リンク・埋め込み記法 | 出力デフォルトは標準 Markdown 相対パス、読み取りは相対パス＋ウィキリンク（`[[...]]` / `![[...]]`）両対応 |
| `+` 検索発火ルール | 行頭または空白直後の `+` でインライン候補、`++` でリテラル解除。グローバル検索は `Ctrl/Cmd + K` |
| バックアップ先・世代 | S3 互換最優先 → WebDAV → ローカル。日次 7 / 週次 4 / 月次 3 世代。可読形式＋復元形式を同時生成 |

## 4. フェーズ分割（ゴール単位）

PR の細かい分割よりも実装スピードと手戻りの少なさを優先し、各 Phase を 1 つのまとまったゴール単位として完走させます。

### Phase 0: 基盤・仕様・開発環境整備（完了）
- `docs/` 一式、`AGENTS.md`、`.run/`、`.gitignore`、`.editorconfig`、HTML 設計図、Issue マップを `main` へ格納。

### Phase 1: Local Vault クライアント（Desktop / Android）
- **ゴール:** サーバーなしでローカルフォルダを開き、M3E UI 上で `.md` / 画像 / `.excalidraw` / `+` 検索を毎日使える状態にする。
- **スコープ:**
  1. KMP/CMP マルチモジュール骨格（`shared` / `composeApp`、`jvm("desktop")` ターゲット、Compose Hot Reload 設定）
  2. M3E テーマとレスポンシブレイアウト（Compact / Medium / Expanded）
  3. `VaultRepository` 抽象化と `LocalVaultRepository`（Vault 登録・切替・ツリー CRUD・ゴミ箱移動）
  4. `.md` エディタ＆プレビュー、YAML フロントマター保持、画像・添付表示、ウィキリンク/相対パス遷移
  5. `+` ローカルインデックス検索（モーダル／インライン、種別フィルタ、リンク挿入、日本語部分一致）
  6. `.excalidraw` Compose Canvas レンダラー＆基本編集（ロスレス JSON 保存）
  7. Desktop 実機検証と Android ビルド・動作確認

### Phase 2: Ktor サーバー基盤・`yrs` 同期・認証（Docker / k8s）
- **ゴール:** Docker 単体および k8s（1〜N 台）でサーバーが動き、Remote Vault で複数クライアントがリアルタイム共同編集できる。
- **スコープ:**
  1. `server`（Ktor）骨格、`/api/v1/...`、`/healthz`・`/readyz`・`/metrics`、マルチステージ Dockerfile、`docker-compose.yml`
  2. Exposed ＋ Flyway による SQLite / PostgreSQL 共通 DB 層と `StorageProvider`（`local` / `s3`）
  3. `crdt-bridge`（Rust `yrs`）統合（`.md`: `Y.Text`、`.excalidraw`: `Y.Map`、`Awareness` プレゼンス、プレーンテキスト展開）
  4. WebSocket `/ws/v1/nodes/{node_id}`、オフライン復帰マージ、`RemoteVaultRepository` と接続 UI
  5. k8s 対応（Redis Pub/Sub Pod 間同期、グレースフルシャットダウン時フラッシュ、`deploy/helm/lapis/`）
  6. ローカル認証 ＋ Cloudflare Access（Web JWT 検証モード ＋ Desktop/Mobile 用 Service Token 設定・Keychain 保存）

### Phase 3: MCP 外部開放・権限・履歴・定期バックアップ
- **ゴール:** 外部 AI Agent が MCP 経由で人間と同時編集でき、権限・監査・定期バックアップで安全に運用できる。
- **スコープ:**
  1. `users`（`human` / `agent` / `remote_peer`）、PAT（`lapis_pat_`）、`node_permissions` 継承と `allow_delete`
  2. MCP サーバー `POST /mcp`（Streamable HTTP / SSE、確定 6 ツール、CRDT 経由の即時配信＋Agent カーソル表示）
  3. `revisions` 自動／MCP 更新時スナップショット、差分閲覧・ロールバック UI、`audit_logs`
  4. `BackupDestination`（S3 互換 / WebDAV / ローカル）、可読形式（`.md` + `.excalidraw` + `.excalidraw.svg` + `assets/`）＆復元形式、世代管理、管理画面／API 手動実行

### Phase 4: Web・iOS 展開と Lapis インスタンス間横連携
- **ゴール:** Web / iOS からも利用でき、別の Lapis インスタンス間でフォルダ／ファイルを共有できる。
- **スコープ:**
  1. Web クライアント（Compose for Web / Wasm、Remote Vault 専用、Cloudflare Access 連携、Playwright E2E 検証）
  2. iOS クライアント（CMP ビルド・動作確認、`shared` XCFramework 出力と将来の SwiftUI / PencilKit 置換境界検証）
  3. インスタンス間横連携（`/.well-known/lapis-peer`、Ed25519 署名、`read_only` / `collaborative` / `fork_copy`）

## 5. 非機能要件

| 項目 | 目標値 / 要件 |
| :--- | :--- |
| セルフホスト性 | `docker compose up` と `.env` だけで外部クラウド依存ゼロで起動可能 |
| スケーラビリティ | 同一コンテナイメージで 1 台（SQLite/インメモリ）〜 k8s N 台（PostgreSQL/Redis/S3）へ拡張 |
| 同期レイテンシ | 同一リージョン内で打鍵〜他クライアント反映 100〜300ms 目安 |
| 検索レイテンシ | `+` 入力から候補表示 200ms 以内（通常規模 Vault） |
| ポータビリティ | サーバー停止後もバックアップフォルダを Obsidian / VS Code / Excalidraw 等でそのまま開ける |

## 6. スコープ外

- アプリ内蔵 LLM・プロンプト UI・自動生成／要約等の内蔵 AI 機能
- Notion 型の重厚なリレーショナルデータベース／高装飾レイアウトブロック
- Web 版での Local Vault 直接操作（File System Access API 依存による互換問題回避のため）
