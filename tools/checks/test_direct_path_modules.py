"""crate 外への `#[path]` 参照（tools/checks/direct_path_modules.py）のテスト。"""

import tempfile
from pathlib import Path
import unittest

from tools.checks.common import ROOT
from tools.checks.direct_path_modules import check_direct_path_modules


class DirectPathModuleTests(unittest.TestCase):
    def test_crate_external_path_module_reference_is_rejected(self):
        """`..` を含む `#[path]` で crate 外のソースを読む参照は、path ごとの免除なしでエラーにする。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "client/ui/src/lib.rs"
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


if __name__ == "__main__":
    unittest.main()
