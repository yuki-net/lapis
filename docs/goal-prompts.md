# ゴールコマンド用プロンプト集

各 Phase を「人間判断待ちで止めず、ゴールまで完走させてレビューする」ためのコピペ用プロンプトです。

## Phase 1: Local Vault クライアント（Desktop / Android）

```text
AGENTS.md と docs/00〜04 をすべて正本として読み込み、GitHub Issue #2（Phase 1: Local Vault クライアント）を完了条件まで一気に実装してください。
人間判断待ちで止まらず、docs/ の確定デフォルトを採用してください。
注意点:
- Desktop ターゲットは jvm("desktop") にし、org.jetbrains.compose.hot-reload を組み込んで .run/Lapis Desktop (Hot Reload).run.xml から起動できるようにする
- .md は YAML フロントマター保持＆相対パス＋ウィキリンク両対応、.excalidraw は Compose Canvas 基本編集＋ロスレス JSON 保存にする
- 完了前に ./gradlew check、./gradlew assemble、:composeApp:assembleDebug を通して結果を報告する
```

## Phase 2: Ktor サーバー基盤・`yrs` 同期・認証（Docker / k8s）

```text
AGENTS.md と docs/00〜04 を読み込み、GitHub Issue #3（Phase 2: サーバー基盤・yrs同期・認証）を完了条件まで一気に実装してください。
人間判断待ちで止まらず、docs/ の確定デフォルト（Ktor / Exposed+Flyway / SQLite+PostgreSQL / Redis Pub/Sub / yrs / LAPIS_* / Cloudflare Access JWT検証 & Service Token）を採用してください。
Docker 単体構成（deploy/docker/）と Helm Chart（deploy/helm/lapis/）まで含め、完了前に ./gradlew check・assemble・サーバーテスト・Dockerfile ビルド確認を行ってください。
```

## Phase 3: MCP 外部開放・権限管理・履歴・定期バックアップ

```text
AGENTS.md と docs/00〜04 を読み込み、GitHub Issue #4（Phase 3: MCP・権限・履歴・定期バックアップ）を完了条件まで一気に実装してください。
AI 機能は一切内蔵せず、外部開放（POST /mcp の確定 6 ツール、Agent アカウント、PAT、node_permissions 継承 & allow_delete=false デフォルト）のみ実装してください。
バックアップは S3 互換優先（WebDAV/ローカルも実装）で readable/（.excalidraw.svg 併記）と restore/ の二重出力＋世代管理を含め、テスト通過まで完走してください。
```

## Phase 4: Web・iOS 展開と Lapis インスタンス間横連携

```text
AGENTS.md と docs/00〜04 を読み込み、GitHub Issue #5（Phase 4: Web・iOS展開と横連携）を完了条件まで一気に実装してください。
Web は Remote Vault 専用にし Playwright で主要導線を検証してください。
iOS は CMP 版ビルド確認と shared の XCFramework 出力境界を検証し、横連携（/.well-known/lapis-peer、Ed25519、read_only/collaborative/fork_copy）までテスト通過状態でまとめてください。
```
