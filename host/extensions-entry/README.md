# extensions-entry（拡張の入口）

導入済み拡張の目録・状態、`.snowfairy` package の読み込み、package・拡張データの置き場所を
持つ crate。配布や販売を意味する `store` ではなく、拡張の入口としての最小実装。

Wasm component の実行はこの crate の対象外で、別プロセスの `host-extension-runtime` が担う。

## 構成

- `catalog.rs`：`ExtensionCatalog`。目録の読み書き、登録、有効状態の変更、配置 directory の解決。
- `state.rs`：`ExtensionState`。`installed` / `enabled` / `incompatible` を持ち、
  `enabled` は `installed` を含意し、`incompatible` は `installed` と同時に立たない。
- `id.rs`：`ExtensionPackageId`。配置 directory 名にそのまま使える ID だけを許す。
  大文字・`/`・`\`・`:`・末尾 `.`（Windows が path 要素から取り除くため `a.` と `a`
  が衝突する）・Windows の予約デバイス名（`nul`、`nul.txt` など）を拒否する。
- `version.rs`：`ExtensionVersion`。表示と比較にだけ使い、semver の解釈はしない。
- `compatibility.rs`：`ContractRequirement` / `HostContracts` / `Incompatibility`。
  manifest が要求する契約と版の範囲を Host の提供値と突き合わせる。
- `signature.rs`：`TrustedKeys`。リリース署名（`tools/release`、
  `apps/launcher`）と同じ Ed25519 の規則で manifest を検証する。
- `package.rs`：`ExtensionLoader`。zip + manifest の読み込み、SHA-256 照合、展開、
  目録への登録、package の取り除き。
- `declaration.rs`：`ExtensionDeclarations`。目録を Client へ見せる宣言へ集約する。
- `journal.rs`：`PendingInstall`。導入・除去の未完了を記録し、起動時に回復する。

## 目録

`<state>/extensions/catalog.json`（`schema: 3`）が宣言の正本である。1 件は
`id` / `version` / `installed` / `enabled` / `incompatible` / `bundled` の平坦な object とする。
`incompatible` を欠く `schema: 1`・`bundled` を欠く `schema: 2` はそれぞれ「非互換でない」
「同梱でない」として読む。書き換えは常に現在の schema で行い、旧い入口には未知の
schema として読み込みを拒否させる。これにより、新旧の入口が同じ目録を黙って壊し合わない。

登録は「配置を作る → 目録を書く」順で、配置を作れない場合は目録を書かない。
`create_dir_all` の成功だけでは判断せず、作成後に directory の実在を確かめる
（Windows の予約デバイス名は成功を返して何も作らないことがある）。

保存済みの ID が現在の規則に合わない場合、その項目だけを捨てずに目録全体の読み込み
エラーとする。file は上書きしないため、規則に合う形へ直すか退避するまで元の値が残る。

## `.snowfairy` package の読み込み

package の種別は manifest の `kind`（`extension` / `host`）が決める。拡張子や招待
ファイル（`.snowfairy-host`）の名前では区別しない。

読み込みは次の順に行い、途中で失敗したら配置を変えない。

1. zip として読み、member 名・重複・上限（file 数・サイズ）を検証する
2. `manifest.json` の未知・欠落 field、型、値の範囲を検証する
3. `key_id` が信頼済み registry にあることを確認し、Ed25519 署名を検証する
4. manifest が宣言する全 file の SHA-256 を zip の内容と照合し、宣言外の file を拒否する
5. `requires` の契約と版の範囲を Host の提供値と照合する
6. 検証済み manifest と宣言された file を一時 directory へ書き、目録を書けたら実体を置き換える（旧版は退避してから消す）

`ExtensionLoader::load_installed` は保存済み manifest の署名と目録の ID・版を照合し、
現在の契約と各 file のハッシュを再検証して内容のスナップショットを返す。
manifest を保存しなかった旧版の package は再導入が必要である。Host はこの検証後の
スナップショットを拡張ホストに渡す。

目録の書き込みを実体の置き換えより先に行う。逆順にすると、目録を書けなかったときに
「実体はあるが宣言は未導入」の状態を残す。置き換えに失敗した場合は目録を元の宣言へ戻し、
退避した旧版を元の場所へ戻す。

manifest の形は次のとおり。

```json
{
  "schema": 1,
  "kind": "extension",
  "id": "dev.example.terminal",
  "version": "0.2.0",
  "requires": [
    { "contract": "snowfairy.extension", "minimum": "1.0.0", "maximum": "1.0.0" }
  ],
  "files": [
    { "path": "extension.wasm", "sha256": "<小文字 16 進 64 桁>" }
  ],
  "key_id": "lapis-release",
  "signature": "<base64 の 64 byte>"
}
```

署名対象は `signature` を除いた manifest を key 順に並べ、区切りを詰めた UTF-8 の
JSON bytes である。`tools/release/manifest.py` の `canonical_bytes` と同じ。

`bundled` は省略可能な bool で、省略時は `false` として読む（旧 package もそのまま読める）。
`true` は「Host に同梱される package」を宣言し、署名対象に含まれる。同梱経路
（`install_if_missing` / `install_or_upgrade_bundled` / `refresh_development_bundled`）での
導入時だけ目録の `bundled` に写し、利用者が手動で導入した package は同梱扱いにしない。

能力を要求する package は `schema: 2` とし、署名対象に
`"capabilities": [{"id": "process.pty", "version": "1.0.0"}]` を追加する。
能力を宣言しない旧 `schema: 1` はそのまま読める。能力の宣言と承認は別であり、
未承認が既定である。`CapabilityApprovals` は `<state>/extensions/capability-approvals.json`
に能力の ID・版と検証済み manifest のハッシュを保存し、package が変われば再承認が必要。
拡張の削除時にも承認を取り消し、同じ package を再導入しても承認を引き継がない。
Windows の Wasm 実行時はこの記録を PTY 呼び出しごとに照合する。承認操作を行う
管理 UI は未接続である。

Host 管理者は `<host state>/extensions/trusted-keys.json` に、リリース鍵と同じ
`schema` / `keys` 形式で信頼する発行者鍵を明示的に追加できる。package に同梱された鍵は
信頼しない。組み込み鍵と同じ ID に異なる鍵を指定した場合やファイルが不正な場合は、
鍵の読み込みに失敗し、package の導入・実行を拒否する。目録の読み取りは維持する。
鍵の変更は次回の Host 起動時に読み込む。

ローカル開発用の Host は `--development-extensions` を明示した場合に限り、
署名のない package を受け入れる。この場合は state directory が必須で、待受は loopback に
限る。署名のある package は開発時も検証し、不正な署名を黙って許可しない。開発時に導入した
未署名 package は通常モードでは実行されない。

## 静的な設定・表示文言

`snowfairy.extension.contributions` 1.0.0 を要求する package は、署名対象の `files` に
`contributions.json` を含められる。設定名とスコープ・値の定義、翻訳メッセージ ID、
翻訳対象の拡張 ID・ロケール・文言を記載する。宣言の提供元 ID は manifest から決まり、
ファイル内では指定できない。`default_locale` を省略した場合は `en-US` となる。
設定のラベルと説明には、提供元拡張の既定言語の文言が必要である。

```json
{
  "schema": 1,
  "settings": [{
    "definition": {"name": "size", "value_kind": "integer", "scopes": ["user"], "default": 12, "allowed_values": null},
    "label": "terminal.size"
  }],
  "translations": [{
    "target": "dev.example.terminal", "locale": "en-US", "messages": {"terminal.size": "Size"}
  }]
}
```

Host は起動時に検証済み bytes から宣言を固定し、`host.extensions.list` に載せる。
設定変更・拡張の更新は次回起動までその固定値を変えない。コードを伴う拡張はその component
が起動に成功した間だけ宣言を公開する。全拡張の宣言は合計 256 KiB を上限とする。
Client は宣言を設定画面と翻訳へ適用する。`snowfairy.core` を翻訳対象にするとアプリの
表示言語を追加できる。英語（`en-US`）は本体の基準言語として予約する。
`themes` には提供元 ID を接頭辞とするテーマ ID と JSON 定義を含められ、Client は
定義を検証して設定画面のテーマ候補に加える。

## 非互換・署名不正の扱い

- 署名が一致しない package は目録にも載せない。manifest の `id` すら署名で裏付けられて
  いないため、宣言として採用しない。
- 互換性がない package は展開せず、目録に `incompatible` として登録する。旧版の実体は
  取り除き、宣言と置いてある package を食い違わせない。拡張データは残す。ただし導入済みの
  版が動いている場合は、その宣言と実体を残す（入れようとした版の都合で動いている版を
  壊さない）。
- `incompatible` の拡張は有効にできない。`host.extensions.list` は `incompatible` を
  宣言に含めるので、Client は「未導入」と「非互換」を区別して表示できる。

## 有効化・無効化

目録の状態だけを変え、package の実体は動かさない。反映は入口の再起動で行う。同じ状態への
再登録は目録の file を書き換えない。導入済み package を取り除いても
`<state>/extensions/data/<id>/` は残し、再導入で引き継ぐ。取り除きでも実体は先に退避し、
目録を書けたときだけ消す（目録を書けなければ実体を戻す）。

同梱 package は初回に導入し、導入済みなら同じ信頼済み署名鍵による新しい SemVer だけに
更新する。更新時は有効・無効を引き継ぎ、削除済みの拡張は再導入しない。旧版が未署名、
署名者が異なる、版が比較できない、または同じ版以下の場合は自動更新しない。互換性のない
新版は現在の版を残す。

## バンドル拡張と切り離し可能な拡張（#456, #458）

- バンドル拡張（現時点では Terminal）は Host と一緒にコンパイルされ Host 内部に配置される。
  目録（ストア表示）には載るが取り外し（uninstall）はできず、更新は同梱 package の規則
  （同じ信頼鍵による新 SemVer のみ、`InstallPolicy::BundledUpgrade`）だけで行う。
  目録での表現は #458 で決定し、manifest の省略可能な `bundled: true` を正とし、
  同梱経路の登録時に目録の `bundled` へ写し、`ExtensionDeclaration` 経由で
  `host.extensions.list` の `bundled` field として Client へ届ける。
- 取り外し拒否は #463 で実装済み。`ExtensionLoader::remove` は目録で `bundled` の入口を
  `PackageError::Bundled`（機械可読 code: `BUNDLED_EXTENSION`、`PackageError::code()` で取得）で
  拒否し、承認の取り消し・実体の退避・journal の記録・目録の書き換えのどれも行わない。
  Host 側（`host/app` の `remove_extension` / 標準入力の `ext-remove`）はこの error を
  code 付きの文字列としてそのまま返す。設定 UI には削除操作自体が無く、バンドル拡張は
  バッジ表示のみ（#458）で、削除を試みた場合にだけこの error が画面へ出る。
  有効化・無効化（`set_enabled`）はバンドル拡張にも許す。トグルであり取り外しではないこと、
  無効化しても再起動で同梱 package が消えるわけではないことが理由。
- それ以外の拡張は切り離し可能であり、通常の package として導入・無効化・取り除きができる。
  Git は #446 により Host 非依存へ切り離され、part 3 で `external-extensions/git-native/` の native package
  （id `snowfairy.git`。能力 `workspace.git.read` / `workspace.git.write` を宣言）として導入する。
- バンドル拡張の `extension.json` / `views.json` / `contributions.json` は、他の拡張と
  同じスキーマ・同じ登録経路で扱う。宣言は Host 側の `host/bundled/<name>/` に置き（#462）、
  `host/bundled/terminal/extension.json` は `"bundled": true` を持ち、
  `tools/extensions/package.py` が署名対象の manifest へ写す。

## 中断時の回復

目録（宣言）と `installed/<id>/`（実体）は別の file なので、2 つの書き込みの間で Host が
終了すると食い違う。`journal.rs` は操作の段階と「前の宣言」を `<state>/extensions/journal.json`
へ記録し、完了時に消す。起動時（`recover_pending_installs`）に残った記録を見て段階ごとに
回復する。

| 段階 | 意味 | 回復 |
| --- | --- | --- |
| `prepared` | 目録も実体も変えていない | 操作前へ戻す（何も無ければ何もしない） |
| `catalog_written` | 目録だけ新しい。実体は旧版のまま | 宣言を操作前へ戻す |
| `backed_up` | 旧実体を `.swap/<id>` へ退避した | 実体を戻してから宣言を戻す |
| `swapped` | 新しい実体を置いた（除去は実体を退避し終えた） | 退避した旧版を消すだけ |

`swapped` より前は、**すべて同じ rollback** で操作前へ戻す。段階の記録は操作より後に
書くため、書き込み直後に落ちると記録は実際より 1 段階古くなる。どの段階からでも同じ
戻し方にしておけば、その窓でも取り残さない。

- 退避先に旧実体があれば、それを `installed/<id>/` へ戻す。
- 退避が無く、**操作開始時に実体が無かった**場合は、`installed/<id>/` にあるのは中断した
  導入が置いた新しい実体だけなので、それも消す（宣言を消すだけでは孤児が残る）。
  開始時に実体があった場合は、宣言が無くても勝手に消さない。この判断のため、記録は
  `target_existed` を持つ。
- 回復は導入の lock（`installed.lock`）を取得して行う。別の Host が導入中の操作を
  中断済みと誤認しない。
- 同じ段階からの回復は冪等である。回復中に再度落ちても、次の起動で同じ結果になる。
- 回復に失敗した場合、`HostExtensions` は目録を公開しない（file は残し、次の起動で
  再試行する）。起動時の回復失敗は `Catalog::Unreadable`、稼働中の導入・除去の回復失敗は
  `PackageError::Unrecovered` を記録して `host.extensions.list` にエラーを返す。実体と
  宣言が食い違ったまま「導入済み」を宣言として Client に見せないため。
- 記録に無い宣言には触れない。宣言だけを登録する段階（PR1 の配置解決）を、回復が
  書き換えないため。

## データの置き場所

```
<host state>/
  extensions/
    catalog.json              目録（宣言の正本）
    installed.lock            読み込みの排他
    journal.json              未完了の導入・除去の記録
    .swap/<id>/               置き換え中の旧版の退避先（完了時に消す）
    installed/<id>/           導入済み package の展開先
    data/<id>/                拡張データの正本
```

状態は Host のデータ領域にだけ置き、Client は `host.extensions.list` で受け取った
宣言を表示にだけ使う。Client 側の保持は再取得可能な cache とする。

配置の判断理由は [責務と依存方向](../../docs/specs/architecture.md#拡張の入口) を参照。

## 検証

- `cargo test -p host-extensions-entry`：目録の冪等性・破損時の非上書き・並行登録・配置解決、
  署名の正規化・registry、署名済み package の正常系、非互換 package、署名不正 package、
  改竄 file、宣言外 file、`kind: host` の拒否、有効化・無効化・除去。
- `cargo test -p host-app --test extensions`：Host の state directory 配下の目録、非互換の
  宣言、再起動後の反映、署名不正 package の拒否。
