"""Desktop の Layout 契約（旧 API・Layout 内部表現・Feature 境界）。

旧 Layout / Zone の識別子と、Feature から Layout 内部表現・viewport・user-agent・
dialog・スクロールへ直接触る経路を検出する。コメントと文字列リテラルは履歴や文言を
含み得るため、識別子の検査は Rust のコードだけを対象にする。

直し方: 旧 API は共通 Layout API（`client/shell/src/layout.rs`）へ、Feature の共通操作は
client 側の wrapper（`scroll_viewport`・DocumentClient など）へ寄せる。
"""

import re

from tools.checks.common import ROOT, strip_rust_comments

OLD_DESKTOP_LAYOUT = {
    "TabGroup", "TabGroupId", "PanelPosition", "LayoutNode", "SplitDirection",
    "DropZone", "has_variable_splits", "group_for_tab", "leaf_group_ids",
    "focused_group", "source_group", "group_bounds", "open_group_tab",
    "panel_position", "panel_position_name", "toggle_panel", "request_panel_open",
    "ToggleBottomPanel", "toggle_bottom_panel",
    "select_panel_tab_in_group", "close_panel_tab_in_group", "transfer_tab_to_group",
}

OLD_ZONE_METHODS = {"open_panel", "close_panel", "request_panel_open_with_duration", "panel_contributions", "set_panel_active_view"}


def rust_identifiers(text):
    # 文字列・コメントは履歴用データを含み得るため、コード中の識別子のみ検査する。
    token = re.compile(r'//[^\n]*|/\*[\s\S]*?\*/|r(\#*)"[\s\S]*?"\1|"(?:\\.|[^"\\])*"|[A-Za-z_][A-Za-z_0-9]*')
    return [match.group() for match in token.finditer(text)
            if re.fullmatch(r'[A-Za-z_][A-Za-z_0-9]*', match.group())]


def is_feature_path(path, root=ROOT):
    """Feature 実装の path か。external-extensions/<name>-ui/ と client/terminal-ui/ も Feature として扱う。"""
    if "/features/" in path.as_posix():
        return True
    try:
        relative = path.resolve().relative_to(root.resolve()).as_posix()
    except ValueError:
        return False
    parts = relative.split("/")
    if len(parts) >= 2 and parts[0] == "external-extensions" and parts[1].endswith("-ui"):
        return True
    # バンドル拡張 Terminal の client 側 ui は client/terminal-ui/ へ移した（#461）。
    return len(parts) >= 3 and parts[:2] == ["client", "terminal-ui"]


def check_desktop_layout(root=ROOT):
    errors = []
    # Desktop の entry は apps/ 側にもあるため、Layout の旧識別子は両方から検査する。
    sources = [root / "apps", root / "client", root / "tools", root / "external-extensions"]
    for path in (path for source in sources if source.exists() for path in source.rglob("*.rs")):
        text = path.read_text(encoding="utf-8")
        identifiers = set(rust_identifiers(text))
        for name in sorted(identifiers & OLD_DESKTOP_LAYOUT):
            errors.append(f"{path.relative_to(root)}: 旧Desktop Layout識別子 {name}")
        code_text = strip_rust_comments(text)
        for name in OLD_ZONE_METHODS:
            if re.search(rf"\bfn\s+{name}\s*\([^)]*\bZonePosition\b", code_text, re.S):
                errors.append(f"{path.relative_to(root)}: Zone操作の旧Panel名 {name}")
        if re.search(r"\bstruct\s+PanelHost\s*\{[^}]*\bposition\s*:", code_text, re.S):
            errors.append(f"{path.relative_to(root)}: PanelHostへのZone所属の二重保持は禁止")
        if is_feature_path(path, root) and identifiers & {"PanelLayout", "ZonePolicy", "Arrangement"}:
            errors.append(f"{path.relative_to(root)}: FeatureからLayout内部表現へ依存")
        if is_feature_path(path, root) and re.search(
            r"\bviewport_size\s*\(|\buser_agent\b|navigator\.userAgent", code_text
        ):
            errors.append(
                f"{path.relative_to(root)}: Featureからviewport・user-agentへ依存（共通wrapperを使う）"
            )
        if is_feature_path(path, root) or path.name == "root.rs":
            if re.search(r"\bfile_dialog\s*\(\s*\)", code_text):
                errors.append(
                    f"{path.relative_to(root)}: Dialog を直接呼ぶ（DocumentClient の wrapper を使う）"
                )
        if is_feature_path(path, root):
            if re.search(r"\.overflow_(y_)?scroll\s*\(\s*\)", code_text):
                errors.append(
                    f"{path.relative_to(root)}: Featureがスクロールを直接組む（scroll_viewport を使う）"
                )
        if "/shell/main/" in path.as_posix() and identifiers & {"PanelLayout", "ZonePolicy", "Arrangement"}:
            errors.append(f"{path.relative_to(root)}: 描画・操作からLayout内部表現へ依存")
        if ("/shell/" in path.as_posix() and "/main/header/" not in path.as_posix()
                or path.as_posix().endswith("/state/src/lib.rs")):
            for name in ("main-panel", "left-panel", "right-panel", "bottom-panel"):
                if re.search(rf'"{name}"', code_text):
                    errors.append(f"{path.relative_to(root)}: 旧Zone保存識別子 {name}")
    shell_mod = root / "client/shell/src/lib.rs"
    if shell_mod.exists():
        module_text = shell_mod.read_text(encoding="utf-8")
        for module in ("panel_layout", "zone_policy", "zone"):
            if re.search(rf'\bpub\s*(?:\([^)]*\))?\s+mod\s+{module}\s*;', module_text):
                errors.append(f"{shell_mod.relative_to(root)}: {module} の公開は禁止")
    return errors
