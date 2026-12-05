"""テストで cargo metadata を組み立てる最小の生成器。"""

from tools.checks.common import ROOT


def package(name, path, dependencies=(), root=ROOT):
    return {"name": name, "id": name, "manifest_path": str(root / path / "Cargo.toml"),
            "dependencies": [{"name": dependency} for dependency in dependencies]}


def workspace(*entries, root=ROOT):
    """`(package 名, crate のディレクトリ)` から workspace metadata を組み立てる。"""
    return {"workspace_members": [name for name, _ in entries],
            "packages": [package(name, path, root=root) for name, path in entries]}
