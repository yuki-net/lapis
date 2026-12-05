import base64
import hashlib
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile

from tools.extensions.package import package
from tools.extensions.check import bundled_roots, check
from tools.extensions.bundle import bundle
from tools.extensions.dev_bundle import prepare
from tools.extensions.stage import stage
from tools.release import ed25519
from tools.release.manifest import canonical_bytes


class PackageTests(unittest.TestCase):
    def test_stage_builds_native_adapter_without_changing_other_extensions(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source, output, target = root / "extensions", root / "staged", root / "target"
            component = source / "terminal" / "component"
            component.mkdir(parents=True)
            (component / "extension.json").write_text(json.dumps({
                "id": "example.terminal", "version": "1.0.0",
                "requires": [{"contract": "snowfairy.extension", "minimum": "1.0.0", "maximum": "1.0.0"}],
                "files": ["extension.wasm", "views.json"]
            }), encoding="utf-8")
            (component / "Cargo.toml").write_text("", encoding="utf-8")
            (component / "views.json").write_text("{}", encoding="utf-8")
            native = source / "terminal" / "native"
            native.mkdir()
            (native / "Cargo.toml").write_text("", encoding="utf-8")
            (source / "terminal" / "native-build.json").write_text('{"manifest":"native/Cargo.toml"}', encoding="utf-8")
            artifact = target / "debug" / "terminal.dll"
            artifact.parent.mkdir(parents=True)
            artifact.write_bytes(b"native")
            with patch("tools.extensions.stage.sys.platform", "win32"), \
                 patch("tools.extensions.stage.platform.machine", return_value="AMD64"), \
                 patch("tools.extensions.stage.subprocess.run") as build:
                build.return_value.stdout = json.dumps({"reason": "compiler-artifact", "manifest_path": str(native / "Cargo.toml"), "target": {"kind": ["cdylib"]}, "filenames": [str(artifact)]})
                self.assertEqual(stage(source, output, target, release=False), ["example.terminal"])
            build.assert_called_once()
            definition = json.loads((output / "terminal" / "extension.json").read_text(encoding="utf-8"))
            self.assertIn("native/windows-x86_64.dll", definition["files"])
            self.assertNotIn("extension.wasm", definition["files"])
            self.assertIn("snowfairy.extension.native-abi", [item["contract"] for item in definition["requires"]])
            self.assertEqual((output / "terminal" / "native/windows-x86_64.dll").read_bytes(), b"native")
            self.assertEqual((output / "terminal" / "views.json").read_text(), "{}")

    def test_stage_builds_native_only_extension_from_native_manifest(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source, output, target = root / "extensions", root / "staged", root / "target"
            # extension.json + Cargo.toml + native-build.json の native-only 拡張
            # （external-extensions/git-native と同じ形）。
            native = source / "git-native"
            native.mkdir(parents=True)
            (native / "extension.json").write_text(json.dumps({
                "id": "snowfairy.git", "version": "1.0.0",
                "requires": [{"contract": "snowfairy.extension", "minimum": "1.0.0", "maximum": "1.0.0"}],
                "capabilities": [{"id": "workspace.git.read", "version": "1.0.0"}],
                "files": ["extension.wasm"]
            }), encoding="utf-8")
            (native / "Cargo.toml").write_text("", encoding="utf-8")
            (native / "native-build.json").write_text('{"manifest":"Cargo.toml"}', encoding="utf-8")
            artifact = target / "debug" / "git_extension_native.dll"
            artifact.parent.mkdir(parents=True)
            artifact.write_bytes(b"native")
            with patch("tools.extensions.stage.sys.platform", "win32"), \
                 patch("tools.extensions.stage.platform.machine", return_value="AMD64"), \
                 patch("tools.extensions.stage.subprocess.run") as build:
                build.return_value.stdout = json.dumps({"reason": "compiler-artifact", "manifest_path": str(native / "Cargo.toml"), "target": {"kind": ["cdylib"]}, "filenames": [str(artifact)]})
                self.assertEqual(stage(source, output, target, release=False), ["snowfairy.git"])
            definition = json.loads((output / "git-native" / "extension.json").read_text(encoding="utf-8"))
            self.assertEqual(definition["id"], "snowfairy.git")
            self.assertEqual(definition["files"], ["native/windows-x86_64.dll"])
            self.assertIn("snowfairy.extension.native-abi", [item["contract"] for item in definition["requires"]])
            self.assertEqual(definition["capabilities"], [{"id": "workspace.git.read", "version": "1.0.0"}])
            self.assertEqual((output / "git-native" / "native" / "windows-x86_64.dll").read_bytes(), b"native")

    def test_stage_skips_native_only_extension_on_other_platforms(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source, output, target = root / "extensions", root / "staged", root / "target"
            native = source / "git-native"
            native.mkdir(parents=True)
            (native / "extension.json").write_text(json.dumps({
                "id": "snowfairy.git", "version": "1.0.0",
                "requires": [{"contract": "snowfairy.extension", "minimum": "1.0.0", "maximum": "1.0.0"}],
                "files": ["extension.wasm"]
            }), encoding="utf-8")
            (native / "Cargo.toml").write_text("", encoding="utf-8")
            (native / "native-build.json").write_text('{"manifest":"Cargo.toml"}', encoding="utf-8")
            data = source / "language"
            data.mkdir()
            (data / "extension.json").write_text(json.dumps({
                "id": "example.language", "version": "1.0.0",
                "requires": [{"contract": "snowfairy.extension", "minimum": "1.0.0", "maximum": "1.0.0"}],
                "files": ["data.json"]
            }), encoding="utf-8")
            (data / "data.json").write_text("{}", encoding="utf-8")
            with patch("tools.extensions.stage.sys.platform", "linux2"):
                self.assertEqual(stage(source, output, target, release=False), ["example.language"])
            self.assertFalse((output / "git-native").exists())

    def test_stage_discovers_data_and_wasm_components(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source, output, target = root / "extensions", root / "staged", root / "target"
            data = source / "language"
            data.mkdir(parents=True)
            (data / "extension.json").write_text(json.dumps({
                "id": "example.language", "version": "1.0.0",
                "requires": [{"contract": "snowfairy.extension", "minimum": "1.0.0", "maximum": "1.0.0"}],
                "files": ["data.json"]
            }), encoding="utf-8")
            (data / "data.json").write_text("{}", encoding="utf-8")
            component = source / "terminal" / "component"
            component.mkdir(parents=True)
            (component / "extension.json").write_text(json.dumps({
                "id": "example.terminal", "version": "1.0.0",
                "requires": [{"contract": "snowfairy.extension", "minimum": "1.0.0", "maximum": "1.0.0"}],
                "files": ["extension.wasm"]
            }), encoding="utf-8")
            (component / "Cargo.toml").write_text(
                '[package]\nname="example-terminal"\n[lib]\ncrate-type=["cdylib"]\n',
                encoding="utf-8",
            )
            artifact = target / "wasm32-wasip2" / "debug" / "example_terminal.wasm"
            artifact.parent.mkdir(parents=True)
            artifact.write_bytes(b"component")
            with patch("tools.extensions.stage.subprocess.run") as build:
                build.return_value.stdout = json.dumps({"reason": "compiler-artifact", "target": {"kind": ["cdylib"]}, "filenames": [str(artifact)]})
                self.assertEqual(stage(source, output, target, release=False),
                                 ["example.language", "example.terminal"])
            build.assert_called_once()
            self.assertEqual((output / "terminal" / "extension.wasm").read_bytes(), b"component")
            self.assertEqual((output / "language" / "data.json").read_text(), "{}")

    def test_external_example_uses_current_public_wit(self):
        root = Path(__file__).resolve().parents[2]
        self.assertEqual(
            (root / "external-extensions/examples/external-extension/wit/deps/lifecycle/extension.wit").read_bytes(),
            (root / "protocol/extension-api/wit/v1/extension.wit").read_bytes(),
        )
        self.assertEqual(
            (root / "external-extensions/examples/external-extension/wit/deps/dispatch/dispatch.wit").read_bytes(),
            (root / "protocol/extension-api/wit/dispatch-v1/dispatch.wit").read_bytes(),
        )
        self.assertEqual(
            (root / "external-extensions/examples/pty-extension/wit/deps/pty/pty.wit").read_bytes(),
            (root / "protocol/extension-api/wit/pty-v1/pty.wit").read_bytes(),
        )
        self.assertEqual(
            (root / "external-extensions/examples/pty-extension/wit/deps/dispatch/dispatch.wit").read_bytes(),
            (root / "protocol/extension-api/wit/dispatch-v1/dispatch.wit").read_bytes(),
        )

    def test_japanese_package_matches_current_bundled_messages(self):
        root = Path(__file__).resolve().parents[2]
        package = json.loads((root / "external-extensions/language-ja/contributions.json").read_text(encoding="utf-8"))
        messages = json.loads((root / "assets/locales/ja-JP/messages/common.json").read_text(encoding="utf-8"))
        self.assertEqual(package["translations"][0]["messages"], messages)
        self.assertEqual(
            (root / "external-extensions/examples/pty-extension/wit/deps/pty/pty.wit").read_bytes(),
            (root / "protocol/extension-api/wit/pty-v1/pty.wit").read_bytes(),
        )

    def test_check_validates_native_manifest_without_a_built_image(self):
        with tempfile.TemporaryDirectory() as temporary:
            source = Path(temporary) / "extensions"
            native = source / "git-native"
            native.mkdir(parents=True)
            (native / "extension.json").write_text(json.dumps({
                "id": "snowfairy.git", "version": "1.0.0",
                "requires": [{"contract": "snowfairy.extension", "minimum": "1.0.0", "maximum": "1.0.0"}],
                "capabilities": [{"id": "workspace.git.read", "version": "1.0.0"}],
                "files": ["extension.wasm"]
            }), encoding="utf-8")
            (native / "native-build.json").write_text(
                json.dumps({"manifest": "Cargo.toml"}), encoding="utf-8"
            )
            self.assertEqual(check(source), ["snowfairy.git"])

    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)
        (self.root / "extension.wasm").write_bytes(b"component")
        self.metadata = {
            "id": "dev.example.hello", "version": "1.0.0",
            "requires": [{"contract": "snowfairy.extension", "minimum": "1.0.0", "maximum": "1.0.0"}],
            "files": ["extension.wasm"],
        }
        self.write_metadata()

    def write_metadata(self):
        (self.root / "extension.json").write_text(json.dumps(self.metadata), encoding="utf-8")

    def test_signed_package_has_verifiable_manifest_and_matching_file(self):
        seed = bytes(range(32))
        output = self.root / "out.snowfairy"
        package(self.root, output, seed=seed, key_id="publisher")
        with zipfile.ZipFile(output) as archive:
            manifest = json.loads(archive.read("manifest.json"))
            signature = base64.b64decode(manifest.pop("signature"))
            self.assertTrue(ed25519.verify(ed25519.public_key(seed), canonical_bytes(manifest), signature))
            self.assertEqual(manifest["files"][0]["sha256"], hashlib.sha256(archive.read("extension.wasm")).hexdigest())

    def test_bundled_flag_is_carried_into_the_signed_manifest(self):
        self.metadata["bundled"] = True
        self.write_metadata()
        seed = bytes(range(32))
        output = self.root / "out.snowfairy"
        package(self.root, output, seed=seed, key_id="publisher")
        with zipfile.ZipFile(output) as archive:
            manifest = json.loads(archive.read("manifest.json"))
            self.assertIs(manifest["bundled"], True)
            signature = base64.b64decode(manifest.pop("signature"))
            # bundled は署名対象に含まれる。
            self.assertTrue(ed25519.verify(ed25519.public_key(seed), canonical_bytes(manifest), signature))

    def test_dispatch_is_carried_into_the_signed_manifest(self):
        self.metadata["dispatch"] = {
            "default": "workspace.git.write",
            "operations": {"git.v1.status": "workspace.git.read"},
            "manage_operations": ["git.v1.worktree"],
        }
        self.write_metadata()
        seed = bytes(range(32))
        output = self.root / "out.snowfairy"
        package(self.root, output, seed=seed, key_id="publisher")
        with zipfile.ZipFile(output) as archive:
            manifest = json.loads(archive.read("manifest.json"))
            # Host は package の宣言だけを読むため、署名対象の manifest に写す必要がある。
            self.assertEqual(manifest["dispatch"], self.metadata["dispatch"])
            signature = base64.b64decode(manifest.pop("signature"))
            self.assertTrue(ed25519.verify(ed25519.public_key(seed), canonical_bytes(manifest), signature))

    def test_manage_operations_must_be_a_unique_array(self):
        for bad in ("git.v1.worktree", ["git.v1.worktree", "git.v1.worktree"], [1]):
            self.metadata["dispatch"] = {"manage_operations": bad}
            self.write_metadata()
            with self.assertRaises(ValueError):
                package(self.root, self.root / "out.snowfairy", seed=None, key_id=None)

    def test_bundled_accepts_only_true_and_unknown_keys_are_rejected(self):
        for bad in (False, "yes", 1):
            self.metadata["bundled"] = bad
            self.write_metadata()
            with self.assertRaises(ValueError):
                package(self.root, self.root / "out.snowfairy", seed=None, key_id=None)
        self.metadata["bundled"] = True
        self.metadata["extra"] = 1
        self.write_metadata()
        with self.assertRaises(ValueError):
            package(self.root, self.root / "out.snowfairy", seed=None, key_id=None)

    def test_repository_bundled_extensions_are_marked_bundled(self):
        root = Path(__file__).resolve().parents[2]
        # バンドル拡張の宣言は host/bundled/、切り離し可能な拡張は external-extensions/ に置く（#462 / #500）。
        discovered = check(*bundled_roots(root))
        metadata = json.loads((root / "host/bundled/terminal/extension.json").read_text(encoding="utf-8"))
        self.assertIs(metadata.get("bundled"), True)
        self.assertIn(metadata["id"], discovered)
        self.assertIn("snowfairy.language.ja", discovered)
        self.assertIn("snowfairy.git", discovered)

    def test_capabilities_are_signed_in_new_schema(self):
        self.metadata["capabilities"] = [{"id": "process.pty", "version": "1.0.0"}]
        self.write_metadata()
        seed = bytes(range(32))
        output = self.root / "out.snowfairy"
        package(self.root, output, seed=seed, key_id="publisher")
        with zipfile.ZipFile(output) as archive:
            manifest = json.loads(archive.read("manifest.json"))
        signature = base64.b64decode(manifest.pop("signature"))
        self.assertEqual(manifest["schema"], 2)
        self.assertTrue(ed25519.verify(ed25519.public_key(seed), canonical_bytes(manifest), signature))
        manifest["capabilities"][0]["version"] = "2.0.0"
        self.assertFalse(ed25519.verify(ed25519.public_key(seed), canonical_bytes(manifest), signature))

    def test_rejects_invalid_or_duplicate_capabilities(self):
        for items in ([{"id": "process.pty", "version": "0.1.0"}],
                      [{"id": "Process", "version": "1.0.0"}],
                      [{"id": "process.pty", "version": "1.0.0"}] * 2):
            self.metadata["capabilities"] = items
            self.write_metadata()
            with self.assertRaises(ValueError):
                package(self.root, self.root / "out.snowfairy", seed=None, key_id=None)

    def test_unsigned_package_requires_development_choice_at_call_site(self):
        output = self.root / "out.snowfairy"
        package(self.root, output, seed=None, key_id=None)
        with zipfile.ZipFile(output) as archive:
            manifest = json.loads(archive.read("manifest.json"))
        self.assertNotIn("signature", manifest)
        with self.assertRaises(ValueError):
            package(self.root, output, seed=bytes(32), key_id=None)

    def test_rejects_unsafe_and_case_colliding_paths_without_replacing_output(self):
        output = self.root / "out.snowfairy"
        output.write_bytes(b"existing")
        for paths in (["../outside"], ["manifest.json"], ["extension.wasm", "EXTENSION.WASM"]):
            self.metadata["files"] = paths
            self.write_metadata()
            with self.assertRaises(ValueError):
                package(self.root, output, seed=None, key_id=None)
            self.assertEqual(output.read_bytes(), b"existing")

    def test_rejects_symlink_and_input_as_output(self):
        with self.assertRaises(ValueError):
            package(self.root, self.root / "extension.wasm", seed=None, key_id=None)
        self.assertEqual((self.root / "extension.wasm").read_bytes(), b"component")
        link = self.root / "linked.wasm"
        try:
            link.symlink_to(self.root / "extension.wasm")
        except OSError:
            self.skipTest("symlink を作成できません")
        self.metadata["files"] = ["linked.wasm"]
        self.write_metadata()
        with self.assertRaises(ValueError):
            package(self.root, self.root / "out.snowfairy", seed=None, key_id=None)

    def test_check_discovers_extensions_and_rejects_duplicate_ids(self):
        extensions = self.root / "extensions"
        extensions.mkdir()
        first = extensions / "first"
        first.mkdir()
        (first / "extension.json").write_text(json.dumps(self.metadata), encoding="utf-8")
        (first / "extension.wasm").write_bytes(b"first")
        (extensions / "not-yet-packaged").mkdir()
        self.assertEqual(check(extensions), ["dev.example.hello"])
        second = extensions / "second"
        second.mkdir()
        (second / "extension.json").write_text(json.dumps(self.metadata), encoding="utf-8")
        (second / "extension.wasm").write_bytes(b"second")
        with self.assertRaises(ValueError):
            check(extensions)

    def test_release_bundle_contains_signed_discovered_extensions(self):
        extensions = self.root / "extensions"
        extensions.mkdir()
        source = extensions / "language"
        source.mkdir()
        (source / "extension.json").write_text(json.dumps(self.metadata), encoding="utf-8")
        (source / "extension.wasm").write_bytes(b"component")
        output = self.root / "bundled"
        seed = bytes(range(32))
        bundle(extensions, output, key_id="publisher", seed=seed)
        with zipfile.ZipFile(output / "0000.snowfairy") as archive:
            manifest = json.loads(archive.read("manifest.json"))
            signature = base64.b64decode(manifest.pop("signature"))
            self.assertTrue(ed25519.verify(ed25519.public_key(seed), canonical_bytes(manifest), signature))
            self.assertEqual(manifest["id"], "dev.example.hello")
        second = self.root / "bundled-second"
        bundle(extensions, second, key_id="publisher", seed=seed)
        self.assertEqual((output / "0000.snowfairy").read_bytes(), (second / "0000.snowfairy").read_bytes())
        with self.assertRaises(ValueError):
            bundle(extensions, output, key_id="publisher", seed=seed)

    def test_development_bundle_trust_is_scoped_to_each_session(self):
        extensions = self.root / "extensions"
        source = extensions / "example"
        source.mkdir(parents=True)
        (source / "extension.json").write_text(json.dumps(self.metadata), encoding="utf-8")
        (source / "extension.wasm").write_bytes(b"component")
        first, second = self.root / "first", self.root / "second"
        prepare(extensions, first, self.root / "target")
        prepare(extensions, second, self.root / "target")
        registries = []
        for session in (first, second):
            registry = json.loads((session / "hosts/extensions/trusted-keys.json").read_text(encoding="utf-8"))
            public = base64.b64decode(registry["keys"]["snowfairy-dev-session"])
            registries.append(public)
            with zipfile.ZipFile(session / "bin/bundled-extensions/0000.snowfairy") as archive:
                manifest = json.loads(archive.read("manifest.json"))
            signature = base64.b64decode(manifest.pop("signature"))
            self.assertTrue(ed25519.verify(public, canonical_bytes(manifest), signature))
        self.assertNotEqual(*registries)
        with self.assertRaises(ValueError):
            prepare(extensions, first, self.root / "target")

    def test_development_bundle_reuses_persistent_key_without_losing_other_keys(self):
        extensions = self.root / "extensions"
        source = extensions / "example"
        source.mkdir(parents=True)
        (source / "extension.json").write_text(json.dumps(self.metadata), encoding="utf-8")
        (source / "extension.wasm").write_bytes(b"component")
        hosts, key = self.root / "hosts", self.root / "private/dev-key"
        registry = hosts / "extensions/trusted-keys.json"
        registry.parent.mkdir(parents=True)
        existing = base64.b64encode(ed25519.public_key(bytes(range(32)))).decode("ascii")
        registry.write_text(json.dumps({"schema": 1, "keys": {"existing": existing}}), encoding="utf-8")
        prepare(extensions, self.root / "first", self.root / "target", hosts=hosts, key_file=key)
        first = json.loads(registry.read_text(encoding="utf-8"))
        prepare(extensions, self.root / "second", self.root / "target", hosts=hosts, key_file=key)
        second = json.loads(registry.read_text(encoding="utf-8"))
        self.assertEqual(first, second)
        self.assertEqual(first["keys"]["existing"], existing)
        self.assertEqual(len(first["keys"]), 2)


if __name__ == "__main__":
    unittest.main()
