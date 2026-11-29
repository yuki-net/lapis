"""Host route: Windows の Host 検証（test / build と Web 公開の検証）。"""

import sys

from scripts.ci.model import NODE_VERSION, PYTHON_VERSION, WASM_BINDGEN_VERSION, Route, Step


def py(*args):
    return [sys.executable, *args]


ROUTE = Route(
    key="host",
    name="Host",
    runs_on=("windows",),
    # Host の test / build と Web 公開の検証で約 30 分。承認済み拡張の
    # native / PTY 検証は extensions route が持つため、ここには含めない。
    # job の後処理で target/ のキャッシュ保存に数分かかるので、上限は
    # 保存分を含めて決める。
    timeout_minutes=45,
    python=PYTHON_VERSION,
    node=NODE_VERSION,
    rust=True,
    rust_components="rustfmt, clippy",
    rust_targets="wasm32-wasip2, wasm32-unknown-unknown",
    wasm_bindgen=WASM_BINDGEN_VERSION,
    cache=True,
    # Step.paths の判定で base との merge-base まで見るため全履歴を取る。
    checkout_depth=0,
    steps=(
        Step("Check architecture", py("scripts/check.py", "host", "architecture")),
        # Test Host より先に依存クレートをまとめてビルドする。cold cache でも
        # Test Host の 20 分枠が依存クレートのコンパイルで潰れないようにするため。
        # `cargo test -p host --all-targets` が全ターゲットをビルドするため、旧
        # "Build Host" のような独立した build step は不要。web 公開テストが必要と
        # する lapis-web バイナリだけはここでビルドする。
        Step(
            "Build host and web bins",
            ["cargo", "build", "--locked", "-p", "host", "-p", "lapis-web", "--bins"],
            timeout_minutes=25,
            paths=(
                "host/", "protocol/", "extensions/", "apps/",
                # 依存・feature の変更はどのクレートのビルドにも効くため絞らない。
                "Cargo.toml", "Cargo.lock", ".cargo/",
            ),
        ),
        Step("Test Host", py("scripts/check.py", "host", "test"), timeout_minutes=20),
        # paths は build step の部分集合なので、この step が走る変更では
        # 必ず先に lapis-web バイナリがビルドされている。
        Step(
            "Test managed Web publication",
            ["cargo", "test", "--locked", "-p", "host", "--test", "managed_web_auth",
             "managed_host_owns_web_publication_and_stops_it_on_exit", "--", "--ignored"],
            env={"LAPIS_TEST_WEB_EXECUTABLE": "{root}/target/debug/lapis-web{exe}"},
            paths=(
                "host/transport/web/", "host/app/src/web_publisher.rs", "apps/web/",
                "Cargo.toml", "Cargo.lock", ".cargo/",
            ),
        ),
    ),
)
