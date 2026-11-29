# 自動開発フロー（automation）

## この文書の役割

Issue から実装・レビュー・マージまでを自動化するときの、**役割・境界・秘密の扱い**を決める正本。実行環境は**この Windows ホスト**で、VM（Hyper-V / WSL2）は使わない。設定ファイル（`automation/policy.toml` / `roles.toml`）と手順書（`automation/apps.md` / `KEYS.md`）が実装上の正本であり、ここにはそれらと重複する役割詳細を書かない。

## 人間承認の境界（不変条件）

- 人間は Issue を別の場所で作り、**「#N を作って」と明示したときだけ**自動化が開始する。Issue ができただけでは動かない。
- worker が実装して PR を作り、reviewer が **PR ごとに新しいセッション**でレビューする。
- **マージは人間（またはオーナーが明示したとき）だけ**が行う。自動マージはしない（`roles.toml` の `merge` は全ロールで `false`）。マージ時の確認: CI の `Gate` が green、reviewer の所見が approve、保護パスを触っていない（触った場合は `reviews` チームの承認）、fork ではないこと。
- reviewer は **GitHub へ書き込まない**（read-only App。コメント・ラベル・review・merge はしない）。所見はローカルの dashboard / Orca に返す。
- 保護パスの変更は AI では行わず、**人間の承認（CODEOWNERS の `@yuki-net/reviews`）が必要**。ラベル・コメントによる免除は作らない。
- 監視は dashboard / ログ / Orca で行い、**AI に監視させない**。

## 役割

| 役割 | 実体 | できること | しないこと |
| --- | --- | --- | --- |
| **人間** | あなた | Issue 作成、`#N を作って`、**merge**、保護パスの承認 | — |
| **coordinator** | オーナー側 Orca bot | 監視、オーナーの疑問解決、`dispatch.py` の起動 | 実装、レビュー、merge、approve、保護パス変更、コード編集 |
| **worker** | OpenCode（Orca worktree） | 実装、push、PR 作成 | merge、保護パス変更、オーナーの token の使用 |
| **reviewer** | OpenCode（PR ごとに新規セッション） | PR のレビュー、所見の報告 | **GitHub への書き込み**、merge、保護パス変更 |

- worker と reviewer は **別 GitHub App・別 token**。reviewer は read-only（`contents: read` / `pull requests: read` / `checks: read` / `commit statuses: read`）。worker は `contents: write` / `pull requests: write` + read 系のみで、`issues: write` と `workflows: write` は付けない。
- オーナーの `gh` ログイン（keyring）は worker / reviewer に渡さない。

## 鍵と秘密の配置

- 秘密（App private key、AI API キー、`.env`）は **repo に置かない**。置き場は別 Windows ローカルユーザー `orcaworker` の profile（`C:\Users\orcaworker\.lapis\secrets\`、ACL は `orcaworker` だけ）で、追加の防御としてサービスアカウント + localhost ブローカー（B）を重ねられる。詳細は `automation/KEYS.md`。
- `GH_CONFIG_DIR` はロールごとに分ける。token はプロセスの環境変数・ログ・ファイルに残さず、`gh` / `git` の子プロセスにだけ渡す。installation token は残り 5 分で再発行する。
- `.gitignore` と `scripts/ci/test_no_tracked_secrets.py` で混入を防ぐ。

## 資産の置き場

| 資産 | 場所 |
| --- | --- |
| この仕様 | `docs/specs/automation.md` |
| policy / roles / App 作成手順 / 鍵の手順 | `automation/` |
| reviewer のコード / dashboard | `reviewer/` |
| エージェント手順 | `.opencode/skills/build-issue/`、`.opencode/skills/review-pr/` |
| 秘密 | `orcaworker` の profile（repo 外） |
| 状態 / ログ | ホストのローカル（資産ではない） |

## 参照

- `automation/policy.toml`
- `automation/roles.toml`
- `automation/apps.md`
- `automation/KEYS.md`
- `.opencode/skills/build-issue/SKILL.md`
- `.opencode/skills/review-pr/SKILL.md`
