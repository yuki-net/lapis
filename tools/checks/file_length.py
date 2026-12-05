"""Rust ファイルの行数上限（500 行）。

大きなファイルは変更のたびにコンフリクトとレビュー負担を増やし、エージェントが全体を
読み切れなくなる。3,000 行の上限では 1,000〜2,000 行規模の肥大化が放置されたため、上限を
500 行に引き下げて分割を促す（#570）。

直し方: ファイルを分割する（test module・型・impl を別ファイルへ）。上限の引き上げや
例外登録では解消しない。
"""

import os
from pathlib import Path

from tools.checks.common import ROOT

# 走査しないディレクトリ（生成物・外部コード）。
FILE_LENGTH_SKIP = {"target", "vendor", "node_modules", ".git"}
# Rust ファイルの行数上限。例外は設けない（超過は分割で解消する）。
FILE_LENGTH_LIMIT = 500


def file_length_errors(sizes, limit):
    """行数が上限を超えるファイルを列挙する。"""
    return [
        f"{name}: {lines} 行は上限 {limit} 行を超える（ファイルを分割する）"
        for name, lines in sorted(sizes.items())
        if lines > limit
    ]


def rust_line_counts(root=ROOT):
    """リポジトリ内の Rust ファイルの行数（生成物・vendor を除く）。"""
    sizes = {}
    for directory, dirnames, filenames in os.walk(root):
        dirnames[:] = [name for name in dirnames if name not in FILE_LENGTH_SKIP]
        for name in filenames:
            if not name.endswith(".rs"):
                continue
            path = Path(directory) / name
            relative = path.relative_to(root).as_posix()
            text = path.read_text(encoding="utf-8")
            sizes[relative] = len(text.splitlines())
    return sizes


def check_file_length(root=ROOT):
    """Rust ファイルの行数を `FILE_LENGTH_LIMIT` と比較する。"""
    return file_length_errors(rust_line_counts(root), FILE_LENGTH_LIMIT)
