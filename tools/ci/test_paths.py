"""tools/ci/paths.py のユニットテスト。"""

import unittest
import sys
import subprocess
import tempfile
import re
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from tools.ci.routes import ORDER, ROUTES
from tools.ci.paths import ALL_JOBS, PATH_RULES, jobs_for_paths, worktree_paths
from tools.ci.gate import errors
from tools.ci.paths import changed_paths


class TestPathRouting(unittest.TestCase):
    """path routingロジックのテスト。"""

    def test_client_persistence_and_locales_select_rust_core(self):
        self.assertEqual(jobs_for_paths(["workbench/state/src/lib.rs"]), {"desktop", "rust_core", "web"})
        # 移設前の path も削除差分として同じ面へ割り当てる。
        self.assertEqual(jobs_for_paths(["clients/state/src/lib.rs"]), {"desktop", "rust_core", "web"})
        self.assertEqual(jobs_for_paths(["apps/desktop/persistence/src/lib.rs"]), {"desktop", "rust_core"})
        self.assertEqual(jobs_for_paths(["assets/locales/ja-JP/messages/common.json"]), {"repository", "rust_core", "desktop"})

    def test_route_names_match_the_workflow(self):
        """route の表示名は CI のジョブ名になるため、jobs.py を正とする。"""
        workflow = (Path(__file__).resolve().parents[2] / ".github/workflows/ci.yml").read_text(encoding="utf-8")
        for key in ORDER:
            self.assertIn(key, ROUTES)
        for key in ORDER:
            self.assertIn(ROUTES[key].name, {route.name for route in ROUTES.values()})
        self.assertIn("name: Plan", workflow)
        self.assertIn("name: Gate", workflow)
        self.assertIn("python -m tools.ci.run", workflow)

    def test_all_jobs_matches_route_keys(self):
        """path ルール側の job 名が jobs.py の route key と一致する。"""
        self.assertEqual(ALL_JOBS, set(ROUTES))

    def test_format_is_centralized_in_one_route(self):
        """整形チェックは 1 route に集約し、rustfmt を導入する。"""
        format_routes = [
            route
            for route in ROUTES.values()
            if any(any("fmt" in part for part in step.command) for step in route.steps)
        ]
        self.assertEqual([route.key for route in format_routes], ["format"])
        self.assertRegex(ROUTES["format"].rust_components, r"\brustfmt\b")

    def test_desktop_path_runs_desktop(self):
        self.assertIn("desktop", jobs_for_paths(["apps/desktop/app/src/main.rs"]))

    def test_dioxus_manifest_runs_the_identity_check(self):
        """Dioxus.toml の表示名は dx が読むため、app-identity の一致 test を走らせる。

        この規則が無いと apps/desktop/ の汎用規則で desktop だけが走り、
        Dioxus.toml の name だけを変える改名が CI 緑のまま drift する。
        """
        self.assertEqual(
            jobs_for_paths(["apps/desktop/app/Dioxus.toml"]),
            {"desktop", "rust_core"},
        )

    def test_web_identity_sources_run_the_identity_check(self):
        """main.ts と prototype.rs の表示名は app-identity の test が読む。

        汎用の apps/web/ 規則だけだと Web job しか走らず、これらの path だけを
        変えたときに app-identity の一致 test が CI で動かない。
        """
        for path in ("apps/web/src/main.ts", "apps/web/wasm/src/prototype.rs"):
            self.assertEqual(
                jobs_for_paths([path]),
                {"web", "rust_core"},
                path,
            )

    def test_app_identity_inputs_run_the_identity_check(self):
        """app-identity が include する manifest と Web の直書きも rust_core を起こす。"""
        for path, expected in [
            ("apps/desktop/app/Cargo.toml", {"desktop", "rust_core"}),
            ("host/app/Cargo.toml", {"host", "desktop", "rust_core"}),
            ("apps/web/index.html", {"web", "rust_core"}),
            ("apps/web/src/main.ts", {"web", "rust_core"}),
        ]:
            with self.subTest(path=path):
                self.assertEqual(jobs_for_paths([path]), expected)

    def test_extension_paths_run_both_backends(self):
        """拡張の contract は Host と Client の両方から参照するため両方の job を実行する。"""
        self.assertEqual(
            jobs_for_paths(["host/extensions/git/src/git_action.rs"]),
            {"rust_core", "host", "desktop"},
        )
        self.assertEqual(
            jobs_for_paths(["external-extensions/git/contract/src/lib.rs"]),
            {"repository", "rust_core", "host", "desktop", "web", "extensions"},
        )

    def test_moved_git_adapter_runs_rust_core_and_the_extensions_route(self):
        """#446 part 2 で Host は git adapter へ依存しないため host / desktop は起こさず、
        実 git を使う検証の受け皿となる extensions route を起こす。"""
        expected = {"rust_core", "extensions"}
        for path in (
            "external-extensions/git/adapter/src/lib.rs",
            "external-extensions/git/adapter/Cargo.toml",
            "external-extensions/git/adapter/src/git_action.rs",
            "external-extensions/git/adapter/src/git_watch.rs",
        ):
            self.assertEqual(jobs_for_paths([path]), expected, path)

    def test_git_native_package_runs_repository_rust_core_and_the_extensions_route(self):
        """#446 part 3 の git 拡張 native package。native image のビルドと e2e は
        extensions route が持ち、宣言の検査は repository が持つ。"""
        expected = {"repository", "rust_core", "extensions"}
        for path in (
            "external-extensions/git/native/src/lib.rs",
            "external-extensions/git/native/Cargo.toml",
            "external-extensions/git/native/extension.json",
            "external-extensions/git/native-build.json",
        ):
            self.assertEqual(jobs_for_paths([path]), expected, path)

    def test_git_extension_tests_run_the_extensions_route_alongside_their_crates(self):
        """実 git 拡張を使う e2e / worktree 統合テストは extensions route で実行する。
        Own crate の route はそのまま残す（fixture が無い環境では実 git を実行しない）。"""
        self.assertEqual(
            jobs_for_paths(["host/app/tests/git_extension_e2e.rs"]),
            {"host", "extensions"},
        )
        self.assertEqual(
            jobs_for_paths(["apps/desktop/app/tests/git_extension_worktrees.rs"]),
            {"desktop", "extensions"},
        )
        # それ以外の host / desktop の test は extensions route を起こさない。
        self.assertEqual(jobs_for_paths(["host/app/tests/extensions.rs"]), {"host"})
        self.assertEqual(jobs_for_paths(["apps/desktop/app/tests/project_conversations.rs"]), {"desktop"})

    def test_new_extension_paths_run_repository_and_all_rust_surfaces(self):
        """拡張の事前登録がなくても、コードと宣言・アセットを検証する。"""
        expected = {"repository", "rust_core", "host", "desktop", "web", "extensions"}
        for path in (
            "external-extensions/new-plugin/manifest.json",
            "external-extensions/new-plugin/host/src/lib.rs",
            "external-extensions/new-plugin/assets/messages/ja.json",
            "external-extensions/language-ja/extension.json",
            "external-extensions/language-ja/contributions.json",
        ):
            self.assertEqual(jobs_for_paths([path]), expected, path)

    def test_legacy_extension_and_example_paths_stay_in_their_surfaces(self):
        """#500 の移設前 path は削除差分として現れるため、同じ面へ割り当てる。"""
        self.assertEqual(
            jobs_for_paths(["extensions/git/contract/src/lib.rs"]),
            {"repository", "rust_core", "host", "desktop", "web", "extensions"},
        )
        self.assertEqual(
            jobs_for_paths(["extensions/git/adapter/src/lib.rs"]),
            {"rust_core", "extensions"},
        )
        self.assertEqual(
            jobs_for_paths(["extensions/git/native/src/lib.rs"]),
            {"repository", "rust_core", "extensions"},
        )
        self.assertEqual(
            jobs_for_paths(["examples/native-extension/src/lib.rs"]),
            {"repository", "rust_core", "extensions"},
        )

    def test_legacy_extension_routes_match_the_current_paths(self):
        """legacy rule が新配置と同じ route 集合を選ぶことを固定する（#500）。"""
        for old, new in (
            ("extensions/git/adapter/src/lib.rs", "external-extensions/git/adapter/src/lib.rs"),
            ("extensions/git/native/src/lib.rs", "external-extensions/git/native/src/lib.rs"),
            ("extensions/git/native-build.json", "external-extensions/git/native-build.json"),
            ("extensions/git/contract/src/lib.rs", "external-extensions/git/contract/src/lib.rs"),
            ("extensions/language-ja/extension.json", "external-extensions/language-ja/extension.json"),
            ("examples/native-extension/src/lib.rs", "external-extensions/examples/native-extension/src/lib.rs"),
        ):
            self.assertEqual(jobs_for_paths([old]), jobs_for_paths([new]), old)

    def test_extension_readme_runs_only_repository(self):
        """外部拡張領域の README は記述だけなので、コードの job を起こさない。"""
        self.assertEqual(
            jobs_for_paths(["external-extensions/README.md"]), {"repository"}
        )

    def test_extension_packaging_scripts_also_run_host_tests(self):
        self.assertEqual(jobs_for_paths(["tools/extensions/package.py"]), {"repository", "rust_core", "host", "extensions"})

    def test_extension_runtime_and_process_adapters_run_the_extensions_route(self):
        """拡張の native 実行と PTY の実装は extensions route でも検証する。"""
        expected = {"rust_core", "host", "desktop", "extensions"}
        for path in (
            "host/adapters/extension-runtime/src/lib.rs",
            "host/adapters/local-process/src/lib.rs",
        ):
            self.assertEqual(jobs_for_paths([path]), expected, path)

    def test_examples_run_repository_and_the_routes_that_build_them(self):
        """例は rust_core と extensions route がビルドし、repository が検査する。"""
        self.assertEqual(
            jobs_for_paths(["external-extensions/examples/native-extension/src/lib.rs"]),
            {"repository", "rust_core", "extensions"},
        )

    def test_terminal_extension_runs_only_the_surfaces_it_affects(self):
        """Terminal 拡張は契約と実装で影響する surface が分かれる。"""
        # 契約は protocol/types/terminal へ移したが、Client からも参照するため
        # wasm を含む Web も検証する。
        self.assertEqual(
            jobs_for_paths(["protocol/types/terminal/src/lib.rs"]),
            {"rust_core", "host", "desktop", "web"},
        )
        # バンドル拡張の同梱 package 宣言は host/bundled/ へ集約した（#462）。
        # stage/package と Client の宣言 test の両方が参照するため全 surface を検証する。
        self.assertEqual(
            jobs_for_paths(["host/bundled/terminal/extension.json"]),
            {"repository", "rust_core", "host", "desktop", "web", "extensions"},
        )
        self.assertEqual(
            jobs_for_paths(["host/bundled/terminal/views.json"]),
            {"repository", "rust_core", "host", "desktop", "web", "extensions"},
        )
        self.assertEqual(
            jobs_for_paths(["protocol/extension-api/native/src/lib.rs"]),
            {"rust_core", "host", "desktop", "extensions"},
        )
        # Terminal の Host 実装は host/adapters/local-terminal/ に集約した（#492, #494）。
        for path in (
            "host/adapters/local-terminal/src/lib.rs",
            "host/adapters/local-terminal/Cargo.toml",
        ):
            self.assertEqual(
                jobs_for_paths([path]), {"rust_core", "host", "desktop"}, path
            )
        # Terminal の client 側 crate は workbench/terminal/ へ移した（#461）。
        # renderer は Host 側からも参照するため host 面も、wasm でビルドされるため
        # web 面も検証する。
        expected_client = {"rust_core", "host", "desktop", "web"}
        for path in (
            "workbench/terminal/state/src/lib.rs",
            "workbench/terminal/state/Cargo.toml",
            "workbench/terminal/ui/src/lib.rs",
            "workbench/terminal/ui/Cargo.toml",
            "workbench/terminal/renderer/src/lib.rs",
            "workbench/terminal/portable-renderer/src/lib.rs",
        ):
            self.assertEqual(jobs_for_paths([path]), expected_client, path)

    def test_bundled_declaration_paths_run_all_extension_surfaces(self):
        """host/bundled/ の宣言は stage と Client の test の両方に影響する。"""
        self.assertEqual(
            jobs_for_paths(["host/bundled/terminal/contributions.json"]),
            {"repository", "rust_core", "host", "desktop", "web", "extensions"},
        )

    def test_ui_path_runs_desktop_and_web(self):
        """workbench/ui は desktop-ui として wasm でもビルドされるため Web ジョブも実行する。"""
        for path in ("workbench/ui/src/root.rs", "workbench/ui/assets/IBMPlexSans-Regular.ttf"):
            self.assertEqual(jobs_for_paths([path]), {"desktop", "web"}, path)
        # 移設前の path も削除差分として同じ面へ割り当てる。
        for path in ("clients/ui/src/root.rs", "clients/ui/assets/IBMPlexSans-Regular.ttf"):
            self.assertEqual(jobs_for_paths([path]), {"desktop", "web"}, path)

    def test_workbench_paths_run_ui_surfaces(self):
        """workbench は Desktop と Web の UI に組み込まれる。"""
        for path in ("workbench/shell/src/layout.rs", "workbench/ui-kit/assets/themes/dark.json"):
            self.assertEqual(jobs_for_paths([path]), {"rust_core", "desktop", "web"}, path)

    def test_state_path_runs_web_for_wasm_build(self):
        """workbench/state は wasm ビルドの依存に入るため Web ジョブも実行する。"""
        self.assertEqual(jobs_for_paths(["workbench/state/src/lib.rs"]), {"desktop", "rust_core", "web"})
        # 移設前の path も削除差分として同じ面へ割り当てる。
        self.assertEqual(jobs_for_paths(["clients/state/src/lib.rs"]), {"desktop", "rust_core", "web"})

    def test_web_host_paths_run_web(self):
        for path in (
            "workbench/state/src/web_host/extension_terminal.rs",
            "workbench/state/src/terminal_extension/web_projection.rs",
            "clients/state/src/web_host/extension_terminal.rs",
            "clients/state/src/terminal_extension/web_projection.rs",
            "apps/web/wasm/src/entry.rs",
            "apps/web/wasm/src/startup.rs",
        ):
            self.assertIn("web", jobs_for_paths([path]), path)

    def test_wasm_build_dependency_paths_run_web(self):
        """desktop-ui の wasm 依存 crate の変更で Web ジョブが選ばれる。"""
        for path in (
            "workbench/ui/src/lib.rs",
            "workbench/state/src/lib.rs",
            "clients/ui/src/lib.rs",
            "clients/state/src/lib.rs",
            "protocol/wire-client/src/lib.rs",
            "protocol/wire/client-api/src/lib.rs",
            "protocol/wire/dto/src/lib.rs",
            "protocol/types/document/src/lib.rs",
            "protocol/types/extension-ui/src/lib.rs",
        ):
            self.assertIn("web", jobs_for_paths([path]), path)

    def test_host_internal_path_runs_only_host(self):
        self.assertEqual(jobs_for_paths(["host/app/src/main.rs"]), {"host"})
        self.assertEqual(jobs_for_paths(["host/app/src/terminal.rs"]), {"host"})

    def test_host_readme_runs_only_repository(self):
        """Host の README は記述だけなので、コードの job を起こさない。"""
        self.assertEqual(jobs_for_paths(["host/README.md"]), {"repository"})

    def test_deleted_host_crate_paths_stay_in_the_rust_surfaces(self):
        """移動で消えた旧 path でも全 job を起こさない。"""
        for path in ("host/terminal/src/lib.rs", "host/adapters/terminal/src/lib.rs"):
            self.assertEqual(
                jobs_for_paths([path]), {"rust_core", "host", "desktop"}, path
            )

    def test_host_public_boundary_runs_desktop(self):
        for path in (
            "host/app/src/lib.rs",
            "host/app/src/client.rs",
            "host/app/src/profile.rs",
        ):
            self.assertEqual(jobs_for_paths([path]), {"host", "desktop"})
        # Cargo manifest は app-identity の一致 test が読む。
        self.assertEqual(
            jobs_for_paths(["host/app/Cargo.toml"]),
            {"host", "desktop", "rust_core"},
        )

    def test_protocol_and_client_transport_keep_cross_surface_ci(self):
        expected = {"rust_core", "host", "desktop", "web"}
        self.assertEqual(jobs_for_paths(["protocol/wire/client-api/src/lib.rs"]), expected)
        self.assertEqual(jobs_for_paths(["protocol/wire-client/src/lib.rs"]), expected)
        self.assertEqual(jobs_for_paths(["protocol/wire/dto/src/lib.rs"]), expected)

    def test_legacy_contract_paths_stay_in_the_same_surfaces(self):
        """移設前の path は削除差分として現れるため、全 job を起こさない。"""
        expected = {"rust_core", "host", "desktop", "web"}
        for path in (
            "contracts/protocol/src/lib.rs",
            "contracts/transport/wire/src/lib.rs",
            "contracts/domain/document/src/lib.rs",
            "clients/transport/src/lib.rs",
        ):
            self.assertEqual(jobs_for_paths([path]), expected, path)
        self.assertEqual(
            jobs_for_paths(["contracts/extension-api/native/src/lib.rs"]),
            {"rust_core", "host", "desktop"},
        )

    def test_protocol_readmes_run_only_repository(self):
        for path in ("protocol/README.md", "protocol/extension-api/README.md"):
            self.assertEqual(jobs_for_paths([path]), {"repository"}, path)

    def test_backend_transport_runs_rust_surfaces(self):
        expected = {"rust_core", "host", "desktop"}
        self.assertEqual(jobs_for_paths(["host/transport/remote/src/lib.rs"]), expected)

    def test_web_page_server_runs_web_and_rust_surfaces(self):
        expected = {"rust_core", "host", "desktop", "web"}
        self.assertEqual(jobs_for_paths(["host/transport/snowfairy-web/src/main.rs"]), expected)

    def test_rust_core_path_runs_rust_core(self):
        jobs = jobs_for_paths(["protocol/types/workspace/src/lib.rs"])
        self.assertIn("rust_core", jobs)

    def test_host_domain_path_runs_rust_surfaces(self):
        self.assertEqual(
            jobs_for_paths(["host/runtime/src/domain/document.rs"]),
            {"rust_core", "host", "desktop"},
        )

    def test_web_path_runs_web(self):
        for path in ("apps/web/package.json", "apps/web/wasm/src/lib.rs"):
            self.assertIn("web", jobs_for_paths([path]), path)

    def test_removed_web_path_stays_in_web(self):
        """移設前の path は削除差分で現れるため、全 job を起こさない。"""
        self.assertEqual(jobs_for_paths(["clients/web/package.json"]), {"web"})

    def test_ci_definitions_run_every_route(self):
        """CI 定義を変えたときは、どの route が壊れたか分からないので全部回す。"""
        for path in ("tools/ci/run.py", "tools/ci/routes/host.py", ".github/workflows/ci.yml"):
            self.assertEqual(jobs_for_paths([path]), ALL_JOBS, path)

    def test_docs_site_paths_run_only_the_docs_site(self):
        """サイトは触ったときだけ、そのサイトの route を回す。"""
        for path in (
            "sites/docs/astro.config.mjs",
            "sites/docs/package.json",
            "sites/docs/src/content/docs/index.md",
        ):
            self.assertEqual(jobs_for_paths([path]), {"sites_docs"}, path)

    def test_docs_specs_do_not_build_the_site(self):
        self.assertEqual(jobs_for_paths(["docs/specs/architecture.md"]), {"repository"})

    def test_automation_spec_runs_only_repository(self):
        self.assertEqual(jobs_for_paths(["docs/specs/automation.md"]), {"repository"})

    def test_cargo_toml_runs_all_rust(self):
        jobs = jobs_for_paths(["Cargo.toml"])
        self.assertIn("repository", jobs)
        self.assertIn("rust_core", jobs)
        self.assertIn("host", jobs)
        self.assertIn("desktop", jobs)

    def test_unknown_path_runs_all(self):
        """未知のpathは安全側に倒して全jobを実行する。"""
        jobs = jobs_for_paths(["unknown-file.txt"])
        self.assertEqual(jobs, ALL_JOBS | {"repository"})
        self.assertEqual(jobs_for_paths(["Cargo.toml.extra"]), ALL_JOBS)

    def test_empty_paths_runs_nothing(self):
        self.assertEqual(jobs_for_paths([]), set())

    def test_infrastructure_runs_rust_core_and_host(self):
        """infrastructureはRust CoreとHostの両方に影響する。"""
        jobs = jobs_for_paths(["host/adapters/platform/src/lib.rs"])
        self.assertIn("rust_core", jobs)
        self.assertIn("host", jobs)

    def test_tools_paths_run_repository(self):
        self.assertIn("repository", jobs_for_paths(["tools/check.py"]))

    def test_release_tooling_runs_repository(self):
        """リリース CLI は Python テストだけが読み、Rust 側は静的 fixture を読む。"""
        for path in (
            "tools/release/cli.py",
            "tools/release/manifest.py",
            "tools/release/layout.py",
            "tools/release/package.py",
        ):
            self.assertEqual(jobs_for_paths([path]), {"repository"})

    def test_release_registry_runs_desktop_because_the_launcher_embeds_it(self):
        self.assertEqual(jobs_for_paths(["tools/release/trusted-keys.json"]), {"repository", "desktop"})

    def test_launcher_runs_desktop_and_rust_core(self):
        self.assertEqual(jobs_for_paths(["apps/launcher/src/main.rs"]), {"desktop", "rust_core"})

    def test_ci_workflow_runs_repository(self):
        self.assertIn("repository", jobs_for_paths([".github/workflows/ci.yml"]))

    def test_gpui_patch_runs_desktop(self):
        self.assertIn("desktop", jobs_for_paths(["tools/patches/gpui-0.2.2-windows.patch"]))

    def test_multiple_paths_combine_jobs(self):
        """複数のpathが異なるjobを要求する場合、合体される。"""
        jobs = jobs_for_paths([
            "apps/desktop/app/src/main.rs",
            "host/app/src/main.rs",
        ])
        self.assertIn("desktop", jobs)
        self.assertIn("host", jobs)

    def test_path_rules_are_exhaustive(self):
        """PATH_RULES の pattern が重複していないことを確認。"""
        seen = set()
        for patterns, _ in PATH_RULES:
            for pattern in patterns:
                self.assertNotIn(pattern, seen, f"重複するpattern: {pattern}")
                seen.add(pattern)

    def test_windows_dev_commands_are_selected(self):
        for path in ("tools/stop_dev_host.ps1", "tools/test_dev_commands.py", "tools/test_dev_session.py", "tools/dev-session/src/main.rs", ".run/Run Desktop.run.xml", ".cargo/config.toml"):
            self.assertIn("dev_commands", jobs_for_paths([path]))
        self.assertNotIn("dev_commands", jobs_for_paths(["tools/other.py"]))

    def test_gate_checks_mapped_jobs_and_expected_skips(self):
        for route, path in (("desktop", "apps/desktop/app/src/main.rs"), ("host", "host/app/src/main.rs")):
            selected = sorted(jobs_for_paths([path]))
            needs = {
                "plan": {"result": "success"},
                "ci": {"result": "success"},
            }
            self.assertEqual(errors(selected, needs, len(selected)), [])
            if not selected:
                self.assertTrue(errors(selected, needs, 1))
                continue
            for result in ("failure", "cancelled", "timed_out", "skipped"):
                needs["ci"]["result"] = result
                self.assertTrue(errors(selected, needs, len(selected)), result)
            needs["ci"]["result"] = "success"
            needs["plan"]["result"] = "failure"
            self.assertTrue(errors(selected, needs, len(selected)))

    def test_diff_uses_given_parent_for_stacked_pr_and_push(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            def git(*args):
                return subprocess.check_output(["git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid", "-c", "core.hooksPath=", *args], cwd=root).decode().strip()
            git("init")
            (root / "parent.txt").write_text("a")
            git("add", ".")
            git("commit", "-m", "base")
            base = git("rev-parse", "HEAD")
            (root / "parent.txt").write_text("b")
            git("commit", "-am", "parent")
            parent = git("rev-parse", "HEAD")
            (root / "child.txt").write_text("c")
            git("add", ".")
            git("commit", "-m", "child")
            child = git("rev-parse", "HEAD")
            with patch("tools.ci.paths.ROOT", root):
                self.assertEqual(changed_paths(parent), ["child.txt"])
                self.assertEqual(set(changed_paths(base)), {"parent.txt", "child.txt"})
                git("mv", "child.txt", "renamed.txt")
                git("commit", "-m", "rename")
                self.assertEqual(set(changed_paths(child)), {"child.txt", "renamed.txt"})

    def test_diff_ignores_commits_that_only_the_base_has(self):
        """PR の差分は merge-base から見る（base 側の変更を削除と誤認しない）。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)

            def git(*args):
                return subprocess.check_output(
                    ["git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid",
                     "-c", "core.hooksPath=", *args],
                    cwd=root,
                ).decode().strip()

            git("init")
            (root / "shared.txt").write_text("a")
            git("add", ".")
            git("commit", "-m", "base")
            base = git("rev-parse", "HEAD")

            # base 側にだけ進んだコミット。
            (root / "base-only.txt").write_text("x")
            git("add", ".")
            git("commit", "-m", "base only")
            moved_base = git("rev-parse", "HEAD")

            # base から分岐した feature。
            git("checkout", "-b", "feature", base)
            (root / "feature-only.txt").write_text("y")
            git("add", ".")
            git("commit", "-m", "feature")

            with patch("tools.ci.paths.ROOT", root):
                self.assertEqual(
                    changed_paths(moved_base, include_worktree=False), ["feature-only.txt"]
                )

    def test_changed_paths_includes_uncommitted_and_untracked(self):
        """未コミットの変更と新規ファイルを PR の差分に足す。"""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)

            def git(*args):
                return subprocess.check_output(
                    ["git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid",
                     "-c", "core.hooksPath=", *args],
                    cwd=root,
                ).decode().strip()

            git("init")
            (root / "tracked.txt").write_text("a")
            git("add", ".")
            git("commit", "-m", "base")

            (root / "tracked.txt").write_text("b")
            (root / "untracked.txt").write_text("new")

            with patch("tools.ci.paths.ROOT", root):
                self.assertEqual(worktree_paths(), ["tracked.txt", "untracked.txt"])
                self.assertEqual(
                    changed_paths("HEAD", include_worktree=False), []
                )
                self.assertEqual(
                    changed_paths("HEAD"), ["tracked.txt", "untracked.txt"]
                )


if __name__ == "__main__":
    unittest.main()
