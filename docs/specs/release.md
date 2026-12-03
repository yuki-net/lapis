# 配布と更新の内部契約

配布 package・署名付き manifest・インストール layout・データ世代の正本。
利用者・運用者向けの手順は [リリース手順](../releases.md) を参照する。manifest や layout の field 一覧は `tools/release/` の実装を正とし、ここには重複させない。

現時点では launcher 本体とアプリ側の更新 UX を実装している。アプリは起動時とセッション中に manifest を確認し、新版なら download・検証して staging へ置く。軸A は次回起動で無言適用し、軸B は同意画面を経て新しい data 世代を並置する。ここに書くのは生成・配置・検証の契約と、後から変更できない layout・launcher の起動前提の決定である。

## 経路は 1 本

```
package (zip) + manifest.json (+ Ed25519 署名)
        │
        ├─ ローカル配置 (folder / 静的配置)
        └─ GitHub Releases の asset
                    │  同じ形式・同じ検証
                    ▼
  署名検証 → SHA-256 検証 → staging → versions/<version>/ → pointer
```

配置先が違うだけで、manifest の形式・検証・適用は共通とする。ローカル用と Releases 用で別の manifest や別の読み込み処理を作らない。実装は `tools/release/` に集約し、`publish.py` が入り口（ローカル / Releases）だけを分岐させる。

`tools/release/` は生成・配置・検証の tool である。launcher（`apps/launcher/`）は同じ manifest schema と検証規則を使い、staging 済み package の適用と本体の起動だけを行う。manifest の取得・download・更新の同意画面といった変わりうる処理はアプリ側に置き、launcher には置かない。アプリ側の取得・検証・staging も `apps/launcher/` の library（`Verifier`）を共用し、署名・SHA-256・layout の規則を 1 か所に保つ。

## 署名対象と検証

- manifest は未知の field と欠けた field のどちらも拒否する（後から項目を足すのは schema 改訂として扱う）。`schema` は常に `1` で、bool など別型は受理しない。
- 署名対象は `signature` を除いた manifest を、key 順を sort し区切りを詰めた JSON（`separators=(",", ":")`、UTF-8）にした bytes である。人が読むための整形は署名対象に含めない。
- 検証は次の順で行い、1 つでも失敗したら配置物を採用しない: (1) JSON として読み field・型を検証 → (2) `key_id` が信頼済み公開鍵 registry にあることを確認 → (3) Ed25519 署名を検証 → (4) manifest が参照する全 package の SHA-256 を実 file と照合する。
- 信頼の起点は repository の `tools/release/trusted-keys.json` だけとする。配布物に含めた公開鍵を信頼の起点にしない。配布物の manifest を差し替えても、registry に無い `key_id` は通らない。
- `assets.<platform>.source` は manifest と同じ directory からの相対パスとし、`..`・絶対パス・backslash・`https://` URL を拒否する（schema v1 は URL 取得を未実装）。
- `breaking` は「通常の version up で済むか」「data 世代を上げるか」の判断にだけ使う。manifest の他の項目から推測しない。

## 署名鍵

- 秘密鍵は repository に含めない。生成機だけが持ち、`tools/release/keys.py` の `keygen` で file に書き出す。file は作成時点で排他的に mode `0600` で作り、既存 file は上書きしない。権限設定に失敗した場合は鍵 file を残さず例外を返す。file は `--key` か環境変数 `LAPIS_RELEASE_SIGNING_KEY`（鍵 file の path、CI では中身を file に復元した path）で渡す。
- 配布物と署名の検証に使う公開鍵のうち、恒等元・小位数点（位数が 8 以下）の点は鍵として拒否する。このような点を受けると `s=0` などの署名が任意の message で通る。
- 秘密鍵を package・manifest・Release asset・artifact に含めない。`build` の出力は manifest と package だけである。
- 公開鍵だけを `tools/release/trusted-keys.json` に置く。key の追加・失効はこの file の変更としてレビューする。
- CD では GitHub Actions の secret `LAPIS_RELEASE_SIGNING_KEY` から鍵 file を復元する。secret が無ければ release workflow は失敗させ、鍵なしの署名に fallback しない。

## 拡張 package

- `.snowfairy` package はリリース package と同じ「zip + manifest + Ed25519 署名」の形を取るが、manifest の schema と検証の順は別である。種別は manifest の `kind`（`extension` / `host`）だけで決め、拡張子や招待ファイル（`.snowfairy-host`）の名前では区別しない。field 一覧と読み込み順の正本は `host/extensions-entry/README.md`。
- 署名の規則はリリースと共通とする。信頼の起点には `tools/release/trusted-keys.json` と、Host 管理者が追加した `<state>/extensions/trusted-keys.json` を使う。恒等元・小位数点の鍵は拒否する。
- リリース時は `external-extensions/` と `host/bundled/` 配下の宣言を発見し（バンドル拡張の宣言は `host/bundled/` に集約、#462）、リリース鍵で各 `.snowfairy` を署名して Host 実行ファイルに隣接する `bundled-extensions/` に収める。Host は外部 package と同じ検証を通して初回導入する。

## インストール layout

per-user 配置とし、管理者権限を要求しない。初回は package を置いて launcher を起動する形で、インストーラのウィザードを持たない。launcher は `apps/launcher/`。

```
<install root>/
  current.json           現在 version を指す pointer
  versions/
    <version>/           展開済み package + その出所の manifest.json と zip
  staging/               download 済みで未検証・未適用の package
  data/
    <generation>/        DB / 保存 data
  credentials/           data 世代の外。失うと再登録が要る credential
```

- 並置型: 各 version は `versions/<version>/` に独立して置く。version 間で file を共有しない。
- 保持は現行 + 前版の 2 世代まで。削除するのは directory 名と manifest の `version` が一致する導入済み version だけであり、手動復旧で退避した `0.3.0.broken` のような directory は残す。`staging/` は保持数に数えない。
- pointer は `<install root>/current.json` で、`{"schema": 1, "version": "<version>"}`。書き込みは一時 file に書いて `os.replace` する原子的な置き換えとし、途中の値を見せない。壊れた pointer を勝手に作り直さない。
- `activate` は pointer を読まずに書き直す。破損した pointer からの復旧経路はこれだけで、対象 version の manifest・package・展開済み file を検証できた場合に限り成功する。
- `versions/<version>/` は一時 directory に展開してから rename する。package は zip の root を `versions/<version>/` の直下に展開し、絶対パス・`..`・drive 指定・予約 name（`current.json`、`manifest.json`）や backslash を含む member 名を拒否する。symlink は package に含めない。
- `install` は manifest が参照する全 platform の package を `versions/<version>/` に保持する。検証は複写後の staged directory に対して行い、展開後は展開済み file を package の内容と照合する。
- pointer の読み取りから版本の置換、pointer 更新、prune までを root 単位で排他する（`activate` も同じ排他に入る）。
- layout の定数は `tools/release/layout.py` を正とする。launcher はここを import する代わりに同じ値を使うが、version の探索や保持数を独自に決めない。

## launcher

`snowfairy-launcher.exe` は起動時に staging の適用と本体の起動だけを行う。ネットワーク・manifest の解釈・更新モードの設定を持たず、変更のたびに再配布が要る処理を置かない。

1. `<install root>/staging/<version>/` を新しい順に見て、適用できる最初の 1 つを `versions/<version>/` へ入れる。署名・SHA-256・展開内容の照合は `install` と同じ規則で行い、一致しなければ pointer を変えない。
2. `current.json` の version にある `snowfairy{,.exe}` を、受け取った引数で起動する。

- install root は `--install-root`、環境変数 `SNOWFAIRY_INSTALL_ROOT`、`~/.snowfairy` の順に決める。`--install-root` は本体へ渡さない。
- 更新の失敗・staging の不在・staging の破損・`breaking: true` の候補は、起動を妨げない。適用しなかった staging は残し、pointer の version で起動する。
- `breaking: true` の適用は同意を伴う操作であり、launcher では行わない。同意画面と data 世代の切替はアプリ側の範囲とする。
- pointer の version と同じか古い候補は適用しない（semver 比較。解釈できない形式では一致しない限り適用する）。pointer が無い・壊れている・指す先の manifest が version と一致しない場合は、pointer を作り直さず起動を止める。復旧は `activate` か `install` の手順で行う。
- 適用中の排他は `<install root>/.layout.lock` で root 単位とする。取得できなければ今回の適用を見送り、起動は続ける。
- 信頼済み公開鍵 registry は launcher に埋め込む。鍵の追加・失効は launcher の再配布を伴うが、配布物に含めた公開鍵を信頼の起点にはしない。

## アプリ側の更新 UX

`apps/desktop/` が manifest の取得・download・検証・staging と同意画面を持つ。検証と staging は launcher の library（`Verifier`）を共用する。

- 起動時とセッション中（既定 6 時間間隔）に manifest を確認する。取得元は設定 `update.source`（GitHub Releases / ローカル folder / 自宅サーバー）で切り替え、`update.source-location` に folder の path か https URL を置く。形式・検証・staging は取得元で変えない。
- `update.mode` は `auto` / `notify` / `off`。`off` は確認しない。`notify` は新しい version を知らせるだけで download しない。`auto` は署名と SHA-256 を検証して `staging/<version>/` まで置き、適用は次回起動の launcher に任せる。
- 軸A（`breaking: false`）では install の可否を尋ねない。「再起動で更新される」ことだけを控えめに通知する。
- 軸B（`breaking: true`）は download の前に同意画面を出す。失うのは現在の data 世代（`data/<generation>/` の DB と保存 data）だけで、`credentials/` は世代の外にあるため再 pairing は起きない。同意した場合だけ新しい世代を並置して staging へ置き、旧 version と旧世代 data は残す。同意しなければ何も変えず、staging の候補も残さない。
- 確認・download・検証の失敗は、現在の版での利用を止めない。状態だけを UI に知らせ、起動・編集・接続はそのまま続ける。
- 起動時の Desktop は自分の実行 path（`versions/<version>/snowfairy.exe`）から install root を求め、`data/versions.json` で version ごとの世代を解決する。記録が無い version は現在の世代を使う。install root を検出できない開発用 binary は従来の state directory を使う。

## データ世代

- DB / data は `<install root>/data/<generation>/` に置き、世代番号で分ける。世代を上げるのは `breaking: true` の release（軸B）のときだけ。軸A（通常の version up）は同じ世代の directory を使い続ける。
- 世代の pointer は `<install root>/data/current.json` の `{"schema": 1, "generation": n}`。version ごとの世代は `<install root>/data/versions.json` に残し、旧 version を旧世代で起動できるようにする。
- 新しい世代を用意する場合も、旧世代の directory を自動削除しない。世代の切り替えと旧世代の削除は別の操作とする。
- 失うと再登録が要るもの（Host 接続 credential、OIDC token、DPAPI 保護 profile など）は data 世代の外、`credentials/` に置く。世代交代で credential を失わせない。
- credentials の暗号化・保存形式は各機能の所有（[認証とセッション](auth.md)）であり、この layout は置き場所だけを決める。

## GitHub Releases への配置制約

- tag は人の操作で作り、`tools/release` からは作成しない。`publish --github` は既定で dry-run（GitHub を読まず・書かない）。`--execute` では tag と Release の存在と `v<manifest の version>` との一致を確認してから `gh release upload --clobber` する。Release の作成は `--create` を明示したときだけで、`gh release create --verify-tag` により push 済み tag の検証だけを行う。
- CI（`.github/workflows/release.yml`）は push 済み tag に対して `--create` 付きで Release の作成または asset の差し替えを行う。手動実行（`workflow_dispatch`）でも、入力した tag の revision を checkout してから生成・署名する。

## 検証

- `python -m tools.release verify --source <dir>` は署名・SHA-256 を検証する。install root を渡した場合は保存済み package に加えて展開済み file も ZIP の内容と照合する。
- `python tools/check.py repository architecture` が `tools/release/test_release.py` を含めて実行する。Ed25519 は RFC 8032 7.1 のテストベクタで固定する。
- launcher は `cargo test -p app-launcher` で、`tools.release` が生成・署名した fixture 配布物を検証する。Python 側の正規化 bytes・署名・layout の規則と Rust 実装が食い違うと落ちる。fixture を更新するときは `tools/release` で作り直す。
- 拡張 package は `cargo test -p host-extensions-entry` と `cargo test -p host-app --test extensions` で、署名済み package の読み込み、非互換・署名不正・改竄の拒否を確認する。
- アプリ側の更新は `cargo test -p app-desktop` で、署名済み fixture の download・検証・staging、`notify` / `off` の分岐、軸B の同意前後の世代を確認する。実 network は使わず folder の取得元で同じ経路を通す。
- Release を実際に作る検証は行わない。GitHub 側は fake remote と runner に差し替える。
