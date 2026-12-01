import copy
import tempfile
from pathlib import Path
import unittest

from check_architecture import (
    check,
    check_desktop_layout,
    check_direct_path_modules,
    check_duplicate_type_names,
    check_file_length,
    file_length_errors,
    read_file_length_baseline,
    rust_line_counts,
)

ROOT = Path(__file__).resolve().parents[1]


def package(name, path, dependencies=()):
    return {"name": name, "id": name, "manifest_path": str(ROOT / path / "Cargo.toml"),
            "dependencies": [{"name": dependency} for dependency in dependencies]}


class ArchitectureTests(unittest.TestCase):
    def test_host_reaches_terminal_host_and_adapter(self):
        """Host は Terminal の runtime と Host 実装へ依存できる。"""
        metadata = {
            "workspace_members": ["host", "client-api", "terminal-host"],
            "packages": [
                package("host", "host/app", ["client-api"]),
                package("client-api", "protocol/wire/client-api"),
                package("terminal-host", "host/adapters/terminal/host"),
            ],
        }
        self.assertEqual(check(metadata, {}), [])
        metadata["workspace_members"].append("local-terminal")
        metadata["packages"][0]["dependencies"].append({"name": "local-terminal"})
        metadata["packages"].append(
            package(
                "local-terminal",
                "host/adapters/terminal/service",
                ["terminal-host"],
            )
        )
        self.assertEqual(check(metadata, {}), [])

    def test_infrastructure_cannot_reach_another_extensions_contract(self):
        """Terminal の adapter が Git の contract へ依存するような越境は拒否する。"""
        metadata = {
            "workspace_members": ["terminal-host", "git-contract"],
            "packages": [
                package("git-contract", "extensions/git/contract"),
                package("terminal-host", "host/adapters/terminal/host", ["git-contract"]),
            ],
        }
        self.assertIn(
            "terminal-host -> git-contract",
            "\n".join(check(metadata, {})),
        )

    def test_shared_wire_contract_cannot_depend_on_extension_contract(self):
        """#491 の境界: 本体の wire 契約は Git 拡張の契約を知らない。"""
        metadata = {
            "workspace_members": ["client-api", "git-contract"],
            "packages": [
                package("client-api", "protocol/wire/client-api", ["git-contract"]),
                package("git-contract", "extensions/git/contract"),
            ],
        }
        self.assertIn(
            "client-api -> git-contract",
            "\n".join(check(metadata, {})),
        )
        # extension 内の実装と Client 状態は契約へ依存してよい。
        metadata["packages"][0]["dependencies"] = []
        metadata["workspace_members"].extend(["git-state"])
        metadata["packages"].append(
            package("git-state", "extensions/git/state", ["git-contract"])
        )
        self.assertEqual(check(metadata, {}), [])

    def test_desktop_layout_contract_rejects_old_identifiers_and_feature_internals(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "workbench/ui/src/features/example.rs"
            source.parent.mkdir(parents=True)
            source.write_text('// TabGroupId was removed\nconst TEXT: &str = "DropZone";\n', encoding="utf-8")
            self.assertEqual(check_desktop_layout(root), [])
            source.write_text('fn use_old(_: TabGroupId) {}\n', encoding="utf-8")
            self.assertTrue(any("TabGroupId" in error for error in check_desktop_layout(root)))
            source.write_text('use crate::shell::panel_layout::PanelLayout;\n', encoding="utf-8")
            self.assertTrue(any("Feature" in error for error in check_desktop_layout(root)))

    def test_desktop_layout_scans_apps_entry(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "apps/desktop/app/src/desktop.rs"
            source.parent.mkdir(parents=True)
            source.write_text(
                '// TabGroupId was removed\nconst TEXT: &str = "DropZone";\n',
                encoding="utf-8",
            )
            self.assertEqual(check_desktop_layout(root), [])
            source.write_text('fn use_old(_: TabGroupId) {}\n', encoding="utf-8")
            self.assertTrue(any("TabGroupId" in error for error in check_desktop_layout(root)))

    def test_feature_viewport_and_user_agent_access_is_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "workbench/ui/src/features/example.rs"
            source.parent.mkdir(parents=True)
            source.write_text('// viewport_size() は共通 wrapper を使う\n', encoding="utf-8")
            self.assertEqual(check_desktop_layout(root), [])
            source.write_text('fn f(window: &Window) { window.viewport_size(); }\n', encoding="utf-8")
            self.assertTrue(
                any("viewport" in error for error in check_desktop_layout(root))
            )
            source.write_text('fn f() -> String { navigator.userAgent.into() }\n', encoding="utf-8")
            self.assertTrue(
                any("viewport" in error for error in check_desktop_layout(root))
            )

    def test_dialog_access_from_feature_and_root_is_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            feature = root / "workbench/ui/src/features/example.rs"
            feature.parent.mkdir(parents=True)
            feature.write_text(
                '// file_dialog() は client wrapper を使う\n', encoding="utf-8"
            )
            self.assertEqual(check_desktop_layout(root), [])

            feature.write_text(
                'fn f(client: &Client) { client.editor.file_dialog(); }\n',
                encoding="utf-8",
            )
            self.assertTrue(
                any("Dialog" in error for error in check_desktop_layout(root))
            )

            feature.unlink()
            root_file = root / "workbench/ui/src/root.rs"
            root_file.write_text(
                'fn f(client: &Client) { client.editor.file_dialog().choose_workspace_path(); }\n',
                encoding="utf-8",
            )
            self.assertTrue(
                any("Dialog" in error for error in check_desktop_layout(root))
            )

    def test_feature_manual_scroll_is_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            feature = root / "workbench/ui/src/features/example.rs"
            feature.parent.mkdir(parents=True)
            feature.write_text(
                '// overflow_y_scroll() は scroll_viewport を使う\n', encoding="utf-8"
            )
            self.assertEqual(check_desktop_layout(root), [])

            feature.write_text('fn f() { div().overflow_y_scroll(); }\n', encoding="utf-8")
            self.assertTrue(
                any("scroll_viewport" in error for error in check_desktop_layout(root))
            )

            feature.write_text('fn f() { div().overflow_scroll(); }\n', encoding="utf-8")
            self.assertTrue(
                any("scroll_viewport" in error for error in check_desktop_layout(root))
            )

    def test_duplicate_type_names_across_crates_are_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            first = root / "protocol/types/example/src/lib.rs"
            second = root / "host/runtime/src/lib.rs"
            for path, name in ((first, "example"), (second, "runtime")):
                path.parent.mkdir(parents=True, exist_ok=True)
                (path.parents[1] / "Cargo.toml").write_text(
                    f"[package]\nname = \"{name}\"\n", encoding="utf-8"
                )

            first.write_text("pub struct Shared;\n", encoding="utf-8")
            self.assertEqual(check_duplicate_type_names(root), [])

            second.write_text("pub struct Shared;\n", encoding="utf-8")
            self.assertTrue(
                any("Shared" in error for error in check_duplicate_type_names(root))
            )

    def test_duplicate_type_names_use_package_names_not_directories(self):
        """`extensions/*/contract` のようにディレクトリ名が同じ crate を区別する。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            first = root / "extensions/alpha/contract/src/lib.rs"
            second = root / "extensions/beta/contract/src/lib.rs"
            for path, name in ((first, "alpha-contract"), (second, "beta-contract")):
                path.parent.mkdir(parents=True, exist_ok=True)
                (path.parents[1] / "Cargo.toml").write_text(
                    f"[package]\nname = \"{name}\"\n", encoding="utf-8"
                )
            first.write_text("pub struct Shared;\n", encoding="utf-8")
            second.write_text("pub struct Shared;\n", encoding="utf-8")
            self.assertTrue(
                any("Shared" in error for error in check_duplicate_type_names(root))
            )

    def test_zone_persistence_rejects_legacy_names_and_helpers(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "workbench/shell/src/layout.rs"
            source.parent.mkdir(parents=True)
            source.write_text('fn panel_position() {}\nconst ZONE: &str = "left-panel";', encoding="utf-8")
            errors = check_desktop_layout(root)
            self.assertTrue(any("panel_position" in error for error in errors))
            self.assertTrue(any("left-panel" in error for error in errors))
            source.write_text('fn zone_position() {}\nconst ZONE: &str = "left";', encoding="utf-8")
            self.assertEqual(check_desktop_layout(root), [])

    def test_removed_zone_api_names_are_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "workbench/shell/src/example.rs"
            source.parent.mkdir(parents=True)
            for name in ("open_panel", "close_panel", "request_panel_open_with_duration", "ToggleBottomPanel", "panel_contributions", "set_panel_active_view"):
                source.write_text(f"fn {name}(zone: ZonePosition) {{}}", encoding="utf-8")
                self.assertTrue(any(name in error for error in check_desktop_layout(root)))
            source.write_text("fn close_panel(panel: PanelId) {} fn toggle_panel_visibility() {} fn set_panel_open() {}", encoding="utf-8")
            self.assertEqual(check_desktop_layout(root), [])
            source.write_text("struct PanelHost { position: ZonePosition }", encoding="utf-8")
            self.assertTrue(any("二重保持" in error for error in check_desktop_layout(root)))

    def setUp(self):
        self.metadata = {"workspace_members": ["model", "runtime", "ui"], "packages": [
            package("model", "protocol/types/example"),
            package("runtime", "host/runtime", ["model"]),
            package("ui", "workbench/ui", ["model"]),
        ]}

    def test_allowed_dependencies(self):
        self.assertEqual(check(self.metadata, {}), [])

    def test_reverse_dependency_fails(self):
        self.metadata["packages"][0]["dependencies"] = [{"name": "ui", "kind": "dev", "target": "cfg(windows)"}]
        self.assertTrue(check(self.metadata, {}))

    def test_exact_exception_does_not_allow_another_edge(self):
        self.metadata["packages"][0]["dependencies"] = [{"name": "ui"}, {"name": "runtime"}]
        errors = check(self.metadata, {"model -> ui": "migration"})
        self.assertEqual(len(errors), 1)
        self.assertIn("model -> runtime", errors[0])

    def test_stale_and_empty_exceptions_fail(self):
        self.assertTrue(check(self.metadata, {"ui -> model": "stale"}))
        self.metadata["packages"][0]["dependencies"] = [{"name": "ui"}]
        self.assertTrue(check(self.metadata, {"model -> ui": ""}))

    def test_unknown_location_fails(self):
        self.metadata["packages"][0]["manifest_path"] = str(ROOT / "features/unknown/Cargo.toml")
        self.assertTrue(check(self.metadata, {}))

    def test_backend_platform_dependency_fails(self):
        for path in ("host/runtime", "host/app"):
            for dependency in ("gpui", "rfd"):
                with self.subTest(path=path, dependency=dependency):
                    metadata = copy.deepcopy(self.metadata)
                    metadata["packages"][1]["manifest_path"] = str(ROOT / path / "Cargo.toml")
                    metadata["packages"][1]["dependencies"].append({
                        "name": dependency, "kind": "dev", "target": "cfg(windows)",
                    })
                    self.assertTrue(check(metadata, {}))

    def test_regular_client_cannot_depend_on_backend_implementation(self):
        self.metadata["workspace_members"].extend(["cli", "infra"])
        self.metadata["packages"].extend([
            package("cli", "clients/cli", ["infra"]),
            package("infra", "host/adapters/local"),
        ])
        self.assertIn("cli -> infra", "\n".join(check(self.metadata, {})))

    def test_regular_client_can_depend_on_protocol(self):
        self.metadata["workspace_members"].extend(["cli", "protocol"])
        self.metadata["packages"].extend([
            package("cli", "clients/cli", ["protocol"]),
            package("protocol", "protocol/wire/client-api"),
        ])
        self.assertEqual(check(self.metadata, {}), [])

    def test_desktop_entry_can_compose_backend(self):
        self.metadata["workspace_members"].extend(["desktop", "infra"])
        self.metadata["packages"].extend([
            package("desktop", "apps/desktop/app", ["ui", "runtime", "infra"]),
            package("infra", "host/adapters/local"),
        ])
        self.assertEqual(check(self.metadata, {}), [])

    def test_launcher_is_an_independent_entry(self):
        self.metadata["workspace_members"].extend(["launcher", "infra"])
        self.metadata["packages"].extend([
            package("launcher", "apps/launcher"),
            package("infra", "host/adapters/local"),
        ])
        self.assertEqual(check(self.metadata, {}), [])
        self.metadata["packages"][-2]["dependencies"].append({"name": "infra"})
        self.assertIn("launcher -> infra", "\n".join(check(self.metadata, {})))

    def test_launcher_can_reference_app_identity_but_not_other_models(self):
        """launcher の models 例外は app-identity への 1 辺だけに限定する。"""
        self.metadata["workspace_members"].extend(
            ["launcher", "app-identity", "document"]
        )
        self.metadata["packages"].extend([
            package("launcher", "apps/launcher", ["app-identity"]),
            package("app-identity", "protocol/types/app-identity"),
            package("document", "protocol/types/document"),
        ])
        exceptions = {
            "launcher -> app-identity": "更新対象の Desktop 実行ファイル名と保存先だけを参照する"
        }
        self.assertEqual(check(self.metadata, exceptions), [])
        self.metadata["packages"][-3]["dependencies"].append({"name": "document"})
        self.assertIn(
            "launcher -> document",
            "\n".join(check(self.metadata, exceptions)),
        )

    def test_extension_role_directories_keep_their_layer(self):
        """自己完結した拡張でも `host` は runtime、`adapter` は infrastructure として検査する。"""
        self.metadata["workspace_members"].extend(
            [
                "git-contract",
                "example-contract",
                "example-logic",
                "example-host",
                "example-adapter",
            ]
        )
        self.metadata["packages"].extend([
            package("git-contract", "extensions/git/contract"),
            package("example-contract", "extensions/example/contract"),
            package("example-logic", "extensions/example/logic"),
            package("example-host", "extensions/example/host", ["example-logic"]),
            package("example-adapter", "extensions/example/adapter", ["example-contract"]),
        ])
        self.assertEqual(check(self.metadata, {}), [])

        # 別の拡張の contract は、同じ infrastructure でも参照できない。
        adapter = next(
            item for item in self.metadata["packages"] if item["name"] == "example-adapter"
        )
        adapter["dependencies"] = [{"name": "git-contract"}]
        self.assertIn(
            "example-adapter -> git-contract",
            "\n".join(check(self.metadata, {})),
        )

    def test_extension_contract_cannot_depend_on_host_state(self):
        self.metadata["workspace_members"].extend(["git-contract", "example-host"])
        self.metadata["packages"].extend([
            package("git-contract", "extensions/git/contract", ["example-host"]),
            package("example-host", "extensions/example/host"),
        ])
        self.assertIn(
            "git-contract -> example-host",
            "\n".join(check(self.metadata, {})),
        )

    def test_registered_extension_role_directories_are_classified(self):
        """EXTENSION_ROLES に登録された役割ディレクトリは暗黙のフォールバックなしで層を持つ。"""
        for role in ("contract", "renderer", "portable-renderer", "logic",
                     "host", "adapter", "native", "ui", "state"):
            with self.subTest(role=role):
                metadata = {
                    "workspace_members": ["ext"],
                    "packages": [package("ext", f"extensions/example/{role}")],
                }
                self.assertEqual(check(metadata, {}), [])

    def test_unregistered_extension_subdirectory_fails(self):
        """未登録の拡張サブディレクトリは models へ暗黙に倒さずエラーにする。"""
        metadata = {
            "workspace_members": ["mystery"],
            "packages": [package("mystery", "extensions/example/mystery")],
        }
        errors = check(metadata, {})
        self.assertEqual(len(errors), 1)
        self.assertIn("未登録の拡張サブディレクトリ", errors[0])
        self.assertIn("extensions/example/mystery", errors[0])

    def test_workbench_terminal_crates_keep_the_extension_role_layers(self):
        """workbench/terminal/ の client 側 crate は元の役割ディレクトリと同じ層を持つ（#461）。"""
        metadata = {
            "workspace_members": [
                "terminal-types", "terminal-state", "terminal-portable-renderer",
                "terminal-renderer", "terminal-ui", "desktop-client",
            ],
            "packages": [
                package("terminal-types", "protocol/types/terminal"),
                package("terminal-state", "workbench/terminal/state",
                        ["terminal-types", "terminal-portable-renderer", "terminal-renderer"]),
                package("terminal-portable-renderer", "workbench/terminal/portable-renderer",
                        ["terminal-types"]),
                package("terminal-renderer", "workbench/terminal/renderer", ["terminal-types"]),
                package("terminal-ui", "workbench/terminal/ui",
                        ["terminal-state", "desktop-client"]),
                package("desktop-client", "workbench/state", ["terminal-state", "terminal-types"]),
            ],
        }
        self.assertEqual(check(metadata, {}), [])

    def test_workbench_terminal_ui_is_a_feature_path(self):
        """workbench/terminal/ui/ も Feature として扱い、viewport への直接依存を拒否する（#461）。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "workbench/terminal/ui/src/view.rs"
            source.parent.mkdir(parents=True)
            source.write_text('fn f(window: &Window) { window.viewport_size(); }\n', encoding="utf-8")
            self.assertTrue(
                any("viewport" in error for error in check_desktop_layout(root))
            )

    def test_duplicate_type_names_cover_indented_modules(self):
        """インデントされた mod 内の公開型も重複検出の対象にする。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            first = root / "protocol/types/example/src/lib.rs"
            second = root / "host/runtime/src/lib.rs"
            for path, name in ((first, "example"), (second, "runtime")):
                path.parent.mkdir(parents=True, exist_ok=True)
                (path.parents[1] / "Cargo.toml").write_text(
                    f"[package]\nname = \"{name}\"\n", encoding="utf-8"
                )
            first.write_text("pub mod v1 {\n    pub struct Shared;\n}\n", encoding="utf-8")
            self.assertEqual(check_duplicate_type_names(root), [])

            second.write_text("mod inner {\n    pub enum Shared {}\n}\n", encoding="utf-8")
            self.assertTrue(
                any("Shared" in error for error in check_duplicate_type_names(root))
            )

            # pub(crate) は crate 公開ではないので対象外のまま。
            second.write_text("mod inner {\n    pub(crate) struct Shared;\n}\n", encoding="utf-8")
            self.assertEqual(check_duplicate_type_names(root), [])

    def test_duplicate_type_allowlist_covers_only_the_registered_pair(self):
        """DUPLICATE_TYPE_ALLOWLIST は既知の組だけを許し、3 crate 目は拒否する。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            paths = {
                "terminal-host": root / "host/adapters/terminal/host/src/lib.rs",
                "terminal-session-api": root / "protocol/types/terminal-session-api/src/lib.rs",
                "other": root / "host/runtime/src/lib.rs",
            }
            for name, path in paths.items():
                path.parent.mkdir(parents=True, exist_ok=True)
                (path.parents[1] / "Cargo.toml").write_text(
                    f'[package]\nname = "{name}"\n', encoding="utf-8"
                )
            for name in ("terminal-host", "terminal-session-api"):
                paths[name].write_text(
                    "mod inner {\n    pub struct PtyFlavor;\n}\n", encoding="utf-8"
                )
            self.assertEqual(check_duplicate_type_names(root), [])
            paths["other"].write_text(
                "mod inner {\n    pub struct PtyFlavor;\n}\n", encoding="utf-8"
            )
            self.assertTrue(
                any("PtyFlavor" in error for error in check_duplicate_type_names(root))
            )

    def test_desktop_ui_cannot_depend_on_infrastructure(self):
        self.metadata["workspace_members"].append("infra")
        self.metadata["packages"].append(package("infra", "host/adapters/local"))
        self.metadata["packages"][2]["dependencies"].append({"name": "infra"})
        self.assertIn("ui -> infra", "\n".join(check(self.metadata, {})))

    def test_only_desktop_composition_root_can_depend_on_host(self):
        self.metadata["workspace_members"].extend(["desktop", "cli", "host"])
        self.metadata["packages"].extend([
            package("desktop", "apps/desktop/app", ["host"]),
            package("cli", "clients/cli"),
            package("host", "host/app", ["runtime"]),
        ])
        self.assertEqual(check(self.metadata, {}), [])
        for client in ("ui", "cli"):
            with self.subTest(client=client):
                metadata = copy.deepcopy(self.metadata)
                target = next(item for item in metadata["packages"] if item["name"] == client)
                target["dependencies"].append({"name": "host"})
                errors = check(metadata, {})
                self.assertEqual(len(errors), 1)
                self.assertIn(f"{client} -> host", errors[0])

    def test_desktop_client_and_persistence_are_not_backend_or_ui(self):
        self.metadata["workspace_members"].extend(["desktop", "adapter", "store", "infra"])
        self.metadata["packages"].extend([
            package("desktop", "apps/desktop/app", ["ui", "adapter", "store"]),
            package("adapter", "workbench/state", ["model"]),
            package("store", "apps/desktop/persistence", ["adapter", "model"]),
            package("infra", "host/adapters/local", ["runtime"]),
        ])
        self.metadata["packages"][2]["dependencies"].append({"name": "adapter"})
        self.assertEqual(check(self.metadata, {}), [])
        for source, target in [("runtime", "adapter"), ("infra", "store"), ("adapter", "infra"),
                               ("adapter", "ui"), ("ui", "store"), ("store", "runtime")]:
            with self.subTest(source=source, target=target):
                metadata = copy.deepcopy(self.metadata)
                package_source = next(item for item in metadata["packages"] if item["name"] == source)
                package_source["dependencies"].append({"name": target, "kind": "dev", "target": "cfg(windows)"})
                self.assertIn(f"{source} -> {target}", "\n".join(check(metadata, {})))

    def test_client_adapter_and_store_cannot_import_gpui_or_native_dialog(self):
        for path in ("workbench/state", "apps/desktop/persistence"):
            for dependency in ("gpui", "rfd"):
                with self.subTest(path=path, dependency=dependency):
                    metadata = copy.deepcopy(self.metadata)
                    metadata["workspace_members"].append("native")
                    metadata["packages"].append(package("native", path, [dependency]))
                    self.assertIn("Client 固有依存", "\n".join(check(metadata, {})))

    def test_comment_old_zone_api_is_allowed(self):
        """コメント内の旧Zone API署名はエラーにしない。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "workbench/shell/src/example.rs"
            source.parent.mkdir(parents=True)
            source.write_text('// fn close_panel(zone: ZonePosition) {}\n', encoding="utf-8")
            self.assertEqual(check_desktop_layout(root), [])

    def test_real_old_zone_api_is_rejected(self):
        """実コードの旧Zone API署名はエラーにする。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "workbench/shell/src/example.rs"
            source.parent.mkdir(parents=True)
            source.write_text('fn close_panel(zone: ZonePosition) {}', encoding="utf-8")
            self.assertTrue(any("close_panel" in error for error in check_desktop_layout(root)))

    def test_comment_panelhost_position_is_allowed(self):
        """コメント内のPanelHost.positionはエラーにしない。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "workbench/shell/src/example.rs"
            source.parent.mkdir(parents=True)
            source.write_text('// struct PanelHost { position: ZonePosition }', encoding="utf-8")
            self.assertEqual(check_desktop_layout(root), [])

    def test_real_panelhost_position_is_rejected(self):
        """実コードのPanelHost.positionはエラーにする。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "workbench/shell/src/example.rs"
            source.parent.mkdir(parents=True)
            source.write_text('struct PanelHost { position: ZonePosition }', encoding="utf-8")
            self.assertTrue(any("二重保持" in error for error in check_desktop_layout(root)))

    def test_comment_old_zone_save_name_is_allowed(self):
        """コメント内の旧Zone保存名はエラーにしない。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "workbench/shell/src/layout.rs"
            source.parent.mkdir(parents=True)
            source.write_text('// legacy value: "left-panel"', encoding="utf-8")
            self.assertEqual(check_desktop_layout(root), [])

    def test_real_old_zone_save_name_is_rejected(self):
        """実文字列の旧Zone保存名はエラーにする。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "workbench/shell/src/layout.rs"
            source.parent.mkdir(parents=True)
            source.write_text('const VALUE: &str = "left-panel";', encoding="utf-8")
            self.assertTrue(any("left-panel" in error for error in check_desktop_layout(root)))

    def test_block_comment_old_zone_api_is_allowed(self):
        """ブロックコメント内の旧Zone API署名もエラーにしない。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "workbench/shell/src/example.rs"
            source.parent.mkdir(parents=True)
            source.write_text('/* fn close_panel(zone: ZonePosition) {} */', encoding="utf-8")
            self.assertEqual(check_desktop_layout(root), [])

    def test_crate_external_path_module_reference_is_rejected(self):
        """`..` を含む `#[path]` で crate 外のソースを読む参照は、path ごとの免除なしでエラーにする。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "workbench/ui/src/lib.rs"
            source.parent.mkdir(parents=True)
            source.write_text(
                '#[path = "../../../tools/devtools/mod.rs"]\nmod devtools;\n',
                encoding="utf-8",
            )
            errors = check_direct_path_modules(root)
            self.assertEqual(len(errors), 1)
            self.assertIn("#[path]", errors[0])
            # 同一 crate 内の module 振り分け（`..` を含まない path）は許す。
            source.write_text('#[path = "web_host/state.rs"]\nmod web_host;\n', encoding="utf-8")
            self.assertEqual(check_direct_path_modules(root), [])

    def test_real_tree_has_no_crate_external_path_modules(self):
        """リポジトリ全体に crate 外への `#[path]` 参照がない（devtools は ui crate 内に移した）。"""
        self.assertEqual(check_direct_path_modules(ROOT), [])

    def test_backend_host_cannot_depend_on_gpui_or_rfd(self):
        for dependency in ("gpui", "rfd"):
            with self.subTest(dependency=dependency):
                metadata = copy.deepcopy(self.metadata)
                metadata["workspace_members"].append("host")
                metadata["packages"].append(
                    package("host", "host/app", [dependency])
                )
                self.assertIn(
                    f"host -> {dependency}: Client 固有依存",
                    check(metadata, {}),
                )


class FileLengthTests(unittest.TestCase):
    """ファイル行数 lint（上限は tools/lints/baseline.json の limit）のテスト。"""

    def test_limit_is_read_from_baseline(self):
        limit, files = read_file_length_baseline()
        self.assertEqual(limit, 500)
        self.assertTrue(files)
        self.assertTrue(all(lines > 500 for lines in files.values()))

    def test_read_file_length_baseline_rejects_invalid_limit_and_files(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "baseline.json"
            for content in ('{"limit": 0, "files": {}}', '{"limit": "500", "files": {}}',
                            '{"limit": 500, "files": {"a.rs": "600"}}', '{"limit": 500}'):
                with self.subTest(content=content):
                    path.write_text(content, encoding="utf-8")
                    with self.assertRaises(ValueError):
                        read_file_length_baseline(path)

    def test_ratchet_behavior_at_500_lines(self):
        sizes = {"new.rs": 501, "grown.rs": 600, "shrank.rs": 550, "ok.rs": 500}
        baseline = {"grown.rs": 550, "shrank.rs": 600, "gone.rs": 900}
        errors = file_length_errors(sizes, baseline, 500)
        joined = "\n".join(errors)
        self.assertIn("new.rs: 501 行は上限 500 行を超える", joined)
        self.assertIn("grown.rs: 550 行 -> 600 行に増えた（上限 500 行）", joined)
        self.assertIn("shrank.rs: 600 行 -> 550 行に減った", joined)
        self.assertIn("gone.rs: tools/lints/baseline.json にあるがファイルが無い", joined)
        self.assertNotIn("ok.rs", joined)

    def test_baseline_file_dropping_below_limit_must_be_removed(self):
        errors = file_length_errors({"a.rs": 499}, {"a.rs": 600}, 500)
        self.assertEqual(len(errors), 1)
        self.assertIn("削除する", errors[0])

    def test_limit_501_flags_exactly_the_files_over_500_lines(self):
        """上限 501 なら 500 行超のファイルだけがエラーになることの確認。"""
        sizes = rust_line_counts(ROOT)
        expected = {name for name, lines in sizes.items() if lines > 500}
        errors = file_length_errors(sizes, {}, 501)
        self.assertEqual({error.split(":")[0] for error in errors}, expected)
        self.assertTrue(expected)

    def test_current_tree_passes_with_the_committed_baseline(self):
        self.assertEqual(check_file_length(), [])


if __name__ == "__main__":
    unittest.main()
