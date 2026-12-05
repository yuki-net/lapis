"""同名の公開型（tools/checks/duplicate_type_names.py）のテスト。"""

import tempfile
from pathlib import Path
import unittest

from tools.checks.duplicate_type_names import check_duplicate_type_names


class DuplicateTypeNameTests(unittest.TestCase):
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
        """`external-extensions/*/contract` のようにディレクトリ名が同じ crate を区別する。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            first = root / "external-extensions/alpha/contract/src/lib.rs"
            second = root / "external-extensions/beta/contract/src/lib.rs"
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

    def test_duplicate_type_names_cover_modules_of_consolidated_crate(self):
        """types / wire のように crate をモジュールへ統合した領域も同名を拒否する。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            manifest = root / "protocol/types/Cargo.toml"
            manifest.parent.mkdir(parents=True)
            manifest.write_text('[package]\nname = "protocol-types"\n', encoding="utf-8")
            first = root / "protocol/types/src/terminal.rs"
            second = root / "protocol/types/src/document.rs"
            first.parent.mkdir(parents=True)
            first.write_text("pub struct Shared;\n", encoding="utf-8")
            second.write_text("pub struct Shared;\n", encoding="utf-8")
            self.assertTrue(
                any("Shared" in error for error in check_duplicate_type_names(root))
            )
            second.write_text("pub struct Other;\n", encoding="utf-8")
            self.assertEqual(check_duplicate_type_names(root), [])


if __name__ == "__main__":
    unittest.main()
