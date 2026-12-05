"""クレート配置・命名（tools/checks/crate_layout.py）のテスト。"""

import unittest

from tools.checks.crate_layout import check_crate_layout
from tools.checks.metadata import workspace


class CrateLayoutTests(unittest.TestCase):
    """クレートの配置（領域直下 1 階層）と命名（`<領域プレフィックス>-<フォルダ名>`）のテスト。"""

    def test_area_directories_are_accepted(self):
        metadata = workspace(
            ("app-desktop", "apps/desktop"),
            ("client-ui-kit", "client/ui-kit"),
            ("host-runtime", "host/runtime"),
            ("protocol-wire", "protocol/wire"),
            ("ext-git-ui", "external-extensions/git-ui"),
            ("tool-dev-session", "tools/dev-session"),
        )
        self.assertEqual(check_crate_layout(metadata), [])

    def test_nested_and_intermediate_directories_are_rejected(self):
        for name, path in (
            ("protocol-terminal-state", "protocol/types/terminal"),
            ("ext-pty-extension", "external-extensions/examples/pty-extension"),
        ):
            with self.subTest(path=path):
                errors = check_crate_layout(workspace((name, path)))
                self.assertEqual(len(errors), 1)
                self.assertIn("1 階層", errors[0])

    def test_names_must_follow_area_prefix_and_folder(self):
        for name, path, expected in (
            ("runtime", "host/runtime", "host-runtime"),
            ("ui_kit", "client/ui-kit", "client-ui-kit"),
            ("client-desktop", "apps/desktop", "app-desktop"),
            ("git-ui", "external-extensions/git-ui", "ext-git-ui"),
        ):
            with self.subTest(path=path):
                errors = check_crate_layout(workspace((name, path)))
                self.assertEqual(len(errors), 1)
                self.assertIn(f"crate 名 {name} が規約（{expected}）と一致しない", errors[0])

    def test_unregistered_area_is_rejected(self):
        errors = check_crate_layout(workspace(("cli", "clients/cli")))
        self.assertEqual(len(errors), 1)
        self.assertIn("未登録の領域 clients", errors[0])

    def test_exceptions_relax_only_the_naming_rule(self):
        renamed = workspace(("runtime", "host/runtime"))
        self.assertEqual(check_crate_layout(renamed, {"host/runtime": "移行中のため"}), [])
        # 理由の無い例外は免除にならない。
        self.assertIn(
            "不要または無効な例外",
            "\n".join(check_crate_layout(renamed, {"host/runtime": " "})),
        )
        # 規約に合ったクレートに残った例外は削除を求める。
        accepted = workspace(("host-runtime", "host/runtime"))
        self.assertIn(
            "不要または無効な例外",
            "\n".join(check_crate_layout(accepted, {"host/runtime": "移行中のため"})),
        )

    def test_nesting_cannot_be_excepted(self):
        """入れ子の crate は層を決められないため、例外を登録しても通さない。"""
        nested = workspace(("host-runtime-extra", "host/runtime/extra"))
        errors = check_crate_layout(nested, {"host/runtime/extra": "移行中のため"})
        self.assertIn("1 階層", "\n".join(errors))
        self.assertIn("不要または無効な例外", "\n".join(errors))


if __name__ == "__main__":
    unittest.main()
