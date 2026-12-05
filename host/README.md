# Host

Snowfairyの状態・実行・外部環境への接続を扱う実装領域です。crate 境界は #494 で役割単位に統合済みです。

## 役割と理由

- 複数Clientに整合して見える必要がある正規状態と、UIのみの一時的な状態を区別します。二重の正本を避けるためです。
- OS、ファイルシステム、外部CLI、通信などの具体実装を、アプリケーションの判断ロジックから必要な範囲で隔離します。LocalとRemoteで意味を共有するためです。
- 単純な転送だけの層や汎用 `manager` を増やさず、実際に異なる状態所有者・ライフサイクル・エラー回復の境界で分割します。
- Resourceの開始・終了・再接続・失敗からの回復は所有する側で一貫して扱います。

全体に関わる意味は [Architecture](../docs/ARCHITECTURE.md)、Remote固有の検討事項は [Remote internal specifications](../docs/specs/remote.md) を参照してください。

## クレート構成

- `runtime/`（crate `host-runtime`）：正規状態、操作判断、実行リソースの寿命。Workbench / Document / Workspace / Auth の値・検証・port は `src/domain/` のモジュールとして持つ（#494 で domains クレートを統合）。
- `platform/`（crate `host-platform`）：ファイルシステム、検索、Workspace / Workbench の永続化、credential、Host 同一性（証明書・DPAPI）のローカル実装。独立したプロセスを持たないため 1 crate のモジュールとして持つ（#494 で credentials / identity / search / workbench / workspace / workspace-store を統合）。
- `local-process/`（crate `host-local-process`）：OS プロセスの spawn・計測・終了と PTY の実行境界。Desktop も同じ実装を使う。
- `local-terminal/`（crate `host-local-terminal`）：Terminal の Host 実装。セッション判断・Workspace ごとの状態・PTY port 配線を持つ。
- `extension-runtime/`（crate `host-extension-runtime`）：別バイナリ `lapis-extension-host` と wasm / native 拡張の実行。
- `extensions-entry/`（crate `host-extensions-entry`）：拡張 package の読み込み・互換照合・署名検証・目録。
- `remote/`（crate `host-remote`）：Remote 認証・wire・接続と Runtime への配送。
- `web/`（crate `host-web`）：Web ページサーバー。実行ファイル名は `snowfairy-web`。
- `app/`（crate `host-app`）：Runtime と具体実装の組み立て、Desktop向けport、実行リソースの起動・終了。Desktop の接続を破棄しても Host 自体は終了しない。実行ファイル名は `snowfairy-host`。

`host/domains/*` と `host/{credentials,identity,search,workbench,workspace,workspace-store,local,fs}` は #494 で廃止した。

依存方向は [責務と依存方向](../docs/specs/architecture.md) を参照してください。

## 独立Hostの起動

`cargo run -p host-app -- --workspace <既存フォルダ> --certificate <新規の公開証明書.der>`

`--state-directory <directory>` を指定すると、共有Workbench表示状態をHostの再起動後も復元します。未指定の独立Hostではメモリー内だけに保持します。管理Hostは既存のHost状態ディレクトリを使用します。

`--invitation <file>` を指定すると、待受開始後に Desktop 用の招待を書き出します。`invite` と同じ形式で、待受アドレス・server_name・表示用の host_name・Workspace ID・公開証明書に加えて1時間・1回限りの token を含みます。host_name は `SNOWFAIRY_HOST_NAME` を設定した場合はその値、無ければ OS のホスト名です。Client は接続時に同じ名前を `auth.required` / `auth.accepted` で受け取り、内部識別子の host_id とは別に表示します。起動のたびに token を作り直して上書きするため、毎回同じパスを指定できます。token を含むため他の利用者が読めない場所へ置き、正常終了（`quit` / Ctrl+C）時は削除します。Desktop は `--host <file>` または環境変数 `SNOWFAIRY_HOST_FILE` でこの招待を開きます。

既定では `127.0.0.1:4787` でQUICを受け付けます。同じ `ip:port` を TCP でも待ち受け、ブラウザーは `ws://<host>:<port>/snowfairy` へ WebSocket で直接接続します（UDP が QUIC、TCP が WebSocket）。Host は `wss://` の TLS 終端を持たないため、暗号化が必要な場合は前段の reverse proxy で終端してください。使用中なら `--listen <ip:port>` で変更し、`127.0.0.1:0` を渡すと空きポートを自動で選びます。`0.0.0.0` / `::` のように待受アドレスが未指定の場合、招待や表示には到達可能な NIC のアドレスを選びます。明示する場合は `--advertise <ip:port>` を使います。表示されたaddress・server_name・Workspace IDと、信頼できる経路で渡した公開証明書をClientで使用します。既存の証明書ファイルは上書きしません。

Hostの標準入力で `invite <Clientから到達可能なip:port> <新規の招待.json>` を実行すると、公開証明書・Workspace・1時間で一回限りの招待をファイルにまとめます。信頼できる経路でClientごとに渡してください。`pair` はWorkspace限定の招待token、`pair-user` はWorkspaceの一覧・切替・登録を許可するユーザー用tokenをconsoleへ表示する低水準の操作です。ユーザー用tokenにはその他のHost管理権限はありません。Host所有者は `register <directory>` で別のWorkspaceを登録できます。`devices` は接続済みDeviceの一覧、`approve <device-id>` は承認待ちDeviceの許可、`revoke-device <device-id>` はDeviceとそのcredential / OIDC Sessionの失効、`revoke <credential-id>` は資格情報の失効、`quit` またはCtrl+CはHost自体を終了します。Client切断や標準入力のEOFではHostを終了しません。

`--state-directory` を指定したHostは、秘密鍵と証明書を `<state>/identity` に保存して再利用するため、再起動しても同じ証明書で接続できます。未指定の場合はメモリ内だけで保持するため、再起動後は新しい公開証明書とペアリングが必要です。保存済みの同一性を読めない場合は作り直し、その場合だけ証明書が変わります。credentialは状態ディレクトリの `credentials.sqlite3` に保存し、Host再起動後に復元します。単独起動 Host の credential の期限は100年です。状態ディレクトリを指定したHostは登録済みWorkspaceを再起動後に復元します。見つからないフォルダの登録情報は削除しません。旧形式には登録一覧がないため、既存Workspaceは次に開いたとき一覧へ記録し、従来のWorkbench状態を引き続き使います。Desktopは「ファイル → Hostに接続…」または `cargo run -p app-desktop -- --host <招待.jsonまたは保存済みprofile.host>` で接続します。取り込んだ証明書とcredentialはWindowsのユーザー単位DPAPIで保護して保存し、以後はprofileから接続します。同じHostへ接続済みなら、使用済みの招待を開いても保存済みprofileを使います。別のHost（証明書が違う）の招待は流用せず、認証・証明書の不一致時に自動で信頼し直しません。

Terminal の PTY とセッションサービスは `local-terminal/` が Host の組み込みとして持ち、profile とセッションを管理します。Host は承認された拡張に汎用 PTY 能力を提供します。

`.snowfairy` package の読み込みは標準入力の `ext-install <file.snowfairy> [--disabled]` で行います。manifest の署名・SHA-256・`requires` の契約と版を検証し、合わなければ読み込まずに「非互換」として目録へ宣言します。署名が一致しない package は目録にも載せません。`ext-enable <id>` / `ext-disable <id>` は目録の状態を変えるだけで、反映は Host の再起動です。`ext-remove <id>` は導入済み package を取り除き、拡張データは残します。宣言は `host.extensions.list` に現れます。形式と配置は [拡張の入口](extensions-entry/README.md) を参照してください。拡張ホストの実行ファイルは通常は現在の実行ファイルと同じディレクトリの `lapis-extension-host.exe` ですが、開発モード（`--development-extensions`）では環境変数 `LAPIS_DEV_EXTENSION_HOST` で絶対 path を指定できます（cargo test の実行ファイルは別ディレクトリに置かれるため）。本番モードではこの環境変数を見ません。

Git は Host の組み込みではなく、切り離し可能な拡張です（#446 / #491）。`external-extensions/git-native/` の package（id `snowfairy.git`、native 拡張）を導入・有効化すると、Git UI の client 実装は `host.extensions.dispatch` 経由でその拡張プロセスへ `git.v1.*` 操作を送り、状態は拡張の `extension.event` から受け取ります。Host は Git の型・状態・操作を持ちません。`workspace.git.read` / `workspace.git.write` の能力承認がないと git.v1.* 操作は拒否されます（既定は未承認）。

Host は自分が spawn したプロセスとその子孫だけを Resource Manager 用に計測します。Terminal は起動時の PID を root として登録し、子孫は PID の親子関係から解決します。（Task Run worker の登録は #443 part 2 で削除済み）計測は1秒間隔・60サンプル保持、終了した root は60秒後に一覧から削除します。終了操作は root とその子孫だけを対象とし、Host 自身は終了できません。Desktop 側の Resource Manager は Host のレジストリと Desktop 自身のローカル計測を別の所有元として表示します。

Desktopの通常起動は `snowfairy-host.exe` の `--managed-host` modeを独立processで起動し、loopback QUICで接続します。同じユーザーのstate directoryで一つのHostを共有し、複数のフォルダを登録できます。所有者credentialは匿名pipeで渡し、DPAPIで保護した `hosts/local-v1.host` に保存します。Local所有者の鍵はHostの寿命に紐付き、Remoteの招待には配布しません。通信失敗だけで既存Hostを終了・置換しません。Desktopを閉じてもHostのDocument・Terminalは残ります。Host自体の終了後は実行状態を復元しません。

`snowfairy.exe`（Desktop Client）と `snowfairy-host.exe`（Host）は明確に分離されたbinaryです。Desktopは自身をHostとして起動せず、既定では同じ出力ディレクトリから `snowfairy-host.exe` を解決して起動します。`--local-host-executable <path>` を指定した場合はDesktopのComposition Rootがそのファイルを解決してLocal接続へ注入します。Hot Reload launcherはこの指定でdxの一時出力先とHostを分離します。

実通信と別processの回帰検証は `cargo test -p host-app --test quic --test standalone --test managed_client` で実行します。QUIC の transport 検証（TLS検証・失効時のevent遮断・shutdown cleanup・再接続）は `cargo test -p host-remote --test quic_live` に置き、認可・失効・セッション境界の純粋ロジックは `host-remote` crate の単体テストと `host/app/tests/remote_auth.rs` が socket 無しで持ちます。Unixの開発・CI環境ではDPAPIの代わりにdirectory 0700・file 0600を使用します。

## OIDC

次の環境変数がすべて設定された場合だけ、Host は `AuthRequired.methods` に `Oidc` を追加します。

- `SNOWFAIRY_OIDC_ISSUER`（HTTPS）
- `SNOWFAIRY_OIDC_AUDIENCE`
- `SNOWFAIRY_OIDC_CLIENT_ID`（任意、既定は audience）
- `SNOWFAIRY_OIDC_SCOPES`（任意、既定 `openid profile`）
- `SNOWFAIRY_OIDC_JWKS_FILE` または `SNOWFAIRY_OIDC_JWKS_URI`（どちらか一方）
- `SNOWFAIRY_OIDC_CLOCK_SKEW_SECONDS`（任意、既定60秒）

`SNOWFAIRY_OIDC_ISSUER` と `SNOWFAIRY_OIDC_CLIENT_ID`、`SNOWFAIRY_OIDC_SCOPES` は `AuthRequired.oidc` としてネイティブ Client へ提示します。ネイティブ Client は issuer の OIDC discovery で endpoint を解決します。OIDC 認証に成功すると、Host は `HelloResponse.subject` に検証済み `sub` を返します。

Host の標準入力で `invite-oidc <Clientから到達可能なip:port> <新規の招待.json>` を実行すると、pairing token を含まない OIDC 用の招待を作成します。Desktop は `snowfairy --host <招待.json>` でこの招待を開き、システムブラウザーでログインします。

OIDC で初めて接続した Device は既定で承認待ちになります。Host の標準入力で `devices` を実行して device ID を確認し、`approve <device-id>` で許可します。`revoke-device <device-id>` は Device とその credential / OIDC Session を失効させます。managed Host は OS ユーザーが所有するローカル実行環境のため自動承認します。独立 Host で自動承認する場合は `SNOWFAIRY_AUTO_APPROVE_OIDC_DEVICES=1` を設定します。承認待ちの Device は `UNAUTHORIZED` で接続を拒否され、Host のログに device ID が表示されます。

Desktop の loopback redirect URI は既定で `http://127.0.0.1:53682/auth/callback` です。`SNOWFAIRY_DESKTOP_OIDC_REDIRECT_URI` で変更できます。IdP には `SNOWFAIRY_OIDC_CLIENT_ID` の public client として、この redirect URI を登録してください。

`SNOWFAIRY_OIDC_JWKS_FILE` は起動時に読み込みます。`SNOWFAIRY_OIDC_JWKS_URI` は `https://` の URI を指定し、リダイレクト先も HTTPS に限定されます。起動時に取得し、以後5分ごとに更新します。初回取得に失敗した場合、独立 Host は起動しません。起動後の定期更新に失敗した場合は既存の鍵を保持します。HTTP はテスト専用です。設定の詳細は [認証とセッション](../docs/specs/auth.md) を参照してください。
