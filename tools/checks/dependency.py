"""層（layer）の依存方向と、共通型領域の言語データ分離。

Cargo metadata から crate の層を決め、`ALLOWED` に無い層への依存を禁止する。層は
`<領域>/<フォルダ名>` で決まり、未登録の crate・拡張の役割は暗黙の既定層へ倒さず
エラーにする（層を決められない依存は検査できないため）。

直し方:
- 禁止依存は逆向きにせず、共有する契約を models / protocol へ移して参照させる
- 例外は `tools/architecture-exceptions.json` の `A -> B`（または `A -> B::module`）
  だけ。使われなくなった例外は残すと抜け道になるためエラーにする
"""

import re
from pathlib import Path

from tools.checks.common import ROOT, crate_directory, crate_location, strip_rust_comments

# external-extensions/<機能>-<役割>/ の役割接尾辞とその層。
# 未登録の役割は layer() がエラーにする（暗黙に models へ倒さない）。
EXTENSION_ROLES = {
    "contract": "extension_contract", "renderer": "models", "portable-renderer": "models",
    "logic": "runtime", "host": "runtime",
    "adapter": "infrastructure", "native": "infrastructure",
    "ui": "ui", "state": "client_state",
}

# クレートの層。キーは `<領域>/<フォルダ名>`（領域直下 1 階層）。
# 未登録のクレートは層を持たないものとして扱い、暗黙の既定層へは倒さない。
CRATE_LAYERS = {
    "apps": {
        "desktop": "desktop_entry",
        # 導入する外部拡張の Client 実装の組み立て。entry の代わりに ext-* を参照する。
        "extensions": "app_extensions",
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
    "desktop_entry": {"desktop_entry", "app_extensions", "ui", "client_state", "client_runtime", "client_shell", "ui_kit", "desktop_persistence", "desktop_launcher", "host", "runtime", "application", "infrastructure", "transport", "models", "protocol", "extension_contract"},
    "desktop_launcher": {"desktop_launcher"},
    # 外部拡張の Client 実装の組み立て。UI の継ぎ目と拡張の契約だけを参照し、
    # Host の実装や wire 契約へは依存しない（#576）。
    "app_extensions": {"app_extensions", "ui", "client_state", "client_runtime", "client_shell", "ui_kit", "models", "protocol", "extension_contract"},
    "web_entry": {"web_entry", "app_extensions", "ui", "client_state", "models", "protocol", "client_core", "extension_contract"},
    "client_core": {"client_core", "models", "protocol"},
    "ui_kit": {"ui_kit", "models", "protocol"},
    "client_runtime": {"client_runtime", "client_state", "ui_kit", "models", "protocol", "extension_contract"},
    "client_shell": {"client_shell", "ui_kit", "client_state", "models", "protocol", "extension_contract"},
}

# OS API を直接持たない Client 共通層。ネイティブ window 操作は Desktop entry
# （apps/desktop）が所有し、client-shell は adapter 経由でだけ使う（#495）。
CLIENT_OS_FREE_LAYERS = {"client_shell", "client_runtime", "client_state", "client_core", "ui_kit"}
CLIENT_OS_DEPENDENCIES = {"windows", "raw-window-handle"}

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

# 例外キー `A -> B` は crate 全体、`A -> B::module` は B 内の module だけを許可する。
MODULE_EXCEPTION = re.compile(r"^(?P<edge>.+ -> [A-Za-z0-9_-]+)::(?P<module>[A-Za-z_][A-Za-z0-9_:]*)$")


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
