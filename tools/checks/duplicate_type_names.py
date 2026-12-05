"""crate（および統合 crate 内の module）をまたぐ同名の公開型。

同名の公開型が複数箇所にあると、参照が曖昧になり読み手が取り違える。crate の
同一性は package 名で判定し、`external-extensions/*/contract` のようにディレクトリ名が
重複する構成でも別 crate として扱う。

直し方: どちらかの型の名前を役割が分かる名前に変える（`Shared` のような総称を避ける）。
"""

import re

from tools.checks.common import ROOT

# インデントされた mod 内の定義も検査する（行頭の pub だけでなく）。
PUBLIC_TYPE = re.compile(r"^[ \t]*pub[ \t]+(?:struct|enum|trait)[ \t]+([A-Za-z_][A-Za-z0-9_]*)", re.M)

# 複数の旧 crate をモジュールへ統合した crate。同名公開型の検査を crate 単位から
# モジュール単位へ広げ、統合前の crate 境界と同じ安全網を保つ（#493）。
MODULE_SCOPED_CRATES = {"protocol-types", "protocol-wire"}


def crate_root_of(path, root):
    directory = path.parent
    while directory != root and not (directory / "Cargo.toml").exists():
        directory = directory.parent
    return directory


def crate_name_of(path, root):
    """crate の同一性は package 名で判定する。

    `external-extensions/*/contract` のようにディレクトリ名が重複するため、ディレクトリ名では
    別 crate の型を同じ crate のものとして扱ってしまう。
    """
    directory = crate_root_of(path, root)
    manifest = directory / "Cargo.toml"
    if manifest.exists():
        match = re.search(r'^name\s*=\s*"([^"]+)"', manifest.read_text(encoding="utf-8"), re.M)
        if match:
            return match.group(1)
    return directory.name


def definition_scope(path, root):
    """公開型の定義箇所。統合 crate だけ crate 内のモジュールまで区別する。"""
    crate = crate_name_of(path, root)
    if crate not in MODULE_SCOPED_CRATES:
        return crate
    try:
        relative = path.relative_to(crate_root_of(path, root) / "src")
    except ValueError:
        return crate
    parts = list(relative.with_suffix("").parts)
    if parts and parts[-1] == "mod":
        parts.pop()
    if parts and parts[0] == "lib":
        parts.pop(0)
    return "::".join([crate, *parts]) if parts else crate


def check_duplicate_type_names(root=ROOT):
    source = root / "apps", root / "host", root / "protocol", root / "external-extensions", root / "client", root / "tools"
    found = {}
    for base in source:
        if not base.exists():
            continue
        for path in base.rglob("*.rs"):
            posix = path.as_posix()
            if "/target/" in posix or "/vendor/" in posix:
                continue
            text = path.read_text(encoding="utf-8")
            scope = definition_scope(path, root)
            for match in PUBLIC_TYPE.finditer(text):
                found.setdefault(match.group(1), set()).add(scope)

    errors = []
    for name, scopes in sorted(found.items()):
        if len(scopes) < 2:
            continue
        errors.append(
            f"公開型 {name} が複数の定義箇所で定義されている: {', '.join(sorted(scopes))}"
        )
    return errors
