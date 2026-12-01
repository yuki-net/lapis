# automation

Issue → 実装 → 役割別レビュー → マージを自動化するための設定・手順。役割と人間承認の境界は [docs/specs/automation.md](../docs/specs/automation.md) を正本とする。

## 読む順

1. [docs/specs/automation.md](../docs/specs/automation.md)
2. [policy.toml](policy.toml)
3. [roles.toml](roles.toml)
4. [apps.md](apps.md)（`lapis-reviewer` App の作成）
5. [KEYS.md](KEYS.md)（owner 認証と reviewer App の鍵）

## 予定しているコマンド

```powershell
# M3: Issue を worker に渡す（人間の明示トリガー）
python automation/dispatch.py --issue 123

# M2/M4: PR を役割別にレビューする（PR ごと・役割ごとに新しいセッション）
python -m reviewer review --pr 123
python -m reviewer serve            # オープン PR を poll
python -m reviewer dashboard        # :8787
```

## 秘密

- worker / coordinator は owner 認証。reviewer は `lapis-reviewer` App の token で **verdict コメント1本だけ**書く
- reviewer App の鍵 / AI キー / `.env` は repo に置かず、ホスト側に置く
- 詳細は [KEYS.md](KEYS.md)

## スキル

エージェント手順は `~/.agents/skills/`（ユーザーレベル。opencode と Vibe の共通）に置く。
repo の `.opencode/skills/` は現状維持。

## 注意

worker / coordinator の merge 禁止は同一アカウントのため、GitHub の権限ではなく**プロンプトと手順の制約**。
reviewer のコメント以外の書き込みは `lapis-reviewer` App の権限で不可。保護パス / `.github/workflows` は人が対応する。
