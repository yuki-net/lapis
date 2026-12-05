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

500 行を超える Rust ファイル。`target/`・`vendor/`・`node_modules/` は除く。500 行ちょうどは通る。

## 検知ロジックの場所

`tools/check_architecture.py` の `check_file_length()`。上限は同ファイルの定数
`FILE_LENGTH_LIMIT`（500）。例外を登録する場所は無い。

## エラーメッセージ

```
client/ui/src/desktop/window_host/native_smoke.rs: 502 行は上限 500 行を超える（ファイルを分割する）
```

## 直し方

ファイルを分割する（test module・型・impl を別ファイルへ）。上限の引き上げや例外登録では
解消しない。

## 例外

なし。上限は定数で、超過の解消手段は分割だけ。

## 導入背景

大きなファイルは、変更のたびにコンフリクトとレビュー負担を増やし、エージェントが
全体を読み切れなくなる。3,000 行の上限では 1,000〜2,000 行規模の肥大化が放置されたため、
上限を 500 行に引き下げて分割を促す。既存違反を記録する baseline は持たず、
超過は分割だけで解消する（Issue #570）。
