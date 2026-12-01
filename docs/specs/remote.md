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

- `server.rs`・`quic.rs` と `tls.rs`: Remoteが有効化されていなければlistenしません。WebSocketとQUICはTLS 1.3のみを許可し、TLS early dataを無効にしています。認証・認可・イベント配信は同じSession処理を使用します。
- `auth.rs`: Pairing Tokenには有効期限があり、照合時に取り除くことで再使用を防ぎます。Remote credentialはClient・許可capability・期限に結び付き、失効させると関連sessionも無効になります。`workspace.switch` を持たないcredentialはWorkspaceにも固定し、`workspace.switch` を持つcredentialは接続ごとにWorkspaceを選べます。Client bindingは維持します。Workspaceを指定しなかった場合は固定先、無ければHostが解決するprimary Workspaceを使います。未登録のWorkspace、固定先との不一致、期限切れ、別Hostのcredentialは区別したerror codeで拒否します。
- `auth.rs`: 認証済みsessionの有効性と、requestが要求するWorkspace・capabilityを検証します。
  `workspace.connect` だけは `workspace.switch` を持つ Session に限り接続中と別の Workspace を
  指定できます。切替が成功した時点で Session の接続先を移し、以後の要求は移った先で認可します。
  `workspace.close` は attachment と購読だけを解除し、Session は維持します。
- 購読イベントを送る前にもsessionの失効・期限を確認します。失効したClientへ新しいDocumentやTerminalの内容を配信しません。
- 購読イベントでも、内容の読取りにcapabilityを要するものは権限のないsessionへ渡しません。配信自体を止めるとevent連番が欠落してClientが切断するため、同じ連番のまま内容だけを伏せた通知にします。

## QUICのwireと接続寿命

- ALPNは `lapis.v0`。1接続につき1本のClient起点bidirectional streamを使い、各方向で4 byte big-endianのpayload長に続けてUTF-8 JSONの `ClientMessage` / `ServerMessage` を送ります。
- 長さを検証してからpayloadを読み、受信の途中でイベント配信へ切り替わってもcodecに部分frameを保持します。message上限・認証timeout・idle timeout・送信timeoutと、endpointあたり128接続の上限を設けます。
- Clientは利用者が信頼して渡した公開証明書とServer名を検証し、不一致を拒否します。証明書検証の省略や0-RTTでの認証・更新は行いません。
- 切断時は認証sessionとattachmentのみを解除します。RuntimeのDocument・PTYはHostが所有し、再認証とWorkspace接続後にsnapshotから復元します。送信失敗後のstreamは再利用しません。
- Hostの秘密鍵と証明書は、`--state-directory` 指定時に `<state>/identity` へOSのユーザー保護で保存し、再起動後も同じ身元で待ち受けます。state directory未指定ではメモリ内に限ります。credential検証情報は state directory 指定時に保存し、再起動を跨ぐ実行資源の復元は実装していません。保存済みの同一性を読めない場合は作り直し、その場合だけ証明書が変わるため再接続にはペアリングを要します。
- Hostは任意で、待受開始後に招待ファイル（接続先・server_name・Workspace ID・公開証明書DERに加えて1回限りのtoken）を書き出せます。tokenを含む機密として扱い、他の利用者が読めない場所へだけ置きます。Webへ渡す場合は、ページ URL のホスト・QUIC の `host:port`・server_name・証明書 SHA-256・token を1つの invite v2 URL の fragment にまとめ、ページサーバーへは接続先を問い合わせません。`0.0.0.0` / `::` で待ち受けた場合は `--advertise` または NIC の非 loopback アドレスを案内し、bind アドレスを広告しません。

Desktopは招待ファイルから証明書と一回限りのtokenを取り込み、以後は証明書とcredentialを保存したprofileを使います。Windowsではユーザー単位DPAPI、Unixの開発・CIではprivate directory/fileで保護します。Local所有者情報は親子の匿名pipeだけで受け渡し、引数やログへ秘密を出しません。Local所有者の鍵はOSユーザーとHostの寿命に紐付き、Remote credentialとは期限を分けます。

管理Local Hostは、起動した子プロセスのPIDとの一致と、Host自身が終了まで保持する`local-v1.lease`の排他ロックで起動と寿命を確認します。OSのprocess開始情報は取得できる場合のみ記録します。OSがロックを解放していれば、古いPIDの再利用先へアクセスできなくても起動し直せます。ロックが保持されている間は通信失敗だけで置換しません。ロック情報のない旧Local記録はPIDと開始情報で確認し、同一性を証明できない場合は誤置換を避けて明示的な再起動を案内します。

### WebTransport（ブラウザーからの直接接続）

Web のブラウザーは Host の QUIC endpoint へ WebTransport (HTTP/3) で直接接続します。中継プロセスはありません。これは QUIC 接続のトランスポート違いであり、認証・request/response・event 連番の契約は変わりません。

- 1 WebTransport セッション = 1 認証済み Session（Desktop の 1 QUIC 接続と同じ扱い）。ブラウザーが bidi stream を 1 本開き、各フレームは QUIC と同じ「4 byte big-endian 長 + UTF-8 JSON」とします。空フレーム・サイズ超過・不正 JSON は 1 つの `PROTOCOL_ERROR` → 接続 close です。サーバー起点の stream や datagram は使いません。
- ブラウザーは `WebTransportOptions.serverCertificateHashes` で自己署名証明書を信用します。制約: 署名鍵は ECDSA (P-256)、証明書の有効期間は 14 日以内、ハッシュはリーフ証明書 DER 全体の SHA-256 です。`window.isSecureContext` でのみ使えるため、loopback (`http://127.0.0.1` / `localhost`) は成立しますが、`http://100.x…` のような非 secure context では成立しません。遠隔からの WebTransport には `https` でのページ配信が必要です（Tailscale の MagicDNS 名 + `tailscale serve` によるページ配信など）。
- 証明書は Host の身元（`<state>/identity`）と一体とし、WebTransport 用に別系統を持ちません。残存が 24 時間未満になったら再起動時に ECDSA の短期証明書へ作り直し、`host_id` が一致する限り保存済み profile の証明書差し替えを許して再 pairing を不要とします（`HOST_MISMATCH` は `host_id` 不一致の場合だけ）。
- NAT 越えは行いません。同一端末は loopback で直結し、遠隔は Tailscale 経由（secure context が得られる経路）で直結します。P2P UDP ホールパンチングとリレーフォールバックはスコープ外です。
- ページ配信（`snowfairy-web`）は接続先を配信せず、invite v2 の fragment（上の招待 URL）が QUIC の接続先・server name・証明書 SHA-256・token を持ちます。OIDC の `/auth/oidc/*` はページサーバー（`snowfairy-web`）が提供します。

## Clientの回復

- `sync_client.rs` は機能workerから呼び出し、再接続では保存済みの証明書・credentialを検証し、Workspace接続とsnapshot取得でattachmentを復元します。送信済み更新要求は自動再送しません。期限を過ぎた待機要求は実行しません。
- Workspace を指定していない profile は、認証で Workspace を要求せず、Host が返す Workspace へ接続します。Host が返さない場合は resolver の primary Workspace、最後に `workspace.list` の先頭を使います。
- Host は認証応答で永続化した `host_id` を返せます。Web / Desktop は保存済み credential の `host_id` と照合し、別 Host への誤接続を区別したエラーにします。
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
- Terminal は Host の汎用 PTY から出力 byte 列を受け取り、Host が画面モデルへ反映して snapshot と差分を配信します。Client は出力の offset と欠落を確認し、受け取った画面を表示状態へ適用します。端末問い合わせへの応答は Host の描画モデルが扱います。
- Messageサイズ、request数、session数、timeoutなど、必要な資源上限を設けます。

## 最低限の確認項目

未認証・権限不足・Workspace外path・失効済credentialを拒否できるか、stale revisionを検出できるか、切断中の実行状態を誤認しないか、再接続時にcacheを更新できるかを検証します。実行可能な検証手段の正本はテストコードとCIです。

## イベント駆動の同期

Client は定期ポーリングで状態を取りに行かず、Host のイベントを契機に更新する。

- Workbench は `workbench.changed`、Document は `document.*` を購読する。Terminal は拡張操作で出力を取得する。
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
- `WorkspaceView` は `workbench/state` の `WorkspaceViewState` のうち、Client 固有の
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
  同じ連番で配る。`protocol/wire-client` は event 連番の欠落を切断として扱うため、
  Session ごとに配信自体を絞ると未購読 Session がずれを検出して切断される。
- 内容は読取り権限で絞る。`workspace.sync` を持たない Session へは `view` を `null` に
  した `workspace.view_changed` を届け、文書 path とカーソル位置を渡さない。絞り込みは
  Remote の配信境界（`host/transport/remote/src/backend_handler.rs` の event sink）で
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

- wire に汎用の event `extension.event`（`EventBody::ExtensionEvent { extension_id, topic, payload }`）を追加する。payload は不透明な JSON で、64 KiB の上限（拡張の dispatch payload と同じ予算）を型の構築と deserialization の両方で検証する。
- 発行の entry point は request `host.extensions.event`（`HostExtensionEventRequest { workspace_id, extension_id, topic, payload }`、応答は `HostExtensionEventResponse` に発行した `event_sequence` を含む）。`extensions.execute` capability（または `host.manage`）を要求し、要求元 Session の Workspace と一致する `workspace_id` だけを受け付ける。
- Host 側の検証では、`extension_id` が導入済み・有効化済みの拡張（Host 起動時に確定する登録済み一覧）と一致することを要求する（不一致は NOT_FOUND）。topic は空でなく 256 byte 以下とする。
- 配信は発行先 Workspace の event 連番を消費する通常の event として、その Workspace を購読する全 Session へ同じ内容を配る。payload の内容は capability で絞り込まない（Workspace の購読が唯一の境界）。Web / Desktop の UI はまだ描画せず、届けるだけとする。
- 拡張プロセスからの発行は broker 呼び出し `extension.event.v1.publish`（payload に `workspace_id` / `topic` / `payload`）で行い、Host は呼び出し元の拡張 ID を `extension_id` に固定して同じ runtime 経路へ渡す。呼び出し元が実行中の拡張でない場合は拒否する。

### Host → 拡張の Workspace 監視通知

- 拡張は broker 呼び出し `workspace.watch.v1.subscribe`（`{"workspace_id": ...}`）で購読し、`workspace.watch.v1.unsubscribe` で解除する。実接続の dispatch 経由の呼び出しでは購読先を呼び出し元 Session の Workspace に限る。購読できるのは実行中の拡張だけで、未登録なら拒否される。
- 購読すると runtime は直ちに初期 burst として `workspace.changed` と `files.changed` を 1 回ずつその拡張の stream へ送る。この burst は journal の event ではなく購読した拡張にだけ届くため、Client 側の event 連番は消費しない。拡張プロセスが異常終了して再起動し、再購読すると同じ burst で再同期する。
- 以後は既存の `files.changed` / `workspace.changed` / `document.saved` をそのままの種類で、購読した Workspace のものだけ転送する。新しい file watcher は作らず、外部変更の debounce（coalescing）は従来どおり Host の `poll_external_changes` に置く。
- 拡張へは supervisor から `lapis.system.workspace_event` の dispatch 通知として届ける（payload は `{"workspace_id": ..., "event": {"type": ..., "payload": ...}}`）。`lapis.system.` 名は Host 専用で Client からは送れない。通知の queue は上限付きで、超過分は古いものから捨てる。

## Git 操作の拡張ディスパッチ橋渡し (#446 part 2)

Host は git を実行しない。Client が従来どおり送る `workspace.execute` の git 操作と
`git.*` event は Host の橋渡し層が汎用拡張ディスパッチ / 汎用イベントへ翻訳し、
実行と監視は git 拡張（`lapis.git` 契約と dispatch 契約を宣言した導入済み・有効化済みの拡張）が担う。
Client から見える wire（`git.*` の操作名・DTO・event 名）は変えない。

### 要求の変換（Client → git 拡張）

- `workspace.execute` の git 操作は、Host の runtime が `host.extensions.dispatch` と同じ
  supervisor 呼び出しで git 拡張へ `git.v1.*` 操作として渡す。呼び出しの文脈
  （`InvocationContext` の session / workspace）は要求元 Session のものを使う。
- payload は JSON で、`workspace_id` と Host が解決した `root` / `directory`（絶対 path）を含む。
  絶対 path は client wire には出さず、署名済みの拡張プロセスへの host 内部チャネルにだけ載せる。
- 操作の対応表:

  | wire 操作 (`WorkspaceOperation`) | dispatch 操作 | 応答の検証 |
  | --- | --- | --- |
  | `git_repositories` | `git.v1.repositories` | 各 repository id が Workspace 内へ解決できること |
  | `repository_git_status` | `git.v1.status` | `repository_root` が要求 directory と一致すること、file path が相対であること |
  | `repository_git_action` / `git_action` | `git.v1.action` | 同上 + action の path が Workspace 内に解決できること |
  | `git_status` | `git.v1.status` | 同上 |
  | `git_diff` | `git.v1.diff` | 同上 + diff path が相対であること |
  | `worktrees` | `git.v1.worktrees` | `repository_root` と各 worktree の root が Workspace root と一致すること |
  | `create_worktree` | `git.v1.create_worktree` | 同上 + Host が発行した worktree_id がそのまま返ること |
  | `import_file` | `git.v1.import_file` | worktree の検証 + path が worktree / Workspace 双方の内側であること |
  | `discard_worktree` | `git.v1.discard_worktree` | worktree の検証 |
  | `host.worktree_path` | `git.v1.worktree` | 返った worktree の repository_root が Workspace root と一致すること |

- 拡張の error はその文字列を client へそのまま返さず、契約の `{"kind": ...}` だけを
  固定文言（"Git repository not found" 等）へ写す。絶対 path を含む詳細は漏らさない。
- git I/O は正規状態 worker の外（要求元スレッド）で実行し、他の Workspace や Document の
  処理を待たせない。worktree 破棄の実行資源ガード（使用中拒否・予約）は従来どおり Host が
  dispatch 前に行う。

### イベントの再配信（git 拡張 → Client）

- git 拡張は `extension.event.v1.publish`（または `host.extensions.event`）で topic
  `git.status_changed`（payload は `GitRepositoryStatus`）、`git.repositories_changed`
  （`{"repositories": [...]}`）、`git.worktrees_changed`（`{"worktree": ...}`）を発行する。
- Host は git 拡張（起動時に `lapis.git` 契約で特定した拡張 ID）のこれらの topic を、
  既存の `git.status_changed` / `git.repositories_changed` / `git.worktrees_changed`
  event body へ翻訳して購読 Session へ配信する（後方互換）。他の topic は従来どおり
  `extension.event` として配信する。
- `snapshot.resync` の `git_repositories` は、これらのイベントで蓄えた Host の cache から応答する。
  status の重複排除（revision）と削除済み worktree の追跡も従来どおり Host が持つ。
- 監視（ファイル変化の検知）は git 拡張が `workspace.watch.v1.subscribe` で受け取り、
  変化時に自分で status を再計算して上記 topic を発行する。Host は repository 監視を持たない。

### capability の対応

- `workspace.git.read` は読み取り操作（status / repositories / diff / worktrees / 読み取り action）と
  `git.*` event の内容を許可し、`workspace.git.write` は書き込み操作（mutation action /
  worktree 作成・取込・破棄）を許可する。この対応は変えない。
- これらの capability は拡張単位の承認へ写像される (#446 part 3 で実装): git 操作は Host が内部で
  git 拡張へ dispatch するため、Client に `extensions.execute` を与えなくても従来どおり動く。
  - git 拡張の package（`extensions/git/native/extension.json`、id `lapis.git`）は能力
    `workspace.git.read` / `workspace.git.write` を宣言し、承認は `host/extensions-entry` の
    `CapabilityApprovals` に保存される（既定は未承認。package が変われば再承認が必要）。
  - `host` の `dispatch_extension` は git 拡張への `git.v1.*` 操作ごとに承認を確認する。
    読み取り操作は `workspace.git.read`、書き込み操作は `workspace.git.write` を要し、未承認なら
    `{"kind":"forbidden"}` で拒否する（client には「Git operation is not approved」だけを返す）。
    書き込み操作の承認は「承認済みコマンド実行」の意味を持つ。
  - git 拡張自体の実行は「導入済み・有効化済みで `lapis.git` 契約を宣言していること」が承認であり、
    取り外し・無効化すれば Host の git 機能は止まる（操作は UNSUPPORTED で失敗する）。
- `git.*` event の内容は `workspace.git.read` を持たない Session には従来どおり
  連番を保ったまま伏せる（`backend_handler.rs` の event sink）。

## Terminal の同期契約

Terminal はオプションの拡張ではなく、Host に組み込まれたバンドル拡張（コア機能）である（#456）。リモート接続でもセッションと PTY の寿命は Host が所有し、Client からは取り外せない。

Terminal のセッション操作は専用の `terminal` request（`TerminalRequest` / `TerminalResponse`）で Host へ送る。PTY と画面差分は Host の Terminal サービスが所有し、Client は snapshot と差分を受け取る。Desktop は in-process のサービス、Web は認証済み接続の wire を使う。

接続断はセッションの終了を意味しない。再接続時は `terminal.list` と `terminal.attach` で復帰し、タブの明示的な終了では `terminal.terminate` を送る。詳細な操作と DTO は `protocol/types/terminal` を参照する。

## Document の編集権

Document の内容と revision の正規状態は Host が所有する。編集権は Session 単位の
owner として Host が保持し、`DocumentSnapshot.owner` と `document.owner` イベントで
Client に通知する。

- `document.edit` / `document.undo` / `document.redo` / `document.discard` は owner の
  Session だけが実行できる。owner が未設定の Document は従来どおり編集できる。
- `document.claim` は編集権を取得する。他の Session が所有中なら所有権を移す。
  `document.release` は owner 自身だけが実行できる。
- 接続断と無操作タイムアウト（既定 300 秒）で Host は owner を解放し、
  `document.owner`（owner なし）を通知する。
- 編集権の変更は revision を進めない。Client は owner が他の Session の間、
  Editor を読み取り専用にする。
