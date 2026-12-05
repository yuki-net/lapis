"""crate 外のソースを `#[path]` で読み込む直接パス参照。

同一 crate 内の module 振り分け（`..` を含まない相対 path）は許す。他 crate のソースを
`#[path]` で読み込む参照は、crate 境界を飛び越えて型・依存を共有してしまう。

直し方: 他 crate のソースは `#[path]` で読まず、crate として接続する（公開 API を経由する）。
"""

import re

from tools.checks.common import ROOT

# `#[path = "..."]` の属性。値に `..` があれば crate の外への直接参照。
DIRECT_PATH_MODULE = re.compile(r'#\s*\[\s*path\s*=\s*"([^"]*)"')


def check_direct_path_modules(root=ROOT):
    errors = []
    for base in (root / "apps", root / "host", root / "protocol",
                 root / "external-extensions", root / "client", root / "tools"):
        if not base.exists():
            continue
        for path in base.rglob("*.rs"):
            posix = path.as_posix()
            if "/target/" in posix or "/vendor/" in posix or "/node_modules/" in posix:
                continue
            for line in path.read_text(encoding="utf-8").splitlines():
                match = DIRECT_PATH_MODULE.search(line)
                if match is None:
                    continue
                value = match.group(1).replace("\\", "/")
                if ".." in value.split("/"):
                    errors.append(
                        f"{path.relative_to(root)}: crate 外への #[path] 参照（{match.group(1)}）。"
                        "他 crate のソースは #[path] で読まず、crate として接続する"
                    )
    return errors
