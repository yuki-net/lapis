# AGENTS.md — Lapis 実装エージェント向けガイド

このリポジトリは「確定仕様を `docs/` に集約し、実装時に人間判断待ちを作らずゴールまで完走する」運用を前提としています。

## 1. 着手前に必ず読むドキュメント（SSOT）

1. `docs/00-overview.md` — 全体コンセプト・非機能・フェーズスコープ・確定デフォルト一覧
2. `docs/01-architecture.md` — モジュール構成・DB スキーマ・API `/api/v1/`・WS `/ws/v1/`・`yrs`・MCP `/mcp`・k8s・バックアップ
3. `docs/02-ui-and-ux.md` — M3E デザインルール・ブレークポイント・5 画面仕様・`.md` / `.excalidraw` / `+` 検索仕様
4. `docs/03-auth-and-security.md` — 認証・Cloudflare Access（Web JWT / Service Token）・PAT・権限継承・監査
5. `docs/04-dev-environment.md` — IntelliJ IDEA / `.run/` / Compose Hot Reload / Gradle 規約

## 2. 停止しないための原則

- **`docs/` に記載された「確定デフォルト」をそのまま実装する。** 「あとで人間が決める」「要確認」で作業を中断しない。
- 未記載の細部（ライブラリバージョン、内部クラス名、細かな余白等）は公式安定版と一般的ベストプラクティスで決定し、変更理由をコミットメッセージ／PR 本文に簡潔に残す。
- 仕様変更が必要だと判断した場合のみ、コードと対応する `docs/*.md` を同一変更で更新する。

## 3. 絶対ルール（Non-Negotiables）

1. **AI 非内蔵:** LLM API クライアント、プロンプト UI、自動要約等の内蔵 AI 機能は一切実装しない。AI 連携は外部からの MCP / API / WS 権限開放のみ。
2. **汎用フォーマット維持:** テキストは GFM/CommonMark の `.md`（不要な独自 ID を大量付与しない）、手書き・図解は `.excalidraw`（未対応プロパティを保持してロスレス保存）。
3. **API プレフィックス:** REST は `/api/v1/...`、WebSocket は `/ws/v1/...`、MCP は `POST /mcp`。
4. **KMP ターゲット命名:** Desktop ターゲット名は `jvm("desktop")`（ソースセット `desktopMain`、タスク `:composeApp:run` / `:composeApp:hotRunDesktop`）で統一し、`.run/` と一致させる。
5. **iOS 差し替え境界:** UI 層（`composeApp`）にビジネスロジック・同期・永続化を書かない。すべて `shared`（ドメイン・リポジトリ・通信・状態管理）へ置き、将来の SwiftUI 置換に備える。
6. **Cloudflare Access セキュリティ:** `CF-Access-Jwt-Assertion` は必ずチームドメインの JWKS 署名と `aud` を検証する。環境変数 `LAPIS_AUTH_TRUST_CF_ACCESS=true` 未設定時は絶対にヘッダーを信頼しない。
7. **シークレット保護:** `.env`・トークン・`CF-Access-Client-Secret`・PAT 生値をログやコミットへ出力しない。DB には PAT の SHA-256 ハッシュのみ保存する。

## 4. 完了時のセルフ検証

完了報告の前に該当 Phase で可能な検証をすべて実行し、結果を明記する。

- ビルド・テスト: `./gradlew check` および `./gradlew assemble`
- Desktop UI 変更時: `:composeApp:run` / `:composeApp:hotRunDesktop` の起動・コンパイル確認
- Android 変更時: `:composeApp:assembleDebug`
- Server 変更時: `./gradlew :server:test`、`docker build`（Dockerfile 追加後）
- Web 変更時（Phase 4）: Playwright による主要導線 E2E 確認
