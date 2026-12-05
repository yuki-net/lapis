# 責務と依存方向

機能を追加・移行する開発者が、状態の所有者と配置先を判断するための正本。

アーキテクチャ検査（入口は `tools/check_architecture.py`、実装は `tools/checks/`）は crate 間の依存方向に加え、クレートの配置（領域直下 1 階層）と package 名の規約、共通型領域（`protocol/`）での表示言語データの読み込み・埋め込み、Desktop Layout の旧識別子、Feature からの viewport / user-agent / file_dialog 参照、Feature のスクロール直書き、crate をまたぐ同名の公開型、crate 外への `#[path]` 直接参照、未登録の拡張ディレクトリを検査する。同名型を新たに増やす場合は重複として拒否される。

| 領域 | 所有するもの | 所有しないもの |
| --- | --- | --- |
| `apps/desktop/`（crate `app-desktop`） | Desktop の起動 entry・Composition Root・OS ネイティブの window 操作（`apps/desktop/src/window_platform.rs`） | 共通 UI の Window / Panel 実装、Host 上の実行資源 |
| `apps/persistence/`（crate `app-persistence`） | Desktop の Conversation・Window 表示状態・設定の保存 | Backend の実行資源の復元・再起動 |
| `client/state/`（crate `client-state`）・`client/ui/`（crate `client-ui`） | Client の Feature 実装、Resource への配線、表示 cache、同期通知の platform adapter（`SessionViewHandle` / `SyncNotifications`）、拡張を呼ぶ汎用 port（`ExtensionDispatch`）と拡張の継ぎ目（`client-ui::composition`） | Host 上の実行資源、共通 Window / Panel の実装、個別拡張の実装 |
| `client/runtime/`（crate `client-runtime`） | Client の worker（`ClientWorker` / `ResponseGate`）、設定の保存と購読（settings coordinator / sources）、拡張宣言の読み込み状態 | Feature の画面、Host の正規状態、同期通知の受信経路（`client/state` の port を呼ぶだけ） |
| `client/shell/`（crate `client-shell`） | Window / Panel / Tab の状態、Dock 配置、Shell の描画。OS API は `platform::NativeWindowAdapter` の境界越しにだけ使う | Feature の実装、Host の正規状態、OS 固有処理の実装 |
| `client/ui-kit/`（crate `client-ui-kit`） | 共通 Widget、Theme / Token、通知の表示基盤、本体の表示言語データと Localizer、同梱フォント（Cascadia Mono）とアイコン・テーマのアセット | Feature 固有の画面、Host の判断、言語コード・解決契約の正本（`protocol/types`） |
| `client/ui/src/devtools/` | 開発時のみ使う Inspector・診断 UI（debug・非 wasm の client-ui が crate 内 module として持つ。他領域のソースを `#[path]` で読み込まない） | 製品の画面構成、Host の正規状態 |
| `client/terminal-state/`（crate `client-terminal-state`）・`client/terminal-ui/`（crate `client-terminal-ui`） | Terminal の Client 実装（#492）。`client-terminal-ui` は `client-ui` が内部で `features::terminal` として参照し、`client-terminal-state` は利用側が直接参照する。どちらも画面モデル・描画エンジンを所有せず、共有 crate を参照する | Client の Window・Panel・Tab の正規状態、PTY 実装と Host 側セッションサービス、画面モデル |
| `apps/web-wasm/`（crate `app-web-wasm`） | Web の Wasm entry（ページ起動、Host 接続、prototype backend） | Desktop と共通の UI 実装、Host の正規状態 |
| `apps/web/` | 配信ページ（HTML / TypeScript）とブラウザー結合テスト（`apps/web/tests/`） | Wasm entry の crate、Host の正規状態 |
| `apps/launcher/`（crate `app-launcher`） | staging 済み package の適用と本体の起動、および検証・staging の共通実装 | 更新モードの設定、同意の判断、アプリの実行 |
| `protocol/types/` | アプリ共通の Transport 非依存の値・ドメイン規則・port。crate `protocol-types` のモジュール（`app_identity` / `document` / `workspace` / `workbench` / `settings` / `terminal` など）として持つ | GPUI、通信、外部プロセスの具体実装 |
| `protocol/types/src/extension_ui/` | 拡張が公開する UI 宣言の語彙（配置・表示名・アイコン・表示条件、`UiContribution` / `FeatureDescriptor`） | GPUI の View・Entity 生成、表示状態の解決、Feature の実装 |
| `protocol/wire/` | request/response/event、revision、認可可能な操作契約と transport 固有 DTO。crate `protocol-wire` のモジュールとして持つ | OS 実装、Client の画面構成 |
| `external-extensions/git-contract/`（crate `ext-git-contract`）・`git-adapter/`（`ext-git-adapter`）・`git-native/`（`ext-git-native`、package id `snowfairy.git`）・`git-ui/`（`ext-git-ui`）・`git-state/`（`ext-git-state`） | Git 拡張の契約（値・操作・状態 DTO と `GitConnection` port）、git CLI 実装、native 拡張プロセスの実行コードと package 宣言、Client UI、Client 状態（拡張ディスパッチの client adapter と `GitSession`）。本体・entry はこの領域を参照しない（#576） | 拡張の実装判断、Client の画面構成 |
| `apps/extensions/`（crate `app-extensions`） | 導入する外部拡張の Client 実装の組み立て（`client-ui` の `composition::ClientExtension` 実装と、Desktop / Web の接続 adapter）。entry の代わりに `ext-*` を参照する唯一の場所 | 共通 UI の実装、Host の実装、拡張の内部判断 |
| `protocol/types/src/terminal/` | Terminal の値・wire DTO（状態・delta・入力・snapshot）と `TerminalBackend` port の正本 | PTY 実装、Client の Window・Panel・Tab の正規状態 |
| `protocol/terminal-renderer/` | Host と Client が共有する画面モデル（crate `protocol-terminal-renderer`）。PTY bytes を画面へ反映するネイティブエンジンと、wasm でもビルドできる portable エンジンを cfg で分ける。PTY・セッションは所有しない | PTY 実装、Host のセッション判断、Client の画面構成 |
| `host/bundled/` | バンドル拡張の同梱 package 宣言（`terminal/` の `extension.json` / `contributions.json` / `views.json`。設定・翻訳・表示。#462 で `extensions/terminal/` から移動し、ディレクトリごと廃止した） | 実行時の挙動（Host の組み込みが持つ）、Client の画面モデル・状態、PTY 実装 |
| `client/core/`（crate `client-core`） | Client 共通の非同期要求・応答照合と接続世代、Host への QUIC 接続・自動再接続・購読配布。#493 で protocol から移し、#549 で Host 側 transport にあったクライアント接続処理を移した | UI、具体的な Host の server 実行 |
| `host/runtime/`（crate `host-runtime`） | 正規状態、操作の直列化、購読・revision・実行資源の寿命。Workbench / Document / Workspace / Auth の値・検証・port は `src/domain/` のモジュールとして持つ（#494） | Window、Panel、focus |
| `host/platform/`（crate `host-platform`） | FS、検索、Workspace / Workbench の永続化、credential、Host 同一性（証明書・DPAPI）のローカル実装。独立したプロセスを持たないため 1 crate のモジュールとして持つ（#494） | 画面の判断、正規状態の所有 |
| `host/local-process/`（crate `host-local-process`） | OS プロセスの spawn・計測・終了と PTY の実行境界 | 画面の判断、Terminal のセッション判断 |
| `host/local-terminal/`（crate `host-local-terminal`） | Terminal の Host 実装。セッション判断・Workspace ごとの状態・PTY port 配線をモジュールで持つ | Client の画面モデル、Client の Window / Panel / Tab の正規状態 |
| `host/extension-runtime/`（crate `host-extension-runtime`） | 別バイナリ `lapis-extension-host` と wasm / native 拡張の実行 | Host の正規状態、画面の判断 |
| `host/extensions-entry/`（crate `host-extensions-entry`） | 拡張の入口（導入済み拡張の目録・状態、`.snowfairy` package の読み込み・互換照合・署名検証、package と拡張データの置き場所） | Wasm ランタイム上での実行、画面の判断 |
| `host/remote/`（crate `host-remote`）・`host/web/`（crate `host-web`） | 認証・wire・接続と共通 Runtime への配送、Web ページ配信 | 独立した Workspace/Document 正本 |
| `host/app/`（crate `host-app`） | Runtime と具体実装の組み立て、開始・終了 | UI |

> Task 機能は #443 part 2 で Host 側（domain / runner / 永続化 adapter / wire 操作・capability）から、#444 で Client 側（Task UI・TaskSession・`protocol/types/task`）からも削除済みで、再設計待ちです。

### バンドル拡張と切り離し可能な拡張（#456）

- バンドル拡張（現時点では Terminal）は Host と一緒にコンパイルされ、Host 内部に配置される。物理ディレクトリ `extensions/terminal/` は #462 で廃止済み。最終的な配置は #492 で確定した: 契約は `protocol/types`（#459）、共有する画面モデルは `protocol/terminal-renderer`、Host 実装は `host/local-terminal/`（crate `host-local-terminal`、#460/#492、ディレクトリ名は #494 で統一）、Client 実装は `client/terminal-state/`（crate `client-terminal-state`）と `client/terminal-ui/`（crate `client-terminal-ui`）（#461）、同梱 package 宣言は `host/bundled/terminal/` とセッション操作 DTO は `protocol/types/src/terminal_session_api.rs`（#462）。Shell は Terminal の内部型を参照せず、保存する Resource は `protocol_types::extension_ui::PersistedResource` として所有機能が種別と payload を決める。
- バンドル拡張は拡張ストア（目録）に表示されるが、取り外し（uninstall）はできない。更新は同梱 package の規則（`InstallPolicy::BundledUpgrade` による版の更新のみ）に限る。
- バンドル拡張の UI 宣言（`extension.json` / `views.json` / `contributions.json`）は `host/bundled/<name>/` に置き、他の拡張と同じ拡張スキーマ・同じ登録経路で扱う。スキーマは変えない。
- 対して Git のような切り離し可能な拡張は Host 非依存であり、Host はその拡張なしでも成立する（#446）。同梱（bundled）にはせず、`external-extensions/git-native/` の package（id `snowfairy.git`）として導入する。
- #446 part 1 の暫定だった `host/git-host/`（crate `local-git-host`）と `host::git_port` の glue は part 2 で削除済み。さらに #491 で Host の橋渡し層と Host 側の Git 状態を削除した。Host は Git の型・状態・実行を持たず、Git UI の client 実装が `host.extensions.dispatch` と `extension.event` だけを使って Git 拡張（id `snowfairy.git`）と通信する（`docs/specs/remote.md` 参照）。`protocol/wire` に `git.*` の操作・DTO・event は無い。Host が知るのは、dispatch の capability 対応と、互換の `host.worktree_path` が使う worktree 応答の形だけである。
- #446 part 3 で git 拡張は native 拡張として package 化された（`external-extensions/git-native/`。git は fs / process を要するため wasm ではなく native とし、platform ごとの image をビルドする）。#491 で `workspace.git.read` / `workspace.git.write` は拡張 package の能力承認と Session の capability の両方で確認し、`host-app` の `dispatch_extension` が `git.v1.*` 操作ごとに承認を確認する。`git.v1.action` は payload の action が read-only かで read / write を分ける。実 git を使う統合テストは extensions route に置き、Host / Desktop の CI では実 git を実行しない。
- 理由: リモート接続において Terminal のセッション・PTY の寿命は Host の責務であるため、Terminal はコア機能として Host 内部に残す（#456）。

## 配置の判断

状態とリソースの所有原則は [全体アーキテクチャ](../ARCHITECTURE.md) を参照する。追加実装の具体的な配置は次のとおり。

1. 値・規則・port は models、通信に公開する契約は protocol、操作判断は application。
2. 外部環境に触れる具体実装は infrastructure。認証や wire は transport。
3. 実際の所有・寿命の境界がなければモジュールで分割する。空 crate や転送だけの層を作らない。

### クレート配置と命名（#522）

- クレートは `apps/` / `client/` / `host/` / `protocol/` / `external-extensions/` / `tools/` の領域直下 1 階層に置き、1 ディレクトリ = 1 クレートとする。クレートの入れ子と、クレートを包む中間フォルダを作らない。
- package 名は `<領域プレフィックス>-<フォルダ名>` に統一する。接頭辞はアプリ本体 `app-`、Client `client-`、Host `host-`、共通型・通信 `protocol-`、外部拡張 `ext-`、ツール `tool-`。アプリ本体の crate 名にブランド名を含めず、実行ファイル名だけブランド名を保つ。
- `apps/web/`・`apps/mobile/`・`host/bundled/`・`external-extensions/examples/`・`external-extensions/language-ja/` は Cargo package ではないため、これらを含む領域は glob にせずクレートを明示列挙する（`client/*` と `protocol/*` は全ディレクトリがクレートなので glob のまま）。
- 外部拡張は拡張単位の中間フォルダを作らず、`external-extensions/<拡張名>-<役割>/` にフラット化する（Git は `git-contract` / `git-adapter` / `git-native` / `git-ui` / `git-state`）。native package は `git-native/extension.json` と `git-native/native-build.json` を同じディレクトリに置く。workspace 解決を 1 階層に保ち、Dependabot の glob 制約にも依存しないため。
- クレートの入れ子・命名規則は `tools/checks/crate_layout.py` が検査する（#523）。例外は `tools/architecture-exceptions.json` への明示的な登録だけを認め、package 名の規約にだけ適用する（入れ子と未登録領域は層を決められないため例外にできない）。使われない登録が残っていれば検査は失敗する。

### protocol のクレートとモジュール境界（#493）

- アプリ共通の値・規則・port は `protocol/types`（crate `protocol-types`）のモジュールで分割する。通信契約は `protocol/wire`（crate `protocol-wire`）が `protocol-types` に依存し、request/response/event と transport 固有 DTO を持つ。逆方向の依存は作らない。
- 画面モデルのようにターゲット固有の重い依存（vt100 / wezterm）を持つものは `protocol/terminal-renderer` として分ける。値と実装の境界が crate のまま必要な例として残す。
- 拡張の公開契約（WIT / Native ABI / UI 宣言）は実装を持たない契約なので protocol に置く。配置の最終判断は外部拡張整理 Issue（#500）に委ねる。
- クレート内のモジュール境界は依存検査で強制しない。アーキテクチャ検査は crate 間の層と、crate および統合 crate 内のモジュールをまたぐ同名公開型を検査し、モジュール分割はコンパイル時の参照とレビューで保つ。

### client のクレート構成と OS 境界（#495）

- `client/` 配下は役割単位の 8 crate に固定する。`client/core`（共通通信の要求・応答照合）、`client/state`（GPUI 非依存の Client 状態）、`client/runtime`（worker・設定購読・拡張宣言の読み込み）、`client/shell`（Layout / Tab / Window のプレゼンテーション）、`client/ui`（Feature 画面）、`client/ui-kit`（Widget / Theme / Asset）、`client/terminal-state` / `client/terminal-ui`（Terminal の Client 実装）。
- `client-state` は GPUI に依存させない。`client-runtime` / `client-shell` / `client-ui` は GPUI を使ってよいが、`client-state` への依存方向を逆転させない。
- Wasm と Desktop の境界は crate ではなく cfg と注入で持つ。`client-shell` は OS API を直接参照せず、`platform::NativeWindowAdapter` を起動時に受け取る。Desktop entry（`apps/desktop/src/window_platform.rs`）が Windows 実装を登録し、未登録の wasm / 非 Windows は座標変換とネイティブ drag preview を行わない。`client-shell` / `client-runtime` / `client-state` / `client-core` / `client-ui-kit` の `windows` / `raw-window-handle` 依存は `tools/checks/dependency.py` が拒否する。debug の Inspector / native smoke は `client-ui` の cfg 付き module に残るが、製品の window 操作を行うのは Desktop entry の adapter だけである。
- UI アセット（アイコン・フォント・テーマ）は `client/ui-kit/assets` と `client/ui/assets` に残す。Web も Desktop と同じアセットを読む。
- ディレクトリは `client/<役割>` の 1 階層に揃え、workspace は `client/*` の glob で列挙する。package 名は `client-<フォルダ名>`（`client-ui-kit` / `client-terminal-state` / `client-terminal-ui`）とし、Desktop 専用を意味する `desktop-*` は使わない。Terminal の Client crate も同じ階層へ平坦化し、workspace の `exclude` は `vendor/` だけにした。
- クレート内のモジュール境界は依存検査で強制しない。アーキテクチャ検査は crate 間の層方向と、crate および統合 crate（`protocol-types` / `protocol-wire`）内の同名公開型を検査し、Client のモジュール分割はコンパイル時の参照とレビューで保つ。

### `protocol/types` の集約方針

- ID は `protocol/types` に集約する（`ProjectId` / `WorkspaceId` / `ConversationId` / `DocumentId` / `TaskId` / `ExecutionId`）。複数機能が同じ ID を参照するため、機能別 crate へ分散させない。（`TaskId` / `ExecutionId` は現状 Git Worktree の ID として残る。Task 機能は #443/#444 で削除済み）
- 表示言語の責務は分離する。`protocol/types` の `localization` は言語コード（`LocaleId`）・メッセージキー（`MessageId`）・現在言語の取得とフォールバック解決の公開契約（`ActiveLocale` / `resolve_with_fallback`）・言語パックの検証型だけを持ち、アプリ本体の翻訳文言データは埋め込まない。本体の同梱文言（`assets/locales/*`）と `Localizer` は `client/ui-kit/src/localization` が所有する。外部拡張は自分の locale pack を `ExtensionLocalizations` に登録して保持し、解決時はアプリが公開する現在言語コードと既定言語へのフォールバック規則を使う。未訳は選択言語→拡張/本体の既定言語→メッセージ ID の順で解決する。この分担は `tools/checks/dependency.py` が検査し、共通型領域での言語リソースの読み込みと言語パックのデータ埋め込みは失敗する（#523）。
- アプリの表示名・実行ファイル名・package 名・保存先・クライアント名は `protocol/types` を正本とする。Desktop と Host は別アプリとして別の定数を持つ。拡張コントラクト ID・環境変数名・テーマ ID・プロトコル識別子は固定の内部識別子であり、アプリ名変更に追従させない（[アプリの同一性と名称定義](app-identity.md)）。
- 状態・値・エラーは各機能の domain crate（`document` / `workspace` / `workbench` / `settings` など）が所有する。Git は `external-extensions/git-contract` が正本を持つ。機能をまたぐ移動は、複数 crate が同じ型を必要とする場合だけ行う。
- 拡張へ自己完結させる機能は、型・port を自分の contract crate が正本として持つ。Terminal は値・wire DTO と `TerminalBackend` port を `protocol/types` が正本として持つ。正本が二重にならないよう、移動は正本の移送と同じ PR で完結させる。
- Host と Client の双方が参照する画面モデルは、値の crate に実装を混ぜず、`protocol/terminal-renderer` のように分離した crate に置く。Terminal はバイト列を画面へ反映するエンジンだけを共有し、PTY・セッション・画面構成は Host または Client の実装が持つ。
- 自己完結した拡張は `external-extensions/<機能>-<役割>/` の 1 階層に置く。`contract` は契約、`host` は Host 側の正規状態、`adapter` は OS に触れる具体実装、`assets` は拡張が配布する固定データを持つ。役割を追加するときは、その領域の README に「誰が何を判断するために置くか」を書いてから増やす。層の意味は拡張の中でも変えない（`-host` は runtime、`-adapter` は infrastructure として依存検査する）。未登録の役割のディレクトリへ crate を置くと依存検査がエラーになる。
- port（`WorkspaceRepository` / `TerminalBackend` / `WorkspaceSearchBackend` / `DocumentRepository` / `WorkbenchConnection` / `SettingsRepository`）は、実装ではなく利用側が正本を持つ crate に置く。`TerminalBackend` は `protocol/types`、それ以外は `host/runtime` の `domain` モジュールが持つ。Git の port（`GitBackend` / `GitConnection`）は `external-extensions/git-contract` が持ち、Client 側の worktree 切替は `client/state` の `WorktreeEnvironments` を経由する。実装は `host/*`（Terminal は `host/local-terminal/`）、および自己完結した拡張の `external-extensions/<機能>-host` / `external-extensions/<機能>-adapter` が持つ。（Task の port・値型は #443 part 2 と #444 で削除済み）
- 追加の集約は行わない。`host-*` 配下は #494 で役割単位（Runtime / local platform / process / terminal / extension runtime）まで統合済みで、これ以上まとめると独立した寿命やプロセス境界が失われる。

### `host/application` を独立させない

- 操作の判断は `host/runtime/`（crate `host-runtime`、`state` / `operations` / `state/*`）が持ち、`host-runtime` を application とみなす。`host/application` は作らない。
- 理由: 判断と正規状態が同じ lock と寿命を共有しており、crate を分けると状態の受け渡しだけの層が増える。ドメイン値・検証・port も #494 で `host/runtime/src/domain/` のモジュールへ統合した。
- 将来、外部 I/O を伴わない純粋な判断が増え、`host-runtime` から独立した寿命を持つ場合だけ再検討する。

### Runtime を分割しない

- `host/runtime` は Workspace / Session / Event / revision を1つの正本として持ち続ける。Document・Terminal・Workbench は状態と request 処理を `host/*` と `state/*` に分けたが、正規状態の所有者は Runtime のままとする。
- 理由: request の直列化、event 連番、revision 比較が同一の正本に依存しており、プロセス内で分割すると整合性の担保が通信境界へ移る。

### `host/gateway` を作らない

- Web は Host と同一プロセスに同梱せず、Client が Host へ直接接続する現行構成を維持する。`host/gateway` は作らない。
- 理由: gateway が必要になるのは複数 Host の集約やブラウザーからの認証終端を分離する場合であり、現時点の Web は Host の WebSocket と Remote transport で要件を満たしている。
- 複数 Host の集約や TLS 終端の分離が必要になった時点で、`host/gateway` の新設を別途判断する。

## Runtime と接続の契約

- Local Host実行ファイルの選択はDesktopのComposition Rootが行う。既定はDesktopと同じ出力先とし、`--local-host-executable` の明示指定はLocal接続へ注入する。開発launcherがビルドを準備し、UIやBackendに開発ツールの出力先探索を持ち込まない。
- Host が登録した Workspace ごとに Runtime が Document の内容・revision・undo/redo、Terminal の出力・状態を所有する。Client の Document は表示 cache であり、編集は revision を指定して正本へ送る。Git の状態は拡張が所有し、Runtime は持たない。（Task の操作範囲は #443 part 2 で削除済み・再設計待ち）
- 埋め込み接続と Remote は同じ request/response/event と Runtime を使う。Transport は認可と配送を担い、別の正規状態を作らない。
- Git の実行・監視・状態 cache は Git 拡張が所有する（#491）。Runtime は Git の操作・状態・型を持たず、Workspace snapshot にも Git を含めない。Client の Git UI は `host.extensions.dispatch` を呼び、状態は拡張の `extension.event` から更新する。
- Git の外部 I/O は拡張プロセスで実行する。Host は dispatch 前に Session と Workspace の対応だけを検証し、payload に Workspace の `root` と `workspace_id` を補う。他 Workspace や Document・Terminal の更新を Git の完了待ちにしない。
- Worktree の公開操作は Workspace・Worktree の ID を指定する。Client は Host の絶対 path を知らず、`host.worktree_path` が必要な場合だけ Host が `git.v1.worktree` の結果から path を解決して返す。Worktree ID は Git 拡張が発行する。
- Document の close や接続切断は attachment の解除であり、未保存内容・履歴・Terminal・Agent の終了ではない。実行終了には明示的な終了操作が必要。
- Document の古い revision は拒否する。保存済みの Client 表示状態を復元しても、すでに存在する正規 Document の新しい内容を上書きしない。正規内容と復旧用 draft が異なる場合は、draft を別の未保存文書として保持する。
- Workspaceの共有Workbench表示状態はHostのRuntimeが所有する。更新時は取得済みrevisionを指定し、不一致なら現在値を返して変更しない。更新通知は同じWorkspaceの購読者へ、Clientのローカル保存完了を待たずに配信する。未登録状態と既定表示を区別し、書き込みには専用capabilityを要求する。管理Hostと保存先を指定した独立Hostでは状態を永続化する。
- 状態ディレクトリを持つHostは登録済みWorkspaceのIDとHost内pathを保持し、再起動時に復元する。利用できないpathや識別が一致しない記録は消去せず、該当Workspaceを復元できないことを通知する。Host内pathはWorkspace一覧のwire応答へ含めない。
- 共有Workbenchの文書表示状態はWorkspace ID、Workspace相対path、文書ID、表示位置と復旧draftで表し、Client固有の絶対pathを含めない。Hostは別Workspaceの状態を拒否する。旧形式からの変換に失敗した場合は元の保存値を保持する。
- 旧ClientがWorkbench更新で文書表示状態を省略した場合、Hostは保存済みの文書状態を保持する。新Clientは変更しない値も含めて明示し、`null`を指定した場合だけ文書状態を消去する。
- WorkbenchのClient側状態遷移は同期・非同期の通信方式で共通とする。送信失敗、処理の中断、競合、不正な更新応答では未確定値を保持し、競合時のHost状態と分けて扱う。Hostの状態を採用して未確定値を破棄する操作と、ローカル値の再送は明示的に行う。
- 送信応答が失われた後に再取得した正本が未確定値と完全に一致し、確定済みrevisionの直後である場合は、その値を確定する。それ以外の新しい正本は競合として保持し、未確定値を上書きしない。
- Workspace を開いている Client 間で共有する view state（開いている Document と表示位置）は、Workbench の revision 付き更新とは別の Session 単位 channel とする。Host の Workspace 状態が正本で、同時更新を直列化して last-writer-wins で置き換え、マージはしない。参加した Client は snapshot を取り、以後は置き換え用の最新値を受ける。参加者がいない間は event を発行せず、Workspace を閉じた Session へは配らない。
- 重なる Workspace grant から同じ canonical path を別の Document として開く操作は競合として拒否する。別 Workspace の内容を暗黙に共有して認可範囲を広げない。
- Terminal の出力は Workspace の event（`terminal.output`）として購読中の全 Session へ配る。購読の欠落は `terminal.attach` の snapshot と revision で回復する。一時的な通信失敗を実行終了とみなさず、出力の置換 snapshot と追記イベントを区別する。

## Resource Manager（管理下プロセスの計測）

- 対象は Host / Desktop が自ら spawn した root PID と、その PID から辿れる子孫だけとする。OS 全体の一覧や、Snowfairy 外で起動された同名プロセスを列挙・終了しない。
- Host と Desktop はそれぞれプロセスレジストリをローカルに持つ。Host のレジストリは Host 自身と Host が起動した Terminal などの root を、Desktop のレジストリは Desktop 自身と Desktop が起動した root を所有する。Remote Host から Desktop 側の root は操作できない。
- レジストリは root ごとに Workspace と所有元（Terminal 等）を保持する。Terminal 内の Agent CLI は Terminal の子孫として扱う。
- PID 再利用は、登録時に取得した OS のプロセストークンで判定・終了する。Windows はプロセス handle を登録時に開いて作成時刻 FILETIME（100ns 精度）を保存し、終了時も handle から作成時刻を検証して `TerminateProcess` をその handle に対してだけ打つ。Linux は登録時に `pidfd_open` した pidfd を保持し、`pidfd_send_signal(pidfd, 0)` で生存確認、`pidfd_send_signal(pidfd, SIGKILL)` で終了する。どちらも終了時に PID を再解決しないため、登録前・確認後から kill までの PID 再利用で別プロセスを終了する競合がない。トークンを取得できないプロセスは所有対象にしない（fail-closed）。macOS などその他のプラットフォームは開始時刻の照合のみで、確認後から kill までの PID 再利用を検出できない残存リスクがある。
- 開始識別子は壁時計の変更で値が変わらないもの（Linux は boot 相対の開始 ticks、Windows は作成 FILETIME、その他は OS が記録した作成時刻）を使い、表示用の開始時刻と同一性判定は別の値として扱う。
- 終了操作は接続中の Workspace に属する root だけを対象とし、root とその子孫を OS のプロセスツリー単位で終了する。子孫の列挙は root のトークンが生存している間だけ行う。Windows は `taskkill /T` を使わず、列挙した子孫ごとに handle を開いて作成時刻を検証してからその handle で終了する（列挙と handle 取得の間の同一秒内の再利用は残存リスク）。Linux は子孫ごとに pidfd を開き、`pidfd_open` 前後の `/proc/<pid>/stat`（starttime と ppid）を照合して一致したものだけをその pidfd で終了する。プロセスグループは spawn 側で独立させていないため `kill(-pgid)` は使わない。Host / Desktop 自身は終了対象にしない。所有外の root ID は存在の有無を区別せず拒否する。
- Worktree の破棄は実行資源の使用中判定と新規起動を共通ガードで直列化する。拡張が起動した PTY については起動時の作業ディレクトリを検査し、実行中なら破棄を拒否する。破棄中はその配下での新規 PTY 起動を拒否する。プロセスが後から変更した作業ディレクトリの追跡は未対応。
- `workspace.execute` の `Processes` / `TerminateProcess` を使い、Local / Remote で同じ意味にする。読み取りは `workspace.process.read`、終了は `workspace.process.control` を要求する。
- 一覧取得は Resource Manager 専用の worker で行い、Document の編集・保存と直列化を共有しない。

## 設定の所有境界

- 設定値の所有者は `User` / `Host` / `ProjectShared` / `ProjectLocal` のスコープで表し、項目ごとに保存を許すスコープは `protocol/types` の定義データが決める。優先順位・保存形式・UI の組み立て規則は [設定のスコープと所有者](settings.md) を正本とする。
- 共有 state と解決済みの実効値は `client/state` が所有する。Feature は解決結果だけを読み、Feature ごとに設定 cache を作らない。
- 設定の保存は Feature の描画・入力処理から直接行わず、`SettingsCoordinator` の worker へ渡す。

## Desktop の更新境界

- 更新の適用は `apps/launcher/` が行い、Desktop の Composition Root と状態を共有しない。更新の検出・download・同意はアプリ側の責務であり、launcher は `staging/` と `current.json` の契約だけを使う（[配布と更新の内部契約](release.md)）。
- アプリ側の更新は `apps/desktop/` が所有し、manifest の取得・検証・staging は launcher の library を共用する。状態は `client/state` の `UpdateWatch` / `UpdateController` で共有し、UI は描画と操作の入口だけを持つ。data 世代の決定は `app/` の `install.rs` が行い、Feature から layout を直接読まない。

## 拡張の入口

- `host/extensions-entry/`（crate `host-extensions-entry`）は拡張の入口として、導入済み拡張の目録と状態、`.snowfairy` package の読み込み・互換照合・署名検証、package と拡張データの置き場所を持つ。「配布・販売」を意味する `store` は使わない。Wasm component の実行は別プロセスの `host-extension-runtime` が担当する。
- 目録（`<state>/extensions/catalog.json`）・package・journal による中断復旧の詳細な契約は `host/extensions-entry/README.md` を正本とする。署名検証はリリース署名（[配布と更新の内部契約](release.md)）と同じ Ed25519 の規則を使い、信頼鍵は Host の `<state>/extensions/trusted-keys.json` で管理する。明示的なローカル開発モード以外では未署名 package を許可しない。

## 依存の検査

`python tools/check_architecture.py` は `cargo metadata --locked --no-deps` の全 workspace member と全 dependency（dev/build/target 条件を含む）を検査する。
許可行列は `tools/checks/dependency.py` が実行上の正本。models は models のみ、protocol は models、application は models、runtime は application/models/protocol、infrastructure は application/runtime/models、transport は runtime/protocol/models へ依存できる。各層内の依存も許可する。
Desktop の Composition Root は `apps/desktop/` として具体実装を組み立てる。Client 側の crate（`client/state`・`client/ui` 等）は models/protocol への依存に限定し、Backend の実装に直接依存させない。`client/ui` は `client/state` / `client/runtime` / `client/shell` / `client-ui-kit` と models/protocol へ依存できる。`client/state` は models/protocol のみ（と `client-core`）へ依存し、GPUI と OS 実装へ依存しない。Desktop 表示状態を保存する `app-persistence` は state/models のみへ依存できる。Backend からこれらの Client 実装への依存は dev-dependency も禁止する。
Backend と共通契約から GPUI/native dialog への依存は禁止。

既存違反は `tools/architecture-exceptions.json` の完全一致した crate 対（crate 内のモジュールを限定する `crate::module` を含む）と理由に限定する。未使用例外も失敗するため、削除した違反を再導入する余地を残さない。新規違反を「移行中」として追加しない。

層の粗さで行列を通過する違反（外部拡張と Client の相互依存、Host から切り離し可能な拡張への知識など）は検査では止まらない。拡張・Git・Terminal・パネル UI の境界と逆流ポイントは [拡張・Git・Terminal・パネル UI の境界](extension-boundary.md) を正本とし、依存を足す前にそこで判断する。
