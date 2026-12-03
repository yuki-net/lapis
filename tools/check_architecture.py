"""Cargo metadata に基づく内部依存の検査。"""
import json
import os
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]

# 行数上限の検査で走査しないディレクトリ（生成物・外部コード）。
FILE_LENGTH_SKIP = {"target", "vendor", "node_modules", ".git"}
# external-extensions/<機能>-<役割>/ の役割接尾辞とその層。
# 未登録の役割は layer() がエラーにする（暗黙に models へ倒さない）。
EXTENSION_ROLES = {
    "contract": "extension_contract", "renderer": "models", "portable-renderer": "models",
    "logic": "runtime", "host": "runtime",
    "adapter": "infrastructure", "native": "infrastructure",
    "ui": "ui", "state": "client_state",
}
# 領域と crate 名プレフィックスの対応（docs/specs/architecture.md の配置・命名規則）。
AREA_PREFIXES = {
    "apps": "app",
    "client": "client",
    "host": "host",
    "protocol": "protocol",
    "external-extensions": "ext",
    "tools": "tool",
}
# クレートの層。キーは `<領域>/<フォルダ名>`（領域直下 1 階層）。
# 未登録のクレートは層を持たないものとして扱い、暗黙の既定層へは倒さない。
CRATE_LAYERS = {
    "apps": {
        "desktop": "desktop_entry",
        "launcher": "desktop_launcher",
        "persistence": "desktop_persistence",
        "web-wasm": "web_entry",
    },
    "client": {
        "core": "client_core",
        "runtime": "client_runtime",
        "shell": "client_shell",
        "state": "client_state",
        "terminal-state": "client_state",
        "terminal-ui": "ui",
        "ui": "ui",
        "ui-kit": "ui_kit",
    },
    # Host の正規状態は runtime、拡張の実行と OS に触れる実装は infrastructure、
    # 認証・wire・ページ配信は transport。
    "host": {
        "app": "host",
        "extension-runtime": "infrastructure",
        "extensions-entry": "infrastructure",
        "local-process": "infrastructure",
        "local-terminal": "infrastructure",
        "platform": "infrastructure",
        "remote": "transport",
        "runtime": "runtime",
        "web": "transport",
    },
    # アプリ共通の値・規則・port と拡張の公開契約は models、transport 契約は protocol。
    "protocol": {
        "extension-api": "models",
        "terminal-renderer": "models",
        "types": "models",
        "wire": "protocol",
    },
}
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


def strip_rust_comments(text):
    """Rustの行コメントとブロックコメントを空白に置き換えたテキストを返す。文字列リテラルは維持する。"""
    text = re.sub(r'/\*[\s\S]*?\*/', '', text)
    text = re.sub(r'//[^\n]*', '', text)
    return text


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
ALLOWED = {
    "models": {"models"},
    # 拡張の契約は、その拡張を使う層（Host 実装・Client 状態・UI）だけが参照できる。
    # protocol/wire のような共有契約からは参照できない（#491 の境界）。
    "extension_contract": {"extension_contract", "models"},
    "protocol": {"protocol", "models"},
    "application": {"application", "models"},
    "runtime": {"runtime", "application", "models", "protocol"},
    "infrastructure": {"infrastructure", "application", "runtime", "models", "extension_contract"},
    "transport": {"transport", "runtime", "protocol", "models", "client_core"},
    "host": {"host", "runtime", "application", "infrastructure", "transport", "models", "protocol"},
    "ui": {"ui", "client_shell", "client_runtime", "ui_kit", "client_state", "models", "protocol", "extension_contract"},
    "client_state": {"client_state", "models", "protocol", "client_core", "extension_contract"},
    "desktop_persistence": {"desktop_persistence", "client_state", "models"},
    "desktop_entry": {"desktop_entry", "ui", "client_state", "client_runtime", "client_shell", "ui_kit", "desktop_persistence", "desktop_launcher", "host", "runtime", "application", "infrastructure", "transport", "models", "protocol", "extension_contract"},
    "desktop_launcher": {"desktop_launcher"},
    "web_entry": {"web_entry", "ui", "client_state", "models", "protocol", "client_core", "extension_contract"},
    "client_core": {"client_core", "models", "protocol"},
    "ui_kit": {"ui_kit", "models", "protocol"},
    "client_runtime": {"client_runtime", "client_state", "ui_kit", "models", "protocol", "extension_contract"},
    "client_shell": {"client_shell", "ui_kit", "client_state", "models", "protocol", "extension_contract"},
}

# OS API を直接持たない Client 共通層。ネイティブ window 操作は Desktop entry
# （apps/desktop）が所有し、client-shell は adapter 経由でだけ使う（#495）。
CLIENT_OS_FREE_LAYERS = {"client_shell", "client_runtime", "client_state", "client_core", "ui_kit"}
CLIENT_OS_DEPENDENCIES = {"windows", "raw-window-handle"}


def crate_directory(manifest, root):
    """crate のディレクトリ（root からの相対 posix path）。"""
    return Path(manifest).resolve().parent.relative_to(root.resolve()).as_posix()


def crate_location(relative):
    """`<領域>/<フォルダ名>` を返す。領域直下 1 階層でない crate は `(None, None)`。"""
    parts = relative.split("/")
    return (parts[0], parts[1]) if len(parts) == 2 else (None, None)


def layer(manifest, root):
    relative = crate_directory(manifest, root)
    area, folder = crate_location(relative)
    if area == "external-extensions":
        # 拡張は `<拡張名>-<役割>` のフォルダ名で層を決める。
        # Host 状態サービスは runtime、OS に触れる実装は infrastructure として扱い、
        # 拡張の中にあっても層の意味を変えない。
        for role, layer_name in EXTENSION_ROLES.items():
            if folder == role or folder.endswith("-" + role):
                return layer_name
        raise ValueError(f"未登録の拡張ディレクトリ: {relative}（EXTENSION_ROLES に登録するか crate を置かない）")
    layer_name = CRATE_LAYERS.get(area, {}).get(folder)
    if layer_name is None:
        raise ValueError(f"未分類の workspace crate: {relative}")
    return layer_name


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
    """crate、および統合 crate 内のモジュールをまたいだ同名の公開型を検出する。"""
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


# 例外キー `A -> B` は crate 全体、`A -> B::module` は B 内の module だけを許可する。
MODULE_EXCEPTION = re.compile(r"^(?P<edge>.+ -> [A-Za-z0-9_-]+)::(?P<module>[A-Za-z_][A-Za-z0-9_:]*)$")


def module_reference_errors(name, target, module, packages, root=ROOT):
    """例外で許可した module 以外を参照していないか、crate のソースを走査する。

    完全修飾された `target::module` 参照と `use target as alias` の別名を検査する。
    波括弧を使った import は対象外だが、直接参照が増えた時点で検出できる。
    """
    manifest = Path(packages[name]["manifest_path"])
    directory = manifest.parent
    if not directory.exists():
        return [f"{name}: 例外の検査対象 crate が見つからない（{manifest}）"]
    errors = []
    for path in directory.rglob("*.rs"):
        posix = path.as_posix()
        if "/target/" in posix or "/vendor/" in posix:
            continue
        text = strip_rust_comments(path.read_text(encoding="utf-8"))
        text = re.sub(r'r(#*)".*?"\1|"(?:\\.|[^"\\])*"', "", text, flags=re.S)
        # Cargo の package 名はハイフンを含むが、Rust の crate 識別子は
        # アンダースコアになる。両方を参照名として検査する。
        identifier = target.replace("-", "_")
        aliases = {identifier}
        aliases.update(
            re.findall(rf"\buse\s+{re.escape(identifier)}\s+as\s+([A-Za-z_][A-Za-z0-9_]*)", text)
        )
        for alias in aliases:
            pattern = re.compile(rf"\b{re.escape(alias)}\s*::\s*([A-Za-z_][A-Za-z0-9_:]*)")
            for match in pattern.finditer(text):
                reference = match.group(1).rstrip(":")
                if reference == module or reference.startswith(module + "::"):
                    continue
                errors.append(
                    f"{path.relative_to(root)}: {name} は {target}::{module} だけを参照できる"
                    f"（{target}::{reference} を参照している）"
                )
    return errors


# 共通型領域（protocol/）は表示言語データを所有しない（#521）。
# 文言の所有者は `client-ui-kit` で、外部拡張は自分の pack を持つ。
COMMON_TYPE_AREA = "protocol"
# 言語リソース（`assets/locales`）への path リテラル。ディレクトリごと列挙する
# `read_dir("assets/locales")` も同じ経路なので、`locales` の直後が区切りか終端なら拾う。
LANGUAGE_RESOURCE = re.compile(r'"[^"\n]*locales(?:/|")')
# 言語パックの埋め込み。文言は private なので `LocalePack::from_json` が唯一の入口になる。
# 引数が埋め込みデータ（リテラル・`include_str!` / `include_bytes!`・それらを束ねた
# ローカル定義）なら埋め込みとみなし、呼び出し側から受け取った値の検証は許す。
LANGUAGE_PACK_CALL = re.compile(
    r'\bLocalePack\s*::\s*from_json\s*\(\s*&?\s*'
    r'(?:(?P<literal>r?#{0,2}")|(?P<name>[A-Za-z_][A-Za-z0-9_]*))'
)
INCLUDED_DATA = re.compile(
    r'\b(?:const|static|let)\s+(?:mut\s+)?([A-Za-z_][A-Za-z0-9_]*)[^=;\n]*='
    r'\s*include_(?:str|bytes)!'
)


def embeds_language_pack(text):
    """ローカルの埋め込みデータを `LocalePack::from_json` に渡していないか。"""
    embedded = {"include_str", "include_bytes"} | set(INCLUDED_DATA.findall(text))
    return any(
        match.group("literal") or match.group("name") in embedded
        for match in LANGUAGE_PACK_CALL.finditer(text)
    )


def language_data_errors(name, directory, root):
    """共通型領域の crate が表示言語データを読み込み・埋め込んでいないか検査する。"""
    errors = []
    for path in directory.rglob("*.rs"):
        text = strip_rust_comments(path.read_text(encoding="utf-8"))
        source = path.relative_to(root)
        if LANGUAGE_RESOURCE.search(text):
            errors.append(
                f"{source}: {name} は言語リソースを直接読み込めない"
                "（文言は client-ui-kit が所有する）"
            )
        if embeds_language_pack(text):
            errors.append(
                f"{source}: {name} は言語パックのデータを埋め込めない"
                "（文言は client-ui-kit が所有する）"
            )
    return errors


def check(metadata, exceptions, root=ROOT):
    members = set(metadata["workspace_members"])
    packages = {item["name"]: item for item in metadata["packages"] if item["id"] in members}
    errors = []
    layers = {}
    locations = {}
    used = set()
    module_exceptions = {}
    for key in exceptions:
        match = MODULE_EXCEPTION.match(key)
        if match is not None:
            module_exceptions.setdefault(match.group("edge"), []).append(
                (key, match.group("module"))
            )
    for name, package in packages.items():
        try:
            locations[name] = crate_directory(package["manifest_path"], root)
            layers[name] = layer(package["manifest_path"], root)
        except ValueError as error:
            errors.append(str(error))
    for name, package in packages.items():
        for dependency in package["dependencies"]:
            target = dependency["name"]
            if target not in packages:
                if layers.get(name) in CLIENT_OS_FREE_LAYERS and target in CLIENT_OS_DEPENDENCIES:
                    errors.append(f"{name} -> {target}: Client 共通基盤の OS 固有依存")
                if layers.get(name) in {"models", "protocol", "client_core", "application", "runtime", "infrastructure", "transport", "host", "client_state", "desktop_persistence"} and target in {"gpui", "rfd"}:
                    errors.append(f"{name} -> {target}: Client 固有依存")
                continue
            if name not in layers or target not in layers:
                continue
            edge = f"{name} -> {target}"
            if layers[target] not in ALLOWED[layers[name]]:
                if edge in exceptions and exceptions[edge].strip():
                    used.add(edge)
                elif module_exceptions.get(edge):
                    for key, module in module_exceptions[edge]:
                        if not exceptions[key].strip():
                            continue
                        errors.extend(
                            module_reference_errors(name, target, module, packages, root)
                        )
                        used.add(key)
                else:
                    errors.append(f"{edge}: {layers[name]} から {layers[target]} への禁止依存")
    # 共通型領域の翻訳データ分離（#521）を、層の禁止依存と同じ並びで検査する。
    for name, relative in locations.items():
        area, _ = crate_location(relative)
        if area == COMMON_TYPE_AREA:
            errors.extend(
                language_data_errors(
                    name, Path(packages[name]["manifest_path"]).parent, root
                )
            )
    for edge in set(exceptions) - used:
        errors.append(f"不要または無効な例外: {edge}")
    return errors


def read_file_length_baseline(path=None):
    """`tools/lints/baseline.json` から上限と既存違反を読む。"""
    path = Path(path) if path is not None else ROOT / "tools/lints/baseline.json"
    data = json.loads(path.read_text(encoding="utf-8"))
    limit = data.get("limit")
    files = data.get("files")
    if not isinstance(limit, int) or limit <= 0:
        raise ValueError(f"{path}: limit は正の整数で指定する")
    if not isinstance(files, dict) or not all(
        isinstance(lines, int) for lines in files.values()
    ):
        # JSON の object の key は常に文字列なので、key の isinstance は検査しない。
        raise ValueError(f"{path}: files は path -> 行数の object で指定する")
    return limit, files


def file_length_errors(sizes, baseline, limit):
    """行数の上限と baseline のラチェットを判定する。

    - 上限超過の新規ファイルはエラー（baseline への記録は人間の判断）
    - baseline より増えたらエラー
    - baseline より減ったら、baseline を下げるまでエラー（ラチェット）
    - 上限以下になったファイルは baseline から削除する
    """
    errors = []
    for name, lines in sorted(sizes.items()):
        recorded = baseline.get(name)
        if lines > limit:
            if recorded is None:
                errors.append(
                    f"{name}: {lines} 行は上限 {limit} 行を超える"
                    "（分割するか、人間が tools/lints/baseline.json に記録する）"
                )
            elif lines > recorded:
                errors.append(f"{name}: {recorded} 行 -> {lines} 行に増えた（上限 {limit} 行）")
            elif lines < recorded:
                errors.append(
                    f"{name}: {recorded} 行 -> {lines} 行に減った。"
                    f"tools/lints/baseline.json を {lines} に下げる"
                )
        elif recorded is not None:
            errors.append(
                f"{name}: 上限 {limit} 行以下になったので tools/lints/baseline.json から削除する"
            )
    for name in sorted(set(baseline) - set(sizes)):
        errors.append(f"{name}: tools/lints/baseline.json にあるがファイルが無い")
    return errors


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


def check_file_length(root=ROOT, baseline_path=None):
    """`tools/lints/baseline.json` を基準に、Rust ファイルの行数を検査する。"""
    limit, baseline = read_file_length_baseline(
        baseline_path if baseline_path is not None else Path(root) / "tools/lints/baseline.json"
    )
    return file_length_errors(rust_line_counts(root), baseline, limit)


# `#[path = "..."]` の属性。値に `..` があれば crate の外への直接参照。
DIRECT_PATH_MODULE = re.compile(r'#\s*\[\s*path\s*=\s*"([^"]*)"')


def check_direct_path_modules(root=ROOT):
    """crate 外のソースを `#[path]` で読み込む直接パス参照を検出する。

    同一 crate 内の module 振り分け（`..` を含まない相対 path）は許す。
    他 crate のソースを `#[path]` で読み込む参照は、crate として接続する。
    """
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
