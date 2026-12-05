# Remote — internal constraints and design notes

この文書はRemoteとLocal QUIC接続の信頼境界・接続寿命を定義します。操作手順は `host/README.md`、実行時挙動と検証はコード・テストを正本とします。

## 信頼境界

- LAN内の接続元であっても信用しません。Remoteは利用者が明示的に有効化する設計とします。
- 認証前にWorkspace等の情報を返さず、認証後も操作ごとのcapabilityを実行側が確認します。
- Client由来のpathをそのままOSへ渡さず、Workspaceと検証済みの相対pathから解決し、親参照・symlink等による範囲外アクセスを拒否します。
- OSのpathを相対pathへ変換するときは、表現できない名前を別の文字や区切りに置き換えずエラーとします。
- Local所有者だけが持つ `host.manage` は、フォルダの登録とWorkspace間のDocument移動を許可します。登録時のみ利用者が指定した絶対pathを渡し、Hostが実在・正規化を検証します。通常のresource操作は相対pathとIDを使い、Remote招待にはこの管理権限を付与しません。所有者も各sessionの通常操作は接続Workspaceに限定します。
- Host所有者が明示的に発行したユーザー用招待には `workspace.switch` と `workspace.register` を付与でき、登録済みWorkspaceの一覧・切替と新しいフォルダの登録を許可します。これらはWorkspace間の文書移動やHost内部path取得を許可せず、通常のWorkspace限定招待には付与しません。`workspace.switch` を持つcredentialは特定Workspaceに固定せず、接続ごとに一つを選びます。通常のWorkspace限定credentialはpairing先へ固定します。
- Document・Terminalなどのresource identityをWorkspaceとsessionのattachmentへ関連付けます。同じWorkspaceを許可されたClientはsnapshotから再アタッチできます。別Workspaceや未認証sessionからの利用は拒否します。
- 認証情報、ファイル内容、Terminalの入出力を不用意にログへ記録しません。

## Server側で実装済みの制御

- `connection.rs`・`quic.rs`・`websocket.rs` と `tls.rs`: Remoteが有効化されていなければlistenしません。QUICはTLS 1.3のみを許可し、0-RTT は使いません（client-core の QUIC 接続は `enable_early_data = false`）。WebSocket は Host の TCP 待受で平文のため TLS を使いません。認証・認可・イベント配信は transport に関係なく同じ `connection.rs` の Session 処理を使用します。
- `auth.rs`: Pairing Tokenには有効期限があり、照合時に取り除くことで再使用を防ぎます。Remote credentialはClient・許可capability・期限に結び付き、失効させると関連sessionも無効になります。`workspace.switch` を持たないcredentialはWorkspaceにも固定し、`workspace.switch` を持つcredentialは接続ごとにWorkspaceを選べます。Client bindingは維持します。Workspaceを指定しなかった場合は固定先、無ければHostが解決するprimary Workspaceを使います。未登録のWorkspace、固定先との不一致、期限切れ、別Hostのcredentialは区別したerror codeで拒否します。
- `auth.rs`: 認証済みsessionの有効性と、requestが要求するWorkspace・capabilityを検証します。
  `workspace.connect` だけは `workspace.switch` を持つ Session に限り接続中と別の Workspace を
  指定できます。切替が成功した時点で Session の接続先を移し、以後の要求は移った先で認可します。
  `workspace.close` は attachment と購読だけを解除し、Session は維持します。
- 購読イベントを送る前にもsessionの失効・期限を確認します。失効したClientへ新しいDocumentやTerminalの内容を配信しません。
- 購読イベントでも、内容の読取りにcapabilityを要するものは権限のないsessionへ渡しません。配信自体を止めるとevent連番が欠落してClientが切断するため、同じ連番のまま内容だけを伏せた通知にします。

## QUICのwireと接続寿命

- ALPNは `snowfairy.v0`。Desktop は1接続につき bidi stream を2本開き、1本目を制御、2本目をイベント用とする。各方向で4 byte big-endianのpayload長に続けてUTF-8 JSONの `ClientMessage` / `ServerMessage` を送ります。要求・応答・認証・close は制御 stream、購読イベントはイベント stream へ送ります。イベント stream の中では順序が保たれますが、制御 stream の応答とイベント stream の event の間には順序がありません。そのため Client は event の `workspace_id` を接続中の Workspace と照合し、一致しない event は連番の基準を動かさず捨てます。サーバーはイベント stream の送信を専用 task と上限付き queue に分離し、遅い Client が制御通信を詰まらせないようにします。queue が詰まった接続は閉じ、snapshot 復帰へ委ねます。`EventBody::is_high_frequency()` は Terminal 出力など高頻度のイベントを識別する契約です。受信 frame の上限は Host の `max_message_size` と揃えます（1 frame あたり 1 MiB ではない）。
- stream 本数は wire の互換性要件です。2 本目を開かない peer（多重 stream 以前の Desktop）とは接続を確立できません。Host は setup の timeout で接続を閉じますが、認証材料を受け取っていないため認証失敗としては数えません。この版の Host と Desktop は同時に更新する前提です。
- WebSocket（ブラウザー）は単一の TCP 接続へ両方を流します。サーバーは制御（要求応答）とイベントを別の queue に分け、制御を先に書きます。大きな frame は 16 KiB の WebSocket メッセージへ分割し、区切りごとに制御 queue を先に掃くため、イベントが多くても応答が待たされません。分割した断片と制御 frame を取り違えないよう、Host から送るメッセージは先頭 1 byte の kind（`0` = 完全な frame、`1` = 分割中の frame の続き）で区別します。イベントの queue 上限を超えた接続は閉じ、snapshot 復帰へ委ねます。送信 task は Session の終了で abort し、close の書き込みだけは完了を待ってから打ち切ります。
- 長さを検証してからpayloadを読み、受信の途中でイベント配信へ切り替わってもcodecに部分frameを保持します。message上限・認証timeout・idle timeout・送信timeoutと、endpointあたり128接続の上限を設けます。
- Clientは利用者が信頼して渡した公開証明書とServer名を検証し、不一致を拒否します。証明書検証の省略や0-RTTでの認証・更新は行いません。
- 接続開始時のネゴシエーションは `hello` → `auth.required` → `auth` → `auth.accepted` の 1 本の枠だけで進めます。認証方式を増やすときは `AuthMethod` と `AuthProof` の variant を足し、Session・要求・イベントの本体は方式を判別しません。OIDC の削除も variant の削除だけで済みます。
  - `auth.required` は Host が受け付ける方式（`pairing_token` = 初回ペアリング招待トークン、`device_token` = 登録済み端末トークン、`oidc`）と、`host_id`（内部識別子）・`host_name`（表示用）を返します。
  - `auth` は `hello`・`workspace_id`・`host_id` と、方式ごとの材料 `auth.method` / `auth.proof` を運びます。
  - `auth.accepted` は認証済み `hello` を返し、ペアリングで新しい端末トークンを発行した場合だけ `credential` を含めます。
- 切断時は認証sessionとattachmentのみを解除します。RuntimeのDocument・PTYはHostが所有し、再認証とWorkspace接続後にsnapshotから復元します。送信失敗後のstreamは再利用しません。
- ウィンドウの生存・アクティブ判定は Client の UI が所有し、Host へ送りません。Host は接続（Session）の生存だけを見て、切断時に attachment と owner を解放します。同じ接続を共有する複数ウィンドウは同じ購読へ一斉配信を受け、再接続後の `snapshot.required` でまとめて復帰します。
- Hostの秘密鍵と証明書は、`--state-directory` 指定時に `<state>/identity` へOSのユーザー保護で保存し、再起動後も同じ身元で待ち受けます。state directory未指定ではメモリ内に限ります。credential検証情報は state directory 指定時に保存し、再起動を跨ぐ実行資源の復元は実装していません。保存済みの同一性を読めない場合は作り直し、その場合だけ証明書が変わるため再接続にはペアリングを要します。
- Hostは任意で、待受開始後に招待ファイル（接続先・server_name・表示用の`host_name`・Workspace ID・公開証明書DERに加えて1回限りのtoken）を書き出せます。`host_name` は `SNOWFAIRY_HOST_NAME` があればその値、無ければOSのホスト名です。tokenを含む機密として扱い、他の利用者が読めない場所へだけ置きます。Desktop へ渡す場合は接続先・server_name・公開証明書DERを含めます。招待リンクは `snowfairy://connect?host=…&token=…&sha256=…` の 1 本だけを発行します。Desktop アプリは scheme として、Web クライアントは同じ query をページの `#/connect` fragment として受け、page URL は発行側も Host も持ちません。接続先は `host.addresses.list` が返す候補（先頭が推奨、bind アドレスは含めない）から発行時に 1 つ選びます。`0.0.0.0` / `::` で待ち受けた場合は `--advertise` または NIC の非 loopback アドレスを候補にし、bind アドレスを広告しません。認証済みの Local 接続への `host.invite` 応答は `server_name`・`host_name`・証明書の sha256 指紋・Workspace ID・token・期限を返し、封筒の組み立ては Client が行います。
Desktopは招待ファイルから証明書と一回限りのtokenを取り込み、以後は証明書とcredentialを保存したprofileを使います。Windowsではユーザー単位DPAPI、Unixの開発・CIではprivate directory/fileで保護します。Local所有者情報は親子の匿名pipeだけで受け渡し、引数やログへ秘密を出しません。Local所有者の鍵はOSユーザーとHostの寿命に紐付き、Remote credentialとは期限を分けます。

管理Local Hostは、起動した子プロセスのPIDとの一致と、Host自身が終了まで保持する`local-v1.lease`の排他ロックで起動と寿命を確認します。OSのprocess開始情報は取得できる場合のみ記録します。OSがロックを解放していれば、古いPIDの再利用先へアクセスできなくても起動し直せます。ロックが保持されている間は通信失敗だけで置換しません。ロック情報のない旧Local記録はPIDと開始情報で確認し、同一性を証明できない場合は誤置換を避けて明示的な再起動を案内します。

### WebSocket（ブラウザーからの直接接続）

Web のブラウザーは Host の WebSocket（`ws://<host>:<port>/snowfairy`）へ直接接続します。中継プロセスはありません。認証・request/response・event 連番の契約は QUIC と共通で、`host/remote/src/connection.rs` の同じ Session 処理へ合流します。

- 1 WebSocket 接続 = 1 認証済み Session（Desktop の 1 QUIC 接続と同じ扱い）。各フレームの payload は QUIC と同じ「4 byte big-endian 長 + UTF-8 JSON」です。Host から Client へは、メッセージの先頭 1 byte の kind（`0` = 完全な frame、`1` = 分割中の frame の続き、`protocol_wire::WEB_SOCKET_KIND_*`）の後に payload を置きます。16 KiB を超える frame は kind `1` のメッセージへ分割し、制御応答は分割の途中でも kind `0` の独立したメッセージとして挟まります。Client は kind `1` を長さの分だけ連結し、完成ごとに 1 frame として扱います（`client/core/src/browser.rs`）。Client から Host へは分割せず、kind を付けません。空フレーム・サイズ超過・不正 JSON は 1 つの `PROTOCOL_ERROR` → 接続 close です。受信メッセージの kind が不明、または分割中に kind `0` が来た場合は wire の破損として同じ扱いにします。
- ポートは QUIC と同じ番号を TCP で待ち受けます（UDP が QUIC、TCP が WebSocket）。招待の `host:port` は 1 つで足ります。port 0 を指定した場合、QUIC が選んだ UDP の番号をそのまま使うと TCP 側が埋まっていることがあるため、TCP を待ち受けられなければ QUIC ごと捨てて選び直します（`host/remote/src/servers.rs`）。
- Host は `wss://` の TLS 終端を持ちません。招待の fragment から組み立てる接続先も `ws://` だけで、`wss://` は前段の reverse proxy で終端する想定です。現行の Web クライアントは scheme を選ばないため、使うにはクライアント側の対応が別途必要です。ブラウザーは証明書を pin しないため、`serverCertificateHashes` の制約（ECDSA P-256・有効期間 14 日以内・secure context）は適用されません。`http://100.x…` のページからも `ws://` へ接続できます。
- Host の証明書は Desktop の QUIC 用にだけ存在し、有効期間は実質無期限（10 年）です。期限に合わせた作り直しはせず、保存済みの同一性を読めない場合だけ作り直します。
- NAT 越えは行いません。同一端末は loopback で直結し、遠隔は Tailscale 経由で直結します。P2P UDP ホールパンチングとリレーフォールバックはスコープ外です。
- ページ配信（`snowfairy-web`）は接続先を配信せず、invite v2 の fragment（上の招待 URL）が WebSocket の接続先と token を持ちます。

## Clientの回復

- `client/core/src/connection/` は機能workerから呼び出し、再接続では保存済みの証明書・credentialを検証し、Workspace接続とsnapshot取得でattachmentを復元します。送信済み更新要求は自動再送しません。期限を過ぎた待機要求は実行しません。切断を検知したら指数backoff（1〜30秒）で自動再接続し、復帰後は同じ接続の全購読へ `snapshot.required`（`Reconnect`）を配って各ウィンドウへ一括復帰を促します。認証拒否は自動再接続せず購読を切断します。
- Workspace を指定していない profile は、認証で Workspace を要求せず、Host が返す Workspace へ接続します。Host が返さない場合は resolver の primary Workspace、最後に `workspace.list` の先頭を使います。
- Host は認証応答で永続化した `host_id` と表示用の `host_name` を返せます。Web / Desktop は保存済み credential の `host_id` と照合し、別 Host への誤接続を区別したエラーにします。
- Web は接続情報を「開いたページ URL」ではなく `host_id` 単位で保存します。同じ `host_id` へ別アドレス（LAN・Tailscale・ドメイン）で接続したら、その 1 件の接続先・端末トークンを更新します。端末トークンは端末 ID に結び付くため、端末 ID も Host ごとに保持し、Host を切り替えても別 Host の端末 ID を使いません。
- Web と Desktop は接続後に Workspace 名を表示します。接続中 Workspace の名前と root ディレクトリ名は `workspace.connect` 応答の identity を正本とし、表示名の解決に `workspace.list` は使いません。`workspace.list` の用途は切替 UI の候補と、profile の Workspace が未解決のときの選択 fallback だけです。Web は `workspace.switch` が付与されていればアプリ内の Workspace メニューから切り替えられます。切替は同じ接続のまま `workspace.close` で attachment を解除してから `workspace.connect` を送り、ページ遷移・再接続はしません。Workspace ごとに credential を複製しません。Web の state 層は、ページの生存中だけ Workspace ごとのクライアント複製を保持します。保持は接続中の Workspace 一覧数を上限とし、超えた分は古いものから破棄して次回は snapshot から復帰します。戻った Workspace は保持した複製を復元した後、`snapshot.resync`（Reconnect）と `workbench.get` で差分を再同期します。再同期に失敗した複製は設置せず保持へ戻し、切替先を閉じて元の Workspace へ接続し直します。保持の永続化はしません。
- Desktop は `workspace.connect` の identity を取得できなかった場合、root のディレクトリ名から表示名を推測しません。Remote の root は Host の実ディレクトリではなく profile の label から構成する仮想パスであり、推測した名前は接続先と一致しないためです。既に分かっている名前は保持し、無ければ Workspace ID だけを表示します。
- イベント購読のqueue上限を超えた場合は購読を切断し、snapshotから回復します。

認証拒否、protocol不一致、証明書不一致を単なる一時切断として自動的に信頼し直しません。

## 未実装事項

- QR・手動codeによるPairing招待の配布。
- Server秘密鍵・証明書のローテーションと失効手順。保存と再利用は `--state-directory` 指定時に実装済みです。

## 状態と回復

- 接続が失われても、実行Host上のTerminalやAgentが終了したとは推測しません。
- 再接続では権限と実行状態を再確認し、古いClient cacheを最新のsnapshotに整合させます。
- Documentの変更・保存はrevision等を使って競合を検出し、古い内容で黙って上書きしません。未送信の編集とHostの変更が競合した場合は、Hostの本文でローカル編集を置き換えず、外部変更として記録して復旧できる状態を保ちます。
- Terminal は Host の汎用 PTY から出力 byte 列を受け取り、Host が画面モデルへ反映して snapshot と差分を `terminal.output` として配信します。Client は差分の連続性を確認し、欠落していれば `terminal.attach` の snapshot で置き換えます。端末問い合わせへの応答は Host の描画モデルが扱います。
- Messageサイズ、request数、session数、timeoutなど、必要な資源上限を設けます。

## 最低限の確認項目

未認証・権限不足・Workspace外path・失効済credentialを拒否できるか、stale revisionを検出できるか、切断中の実行状態を誤認しないか、再接続時にcacheを更新できるかを検証します。実行可能な検証手段の正本はテストコードとCIです。

## イベント駆動の同期

Client は定期ポーリングで状態を取りに行かず、Host のイベントを契機に更新する。

- Workbench は `workbench.changed`、Document は `document.*` を購読する。Terminal は `terminal.output` を購読する。
- 外部ファイル変更は Host の Workspace 監視から `files.changed` として publish する。変化の通知だけを運び、状態の正本は snapshot とする。Task の `task.changed` と `workspace.execute` の Task 操作（`tasks` / `start_task` / `control_task`）・`workspace.tasks.*` capability は #443 part 2 と #444 で Host / Client の両側から削除済み（再設計待ち）。
- 購読は `DocumentConnection::subscribe` のように Adapter が通知 channel を返す。購読できない接続では初回取得だけを行う。
- 通知の欠落・購読の切断時は Snapshot と revision で再同期し、購読を張り直す。再接続待ちの短い backoff はタイマーで持ってよいが、通常時の定期 refresh は行わない。
- Workbench の表示変更はローカル保存の debounce を待たずに Host へ通知し、同じ Workspace の購読者へ反映する。ディスク保存は従来どおり debounce し、反映と永続化を分離する。
- Web は `workbench.changed` を受けると Host から正本を取り直し、適用が確定した revision と view だけを UI の共有スロットへ公開してレイアウトへ反映する。適用した値は送信済みとして記録し、そのまま送り返さない。
- Web の文書保存は Host で確定済みの Workbench 構造（layout / パネル表示 / workbench）を使い、共有する文書状態だけを現在値に差し替える。確定値が無い場合は文書保存から Workbench を作らない。パネル操作などの明示的な表示変更だけが新しい構造を送り、確定値と同一なら送らない。
- 未確定の操作（編集中・送信中）がある間は取得結果を保留し、完了時に 1 回だけ反映する。未保存の編集を通知で上書きしない。

## Workbench のタブ参照

Workbench に保存するタブは `TabRef` で参照先だけを保持する。Document は `DocumentId`、
Terminal は Host の `TerminalId`、その他の View は `ViewInstanceId` を識別子とする。
復元した Client は参照先の Resource に再アタッチし、Terminal では新しい profile を開始しない。
保存済みの旧形式（文字列の View ID）は読み込み時に `TabRef` へ変換する。

## Workspace の view state 共有

Workspace を開いている Client 間で、開いているタブと選択中の Document を自動共有する。
真実は Host が Workspace 単位で保持し、Client は参加時の snapshot を取り、以後の変更を
delta として受け取る。Desktop と Web の両方が購読する。

- `workspace.view.subscribe` は共有へ参加し、`WorkspaceViewSnapshot`（`revision` と
  `Option<WorkspaceView>`）を返す。まだ誰も共有していない Workspace は `view` が `null`。
- `workspace.view.update` は `WorkspaceView` 全体を送り、Host は同時更新を直列化して
  受理した `revision` を返す。マージはせず、最後に受理した値がそのまま正本になる
  (last-writer-wins)。`expected_revision` による競合検出はしない。
- Host は受理した値を `workspace.view_changed`（`revision` と `view`）として配る。
  これは差分計算の結果ではなく置き換えるべき最新値であり、Client は丸ごと適用する。
- `workspace.view.unsubscribe` は共有から抜ける。Workspace を閉じた Session は
  `workspace.close` で attachment と購読を解除し、以後の delta を受け取らない。
  `workspace.close` は Session を終了させない。同じ接続のまま `workspace.connect` で
  再接続・切替できる。Session の終了は接続断と失効だけが行う。
- 共有に参加している Session が無い間は `workspace.view_changed` を publish しない。
  誰も見ていない更新で workspace の event 連番を消費しないため。
- Host は Workspace を閉じても最後に受理した view state を保持し、次に参加した Client へ
  snapshot として返す。永続化はせず、Host の終了で失う。
- `WorkspaceView` は `client/state` の `WorkspaceViewState` のうち、Client 固有の
  `root`（絶対 path）と未保存内容（`draft_content`）を除いた形。Document の内容は
  保存済みのものだけを既存の Workbench 同期・Document API 経由で共有し、未保存 buffer の
  リアルタイム共有はこの契約に含めない。
- 各文書の ID は `WorkspaceDocumentView.document_id`、選択中の Document の ID は
  `WorkspaceView.active_document_id`。どちらも domain の `editor_core::DocumentId` で、
  wire の `client_api::DocumentId` とは別型。変換は `From` / `TryFrom` を使う。
- Document ID は Client の複製キーである場合がある（Web の `web-N` は Host の ID と
  一致しない）。ID を共有できない Client は `document_id` と `active_document_id` を
  `null` にし、Workspace 相対 path だけでタブ構成とアクティブ文書を伝える。適用側は
  ID が無ければ path で文書を解決する。
- 購読は Session 単位で受けるが、event は同じ Workspace に接続している全 Session へ
  同じ連番で配る。`client/core` は event 連番の欠落を切断として扱うため、
  Session ごとに配信自体を絞ると未購読 Session がずれを検出して切断される。
- 内容は読取り権限で絞る。`workspace.sync` を持たない Session へは `view` を `null` に
  した `workspace.view_changed` を届け、文書 path とカーソル位置を渡さない。絞り込みは
  Remote の配信境界（`host/remote/src/backend_handler.rs` の event sink）で
  行い、Runtime は全 Session へ同じ event を配る。Client は自ら購読していない間と
  `view` が `null` の `workspace.view_changed` を適用しない。
- パネル構成と開いているタブ一覧は既存の Workbench 同期 (`ConversationViewState.layout`)
  が共有しており、この契約はそれを置き換えない。共有するのは構造（タブ、Panel の開閉と
  並び）だけで、Zone の比率や Panel の配列比率といった寸法は受信側が自分の値を保つ。
  `for_shared_workbench` がアクティブタブを共有から外す挙動も変えない。Client 統合では
  両者を合成して表示する。
- Desktop は Workspace を開いた時点で購読し、snapshot を `WorkspaceViewState` に適用して
  以後の delta も反映する。Workspace を閉じたときと終了時に購読を解除する。
- Desktop が共有へ送るのは開いているタブの並びとアクティブ文書だけで、カーソル位置・
  選択・スクロールとパネル寸法は送らない。送信は 150ms の debounce を挟み、直前に
  適用したタブ構成と同じ間は再送しない。
- Desktop はウィンドウが再びアクティブになったとき（スリープ復帰やバックグラウンド復帰）
  に snapshot を取り直して再同期する。受信の異常や event の欠落時も snapshot へ戻る。
- Web は Workspace へ接続した時点で購読し、snapshot と delta をタブ構成へ適用する。
  送信は Desktop と同じく 150ms の debounce と直前のタブ構成との比較で抑える。
  自分の更新は次の 2 段階で識別し、再適用しない。応答を受け取る前は、送信時に
  `begin_local` で記録した値と event の `view` を照合する（Host が応答より先に
  echo を配るため）。応答後は受理済みの `revision` で抑える。応答待ちが重なっても
  取り違えないよう、記録は送信順に消費する。`view` が `null` の event は無視する。
- Web はページがアクティブな間だけ live とする。タブのバックグラウンド復帰と再接続時は
  snapshot で再同期し、切断中は最後に受信した値のまま古い可能性を表示する。ページ終了時と
  Workspace を閉じたときは `workspace.view.unsubscribe` を送る。
- Web の `WorkspaceView` は Client 固有の `root` を持たないため、仮想 root からの相対 path
  で送受信する。文書の内容は `document.save` の後に Host の正本を取り直して追従する。
- 共有 view の適用ではタブの並びと選択中の文書だけを変更し、既に開いている文書の内容は
  置き換えない。共有側で閉じられた未保存の文書は、データ損失を避けるためタブとして残す。
- 共有するのは構造（タブ構成、Panel の開閉と並び）と文書の更新状況だけで、レイアウト
  寸法やレスポンシブな状態は各端末に委ねます。共有値が寸法を
  含んでいても、適用側は自分の寸法を残して構造だけを取り込む。

## 拡張イベントの配信と拡張向け Workspace 監視通知

拡張プロセスは wire の Client ではなく dispatch channel で Host と通信するため、拡張が関わる
2 つの経路は既存の契約の上に構築する（Client 向けの新しい購読 stream は作らない）。
Terminal とワークスペース検索は対象外で、Host 内部の実装のままとする。

### 拡張 → Client の汎用イベント

- wire に汎用の event `extension.event`（`EventBody::ExtensionEvent { workspace_id, extension_id, topic, payload }`）を追加する。payload は不透明な JSON で、64 KiB の上限（拡張の dispatch payload と同じ予算）を型の構築と deserialization の両方で検証する。
- 発行の entry point は request `host.extensions.event`（`HostExtensionEventRequest { workspace_id, extension_id, topic, payload }`、応答は `HostExtensionEventResponse` に発行した `event_sequence` を含む）。`host.manage` capability を要求し、要求元 Session の Workspace と一致する `workspace_id` だけを受け付ける。`extensions.execute` だけでは発行できない（`extension_id` を呼び出し元が自由に選べるため、他の拡張を名乗れてしまう。拡張自身は broker 経由で発行するので影響しない）。
- Host 側の検証では、`extension_id` が導入済み・有効化済みの拡張（Host 起動時に確定する登録済み一覧）と一致することを要求する（不一致は NOT_FOUND）。topic は空でなく 256 byte 以下とする。
- 配信は発行先 Workspace の event 連番を消費する通常の event として、その Workspace を購読する全 Session へ同じ内容を配る。payload の内容は原則 capability で絞り込まない（Workspace の購読が唯一の境界）。例外は Git 拡張の event で、`workspace.git.read` を持たない Session には内容を伏せる（後述）。Web / Desktop の UI はまだ描画せず、届けるだけとする。
- 拡張プロセスからの発行は broker 呼び出し `extension.event.v1.publish`（payload に `workspace_id` / `topic` / `payload`）で行い、Host は呼び出し元の拡張 ID を `extension_id` に固定して同じ runtime 経路へ渡す。呼び出し元が実行中の拡張でない場合は拒否する。

### Host → 拡張の Workspace 監視通知

- 拡張は broker 呼び出し `workspace.watch.v1.subscribe`（`{"workspace_id": ...}`）で購読し、`workspace.watch.v1.unsubscribe` で解除する。実接続の dispatch 経由の呼び出しでは購読先を呼び出し元 Session の Workspace に限る。購読できるのは実行中の拡張だけで、未登録なら拒否される。
- 購読すると runtime は直ちに初期 burst として `workspace.changed` と `files.changed` を 1 回ずつその拡張の stream へ送る。この burst は journal の event ではなく購読した拡張にだけ届くため、Client 側の event 連番は消費しない。拡張プロセスが異常終了して再起動し、再購読すると同じ burst で再同期する。
- 以後は既存の `files.changed` / `workspace.changed` / `document.saved` をそのままの種類で、購読した Workspace のものだけ転送する。新しい file watcher は作らず、外部変更の debounce（coalescing）は従来どおり Host の `poll_external_changes` に置く。
- 拡張へは supervisor から `snowfairy.system.workspace_event` の dispatch 通知として届ける（payload は `{"workspace_id": ..., "event": {"type": ..., "payload": ...}}`）。`snowfairy.system.` 名は Host 専用で Client からは送れない。通知の queue は上限付きで、超過分は古いものから捨てる。

## Git の拡張境界 (#491)

Host は git を実行せず、Git の型・状態・UI を知らない。Git は切り離し可能な native 拡張
（id `snowfairy.git`）が所有し、本体との境界は汎用の `host.extensions.dispatch` と
`extension.event` だけとする。`protocol/wire` に `git.*` の操作・DTO・event は無い。

### 要求（Client → Git 拡張）

- Git UI の client 実装（`external-extensions/git-state`）は `host.extensions.dispatch` に
  `id: "snowfairy.git"` と `git.v1.*` 操作を送る。呼び出しには `extensions.execute` を要する。
- Host は dispatch payload の JSON object に、Session の Workspace から解決した `root` と
  `workspace_id` を補う。Client は相対 path と worktree ID だけを送り、Host の絶対 path は
  Client wire に出さない。絶対 path は署名済みの拡張プロセスへの host 内部チャネルにだけ載せる。
- 操作の対応表:

  | dispatch 操作 | 内容 |
  | --- | --- |
  | `git.v1.repositories` | Workspace 内の repository 一覧 |
  | `git.v1.status` | root または `worktree_id` の status |
  | `git.v1.diff` | 相対 `path` の diff |
  | `git.v1.action` | Git action（読み取り / mutation） |
  | `git.v1.worktrees` | Workspace の worktree 一覧 |
  | `git.v1.worktree` | `worktree_id` の作業ディレクトリ |
  | `git.v1.create_worktree` | worktree を作成し ID を発行する |
  | `git.v1.import_file` | worktree へ相対 `path` を取り込む |
  | `git.v1.discard_worktree` | worktree を破棄する |

- 相対 path の Workspace 内解決と repository の範囲確認は拡張が行う。Host は Session と
  Workspace の対応に加え、worktree の path を返す応答を task ID・`repository_root`・
  破棄状態・実在する directory で検証する。この検証は `git.v1.worktree` の全呼び出し元に
  適用し、Remote では絶対 path を返す操作として `host.manage` も要求する。
- `host.worktree_path` は互換のため残す。Host は `git.v1.worktree` を dispatch し、
  worktree の絶対 path を返し、worktree の登録は従来どおり Host が行う。Host は拡張の応答を
  そのまま信用せず、要求した `worktree_id` の一致、`repository_root` の Workspace との
  canonicalize 一致、`discarded` でないことを検証する。worktree の破棄前の path 解決も
  同じ検証を通し、Host 内部の処理として read 承認の対象外にする。

### イベント（Git 拡張 → Client）

- Git 拡張は `extension.event.v1.publish` で topic `git.status_changed`
  （payload は `GitRepositoryStatus`）、`git.repositories_changed`、`git.worktrees_changed` を
  発行する。Host は内容を解釈せず、`extension.event` として購読 Session へ配信する。
- Git UI の client 実装は `extension.event` のうち `snowfairy.git` の既知 topic だけを状態へ反映する。
  本体の Workspace snapshot に Git の cache は無く、`snapshot.resync` も Git を返さない。
- 監視（ファイル変化の検知）は Git 拡張が `workspace.watch.v1.subscribe` で受け取り、
  変化時に自分で status を再計算して上記 topic を発行する。
- Git 拡張の `extension.event` は `workspace.git.read` を持たない Session には、連番を保ったまま
  内容を `workspace.changed` に置き換えて配信する（`backend_handler.rs` の event sink）。
  Git 拡張の package id を起動時に解決できなかった場合も、`git.*` topic は伏せる（fail-closed）。
  `workspace.git.read` / `workspace.git.write` は wire capability として Host の
  `supported_capabilities()` に含め、Local/Desktop の owner grant と、承認済み pairing の
  grant で到達できる。持っている Session には内容をそのまま配る。他の拡張イベントは
  現行どおり capability で内容を絞り込まない。

### Web Client の接続

- Web は Desktop と同じ `snowfairy.git` の `host.extensions.dispatch` と `extension.event` を使う。Web の capability には `workspace.git.read` を含め、`workspace.git.write` は要求しない。
- ブラウザーには同期で Host の応答を待つ手段が無いため、Web の Composition Root（`apps/web-wasm/src/git_host.rs`）が同じ event stream から読み取り結果を先に cache へ取り込み、同期 `GitConnection` は cache から返す。拡張の event 連番は保ったまま購読し、初期 cache の完了だけを Host 連番と独立した resync として UI へ伝える。
- 先読みするのは repository・status・worktree・差分・Branch・履歴・Stash の読み取りだけとする。Stage・Commit・Branch 切替・Worktree 作成などの変更操作は同期 port に結果を載せられないため、`GitErrorKind::Unavailable` を返す。`GitErrorKind` は `Unavailable` を持ち、汎用の「未接続」文字列へ潰さない。
- 既存の credential は `workspace.git.read` を持たないため、Web で Git を表示するには招待を発行し直す。Host 側の Git package の `workspace.git.read` 承認も従来どおり必要とする。

### Workspace 検索

- Client は `workspace.search`（`WorkspaceSearchRequest { workspace_id, query }`）で Host の
  検索実装を呼び、`WorkspaceSearchResponse { workspace_id, hits }` を受け取る。`hits` の
  `path` は Workspace 相対 path、`line` / `utf8_column` は 1 始まり、`preview` は backend が
  切り詰めた表示用の行である。
- 要求には `workspace.files.read` を要求し、Session の接続先 Workspace と `workspace_id` が
  一致することを Runtime が確認する。検索語は 4 KiB を上限とし、超過は `invalid_request`。
- Host は Workspace 登録時に渡された `WorkspaceSearchBackend` を使う。backend が無い Host は
  `unsupported` を返し、検索処理の失敗は `internal`、権限不足は `forbidden` として区別する。
  件数とファイルサイズの上限は既存 backend（`LocalWorkspaceSearchBackend` の 2,000 件、
  2 MiB）に従う。
- Web は同期で Host の応答を待てないため、`WorkspaceSearchBackend::start_search` が
  検索を開始して結果の receiver を返し、UI の既存 `WorkspaceSearchSession` が既存の
  worker 待機で結果を受け取る。検索ごとに新しい thread やビジーループは作らない。
- Host は検索の準備（Session・Workspace・backend の確定）だけを runtime worker で行い、
  実際の走査は要求元の blocking thread（Remote では `spawn_blocking`）で実行する。
  走査中も runtime worker は他の Session の要求や workbench 保存を処理する。
- キャンセルは Session の切断時に Host が検索語ごとの `AtomicBool` を立てて走査を止める。
  Web の検索語変更によるキャンセルは Client 側で送信前・受信後に結果を破棄する。
  1 回の検索は Host の 1 要求として完結し、途中で別の取消要求は送らない。
- Web の `WebBackend::search`（同期 API）は非同期実装の入口ではないため `unsupported` を返し、
  UI 経路は `start_search` を使う。オフライン・未接続・権限不足・キャンセル・未対応は
  `SearchErrorKind` で区別し、汎用の「未接続」文字列へ潰さない。

### capability の対応

- Git 拡張の package（`external-extensions/git-native/extension.json`、id `snowfairy.git`）は能力
  `workspace.git.read` / `workspace.git.write` を宣言し、承認は `host/extensions-entry` の
  `CapabilityApprovals` に保存される（既定は未承認。package が変われば再承認が必要）。
- Host の `dispatch_extension` は Client payload の `root` / `workspace_id` を Session の
  Workspace の値で上書きし、Client が別 directory を指定できないようにする。Workspace を
  Host が解決できない場合と、payload が JSON object でない場合は dispatch しない。
  Git 拡張も payload の `workspace_id` ではなく invocation context の Workspace を使う。
- `dispatch_extension` は `git.v1.*` 操作ごとに、拡張 package の承認と呼び出し元 Session の
  capability の両方を確認する。読み取り操作は `workspace.git.read`、書き込み操作は
  `workspace.git.write` を要し、どちらかが未承認なら拒否する。`git.v1.action` は payload の
  action が `diff` / `history` / `branches` / `stashes` なら read、それ以外は write として扱う。
  書き込み操作の承認は「承認済みコマンド実行」の意味を持つ。worktree 破棄の前に対象 path を
  解決する処理は Host 内部で完結するため、read 承認を追加では要求しない。
- Git 拡張が返したエラーは Host が kind だけを固定文言へ写し、絶対 path や git の出力を
  Client wire に出さない。詳細は Host のログだけに残す。
- Git 拡張の identity は package id `snowfairy.git` に固定する。Host は起動時にこの package を
  worktree 解決の宛先として確定する。`workspace.git.read` を宣言する package が複数ある場合は
  警告して `snowfairy.git` を選び、起動は止めない。イベント redaction は宣言した全 package を
  対象にし、`workspace.git.read` を持たない Session にはどの package の `git.*` イベントも
  内容を渡さない。`snowfairy.git` が無ければ worktree 解決を無効にする。
  Client 側も同じ id を固定で使う。
- 承認の変更は `host.extensions.set_capability` で行い、宣言していない能力は承認できない。
  承認は package が宣言した version に結び付き、dispatch の照合も実行中 manifest の宣言
  version を使う（Host は特定の version を仮定しない）。取り外し・無効化すれば Git の操作は失敗する。

## Terminal の同期契約

Terminal はオプションの拡張ではなく、Host に組み込まれたバンドル拡張（コア機能）である（#456）。リモート接続でもセッションと PTY の寿命は Host が所有し、Client からは取り外せない。

Terminal のセッション操作は専用の `terminal` request（`TerminalRequest` / `TerminalResponse`）で Host へ送る。PTY と画面差分は Host の Terminal サービスが所有する。Desktop は in-process のサービス、Web は認証済み接続の wire を使う。

画面の出力は要求への応答では返さない。Host が PTY を読み取りスレッドで読み続け、変換した差分を `terminal.output`（`EventBody::TerminalOutput`）として Workspace の購読者全員へ配る。Client は要求を出すことなくその event を受け取り、`revision` の連続性だけを検証する（#550）。

- 文字入力は接続中の全 Session が行える。最後にその Terminal へフォーカスまたは入力した Session が、PTY の画面サイズ（`terminal.resize`）を決める優先権を得る。
- 優先権を持たない Session は `terminal.resize` を送らず、受け取った画面を全体フィットで表示する。拡大は表示だけに適用する。
- 優先権は無操作時間で失効しない。切断した Session の優先権だけを Host が解放する。

接続断はセッションの終了を意味しない。再接続時は `terminal.list` と `terminal.attach` で復帰し、タブの明示的な終了では `terminal.terminate` を送る。`attach` は現在の画面を返すため、切断中の出力はこの snapshot で置き換える（差分は重ねない）。詳細な操作と DTO は `protocol/types` を参照する。

## Document の編集権

Document の内容と revision の正規状態は Host が所有する。編集権は Session 単位の
owner として Host が保持し、`DocumentSnapshot.owner` と `document.owner` イベントで
Client に通知する。

- `document.edit` / `document.undo` / `document.redo` / `document.discard` は owner の
  Session だけが実行できる。owner が未設定の Document は従来どおり編集できる。
- `document.claim` は編集権を取得する。他の Session が所有中なら所有権を移す。
  `document.release` は owner 自身だけが実行できる。
- 接続断と明示的な切断で Host は owner を解放し、
  `document.owner`（owner なし）を通知する。無操作時間による自動解放は行わない。
- 編集権の変更は revision を進めない。Client は owner が他の Session の間、
  Editor を読み取り専用にする。
