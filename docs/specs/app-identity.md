# アプリの同一性と名称定義

アプリ名を変える開発者と、表示名・保存先・クライアント名を参照するコードの所有者が、どこを直し、どこを固定の識別子として残すかを判断するための正本。

## 定義元

アプリごとの表示名・実行ファイル名・package 名・保存先ディレクトリ・クライアント名は `protocol/types/app-identity/src/lib.rs` の `AppIdentity` を正本とする。Desktop / Host / Launcher / Web はそれぞれ別の定数を持ち、現在値が同じでも共有しない。どれか 1 つだけを改名できる状態を保つため。

| アプリ | 定数 | 表示名 | 実行ファイル | package 名 | 保存先 | client_name |
| --- | --- | --- | --- | --- | --- | --- |
| Desktop | `DESKTOP` | `Lapis` | `lapis` | `lapis` | `<LOCALAPPDATA>/Lapis` | `Desktop` |
| Host | `HOST` | `Lapis Host` | `lapis-host` | `host` | `<LOCALAPPDATA>/Lapis` | なし |
| Launcher | `LAUNCHER` | `Lapis Launcher` | `lapis-launcher` | `lapis-launcher` | `<home>/.lapis` | なし |
| Web | `WEB` | `Lapis Web` | `lapis-web` | `lapis-web` | なし | `lapis-web` |

- Windows の `ProductName` は配布物全体の製品名 `PRODUCT_NAME`、`FileDescription` は各アプリの `display_name` を使う。`PRODUCT_NAME` は Desktop の表示名とは独立した定数で、現在は同じ `Lapis`。`app-identity` のテストが一致を検査するので、Desktop だけを改名するときは `PRODUCT_NAME` を追従させるかを同じ PR で決める。`PRODUCT_NAME` は全 exe 共通の製品名であり、Web のログイン完了ページの title には使わない（Web は `WEB.display_name` を使う）。
- `client_name` は Host の Hello で名乗るクライアント名で、OIDC の client id ではない。Hello を組み立てるアプリは定義から取る（Desktop の接続経路と Local Host の `Desktop`、Web の `lapis-web`）。Web の OIDC client id は起動時に `LAPIS_WEB_OIDC_CLIENT_ID` で渡す。
- Desktop と Host は現在同じ保存先名 `Lapis` を持つ。片方だけ変えると Local Host と Desktop が同じ状態ディレクトリを共有しなくなるため、保存先を変えるときは両方の定義と起動経路を同時に確認する。
- package 名と実行ファイル名は Cargo のビルド入力（`Cargo.toml` の `[package]` / `[[bin]]`）と一致していなければならない。`app-identity` は参照用の定義を持ち、テストが manifest との不一致を拒否する。
- dx（Hot Reload）は `Dioxus.toml` の `application.name` と `bundle.short_description` を独立して使う。`app-identity` のテストが `DESKTOP.display_name` との一致を検査する。生成に寄せるまでの手動箇所であり、改名時は同じ PR で更新する。
- Web の表示名は `WEB.display_name` を正本とし、`apps/web/index.html` の `<title>`、`apps/web/src/main.ts` の `APP_NAME`（ローディング・ログイン画面と Workspace 一覧の `<h1>`・エラー文言はこの定数から組む）、`apps/web/wasm/src/prototype.rs` のプロトタイプ Workspace のルートと README、OIDC のログイン完了ページの title が同じ値を使う。`app-identity` のテストが、title・`APP_NAME` の値・`main.ts` に `APP_NAME` 以外の直書きが無いこと・`prototype.rs` のルートと README が `WEB.display_name` から作られることを検査するため、Web だけを改名したときに旧名が残らない。

## 固定の内部識別子

次はアプリ名の変更に追従させない。値を変える場合は、名称変更ではなくプロトコル・保存形式・契約の変更として扱い、それぞれの正本を更新する。

- 拡張コントラクト ID（`lapis.core`、`lapis.git` など）と拡張 package の ID
- 環境変数名（`LAPIS_*`）とコマンドラインオプション名
- テーマ ID（`lapis.dark`、`lapis.light` など）と構文テーマ ID
- プロトコル識別子（ALPN `lapis.v0`、Host の server name `lapis-host`、WebSocket のプロトコル名など）
- 拡張 package の拡張子 `.lapis`、install layout の `current.json` / `versions/` / `staging/` / `data/`、保存ファイル名（`settings.json`、`session-v1.txt` など）
- Web の `localStorage` key（`lapis.*`）と、Host へ送る client kind / client ID のうちプロトコルが定める値

## 旧環境との互換

#488 の決定どおり、旧保存先・旧設定・旧セッション・旧更新 package 形式の移行は実装しない。名称や保存先を変えるときも、旧値からのマイグレーションをこの定義へ追加しない。
