# 認証と秘密

## 採用

- コミット・PR・merge は **オーナーアカウント名義**で行う
- worker と coordinator は、オーナーの `gh` / git 認証を使う
- reviewer（verifier / skeptic / architect / minimalist）は **`lapis-reviewer` App** の token を使う
  - 用途は **verdict コメント1本**だけ
  - App 権限: Metadata R / Contents R / Pull requests R / Issues W / Checks R / Commit statuses R
  - `pull requests: write` と `contents: write` は付けない
- AI API キーはロールごとに分ける（可能な範囲で）

## 不採用

- `orcaworker` ユーザー、サービスアカウント
- worker 用の GitHub App（worker / coordinator は owner 認証）
- reviewer の approve / request changes / merge / push（reviewer App の権限で不可）

## reviewer App

- 鍵: `C:\Users\yukid\.lapis\secrets\reviewer\app.pem`（600）
- App ID / Installation ID: `C:\Users\yukid\.lapis\secrets\reviewer\env`（600）
- ブローカーが App JWT → installation token（1 時間）を発行し、**reviewer の `gh` にだけ**渡す
- token は owner の keyring とは別名義。プロンプト・ログ・環境に残さない
- 残り 5 分で再発行する
- App の作り方は `automation/apps.md`

## 秘密の置き場

```text
C:\Users\yukid\.lapis\secrets\reviewer\
  app.pem   # reviewer App の private key（600）
  env       # App ID / Installation ID（600）

%USERPROFILE%\.lapis\ai\
  worker.env       # worker の AI API キー
  reviewer.env     # reviewer の AI API キー

%LOCALAPPDATA%\lapis\locks\   # dispatch のロック（秘密ではない）
```

- worker / coordinator の `gh` 認証はオーナーの keyring をそのまま使う
- token をプロンプト・ログ・成果物・シェル履歴に出さない
- 秘密は repo に置かない
- `scripts/ci/test_no_tracked_secrets.py` が追跡ファイルを検査する
- `.gitignore` は事故防止のバックストップ。保管場所ではない

## ローテーション

1. AI API キーを新しくする
2. `%USERPROFILE%\.lapis\ai\` の `.env` を差し替える
3. reviewer App の鍵を新しくする場合は `app.pem` を差し替え、古い key を revoke する
4. 次の dispatch / review で新しいキー / token になることを確認

`gh` の認証はオーナーの管理に従う。worker / coordinator から再ログインしない。

## 禁止

- repo 内に `.env` / AI キー / token / `app.pem` を置く
- token をプロンプトやログに書く
- 保護パス / `.github/workflows` を AI が変更する
- verifier PASS なしで coordinator が merge する
- reviewer が approve / request changes / merge / push をする
- reviewer が verdict 以外のコメント・review・label を付ける
- verdict コメントにメンションを付ける

## 注意

worker / coordinator は同一アカウントなので、merge 禁止は GitHub の権限では強制されない。
owner の bypass 権限は存在する。**手順とプロンプトで守る**。

reviewer のコメント以外の書き込みは、`lapis-reviewer` App の権限で**技術的に不可**。
