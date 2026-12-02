"""同梱拡張の入力 manifest を発見し、package 作成を検証する。"""

from __future__ import annotations

import json
from pathlib import Path
import tempfile

from tools.extensions.package import package

# repository 内で同梱拡張の宣言を探す source 根。バンドル拡張（Host と一緒に配布される
# 拡張）の宣言は Host 側の `host/bundled/<name>/` に置き（#462）、切り離し可能な拡張は
# `external-extensions/<name>/` に置く。
BUNDLED_SOURCES = ("external-extensions", "host/bundled")


def bundled_roots(repository: Path) -> list[Path]:
    return [repository / name for name in BUNDLED_SOURCES]


def check(*roots: Path) -> list[str]:
    discovered = []
    ids = set()
    with tempfile.TemporaryDirectory(prefix="lapis-extensions-") as temporary:
        output = Path(temporary)
        for root in roots:
            if not root.is_dir():
                raise ValueError(f"拡張ディレクトリがありません: {root}")
            for directory in sorted(root.iterdir()):
                if directory.is_symlink():
                    raise ValueError(f"拡張ディレクトリに symlink は使えません: {directory}")
                manifest = directory / "extension.json"
                if not directory.is_dir():
                    continue
                if manifest.is_symlink():
                    raise ValueError(f"拡張の定義に symlink は使えません: {manifest}")
                if not manifest.exists():
                    continue
                if manifest.stat().st_size > 1024 * 1024:
                    raise ValueError(f"拡張の定義が不正または大きすぎます: {manifest}")
                data = json.loads(manifest.read_text(encoding="utf-8"))
                identifier = data.get("id") if isinstance(data, dict) else None
                if not isinstance(identifier, str) or not identifier:
                    raise ValueError(f"拡張 ID がありません: {manifest}")
                if identifier in ids:
                    raise ValueError(f"拡張 ID が重複しています: {identifier}")
                ids.add(identifier)
                package(directory, output / f"{len(discovered)}.lapis", seed=None, key_id=None)
                discovered.append(identifier)
    return discovered


def main() -> None:
    root = Path(__file__).resolve().parents[2]
    print(json.dumps(check(*bundled_roots(root)), ensure_ascii=False))


if __name__ == "__main__":
    main()
