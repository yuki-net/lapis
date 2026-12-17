# 03. 認証・権限・セキュリティ仕様

Lapis のセキュリティは **「入口（Cloudflare Access）」** と **「中（Lapis のユーザー／Agent 権限）」** の二層で分離する。

## 1. 入口認証（Cloudflare Access）

### Web クライアント
- ブラウザが Cloudflare Access を通過して到達したリクエストには `Cf-Access-Jwt-Assertion` ヘッダーが付与される。
- サーバーは以下の条件を **すべて満たす場合のみ** ヘッダーを信頼して自動ログイン／JIT ユーザー紐付けを行う。
  1. `LAPIS_AUTH_TRUST_CF_ACCESS=true`
  2. `LAPIS_CF_ACCESS_TEAM_DOMAIN` から取得・キャッシュした JWKS で署名を検証成功
  3. クレーム `aud` が `LAPIS_CF_ACCESS_AUD` と一致
  4. `exp` / `nbf` が有効
- 条件未達時はヘッダーを無視し、通常の認証フロー（未認証 401）へ倒す。

### Desktop / Mobile / MCP クライアント（確定方針）
- Cloudflare Access 配下の Lapis へ接続する非ブラウザクライアントは、**Service Token** を使用する。
  - `CF-Access-Client-Id`
  - `CF-Access-Client-Secret`
- 保存先:
  - Android: Keystore / EncryptedSharedPreferences
  - iOS: Keychain
  - Desktop: OS Keychain（取得不可環境では警告付きで暗号化設定ファイル）
- 全 HTTP リクエストおよび WebSocket ハンドシェイクのヘッダーへ付与する。
- Cloudflare Access 側が `403` または HTML ログインページを返した場合は、Service Token 無効／期限切れとしてアプリ内に再入力ダイアログを表示する。

## 2. 中の認証（Lapis セッション / PAT）

### 人間ユーザー
- ローカルログイン: `POST /api/v1/auth/login`（パスワードハッシュは Argon2id）
- セッション維持: 短期アクセストークン＋長期リフレッシュトークン（OS 安全領域保存）。API が `401` を返したら自動リフレッシュし、失敗時のみ再ログイン画面へ遷移する。
- Web で Cloudflare Access JWT 検証モードが有効な場合は、ローカルログイン画面をスキップして `external_sub`（`sub` / `email`）で紐付ける。

### AI Agent / MCP / 自動化（PAT）
- 形式: `lapis_pat_<random>`
- 保存: DB には **SHA-256 ハッシュのみ** 保存し、平文は発行レスポンス時の 1 回だけ返す。
- 有効期限オプション: `7d` / `30d` / `90d` / `365d` / `never`
- スコープ: `read` / `write` / `delete` / `admin`

## 3. ノード単位権限・継承ルール

| ロール | 読取・検索・履歴 | 作成・編集・添付 | 削除 | 権限・PAT 管理 |
| :--- | :---: | :---: | :---: | :---: |
| `viewer` | 可 | 不可 | 不可 | 不可 |
| `editor` | 可 | 可 | `allow_delete=true` のみ | 不可 |
| `admin` | 可 | 可 | 可 | 可 |

- **継承:** 親フォルダに付与された権限は配下すべてへ継承する。子ノードに明示エントリがある場合は子側の設定を優先する。
- **Agent 安全デフォルト:** `kind=agent` へ付与する権限はデフォルトで `allow_delete=false` とし、明示許可がない限り削除操作を拒否する。

## 4. 監査ログとシークレット衛生

- `audit_logs` 記録対象: ログイン成功/失敗、権限変更、PAT 発行/失効、ノード削除/復元、MCP ツール呼び出し、バックアップ実行、横連携操作。
- **ログに書かないもの:** ノート本文、パスワード、PAT 平文、`CF-Access-Client-Secret`、セッション JWT。
- デフォルト保持期間: 90 日（`LAPIS_AUDIT_RETENTION_DAYS` で変更）。
