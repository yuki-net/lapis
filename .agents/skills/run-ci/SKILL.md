---
name: run-ci
description: Snowfairy の変更をコミット・push・PR する前に、GitHub CI と同じ検証をローカルで回す。変更に合う route の選択、失敗 step のログ確認、修正後の再実行、保護パスの確認に使う。
---

# run-ci

Snowfairy の CI は `tools/ci/` が正本。`.github/workflows/ci.yml` は route を matrix に展開するだけで、検証の中身は `tools/ci/routes/<route>.py` が持つ。ローカルでも同じ `tools/ci` を直接実行する。

## 前提

- リポジトリルートで実行する。
- Python は CI と同じ 3.12 系を使う。
- Rust / Node を含む route は、その route が必要とする toolchain が入っている場合だけ実行できる。

## 手順

### 1. 変更と選択 route を確認する

```powershell
git status --short
python -m tools.ci.plan --selected --reason --base origin/develop
```

- 正本は `develop`。`--base` の既定も `origin/develop` で、PR 全体を `origin/develop...HEAD` と未コミット変更の和で見る。
- 作業中の未コミット分だけを見るときは `--worktree`。
- stacked PR では `--base <依存元ブランチ>` を明示する。
- `--reason` は選択理由を stderr に出す。route が想定と違うときは、先に `tools/ci/paths.py` の path 規則を確認する。

### 2. 選択された route を実行する

```powershell
python -m tools.ci.watch --worktree
```

- `watch` は選択 route を GitHub と同じ並列で実行し、進捗と失敗 step を 1 画面に出す。
- コミット済みの差分まで含めて PR 前に確認するときは、`--worktree` を外して `python -m tools.ci.watch`。
- 1 route だけ確認するときは `python -m tools.ci.run <route>`。
- Rust を含む route が選ばれると、`format` と `lint` は自動で追加される。
- route 一覧と必要な前提は `python -m tools.ci.run --list`。

主な route:

| route | 対象 |
| --- | --- |
| `repository` | Python の検査、アーキテクチャ検査、拡張の宣言・構成、ドキュメントや `.agents/` の変更 |
| `format` | `cargo fmt --all -- --check` |
| `lint` | workspace の clippy |
| `dev_commands` | Windows の開発用スクリプト・`.run` |
| `rust_core` | Rust 共通クレート |
| `host` | Host の build / test |
| `extensions` | 拡張の native / PTY 検証 |
| `desktop` | Desktop (GPUI) の test / build |
| `web` | Web / wasm の検証 |
| `sites_docs` | `sites/docs/` |

### 3. 失敗した step だけを読む

成功 step の出力は捨てられている。失敗時は、まず表示された route と step 名を確認し、その step のログだけを読む。

```powershell
Get-ChildItem .ci/logs/<route>
Get-Content .ci/logs/<route>/<step>.log -Tail 80
```

- ログのファイル名は step 名の空白などを `-` に置換したもの。例: `Run repository checks` → `.ci/logs/repository/Run-repository-checks.log`。
- 状態は `.ci/state/<job>.json`。`failed_step` と `failure` に失敗理由が残る。
- 成功した step のログをまとめて読まない。原因の切り分けに必要な範囲だけ読む。
- `.ci/` は `.gitignore` 済み。コミットしない。

### 4. 修正して再実行する

```powershell
python -m tools.ci.run <route> --step "<step name>"
python -m tools.ci.watch --worktree
```

- まず失敗した route / step だけを再実行する。
- 修正が他 route に影響し得るなら、最後に選択 route 全体を `watch` で通す。
- CI 定義や path 規則を変えたときは、`--full` で全 route を確認する。通常の修正で `--full` を使って選択漏れを隠さない。

## 判断指針

- ドキュメント、`.agents/`、Python の運用ツールだけなら `repository` で足りる。
- `tools/ci/`、`tools/check*.py`、`.github/workflows/` の変更は、どの route が壊れたか分からないため全 route が選ばれる。これは意図した動作。
- 未知の path は安全側に倒して全 route が選ばれる。恒久的に追加した path なら `tools/ci/paths.py` に規則を足す。
- 前提が無くて route が skip された場合、`run.py` は終了コード 0 を返すことがある。これは「検証済み」ではない。未実行の route と不足している前提を報告する。
- macOS など CI に無い OS の挙動は、ローカルで代替できない。確認していない OS を「確認済み」と書かない。
- `tools/ci/`、`tools/check*.py`、`.github/workflows/` の変更は、どの route が壊れたか分からないため全 route が選ばれる（OS は `--prefer-os linux` の対象）。ローカルで全 OS を再現した扱いにしない。

## 禁止事項

- `.github/workflows/ci.yml` に検証 step を直書きしない。検証は `tools/ci/routes/<route>.py` に足す。
- `--no-prerequisite-check` をローカルで使わない。これは CI の matrix が前提をセットアップ済みであることを前提にしたフラグで、ローカルの前提不足を隠す。
- テスト条件を緩めない。assert の削除、`#[ignore]` の追加、timeout の延長、fixture の削除で緑にしない。
- skip や未実行を成功として扱わない。
- 失敗ログを読まずに再実行を繰り返さない。

## 保護パス

保護パスの正本は `tools/ci/policy.py` の `PROTECTED` と `.github/CODEOWNERS`。代表例:

- `tools/lints/`
- `tools/ci/`
- `tools/check*.py`
- `AGENTS.md`
- `.github/`
- `tools/architecture-exceptions.json`
- `clippy.toml`、`rust-toolchain.toml`、`rustfmt.toml`

これらを変更する PR は `Policy` が notice を出し、`@yuki-net/reviews` の承認が必要になる。AI だけで承認・マージしない。`.agents/skills/` は現在 `repository` route で検証する。
