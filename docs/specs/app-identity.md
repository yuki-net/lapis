# アプリの同一性と名称定義

アプリ名を変える開発者と、表示名・保存先・クライアント名を参照するコードの所有者が、どこを直し、どこを固定の識別子として残すかを判断するための正本。

## 定義元

アプリごとの表示名・実行ファイル名・package 名・保存先ディレクトリ・クライアント名は `protocol/types/src/app_identity.rs` の `AppIdentity` を正本とする。Desktop / Host / Launcher / Web はそれぞれ別の定数を持ち、現在値が同じでも共有しない。どれか 1 つだけを改名できる状態を保つため。

| アプリ | 定数 | 表示名 | 実行ファイル | package 名 | 保存先 | client_name |
| --- | --- | --- | --- | --- | --- | --- |
| Desktop | `DESKTOP` | `Snowfairy` | `snowfairy` | `app-desktop` | `<LOCALAPPDATA>/Snowfairy` | `Desktop` |
| Host | `HOST` | `Snowfairy Host` | `snowfairy-host` | `host-app` | `<LOCALAPPDATA>/Snowfairy` | なし |
| Launcher | `LAUNCHER` | `Snowfairy Launcher` | `snowfairy-launcher` | `app-launcher` | `<home>/.snowfairy` | なし |
| Web | `WEB` | `Snowfairy Web` | `snowfairy-web` | `host-web` | なし | `snowfairy-web` |

- Windows の `ProductName` は配布物全体の製品名 `PRODUCT_NAME`、`FileDescription` は各アプリの `display_name` を使う。`PRODUCT_NAME` は Desktop の表示名とは独立した定数で、現在は同じ `Snowfairy`。`app-identity` のテストが一致を検査するので、Desktop だけを改名するときは `PRODUCT_NAME` を追従させるかを同じ PR で決める。`PRODUCT_NAME` は全 exe 共通の製品名であり、Web のログイン完了ページの title には使わない（Web は `WEB.display_name` を使う）。
- `client_name` は Host の Hello で名乗るクライアント名で、OIDC の client id ではない。Hello を組み立てるアプリは定義から取る（Desktop は固定値 `Desktop`、Web は `snowfairy-web`）。Web の OIDC client id は起動時に `SNOWFAIRY_WEB_OIDC_CLIENT_ID` で渡す。
- package 名は領域プレフィックス付きの内部 crate 名（`app-desktop` / `host-app` / `app-launcher` / `host-web`）とし、製品名を含めない。表示名と実行ファイル名は `Snowfairy` / `snowfairy`、`Snowfairy Host` / `snowfairy-host` などブランド名を保つ。
- Desktop と Host は現在同じ保存先名 `Snowfairy` を持つ。片方だけ変えると Local Host と Desktop が同じ状態ディレクトリを共有しなくなるため、保存先を変えるときは両方の定義と起動経路を同時に確認する。Launcher の保存先 `.snowfairy`（ホーム配下のディレクトリ名）は拡張 package の拡張子 `.snowfairy`（ファイル名の接尾辞）とは別物である。
- package 名は `Cargo.toml` の `[package]`、実行ファイル名は `[[bin]]` と一致していなければならない。両者は別名でよく、crate 名には領域プレフィックスのみを付け、ブランド名は実行ファイル名に残す。`app-identity` は参照用の定義を持ち、テストが manifest との不一致を拒否する。
- dx（Hot Reload）は `Dioxus.toml` の `application.name` と `bundle.short_description` を独立して使う。`app-identity` のテストが `DESKTOP.display_name` との一致を検査する。生成に寄せるまでの手動箇所であり、改名時は同じ PR で更新する。
- Web の表示名は `WEB.display_name` を正本とし、`apps/web/index.html` の `<title>`、`apps/web/src/main.ts` の `APP_NAME`（ローディング・ログイン画面と Workspace 一覧の `<h1>`・エラー文言はこの定数から組む）、`apps/web-wasm/src/prototype.rs` のプロトタイプ Workspace のルートと README、OIDC のログイン完了ページの title が同じ値を使う。`app-identity` のテストが、title・`APP_NAME` の値・`main.ts` に `APP_NAME` 以外の直書きが無いこと・`prototype.rs` のルートと README が `WEB.display_name` から作られることを検査するため、Web だけを改名したときに旧名が残らない。

## 内部識別子

内部識別子も `snowfairy` 系に統一する。表示名と同じ経緯で旧名称が残ると、どの値を直すべきか分からなくなるため。ここに挙げる値は表示名の定義からは生成せず、各所有者が持つ。値を変えるときは名称変更ではなくプロトコル・保存形式・契約の変更として扱い、それぞれの正本を更新する。

- 拡張コントラクト ID（`snowfairy.core`、`snowfairy.git` など）と拡張 package の ID
- 環境変数名（`SNOWFAIRY_*`）とコマンドラインオプション名
- テーマ ID（`snowfairy.dark`、`snowfairy.white`）と構文テーマ ID（`snowfairy`。受理する別名は `snowfairy.dark` / `snowfairy.light`）
- プロトコル識別子（ALPN `snowfairy.v0`、Host の server name `snowfairy-host`、WebTransport の URL path `/snowfairy` など）
- 拡張 package の拡張子 `.snowfairy`、install layout の `current.json` / `versions/` / `staging/` / `data/`、保存ファイル名（`settings.json`、`session-v1.txt` など）
- Web の `localStorage` key（`snowfairy.*`）と、Host へ送る client kind / client ID のうちプロトコルが定める値
- コマンド ID・view ID・tracing target・named pipe 名などの内部スラッグ（`snowfairy.command.*`、`snowfairy::theme`、`snowfairy-host-bootstrap` など）
- 開発用ツール名（`tools/dev-session` の `tool-dev-session` / 実行ファイル `snowfairy-dev-session`、拡張ホスト実行ファイル `lapis-extension-host`）。アプリの表示名ではない

## 旧名称のまま残す識別子

次は変更側の都合では動かせないため旧名称を残す。動かすときは、ここに書いた前提ごと更新する。

- 改名前に署名・公開した履歴 fixture（`apps/launcher/tests/fixtures/` 配下の package 名、`apps/launcher/src/layout.rs`・`apps/launcher/src/manifest.rs` が参照する `lapis-*.zip` の file 名、中の `lapis.exe`）。manifest の署名と SHA-256 が名前を含むため、名前を変えると fixture が検証を通らなくなる
- `assets/lapis.ico`。ファイル名は `.github/workflows/release.yml` が参照し、内容はアイコン制作（別 Issue）の範囲にある
- 拡張ホスト実行ファイル `lapis-extension-host` と、その path を渡す環境変数 `LAPIS_DEV_EXTENSION_HOST`、git 拡張の fixture を渡す `LAPIS_GIT_EXTENSION_DLL` / `LAPIS_REQUIRE_GIT_FIXTURE`。`tools/ci/routes/` が `--bin` 名と env 名を直接指定しているため、片側だけ変えると CI がその拡張テストを静かに skip する
- リリース署名の key id `lapis-release` と環境変数 `LAPIS_RELEASE_SIGNING_KEY`（`tools/release/cli.py` の `keygen --key-id` と `tools/release/trusted-keys.json`）。key id は署名鍵ファイルの中身に埋め込まれ、そのファイルは GitHub Secret が持つ。repo 側だけ変えると release の署名検証が通らない
- `tools/ci/` と `.github/workflows/release.yml` が内部で使う `LAPIS_POLICY_BASE` / `LAPIS_CI_STATE_DIR`。CI 基盤の設定値であり配布物に現れない
- OIDC の client id（`SNOWFAIRY_WEB_OIDC_CLIENT_ID` などで起動時に渡す IdP の登録値）。運用設定であり、アプリ名に追従させる識別子ではない。テストの sample は表示名に合わせた任意の値を使うが、その一致は要求しない

アプリの同一性は表示名と同じくプロトコル識別子ではない。`client_name` は Host の Hello で名乗るクライアント名で、Desktop は固定値 `Desktop`、Web は `snowfairy-web` を使う。外部 IdP へ登録する client ID や client secret は環境変数・IdP 側の設定であり、この定義の値ではない。

## 旧環境との互換

#488 の決定どおり、旧保存先・旧設定・旧セッション・旧更新 package 形式の移行は実装しない。名称や保存先を変えるときも、旧値からのマイグレーションをこの定義へ追加しない。
