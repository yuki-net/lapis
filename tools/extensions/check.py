"""同梱拡張の入力 manifest を発見し、package 作成を検証する。"""

from __future__ import annotations

import json
from pathlib import Path
import tempfile

from tools.extensions.package import package, validate_manifest

# repository 内で同梱拡張の宣言を探す source 根。バンドル拡張（Host と一緒に配布される
# 拡張）の宣言は Host 側の `host/bundled/<name>/` に置き（#462）、切り離し可能な拡張は
# `external-extensions/<name>/` に置く。
BUNDLED_SOURCES = ("external-extensions", "host/bundled")

# stage.py と同じ 3 通り。実行コードを持つ拡張は image のビルド前なので、
# ここでは manifest だけを検証し、package 化は stage に任せる。
MANIFESTS = ("extension.json", "component/extension.json", "native/extension.json")


def bundled_roots(repository: Path) -> list[Path]:
    return [repository / name for name in BUNDLED_SOURCES]


def manifest_of(directory: Path) -> Path | None:
    present = [directory / name for name in MANIFESTS if (directory / name).exists()]
    for manifest in present:
        if manifest.is_symlink() or manifest.parent.is_symlink():
            raise ValueError(f"拡張の定義に symlink は使えません: {manifest}")
    if len(present) > 1:
        raise ValueError(f"拡張の定義が複数あります: {directory}")
    return present[0] if present else None


def check(*roots: Path) -> list[str]:
    discovered = []
    ids = set()
    with tempfile.TemporaryDirectory(prefix="snowfairy-extensions-") as temporary:
        output = Path(temporary)
        for root in roots:
            if not root.is_dir():
                raise ValueError(f"拡張ディレクトリがありません: {root}")
            for directory in sorted(root.iterdir()):
                if directory.is_symlink():
                    raise ValueError(f"拡張ディレクトリに symlink は使えません: {directory}")
                if not directory.is_dir():
                    continue
                manifest = manifest_of(directory)
                if manifest is None:
                    continue
                if manifest.stat().st_size > 1024 * 1024:
                    raise ValueError(f"拡張の定義が不正または大きすぎます: {manifest}")
                data = json.loads(manifest.read_text(encoding="utf-8"))
                validate_manifest(data)
                identifier = data["id"]
                if not identifier:
                    raise ValueError(f"拡張 ID がありません: {manifest}")
                if identifier in ids:
                    raise ValueError(f"拡張 ID が重複しています: {identifier}")
                ids.add(identifier)
                # 直下 manifest + native-build.json は native image を stage 時に
                # ビルドするため、ここでは package を作らない。
                if manifest.parent == directory and not (directory / "native-build.json").exists():
                    package(directory, output / f"{len(discovered)}.snowfairy", seed=None, key_id=None)
                discovered.append(identifier)
    return discovered


def main() -> None:
    root = Path(__file__).resolve().parents[2]
    print(json.dumps(check(*bundled_roots(root)), ensure_ascii=False))


if __name__ == "__main__":
    main()
