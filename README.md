# Lapis

Obsidian ライクなファイル・フォルダ構造（Vault）をベースに、Figma / スプレッドシートのようなリアルタイム共同編集と外部 AI Agent（MCP）連携を軽量に備えたセルフホストメモアプリです。

- **ライセンス方針:** Apache License 2.0
- **正本ドキュメント:** このリポジトリ内の `docs/` ディレクトリを Single Source of Truth（SSOT）とします。
- **開発スタイル:** 確定仕様をもとに Phase 単位で一気に完走し、レビューで微調整する高速開発を前提としています。

## コンセプト

1. **シンプル・軽量な Notion の OSS 版:** ブロック装飾や重厚な DB 機能を持たず、`.md`・`.excalidraw`・添付ファイルに集中する。
2. **どこでも開ける汎用性:** 実行時は DB + CRDT（`yrs`）で高速同期し、バックアップ・ローカル Vault はプレーンなフォルダ構造を維持する。
3. **AI 非内蔵（外部開放モデル）:** メモ単体に LLM 機能を持たせず、MCP / API / WebSocket 経由で外部 AI Agent にスコープ付き権限を開放する。
4. **ローカル優先 → セルフホスト拡張:** まずはサーバー不要の Local Vault クライアントを動かし、後から Docker 単体 / Kubernetes（1〜N 台）の Remote Vault へ拡張する。

## 技術スタック（確定）

| 領域 | 採用技術 |
| :--- | :--- |
| クライアント | Kotlin Multiplatform（KMP） / Compose Multiplatform（CMP） |
| デザイン | Material 3 Expressive（M3E） |
| サーバー | Kotlin / Ktor（REST `/api/v1/`・WebSocket `/ws/v1/`・MCP `POST /mcp`） |
| リアルタイム同期 | `yrs`（Rust / Yjs 互換プロトコル） |
| DB | SQLite（Docker 単体） / PostgreSQL（k8s クラスタ）＋ Exposed / Flyway |
| スケール・同期伝播 | インメモリ（単体） / Redis Pub/Sub（k8s 1〜N 台） |
| 認証 | ローカル認証 / Cloudflare Access（Web: JWT 検証、Desktop・Mobile・MCP: Service Token） |
| バックアップ | S3 互換（R2 / MinIO / S3）・WebDAV・ローカル（可読形式＋復元形式） |

## フェーズ構成

| Phase | ゴール | 対象範囲 |
| :--- | :--- | :--- |
| **Phase 0（完了）** | 基盤・仕様・開発環境整備 | `docs/` 格納、`.run/` 定義、Issue マップ整備 |
| **Phase 1** | Local Vault クライアント | Desktop / Android、M3E、Vault 切替、`.md` + 画像、`+` 検索、`.excalidraw` |
| **Phase 2** | サーバー基盤・同期・認証 | Ktor `/api/v1/`、Docker/k8s、SQLite/PostgreSQL、`yrs` 同期、Cloudflare Access |
| **Phase 3** | MCP・権限・履歴・保護 | Agent/PAT/ACL、MCP サーバー、リビジョン/監査ログ、定期バックアップ |
| **Phase 4** | Web・iOS 展開・横連携 | Compose for Web、iOS（CMP＋SwiftUI 差し替え境界確認）、Lapis 間共有 |

## ドキュメント

- [docs/README.md](./docs/README.md) — ドキュメント索引
- [docs/00-overview.md](./docs/00-overview.md) — 全体要件・コンセプト・フェーズ詳細・非機能要件
- [docs/01-architecture.md](./docs/01-architecture.md) — モジュール構成・DB スキーマ・API / WS / MCP / `yrs` / k8s / バックアップ設計
- [docs/02-ui-and-ux.md](./docs/02-ui-and-ux.md) — M3E 最小トークン・ブレークポイント・5 画面ワイヤーフレーム・操作仕様
- [docs/03-auth-and-security.md](./docs/03-auth-and-security.md) — 認証・Cloudflare Access（Web / Service Token）・PAT・権限・監査
- [docs/04-dev-environment.md](./docs/04-dev-environment.md) — IntelliJ IDEA 開発手順・`.run/`・Compose Hot Reload・検証ルール
- [docs/goal-prompts.md](./docs/goal-prompts.md) — 各 Phase をゴールコマンドで完走させるための実行テンプレート
- [docs/artifacts/lapis-blueprint.html](./docs/artifacts/lapis-blueprint.html) — 自己完結型 HTML 設計図（ブラウザで直接閲覧可）
- [AGENTS.md](./AGENTS.md) — 実装エージェント向け SSOT ガイド

## IntelliJ IDEA クイックスタート

このリポジトリは `.run/` に共有実行構成を含んでいます。プロジェクトを開くと、右上の実行構成ドロップダウンから以下を選べます（各モジュールの Gradle 構築後に実行可能）。

- **Lapis Desktop (Hot Reload)** — `:composeApp:hotRunDesktop --auto`（Compose Hot Reload 有効）
- **Lapis Desktop (Run)** — `:composeApp:run`
- **Lapis Server (Run)** — `:server:run`
- **Lapis Android (Assemble Debug)** — `:composeApp:assembleDebug`
- **Lapis Tests (All)** — `check`
- **Lapis Build (All)** — `assemble`

詳細は [docs/04-dev-environment.md](./docs/04-dev-environment.md) を参照してください。
