"""保護パス（lint・CI・検査コードの仕組みそのもの）の変更検出。

保護パスは「どの変更 path でどの検証を走らせるか」ではなく PR 全体の性質なので route には
しない。`tools/ci/policy.py` が notice と job summary で知らせるだけで、このチェックは
失敗しない（CI の赤を本物の失敗だけにする）。**マージのゲートは CODEOWNERS**
（`@yuki-net/reviews`）。

直し方:
1. 何のために検査・CI を変えるのか、抜け道を作っていないかを人間が差分で確認する
2. 問題なければ `@yuki-net/reviews` の承認を得てマージする（bootstrap も同じ扱い）
3. ラベル・コメントによる免除は作らない。AI と人間が同じアカウントで動くため、
   AI が自分で免除できてしまう
"""

import fnmatch

# 変更されると「lint / CI の仕組み」自体が変わる path。fnmatch なので
# `tools/checks/*` は配下のすべてに一致する。
PROTECTED = (
    "tools/lints/*",
    "tools/checks/*",
    "AGENTS.md",
    ".github/*",
    "tools/check*.py",
    "tools/architecture-exceptions.json",
    "tools/ci/*",
)

GUIDE = "保護パスの変更は CODEOWNERS の承認（@yuki-net/reviews）が必要"


def pattern_for(path):
    """path が保護パスなら、一致した規則を返す。"""
    for pattern in PROTECTED:
        if fnmatch.fnmatchcase(path, pattern):
            return pattern
    return None


def protected_hits(paths):
    """保護パスに触れた (path, 規則) を返す。"""
    hits = []
    for path in paths:
        pattern = pattern_for(path)
        if pattern is not None:
            hits.append((path, pattern))
    return hits
