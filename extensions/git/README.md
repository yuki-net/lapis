# Git 拡張

Git の wire 契約、Host 実装、Client の画面と状態を配置する領域です。値・wire DTO の正本は `protocol/types/git` に置き、この領域は Git 固有の port と実装だけを持ちます。

## 構成

- `contract/`（crate `git-contract`、参照名 `git`）: `protocol/types/git` の DTO を再エクスポートし、`GitConnection` port の正本となる。
- `adapter/`（crate `local-git`）: `GitConnection` port の CLI 実装とリポジトリ監視。Host の Composition Root が組み立てる。
- `ui/`（crate `git-ui`）: Git / Changes Feature の画面と表示状態。`desktop-ui` は `features::git` のパスを保つため `git_ui` を再エクスポートする。
- `state/`（crate `git-state`）: Git の Client 状態（`GitSession` と差分選択）。`desktop-client` は `extensions::git` の公開パスを保つため `git_state` を再エクスポートする。

## ディレクトリ規約の判断

役割ディレクトリで分けます。契約・OS に触れる実装・Client 状態のどれが正本か読み取れなくなるためです。

- `contract/` は `protocol/types/` と同じ「models」層、`adapter/` は `host/adapters/*` と同じ「infrastructure」層として `scripts/check_architecture.py` が依存を検査する。
- `ui/` は「ui」層、`state/` は `workbench/state` と同じ「desktop_client」層として扱う。
- `ui/` は `desktop-ui` の内部パスを参照せず、`ui_kit::*` / `ui_runtime::*` / `workbench_shell::*` を直接使う。他 crate のソースを `#[path]` で読み込まない。

## 検証

- `cargo test -p git-ui -p git-state`
- `cargo check -p web --target wasm32-unknown-unknown`
- `python scripts/check_architecture.py`
