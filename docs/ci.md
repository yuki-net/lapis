# CI の検証

CI で走る検証は、ローカルでも同じものが同じコマンドで走ります。GitHub Actions は最後の確認として使う。

## 何が正本か

- `tools/ci/routes/<route>.py`（1 route 1 ファイル）が route の検証内容の正本。OS ごとの差分 step は `tools/ci/routes/platforms/<route>_<os>.py` に置くだけで効く。
- `tools/ci/paths.py` が変更 path → route の対応の正本。`tools/ci/plan.py` が両者を route × OS の matrix にし、`tools/ci/run.py` が 1 route をローカル / GitHub 共通で実行する。
- `.github/workflows/ci.yml` は `plan` / `ci`（matrix）/ `policy` / `gate` の 4 job だけを持ち、step は書かない。検証を追加するときは route ファイルを、path の振り分けを変えるときは `paths.py` を編集する（`plan.py` のテストが YAML への直書きを検出して落とす）。
- アーキテクチャ検査は `tools/checks/`（1 検査 1 ファイル＋単体テスト）。入口の `tools/check_architecture.py` は呼び出しとエラー集約だけを持ち、検査の定義（カタログ）は持たない。HIR が要るルールは `tools/lints/dylint/` のライブラリに入り、`dylint` route が `cargo dylint --all` で本体 workspace 全体に掛ける（Linux は desktop を check できないため Windows だけで走らせる）。

## route と OS の決め方

- ファイル名・route key・`name` に OS は書かない。走らせる OS は `Route.runs_on` が持ち、GitHub の job 名はそこから組み立てる。`runs_on` に無い OS では job 自体が生まれず、**skip で緑にならない**。
- `runs_on` に無い OS の step が要るときは `platforms/<route>_<os>.py` に `STEPS` を置くだけ（route ファイルは編集しない）。`python -m tools.ci.run --list` の `platform` 列で読み込みを確認できる。
- runner を絞るときは `python -m tools.ci.plan --only-os linux`。route 定義も ci.yml も変えずに済む。
- `format`・`lint`・`dylint` は path 規則ではなく、Rust を含む route が選ばれたら自動で足す（`plan.py`）。領域ごとに重複させない。`dylint` は本体 workspace 全体を解析するので、ルールを触っていない PR でも本体コードの違反を拾う。toolchain（`tools/lints/dylint/rust-toolchain.toml` の nightly）と `cargo-dylint` の版はその route が持つ。

## どの範囲を見るか（plan / watch のモード）

既定は「PR の差分＋未コミット」。

| モード | コマンド | 見る範囲 |
| --- | --- | --- |
| 既定 | （指定なし） | `base...HEAD`（three-dot）と未コミット（staged/unstaged/untracked）の**和** |
| 未コミットだけ | `--worktree` | 作業ツリーの変更だけ |
| 全部 | `--full`（`--no-diff` も可） | diff を取らず全 route |

- three-dot なのは、base 側にしか無いコミットを「削除」と誤認しないため。未コミットには `git diff HEAD` に加えて `ls-files --others` を含める。
- `--reason` で選択理由を出せる。base が解決できない（浅い clone、CI 外）場合は全 route に倒す。**取りこぼすより回しすぎる方を選ぶ**。
- **CI 定義（`tools/ci/`、`tools/check.py`、`.github/workflows/`）の変更は全 route**。どの route が壊れたか分からないため。

## step 単位の skip（`Step.paths`）

route が選ばれても、その中の step が変更 path に無関係なことがある。`Step.paths` にパターンを書くと、変更 path がどれかに一致したときだけその step を実行する（判定は `paths.py` の `matches` と同じ規則）。

- `paths` が空の step は常に実行する。「その route の本体」は絞らない。
- 1 つも一致しなければ `skip <step> (no matching path)` を notice に出し、結果には skipped として残す。base が解決できないときは全 step を実行する（安全側）。
- 絞るのは入力が本当に分かれている step だけにする。その変更に必要な検証まで落とすなら `paths` を書かない。

## GitHub での起動と範囲

- `pull_request`（すべての PR。stacked PR も検証する）、`push`（`develop` / `main`）、`workflow_dispatch`（`full` 入力あり）で起動する。
- PR の **base ブランチで範囲を変える**: `main` への PR は全 route・全 OS、それ以外は変更 path から選択で **Linux 優先**（`--prefer-os linux`。Linux 実装が無い route だけ元の OS）。手動実行は base が無いので全 route。
- Rust のビルドキャッシュは `Swatinem/rust-cache`。キーは OS ではなく route 単位で、Desktop は `rust-<os>-desktop`、dylint は `rust-<os>-dylint`（成果物が `target/dylint/` 配下にしか無い）、それ以外の同じ OS の route は `rust-<os>` を共有する。1 つのキーを複数の route が共有すると、先に終わった route の `target/` だけが保存され、最後に走る Desktop の成果物が一度も入らない。全 route の分離は容量が増えるため、Desktop だけ独立させている。**PR では保存しない**（PR のキャッシュは他の PR から見えない）。キャッシュの実在は `gh api repos/<owner>/<repo>/actions/caches` で確認できる。

## 保護パス（policy）

`tools/checks/`・`tools/lints/`・`AGENTS.md`・`.github/`・`tools/check*.py`・`tools/ci/`・`tools/architecture-exceptions.json` などの**保護パス**を PR が変更したら、`Policy` チェックが **notice と job summary で通知**する。
このチェックは失敗しない。**マージのゲートは CODEOWNERS**（`@yuki-net/reviews`）で、保護パスを変更する PR は `reviews` の承認が必要。ラベル・コメントによる免除は無い（AI と人間が同じアカウントのため）。`Gate` は policy に依存しない。ローカルでは `python -m tools.ci.policy --base origin/develop` で確認できる（notice を出しても終了コードは 0）。

## サイト（sites/）

デプロイする静的サイトは `sites/<name>/` に置き、サイトごとに route を分ける（触っていないサイトは path routing で選ばれない）。サイトを足すときは `routes/sites_<name>.py` と `paths.py` の規則をセットで足す。デプロイはまだ行わない。

## ローカルで回す（入口）

```powershell
python -m tools.ci.run --list                  # route / runs_on / 前提を確認
python -m tools.ci.run <route>                # route 全体（--step / --os / --json / --base も使える）
python -m tools.ci.watch                      # PR の差分 + 未コミットを GitHub と同じ並列で
python -m tools.ci.plan --selected --reason    # 選択 route と理由だけ表示
python -m tools.ci.measure <route>             # step 別の所要時間
python tools/check.py <surface> [stage]        # repository / rust_core / host / desktop の検証（CI と同じ入口）
```

- 成功した step の出力は捨て、失敗した step だけ末尾 40 行を表示する。全文は `.ci/logs/<route>/<step>.log`、状態は `.ci/state/<job>.json` に残る。`--json` は成否だけの機械向け出力。
- 前提（cargo / node / wasm-bindgen / cargo-dylint）が無い route は実行せず理由を表示する（`--strict` で失敗扱い）。手元では手元の OS の step を実行し、`--os` は「その OS の variant として実行する」の意味でローカルでも使える。
- `{npm}` / `{runner_temp}` は対象 OS のコマンド名・一時ディレクトリに展開する。step の上限は `Step.timeout_minutes`（無指定なら `Route.timeout_minutes` − 10 分）。

## GitHub での見え方

job 名は matrix の `name`、失敗の注釈は `::error file=...,line=...`、実行時間の表は job サマリ（`$GITHUB_STEP_SUMMARY`）。route の再実行は matrix の `route.job` 単位、実行 OS は `route.os` から `run.py --os` へ渡す。Actions UI の step 単位プログレスバーだけは失われ、代替は job サマリの表。

## 検証を追加するとき

1. `tools/ci/routes/<route>.py` の `Route.steps` に `Step` を足す（step は shell 文字列ではなく argv で書く。`&&` に頼ると失敗検出が抜ける）
2. 必要なら `Route` の前提（`rust` / `node` / ...）を埋める。OS 固有なら `platforms/<route>_<os>.py` に `STEPS` を置く
3. 新しい path を検証対象にするなら `tools/ci/paths.py` の `PATH_RULES` も更新する
4. `python -m tools.ci.run <route> --step <新しい step 名>` でローカル確認

route 自体を追加するときは、`routes/<new>.py` に `Route`（`runs_on` 必須）を書き、`routes/__init__.py` の import と `ORDER`、`paths.py` の `PATH_RULES` に足す。
