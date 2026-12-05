"""クレートの配置（領域直下 1 階層）と命名（`<領域プレフィックス>-<フォルダ名>`）。

`tools/architecture-exceptions.json` の例外は package 名の規約だけを緩める。入れ子と
未登録領域は層を決められないため例外にできない。

直し方:
- 入れ子・中間階層の crate は領域直下へ移す
- 命名は `<領域プレフィックス>-<フォルダ名>` に合わせる（移行中は例外に理由を書く）
- 規約に合った crate に残った例外は削除する
"""

from tools.checks.common import ROOT, crate_directory, crate_location

# 領域と crate 名プレフィックスの対応（docs/specs/architecture.md の配置・命名規則）。
AREA_PREFIXES = {
    "apps": "app",
    "client": "client",
    "host": "host",
    "protocol": "protocol",
    "external-extensions": "ext",
    "tools": "tool",
}


def check_crate_layout(metadata, exceptions=None, root=ROOT):
    """クレートの入れ子・中間階層と、領域プレフィックス命名を一括で検査する。

    例外はキーを crate のディレクトリ（`<領域>/<フォルダ名>`）とする登録で、package 名の
    規約だけを緩める。入れ子と未登録領域は層を決められないため例外にできない。
    使われなくなった登録が残っていれば、ルールが形骸化するためエラーにする。
    """
    exceptions = exceptions or {}
    members = set(metadata["workspace_members"])
    errors = []
    used = set()
    for package in metadata["packages"]:
        if package["id"] not in members:
            continue
        relative = crate_directory(package["manifest_path"], root)
        area, folder = crate_location(relative)
        prefix = AREA_PREFIXES.get(area)
        if area is None:
            errors.append(f"{relative}: クレートは領域直下 1 階層に置く（入れ子・中間階層は禁止）")
            continue
        if prefix is None:
            errors.append(
                f"{relative}: 未登録の領域 {area}（AREA_PREFIXES に crate 名プレフィックスを登録する）"
            )
            continue
        expected = f"{prefix}-{folder}"
        if package["name"] == expected:
            continue
        if exceptions.get(relative, "").strip():
            used.add(relative)
            continue
        errors.append(f"{relative}: crate 名 {package['name']} が規約（{expected}）と一致しない")
    for key in sorted(set(exceptions) - used):
        errors.append(f"不要または無効な例外: {key}")
    return errors
