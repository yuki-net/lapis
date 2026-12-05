# Internal specifications

この領域は、利用者向けサイトに公開することを目的としない**実装上の契約と設計理由**を扱います。

- 機能の内部契約と、領域を跨ぐ具体的な責務・依存制約を置きます。全体の判断原則は `../ARCHITECTURE.md`、利用者に見える仕様は `../../sites/docs/` に置きます。
- コードやテストで十分な型、列挙値、ファイル一覧は重複させません。
- 採用済みの不変条件と、未検証の設計案を区別します。
- 内容が増えた領域だけディレクトリを設け、その場合に限って `README.md` を追加します。
- 複雑なバグ調査は、必要なときだけ再現資料と結果を保存し、仕様を水増ししません。

このリポジトリは公開されています。内部仕様であっても機密情報は書かないでください。

- [責務と依存方向](architecture.md): 機能追加時の状態所有・配置判断と依存検査。
- [アプリの同一性と名称定義](app-identity.md): アプリごとの表示名・実行ファイル名・package 名・保存先・クライアント名の定義元と、固定の内部識別子の境界。
- [設定のスコープと所有者](settings.md): 設定値の所有者・保存先・解決順と、設定 UI が定義データから画面を作る規則。
- [パネル外 UI の宣言と配置](chrome.md): バー・メニュー・コマンドの宣言スキーマ、利用者配置、ウィンドウ操作オーバーレイとバー表示制御。
- [パネル内 UI ツリーの宣言と描画](panel-ui.md): パネル中身のノード・バインディング・イベント契約と、宣言ツリーで扱う範囲の境界。
- [拡張・Git・Terminal・パネル UI の境界と逆流ポイント](extension-boundary.md): 拡張の 3 形態、依存ルール、逆流ポイントの全件と解消方針、Terminal の役割分担。
- [認証とセッション](auth.md): Host/Client の認証方式、credential の検証、Session の所有と失効。
- [配布と更新の内部契約](release.md): package・署名付き manifest の schema、インストール layout、データ世代と署名鍵の扱い。
- [リモート接続](remote.md): 信頼境界・QUIC/WebSocket の wire と接続寿命・認証済み Session の契約。Web のブラウザーからの WebSocket 直接接続の制約もここで扱う。

## タスクから探す索引

作業対象の種別ごとの「まず読む文書」です。迷ったら「まず読む」だけをピンポイントで読み、コードやテストで足りることは文書へ焼き直しません。

| タスク種別 | まず読む | 必要なら読む | 備考 |
| --- | --- | --- | --- |
| アーキテクチャ・層・配置 | [全体アーキテクチャ](../ARCHITECTURE.md)、[責務と依存方向](architecture.md) | [Desktop](../../apps/desktop/README.md)、`tools/check_architecture.py` | 配置と依存方向の正本は architecture.md。Desktop Layout は `client/shell/src/layout.rs` の共通 API を使う |
| アプリ名・配布メタデータ | [アプリの同一性と名称定義](app-identity.md) | `protocol/types/`、[配布と更新の内部契約](release.md) | 表示名・実行ファイル名・保存先・クライアント名は app-identity、内部スラッグは固定 |
| protocol / wire 契約 | [protocol](../../protocol/README.md) | `protocol/wire/`、[リモート接続の wire](remote.md) | 公開する request/response/event は `protocol-wire`、transport 固有 DTO は `protocol-wire` |
| Host runtime・正規状態 | [host](../../host/README.md) | [責務と依存方向](architecture.md) | 正規状態と実行資源の寿命は `host/runtime` が持つ |
| transport / QUIC / WebSocket | [リモート接続](remote.md) | `host/`、[protocol](../../protocol/README.md) | QUIC の ALPN は `snowfairy.v0`、TLS 1.3 のみ。ブラウザーは WebSocket（`ws://`）で直結する。直接接続の制約も remote.md |
| 認証・credential | [認証とセッション](auth.md) | [リモート接続の信頼境界](remote.md) | Pairing token と登録済み credential の 2 系統。capability と credential の失効は remote.md |
| 設定 | [設定のスコープと所有者](settings.md) | `protocol/types/`（定義データが正本） | スコープは `User` / `Host` / `ProjectShared` / `ProjectLocal` |
| client 状態 | [責務と依存方向](architecture.md) | [Desktop](../../apps/desktop/README.md)、`client/state/`、`client/runtime/` | 共有 state は `client/state`、設定の解決と保存は `client/runtime` |
| terminal | [責務と依存方向](architecture.md)（terminal の項） | `protocol/types/`、`host/local-terminal/`、`client/terminal-state/`、`client/terminal-ui/`、`host/bundled/terminal/` | バンドル拡張として Host 内部にあり、PTY の寿命は Host の責務 |
| git 拡張 | [external-extensions/git](../../external-extensions/git.md) | [責務と依存方向](architecture.md)（#446 / #491 の経緯）、`external-extensions/git-contract/` | 切り離し可能な native 拡張（package id `snowfairy.git`）。型・状態・UI は拡張領域だけが持つ |
| extensions API | [protocol/extension-api](../../protocol/extension-api/README.md) | [拡張の入口](../../host/extensions-entry/README.md)、[extension-runtime](../../host/extension-runtime/README.md)、[拡張の例](../../external-extensions/examples/external-extension/README.md) | native ABI v1 と WIT v1。署名検証は導入の既定で必須 |
| 拡張の境界・依存追加 | [拡張・Git・Terminal・パネル UI の境界](extension-boundary.md) | [責務と依存方向](architecture.md)、`tools/check_architecture.py` | 依存ルールと逆流ポイントの一覧は extension-boundary.md。検査が強制しない規則もここで判断する |
| CI / 開発コマンド | [CI の検証](../ci.md) | [開発時の起動](../dev.md)、`tools/ci/paths.py` | 変更 path → route の対応の正本は `tools/ci/paths.py` |
| docs / 公開サイト | [sites/docs](../../sites/docs/README.md) | [docs の分類](../README.md) | 利用者に見える仕様はサイト、内部契約はこのディレクトリ |
| 配布・更新 | [配布と更新の内部契約](release.md) | [リリース手順](../releases.md) | manifest や layout の field 一覧は `tools/release/` の実装が正本 |

## 学びの昇格手順

作業中に見つけた観測（不具合の原因、設計上の罠、繰り返し現れる判断）を恒久的な知識へ昇格するときの手順です。**1回の観測だけで共通ルールにはしません。**

1. **観測（事実）**: 何が起きたか・再現条件・実際の挙動だけを記録します。PR や Issue の議論に残すか、複雑なものは再現資料として保存します。
2. **仮説（原因候補）**: 考えられる原因を分けて書き、「確認済み」と「未確認」を分けます。未確認の原因を仕様やルールの根拠にはしません。
3. **昇格**: 別の作業で同じ現象が再現し、その対策が効いたことが確認できて初めて昇格します。昇格先は内容で選びます。
   - 同じ判断を繰り返すなら、ルートの `AGENTS.md` のルールへ
   - 仕様・設計制約なら、このディレクトリの該当する仕様書へ（正本があるならそこを更新し、重複させない）
   - 機械的に検出できる違反なら、`tools/checks/` の検査（入口は `tools/check_architecture.py`）や `tools/lints/` の dylint ルール、回帰テストへ

昇格先が保護パス（ルートの `AGENTS.md` など）になる場合は `reviews` チームの承認が必要です（ルートの `AGENTS.md` の保護パスを参照）。
