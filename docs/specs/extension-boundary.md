# 拡張・Git・Terminal・パネル UI の境界と逆流ポイント

拡張基盤・個別機能（Git / Terminal）・本体アプリの間で、新しい依存を足してよいかを判断するための正本。拡張の追加、Git と Terminal の扱い、パネル UI の契約を触る開発者が、依存の向きと持ち場を決めるために読む。

この文書は #575 の棚卸し結果である。逆流ポイントの解消は #576、テスト分離は #577 で行う。棚卸しの対象は workspace の全 30 crate と 105 本の内部依存（`cargo metadata --locked --no-deps`）。以降の件数と経路はすべて manifest とコードの参照箇所で確認した。[責務と依存方向](architecture.md) が層と状態所有の正本で、この文書はその上で拡張とパネル UI の境界だけを扱う。

## 拡張の 3 形態

| 形態 | 例 | 契約の正本 | 実行 | 宣言の置き場 | Client 実装 | 取り外し |
| --- | --- | --- | --- | --- | --- | --- |
| 本体機能（core） | Editor / Files / Search / Resource Manager | 各 module の型 | 本体 crate に直結 | `client/shell/src/chrome/declaration` の表（binary に埋め込む） | `client/ui/src/features/*` | 不可 |
| バンドル拡張（bundled） | Terminal | `protocol/types` の `terminal` / `terminal_session_api`、`protocol/terminal-renderer` | `host/local-terminal` | `host/bundled/terminal/*.json` | `client/terminal-state` / `client/terminal-ui` | 不可（版更新のみ） |
| 切り離し可能な拡張（external） | Git（package id `snowfairy.git`） | `external-extensions/git-contract` | `ext-git-native`（別プロセス） | `ext-git-native/extension.json` | `ext-git-state` / `ext-git-ui` | 可 |

3 形態は「宣言の運び方」だけが違う。宣言スキーマ・検証・描画器は共有する（[パネル外](chrome.md)・[パネル内](panel-ui.md)）。違ってよいのは実行場所と取り外し可否だけである。

## 依存ルール

R1〜R10 を、外部拡張を足すときに守る規則とする。

- R1 `protocol/*` は本体の他領域（`apps` / `client` / `host` / `external-extensions`）へ依存しない。
- R2 `host/*` は `client/*` へ依存しない。例外は `client-core` だけで、これは R7 で解消する。
- R3 `client` の共通 crate（`client-core` / `client-state` / `client-runtime` / `client-shell` / `client-ui-kit`）は外部拡張の crate へ依存しない。
- R4 `client-ui` は機能の組み立て（Feature の登録、content renderer の登録、拡張 ID の解決）を持たない。組み立ては `apps/desktop` / `apps/web-wasm` の Composition Root が行う。
- R5 外部拡張の実装は `protocol/*` と自分の contract crate にだけ依存する。`client/*` の型を直接使わず、公開描画器の API と宣言型だけを使う。
- R6 Host は切り離し可能な拡張の操作名・DTO 形状・拡張 ID を持たない。知るのは capability の割り当てまでとする。割り当ては package の manifest `dispatch` 宣言（`operations` / `payload_capabilities` / `resource_fields` / `default`）から読み、path の解決は `snowfairy.extension.paths` 契約だけを使う。
- R7 PKCE・credential・接続世代のような Host と Client の両方が使う値は、`client-` を冠さない共有 crate に置く。
- R8 パネル外の宣言語彙は内部機能と外部拡張で同一型にする。`StaticChrome` を提供元ごとに割らない。
- R9 `client-state` は機能固有 crate へ依存しない。機能固有の保存値は `PersistedResource`（`kind` + `payload`）で受け、意味は所有機能が決める。
- R10 パネル内の描画は `client-ui-kit::components::panel_ui` の 1 実装を通す。独自のノード組み立てを増やさない。

### 検査が強制している範囲

`tools/check_architecture.py` の `ALLOWED` 行列が強制するのは R1 と R2 の一部だけである。`external-extensions/git-ui` は `ui` 層、`git-state` は `client_state` 層として扱われるため、R3〜R5（`ui` ↔ `ui`、`client_state` ↔ `client_state` の相互依存）は検査を通ってしまう。`host-app`（`host` 層）は `extension_contract` を参照できないため、R6 の違反は検査ではなく「Host が DTO を複製する」形で現れる。逆に `ALLOWED["host"]` は `infrastructure` を含むため、`host-*` から `ext-*-adapter` / `ext-*-native`（infrastructure 層）への依存は検査を通る（現在の 105 本に該当なし）。`tools/architecture-exceptions.json` の登録は `app-launcher -> protocol-types::app_identity` の 1 件だけである。

したがって、逆流の有無は「検査が通ったか」ではなく次の一覧で判断する。

## 解消状況（#576 で実施した分）

| # | 状態 | 内容 |
| --- | --- | --- |
| 1 | 解消 | `client-ui` は `ext-git-ui` を参照しない。拡張の Feature 組み立ては `apps/extensions`（crate `app-extensions`）が行い、`client-ui` は `composition::ClientExtension` の継ぎ目だけを持つ |
| 2 | 一部解消 | Terminal の契約は `protocol/types::terminal` へ一本化し、`client/terminal-ui` は `client-ui` から `features::terminal` として登録する本体機能のまま残る。擬似 bundled 宣言（`host/bundled/terminal/`）の廃止と設定キーの本体化は未実施 |
| 3 | 未解消 | `ext-git-ui` は `client-shell` / `client-runtime` / `client-state` / `client-ui-kit` を引き続き参照する |
| 4 | 未解消 | `ext-git-state` は `client-state` を参照する（dispatch port を `client-state` に置いたため） |
| 5 | 解消 | entry は `ext-git-*` を参照しない。同期 port の能力差（Web は変更操作を `Unavailable`）は `ExtensionDispatchError::Unavailable` として port に載る |
| 6 | 解消 | 操作 → capability の対応は package の manifest `dispatch` 宣言から読む。Host は操作名を持たない |
| 7 | 解消 | path の解決は `snowfairy.extension.paths` 契約（`host.path.v1.resolve`）だけを使い、Host は git の応答型を写さない。絶対 path を返す操作は package の `dispatch.manage_operations` 宣言で `host.manage` を要求する |
| 8・9 | 未着手 | `host-remote` / `host-web` → `client-core` は未変更。PKCE・credential・接続世代の移動は #586 の検査整備後にまとめる |
| 10・11 | 未解消 | `client-state` / `client-runtime` の Terminal 型は `PersistedResource` 化していない |
| 12 | 未解消 | Terminal の content type と Feature ID は宣言から引いていない |
| 13 | 解消 | `terminal.v1.*` の操作名と未使用 DTO を削除し、描画器の入力型を `protocol/types::terminal` に置いた |
| 14 | 未解消 | `extension_ui` のモジュール分離は未実施 |
| 15 | #577 | テスト配置は未変更 |

`client-state` に置いた `ExtensionDispatch` は、拡張の操作名と payload を決めるのは拡張側、接続だけを本体が持つ形にしたものである。`host-*` は `client-*` を参照しないという R2 の例外（R7）とは別で、Client 側の port なので #8・#9 とは独立している。

## 逆流ポイント一覧

| # | 逆向きの実体 | 裏付け | 種別 | 解消方針（#576） |
| --- | --- | --- | --- | --- |
| 1 | `client-ui` → `ext-git-ui` | `client/ui/Cargo.toml`、`client/ui/src/features/mod.rs` の `pub(crate) use ext_git_ui as git;` と `bundled_registry()` の `git::descriptor()` | crate 依存 | R4。Feature の登録を Composition Root へ移し、`client-ui` から ext を外す |
| 2 | `client-ui` → `client-terminal-ui` | 同じく `features/mod.rs` の `pub(crate) use client_terminal_ui as terminal;` | crate 依存（内部機能） | #1 と同じ移動で解消する。Terminal は bundled なので、登録は組み込み表と Composition Root から行う |
| 3 | `ext-git-ui` → `client-shell` / `client-runtime` / `client-state` / `client-ui-kit` | `external-extensions/git-ui/Cargo.toml` | crate 依存 | R5。拡張 UI が使う API を shell の公開 registry API と ui-kit の描画器に限定し、依存先を減らす |
| 4 | `ext-git-state` → `client-state` | `external-extensions/git-state/Cargo.toml` | crate 依存 | R5。dispatch / event の adapter が使う型を `protocol/wire` の汎用型へ寄せる |
| 5 | `app-desktop` / `app-web-wasm` → `ext-git-contract` / `ext-git-state` | `apps/desktop/src/git_host.rs`、`apps/web-wasm/src/git_bridge.rs`、`apps/web-wasm/src/git_host.rs` | crate 依存（Composition Root） | 許容（組み立ては Composition Root の責務）。ただし同期 port を満たす方法が Desktop（同期 dispatch）と Web（先読み cache、変更操作は `Unavailable`）で異なり、同じ操作の意味が環境で変わる。差分を能力差として宣言し、UI が黙って失敗させずに出す形へ寄せる |
| 6 | `host-app` が Git の拡張 ID と操作名を知る | `host/app/src/extension_capabilities.rs` の `GIT_EXTENSION_ID` と `git.v1.*` の列挙、`host/app/src/remote_handler.rs` の `starts_with("git.v1.")` | コード上の結合 | R6。操作 → capability の対応を拡張 package の宣言から読み、未知操作は書き込みとして扱う既定だけを Host に残す |
| 7 | `host-app` が `git.v1.worktree` の応答形状を複製する | `host/app/src/extension_routes.rs` の `WorktreeReply` / `WorktreeState` と `validate_worktree_dispatch` | コード上の結合 | R6。Host が検証に要る値（repository root 配下か、破棄済みか）だけを汎用のパス解決契約に切り出し、拡張 DTO を写さない |
| 8 | `host-remote` → `client-core` | `host/remote/src/lib.rs` の `QuicClient` / `CredentialHandle` 再輸出、`host/remote/src/desktop_oidc.rs` の `client_core::pkce` | crate 依存 | R7。PKCE・credential・接続世代を冠のない共有 crate へ移す |
| 9 | `host-web` → `client-core` | `host/web/src/oidc/broker.rs` の `client_core::pkce` | crate 依存 | #8 と同じ |
| 10 | `client-state` → `client-terminal-state` | `client/state/src/conversation/record.rs`、`session.rs` の `RestoredTerminal`、`client/state/src/web_host/extension_terminal.rs` | crate 依存 | R9。Conversation の保存値は `PersistedResource` で持ち、Terminal の型は `client-terminal-state` に閉じる |
| 11 | `client-runtime` → `client-terminal-state` | `client/runtime/src/client_adapter.rs` の `Option<Vec<RestoredTerminal>>` | crate 依存 | #10 と同じ |
| 12 | 本体コードが特定の拡張 ID / content type を直書きする | `client/ui/src/root/background.rs` と `desktop_root.rs` の `snowfairy.terminal` / `snowfairy.content.terminal-grid.v1`、`protocol/types/src/settings/definition.rs` の `PAGE_VIEW_TERMINAL_GRID` | コード上の結合 | R4。content type と Feature ID は宣言（`StaticViews` / `FeatureDescriptor`）から引き、設定ページの表示条件も定数ではなく宣言を参照する |
| 13 | Terminal の契約が 3 系統に分裂している | `protocol/wire/src/terminal_wire.rs`、`protocol/types/src/terminal_session_api.rs`、`protocol/types/src/process/pty.rs` と `protocol/extension-api/wit/pty-v1` | 契約の重複 | 次章の役割分担に従う。使われていない `terminal.v1.*` を wire へ一本化する |
| 14 | `extension_ui` で宣言語彙・Client 状態・パネル内契約が同居する | `protocol/types/src/extension_ui/chrome.rs` に `CommandDeclaration` と `ChromeLayout` / `TabDisplay` / `SidebarColumns` / `CustomShortcut` が同居 | モジュール混在 | パネル UI の章の分離案に従う |
| 15 | 拡張の検証が本体 crate に居候し、本体アプリのビルドを伴う | `apps/desktop/tests/git_extension_worktrees.rs` と `host/app/tests/git_extension_e2e.rs` を `tools/ci/routes/extensions.py` が実行する。step の timeout は 40 分と 20 分、route は 90 分 | テスト配置 | #577。拡張 crate の単体テストと薄い UI ラッパー接続テストへ分け、本体は代表スモークだけにする |

とくに影響が大きいのは #1・#3・#6・#7・#8・#13・#14 である。#1 と #2 は組み立て位置の問題で、依存の向きを変えずに移せる。#3〜#5 は「外部拡張が本体の内部 API で書かれている」ことを意味し、外部拡張を別リポジトリへ出すときにそのままでは動かない。#6 と #7 は Host が切り離し可能な拡張の内部契約を知っている状態で、外部拡張に徹する判断（後述）と両立しない。#15 は CI 時間の原因そのもので、#577 で本体 crate から外す。

### 親仕様（#574）の不変条件との対応

| 親仕様の不変条件 | この文書の規則 | 該当する逆流 |
| --- | --- | --- |
| 本体ライブラリから外部拡張への逆流禁止（`client-*` / `host-*` / `protocol-*` は `ext-*` を参照しない） | R1・R2・R3・R5 | #1〜#4、#6〜#9 |
| Host に個別拡張の固有名を持ち込まない | R6 | #6・#7 |
| パネル外プロトコルの統一と中の切り分け | R8・R9・R10 | #14 |
| 拡張の検証で本体アプリをフルビルドしない | この文書では扱わない（#577） | #15 |
| 直す順序（境界定義 → ソース → テスト → CI） | この文書が最初の段階 | — |

## Terminal の役割分担

Terminal には独立した 3 経路があり、所有する状態と寿命が違う。

| 経路 | 契約の正本 | Host 実装 | 所有者・寿命 | 現在の利用者 |
| --- | --- | --- | --- | --- |
| 本体直結（Terminal 機能） | `protocol/wire` の `RequestBody::Terminal` / `TerminalRequest` と `protocol/types::terminal`（`TerminalBackend`） | `host/local-terminal` の `TerminalService` | Host の Session と `host-runtime` の実行資源 | Desktop と Web の Terminal タブ |
| 組み込み宣言（bundled） | `host/bundled/terminal/` の `extension.json` / `contributions.json` / `views.json`（`StaticViews` / `StaticContributions`） | なし（宣言だけ。実行は本体直結の実装） | `host/extensions-entry` の目録 | View・設定・翻訳の宣言。描画は content renderer `snowfairy.content.terminal-grid.v1` |
| 拡張向け PTY 貸出（`pty-v1`） | `protocol/types::process::pty` の `PtyService` と `protocol/extension-api/wit/pty-v1` | `host/app/src/extension_pty.rs` の `PtyBroker` と `host/local-process::pty::LocalPtyService` | 呼び出し拡張の owner と attachment | 承認済み拡張の `pty.v1.*` |

整理方針は次の 4 点。

- PTY の実装は `host/local-process::pty` の 1 つだけにする。`host/local-terminal` も `LocalPtyService` を使う。どの経路にも 2 つ目の PTY 実装を足さない。
- Terminal 機能と拡張向け PTY 貸出は別の port のまま保つ。`TerminalBackend` は画面モデル・profile・セッション復元を伴い、`PtyService` は byte 列と owner / attachment だけを持つ。統合すると Terminal の内部型が拡張へ漏れ、寿命（タブと実行資源）も一致しなくなる。
- 組み込み宣言は宣言だけを持ち、実行コードを宣言へ移さない。`extension.json` の `bundled: true` と `InstallPolicy::BundledUpgrade` が取り外し不可を表す。外部拡張と同じスキーマ・同じ登録経路を維持し、提供元ごとに分岐させない。
- `terminal.v1.*`（`protocol/types/src/terminal_session_api.rs`）は操作名の利用者がおらず、Host 側の受け口も無い。この文字列が現れるのは定義ファイルと [責務と依存方向](architecture.md) の記述だけで、`v1::ReadRequest` / `ReadResponse` / `Exit` / `PtyFlavor` は `client/terminal-state` の描画器の入力型として使われ、転送は wire の `TerminalRequest` が行う。使えない入り口を残さないため、wire の `TerminalRequest` へ一本化して `v1` の操作名と DTO を削除する。Terminal を将来 external 化するときの契約は、その時点で wire 契約として設計する。

## パネル UI の境界

### パネル外（採用済み。維持する）

内部機能も外部拡張も `StaticChrome` を通る。内部機能は `client/shell/src/chrome/declaration` の表を起動時に `builtin_chrome() -> StaticChrome` へ変換し、`ChromeRegistry::new()` が `StaticChrome::validate("snowfairy.core")` を通す。外部拡張は package の `chrome.json` を Host が読み、`StaticChrome::validate(owner)` を通す。メニュー・バー・Keymap・Command Palette は同じ `StaticChrome` を読む（[パネル外 UI の宣言と配置](chrome.md)）。

したがって `CommandDeclaration` / `MenuItemDeclaration` / `ChromeItemDeclaration` と `ChromeSurface` / `ChromeRegion` / `ChromeSlotSource` / `ChromeWidget` は、「内部専用」「拡張専用」に割らない。R8 の対象である。

### パネル内

描画器は `client-ui-kit/src/components/panel_ui` の 1 つで、公開 API は `panel_ui(tree, state, on_action, cx)`。内部機能は構築 API、外部拡張は JSON を使い、どちらも `validate(owner)` と上限（1024 node、深さ 32、1 list / tree 256 行）を通る（[パネル内 UI ツリーの宣言と描画](panel-ui.md)）。現在の内部利用は Resource Manager（`client/ui/src/features/resource_manager/panel_ui/`）と Terminal のパネルメニュー・終了確認で、外部拡張からのパネルツリー配信はまだ無い。

境界の規則は 2 つだけ置く。パネル内の型は面・スロット・配置を持たない（それは `chrome` の語彙）。パネル外の型はノード・バインディングを持たない。

### `extension_ui` の分離案

現状は `protocol/types/src/extension_ui/` の 16 ファイル（うち test 2）を `mod.rs` がすべて再輸出しており、3 点が混ざっている。

1. `chrome.rs` が宣言語彙（`CommandDeclaration` / `MenuItemDeclaration`）と Client の利用者配置・表示設定（`ChromeLayout` / `TabDisplay` / `SidebarColumns` / `CustomShortcut`）を同居させている。後者は `client/state/src/declaration_cache.rs` と `apps/persistence` が永続化する Client 状態で、拡張の契約ではない。
2. `static_chrome.rs` / `static_views.rs` / `static_contributions.rs`（package から読む入力契約）と、内部機能が同じ型を組み立てる経路が同列にある。
3. `panel/`（パネル内契約）が他の module と同じ名前空間で再輸出され、どれが package 契約か読み取れない。

分離案は次のモジュール構成とする。

```
extension_ui/
  mod.rs             再輸出のみ
  ids.rs             共有 ID
  activation.rs      共有: 有効化条件
  contribution.rs    共有: UiContribution / UiSlot / ZonePosition / TabReference
  feature.rs         共有: FeatureDescriptor / FeatureKind
  persistence.rs     共有: PersistedResource
  chrome/
    mod.rs           パネル外の宣言語彙（Command / Menu / Item / Widget / Surface / Region / Slot）
    layout.rs        ChromeLayout / TabDisplay / SidebarColumns / CustomShortcut
  package/           外部拡張 package の入力契約（Host が読む JSON）
    chrome.rs        StaticChrome
    views.rs         StaticViews
    contributions.rs StaticContributions
  panel/             パネル内 UI 契約（mod / validate / menu / dialog）
```

分離に伴う規則は 3 つ。

- `chrome/layout.rs` は拡張 package から読まない。永続化の所有者は `client/state` と `apps/persistence` のままとし、`package/*` の型に `ChromeLayout` を含めない。
- `package/*` は serde の入力型だけを置く。内部機能専用の語彙をここへ足さない。`StaticChrome` は内部機能の `builtin_chrome()` も作るため、内部用と拡張用に型を割らない（R8）。
- `panel/` は `chrome` の語彙を参照してよいが、`chrome` は `panel` を参照しない。唯一の例外は `UiContribution.panel_ui: Option<PanelUiId>` で、パネル内ツリーを指す単一の入口として維持する。

## 人間判断待ち（提案）

次の 2 件は本 Issue のレビューで決める。ここに書くのは棚卸しから導いた提案で、確定事項ではない。

### パネルの中を宣言 UI 直叩きにするか、拡張の入り口を通すか

棚卸しの事実は 3 つ。内部機能は既に宣言型を直接構築している（Resource Manager、Terminal のメニューとダイアログ）。外部拡張は同じ型を JSON で宣言できるが、Host からの配信は未接続。描画器・検証・上限は内部と外部で 1 実装を共有している。

- 提案 A（推奨）: 内部機能は宣言を組み立てる API を直接使う（現行維持）。外部拡張は Host 経由で同じ型を配る。入り口の違いは「宣言を誰が運ぶか」だけで、描画器と検証は単一のまま。
- 提案 B: 内部機能も `UiContribution.panel_ui` の ID 経由にして Host と同じ解決経路へ通す。一貫性は上がるが、内部機能の状態供給を通信境界か in-process の中間層へ通すことになり、抽象化と遅延が増える。

A を推す根拠は、現行の panel-ui.md の合意（同じ関数を通す）と性能境界（専用ビューを残す）をそのまま満たすこと。B の効果は外部拡張へのパネルツリー配信を実装した後でないと測れない。

### Git を外部拡張に徹するか、本体標準機能に寄せるか

棚卸しの事実は 2 つ。`host/*` から `ext-git-*` への crate 依存は無く、Host は Git の型・状態・実行を持たない。一方で Host は `snowfairy.git` の ID、`git.v1.*` の操作名、`git.v1.worktree` の応答形状を知っている（#6 / #7）。「外部拡張に徹する」を妨げているのはこの 2 点だけである。

- 提案（推奨）: 外部拡張に徹する。#446 / #491 で Host から Git を外した決定と、`protocol/wire` に `git.*` を戻さない方針、`extensions` route でのテスト分離（#577）と整合する。#6 / #7 は「Host は拡張固有の知識を持たない」方向で一般化する（capability 対応を package 宣言へ、worktree のパス検証を汎用の解決契約へ）。
- 代替: 本体標準機能へ寄せる。`host/runtime` に Git の型と状態が戻り、#491 で削除した橋渡し層の復活になる。切り離し可能性と CI 分離を失う。
