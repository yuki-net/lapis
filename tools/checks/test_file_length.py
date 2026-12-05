"""Rust ファイルの行数上限（tools/checks/file_length.py）のテスト。"""

import tempfile
from pathlib import Path
import unittest

from tools.checks.common import ROOT
from tools.checks.file_length import (
    FILE_LENGTH_LIMIT,
    check_file_length,
    file_length_errors,
    rust_line_counts,
)


class FileLengthTests(unittest.TestCase):
    """ファイル行数 lint（上限は `FILE_LENGTH_LIMIT`）のテスト。"""

    def test_limit_is_500_lines(self):
        self.assertEqual(FILE_LENGTH_LIMIT, 500)

    def test_files_over_limit_are_errors(self):
        errors = file_length_errors({"over.rs": 501, "edge.rs": 500}, 500)
        self.assertEqual(errors, ["over.rs: 501 行は上限 500 行を超える（ファイルを分割する）"])

    def test_generated_and_vendored_files_are_not_counted(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name in ("src/over.rs", "target/over.rs", "vendor/over.rs", "node_modules/over.rs"):
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("fn one() {}\nfn two() {}\n", encoding="utf-8")
            self.assertEqual(list(rust_line_counts(root)), ["src/over.rs"])
            self.assertEqual(check_file_length(root), [])

    def test_current_tree_passes(self):
        self.assertTrue(rust_line_counts(ROOT))
        self.assertEqual(check_file_length(), [])


if __name__ == "__main__":
    unittest.main()
