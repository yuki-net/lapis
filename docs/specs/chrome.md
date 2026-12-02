# パネル外 UI の宣言と配置

パネル外のボタン・バー・メニュー・コマンドを、提供元の宣言と利用者の配置データへ分離する。目的は、機能追加のたびにヘッダー・メニュー・Keymap・Command Palette へ同じコマンドを書き足さず、後から配置編集（#526）を足してもデータ構造を作り直さないこと。

## 宣言と配置データ

- 宣言は `protocol/types/src/extension_ui/chrome.rs` の型を正本とする。コマンドは ID・ラベル・**必須アイコン**・既定ショートカット・Command Palette 表示可否・`InvokeCommand` 実行可否を持つ。`CommandDeclaration::validate` は空の ID・ラベル・アイコンを拒否する。
- バー項目はコマンドを参照し、面（上下左右）・領域（Start/Center/End）・推奨順を持つ。ラベルとアイコンはコマンド宣言から解決し、二重定義しない。
- メニューはルート宣言と項目宣言に分ける。項目はコマンド参照を持ち、参照が無い項目だけを明示的な無効項目として扱う。ショートカット表示は Keymap の解決結果を使い、Keymap に無い場合だけ `shortcut_hint` を表示する。
- 利用者データ `ChromeLayout` は上下バーの表示・フッター高さ・上バー項目順・タブ表示形式を持つ。`ShellState` が 1 Window の実行時状態として所有し、会話の ViewState や Workbench には含めない。

## 組み込みと拡張の共通ルート

組み込み機能も外部拡張と同じ公開型・同じ検証を通す。

- 外部拡張は独立契約 `lapis.extension.chrome`（`StaticChrome`）で宣言する。package の `chrome.json` を Host が読み、`StaticChrome::validate(owner)` を通して `HostExtensionContributions.chrome` に載せる。クライアントは古い Host の `chrome` 無し応答を無視できる。
- 組み込み機能は `client/shell/src/chrome/declaration` の表を起動時に `builtin_chrome() -> StaticChrome` へ変換する。コマンド・バー・メニューのデータはクライアント binary に含め、`ChromeRegistry::new()` が `StaticChrome::validate("lapis.core")` を通して登録する。外部 file の読み込みにはしない（起動順序と署名の外に置くため）。
- ヘッダー・メニューの描画は `ShellState.chrome_declarations`（`ChromeRegistry`）だけを読む。Keymap と Command Palette の組み込みコマンドは起動時に同じ `builtin_chrome()`（`StaticChrome`）を読む。停止した拡張の項目は `replace_extensions` が builtin から作り直して消す。
- ID は提供元の名前空間に束縛する。組み込みだけは既存の `lapis.command.*` を維持するため名前空間制約を外し、重複検査で一意性を保証する。メニュー項目の ID はメニュー単位で一意（同じ `new-window` を別メニューに置ける）。
- ルートメニュー（File / Edit / View / Window / Help）の宣言は組み込みだけが持つ。外部拡張は既存メニューへ項目を追加でき、新しいルートメニューは Stage 3 の動的メニュー対応まで宣言できない（宣言しても検証で拒否する）。
- 外部拡張コマンドの実行経路（Host への dispatch と結果の反映）はまだ無い。そのため外部拡張のバー項目・メニュー項目は宣言・検証・キャッシュだけを行い、描画はしない。押しても動かない入口を利用者に見せないための明示的な制限で、実行経路を追加した時点で描画を有効にする。

## 状態の所有

1 Window の表示状態は `ShellState` が一元的に所有する。

- タブの開閉・選択・並びは `DockLayout` / `PanelHost` だけが持つ。
- バー表示・フッター高さ・タブ表示形式は `ChromeState` が持つ。
- コマンド・バー・メニューの宣言は `ChromeRegistry` が持つ。

機能側はタブやバーの状態を複製せず、`ShellState` の API と `FeatureRegistry` の表示条件だけを使う。タブの正本は Host と共有する `ConversationViewState.layout`、ローカル復元は既存の `WorkspaceViewState` / Conversation 保存を使う。

## オフライン宣言キャッシュ

クライアントは直近の公開宣言と `ChromeLayout` をローカルに保持する（`client/state/src/declaration_cache.rs`）。目的は低回線・切断時でも画面枠と基本操作を維持し、再接続後に Host の宣言へ戻すこと。

- 有効期限は 7 日（`DECLARATION_CACHE_TTL_SECONDS`）。期限切れは宣言だけを捨て、利用者の配置は残す。
- 接続先 Host の識別子を scope として保存し、別 Host の宣言を混ぜない。scope が変わったら宣言だけを捨てる。
- `cache_version` が変わったら宣言を捨てる。配置は互換な限り残し、読み込み時に `ChromeLayout::normalized` で正規化する。
- 再接続時は Host の応答が正本。ローカル配置は削除せず、宣言に無い ID は描画時に無視する。同じ内容の再取得でも再適用し、停止・追加を確実に反映する。
- 宣言の取得失敗は最後のスナップショットを保持する。実際の接続終了時は接続所有の宣言を破棄し、別接続へ古い宣言を漏らさない。
- 保存は platform の repository 実装に任せる。Desktop は `declarations-v1.json` へ atomic write し、壊れた file は読み込みエラーとして扱って既定表示で起動する。

## バーの表示制御

- 上（バー）と下（フッター）は高さの遷移を持つ。閉じる際は現在高さから 0 へ外側方向に縮め、完了したら描画要素ごとアンマウントする。開く際は 0 から復帰する。
- 左・右・下の Zone は既存の `DockLayout` の開閉アニメーションを使い、バーの表示状態を二重に持たない。
- 外側余白は表示中のバー係数の最大値に比例させる。上下バーと左右 Zone がすべて閉じたときは余白 0 になり、4 辺ゼロの全面表示になる。
- 上・左・右の太さは固定。フッターだけ `ChromeLayout::bottom_bar_height` で可変とし、読み込み時に範囲へ正規化する。

## ウィンドウ操作オーバーレイ

`- □ ×` はヘッダーへ埋め込まず、ルート右上の独立オーバーレイとして描画する。ヘッダー表示中は常時表示し、非表示時は上端の細いバンド領域だけを残してボタンをアンマウントする。バンドで不透明度を遷移させ、隠れたら遷移完了後にアンマウントする。macOS はネイティブ traffic lights、Web はブラウザーの chrome を使うため対象外とする。

## スコープ

右クリックからの D&D 編集画面は #526 の範囲とし、この仕様には含めない。パネル内の UI ツリー描画と Panel 分割機能は Stage 3（#529）の範囲で、ここでは変更しない。
