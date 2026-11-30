# Git 拡張

Git の wire 契約、拡張プロセスの実装、Client の画面と状態を配置する領域です。値・wire DTO の正本は `protocol/types/git` に置き、この領域は Git 固有の port と実装だけを持ちます。

#446 part 3 で Git は切り離し可能な拡張 package として配布され、Host 非依存の拡張プロセスで動きます（同梱（bundled）にはしない。バンドル拡張は Terminal だけ、#456）。

## package 構成（native 拡張）

- `native/`（crate `git-extension-native`、cdylib）: native ABI v1（`protocol/extension-api/native`）の実装。`git.v1.*` dispatch 操作を `adapter/` の CLI 実装で実行し、結果を Host の橋渡し層へ返す。監視は broker 呼び出し `workspace.watch.v1.subscribe` で受け取り、変化時に自分で status を再計算して `extension.event.v1.publish` で `git.status_changed` / `git.repositories_changed` / `git.worktrees_changed` を発行する（Host が既存の `git.*` event へ再配信する）。
- `native/extension.json`: package の入力 manifest。id `lapis.git`、`lapis.extension` / lifecycle / dispatch / `lapis.git` 契約を要求し、能力 `workspace.git.read` / `workspace.git.write` を宣言する（schema 2）。`files` の `extension.wasm` は stage 時に `native/windows-x86_64.dll` へ再掲名される。
- `native-build.json`: native image のビルド定義（`{"manifest": "native/Cargo.toml"}`）。`scripts/extensions/stage.py` がこの定義を見つけると、win32/amd64 では cdylib をその platform の image としてビルドし、`lapis.extension.native-abi` 契約を requires へ追加する。他 platform では native-only 拡張として staging を skip する（image は platform ごとにビルドする）。

## native / wasm の判断（#446 の未決定事項）

Git は **native 拡張** とする。git は fs と process（git CLI）に触れるため、wasm component（wasip2）からは実行できない。native なら platform ごと（win / linux / mac）に image をビルドして動かせる。現状 Host が読み込む image は `native/windows-x86_64.dll` のみ（`host/adapters/extension-runtime` の native path は windows-x86_64 のみ対応）で、他 platform は ABI 自体は共通だが image の配置規約をこれから増やす。

## 能力の写像（#446 part 3）

wire の `workspace.git.read` / `workspace.git.write` は拡張単位の能力承認へ写像される（既定は未承認）。

- 読み取り操作（`git.v1.repositories` / `status` / `diff` / `worktrees` / `worktree`）は `workspace.git.read` の承認を要する。
- 書き込み操作（`git.v1.action` / `create_worktree` / `import_file` / `discard_worktree`）は `workspace.git.write` の承認を要し、「承認済みコマンド実行」として扱う。
- 実行時の確認は `host` の `dispatch_extension` で行い、未承認なら `{"kind":"forbidden"}` で拒否する（client には固定文言だけ返す）。承認の保存・照合は `host/extensions-entry` の `CapabilityApprovals` が持つ。

## 構成

- `contract/`（crate `git-contract`、参照名 `git`）: `protocol/types/git` の DTO を再エクスポートし、`GitConnection` port の正本となる。
- `adapter/`（crate `local-git`）: `GitConnection` port の CLI 実装とリポジトリ監視。git 拡張プロセス（`native/`）が組み立てる。
- `native/`（crate `git-extension-native`）: 上記の native 実行コードと package 宣言。
- `ui/`（crate `git-ui`）: Git / Changes Feature の画面と表示状態。`desktop-ui` は内部で `features::git` として参照する。
- `state/`（crate `git-state`）: Git の Client 状態（`GitSession` と差分選択）。利用側は `git_state` を直接参照する。

## ディレクトリ規約の判断

役割ディレクトリで分けます。契約・OS に触れる実装・Client 状態のどれが正本か読み取れなくなるためです。

- `contract/` は `protocol/types/` と同じ「models」層、`adapter/` と `native/` は `host/adapters/*` と同じ「infrastructure」層として `scripts/check_architecture.py` が依存を検査する。
- `ui/` は「ui」層、`state/` は `workbench/state` と同じ「desktop_client」層として扱う。
- `ui/` は `desktop-ui` の内部パスを参照せず、`ui_kit::*` / `ui_runtime::*` / `workbench_shell::*` を直接使う。他 crate のソースを `#[path]` で読み込まない。

## 検証

- `cargo test -p git-ui -p git-state -p git-extension-native -p local-git`
- `cargo check -p web --target wasm32-unknown-unknown`
- `python scripts/check_architecture.py`
- Host + git 拡張の end-to-end と実 git worktree の統合テストは extensions route で実行する（`host/app/tests/git_extension_e2e.rs`、`apps/desktop/app/tests/git_extension_worktrees.rs`。環境変数 `LAPIS_GIT_EXTENSION_DLL` / `LAPIS_DEV_EXTENSION_HOST` で fixture を渡す）
