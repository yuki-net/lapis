# Web Client

Desktop と同じ Rust/GPUI の UI を WebAssembly でブラウザーに表示します。ページの HTML は GPUI を起動するための最小限のシェルだけです。

`apps/web-wasm` が GPUI の Wasm エントリ（Host 接続とページ起動）を持ち、`client/ui`（`client-ui`）は Desktop と共通の UI を提供します。このディレクトリはその Wasm を読み込んで配信します。Host へ接続した場合は、ファイルの読み込み・編集・保存を Host 経由で行います。

## Host へ接続する

接続状態は URL ではなくブラウザーの保存領域（`localStorage` / `sessionStorage`）に置きます。URL は開いている状態だけを表します。

- `/` は保存済みの Host / Workspace 一覧です。初回は Desktop で発行した招待リンクを開くか、画面に貼り付けます。
- `/<host>/<workspace>` はその Workspace を開いた状態です。パスのセグメントは表示用ラベルで、接続先と Workspace ID は保存済みの対応表から引きます。
- 接続・認証の情報は「開いたページ URL」ではなく **`host_id` 単位**で `localStorage`（`snowfairy.registry.v2`）に保存します。同じ `host_id` へ別アドレス（LAN・Tailscale・ドメイン）で接続したら、その 1 件の接続先と端末トークンを更新します。端末トークンは端末 ID に結び付くため、端末 ID も Host ごとに持ちます。
- 一覧の「このブラウザーから接続情報を削除」はローカルの端末トークンと対応表を消します。Host 側の端末失効は Desktop の設定で行います。
- Workspace の切替はアプリ内の Workspace メニューから行います。同じ接続のまま `workspace.close` → `workspace.connect` を実行し、ページ遷移・再接続はしません。URL も `history.replaceState` で `/<host>/<workspace>` に追従します。`workspace.switch` がない接続では切替メニューを表示しません。
- ページの生存中は Workspace ごとの表示状態を保持します。一度開いた Workspace に戻ると、保持した状態を復元してから `snapshot.resync` と Workbench の再取得で差分を反映します。保持は接続中の Workspace 一覧数を上限とし、超えた分は古いものから破棄して次回は snapshot から復帰します。`localStorage` へは保存しません。
- 招待リンクは `#/connect?host=<host:port>&token=<token>` の形式です。ホストは `ws://<host:port>/snowfairy` へ WebSocket で直接接続し、Workspace は Host が決定します。token は fragment のみに置き、読み取り後にアドレスから消します。接続先は `host_id` 単位で `localStorage` へ保存し、再読み込み後の再接続に使います。
- Host / Workspace の改名時にできる旧ラベル（alias）は `localStorage` 内の registry に保存しますが、解決に使うのは **7 日間**だけです。期限を過ぎた alias は読み込み時に破棄し、古いラベルから別物の接続先へ誤って開かないようにします。

## Host の表示と切替（Web 専用）

ヘッダー中央の Workspace 名・ブランチ表示とは別に、右上の検索アイコンの左へ Host 名（`host_name`）を出す。表示と操作は `apps/web/src/host-switcher.ts`、保存は `apps/web/src/hosts.ts` が持つ。

- ボタンには接続中の `host_name` を出す。値は Host のネゴシエーション応答（`auth.required` / `auth.accepted`）から受け取り、`host_id` は内部識別子としてだけ使う。
- パネルには接続済み Host の一覧と新規接続の導線を出す。行を選ぶとその Host のページへ移動し、保存済みの端末トークンで再接続する。端末トークンを持たない OIDC の Host は `sessionStorage` の ID Token で再接続し、どちらも無ければログインを求める。
- 新規接続は「招待リンク」と「接続先・招待トークンの手入力」の 2 経路。手入力は `#/connect?host=<host:port>&token=<token>` を組み立てて同じ接続処理へ渡す。
- 接続先の異なる Host へはページを読み直して接続する。GPUI の接続はページの寿命と一体のため、Host の切替は Workspace 切替と違ってアプリ内では行わない。

Host なしのデモ:

```text
http://127.0.0.1:4747/?demo=1
```

接続は Desktop が発行した招待リンクだけで行います。初回は招待の pairing token で credential を取得し、以後は `localStorage` に保存した credential で再接続します。

旧形式の `?url=` / `?workspace=` / `?token=` や、`#/invite?token=...` の fragment は接続に使いません。Desktop から新しい招待を発行してください。

起動手順・ポート・ログインの詳細は [開発時の起動](../../docs/dev.md) を参照してください。

- 接続すると Workspace のファイルツリーを Host から取得し、`README.md`（無ければ最初のファイル）を開きます。
- 編集はローカルへ即時反映し、Host へ非同期で送ります。保存は Host の `document.save` を使います。
- `?demo=1` を明示した場合だけ、メモリー上のサンプル Workspace で起動します（再読み込みで初期化）。

## Workspace の view state 共有

同じ Workspace を開いている別 Client と、開いているタブの構成とアクティブ文書を共有します。契約の正本は [Workspace の view state 共有](../../docs/specs/remote.md#workspace-の-view-state-共有) です。

- Workspace へ接続すると `workspace.view.subscribe` で購読し、snapshot をタブ構成へ適用します。以後の `workspace.view_changed` は delta として適用します。
- 自分のタブ開閉とアクティブ文書の変更は 150ms の debounce で `workspace.view.update` を送ります。直前の snapshot で適用したタブ構成と同じなら送りません。revision / sequence により、自分の更新が event として戻っても再適用・再送しません。`view` が `null` の event は無視します。
- タブをバックグラウンドから戻したときと再接続時は、snapshot を取り直して再同期します。切断中は古い共有状態であることをステータスバーに表示します。
- Workspace を閉じたときとページ終了時は `workspace.view.unsubscribe` を送り、以後の delta を受け取りません。
- 共有するのはタブ構成と文書の更新状況だけで、パネル寸法・カーソル位置・スクロールは送らず、適用もしません。未保存の文書は共有側で閉じられていてもタブとして残します。
- 既存の Workbench 同期の挙動は変わりません。

## Workbench の同期

Workbench（タブ構成・パネルの開閉と配置）は Host を正本とし、他の Client と live に共有します。

- `workbench.changed` を受けると Host から正本を取り直し、確定した revision と view を UI へ適用します。適用した値は送信済みとして記録し、そのまま送り返しません。
- Web のパネル操作・タブ変更も Host へ通知し、Desktop を含む同じ Workspace の Client へ反映します。
- 文書保存は Host で確定済みの Workbench 構造をそのまま使い、共有する文書状態だけを更新します。Web の古いレイアウトで Desktop の新しいレイアウトを巻き戻しません。Workbench がまだ確定していない場合は、文書保存から Workbench を作りません。

## 現状の制限

- Host 接続時、起動時に開くのは1ファイルだけです。他のファイルは開いた直後は空で、Host からの読み込みが終わると次の再取得で表示されます。
- Workbench は Host へ保存し、接続時に開いていた文書・未保存下書き・パネル配置を復元します。
- Terminal は Host へ接続して開始・入力・リサイズ・終了・出力の受信まで行います。ページ再読み込み後は Host の snapshot から既存 Terminal を再発見できます。
- Git は Desktop と同じ Git 拡張（`snowfairy.git`）へ `host.extensions.dispatch` で接続します。ステータス・差分・ブランチ・履歴・Stash の表示は、拡張の `extension.event` で先読みした cache から返します。
- Git の変更操作（Stage、Commit、Branch 切替、Worktree 作成など）は同期 port に結果を載せられないため、Web ではまだ提供しません。UI には `GitErrorKind::Unavailable` の明示的なエラーを返します。
- Search は Host の `workspace.search` へ接続します。検索結果は Workspace 相対 path で返り、既存の検索パネルへ表示します。Host は走査を runtime worker の外で実行し、Session の切断時は検索をキャンセルします。検索語の変更によるキャンセルは Client 側で結果を破棄します。
- Host のイベント購読は Terminal・Document・Workspace view state・Git 拡張です。他の Client の文書変更は、イベントと操作時の再取得で反映されます。
- Git を表示するには、pairing 済み credential が `workspace.git.read` を持ち、Host 側で Git 拡張の `workspace.git.read` が承認されている必要があります。以前の credential は capability が足りないため、招待を発行し直してください。

## フォント

Web の GPUI は空の fontdb から起動し、ブラウザーや OS のフォントを引けません。使えるのは `client/ui` と `client/ui-kit` が同梱して読み込むフォントだけです。

- UI テキストは `client/ui/assets/IBMPlexSans-*.ttf`。
- Terminal は罫線・ブロック要素・点字を等幅で描く必要があるため、`client/ui-kit/assets/CascadiaMono-*.ttf` を同梱し、`client/ui-kit/src/bundled_font.rs` で読み込みます。Desktop (Windows) の既定と同じ family です。

ブラウザーや OS のフォントに頼る chain は Web では成立しません。`monospace` のような総称名は解決できず、読み込んだ UI フォントへ落ちて等幅でなくなり、罫線・ブロック要素が豆腐 (□) になります。そのため Web の Terminal の family は同梱フォントへ固定します。同梱フォントが family 名・グリフ被覆・等幅性を満たすことは `client/ui-kit` のテストで検証します。

## 開発

```powershell
cd apps/web
npm ci
```

`npm run build` で `apps/web/dist` を作成してから、`snowfairy-web` を別プロセスで起動してページを配信します（`Run Web`）。Desktop の Web 接続設定ではページ URL を確認・編集し、招待リンクをコピーします。Host に接続しないデモの確認は `Run Web` に `?demo=1` を付けて開きます。起動手順は [開発時の起動](../../docs/dev.md) を参照してください。

`npm run build` は Wasm を生成し、`dist` に HTML・JS・CSS・Wasm を揃えます。Node.js 24（`tsc` 用）と `wasm-bindgen-cli` 0.2.129 が必要です。型チェックだけを行う場合は `npm run typecheck` を使います。

`snowfairy-web --dev` の監視と再読み込みは、Host に接続しないデモ用です。配信中の Web に変更を反映するには `npm run build` を再実行し、ブラウザーを再読み込みします。

WebGPU が使えない環境では `?backend=webgl` を付けてください。

## Tailscaleで開く

`snowfairy-web --host` で `0.0.0.0:4747` に待ち受け、Tailscale のアドレス（例: `http://100.64.1.23:4747/`）をページ URL として Desktop の設定に保存します。コピーした招待リンクを別端末で開きます。Tailscale ACL で到達できる端末を制限してください。

## 結合検証

ブラウザーは WebSocket で Host へ直接接続します。Host 側の受け入れとセッション処理は `host/remote` のテスト、別プロセスのページからの招待接続は `host/app/tests/managed_web_auth.rs` の ignored test（`SNOWFAIRY_TEST_WEB_EXECUTABLE`・`SNOWFAIRY_TEST_WEB_DIST` にビルド済み `snowfairy-web` と `dist`、`SNOWFAIRY_TEST_CHROME` に Chrome を指定）で検証します。ブラウザーからの手動確認手順は [開発時の起動](../../docs/dev.md) を参照してください。
