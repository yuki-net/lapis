"""保護パス判定（tools/checks/protected_paths.py）のテスト。

保護パスを変更する PR は CODEOWNERS（`@yuki-net/reviews`）の承認が必要になる。判定を
弱める変更（規則の削除・検査ディレクトリの除外）は、このテストが落ちる。
"""

import unittest

from tools.checks.protected_paths import pattern_for, protected_hits


class ProtectedPathTests(unittest.TestCase):
    def test_lint_and_ci_infrastructure_is_protected(self):
        paths = [
            "tools/lints/README.md",
            "tools/ci/plan.py",
            ".github/workflows/ci.yml",
            "AGENTS.md",
        ]
        self.assertEqual(len(protected_hits(paths)), len(paths))

    def test_split_checks_are_protected(self):
        """分割後の検査ディレクトリも、検査ロジックを黙って緩められないよう保護する（#586）。"""
        for path in (
            "tools/checks/file_length.py",
            "tools/checks/test_file_length.py",
            "tools/checks/protected_paths.py",
        ):
            self.assertEqual(pattern_for(path), "tools/checks/*", path)

    def test_architecture_exceptions_are_protected(self):
        self.assertEqual(
            pattern_for("tools/architecture-exceptions.json"),
            "tools/architecture-exceptions.json",
        )

    def test_product_code_is_not_protected(self):
        for path in (
            "apps/desktop/src/main.rs",
            "clients/state/src/lib.rs",
            "docs/ci.md",
        ):
            self.assertIsNone(pattern_for(path), path)

    def test_hits_keep_the_matching_pattern(self):
        hits = protected_hits(["tools/lints/README.md", "tools/ci/policy.py"])
        self.assertEqual(hits, [
            ("tools/lints/README.md", "tools/lints/*"),
            ("tools/ci/policy.py", "tools/ci/*"),
        ])


if __name__ == "__main__":
    unittest.main()
