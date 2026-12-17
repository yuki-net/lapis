# 04. 開発環境・IntelliJ IDEA・Compose Hot Reload

## 1. 想定開発環境

- **IDE:** IntelliJ IDEA（推奨プラグイン: Kotlin Multiplatform, Compose Multiplatform, Rust（Phase 2 `crdt-bridge` 時）, Docker）
- **JDK:** JDK 21（Gradle Toolchain で統一）
- **Android 開発:** Android SDK（Phase 1 の Android ビルド・確認用）
- **Rust Toolchain:** Phase 2 の `crdt-bridge`（`yrs`）実装時に導入
- **Docker:** Phase 2 以降のコンテナ検証用

## 2. 共有 `.run/` 実行構成

リポジトリの `.run/` は Git 管理対象（`.gitignore` で除外解除済み）です。IntelliJ IDEA でプロジェクトを開くと、ツールバー右上の実行構成ドロップダウンに自動表示されます。

| 実行構成名 | 種別 / コマンド | 利用 Phase | 用途 |
| :--- | :--- | :--- | :--- |
| `Lapis Desktop (Hot Reload)` | Gradle `:composeApp:hotRunDesktop --auto` | Phase 1〜 | Compose Hot Reload 有効で Desktop UI を起動（保存/再コンパイルで自動反映） |
| `Lapis Desktop (Run)` | Gradle `:composeApp:run` | Phase 1〜 | 通常の Desktop アプリ起動 |
| `Lapis Android (Assemble Debug)` | Gradle `:composeApp:assembleDebug` | Phase 1〜 | Android デバッグ APK ビルド検証 |
| `Lapis Server (Run)` | Gradle `:server:run` | Phase 2〜 | Ktor API サーバーをローカル起動（ポート `8080`） |
| `Lapis Docker Compose (Up)` | Shell `docker compose up --build` | Phase 2〜 | Docker 単体環境の起動 |
| `Lapis Web (Run)` | Gradle `:composeApp:wasmJsBrowserDevelopmentRun` | Phase 4 | Web（Wasm）開発サーバー起動 |
| `Lapis Tests (All)` | Gradle `check` | Phase 1〜 | 全テスト・静的解析 |
| `Lapis Build (All)` | Gradle `assemble` | Phase 1〜 | 全モジュールビルド |

## 3. Compose Hot Reload ボタンの有効化ルール（Phase 1 実装時に組み込むこと）

Phase 1 で Gradle スキャフォールドを作る際は、以下の前提で組み込むこと。

1. `composeApp` の Desktop ターゲット名は必ず **`jvm("desktop")`** とする（`.run/Lapis Desktop (Hot Reload).run.xml` と一致させるため）。
2. JetBrains の Compose Hot Reload Gradle プラグイン（`org.jetbrains.compose.hot-reload`、最新安定版を公式リリースで確認して固定）を `:composeApp` へ適用する。
3. これにより、以下 2 つの操作が両方使えるようになる。
   - ツールバーの `Lapis Desktop (Hot Reload)` 実行ボタン（`--auto` による自動リロード）
   - IntelliJ IDEA の Compose Hot Reload プラグイン / ガター・実行ボタン（手動リロード・状態保持再描画）

※ もし使用するプラグインのバージョン仕様でタスク名が変わった場合は、`.run/Lapis Desktop (Hot Reload).run.xml` と本ドキュメントを同時に更新する。

## 4. その他のおすすめ環境ファイル（導入済み）

- `.gitignore`: `.idea/` は無視しつつ `.run/` を追跡、Rust `target/`・SQLite・`.env`・ローカルゴミ箱 `.lapis/trash/` を除外。
- `.editorconfig`: Kotlin/Gradle 4 スペース、XML/YAML/JSON/MD/HTML 2 スペース、UTF-8、LF。
- `.gitattributes`: OS 間での改行差分事故を防止（シェルスクリプト・コード・`.md` は LF 統一）。
- `AGENTS.md`: ゴールコマンドで走る実装エージェント向けの正本インデックスと絶対ルール。
- `.github/PULL_REQUEST_TEMPLATE.md`: 完走後レビュー時の確認チェックリスト。

## 5. コマンドでの動作確認・レビュー導線

- 基本検証: `./gradlew check && ./gradlew assemble`
- Desktop Hot Reload: `./gradlew :composeApp:hotRunDesktop --auto`
- Desktop 通常起動: `./gradlew :composeApp:run`
- Android デバッグビルド: `./gradlew :composeApp:assembleDebug`
- サーバー起動（Phase 2〜）: `./gradlew :server:run`
