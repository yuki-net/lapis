---
name: verify-snowfairy
description: UI・描画・入力・ウィンドウ・Dock・Inspector・接続・起動を変更したときに、Snowfairy を実ウィンドウで動かして検証する。PR 本文へ実行コマンドと確認結果を残す。
---

# verify-snowfairy

UI やウィンドウの変更は、ユニットテストやビルドが通るだけでは完了にしない。実際のアプリウィンドウで描画・入力・起動を確認し、PR 本文に証拠を残す。

バックエンド、Python、ドキュメントだけの変更ではこのスキルを実行しない。`run-ci` だけでよい。

## 何を検証するか

| 変更 | 検証 |
| --- | --- |
| UI・描画・入力・クリック・キー操作 | `#[gpui::test]` などで実ウィンドウ上の状態と描画を検証 |
| ウィンドウ・Dock・起動経路 | `cargo build -p snowfairy` 後に `./tools/test_window_host.ps1` |
| Inspector の表示・計測・開閉 | `./tools/test_inspector.ps1 -Binary target/debug/snowfairy.exe` |
| Host / Web の接続 | `run-ci` の `host` / `web` を実行。起動経路に触れたらウィンドウスモークも実行 |

複数に当てはまる場合は、該当する検証をすべて実行する。

## 1. UI・操作の検証

変更した UI のクレートを対象に、`#[gpui::test]` のテストを実行する。まず対象のテスト名を確認し、次にそのテストを単独で実行する。

```powershell
cargo test --locked -p client-shell <test名>
cargo test --locked -p terminal-ui <test名>
cargo test --locked -p client-ui <test名>
cargo test --locked -p snowfairy <test名>
```

- 描画結果だけでなく、入力・クリック・フォーカス・レイアウトの変化など、利用者が観測する振る舞いを assert する。
- 変更した操作経路に対応するテストが無い場合は、`#[gpui::test]` で回帰テストを追加する。
- テストが実ウィンドウを開かない場合、そのテストだけで「実ウィンドウ確認済み」としない。必要なら次のスモークも実行する。

## 2. ウィンドウ・Dock・起動のスモーク

```powershell
cargo build -p snowfairy
./tools/test_window_host.ps1
```

- 既定では `target/debug/snowfairy.exe` を使う。別のバイナリを使うときは `-Binary <path>`。
- スクリプトは一時 workspace でアプリを非表示起動し、`baseline sample begin` / `idle sample begin` の各段階で CPU を計測する。
- 最後に `WINDOW_HOST_SMOKE_PASS`、終了コード 0、`panicked` が無いこと、編集内容が保存されることを確認する。
- 失敗した場合は、表示された `Smoke stage missing` / `Native Window smoke failed` とログの末尾を報告する。タイムアウトやマーカーを緩めて通さない。
- Windows のデスクトップセッションで実行する。CI では実行されないため、ローカル結果を PR に残す。

## 3. Inspector の検証

```powershell
cargo build -p snowfairy
./tools/test_inspector.ps1 -Binary target/debug/snowfairy.exe
```

- `normal` / `visible` / `picking` の各モードで CPU、WorkingSet、Private を計測する。
- `INSPECTOR_NATIVE_SMOKE_PASS` と `WINDOW_HOST_SMOKE_PASS` の両方、終了コード 0、`panicked` が無いことを確認する。
- 開閉や表示の変更では、計測値が大きく悪化していないことも確認する。値は PR に要約して載せる。

## PR に残す証拠

PR 本文の「検証・再現手順」または「UI確認・スクリーンショット」に、次を書く。

- 実行したコマンド（コピーできる形）
- 結果（成功 / 失敗、終了コード、主要なマーカー）
- スモークの計測値（CPU、メモリ）を確認した場合はその要約
- 未確認の OS・環境・操作経路と、その理由

例:

```text
- `cargo test --locked -p client-shell gpui_panels_fit_after_window_shrink_and_restore` → pass
- `cargo build -p snowfairy` → pass
- `./tools/test_window_host.ps1` → WINDOW_HOST_SMOKE_PASS、exit 0、baseline/idle とも CPU 1% 未満
```

スクリーンショットや動画が UI 変更の比較に必要な場合は、対象ウィンドウだけを撮る。全画面キャプチャを既定にしない。

## 禁止事項

- 実行せずに「UI 確認済み」と書かない。
- スモークのマーカー、待ち時間、CPU 条件を緩めて通さない。
- 失敗を一時的なものとして無視しない。再現手順と残存リスクを書く。
- バックエンドや Python だけの変更に、このスキルを理由なく適用しない。
