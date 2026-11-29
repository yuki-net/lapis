# CI の検証

CI で走る検証は、ローカルでも同じものが同じコマンドで走ります。GitHub Actions は最後の確認として使う。

## 何が正本か

| 場所 | 所有するもの |
| --- | --- |
| `scripts/ci/routes/<route>.py` | **route の検証内容の正本**。route 名・走らせる OS（`runs_on`）・タイムアウト・必要な toolchain・step 列（1 route 1 ファイル） |
| `scripts/ci/model.py` | `Step` / `Route` の型、runner 名と OS 表示名、toolchain などの固定値、共通の判定（`requirements` / `local_os`） |
| `scripts/ci/routes/__init__.py` | route の集合と実行順（`ROUTES` / `ORDER`）、job 名の組み立て |
| `scripts/ci/routes/platforms/` | OS ごとの差分 step（`<route>_<os>.py` を置くだけ。無い OS のファイルは作らない） |
| `scripts/ci/paths.py` | **変更 path → route の対応の正本**。1 つの path が複数 route を要求する関係を持つ |
| `scripts/ci/plan.py` | 上 2 つを繋ぎ、実行すべき route を route × OS の matrix にする |
| `scripts/ci/run.py` | 1 route をローカル / GitHub 共通で実行 |
| `scripts/ci/report.py` | ログ装飾・失敗注釈・実行サマリ |
| `scripts/ci/gate.py` | plan と matrix の結果から CI の成否を決める |
| `scripts/ci/policy.py` | **保護パス（lint 基盤・CI 定義）の変更検出**。PR のときだけ独立 job で走る |
| `scripts/ci/measure.py` | route の step 別所要時間を測る |
| `scripts/ci/watch.py` | route × OS を並列に実行し、進捗を 1 画面で描く |
| `scripts/ci/state.py` | 実行中の route の状態（`.ci/state/<job>.json`） |
| `lints/` | **ルールのカタログ・baseline・fixture**。1 ルール = 1 ファイルで、実装・テストと三者一致を検査する |
| `.github/workflows/ci.yml` | `plan` / `ci`（matrix）/ `policy` / `gate` の 4 job のみ。step 列は持たない |

`.github/workflows/ci.yml` に step を書き足さないこと。検証を追加するときは `scripts/ci/routes/<route>.py` を、path の振り分けを変えるときは `scripts/ci/paths.py` を編集する（`scripts/ci/plan.py` のテストが YAML への直書きを検出して落とす）。

## route と OS

ファイル名・route key・`name` に OS は書かない。走らせる OS は `Route.runs_on` に持ち、GitHub の job 名（`Host / Windows`）は `runs_on` から組み立てる。検証対象が runner の OS と違う場合（`Mobile / Android`）だけ `Route.target` で対象を表示する。

- OS を増やすときは `runs_on` に足すだけ。ファイル名も `paths.py` も変えなくてよい
- OS ごとに step が違う場合は `scripts/ci/routes/platforms/<route>_<os>.py` に `STEPS` を置く。**ファイルを置くだけで効き、route ファイルは編集しない**。`python -m scripts.ci.run --list` の `platform` 列で読み込まれているか確認できる
- `runs_on` に無い OS では job 自体が生まれない。**skip で緑にならない**
- runner を絞りたいときは `python -m scripts.ci.plan --only-os linux`。`ci.yml` も route 定義も変えずに、その OS の job だけを matrix に入れられる

## どこを見て route を選ぶか

`plan` と `watch` は、どの範囲の変更を見るかを 3 つから選ぶ。既定は「PR の差分＋未コミット」。

| モード | コマンド | 見る範囲 |
| --- | --- | --- |
| 既定 | （指定なし） | `base...HEAD`（three-dot）と未コミット（staged/unstaged/untracked）の**和** |
| 未コミットだけ | `--worktree` | 作業ツリーの変更だけ。コミット済みは見ない |
| 全部 | `--full`（`--no-diff` も可） | diff を取らず全 route |

- **three-dot** を使うのは、base 側にしか無いコミットを「削除」と誤認しないため。base が HEAD の祖先なら `base..HEAD` と同じ結果になる
- 未コミットには `git diff HEAD` に加えて `ls-files --others` を含める。新規ディレクトリを足したときに route を取りこぼさない
- `--reason` で、どの範囲を見て何 route 選んだかを出す

```powershell
python -m scripts.ci.plan --selected --reason
# origin/develop...HEAD + worktree: 12 changed path(s) select 3 route(s)
```

- base が解決できない（浅い clone、CI 外）場合は全 route に倒す。**取りこぼすより回しすぎる方を選ぶ**
- CI では作業ツリーが clean なので、既定は実質 PR の差分だけになる
- **CI 定義（`scripts/ci/`、`scripts/check.py`、`.github/workflows/`）の変更は全 route**。どの route が壊れたか分からないため

## 変更 path に無関係な step の skip（`Step.paths`）

route は選ばれても、その中の step が変更 path に関係しないことがある。`Step.paths` に
パターンを書くと、**どれかの変更 path がどれかのパターンに一致したときだけ**その step を実行する。
パターンの一致判定は `scripts/ci/paths.py` の `matches`（route の選択と同じ規則）を使う。

```python
Step(
    "Build host and web bins",
    ["cargo", "build", "--locked", "-p", "host", "-p", "lapis-web", "--bins"],
    paths=("host/", "protocol/", "extensions/", "apps/", "Cargo.toml", "Cargo.lock", ".cargo/"),
)
```

- `paths` が空（既定）の step は常に実行する。Format / Lint / Repository と、
  `Check architecture` / `Test Host` のような「その route の本体」は絞らない
- 変更 path が 1 つも一致しなければ、`skip <step> (no matching path)` を notice に出し、
  `requires` で skip したときと同じ形（`skipped: True`, `seconds: 0.0`, `output: ""`）で結果に残す
- **base が無い・解決できないときは全 step を実行する**（安全側）。`workflow_dispatch` の
  `full` は `BASE_SHA` が空になるので全 step が走る
- base は `.github/workflows/ci.yml` が `Run <route>` の `BASE_SHA` に
  `github.event.pull_request.base.sha || github.event.before` を渡し、`run.py` が
  `changed_paths(base, include_worktree=False)` を 1 回だけ計算する
- 差分は three-dot（merge-base 基準）なので、`paths` を使う route は `checkout_depth=0` で
  全履歴を取る
- 絞るのは入力が本当に分かれている step だけにする。その変更に必要な検証まで落とすなら
  `paths` を書かない（例: Extensions は PTY 拡張の build / test だけ）

## GitHub での起動と範囲

```yaml
on:
  pull_request:                 # すべての PR（stacked PR も検証する）
  push:
    branches: [develop, main]   # マージ後の確認と、キャッシュの暖機
  workflow_dispatch:
    inputs:
      full:                     # 手動で全 route・全 OS を回す
        type: boolean
```

PR の **base ブランチで範囲を変える**。

| 起動 | 範囲 | OS |
| --- | --- | --- |
| `main` への push / PR | 全 route（`--full`） | `runs_on` の全部 |
| それ以外の push / PR | 変更 path から選択 | **Linux 優先**（Linux 実装が無い route だけ Windows） |
| 手動実行 + `full` | 全 route（`--full`） | 全部 |
| 手動実行（`full` なし） | base が無いので全 route | Linux 優先 |

Linux 優先は `--prefer-os linux`。route が Linux に対応していれば Linux だけ、対応していなければ元の OS のままにするので、Windows 専用の検証が消えない。`always_all_os` の route（lint）はこの対象外で、常に全 OS で走る。

## キャッシュ

Rust のビルドは `Swatinem/rust-cache` に任せる。

- `shared-key: rust-<os>` で **同じ OS の route が `target/` を共有**する（route ごとに別キーにしない）
- 古い成果物を自動で剪定するので、リポジトリ全体 10GB の枠を圧迫しにくい
- **PR では保存しない**（`save-if: github.event_name != 'pull_request'`）。PR のキャッシュは他の PR から見えないため、`develop` / `main` の push で暖めたものだけを全 PR が読む
- 復元された中身は job サマリに出す（`target` のサイズと `*.rlib` の数）。**効果は次回の復元時に分かる**
- キャッシュの実在とサイズは `gh api repos/<owner>/<repo>/actions/caches` で確認できる（CI 不要）

## 保護パス（policy）

`lints/`・`AGENTS.md`・`.github/`・`scripts/check*.py`・`scripts/ci/`・`clippy.toml` などの
**保護パス**を PR が変更したら、`Policy` チェックが **notice と job summary で通知**する。
このチェックは失敗しない。**マージのゲートは CODEOWNERS**（`@yuki-net/reviews`）で、
保護パスを変更する PR は `reviews` の承認が必要。

- path routing ではなく **PR 全体の性質**なので route にしない。`ci.yml` の独立 job
- `pull_request` のときだけ走る。`develop` / `main` への push では走らせない（マージ済みの正当な変更で通知し続けない）
- ラベル・コメントによる免除は無い（AI と人間が同じアカウントのため、AI が自分で免除できてしまう）
- 判定を変える `scripts/ci/policy.py` 自体も保護パス
- `Gate` は policy に依存しない。**CI の赤を本物の失敗だけにする**ため、マージのゲートは CODEOWNERS に任せる
- bootstrap も同じ扱い（`reviews` の承認、または管理者の bypass）

ローカルでは次で確認できる（保護パスがあれば notice を出し、終了コードは 0）。

```powershell
python -m scripts.ci.policy --base origin/develop
```

## lint のカタログ（lints/）

レビューで見つけた実装ミスを、次からは機械で止める。**1 ルール = 1 カタログ**で、
カタログ・実装・テスト・fail/pass の fixture を揃える。

| 場所 | 内容 |
| --- | --- |
| `lints/README.md` | 索引と追加手順、手段の優先順位（design → static → test → schema → policy → prose） |
| `lints/catalog/<id>.md` | 何を検知するか、直し方、例外、導入背景（先頭に front matter） |
| `lints/fixtures/<id>/fail` / `pass` | 落ちる例・通る例。**fail が落ちることを CI で証明する** |
| `lints/baseline.json` | 行数上限の既存違反（ラチェット） |

- `scripts/ci/test_catalog.py` が三者一致（カタログ・実装・テスト）と fixture の発火を検査する
- `lints/` の変更は `repository` route が選ばれ、同時に保護パスとして `Policy` も赤くなる
- 設計で消せるものを lint にしない。`remedy` が `design` 以外なら `why_not_design` を書く

## route 一覧

`python -m scripts.ci.run --list` で確認できる。

| route | `runs_on` | 主な検証 |
| --- | --- | --- |
| `repository` | linux, windows | `scripts/check.py repository architecture`（CI・拡張・開発コマンドの Python テスト、アーキテクチャ検査） |
| `format` | linux | 整形チェック（workspace / dev-session）。OS 非依存なので 1 回だけ |
| `lint` | linux, windows | clippy。Linux は backend、Windows は workspace 全体（`cfg(windows)` を検査するため全 OS）。診断は JSON で集め、注釈とサマリにする |
| `dev_commands` | windows | 開発起動コマンド・`dev-session` のテスト |
| `rust_core` | linux, windows | backend 全体の architecture / test と外部拡張 component |
| `host` | windows | Host の architecture / test / build と Web 公開 |
| `extensions` | windows | 拡張の native / PTY 検証（fixture のビルド、`extension-runtime`、`local-process` の PTY、PTY 拡張） |
| `desktop` | windows | Desktop の architecture / test / build と GPUI patch 検証 |
| `mobile` | linux, windows | KMP のユニットテストと Android ビルド（Linux では `./gradlew`、Windows では `gradlew.bat`） |
| `web` | linux, windows | Web のビルドと接続処理テスト（`{npm}` が OS の実行ファイル名になる） |
| `sites_docs` | linux | 利用者向けドキュメントサイト（`sites/docs`）のビルド。job 名は `Site Docs` |

`format` と `lint` は path 規則ではなく、**Rust を含む route が選ばれたら自動で足す**（`plan.py`）。整形・静的検査は全体に掛けるものなので、領域ごとに重複させない。

## lint の診断表示

`lint` は `-D warnings` で早期に止めず、**collect-then-fail** で診断を集める。

- `cargo clippy --message-format=json --keep-going` で最後までビルドする
- `scripts/ci/diagnostics.py` が `compiler-message` を読み、人間向けの `rendered` をログに流す
- 診断ごとに `::warning` / `::error file=...,line=...,col=...` の注釈を出す（GitHub ではファイル別に並び、クリックで飛べる）
- job サマリに **ルール別・ファイル別の件数**を出す（`$GITHUB_STEP_SUMMARY`）
- 診断が 1 件でもあれば step を失敗にする（cargo の終了コードだけに頼らない）

警告では cargo が止まらないので、依存関係のないクレートの診断も 1 回で出る。型エラーなどで
コンパイル自体が失敗した場合は、そのクレートに依存するクレートはビルドされない（これは避けられない）。

`--message-format=json` は cargo のビルド開始イベントを出さないため、ログには完了した
クレートを `Compiling <name>` として出す。進捗の細かさより、全診断が 1 回で揃うことを優先する。

GitHub の注釈には表示件数の上限があるため、大量に出た場合は job サマリ（全件の集計）と
ログ（全文）で確認する。

## サイト（sites/）

デプロイする静的サイトは `sites/<name>/` に置き、**サイトごとに route を分ける**。触っていないサイトは path routing で選ばれないので、CI はそのサイトをビルドしない。

| 場所 | 内容 |
| --- | --- |
| `sites/docs/` | 利用者向けドキュメント（Astro Starlight） |
| `sites/home/` | ホームページ（予定） |
| `docs/` | 仕様・設計の markdown（サイトではない） |

- サイトを足すときは `routes/sites_<name>.py` と `paths.py` の規則をセットで足す
- デプロイはまだ行わない。将来 `main` への push を契機に、サイトごとの workflow で行う（検証は CI、公開は別 workflow）

GitHub の job 名は `name` と `runs_on`（または `target`）から作る（例 `Host / Windows`, `Mobile / Android / Windows`）。

## ローカルで回す

```powershell
python -m scripts.ci.run --list                  # route / runs_on / 前提を確認
python -m scripts.ci.run repository              # route 全体
python -m scripts.ci.run rust_core --step lint   # step を絞る
python -m scripts.ci.run desktop --json          # エージェント向け（ログを抑制）
python -m scripts.ci.run host --os windows       # CI と違う OS として実行する
python -m scripts.ci.run host --base origin/develop  # Step.paths を差分で判定する
python -m scripts.ci.measure host                # step 別の所要時間を並べる
```

- 成功した step の出力は捨てる。失敗した step だけ末尾 40 行を表示し、全文は `.ci/logs/<route>/<step>.log` に残る
- `--json` は `{route, name, ok, steps:[{name, ok, seconds}]}` だけを返す。ログを読まずに成否を判断できる
- 前提（cargo / node / wasm-bindgen / java / gradle）が無い route は実行せず理由を表示する。`--strict` を付けると失敗扱いになる
- 手元では**手元の OS の step**を実行する。`runs_on` に無い OS でも警告を出して実行する（他 OS のふりはしない）
- `--os` は CI の matrix が渡す。「その OS の variant として実行する」の意味で、ローカルで確かめたいときにも使える
- `{npm}` と `{gradlew}` は対象 OS のコマンド名に展開する（`npm` / `npm.cmd`、`./gradlew` / `gradlew.bat`）
- Windows では `.cmd` / `.bat` を `cmd /c` 経由で起動する（`CreateProcess` が直接実行できないため）
- `{runner_temp}` はローカルでは job ごとに空のディレクトリを作り直す（CI の `RUNNER_TEMP` と同じ前提。前回の残骸で stage が落ちないように）
- 端末が ANSI に対応していない場合は最下行の更新をやめ、確定行だけを出す
- step の上限は `Step.timeout_minutes`、無指定なら `Route.timeout_minutes` から 10 分（後処理のキャッシュ保存分）を引いた値

## まとめて回す（GitHub と同じ並列）

```powershell
python -m scripts.ci.watch                  # PR の差分 + 未コミット
python -m scripts.ci.watch --worktree       # 未コミットの変更だけ
python -m scripts.ci.watch --full           # 全 route
python -m scripts.ci.watch host desktop     # route を指定
python -m scripts.ci.watch --jobs 2         # 同時実行数を絞る
```

route ごとに 1 job（**この機械の OS**）を並列で起動し、全 job を 1 画面に出す。名前は GitHub に出る job 名（`Host / Windows`, `Mobile / Android / Windows`）に合わせるが、**手元の OS で実行している以上、その OS 名で出す**（Linux のふりはしない）。

```
CI  worktree

OK Host / Windows             [########--] 14/18   12m03s
>> Desktop / Windows          [#####-----]  9/18    7m41s  workbench/ui/src/shell/layout.rs
.. Web / Windows              [----------]  0/3      -      (waiting)

[2/3 done] 12m34s  Ctrl+C to stop
```

- 代替画面バッファ（vim / less / htop と同じ）に切り替え、**毎フレーム全画面を描き直す**。終了時は元の画面に戻り、最終結果だけを残す
- **行数を数えてカーソルを戻すことはしない**。折り返しやスクロールで数え間違えると古い行が残るため
- 各フレームは端末幅で切り、端末の高さに収める（はみ出すと代替画面内でスクロールして上端が欠ける）
- 右側は**いま処理しているファイル**。出力が変わると表示も変わるので、止まっていないことの目安になる
- ANSI が使えない端末（パイプ・リダイレクト・VT 無効）では全画面をやめ、**終わった job の確定行だけ**を追記する
- `Ctrl+C` で起動した job を子孫ごと止める（終了コード 130）
- `OK` は緑、`NG` は赤、`>>` は黄、`..` は待機。記号は ASCII なので cp932 の端末でも崩れない（色は TTY のときだけ付く）
- 全部通れば 0、1 つでも失敗すれば 1。前提不足で実行しなかった job は skip 扱いで失敗にしない
- 失敗すると、終了時に**どの job がどの step で何を出して落ちたか**を出す

```
1 passed  1 failed

Host / Windows  Test Host
    error[E0433]: failed to resolve: use of undeclared crate or module `foo`
    logs: .ci/logs/host
```

- `--json` で最後に job ごとの成否を出し、`--no-color` で色と上書き描画を切る
- 状態は `.ci/state/<job>.json`、step のログは `.ci/logs/<route>/<step>.log`

## GitHub での見え方

`ci.yml` は job を 4 つしか持たないが、次の情報は失われない。

| 見え方 | 手段 |
| --- | --- |
| job 名 | matrix の `name`（例 `Desktop / Windows`） |
| step の折りたたみ | `report.group()` が `::group::` / `::endgroup::` を出力 |
| 失敗の注釈 | `report.error()` が `::error::` を出力 |
| 実行時間の表 | `report.write_summary()` が `$GITHUB_STEP_SUMMARY` に Markdown 表を書く |
| lint の診断 | `diagnostics.py` が `::warning` / `::error file=...,line=...` を出し、サマリにルール別・ファイル別の件数を書く |
| route の再実行 | matrix の `route.job` 単位で再実行できる |
| 実行 OS | matrix の `route.os` を `run.py --os` に渡す |

Actions UI の step 単位プログレスバーだけは失われる。代替は job サマリの表。

## 検証を追加する

1. `scripts/ci/routes/<route>.py` の `Route.steps` に `Step` を足す
2. 必要なら `Route` の前提（`rust` / `node` / `wasm_bindgen` / `java` / `gradle`）を埋める
3. OS 固有の step なら `routes/platforms/<route>_<os>.py` に `STEPS` を置く（route ファイルは触らない）
4. `python -m scripts.ci.run <route> --step <新しい step 名>` でローカル確認
5. 新しい path を検証対象にするなら `scripts/ci/paths.py` の `PATH_RULES` も更新する

step は shell 文字列ではなく argv で書く。`&&` や `$LASTEXITCODE` に頼ると失敗の検出が抜ける。

## route を追加する

1. `scripts/ci/routes/<new>.py` に `Route` を書く（`runs_on` を必ず埋める）
2. `scripts/ci/routes/__init__.py` の import と `ORDER` に足す
3. `scripts/ci/paths.py` の `PATH_RULES` に、その route を選ぶ path を足す
4. OS ごとに step が違う場合は `scripts/ci/routes/platforms/<route>_<os>.py` を足すだけ（上の 1〜3 は変更不要）
