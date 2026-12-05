# Git 拡張

Git の契約、拡張プロセスの実装、Client の画面と状態を配置する領域です。Git の値・操作・状態 DTO と port の正本は `git-contract/` が持ち、本体（`protocol/wire`、`host-app`、`client/state`）は Git を知りません。

#446 part 3 で Git は切り離し可能な拡張 package として配布され、Host 非依存の拡張プロセスで動きます（同梱（bundled）にはしない。バンドル拡張は Terminal だけ、#456）。

## package 構成（native 拡張）

- `git-native/`（crate `ext-git-native`、cdylib）: native ABI v1（`protocol/extension-api`）の実装。`git.v1.*` dispatch 操作を `git-adapter/` の CLI 実装で実行し、結果を Client へ返す。監視は broker 呼び出し `workspace.watch.v1.subscribe` で受け取り、変化時に自分で status を再計算して `extension.event.v1.publish` で `git.status_changed` / `git.repositories_changed` / `git.worktrees_changed` を発行する（Host は内容を解釈せず `extension.event` として配信する）。
- `git-native/extension.json`: package の入力 manifest。id `snowfairy.git`、`snowfairy.extension` / lifecycle / dispatch 契約を要求し、能力 `workspace.git.read` / `workspace.git.write` を宣言する（schema 2）。`snowfairy.git` は拡張自身の契約で、Host は提供しない。`files` の `extension.wasm` は stage 時に `native/windows-x86_64.dll` へ再掲名される。1.1.0 で `git.v1.worktrees` / `create_worktree` / `import_file` / `discard_worktree` の dispatch 応答を `TaskWorktree` から `WorktreeSnapshot` へ変えた（`git.v1.worktree` は Host の path 解決に使うため `TaskWorktree` のまま）。Host / Client と同時に更新する（1.0.0 の package と組み合わせるとこの 4 操作が応答不正になる）。
- `git-native/native-build.json`: native image のビルド定義（`{"manifest": "Cargo.toml"}`）。`tools/extensions/stage.py` がこの定義を見つけると、win32/amd64 では cdylib をその platform の image としてビルドし、`snowfairy.extension.native-abi` 契約を requires へ追加する。他 platform では native-only 拡張として staging を skip する（image は platform ごとにビルドする）。

## native / wasm の判断（#446 の未決定事項）

Git は **native 拡張** とする。git は fs と process（git CLI）に触れるため、wasm component（wasip2）からは実行できない。native なら platform ごと（win / linux / mac）に image をビルドして動かせる。現状 Host が読み込む image は `native/windows-x86_64.dll` のみ（`host/extension-runtime` の native path は windows-x86_64 のみ対応）で、他 platform は ABI 自体は共通だが image の配置規約をこれから増やす。

## 能力と path 解決の宣言（#576）

manifest は `dispatch` で操作ごとの能力と、Host が実行前に予約する resource を宣言する。Host は操作名を解釈せず、この宣言だけを読む。

- `operations`: 操作 → capability。`payload_capabilities` は payload の JSON pointer が `values` に一致するときだけ別の capability を要求する（`git.v1.action` の read-only 判定）。宣言に無い操作は `default`（`workspace.git.write`）へ倒す。
- `resource_fields`: 実行前に Host が使用中を確認する resource。`git.v1.discard_worktree` の `worktree_id` を宣言する。
- `requires` に `snowfairy.extension.paths` を宣言し、`host.path.v1.resolve` を実装する。Host はこれだけを使って worktree の path を解決・検証する（repository root が Workspace と一致するか、実在するか、破棄済みでないか）。

## 能力の写像（#446 part 3）

`workspace.git.read` / `workspace.git.write` は拡張 package の能力承認として扱う（既定は未承認）。

- 読み取り操作（`git.v1.repositories` / `status` / `diff` / `worktrees` / `worktree`）は package の `workspace.git.read` 承認と、呼び出し元 Session の `workspace.git.read` を要する。`git.v1.worktree` は Host の絶対 path を返すため、Remote ではさらに `host.manage` を要する。この要件は Host のコードではなく package の `dispatch.manage_operations`（`git.v1.worktree` / `host.path.v1.resolve`）で宣言する。
- 書き込み操作（`git.v1.action` / `create_worktree` / `import_file` / `discard_worktree`）は package と Session の `workspace.git.write` を要し、「承認済みコマンド実行」として扱う。`git.v1.action` は payload の action が read-only（`diff` / `history` / `branches` / `stashes`）なら `workspace.git.read`、それ以外は `workspace.git.write` を要求する。
- 実行時の確認は `host-app` の `dispatch_extension` で行い、未承認なら `{"kind":"forbidden"}` で拒否する（client には固定文言だけ返す）。承認の保存・照合は `host/extensions-entry` の `CapabilityApprovals` が持つ。
- worktree の path を返す応答は Host が task ID・`repository_root`・破棄状態・実在するディレクトリであることを検証し、拡張の生のエラー詳細は Host のログだけに残す。

## 構成

- `git-contract/`（crate `ext-git-contract`）: Git の値・操作・状態 DTO と `GitConnection` port の正本。
- `git-adapter/`（crate `ext-git-adapter`）: `GitConnection` port の CLI 実装とリポジトリ監視。git 拡張プロセス（`git-native/`）が組み立てる。
- `git-native/`（crate `ext-git-native`）: native 実行コードと package 宣言。
- `git-ui/`（crate `ext-git-ui`）: Git / Changes Feature の画面と表示状態。本体はこの crate を参照しない（#576）。組み立ては `apps/extensions`（crate `app-extensions`）が行い、`client-ui` の `composition::ClientExtension` へ Feature の宣言・画面・購読だけを渡す。
- `git-state/`（crate `ext-git-state`）: Git の Client 状態（`GitSession` と差分選択）と、汎用 `host.extensions.dispatch` / `extension.event` を `GitConnection` へ写す adapter。接続は `client-state` の `ExtensionDispatch` port で受け取る。

## ディレクトリ規約の判断

外部拡張も本体と同じ「1 ディレクトリ = 1 クレート、領域の直下 1 階層」に揃え、拡張単位の中間フォルダを作らず `external-extensions/<拡張名>-<役割>/` に置きます。workspace の `members` を 1 階層の path で解決でき、クレート名も `<領域プレフィックス>-<フォルダ名>`（`ext-git-contract` など）で一致するためです。

- `git-contract/` は `protocol/types/` と同じ「models」層由来だが、本体の wire 契約から参照させないため `extension_contract` 層として `tools/check_architecture.py` が依存を検査する。`git-adapter/` と `git-native/` は `host/*` と同じ「infrastructure」層。
- `git-ui/` は「ui」層、`git-state/` は `client/state` と同じ「client_state」層として扱う。どちらも本体から参照しない。
- `git-ui/` は `client-ui` の内部パスを参照せず、`client_ui_kit::*` / `client_runtime::*` / `client_shell::*` を直接使う。他 crate のソースを `#[path]` で読み込まない。

## 検証

- `cargo test -p ext-git-ui -p ext-git-state -p ext-git-native -p ext-git-adapter`
- `cargo check -p app-web-wasm --target wasm32-unknown-unknown`
- `python tools/check_architecture.py`
- Host + git 拡張の end-to-end と実 git worktree の統合テストは extensions route で実行する（`host/app/tests/git_extension_e2e.rs`、`apps/desktop/tests/git_extension_worktrees.rs`。環境変数 `LAPIS_GIT_EXTENSION_DLL` / `LAPIS_DEV_EXTENSION_HOST` で fixture を渡す）
