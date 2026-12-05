"""アーキテクチャ検査の入口。

検査の実装と単体テストは `tools/checks/` に 1 検査 1 ファイルで置く。ここは呼び出しと
エラー集約だけを持ち、検査ロジックを足さない。
"""

import json
import subprocess
import sys
from pathlib import Path

# `python tools/check_architecture.py` は tools/ を sys.path の先頭に置くだけなので、
# `tools.checks` を参照できるようリポジトリ root を足す。
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from tools.checks.common import ROOT
from tools.checks.crate_layout import check_crate_layout
from tools.checks.dependency import check
from tools.checks.desktop_layout import check_desktop_layout
from tools.checks.direct_path_modules import check_direct_path_modules
from tools.checks.duplicate_type_names import check_duplicate_type_names
from tools.checks.file_length import check_file_length

def split_exceptions(exceptions):
    """依存例外（`A -> B`）と、配置・命名例外（crate のディレクトリ）に分ける。"""
    dependency = {}
    layout = {}
    for key, reason in exceptions.items():
        if " -> " in key:
            dependency[key] = reason
        else:
            layout[key] = reason
    return dependency, layout


def main():
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--no-deps", "--format-version", "1",
    ], cwd=ROOT))
    exceptions = json.loads((ROOT / "tools/architecture-exceptions.json").read_text(encoding="utf-8"))
    dependency_exceptions, layout_exceptions = split_exceptions(exceptions)
    errors = (
        check(metadata, dependency_exceptions)
        + check_crate_layout(metadata, layout_exceptions)
        + check_desktop_layout()
        + check_duplicate_type_names()
        + check_direct_path_modules()
        + check_file_length()
    )
    if errors:
        print("\n".join(errors), file=sys.stderr)
        return 1
    print(f"Architecture OK ({len(metadata['workspace_members'])} crates, {len(exceptions)} explicit exceptions)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
