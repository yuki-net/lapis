# 自動開発フロー（automation）

## この文書の役割

Issue から実装・レビュー・マージまでの役割・境界・秘密の扱いを決める正本。実行環境はこの Windows ホストで、VM（Hyper-V / WSL2）は使わない。エージェント手順はユーザーレベルの `~/.agents/skills/` に置く。repository にはスキルを置かない。

## 人間承認の境界

- 人間は Issue を別の場所で作り、「#N を作って」と明示したときだけ開始する。Issue ができただけでは動かない。
- worker が実装して PR を作り、verifier + skeptic（+ architect + minimalist）が PR ごと・役割ごとの新しいセッションでレビューする。
- merge は `lapis-reviewer/judge` チェックが success になった後に coordinator が owner 名義で行う。worker とレビュワーは merge しない。CI だけで自動 merge はしない。
- merge の条件: 最新 HEAD SHA の `Gate` が green、`lapis-reviewer/judge` チェックが success、保護パス / `.github/workflows` を触っていない、fork ではない。verifier の PASS コメントを根拠にする。
- reviewer の GitHub 書き込みは verdict コメント1本だけ。approve / request changes / merge / push はしない。
- 保護パス / `.github/workflows` の変更は AI では行わず、人間の承認（CODEOWNERS の `@yuki-net/reviews`）が必要。
- 監視は dashboard / ログ / Orca で行い、AI に監視させない。

## 役割

| 役割 | 実体 | できること | しないこと |
| --- | --- | --- | --- |
| 人間 | あなた | Issue 作成、`#N を作って`、保護パス / workflows の承認、エスカレーション対応 | — |
| coordinator | Lapis マネージャ | 監視、オーナーの疑問解決、dispatch の起動、`lapis-reviewer/judge` が success の後の merge | 実装、レビュー、保護パス / workflows の merge |
| worker | OpenCode（Orca worktree） | 実装、CI、指摘反映、push、PR | merge、保護パス / workflows の変更 |
| verifier | OpenCode（PR ごとに新規） | ゲート再実行、実物検証、差分監査、PASS / FAIL | コード push、merge |
| skeptic | OpenCode（PR ごとに新規） | 正しさ・網羅性の指摘 | コード push、merge |
| architect | OpenCode（PR ごとに新規） | 構造の指摘 | コード push、merge |
| minimalist | OpenCode（PR ごとに新規） | 必要性の指摘 | コード push、merge |

worker と coordinator は owner 認証を使う。GitHub App は reviewer の `lapis-reviewer` だけ。reviewer の GitHub 書き込みは verdict コメント1本だけ。

## レビュー構成

変更行数とファイル数の大きい方の区分を使う。

| 区分 | 行数 | ファイル | レビュワー |
| --- | --- | --- | --- |
| 小 | < 50 | 1–2 | verifier + skeptic |
| 中 | 50–199 | 3–4 | verifier + skeptic + architect |
| 大 | 200+ | 5+ | verifier + skeptic + architect + minimalist |

行数・ファイル数のどちらかが大きい区分に達したら、その区分を使う。200 行または 5 ファイルは大。

reviewer は PR ごと・役割ごとに新しいセッションを開く。同じ PR の open 中は保持し、merge / close で解放する。

## verdict コメント

書き込みは 1 ラウンド 1 役割 1 本の verdict コメントだけ。

```markdown
<!-- lapis-review:verdict -->
Verdict: PASS | FAIL
Head: <40桁 SHA>
Role: verifier | skeptic | architect | minimalist
Findings:
- `path:line` — 何が問題で、誰にいつ影響するか
```

- 先頭に `<!-- lapis-review:verdict -->` を置く
- 本文は最大 20 行
- 編集しない、追記しない
- メンションを付けない
- skeptic / architect / minimalist は指摘を自分のコメントに書く。verifier は PASS / FAIL を書く
- verifier はレンズの指摘を確認してから PASS / FAIL を出す

## 起動

- 自動: `github.pr_opened from=me`（オーナーが開いた PR）
- 手動: `github.comment from=@yukiidayo contains=/review`
- 他人の PR・他人のコメントでは起動しない。`from=` とプロンプト側の作者チェックの二重で防ぐ

## reviewer App

`lapis-reviewer` は verdict コメント専用の GitHub App。

### 作成

1. 組織 `yuki-net` の Settings → Developer settings → GitHub Apps → New GitHub App
2. Name は `lapis-reviewer`、Webhook は Active を外す、インストール先はこのアカウントのみ
3. 権限を設定する

| 権限 | 値 |
| --- | --- |
| Metadata | Read |
| Contents | Read |
| Pull requests | Read |
| Issues | Read and write（verdict コメント用） |
| Checks | Read |
| Commit statuses | Read |

Pull requests: Write と Contents: Write は付けない。approve / request changes / merge / push を技術的に不可にする。Actions / Workflows / Administration / Secrets / Environments も付けない。

4. `yuki-net/lapis` のみにインストールし、App ID と Installation ID を控える
5. private key を生成する。一度しかダウンロードできない

### 鍵と token

- 鍵は `C:\Users\yukid\.lapis\secrets\reviewer\app.pem` に置く。ACL はオーナーだけ、パーミッションは 600
- この `.lapis` は運用者の既存 secrets の置き場所であり、アプリ名の変更では移さない（アプリの保存先 `.snowfairy` とは別）
- App ID と Installation ID は `C:\Users\yukid\.lapis\secrets\reviewer\env` に置く。600
- ブローカーが App JWT から installation token を発行し、reviewer の `gh` にだけ渡す。owner の keyring とは別名義
- token はプロンプト、ログ、環境、ファイルに残さない。残り 5 分で再発行する

### 設定と確認

- Review / Protected の bypass には追加しない。`reviews` team にも入れない
- `gh pr comment` は成功する
- `gh pr review`、`gh pr merge`、`git push` は失敗する

## 秘密

- 秘密（reviewer App の private key、AI API キー、`.env`）は repo に置かない
- AI キーは `%USERPROFILE%\.lapis\ai\worker.env` と `reviewer.env` に分ける
- worker / coordinator は owner の `gh` / git 認証を使う
- token をプロンプト、ログ、成果物、シェル履歴に出さない
- `.gitignore` と `tools/ci/test_no_tracked_secrets.py` で混入を防ぐ
- ローテーションは、AI キーを差し替える、reviewer App の鍵を差し替えて古い鍵を revoke する、次の dispatch / review で新しい鍵になることを確認する、の順で行う

## マージ

- 最終判定は GitHub の approve ではなく、`lapis-reviewer/judge` チェックで行う
- `lapis-reviewer/judge` が success になったら、coordinator が owner 名義で merge する
- coordinator は最新 HEAD SHA の judge チェック、`Gate` の success、verifier の PASS コメント、保護パス / workflows を触っていないこと、fork ではないことを確認する
- 1 つでも満たさない場合は merge せず、オーナーへエスカレーションする
- worker / coordinator は同一アカウントなので、merge 禁止は GitHub の権限では強制されない。手順とプロンプトで守る

## 失敗とエスカレーション

- verifier FAIL は worker に差し戻す
- 同じ PR で 3 回 FAIL したら停止し、オーナーへエスカレーションする
- 保護パス、workflows、外部 fork、判断不能はオーナーへ渡す
- 1 ジョブの上限は 60 分。`ai-building` のまま残ったジョブは 60 分で回収する

## 保護パス

保護パスの正本は `.github/CODEOWNERS` と `tools/ci/policy.py`。この文書には一覧を複製しない。`docs/specs/automation.md` は保護パスに含まれる。

## GitHub の設定

- CI ruleset の required check は `Gate`。bypass は作らない
- Review ruleset は `reviews` team の承認。owner は bypass できる
- Protected ruleset は CODEOWNERS の承認。owner は bypass できる
- worker / coordinator は同一アカウントなので、ruleset で merge を止められない。verifier と coordinator の手順で止める
- 保護パスと `.github/workflows` は人が確認して merge する

## 資産の置き場

| 資産 | 場所 |
| --- | --- |
| この仕様 | `docs/specs/automation.md` |
| エージェント手順 | `~/.agents/skills/`（ユーザーレベル。opencode と Vibe の共通） |
| reviewer のコード / dashboard | 未作成 |
| 秘密 | `C:\Users\yukid\.lapis\secrets\`（repo 外） |
| 状態 / ログ | ホストのローカル（資産ではない） |

## 監視

- dashboard: Issue、worktree、PR、review、merge、失敗、FAIL 回数
- Orca: 各セッションのチャットとターミナル
- ログ: ホストと dashboard
- AI は監視しない。監視は GitHub の状態とローカルの状態を読むコードが行う

## リスク

- worker / coordinator の merge 禁止は GitHub で強制されない。手順とプロンプトに依存する
- verifier が 1 人なので、見落としがそのまま merge につながる
- 3 回 FAIL のカウントとセッション解放の取りこぼし
- `Gate` の flaky test
- reviewer のコンテキスト肥大と API コスト

## 参照

- `.github/CODEOWNERS`
- `tools/ci/policy.py`
- `tools/ci/test_no_tracked_secrets.py`
- `~/.agents/skills/build-issue/SKILL.md`
- `~/.agents/skills/review-pr/SKILL.md`
