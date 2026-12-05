---
id: ui-thread-blocking-io
remedy: static
why_not_design: 描画中に std の API を呼ぶこと自体は型で禁止できず、呼び出しの位置（描画経路の中）は型に現れない。
scope: rust
implementation: rust:tools/lints/dylint/src/ui_thread_blocking_io.rs#UiThreadBlockingIo
test: rust:tools/lints/dylint/tests/ui.rs#ui_thread_blocking_io
added: 2026-12-05
---

# 描画中のブロッキング I/O

## 何を検知するか

`Render` / `RenderOnce` / `Element` の impl の中で、呼び出しが次のいずれかに解決される式。

- `std::fs::` 配下（`read`・`write`・`File::open` など）
- `std::process::Command::` 配下（`output`・`status`・`spawn`）
- `std::io::stdio` 配下（`stdin` の読み取り）
- `std::thread::sleep`
- `std::net::TcpStream::connect`
- `::block_on` で終わる path（executor の同期実行）

判定は名前ではなく rustc が解決した path で行うため、同名の別関数は拾わない。

## 直し方

I/O を描画の外へ出す。値は state に持たせ、描画はその値を読むだけにする。
非同期の取得は描画ではなく task 側で行い、結果を state に書いて再描画を要求する。

## 例外

なし。描画中に I/O が必要になった時点で、状態の持ち方（何を先に読み込むか）が誤っている。

## 限界

- 描画から呼ばれる関数の中で I/O しても検出しない（呼び出しグラフは追わない）。関数を分けると
  検出できないため、I/O を描画の外へ出す修正と併せて使う。
- trait 名で描画経路を判定するため、`Render` 以外の名前で描画を実装すると検出しない。
