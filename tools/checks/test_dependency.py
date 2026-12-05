"""層の依存方向（tools/checks/dependency.py）のテスト。"""

import copy
import tempfile
from pathlib import Path
import unittest

from tools.checks.common import ROOT
from tools.checks.dependency import check
from tools.checks.metadata import package, workspace


class DependencyTests(unittest.TestCase):
    def test_host_reaches_local_terminal_adapter(self):
        """Host は Terminal の Host 実装（local-terminal）へ依存できる。"""
        metadata = {
            "workspace_members": ["host", "client-api", "git-contract", "local-terminal"],
            "packages": [
                package("host", "host/app", ["client-api", "local-terminal"]),
                package("client-api", "protocol/wire"),
                package("git-contract", "external-extensions/git-contract"),
                package("local-terminal", "host/local-terminal", ["git-contract"]),
            ],
        }
        self.assertEqual(check(metadata, {}), [])

    def test_shared_wire_contract_cannot_depend_on_extension_contract(self):
        """#491 の境界: 本体の wire 契約は Git 拡張の契約を知らない。"""
        metadata = {
            "workspace_members": ["client-api", "git-contract"],
            "packages": [
                package("client-api", "protocol/wire", ["git-contract"]),
                package("git-contract", "external-extensions/git-contract"),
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
            package("git-state", "external-extensions/git-state", ["git-contract"])
        )
        self.assertEqual(check(metadata, {}), [])

    def setUp(self):
        self.metadata = {"workspace_members": ["model", "runtime", "ui"], "packages": [
            package("model", "protocol/types"),
            package("runtime", "host/runtime", ["model"]),
            package("ui", "client/ui", ["model"]),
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
            package("cli", "client/core", ["infra"]),
            package("infra", "host/platform"),
        ])
        self.assertIn("cli -> infra", "\n".join(check(self.metadata, {})))

    def test_regular_client_can_depend_on_protocol(self):
        self.metadata["workspace_members"].extend(["cli", "protocol"])
        self.metadata["packages"].extend([
            package("cli", "client/core", ["protocol"]),
            package("protocol", "protocol/wire"),
        ])
        self.assertEqual(check(self.metadata, {}), [])

    def test_desktop_entry_can_compose_backend(self):
        self.metadata["workspace_members"].extend(["desktop", "infra"])
        self.metadata["packages"].extend([
            package("desktop", "apps/desktop", ["ui", "runtime", "infra"]),
            package("infra", "host/platform"),
        ])
        self.assertEqual(check(self.metadata, {}), [])

    def test_launcher_is_an_independent_entry(self):
        self.metadata["workspace_members"].extend(["launcher", "infra"])
        self.metadata["packages"].extend([
            package("launcher", "apps/launcher"),
            package("infra", "host/platform"),
        ])
        self.assertEqual(check(self.metadata, {}), [])
        self.metadata["packages"][-2]["dependencies"].append({"name": "infra"})
        self.assertIn("launcher -> infra", "\n".join(check(self.metadata, {})))

    def test_launcher_can_reference_app_identity_but_not_other_models(self):
        """launcher の models 例外は types::app_identity への参照だけに限定する。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for path, name in (
                ("apps/launcher", "app-launcher"),
                ("protocol/types", "protocol-types"),
            ):
                manifest = root / path / "Cargo.toml"
                manifest.parent.mkdir(parents=True)
                manifest.write_text(f'[package]\nname = "{name}"\n', encoding="utf-8")
            source = root / "apps/launcher/src/lib.rs"
            source.parent.mkdir(parents=True)
            source.write_text("pub use protocol_types::app_identity::LAUNCHER;\n", encoding="utf-8")
            metadata = {
                "workspace_members": ["app-launcher", "protocol-types"],
                "packages": [
                    {
                        "name": "app-launcher",
                        "id": "app-launcher",
                        "manifest_path": str(root / "apps/launcher/Cargo.toml"),
                        "dependencies": [{"name": "protocol-types"}],
                    },
                    {
                        "name": "protocol-types",
                        "id": "protocol-types",
                        "manifest_path": str(root / "protocol/types/Cargo.toml"),
                        "dependencies": [],
                    },
                ],
            }
            exceptions = {
                "app-launcher -> protocol-types::app_identity":
                    "更新対象の Desktop 実行ファイル名と保存先だけを参照する"
            }
            self.assertEqual(check(metadata, exceptions, root=root), [])
            source.write_text("pub use protocol_types::document::DocumentId;\n", encoding="utf-8")
            self.assertIn(
                "protocol-types::app_identity だけを参照できる",
                "\n".join(check(metadata, exceptions, root=root)),
            )

    def test_extension_role_directories_keep_their_layer(self):
        """自己完結した拡張でも `host` は runtime、`adapter` は infrastructure として検査する。"""
        self.metadata["workspace_members"].extend(
            ["git-contract", "example-logic", "example-host", "example-adapter"]
        )
        self.metadata["packages"].extend([
            package("git-contract", "external-extensions/git-contract"),
            package("example-logic", "external-extensions/example-logic"),
            package("example-host", "external-extensions/example-host", ["example-logic"]),
            package("example-adapter", "external-extensions/example-adapter", ["git-contract"]),
        ])
        self.assertEqual(check(self.metadata, {}), [])

    def test_extension_contract_cannot_depend_on_host_state(self):
        self.metadata["workspace_members"].extend(["git-contract", "example-host"])
        self.metadata["packages"].extend([
            package("git-contract", "external-extensions/git-contract", ["example-host"]),
            package("example-host", "external-extensions/example-host"),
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
                    "packages": [package("ext", f"external-extensions/example-{role}")],
                }
                self.assertEqual(check(metadata, {}), [])

    def test_unregistered_extension_subdirectory_fails(self):
        """未登録の拡張サブディレクトリは models へ暗黙に倒さずエラーにする。"""
        metadata = {
            "workspace_members": ["mystery"],
            "packages": [package("mystery", "external-extensions/example-mystery")],
        }
        errors = check(metadata, {})
        self.assertEqual(len(errors), 1)
        self.assertIn("未登録の拡張ディレクトリ", errors[0])
        self.assertIn("external-extensions/example-mystery", errors[0])

    def test_client_terminal_crates_keep_the_extension_role_layers(self):
        """client/terminal-state/ と client/terminal-ui/ の client 側 crate は元の役割ディレクトリと同じ層を持つ（#461）。"""
        metadata = {
            "workspace_members": [
                "terminal-types", "terminal-state", "terminal-ui", "client-state",
            ],
            "packages": [
                package("terminal-types", "protocol/types"),
                package("terminal-state", "client/terminal-state", ["terminal-types"]),
                package("terminal-ui", "client/terminal-ui",
                        ["terminal-state", "client-state"]),
                package("client-state", "client/state", ["terminal-state", "terminal-types"]),
            ],
        }
        self.assertEqual(check(metadata, {}), [])

    def test_client_ui_cannot_depend_on_infrastructure(self):
        self.metadata["workspace_members"].append("infra")
        self.metadata["packages"].append(package("infra", "host/platform"))
        self.metadata["packages"][2]["dependencies"].append({"name": "infra"})
        self.assertIn("ui -> infra", "\n".join(check(self.metadata, {})))

    def test_only_desktop_composition_root_can_depend_on_host(self):
        self.metadata["workspace_members"].extend(["desktop", "cli", "host"])
        self.metadata["packages"].extend([
            package("desktop", "apps/desktop", ["host"]),
            package("cli", "client/core"),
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

    def test_client_state_and_persistence_are_not_backend_or_ui(self):
        self.metadata["workspace_members"].extend(["desktop", "adapter", "store", "infra"])
        self.metadata["packages"].extend([
            package("desktop", "apps/desktop", ["ui", "adapter", "store"]),
            package("adapter", "client/state", ["model"]),
            package("store", "apps/persistence", ["adapter", "model"]),
            package("infra", "host/platform", ["runtime"]),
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
        for path in ("client/state", "apps/persistence"):
            for dependency in ("gpui", "rfd"):
                with self.subTest(path=path, dependency=dependency):
                    metadata = copy.deepcopy(self.metadata)
                    metadata["workspace_members"].append("native")
                    metadata["packages"].append(package("native", path, [dependency]))
                    self.assertIn("Client 固有依存", "\n".join(check(metadata, {})))

    def test_client_common_layers_cannot_depend_on_os_window_crates(self):
        """client 共通層は windows / raw-window-handle を直接持たない（#495）。"""
        for path in ("client/shell", "client/runtime", "client/state", "client/ui-kit"):
            for dependency in ("windows", "raw-window-handle"):
                with self.subTest(path=path, dependency=dependency):
                    metadata = copy.deepcopy(self.metadata)
                    metadata["workspace_members"].append("native")
                    metadata["packages"].append(package("native", path, [dependency]))
                    self.assertIn(
                        "Client 共通基盤の OS 固有依存", "\n".join(check(metadata, {}))
                    )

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


class LanguageDataTests(unittest.TestCase):
    """共通型領域（protocol/）が表示言語データを所有しないことのテスト（#521）。"""

    @staticmethod
    def write(root, path, text):
        target = root / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(text, encoding="utf-8")

    def test_common_type_area_cannot_read_language_resources(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            metadata = workspace(("protocol-types", "protocol/types"), root=root)
            # 言語コードは公開契約なので持ち込める。
            self.write(
                root, "protocol/types/src/lib.rs",
                '// 文言の読み込みは client-ui-kit が所有する（assets/locales）\n'
                'const LOCALE: &str = "ja-JP";\n',
            )
            self.assertEqual(check(metadata, {}, root=root), [])
            self.write(
                root, "protocol/types/src/lib.rs",
                'const MANIFEST: &str = "assets/locales/ja-JP/manifest.json";\n',
            )
            self.assertIn(
                "言語リソースを直接読み込めない",
                "\n".join(check(metadata, {}, root=root)),
            )
            # ディレクトリごと列挙して中を読む経路も同じ扱いにする。
            self.write(
                root, "protocol/types/src/lib.rs",
                'fn locales() -> Vec<PathBuf> {\n    fs::read_dir("assets/locales")\n}\n',
            )
            self.assertIn(
                "言語リソースを直接読み込めない",
                "\n".join(check(metadata, {}, root=root)),
            )

    def test_common_type_area_cannot_embed_language_pack(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            metadata = workspace(("protocol-types", "protocol/types"), root=root)
            # 呼び出し側が渡した文言データの検証は契約の仕事なので許す。
            self.write(
                root, "protocol/types/src/lib.rs",
                "fn packs(manifest: &str) -> Result<LocalePack, LocalePackError> {\n"
                "    LocalePack::from_json(manifest, &[])\n}\n",
            )
            self.assertEqual(check(metadata, {}, root=root), [])
            self.write(
                root, "protocol/types/src/lib.rs",
                "fn packs() -> LocalePack {\n"
                '    LocalePack::from_json(include_str!("ja-JP.json"), &[]).unwrap()\n}\n',
            )
            self.assertIn(
                "言語パックのデータを埋め込めない",
                "\n".join(check(metadata, {}, root=root)),
            )
            # 定数を挟んだ埋め込みも、埋め込み元は crate の内側にある。
            self.write(
                root, "protocol/types/src/lib.rs",
                'const PACK: &str = include_str!("ja-JP.json");\n'
                "fn packs() -> LocalePack {\n    LocalePack::from_json(PACK, &[]).unwrap()\n}\n",
            )
            self.assertIn(
                "言語パックのデータを埋め込めない",
                "\n".join(check(metadata, {}, root=root)),
            )
            # 言語パック以外の from_json は翻訳データの検査対象ではない。
            self.write(
                root, "protocol/types/src/lib.rs",
                'fn payload() -> Payload { Payload::from_json("{}") }\n',
            )
            self.assertEqual(check(metadata, {}, root=root), [])

    def test_language_data_owner_may_embed_bundled_packs(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            metadata = workspace(("client-ui-kit", "client/ui-kit"), root=root)
            self.write(
                root, "client/ui-kit/src/localization/bundled.rs",
                "fn packs() -> [LocalePack; 1] {\n"
                "    [LocalePack::from_json(\n"
                '        include_str!("../../../../assets/locales/ja-JP/manifest.json"),\n'
                "        &[],\n"
                "    )]\n}\n",
            )
            self.assertEqual(check(metadata, {}, root=root), [])


if __name__ == "__main__":
    unittest.main()
