# 自動開発フロー（automation）

## この文書の役割

Issue から実装・レビュー・マージまでを自動化するときの、**役割・境界・秘密の扱い**を決める正本。実行環境は**この Windows ホスト**で、VM（Hyper-V / WSL2）は使わない。設定ファイル（`automation/policy.toml` / `roles.toml`）と手順書（`automation/apps.md` / `KEYS.md`）が実装上の正本であり、ここにはそれらと重複する詳細を書かない。エージェント手順はユーザーレベルの `~/.agents/skills/` に置く（repo の `.opencode/skills/` は現状維持）。

## 人間承認の境界（不変条件）

- 人間は Issue を別の場所で作り、**「#N を作って」と明示したときだけ**自動化が開始する。Issue ができただけでは動かない。
- worker が実装して PR を作り、**verifier + skeptic（+ architect + minimalist）** が PR ごと・役割ごとの新しいセッションでレビューする。
- **マージは verifier の PASS 後に coordinator が owner 名義で行う**。worker とレビュワーは merge しない。CI だけで自動 merge はしない。
- マージ時の確認: 最新 HEAD SHA の `Gate` が green、verifier の PASS コメント、保護パス / `.github/workflows` を触っていない、fork ではない。
- reviewer は **verdict コメント1本だけ** GitHub に書く。`lapis-reviewer` App は Issues: Write だけを持ち、approve / request changes / merge / push はできない。
- 保護パス / `.github/workflows` の変更は AI では行わず、**人間の承認（CODEOWNERS の `@yuki-net/reviews`）が必要**。
- 監視は dashboard / ログ / Orca で行い、**AI に監視させない**。

## 役割

| 役割 | 実体 | できること | しないこと |
| --- | --- | --- | --- |
| **人間** | あなた | Issue 作成、`#N を作って`、保護パス / workflows の承認、エスカレーション対応 | — |
| **coordinator** | Lapis マネージャ | 監視、オーナーの疑問解決、`dispatch.py` の起動、verifier PASS 後の merge | 実装、レビュー、保護パス / workflows の merge |
| **worker** | OpenCode（Orca worktree） | 実装、CI、指摘反映、push、PR | merge、保護パス / workflows の変更 |
| **verifier** | OpenCode（PR ごとに新規） | ゲート再実行、実物検証、差分監査、PASS / FAIL | コード push、merge |
| **skeptic** | OpenCode（PR ごとに新規） | 正しさ・網羅性の指摘 | コード push、merge |
| **architect** | OpenCode（PR ごとに新規） | 構造の指摘 | コード push、merge |
| **minimalist** | OpenCode（PR ごとに新規） | 必要性の指摘 | コード push、merge |

- worker / coordinator は **owner 認証**。GitHub App は reviewer の `lapis-reviewer` だけ。
- reviewer の GitHub 書き込みは **verdict コメント1本**だけ。App 権限で approve / merge / push は不可。
- レビュー構成（小: verifier + skeptic、中: + architect、大: + minimalist）と 3 回 FAIL のエスカレーションは `automation/policy.toml` を正本とする。

## 鍵と秘密の配置

- 秘密（reviewer App private key、AI API キー、`.env`）は **repo に置かない**。
- worker / coordinator はオーナーの `gh` / git 認証を使う。
- reviewer は `lapis-reviewer` App の installation token を使う。鍵は `C:\Users\yukid\.lapis\secrets\reviewer\app.pem`（600）、token はブローカーが発行して reviewer の `gh` にだけ渡す。詳細は `automation/KEYS.md`。
- `GH_CONFIG_DIR` はロールごとに分ける。token をプロセス環境・ログ・ファイルに残さない。
- `.gitignore` と `scripts/ci/test_no_tracked_secrets.py` で混入を防ぐ。

## 資産の置き場

| 資産 | 場所 |
| --- | --- |
| この仕様 | `docs/specs/automation.md` |
| policy / roles / reviewer App / 鍵 | `automation/` |
| reviewer のコード / dashboard | `reviewer/` |
| エージェント手順 | `~/.agents/skills/`（ユーザーレベル。opencode と Vibe の共通） |
| 秘密 | `C:\Users\yukid\.lapis\secrets\`（repo 外） |
| 状態 / ログ | ホストのローカル（資産ではない） |

repo の `.opencode/skills/` は現状維持（この PR では変更しない）。

## 参照

- `automation/policy.toml`
- `automation/roles.toml`
- `automation/apps.md`
- `automation/KEYS.md`
- `~/.agents/skills/build-issue/SKILL.md`
- `~/.agents/skills/review-pr/SKILL.md`
