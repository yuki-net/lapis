# automation

Issue → 実装 → レビュー → マージを自動化するための設定・手順。役割と人間承認の境界は [docs/specs/automation.md](../docs/specs/automation.md) を正本とする。

## 読む順

1. [docs/specs/automation.md](../docs/specs/automation.md)
2. [policy.toml](policy.toml)
3. [roles.toml](roles.toml)
4. [apps.md](apps.md)（GitHub App の作成）
5. [KEYS.md](KEYS.md)（鍵と token、A: `orcaworker` / B は追加の防御）

## 予定しているコマンド

```powershell
# M3: Issue を worker に渡す（人間の明示トリガー）
python automation/dispatch.py --issue 123

# M4: PR をレビューする（PR ごとに新しいセッション）
python -m reviewer review --pr 123
python -m reviewer serve            # オープン PR を poll
python -m reviewer dashboard        # :8787
```

## 秘密

- App private key / AI キー / `.env` はこのディレクトリにも repo にも置かない
- 置き場は `orcaworker` ユーザー（`automation/KEYS.md`）。B を重ねる場合はサービスアカウント
- オーナーの `gh` keyring は使わない
- 詳細は [KEYS.md](KEYS.md)
