"""Desktop の Layout 契約（tools/checks/desktop_layout.py）のテスト。"""

import tempfile
from pathlib import Path
import unittest

from tools.checks.desktop_layout import check_desktop_layout


class DesktopLayoutTests(unittest.TestCase):
    def test_desktop_layout_contract_rejects_old_identifiers_and_feature_internals(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "client/ui/src/features/example.rs"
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
            source = root / "apps/desktop/src/desktop.rs"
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
            source = root / "client/ui/src/features/example.rs"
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
            feature = root / "client/ui/src/features/example.rs"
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
            root_file = root / "client/ui/src/root.rs"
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
            feature = root / "client/ui/src/features/example.rs"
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

    def test_zone_persistence_rejects_legacy_names_and_helpers(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "client/shell/src/layout.rs"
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
            source = root / "client/shell/src/example.rs"
            source.parent.mkdir(parents=True)
            for name in ("open_panel", "close_panel", "request_panel_open_with_duration", "ToggleBottomPanel", "panel_contributions", "set_panel_active_view"):
                source.write_text(f"fn {name}(zone: ZonePosition) {{}}", encoding="utf-8")
                self.assertTrue(any(name in error for error in check_desktop_layout(root)))
            source.write_text("fn close_panel(panel: PanelId) {} fn toggle_panel_visibility() {} fn set_panel_open() {}", encoding="utf-8")
            self.assertEqual(check_desktop_layout(root), [])
            source.write_text("struct PanelHost { position: ZonePosition }", encoding="utf-8")
            self.assertTrue(any("二重保持" in error for error in check_desktop_layout(root)))

    def test_client_terminal_ui_is_a_feature_path(self):
        """client/terminal-ui/ も Feature として扱い、viewport への直接依存を拒否する（#461）。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "client/terminal-ui/src/view.rs"
            source.parent.mkdir(parents=True)
            source.write_text('fn f(window: &Window) { window.viewport_size(); }\n', encoding="utf-8")
            self.assertTrue(
                any("viewport" in error for error in check_desktop_layout(root))
            )

    def test_comment_old_zone_api_is_allowed(self):
        """コメント内の旧Zone API署名はエラーにしない。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "client/shell/src/example.rs"
            source.parent.mkdir(parents=True)
            source.write_text('// fn close_panel(zone: ZonePosition) {}\n', encoding="utf-8")
            self.assertEqual(check_desktop_layout(root), [])

    def test_real_old_zone_api_is_rejected(self):
        """実コードの旧Zone API署名はエラーにする。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "client/shell/src/example.rs"
            source.parent.mkdir(parents=True)
            source.write_text('fn close_panel(zone: ZonePosition) {}', encoding="utf-8")
            self.assertTrue(any("close_panel" in error for error in check_desktop_layout(root)))

    def test_comment_panelhost_position_is_allowed(self):
        """コメント内のPanelHost.positionはエラーにしない。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "client/shell/src/example.rs"
            source.parent.mkdir(parents=True)
            source.write_text('// struct PanelHost { position: ZonePosition }', encoding="utf-8")
            self.assertEqual(check_desktop_layout(root), [])

    def test_real_panelhost_position_is_rejected(self):
        """実コードのPanelHost.positionはエラーにする。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "client/shell/src/example.rs"
            source.parent.mkdir(parents=True)
            source.write_text('struct PanelHost { position: ZonePosition }', encoding="utf-8")
            self.assertTrue(any("二重保持" in error for error in check_desktop_layout(root)))

    def test_comment_old_zone_save_name_is_allowed(self):
        """コメント内の旧Zone保存名はエラーにしない。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "client/shell/src/layout.rs"
            source.parent.mkdir(parents=True)
            source.write_text('// legacy value: "left-panel"', encoding="utf-8")
            self.assertEqual(check_desktop_layout(root), [])

    def test_real_old_zone_save_name_is_rejected(self):
        """実文字列の旧Zone保存名はエラーにする。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "client/shell/src/layout.rs"
            source.parent.mkdir(parents=True)
            source.write_text('const VALUE: &str = "left-panel";', encoding="utf-8")
            self.assertTrue(any("left-panel" in error for error in check_desktop_layout(root)))

    def test_block_comment_old_zone_api_is_allowed(self):
        """ブロックコメント内の旧Zone API署名もエラーにしない。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "client/shell/src/example.rs"
            source.parent.mkdir(parents=True)
            source.write_text('/* fn close_panel(zone: ZonePosition) {} */', encoding="utf-8")
            self.assertEqual(check_desktop_layout(root), [])


if __name__ == "__main__":
    unittest.main()
