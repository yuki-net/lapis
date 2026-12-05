---
id: stale-async-write
remedy: static
why_not_design: await の後に状態を書くこと自体は型で禁止できず、どの結果が古いかは実行順序に依存する。
scope: rust
implementation: rust:tools/lints/dylint/src/stale_async_write.rs#StaleAsyncWrite
test: rust:tools/lints/dylint/tests/ui.rs#stale_async_write
added: 2026-12-05
---

# 古い非同期結果による状態の上書き

## 何を検知するか

async fn・async ブロック・async closure の中で、`.await` の後に `self.<field> = <await の結果>`
で状態を書き、その間で世代を確認していない箇所。

- 「await の結果」は、`.await` を受けた変数を読んでいるか、右辺に `.await` を含むかで判定する
- 引数や定数を書くだけの箇所は対象外（await の結果ではないため）
- `if` / `match` の条件に `token`・`generation`・`epoch`・`sequence`・`applies` を
  含む名前が現れていれば、確認済みとして扱う

## 直し方

await の前に世代（`generation`・`epoch`・要求の `token`）を控え、await の後に控えた値と
現在の世代を比べる。違えば結果を捨てて return する。世代の管理は
`client/runtime` の `RequestToken`・`EditEpoch`・`ResponseGate` に合わせる。

## 例外

なし。古い結果を捨てる判断は、状態の所有者（世代を持つ型）に置く。

## 限界

- `self.<field> = ...` の直接代入だけを見る。`borrow_mut()` や `state.set(..)` 経由の書き込みは
  検出しない。
- 世代の確認を名前で判定するため、別の名前で世代を持つと検出しない。新しい世代の型を
  足すときは `GUARD_NAMES` に名前を追加する。
- 状態を書き換える関数へ await の結果を渡す形（`self.state.apply(reply)`）は検出しない。
