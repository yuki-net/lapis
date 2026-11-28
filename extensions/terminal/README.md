# Terminal 拡張

Terminal のセッション操作、公開 DTO、Client の画面モデルを配置する領域です。Host は Terminal 専用の `terminal` request を提供し、PTY とプロセス情報を Host 内で仲介します。

同梱 package に含めるのは宣言だけで、実行時の挙動は `host/` が持ちます。`extension.json` は `contributions.json` と `views.json` だけを `files` に列挙し、`extension.wasm` や `process.pty` capability を持ちません。

## 構成

- `extension.json` / `contributions.json` / `views.json`: 同梱 package の宣言。設定・翻訳・表示だけを宣言する。
- `host/`（crate `terminal-host`）: 拡張セッション操作の判断。Host 能力を port として受け取り、実行環境の内部実装を参照しない。
- `api/`: セッション操作の v1 DTO。操作名も `terminal.v1.*` で版を持つ。Host 内部型には依存しない。Client は専用 `terminal` wire の契約を使う。
- `contract/`（crate `terminal-contract`、参照名 `terminal`）: Terminal の型・wire DTO・`TerminalBackend` port の正本。
- `adapter/`（crate `local-terminal`）: `TerminalHost` port の PTY 実装と、Host 側の Terminal セッションサービス。Host の `BackendClient::terminals()` がこのサービスを使う。
- `renderer/`（crate `terminal-renderer`）: Desktop のネイティブ描画器。VT/ANSI の画面状態と入力変換を担い、PTY を所有しない。
- `portable-renderer/`（crate `terminal-portable-renderer`）: Web と Wasm でもビルドできる画面モデル。現在の Web は Host が生成した snapshot と差分を適用するため、PTY 出力の描画には使わない。
- `ui/`（crate `terminal-ui`）: Terminal Feature の画面と表示状態。`desktop-ui` は `features::terminal` のパスを保つため `terminal_ui` を再エクスポートする。
- `state/`（crate `terminal-state`）: Terminal の Client 状態（セッション、拡張 DTO、描画器）。`desktop-client` は `terminal_session` / `terminal_extension` の公開パスを保つため再エクスポートする。Web の投影は `desktop-client` の `web_host` と `BACKEND` / `SWITCHING` を共有するため、`workbench/state/src/web_host/extension_terminal.rs` に残す。

## ディレクトリ規約の判断

役割ディレクトリで分けます。機能ごとの `src/` を平坦に並べると、契約と OS 依存実装と Host 状態のどれが正本か読み取れなくなるためです。

- `contract/` は `protocol/types/` と同じ「models」層として依存検査します。現在は Client 側の描画・入力モデルと旧 adapter が参照します。
- `host/` もセッション状態と操作判断を持つため「runtime」層として扱います。Host の能力は port 経由で利用します。
- `adapter/` は `host/adapters/*` と同じ「infrastructure」層として扱います。OS API と外部プロセスに触れるためです。
- `renderer/` は PTY や Host を参照しない画面モデルとして扱います。
- 固定データを配布する必要が出たら `assets/` を追加します。現時点で Terminal は配布する固定データを持たないため作りません。

拡張の中にあっても層の意味は変えません。`scripts/check_architecture.py` は `extensions/<機能>/{contract,host,adapter}` をこの対応で分類します。

## 配線

Desktop と Web は Terminal 専用の `terminal` request（`TerminalRequest` / `TerminalResponse`）を使います。Desktop は in-process の Host サービスを直接呼び、Web は認証済み接続の wire へ送ります。汎用の `host.extensions.dispatch` は Terminal の操作経路には使いません。Host は必要な PTY とプロセス情報を自分で仲介します。Terminal の ON／OFF は Host の次回起動で反映します。

開発起動では `scripts/extensions/dev_bundle.py` が `extensions/` の宣言を発見して同梱 package を作ります。

## 挙動

- タブを開くとセッションを開始し、タブを閉じると終了します。
- Workspace の切断は detach で、PTY は残ります。
- タブごとに個別のセッションを持ちます。
- `terminal.profiles` で選択肢を取得し、
  `terminal.start-profile` に profile ID を渡す。起動 command は Host が決定し、
  未知の ID を拒否する。Desktop・Web は接続ごとに同じ操作を使用する。
- フォント、行送り、カーソル、既定 profile は拡張の設定宣言から設定する。
  拡張側が未設定の場合は既存の Terminal 設定値を参照し、値がなければ描画器の既定値を使う。
  旧設定との互換値は Client に残っている。

## Client 側の載せ方

Terminal の Client UI は、共通 Layout の宣言と内部レジストリを通して載ります。

- 拡張は `views.json` で表示名、配置、複数個体、オープン用コマンドを宣言します。
- 現在の Client は宣言の View ID、表示名、既定配置、個体方針とオープン用コマンドを使用します。Client は `lapis.terminal` の `lapis.content.terminal-grid.v1` 宣言を既存のネイティブ描画器に結び付けます。他の提供元やコンテンツ種別の動的な描画器登録は未実装です。
- `extensions/terminal/ui/src/lifecycle.rs`（crate `terminal-ui`、モジュールパス `features::terminal`）が `ViewLifecycle` を実装し、タブごとの Session を管理します。表示器は Desktop と Web の Client 内で動きます。
- 設定への候補供給（フォント・既定 profile）は `SettingsSourceProvider` として登録します。設定画面は Terminal Feature の型を読まず、登録された供給元をキーで引きます。

## 検証

- `cargo test -p terminal-contract -p terminal-host -p terminal-renderer -p local-terminal -p terminal-state -p terminal-ui`
- `python scripts/check_architecture.py`
- `python -m unittest scripts.ci.test_paths`
