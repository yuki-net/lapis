# 認証とセッション

Host・Web・Desktop の実装者が、認証方式の追加・変更時に判断するための正本。

> Mobile 実装は Issue #498 で一時削除中。以下の Mobile に関する記述は削除前の設計で、現行実装には無い。

## 役割

| 主体 | 役割 |
| --- | --- |
| Host | Resource Server。credential を検証し、Workspace への Session を発行する。 |
| Web / Desktop | Client。初回は Pairing token、以後は Host が発行した credential で認証する。 |

- Web は Host 以外の URL を設定しない。認証に使う値は Host の招待が配る。
- Host は Cookie を受け付けない。認証は transport handshake 後の `AuthRequired` と `ClientMessage` で行う。
- `AuthRequired.methods` は `Token` だけを並べる。

## 認証方式

認証は「初回の Pairing token」と「登録済み credential」の 2 系統だけを持つ。

### Pairing token（初回）

- Host の所有者が招待を発行し、信頼できる経路で Client へ渡す。token は 1 回限りで、有効期間は `pairing_lifetime` に従う（独立 Host の招待は 1 時間、managed Host は 5 分）。
- Client は `ClientMessage::Pair` で Hello と token を送る。
- Host は token を消費し、`ServerMessage::Paired` で credential（ID と secret）と Session を返す。
- credential は SQLite に保存し、Host は secret の digest だけを保持する。

### 登録済み credential（再接続）

- Client は `ClientMessage::Authenticate` で credential と Workspace を送る。
- `workspace.switch` を持つ credential は Workspace に固定せず、接続ごとに接続先を選ぶ。持たない credential は pairing 先へ固定する。
- Workspace 省略時は固定先、無ければ Host の primary Workspace を使う。
- 期限切れ・失効・Host 不一致の credential は `UNAUTHORIZED` / `CREDENTIAL_EXPIRED` / `HOST_MISMATCH` で拒否し、Client は再ペアリングする。

## Host の検証

- credential の secret は digest との定数時間比較で検証する。secret そのものは保存しない。
- credential は発行時の Client ID・capability・接続先 Workspace に束縛する。束縛と違う要求は `UNAUTHORIZED` で拒否する。
- 検証失敗は `UNAUTHORIZED` で接続を閉じる。失敗理由の詳細を Client へ返さない。

## 設定

Host の認証設定は次の値だけを持つ。

- `pairing_lifetime`（招待 token の有効期間）
- `credential_lifetime`（credential の有効期間）

## Session と失効

- Host は Session ID、Workspace、capability、期限、発行元 credential を所有する。
- credential の期限が Session の期限を兼ねる。切断だけでは Session を破棄しない。明示的な logout、期限切れ、Host の停止で破棄する。
- Client の再読み込み・再接続では保存済み credential で認証し直す。Cookie は使わない。
- pairing で接続した Device は承認済みとして登録する。招待の受け取り自体が所有者の承認だから、承認待ちの Device は作らない。承認待ちのまま保存された Device は、承認されるまで接続を拒否する。
- 新しい認証方式を追加した場合、旧方式の pairing token と credential は同じ変更で削除する。互換期間を設けず、旧方式の受理コードを残さない。
- Session のローテーションは行わない。Session ID は接続ごとに発行し、Host の再起動で全 Session を破棄する。再接続時は同じ credential から新しい Session を発行する。
- Device / credential の失効は Host の標準入力（`devices` / `approve` / `revoke-device` / `revoke`）で行う。Desktop / Web に管理 UI は置かない。失効は次の要求から反映し、接続中の Session も同時に破棄する。

## 開発・テスト

- Pairing token と credential の両方で、接続・再接続・失効・capability 拒否をテストする。
- 認証の検証は socket を使わない `host-remote` の単体テストで行い、実通信は `cargo test -p host-remote --test quic_live` が持つ。
- 実環境の資格情報や秘密鍵はリポジトリへ置かない。

## 非対象

- 外部 IdP（OIDC / OAuth / SAML）による認証。アカウント連携の運用設計が固まるまで実装しない（Issue #559 で先行実装を削除した）。
- Implicit flow、Password grant、Form post response mode。
- Cookie による Session 継続。
- Host 自身が IdP になること。
