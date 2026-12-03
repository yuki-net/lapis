"""Extensions route: Windows の拡張 native / PTY 検証。"""

import sys

from tools.ci.model import PYTHON_VERSION, Route, Step


def py(*args):
    return [sys.executable, *args]


# 承認済み拡張の native 実行と PTY。Host の build 結果ではなく拡張側の検証なので
# 独立した route で走らせる。
# 実行順は fixture のビルドを先頭に、検証対象の依存順で並べる。
STEPS = (
    Step(
        "Build native extension fixture",
        ["cargo", "build", "--locked", "--manifest-path", "external-extensions/examples/native-extension/Cargo.toml",
         "--target-dir", "target/native-extension"],
    ),
    Step("Test extension-runtime native", ["cargo", "test", "--locked", "-p", "host-extension-runtime", "--lib", "native::tests"]),
    Step(
        "Test staged image is locked",
        ["cargo", "test", "--locked", "-p", "host-extension-runtime", "--lib",
         "staged_image_is_locked_until_extension_is_unloaded", "--", "--ignored"],
    ),
    Step(
        "Test supervisor keeps invocation context",
        ["cargo", "test", "--locked", "-p", "host-extension-runtime", "--test", "supervisor",
         "native_image_runs_in_worker_and_preserves_invocation_context", "--", "--ignored"],
    ),
    Step(
        "Test native extension host",
        ["cargo", "test", "--locked", "-p", "host-extension-runtime", "--test", "native", "--", "--ignored"],
    ),
    Step("Test local-process pty", ["cargo", "test", "--locked", "-p", "host-local-process", "pty::tests"]),
    Step(
        "Build extension host",
        ["cargo", "build", "--locked", "-p", "host-extension-runtime", "--bin", "lapis-extension-host"],
    ),
    Step(
        "Test signed native package in host",
        ["cargo", "test", "--locked", "-p", "host-app", "signed_native_package_runs_in_extension_host", "--", "--ignored"],
    ),
    Step(
        "Build pty example extension",
        ["cargo", "build", "--locked", "--manifest-path", "external-extensions/examples/pty-extension/Cargo.toml",
         "--target", "wasm32-wasip2", "--target-dir", "target/pty-extension"],
        # PTY 拡張の wasm と、それを動かす Host 側の PTY 実装だけが入力。
        paths=(
            "external-extensions/examples/pty-extension/",
            "protocol/extension-api/wit/pty-v1/",
            "host/local-process/",
            "host/extension-runtime/",
            "Cargo.toml", "Cargo.lock", ".cargo/",
        ),
    ),
    Step(
        "Test approved wasm pty",
        ["cargo", "test", "--locked", "-p", "host-app", "approved_wasm_uses_host_pty_and_shutdown_reclaims_it", "--", "--ignored"],
        paths=(
            "external-extensions/examples/pty-extension/",
            "protocol/extension-api/wit/pty-v1/",
            "host/local-process/",
            "host/extension-runtime/",
            "Cargo.toml", "Cargo.lock", ".cargo/",
        ),
    ),
    # git 拡張（#446 part 3）。native image をビルドし、Host + git 拡張の end-to-end と
    # 実 git worktree を使う統合テストをここでだけ実行する（host / desktop route は
    # fixture が無いため実 git を実行しない）。環境変数は {root} で絶対 path に展開する
    # （テストバイナリの作業ディレクトリは crate ディレクトリのため）。
    Step(
        "Build git extension native image",
        ["cargo", "build", "--locked", "-p", "ext-git-native",
         "--target-dir", "target/git-extension"],
        timeout_minutes=15,
        # route 内で常に実行する。消費側 step の paths は route 間で独立に評価されるため、
        # host/ だけを触る PR で e2e が選ばれても build が走らないと fixture が欠ける。
    ),
    Step(
        "Test git extension native unit",
        ["cargo", "test", "--locked", "-p", "ext-git-native"],
        paths=("external-extensions/git-native/",),
    ),
    Step(
        "Test git extension e2e (host)",
        ["cargo", "test", "--locked", "-p", "host-app", "--test", "git_extension_e2e"],
        timeout_minutes=20,
        env={
            "LAPIS_GIT_EXTENSION_DLL": "{root}/target/git-extension/debug/git_extension_native.dll",
            "LAPIS_DEV_EXTENSION_HOST": "{root}/target/debug/lapis-extension-host.exe",
            # fixture の欠落を skip ではなく失敗にする。route の緑 = 実 git の実行。
            "LAPIS_REQUIRE_GIT_FIXTURE": "1",
        },
        paths=(
            "host/app/tests/git_extension_e2e.rs",
            "host/app/src/",
            "external-extensions/git-adapter/",
            "external-extensions/git-contract/",
            "external-extensions/git-native/",
            "external-extensions/git-state/",
            "external-extensions/git-ui/",
            "host/extension-runtime/",
            "protocol/extension-api/",
            "Cargo.toml", "Cargo.lock", ".cargo/",
        ),
    ),
    Step(
        "Test git extension worktree integration (desktop)",
        ["cargo", "test", "--locked", "-p", "app-desktop", "--test", "git_extension_worktrees"],
        timeout_minutes=40,
        env={
            "LAPIS_GIT_EXTENSION_DLL": "{root}/target/git-extension/debug/git_extension_native.dll",
            "LAPIS_DEV_EXTENSION_HOST": "{root}/target/debug/lapis-extension-host.exe",
            # fixture の欠落を skip ではなく失敗にする。route の緑 = 実 git の実行。
            "LAPIS_REQUIRE_GIT_FIXTURE": "1",
        },
        paths=(
            "apps/desktop/tests/git_extension_worktrees.rs",
            "external-extensions/git-adapter/",
            "external-extensions/git-contract/",
            "external-extensions/git-native/",
            "external-extensions/git-state/",
            "external-extensions/git-ui/",
            "host/",
            "Cargo.toml", "Cargo.lock", ".cargo/",
        ),
    ),
)

ROUTE = Route(
    key="extensions",
    name="Extensions",
    # 承認済み拡張の native 実行は Windows の Host バイナリと PTY を前提にする。
    runs_on=("windows",),
    # Host から分離した step 群（fixture のビルドと native / PTY 検証）に加え、
    # git 拡張の e2e と実 git worktree の統合テスト（desktop crate のビルドを含む）を
    # 持つ。job の後処理で target/ のキャッシュ保存に数分かかるため、上限は
    # 保存分を含めて決める。
    timeout_minutes=90,
    python=PYTHON_VERSION,
    rust=True,
    rust_components="rustfmt, clippy",
    rust_targets="wasm32-wasip2",
    cache=True,
    # Step.paths の判定で base との merge-base まで見るため全履歴を取る。
    checkout_depth=0,
    steps=STEPS,
)
