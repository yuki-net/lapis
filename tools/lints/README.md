# lints — HIR が要る検査（dylint）

ルールの正本は**コードと単体テスト**。検査の定義を Markdown で別に持たない（カタログ・
三者一致テスト・それ専用の fixture は持たない）。

- アーキテクチャ検査は `tools/checks/`（1 検査 1 ファイル）。直し方はエラーメッセージに書く。
- rustc の解決結果（HIR）が要る検査だけ、このディレクトリの `dylint/` に置く。

## どの手段で止めるか（上から順に強い）

| 手段 | 使いどころ |
| --- | --- |
| 型・境界・データ構造 | そのバグのクラス自体を消せるなら、設計で消す |
| `tools/checks/` の検査 | path・依存方向・識別子・行数など、テキストと crate 構成で判定できるもの |
| `tools/lints/dylint` | 名前ではなく rustc の解決結果で判定する必要があるもの |
| 回帰テスト | 振る舞い・並行性・状態遷移・タイムアウト |
| 人間の確認 | 検査・CI の仕組み自体の変更（`tools/checks/protected_paths.py`） |

**設計で消せるものを lint で覆わない。**

## 構成

```
tools/lints/
  README.md                       # このファイル
  dylint/                         # 独立 workspace（nightly + rustc-dev）
    src/<rule>.rs                 # 1 ルール 1 ファイル。file 名がそのまま lint 名になる
    fixtures/<rule>/fail, pass/   # UI テストの入力（.rs と同名の .stderr を対で置く）
    tests/ui.rs                   # fixtures を UI テストとして走らせる
```

## ルールを足す

1. `dylint/src/<rule>.rs` に `declare_lint!` と lint pass を書く
2. `dylint/src/lib.rs` の `register_lints` に登録する
3. `dylint/fixtures/<rule>/fail` と `pass` に `.rs` と同名の `.stderr` を対で置き、`dylint/tests/ui.rs` にテストを足す
4. `tools/ci/routes/dylint.py` の `RULES` に足す（`tools/ci/test_routes_dylint.py` が実装との一致を検査する）

`fail` が実際に落ちることを CI で証明できないルールは入れない。fixture が無いルールは、
半年後に静かに発火しなくなる。

CI では `dylint` route が本体 workspace 全体に `cargo dylint --all` を掛け、違反で落ちる
（warn のままでは素通りするため、`DYLINT_RUSTFLAGS` で自作ルールだけ error に上げている）。
ローカルでは次の 2 つで検証できる。

```sh
cd tools/lints/dylint && cargo test   # UI テスト（fixture の fail/pass）
cd tools/lints/dylint && cargo dylint --all
```

CI と同じ条件で本体 workspace に当てるには `python -m tools.ci.run dylint`。
`cargo-dylint` / `dylint-link` が無ければ skip する。版と toolchain は
`tools/ci/routes/dylint.py` と `dylint/rust-toolchain.toml` が正本。

Windows で repo の path が長いと link が `LNK1104` で落ちる。その場合は
`CARGO_TARGET_DIR` に短い path を渡す。

## 保護パス

`tools/lints/`・`tools/checks/`・`tools/ci/` 自体が保護パス。ルールを弱める変更（上限の
引き上げ、fixture の削除、検査の無効化）は `Policy` が notice で通知し、
`@yuki-net/reviews` の承認が必要になる。
