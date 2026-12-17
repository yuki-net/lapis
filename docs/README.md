# Lapis ドキュメント索引

このディレクトリは Lapis の **正本（Single Source of Truth）** です。すべての仕様に「確定デフォルト」を設定しており、実装時に人間判断待ちで停止せず Phase 単位で完走できる構成にしています。

| ファイル | 内容 | 主な参照タイミング |
| :--- | :--- | :--- |
| [00-overview.md](./00-overview.md) | ビジョン、コンセプト、対応形式、Phase 1〜4 ゴール、非機能要件、確定デフォルト総覧 | 全 Phase |
| [01-architecture.md](./01-architecture.md) | リポジトリ／モジュール構成、DB スキーマ、REST `/api/v1/`、WS `/ws/v1/`、`yrs` CRDT、MCP `/mcp`、k8s、バックアップ、横連携 | Phase 1〜4 |
| [02-ui-and-ux.md](./02-ui-and-ux.md) | M3E デザインルール、ブレークポイント、5 画面ワイヤーフレーム、`.md` / `.excalidraw` / `+` 検索の操作仕様 | Phase 1, 2, 4 |
| [03-auth-and-security.md](./03-auth-and-security.md) | ローカル認証、Cloudflare Access（Web JWT / Service Token）、PAT、権限継承、監査ログ | Phase 2, 3, 4 |
| [04-dev-environment.md](./04-dev-environment.md) | IntelliJ IDEA 設定、`.run/` 一覧、Compose Hot Reload、推奨プラグイン、セルフ検証コマンド | 全 Phase |
| [goal-prompts.md](./goal-prompts.md) | 各 Phase をゴールコマンドで一気通貫実行するためのプロンプトテンプレート | 実行開始時 |
| [artifacts/lapis-blueprint.html](./artifacts/lapis-blueprint.html) | 全体構成・フェーズ・5 画面ワイヤーフレームをブラウザで見られる自己完結型 HTML 設計図 | レビュー・俯瞰 |

仕様を見直す場合は、該当ファイルと影響する Issue を同時に更新してください。
