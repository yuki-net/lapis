# GitHub App（reviewer のみ）

worker / coordinator は owner 認証を使う。GitHub App は **reviewer の verdict コメント専用**に
`lapis-reviewer` を 1 つだけ作る。

## 1. App を作る

組織 `yuki-net` の Settings → Developer settings → GitHub Apps → **New GitHub App**。

| 項目 | 値 |
| --- | --- |
| Name | `lapis-reviewer` |
| Homepage URL | 任意（repo の URL でよい） |
| Webhook | **Active を外す** |
| Where can this GitHub App be installed? | Only on this account |

## 2. 権限

| 権限 | 値 |
| --- | --- |
| Metadata | Read |
| Contents | **Read** |
| Pull requests | **Read** |
| Issues | **Read and write**（verdict コメント用） |
| Checks | Read |
| Commit statuses | Read |

付けないもの:

- **Pull requests: Write**（approve / request changes / merge を技術的に不可にする）
- **Contents: Write**（push 不可）
- Actions / Workflows / Administration / Secrets / Environments

> コメントは Issues の Write で行う。`pull_requests: write` を付けると approve / merge が
> できてしまうため、付けない。

## 3. インストール

1. App の **Install App** から `yuki-net/lapis` のみにインストール
2. App ID と Installation ID を控える
3. **Generate a private key** で `.pem` をダウンロード（一度しか出ない）

## 4. 鍵の置き場

```text
C:\Users\yukid\.lapis\secrets\reviewer\
  app.pem   # private key（600）
  env       # App ID / Installation ID（600）
```

- ACL はオーナーだけにする
- 鍵は repo に置かない

## 5. トークン

- ブローカーが App JWT → installation token（1 時間）を発行する
- token は **reviewer の `gh` にだけ**渡す。owner の keyring とは別名義
- token をプロンプト・ログ・環境に残さない
- 残り 5 分で再発行する

## 6. reviewer の設定

- Review / Protected の bypass には**追加しない**
- `reviews` team には**入れない**
- reviewer は `pull_requests: read` なので、approve / request changes / merge はできない

## 7. 確認

- `gh pr comment` は成功する
- `gh pr review` / `gh pr merge` / `git push` は失敗する
- コメントは 1 ラウンド 1 役割 1 本、先頭に `<!-- lapis-review:verdict -->`
