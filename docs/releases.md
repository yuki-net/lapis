# リリース手順

配布 package と署名付き manifest の生成・配置・検証・手動復旧の手順。内部契約（manifest schema、layout、データ世代）は [配布と更新の内部契約](specs/release.md) を正とする。コマンドの詳細な引数は `python -m tools.release --help`（各サブコマンドの `--help`）を正とする。

## 前提

- Python 3.10 以上。`tools/release` は標準 library だけで動く。
- 署名鍵 file は生成機だけに置く。repository へ commit しない。
- tag は人の操作で作る。この tool は tag を新規作成しない。Release の作成も人が行い、tag push の CI だけが `--create` で作成を代行する。

## 1. 署名鍵

初回だけ生成する。出力される `public` を `tools/release/trusted-keys.json` へ追加し、秘密鍵 file は repository の外へ保管する。

```sh
python -m tools.release keygen --key-id lapis-release --out ~/.snowfairy/release-key.json
```

以後の生成では鍵 file を `--key` で渡す。環境変数 `LAPIS_RELEASE_SIGNING_KEY` に鍵 file の path を設定してもよい。CI では secret `LAPIS_RELEASE_SIGNING_KEY` に鍵 file の中身を入れ、workflow が一時 file に復元する。secret が無い場合 workflow は失敗する（鍵なし署名に fallback しない）。

`tools/release/trusted-keys.json` に公開鍵が無い `key_id` の manifest は検証で拒否される。release workflow も同じ registry を使うため、公開鍵を登録するまで CI の Release job は意図的に失敗する。

## 2. 生成・配置・起動の入口

```sh
# 生成（platform ごとの展開済み directory をまとめて dist/ へ）→ 検証
python -m tools.release build --version 0.2.0 --platform windows-x86_64=target/package/snowfairy --out dist --notes-url <notes URL>
python -m tools.release verify --source dist

# 配置: ローカル folder / 静的サーバー
python -m tools.release publish --source dist --local /path/to/public/releases/v0.2.0
# 配置: GitHub Releases（dry-run が既定。--execute で既存 tag の Release の asset を差し替える）
python -m tools.release publish --source dist --github --tag v0.2.0 [--execute]

# インストール layout への配置（~/.snowfairy/versions/<version>/ へ展開し current.json を更新）
python -m tools.release install --source dist --root ~/.snowfairy --version 0.2.0 --platform windows-x86_64
python -m tools.release verify --source ~/.snowfairy

# 起動
snowfairy-launcher.exe [--install-root ~/.snowfairy]
```

- `--breaking` は data 世代を上げる release（軸B）のときだけ付ける。
- `dist/` には `manifest.json` と `<name>-<version>-<platform>.zip` ができる。配置先がローカルでも Releases でも、manifest の形式・検証・適用は共通。
- `publish --github` は既存の tag / Release の存在と `v<manifest の version>` との一致を確認してから `gh release upload --clobber` する。無ければ失敗する。
- `install` は署名と SHA-256 を検証してから展開し、検証に失敗した package は pointer を書き換えない。launcher が起動する `snowfairy.exe` を含まない package（改名前の `lapis.exe` だけの package など）も pointer を進めずに失敗する。同じ version の入れ直しは `--replace` の明示が必要。現行 + 前版の 2 世代だけを残す。
- 改名前の version へ戻す復旧はできない。`docs/specs/app-identity.md` のとおり旧 package は読まず、`versions/<version>/lapis.exe` を起動する旧 launcher も配布していない。
- 起動時に `staging/<version>/` の検証済み package があれば launcher が `versions/<version>/` へ入れて pointer を進める。失敗しても起動は止まらない。`breaking: true` の候補は launcher では適用しない（同意画面はアプリ側）。

## 3. アプリからの更新

通常の起動では Desktop が裏で manifest を確認し、新しい version があれば署名と SHA-256 を検証して `staging/<version>/` へ置く。次回 launcher を起動すると新版に差し替わる。

- 設定の「更新」で確認方法（自動 / 通知のみ / OFF）と配布元（GitHub Releases / ローカルフォルダ / 自宅サーバー）を切り替える。
- `breaking: true` の release は data 世代が変わることを示す同意画面を出す。同意した場合だけ新しい世代を `data/` に並置し、旧 version と旧世代 data は残る。`credentials/` は世代の外なので再 pairing は不要。
- 確認や download に失敗しても、今の version でそのまま使える。

## 4. 手動復旧

更新が壊れたときは、手元にある検証済み package で version を差し替える。

1. アプリ・launcher・Host を終了し、`versions/<version>/` を掴んでいるプロセスが無いことを確認する。
2. 現在の状態を控える: `python -m tools.release verify --source ~/.snowfairy` と `cat ~/.snowfairy/current.json`。
3. 戻したい version の配置物（manifest + zip。手元の `dist/`・配置済みローカル folder・Release からの download のどれでもよい）を用意する。
4. 戻す:
   - 前版の `versions/<version>/` が無事に残っている場合: `python -m tools.release activate --root ~/.snowfairy --version 0.2.0 --platform windows-x86_64`（pointer だけ戻す。対象の manifest・package・展開済み file が検証できる場合だけ成功する）
   - 前版が無い・壊れている場合: 上の `install` で検証済みの配置物から入れ直す（`--replace` が必要な場合あり）。
5. 復旧後に `verify --source ~/.snowfairy` と `cat ~/.snowfairy/current.json` で確認し、`snowfairy-launcher.exe` を起動して `current.json` の version で立ち上がることを確認する。
6. 壊れた version の directory は、原因確認が済むまで `versions/` の外へ退避して残す（`0.3.0.broken` のような名前は保持数の自動削除の対象外）。`data/` と `credentials/` はこの操作では触らない。

`current.json` が壊れて JSON として読めない場合、`verify` も `install` も `read_pointer` の失敗で停止する（破損を勝手に作り直さない）。検証できる version が `versions/` に残っていれば `activate` で復旧できる（pointer を読まずに書き直すため）。検証できる version が 1 つも無い場合は `current.json` を削除または修正して `install` で入れ直す。

## 5. やってはいけないこと

- 秘密鍵 file、seed、token を repository・PR・Release asset へ置かない。
- 検証を通さずに `versions/<version>/` や `current.json` を手で書き換えない。
- data 世代を通常の version up で上げない。`data/<generation>/` と `credentials/` を手動で削除しない。
- テストや手元確認で実際の tag / Release を作らない。Releases への配置確認は `--github` の dry-run か `--local` を使う。
