# パネル内 UI ツリーの宣言と描画

パネル（タブ）の中身を、機能・拡張ごとの個別描画コードではなく宣言データから共通描画器で組み立てる。目的は、内部機能と外部拡張が同じスキーマ・同じイベント契約を使い、機能側は「ツリー + 状態 + アクションハンドラ」だけを持つ形にすること。パネル外（バー・メニュー・コマンド）は [chrome.md](chrome.md) を正本とする。

## スキーマ

正本は `protocol/types/src/extension_ui/panel/mod.rs`。`PanelUi` は `schema`（現在 `1`）と単一の `root: UiNode` を持つ。`UiNode` は一意な `id: UiNodeId`、任意の `visible: UiBinding`、`kind: UiNodeKind` からなる。

ノードの基本セットは次の最小範囲に固定する。

- レイアウト: `column` / `row` / `split`（縦・横の等分）
- 表示: `text` / `separator`
- 操作: `button` / `input`
- 集合: `list` / `tree`
- 複合: `form`（ラベルと入力の組を並べる列）/ `scroll`

`tree` は行リストの各項目が持つ `depth`（数値）だけ字下げする。`list` / `tree` は `items: UiBinding` と `item: UiNode` のテンプレートを持ち、テンプレートは項目ごとに繰り返す。テンプレートのノード ID は 1 回だけ数え、イベントの `node` はテンプレート ID を共有する。一方、GPUI の ElementId は項目キーを前置した `{item_key}/{node_id}` にして、行ごとの hover / scroll / focus 状態を分ける。

## バインディングと状態

動的データはノードへ直接埋め込まず、`UiBinding` で参照する。

- `literal`: 定数。表示テキスト・真偽値・数値・行リスト。
- `state`: パネル全体の `UiState`（キー → `UiValue`）を参照する。
- `item`: 描画中のリスト項目の値（キー → `UiValue`）を参照する。

`UiValue` は文字列・真偽値・数値・行リスト（`UiItem` の配列）に限る。`UiItem` は安定した `key` と値の対応を持ち、入れ子の行リストも値として持てる。値の整形（単位・桁数・並び順）は機能側が済ませ、描画器は文字列化と表示だけを行う。

`visible` は真偽値バインディングで、偽ならノードを描画しない。エラー表示や確認 UI の出し分けに使う。`visible` のキーが未解決の場合は偽（非表示）として扱う。型が違う場合は警告を出し、同じく非表示側へフォールバックする。テキストの未解決キーは空文字、行リストの未解決キーは空リストにする。機能側は `UiState` のキーを描画前に揃える責務を持つ。

## イベント契約

描画器は操作を `UiActionEvent` として機能側へ返す。

- `node`: 操作したノードの `UiNodeId`。
- `action`: 宣言した `UiAction` 名。
- `item`: リスト項目内の操作なら、その項目の `UiItemKey`。入れ子リストでは最も内側の項目キー。
- `value`: 入力欄など、操作時の文字列を伴う場合の値。

機能側はノード ID とアクション名で分岐する。アクション名は機能側が宣言し、外部拡張では提供元の名前空間に限定する。`UiActionEvent` に任意のクロージャやデータを載せないため、同じ契約を内部機能と拡張で共有できる。

`input` は現在、束縛値の表示と、宣言したアクションの通知までを共通描画器が持つ。カーソル・選択・IME を含む本格的な編集は、入力状態の所有者を決めるまで機能側の既存エディタに残す（この境界は下記の性能境界とは別で、Stage 3 の制限）。

## 描画器

描画器は `client/ui-kit/src/components/panel_ui` に 1 つだけ置く。公開 API は `panel_ui(tree, state, on_action, cx)` で、ツリー・状態・アクションハンドラを渡すと `AnyElement` を返す。内部機能も外部拡張も同じ関数を通す。

組み込みの Resource Manager は、個別の `div` 組み立てをやめて `features/resource_manager/panel_ui/` の宣言ツリーと状態供給だけにした。ツリーは登録時に `validate(snowfairy.core)` を通す。表示文言・行の並び・終了操作の確認 UI は移行前と同じで、操作は `on_panel_action` が受ける。

## 性能上の境界

宣言ツリーは「画面に同時に出す件数が読める」パネル向けであり、仮想化・再利用・大量行の差分更新を持たない。次の画面は専用ビューのまま残す。

- エディタ本文・ターミナルなど、行数と再描画頻度が利用者入力に比例する画面。
- 数千行を超える一覧・差分・ログで、スクロール位置の維持や仮想化が必須の画面。
- 1 フレームあたりの要素数が固定できない、または固有の描画要素（canvas・PTY など）を直接持つ画面。

宣言ツリー側の上限は 1 パネル 1024 ノード、深さ 32 未満（ルートを 0 とする）、1 つの `list` / `tree` が 1 回の描画で展開する行は 256 行とする。描画器は展開後の要素数を数え、ノード上限を超えた分を警告して切り捨てる。`list` / `tree` の行上限を超えた分も警告して描画しない。機能側は描画前に件数を切り詰め、切った件数を画面へ出す。Resource Manager は root と子プロセスをノード予算に合わせて切り詰め、`processes.truncated` と「N more processes not shown」で省略件数を表示する。

## 外部拡張での利用

外部拡張は `PanelUi` を JSON で宣言できる。組み込みと同じ `validate(owner)` を通し、外部拡張のノード ID とアクション名は `owner.` 配下に限定する。`UiContribution` には将来の参照用に `panel_ui: Option<PanelUiId>` があり、`with_panel_ui(...)` で設定できる。Stage 3 では Host からのパネルツリー配信・解決はまだ行わず、スキーマ・検証・描画器が拡張の宣言でも動くことをテストで固定する。

## パネル内の右クリックメニュー

パネル内メニューもパネル外と同じ `MenuItemDeclaration` を使い、`PanelMenu` が 1 面分の項目をまとめる。正本は `protocol/types/src/extension_ui/panel/menu.rs`。

- 項目は `command: CommandId`・`label: MessageId`・`separator_before` だけでなく、`visibility` / `enabled` の `MenuCondition`、`icon` / `indent` / `selected` を持つ。動的な接続先や profile は機能側が同じ型を組み立てて `PanelMenu.items` へ足す。
- `MenuCondition` はキー名の集合で表す。`all` は全キーが真、`any` は 1 つ以上が真、`none` は全キーが偽で成立する。空の条件は常に成立する。`MenuContext` の未設定キーは偽とし、機能側が描画前に値を揃える。
- 組み込み機能のキーは `terminal.session` のように機能名で始める。外部拡張が使う場合は提供元 ID を前置し、他機能のキーを読まない。
- 描画は `client/ui-kit/src/components/panel_ui/menu.rs` の `panel_menu_entries` に一本化する。項目の `Menu` 行への変換、アイコン解決、クリック時のコマンド通知を行い、機能側はコマンド ID の実行だけを持つ。
- コマンド ID はパネル内で完結する。組み込みは `snowfairy.core.*`、外部拡張は提供元の名前空間に限定し、`PanelMenu::validate(owner)` で ID・menu・コマンドの形と重複を検査する。パネル外の Keymap・Command Palette へは登録しない。

現在は Terminal の右クリックメニューを移行済み。新しいタブ、profile 指定、貼り付け、操作権、画面コピー、接続先、終了確認を宣言から出す。Terminal の profile と接続先は描画時に宣言へ追加する。

## ダイアログ

確認・入力は `DialogRequest` を渡して共通の `PanelDialog`（`client/ui-kit/src/components/panel_ui/dialog.rs`）を開く。正本は `protocol/types/src/extension_ui/panel/dialog.rs`。

- ツリーは `PanelUi` の text / input / button / row / column だけで組み立てる。`DialogRequest::panel_ui()` がタイトル・本文・入力欄・確認/キャンセルボタンを宣言し、`validate_ui()` が `snowfairy.core` 名前空間で構造を検査する。
- ボタンのアクションは `snowfairy.core.dialog.confirm` と `snowfairy.core.dialog.cancel` に固定する。入力欄のノード ID は `field_node_id(key)` で取得でき、入力値は `SearchInput` が所有する。
- 呼び出し元は要求 ID を付け、結果を後から受ける。`DialogResult { request_id, outcome }` の `outcome` は `Confirmed(DialogValues)` または `Cancelled`。呼び出し元は `request_id` を照合し、古い結果や別ダイアログの結果を捨てる。
- 確認は確定ボタン・Enter、キャンセルはキャンセルボタン・Escape・背景クリックで行う。結果は 1 回だけ返し、閉じた後は再送しない。
- モーダルである間、文字入力はフォーカス中の入力欄へ届け、背後の Terminal へは流さない。Enter / Escape と文字以外のキーはダイアログが消費する。
- 組み込みは同じ API を直接使う。外部拡張は同じ `DialogRequest` / `DialogResult` を宣言できるが、Stage 3b では Host からのダイアログ配信・結果返却をまだ接続していない。拡張側の表示は未対応で、契約だけを先行して固定する。

現在は Terminal の終了確認を移行済み。Resource Manager の行内確認は、対象行の文脈を保ったまま同じパネル内で完結する操作として専用の PanelUi 表示を残す（モーダルではないため共通ダイアログの対象外）。

## 状態の所有

ツリーは機能が所有し、状態は描画のたびに機能が組み立てる。描画器は状態を保持しない。リスト項目の選択や入力途中の値など、操作の途中状態は機能側が所有し、次の描画で `UiState` に反映する。これにより、古い非同期結果による状態の上書きを描画器側で起きにくくする。
