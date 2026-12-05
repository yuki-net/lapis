# 開発時の起動

Windows で Desktop と Web を起動して確認する手順の正本です。押すボタン、ポート、保存先、ログイン手順はこのページにだけ書き、各領域の `README.md` はここを参照します。

## 入口は3つ

| 押すもの | 起動するもの |
| --- | --- |
| `Run Host` | Host だけ。Desktop と Web の両方がここへ繋がる |
| `Run Desktop` | Desktop だけ。Host の招待を待って接続する |
| `Run Web` | ページ配信だけ。TCP `4747`。`apps/web` の `npm run build` が先に必要 |

通常の Web 接続は `cargo dev` の Local Host と Desktop の設定から利用します。別起動 Host の招待発行は Desktop 設定では扱いません。

`Run Desktop (Hot Reload)` は `Run Desktop` の起動方法だけを変えたもので、Host の招待待ちと `target/dev-desktop/state` は共通です。

`.run` のその他は、`Build Web` と、ドキュメントサイト用の `Run Docs Site`・`Build Docs Site` です。Host なしで UI だけを確認するときは `Run Web` を起動して `http://127.0.0.1:4747/?demo=1` を開きます。

## ドキュメントサイト

利用者向けドキュメントサイト（`sites/docs`）は Astro Starlight で作っており、`Run Docs Site`（`npm run dev`）で `http://localhost:4321` を開けます。`Build Docs Site` は `npm run build` で `sites/docs/dist` を出力します。

`Run Host` などと違い、この2つは `sites/docs` の `node_modules` を前提にします。初回は `cd sites\docs; npm install` を実行してください。Node.js は Astro 7.4 が要求する 22.23.4 以上（CI は 24）が必要です。

## Host と Desktop の接続

`Run Host` は待受を始めた後に、Desktop 用の招待を `target/dev-desktop/desktop.json` へ書きます。中身は待受アドレス・サーバー名・Workspace ID・公開証明書と、1時間・1回限りの token です。Host を正常終了すると自分が書いたファイルを削除します。

ページ配信は接続情報ファイルを使いません。接続先と証明書ハッシュは Desktop が発行する invite v2 の招待リンクが持ちます（[Web](#web) を参照）。

`Run Desktop` は `--host target/dev-desktop/desktop.json` で起動し、招待が無ければ最大15秒待ちます。一度ペアリングすると `<state>/hosts/` に profile が残り、同じ Host へは profile で再接続するため、2回目以降は使用済みの token を使いません。

`--state-directory` を指定した Host は秘密鍵と証明書を `<state>/identity` に保存して再利用するため、Host を再起動しても Desktop の profile と Web の credential は無効になりません。

`Run Desktop` と `Run Desktop (Hot Reload)` は `--state-directory target/dev-desktop/state` を共有するため、profile・設定・復元状態は Run を跨いで残ります。同じ state を同時に使うと、設定とレイアウトは後から保存した側が残り、会話は保存時に競合を検出してエラーになります。

Desktop の接続先は `--host`、環境変数 `SNOWFAIRY_HOST_FILE`、ローカル Host の自動起動の順に解決します。どれも無ければ従来どおり自分で Local Host を起動するため、製品の通常起動と Run で経路は分かれません。`--host` で Host に接続するときは Host 側の Workspace を開くため、`--workspace` は渡しません。

## Desktop

| 操作 | 手段 |
| --- | --- |
| ローカル Host を自動起動して起動 | `cargo dev` |
| `Run Host` に繋いで起動 | `Run Desktop`、または `SNOWFAIRY_HOST_FILE` を設定して `cargo dev` |
| ファイルを開いて起動 | `cargo dev --open-file README.md` |
| Hot Reload で起動 | `Run Desktop (Hot Reload)` または `cargo dev-hot-reload` |

```powershell
# Run Host に繋ぎたいとき（Run Desktop と同じ動き）
$env:SNOWFAIRY_HOST_FILE = "target/dev-desktop/desktop.json"; cargo dev
```

`cargo dev` も `Run Desktop` も Desktop と Host の両方をビルドします。2段階ビルドはありません。`Run Host` だけは Desktop を起動しないため Host だけをビルドし、Desktop のビルドが壊れていても Host は起動できます。`Run Desktop (Hot Reload)` は Host を Cargo で、Desktop を修正版 `dx` でビルドします。

`cargo dev` と Hot Reload は、ローカル Host 用の同梱拡張をビルドし、開発専用鍵で署名します。公開鍵は指定した Host の信頼済み鍵一覧に追加し、既存の鍵は保持します。既に稼働中の Host はそのまま再利用するため、同梱拡張の変更は Host の再起動後に読み込まれます。開発時は同じ署名者の同一版も内容が変われば更新し、有効・無効の設定を維持します。Terminal が要求するプロセス権限は拡張の設定から許可します。

Run は Windows の Job Object で、その Run が起動した process をまとめて管理します。Stop は Run が起動した process だけを終了し、他の Run や既存の Host には影響しません。`cargo dev` や製品の通常起動では Desktop を閉じても Local Host は残るため、残した場合はログの `Desktop session:` の名前を使って `powershell -NoProfile -File tools/stop_dev_host.ps1 -Session <session名>` で停止します。

Hot Reload は次を守ります。

- `Run Desktop (Hot Reload)` は `Run Desktop` と同じく `--host` の招待を最大15秒待ち、`target/dev-desktop/state` を共有します。違うのは Desktop を修正版 `dx` でビルドして差し替える点だけです。
- 修正版 `dx`（`target/dx-fixed0710/bin/dx.exe`）が必要です。Dioxus PR #5967 がマージされるまでの暫定です。
- 対象は Windows x64 の Debug のみで、Release には Hot Reload の runtime を含めません。
- 構造体のレイアウト変更、埋め込みアセットの変更、`request_layout` / `prepaint` / `paint` を自前実装した `Element` は反映されません。再起動してください。
- devserver への接続は起動時の1回だけです。切れたら `dx` とアプリを再起動します。
- `dx` の app 出力は worktree で共有するため、同じ worktree で同時に1つだけ起動できます（`target/hot-reload.lock` で排他）。

## Web

通常の初回接続は、Desktop が管理する Local Host を使います。別起動 Host の Web 招待管理は対象外です。

1. `apps/web` で `npm ci` と `npm run build` を実行します。Node.js 24、`wasm32-unknown-unknown`、`wasm-bindgen-cli` 0.2.129 が必要です。
 2. Web ページサーバーを別プロセスで起動します。`Run Web`（`snowfairy-web --listen 127.0.0.1:4747 --dist apps/web/dist`）が既定で `http://127.0.0.1:4747/` を配信します。
 3. `cargo dev` で Desktop と Local Host を起動し、設定の「接続 → Web 接続」を開きます。ページ URL が既定の `http://localhost:4747/` と違う場合は「Web ページの URL」にその URL を入力して保存します。
 4. 設定の「Web 接続」ページで「招待リンクをコピー」を押します。コピーされる接続 URL はページ URL に `#/connect?...` の fragment を付けたものです。
 5. 同じ PC またはページへ到達できる端末のブラウザーで接続 URL を開きます。リンクは5分間有効で一回限りです。
 6. 接続後は `/<host>/<workspace>` を使用し、同じブラウザーでは保存済み credential で再接続します。

ページ配信は `snowfairy-web` が独立したプロセスとして行い、Host や Desktop とは寿命が分かれます。既定のページ URL は `http://localhost:4747/` です。別のポートや別端末で配信している場合は、Desktop の設定でページ URL をその URL へ変えてください。Tailscale ACL と OS ファイアウォールで到達可能な端末を制限してください。端末の失効は Desktop の Web 接続ページから行います。

Tailscale アドレスの `http://` はブラウザー上では secure context ではなく、Clipboard API や WebGPU などが利用できない場合があります。WebGPU が使えない場合は `?backend=webgl` を指定してください（例: `http://<host>/?backend=webgl#/connect?...`）。`#` より後ろに足すと接続情報が壊れるため、必ず `#` の前のクエリ部分へ追加します。通信は Tailscale の経路で保護されますが、Web サーバー自体は TLS を提供しません。localhost はブラウザー上の扱いが異なります。

1. `Run Host` を起動し、コンソールで `pair-user` を実行して token を控えます（1時間・1回限り）。
2. `Run Web` を起動すると、`open http://127.0.0.1:4747/` が標準エラーへ出ます。その URL を開きます。接続先と token は URL に含まれません。
3. ブラウザーの入力欄は招待リンクだけです。`http://127.0.0.1:4747/#/connect?host=<host:port>&token=<token>` の形で、Host の接続先と一回限りの token を 1 つの URL にまとめて貼り付けます。Host URL・Workspace ID・pairing token を個別に入力する欄はありません。Web は URL の接続先へ WebSocket で直接接続し、Workspace は Host が決めます。
4. token は読み取り後に URL から消えます。接続すると `/<host>/<workspace>` のパスで Workspace が開き、credential がブラウザーの `localStorage` に保存されます。次回は一覧から選ぶか、同じ URL を開くだけで接続できます。

`?demo=1` を付けると Host なしのサンプル Workspace で UI だけを確認できます。

Desktop からは設定ナビ末尾の「Web 接続」（`host.web`）で接続先の候補（`host.addresses.list` が返す推奨順）から 1 つ選び、「作成してコピー」で `snowfairy://connect?host=<host:port>&token=<token>&sha256=<指紋>` を取得します。Desktop アプリは URL スキームとして受け取ります。Web クライアントの入力欄も同じリンクを受け取り、`#/connect` の fragment として接続します。発行する URL にページ URL は含めず、Host もページ URL を知りません。接続先の解決は受け取り側が行うため、Host URL の入力は不要です。

### 通信の経路

ブラウザーは Host の WebSocket エンドポイントへ直接接続します。中継プロセスはありません。

- ページ配信は `snowfairy-web`（TCP `4747`）が行います。接続先はページへ配信せず、Desktop が発行する invite v2 の fragment が持ちます。
- 接続は同じ Host の TCP ポートへ直接張ります。QUIC（UDP）と同じポート番号です。Host は TLS 終端を持たず、招待の fragment から組み立てる接続先も `ws://` だけです。`wss://` は前段の reverse proxy で終端する想定ですが、現行の Web クライアントは scheme を選ばないため、使うにはクライアント側の対応が別途必要です。
- 遠隔接続は Tailscale の tailnet 内に限定します。`http://100.x` のページからそのまま `ws://` へ接続できます。証明書の pin は行わないため、secure context も `https` 配信も要りません。

### ポートの決め方

| 用途 | 値 | 理由 |
| --- | --- | --- |
| ページ配信 | `4747` 固定 | `Run Web` は `--listen 127.0.0.1:4747 --dist apps/web/dist` で配信する。ブラウザーはこの URL だけを開く |
| Host（QUIC / WebSocket） | `4787` 固定 | Desktop の保存済み profile と Workspace ID が変わらないようにする。UDP を QUIC、TCP を WebSocket が使う |

外部公開は `--host`（ページ）で行います。

- `snowfairy-web --host` は `0.0.0.0:4747` で待ち受けます。
- WebSocket の接続先は Host の TCP 待受で、ページと同じ端末から到達できる必要があります。

外部公開時は起動ログに接続候補が出ます。

```
open http://127.0.0.1:4747/
hostname http://workstation:4747/
network http://192.168.1.20:4747/
tailscale http://100.64.1.23:4747/
```

loopback で待ち受けているときは `open` の 1 行だけです。`hostname` は OS のホスト名です。Tailscale の MagicDNS 名で開く場合は、その名前を解決できる端末から `http://<name>:4747/` を開いてください。

`4787` が他の用途で埋まっているときは `Run Host` の `--listen` を変えてください。その場合、Desktop は招待を作り直せば接続できます。

`Run Web` はページ配信だけを行う構成で、事前に `npm run build` が必要です。製品の招待発行には `cargo dev` の Local Host を使用してください。

## Web の UI を確認する

変更のたびに Web を再ビルドするときは、`Run Web` の代わりに `cargo run -p host-web -- --dev --dist apps/web/dist` で起動します（`--dev` は起動時にも `npm run build` を実行します）。Host に接続する場合は `npm run build` を実行し、`snowfairy-web` を別プロセスで起動してから、Desktop の設定でページ URL を確認して招待リンクをコピーします。

- 反映は再読み込みで行います。Desktop の Hot Reload のように State を保ったまま差し替えるものではありません。
- 初回と依存 crate を変えたときは数十秒かかります。2回目以降は cargo の増分ビルドで数秒です。
- 250ms 以内の連続保存は1回にまとまり、ビルド中に保存した分は終わってから1回だけ追加で走ります。ビルドは常に1本です。
- 失敗すると `snowfairy-web` のコンソールに `web: build failed` と出力の末尾20行が出て、古い `dist` を配り続けます。画面は壊れず、修正して保存すれば再試行します。
- 監視するのは `client/ui`・`client/state`・`protocol`・`external-extensions/git-contract`・`external-extensions/git-ui`・`external-extensions/git-state` の `.rs` と `apps/web` のページ一式です。`vendor/`（patched GPUI）や `apps/web/src/generated` 配下は監視しません。必要なら `npm run wasm` を手で実行してください。
- 再ビルドは開発サーバーだけの機能です。`npm run build` と CI は起動時に1回だけ生成します。

## Windows でのプロセス表示

Task Manager などの表示名には exe に埋め込んだ Windows リソース（`FileDescription`）が使われる。

| 表示する exe | 表示名 |
| --- | --- |
| `snowfairy.exe` | `Snowfairy` |
| `snowfairy-host.exe` | `Snowfairy Host` |
| `snowfairy-launcher.exe` | `Snowfairy Launcher` |

埋め込む経路は2つある。

| ビルド | 設定場所 |
| --- | --- |
| dx（Hot Reload） | `apps/desktop/Dioxus.toml` |
| cargo（`Run Desktop`、Host、`snowfairy-web`） | `protocol/types` の定義を各 crate の `build.rs` が読む |

表示名・実行ファイル名の定義元は `protocol/types` である（[アプリの同一性と名称定義](specs/app-identity.md)）。dx は自前でリソースをリンクするため、`build.rs` は `DX_RUSTC` があるときは何もしない。アイコンは `apps/desktop/Dioxus.toml` と同じ crate の `build.rs` の両方で指定する。dx は `apps/desktop/Dioxus.toml` から独立して表示名を埋め込むため、`cargo test -p protocol-types` が `apps/desktop/Dioxus.toml` と Desktop の表示名の一致を検査する。Host の表示名は静的で、インスタンスごとの名前は Task Manager では表現できない。

## 検証

| 対象 | コマンド |
| --- | --- |
| Desktop | `python tools/check.py desktop` |
| Host | `python tools/check.py host` |
| 全体とアーキテクチャ | `python tools/check.py repository architecture` |
| Web のビルド | `cd apps\web; npm run build` |
| Host と Web の結合 | `cargo build -p host-app -p snowfairy-web` → `cargo test -p host-app --test quic` |
| launcher と Hot Reload | `python -m unittest discover -s tools -p test_dev_session.py` |
| 更新 launcher の適用と起動 | `cargo test -p app-launcher` |
| アプリ側の更新（download・検証・staging・同意） | `cargo test -p app-desktop` |
