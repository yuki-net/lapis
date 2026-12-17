# 01. アーキテクチャ仕様

## 1. リポジトリ／モジュール構成

```text
lapis/
├── shared/          # KMP: ドメインモデル, DTO, VaultRepository, 検索, Excalidraw/MDモデル, 通信, ViewModel/StateFlow
├── composeApp/      # CMP: M3E UI, 画面遷移, テーマ (desktopMain / androidMain / wasmJsMain / iosMain)
├── server/          # Ktor: REST /api/v1/, WS /ws/v1/, MCP /mcp, DB(Exposed+Flyway), Storage, Backup
├── crdt-bridge/     # Rust (yrs): JVM(JNI)/Android/iOS 向け共有ライブラリ + Kotlin ラッパー
├── deploy/
│   ├── docker/      # Dockerfile, docker-compose.yml (standalone / cluster例)
│   └── helm/lapis/  # Kubernetes Helm Chart (1〜N台対応)
├── docs/            # 正本ドキュメント (SSOT)
└── .run/            # IntelliJ IDEA 共有実行構成
```

- **Desktop ターゲット名は `jvm("desktop")` で統一する。** これによりソースセットは `desktopMain`、Gradle タスクは `:composeApp:run` / `:composeApp:hotRunDesktop` となる。
- `composeApp` は表示とプラットフォーム入出力のみを持ち、将来の iOS SwiftUI 置換に備えてビジネスロジックはすべて `shared` に集約する。

## 2. クライアント抽象化（VaultRepository）

UI は Vault 種別を意識せず `VaultRepository` を通じて操作する。

- `listTree(): Flow<List<VaultNode>>`
- `readNote(nodeId): NoteContent`（`.md` テキスト / `.excalidraw` JSON / バイナリ参照）
- `writeNote(nodeId, content)`
- `createNode(parentId, name, type)`
- `renameOrMove(nodeId, newParentId, newName)`
- `trashNode(nodeId)`（Local: `.lapis/trash/`、Remote: 論理削除）
- `restoreNode(nodeId)` / `deletePermanently(nodeId)`
- `search(query, typeFilter, pathPrefix): List<SearchHit>`
- `saveAsset(fileName, bytes): AssetRef`

実装は Phase 1 で `LocalVaultRepository`、Phase 2 で `RemoteVaultRepository` を追加する。

## 3. DB スキーマ（SQLite / PostgreSQL 共通運用）

ORM は **JetBrains Exposed**、マイグレーションは **Flyway** を採用する。UUID は `TEXT`、日時は `BIGINT`（UNIX epoch ms）、バイナリは `BLOB` / `BYTEA` で統一し、独自型依存を避ける。

### `users`
| カラム | 型 | 説明 |
| :--- | :--- | :--- |
| `id` | TEXT (PK) | UUID |
| `kind` | TEXT | `human` / `agent` / `remote_peer` |
| `display_name` | TEXT | 表示名 |
| `email` | TEXT (NULL) | 人間用 |
| `password_hash` | TEXT (NULL) | Argon2id ハッシュ（ローカル認証用） |
| `external_sub` | TEXT (NULL) | Cloudflare Access / OIDC 外部 ID |
| `remote_instance` | TEXT (NULL) | 横連携ユーザー元インスタンス URL |
| `created_at` | BIGINT | 作成日時 |

### `nodes`（ファイル・フォルダツリー）
| カラム | 型 | 説明 |
| :--- | :--- | :--- |
| `id` | TEXT (PK) | UUID |
| `parent_id` | TEXT (NULL) | 親フォルダ ID（ルートは NULL） |
| `name` | TEXT | ファイル/フォルダ名 |
| `path` | TEXT (UNIQUE) | 正規化パス（例: `/notes/memo.md`） |
| `node_type` | TEXT | `folder` / `md` / `excalidraw` / `asset` |
| `mime_type` | TEXT (NULL) | 添付ファイル用 MIME Type |
| `size_bytes` | BIGINT | サイズ |
| `storage_key` | TEXT (NULL) | `StorageProvider` キー（`asset` 用） |
| `content_text` | TEXT (NULL) | 最新プレーン `.md` または `.excalidraw` JSON（検索・バックアップ用） |
| `crdt_state` | BLOB (NULL) | `yrs` バイナリスナップショット |
| `version` | BIGINT | 更新リビジョン番号 |
| `updated_by` | TEXT | 最終更新 `users.id` |
| `updated_at` | BIGINT | 最終更新日時 |
| `deleted_at` | BIGINT (NULL) | 論理削除日時（ゴミ箱） |

### `node_permissions`
| カラム | 型 | 説明 |
| :--- | :--- | :--- |
| `id` | TEXT (PK) | UUID |
| `node_id` | TEXT | 対象ノード ID（配下へ継承） |
| `principal_id` | TEXT | `users.id` |
| `role` | TEXT | `viewer` / `editor` / `admin` |
| `allow_delete` | BOOLEAN | 削除許可（Agent はデフォルト `false`） |

### `api_tokens`
- `id`, `user_id`, `name`, `token_hash`（SHA-256 のみ）, `scopes`（`read,write,delete,admin`）, `expires_at`, `last_used_at`, `revoked_at`, `created_at`

### `revisions`
- `id`, `node_id`, `author_id`, `reason`（`auto` / `manual` / `mcp` / `restore`）, `content_text`, `crdt_snapshot`, `created_at`

### `audit_logs`
- `id`, `actor_id`, `action`, `target_type`, `target_id`, `metadata_json`（本文を含めない）, `created_at`

### `backup_runs`
- `id`, `destination`, `status`, `readable_key`, `restore_key`, `size_bytes`, `error_message`, `started_at`, `finished_at`

### `peer_shares`
- `id`, `node_id`, `remote_instance_url`, `remote_public_key`, `share_mode`（`read_only` / `collaborative` / `fork_copy`）, `shared_token_hash`, `created_at`, `expires_at`

## 4. REST API 仕様（`/api/v1/`）

| カテゴリ | メソッド・パス | 概要 |
| :--- | :--- | :--- |
| ヘルス・運用 | `GET /healthz`, `GET /readyz`, `GET /metrics` | Liveness / Readiness（DB・Redis 疎通） / Prometheus |
| 認証 | `POST /api/v1/auth/login` | ローカルログイン（セッション＋リフレッシュトークン発行） |
| | `POST /api/v1/auth/refresh` | セッション更新 |
| | `POST /api/v1/auth/logout` | セッション失効 |
| | `GET /api/v1/auth/me` | 現行ユーザー情報（Cloudflare Access JWT 自動判定含む） |
| ツリー・ノート | `GET /api/v1/nodes/tree` | フォルダ・ファイル階層一覧 |
| | `GET /api/v1/nodes/{id}` | メタデータ＋本文（`content_text`）取得 |
| | `POST /api/v1/nodes` | 作成（`folder` / `md` / `excalidraw`） |
| | `PATCH /api/v1/nodes/{id}` | リネーム・移動 |
| | `DELETE /api/v1/nodes/{id}` | ゴミ箱移動（`?permanent=true` で完全削除） |
| | `POST /api/v1/nodes/{id}/restore` | ゴミ箱から復元 |
| 検索 | `GET /api/v1/search?q=&type=&path_prefix=&limit=` | 全文・タイトル・パス検索（SQLite FTS5 / PostgreSQL `pg_trgm`＋全文検索） |
| 添付ファイル | `POST /api/v1/assets/upload` | マルチパートアップロード（`StorageProvider` へ保存） |
| | `GET /api/v1/assets/{id}` | 権限検証付き配信 |
| 履歴 | `GET /api/v1/nodes/{id}/revisions` | 編集履歴一覧 |
| | `POST /api/v1/nodes/{id}/revisions/{rev_id}/restore` | 指定リビジョン復元 |
| 権限・Agent・PAT | `GET/POST/DELETE /api/v1/nodes/{id}/permissions` | 権限付与・更新・剥奪 |
| | `GET/POST /api/v1/users/agents` | Agent アカウント管理 |
| | `GET/POST/DELETE /api/v1/tokens` | PAT 発行（作成時のみ平文返却）・失効 |
| 管理・バックアップ | `GET /api/v1/admin/backups` | バックアップ履歴 |
| | `POST /api/v1/admin/backups/run` | 手動即時バックアップ |
| | `GET /api/v1/admin/audit-logs` | 監査ログ一覧 |
| 横連携（Phase 4） | `GET /.well-known/lapis-peer` | インスタンス公開鍵・識別子 |
| | `POST /api/v1/peers/shares` | インスタンス間共有作成 |

## 5. リアルタイム同期（`yrs` / WebSocket `/ws/v1/`）

- **エンドポイント:** `GET /ws/v1/nodes/{node_id}`
- **ドキュメント内部構造（Yjs 互換）:**
  - `.md`: `Y.Text("content")`（UTF-8 文字単位マージ）
  - `.excalidraw`: `Y.Map("elements")`（キー: `element.id`）＋ `Y.Map("appState")` ＋ `Y.Map("files")`
  - プレゼンス: 標準 `Awareness`（`userId`, `name`, `kind`=`human|agent|remote_peer`, `color`, `cursor`）
- **メッセージ種別:** `sync_step_1` / `sync_step_2` / `update` / `awareness`
- **バインディング方針:**
  - JVM（Server / Desktop）および Android / iOS: `crdt-bridge`（Rust `yrs` を JNI / XCFramework 化）
  - Web（Phase 4）: `yjs`（JS）または `yrs` Wasm
- **プレーンテキスト展開（`content_text`）:** 最終更新から 2 秒デバウンス、WS 全員切断時、およびサーバー `SIGTERM` フラッシュ時に展開して DB 保存する。
- **k8s 水平スケール:** cluster モード時は `update` / `awareness` を Redis Pub/Sub チャンネル `lapis:node:{node_id}` へ publish し、全 Pod 間で中継する。

## 6. MCP サーバー（`POST /mcp`）

Streamable HTTP（必要に応じて SSE 応答）で公開し、外部 AI Agent が人間と同一キャンバスで共同編集できるようにする。

- **認証:** `Authorization: Bearer lapis_pat_...`（Cloudflare Access 下では＋Service Token ヘッダー）
- **確定ツール群（6 種）:**
  1. `lapis_list_tree(path?, depth?)`
  2. `lapis_search(query, path_prefix?, type?, limit?)`
  3. `lapis_read_note(node_id?, path?)`
  4. `lapis_create_note(path, content, node_type?)`
  5. `lapis_update_note(node_id?, path?, content?, unified_patch?)` — サーバー側 `yrs` 経由で差分適用し、全クライアントへリアルタイム配信＋短時間 Agent カーソルを表示＋`reason="mcp"` リビジョンを必ず残す
  6. `lapis_list_revisions(node_id?, path?)`
- **禁止事項:** Lapis 内部での LLM 推論・API キー保持・プロンプト UI の実装。

## 7. デプロイモード・環境変数・バックアップ

### 環境変数（`LAPIS_*` 統一）
| 変数 | デフォルト | 説明 |
| :--- | :--- | :--- |
| `LAPIS_PORT` | `8080` | 待ち受けポート |
| `LAPIS_MODE` | `standalone` | `standalone`（SQLite＋インメモリ） / `cluster`（PostgreSQL＋Redis） |
| `LAPIS_DATABASE_URL` | `jdbc:sqlite:./data/lapis.sqlite` | DB 接続先 |
| `LAPIS_REDIS_URL` | なし | `cluster` 時に必須 |
| `LAPIS_STORAGE_TYPE` | `local` | `local` / `s3` |
| `LAPIS_STORAGE_LOCAL_DIR` | `./uploads` | `local` 時保存先 |
| `LAPIS_STORAGE_S3_ENDPOINT` / `BUCKET` / `REGION` / `ACCESS_KEY` / `SECRET_KEY` | なし | S3 互換（R2 / MinIO / S3） |
| `LAPIS_METRICS_ENABLED` | `true` | `/metrics` 公開可否 |
| `LAPIS_AUTH_TRUST_CF_ACCESS` | `false` | Cloudflare Access JWT 検証モード有効化 |
| `LAPIS_CF_ACCESS_TEAM_DOMAIN` / `LAPIS_CF_ACCESS_AUD` | なし | JWT 検証必須パラメータ |
| `LAPIS_BACKUP_ENABLED` | `false` | 定期バックアップ有効化 |
| `LAPIS_BACKUP_CRON` | `0 3 * * *` | 実行スケジュール（毎日 03:00） |
| `LAPIS_BACKUP_DEST` | `s3` | `s3` / `webdav` / `local` |
| `LAPIS_BACKUP_EXPORT_SVG` | `true` | `.excalidraw.svg` 併記生成 |
| `LAPIS_AUDIT_RETENTION_DAYS` | `90` | 監査ログ保持日数 |

### グレースフルシャットダウン
`SIGTERM` 受信時: 新規 WS/HTTP 受付停止 → メモリ上の未フラッシュ `yrs` 更新をすべて DB へ保存 → Redis/DB 切断 → 正常終了（Helm デフォルト `terminationGracePeriodSeconds: 30`）。

### 定期バックアップ形式（二重出力）
1. **`readable/`:** 通常フォルダツリー＋`.md`＋`.excalidraw`＋（任意）`.excalidraw.svg`＋`assets/`（`tar.gz` またはミラー）。CRDT ゴミなし、Obsidian / VS Code で直接開ける。
2. **`restore/`:** DB ダンプ／CRDT スナップショット＋`manifest.json`（SHA-256・スキーマバージョン）。
- **世代管理デフォルト:** 日次 7 世代 ＋ 週次 4 世代 ＋ 月次 3 世代。
