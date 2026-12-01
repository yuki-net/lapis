---
id: file-length
remedy: design
scope: rust
implementation: tools.check_architecture:check_file_length
test: tools.ci.test_catalog:CatalogTests.test_file_length_fixtures
added: 2026-11-23
---

# ファイル行数の上限（500 行）

## 何を検知するか

500 行を超える Rust ファイル。`target/`・`vendor/`・`node_modules/` は除く。

- 上限を超える**新しい**ファイル → エラー（baseline への記録は人間の判断）
- `tools/lints/baseline.json` より**増えた** → エラー
- baseline より**減った** → baseline を下げるまでエラー（ラチェット）
- 上限以下になったら baseline から削除する

## 検知ロジックの場所

`tools/check_architecture.py` の `check_file_length()`。上限は `tools/lints/baseline.json` の
`limit` から読み、既存違反は `files` に実際の行数を記録する。

## エラーメッセージ

```
extensions/terminal/ui/src/state/tests.rs: 2100 行 -> 2119 行に増えた（上限 500 行）
```

## 直し方

1. まずファイルを分割する（test module・型・impl を別ファイルへ）。これが本来の修正
2. どうしても今の PR で分割できない場合だけ、人間が `tools/lints/baseline.json` の値を
   **実際の行数**に更新する。増やす更新はレビューで理由を確認する

## 例外

なし。`tools/lints/baseline.json` に記録された 109 ファイル（2026-11-29 時点）だけが現状の負債で、
これは「増やさない」ためのラチェットであり、恒久的な免除ではない。
対象ファイルの分割そのものは別 Issue で行う（Issue #437 のフォローアップ）。

## 導入背景

大きなファイルは、変更のたびにコンフリクトとレビュー負担を増やし、エージェントが
全体を読み切れなくなる。3,000 行の上限では 1,000〜2,000 行規模の肥大化が放置されたため、
上限を 500 行に引き下げて分割を促す。`AGENTS.md` の「不要な抽象化を作らない」と衝突しないよう、
**まず増加を止める**ところから始める。既存の超過ファイルを baseline として記録し、
触った PR で自然に分割が進むようにする。
