"""dylint route（tools/ci/routes/dylint.py）と、ライブラリ `tools/lints/dylint` の一致。

ルールを実装したのに CI で落とす対象へ入れ忘れると、警告のまま素通りする。カタログを
持たないため、実装の正本はライブラリのルール module（`src/<rule>.rs`）にする。
"""

import re
import unittest

from tools.ci.model import ROOT
from tools.ci.routes import dylint as route


class DylintRouteTests(unittest.TestCase):
    def test_route_fails_on_every_rule(self):
        """実装したルールは、すべて CI で落とす対象（`RULES`）に入れる。"""
        implemented = {
            path.stem.replace("_", "-")
            for path in (ROOT / route.LIBRARY / "src").glob("*.rs")
            if path.stem != "lib"
        }
        self.assertEqual(set(route.RULES), implemented)

    def test_version_matches_the_library(self):
        """cargo-dylint と dylint_linting の版がずれると、dylint はライブラリを読まない。"""
        manifest = (ROOT / route.LIBRARY / "Cargo.toml").read_text(encoding="utf-8")
        version = re.search(r'(?m)^dylint_linting\s*=\s*"([^"]+)"', manifest)
        self.assertIsNotNone(version, "dylint_linting の版が読めない")
        self.assertEqual(route.VERSION, version.group(1))


if __name__ == "__main__":
    unittest.main()
