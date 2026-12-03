---
name: verify-snowfairy
description: UI・Web・描画・入力・ウィンドウ・Dock・Inspector・接続・起動を変更したときに、Snowfairy を実ウィンドウと実ブラウザー（Playwright）で検証する。PR 本文へ実行コマンドとエビデンスを残す。
---

# verify-snowfairy

UI やウィンドウの変更は、ユニットテストやビルドが通るだけでは完了にしない。実際のアプリウィンドウとブラウザーで描画・入力・起動を確認し、PR 本文に証拠を残す。

バックエンド、Python、ドキュメントだけの変更ではこのスキルを実行しない。`run-ci` だけでよい。

## 何を検証するか

| 変更 | 必須の検証 |
| --- | --- |
| Web UI・Web 画面（`apps/web/`、`client/ui` など Web に現れる UI） | **Playwright** で実ブラウザーの描画・入力・操作を確認 |
| Desktop UI・描画・入力・クリック・キー操作 | `#[gpui::test]` などで実ウィンドウ上の状態と描画を検証。`client/ui` など Web と共通の変更では Playwright も必須 |
| ウィンドウ・Dock・起動経路 | `cargo build -p snowfairy` 後に `./tools/test_window_host.ps1` |
| Inspector の表示・計測・開閉 | `./tools/test_inspector.ps1 -Binary target/debug/snowfairy.exe` |
| Host / Web の接続 | `run-ci` の `host` / `web` に加え、Playwright で接続・再接続を確認。起動経路に触れたらウィンドウスモークも実行 |

複数に当てはまる場合は、該当する検証をすべて実行する。Playwright を実行できない環境では、完了扱いにせず、未実行の理由と残存リスクを PR に書く。

## 1. UI・操作の検証（Desktop）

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

## 2. Playwright（UI / Web 変更では必須）

Web UI と、Web に現れる共通 UI の変更では、Playwright で実ブラウザーの動作を確認する。対象は描画だけではなく、クリック・入力・キーボード操作・画面遷移・再読み込みまで含める。

### 準備

```powershell
cd apps/web
npm ci
npm run build
```

### UI のみを確認する場合（Host なし）

`Run Web (Page)` を起動するか、次を実行する。

```powershell
cargo run -p snowfairy-web -- --listen 127.0.0.1:4747 --dist apps/web/dist
```

Playwright で `http://127.0.0.1:4747/?demo=1` を開く。`?demo=1` はメモリー上のサンプル Workspace で UI を起動する。

### Host 接続を含む場合

1. `Run Host` と `Run Web` を起動する。
2. Desktop の設定から招待リンクを発行する。
3. Playwright で招待リンクを開き、Workspace が表示されることを確認する。
4. ページ再読み込み、Workspace 切り替え、切断・再接続のうち変更した経路を確認する。

### Playwright で確認すること

- ページがコンソールエラー無しで起動する。既知の警告を許容する場合は、その内容と理由を書く。
- 変更した操作を実際にクリック・入力・キー操作し、期待する表示や状態になる。
- UI 変更では Before / After が分かるスクリーンショットを撮る。動きが重要な場合は動画も撮る。
- 再読み込みや起動経路を変えた場合は、リロード後の復元・再接続を確認する。
- ネットワークエラー、WebTransport / WebGPU の失敗、無音の例外を確認する。
- スクリーンショットはリポジトリへコミットせず、PR に添付する。保存先のパスと対応する画面名を記録する。

## 3. ウィンドウ・Dock・起動のスモーク

```powershell
cargo build -p snowfairy
./tools/test_window_host.ps1
```

- 既定では `target/debug/snowfairy.exe` を使う。別のバイナリを使うときは `-Binary <path>`。
- スクリプトは一時 workspace でアプリを非表示起動し、`baseline sample begin` / `idle sample begin` の各段階で CPU を計測する。
- 最後に `WINDOW_HOST_SMOKE_PASS`、終了コード 0、`panicked` が無いこと、編集内容が保存されることを確認する。
- 失敗した場合は、表示された `Smoke stage missing` / `Native Window smoke failed` とログの末尾を報告する。タイムアウトやマーカーを緩めて通さない。
- Windows のデスクトップセッションで実行する。CI では実行されないため、ローカル結果を PR に残す。

## 4. Inspector の検証

```powershell
cargo build -p snowfairy
./tools/test_inspector.ps1 -Binary target/debug/snowfairy.exe
```

- `normal` / `visible` / `picking` の各モードで CPU、WorkingSet、Private を計測する。
- `INSPECTOR_NATIVE_SMOKE_PASS` と `WINDOW_HOST_SMOKE_PASS` の両方、終了コード 0、`panicked` が無いことを確認する。
- 開閉や表示の変更では、計測値が大きく悪化していないことも確認する。値は PR に要約して載せる。

## PR に残すエビデンス

PR 本文の `## 検証エビデンス` に、次を書く。`run-ci` の結果と、UI / Web 変更時の Playwright 結果は必須。

- 実行した `run-ci` のコマンドと route、結果（pass / fail、失敗 step）
- Playwright の対象 URL・画面、実行した操作、期待結果と実際の結果
- Playwright のスクリーンショット（Before / After）や動画への参照
- コンソール / ネットワークエラーの有無
- ウィンドウスモークや Inspector の計測値（実行した場合）
- Playwright を実行しなかった場合は、その理由と残存リスク（UI / Web 変更では原則不可）

例:

```text
- `python -m tools.ci.run repository` → pass
- Playwright: `http://127.0.0.1:4747/?demo=1` を開き、パネル divider をドラッグ
  → 幅が変わり、リロード後も保持。コンソールエラーなし。`after-panel-resize.png` を添付
- `cargo test --locked -p client-shell gpui_panels_fit_after_window_shrink_and_restore` → pass
- `./tools/test_window_host.ps1` → WINDOW_HOST_SMOKE_PASS、exit 0
```

スクリーンショットや動画が UI 変更の比較に必要な場合は、対象ウィンドウ・対象ページだけを撮る。全画面キャプチャを既定にしない。

## 禁止事項

- 実行せずに「UI 確認済み」「Playwright 確認済み」と書かない。
- UI / Web 変更で Playwright を省略したまま、PR を Ready for review にしない。
- スモークのマーカー、待ち時間、CPU 条件を緩めて通さない。
- Playwright のスクリーンショットや生成物をリポジトリへコミットしない。
- 失敗を一時的なものとして無視しない。再現手順と残存リスクを書く。
- バックエンドや Python だけの変更に、このスキルを理由なく適用しない。
