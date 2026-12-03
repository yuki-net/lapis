"""Host route: Windows の Host 検証（test / build）。"""

import sys

from tools.ci.model import NODE_VERSION, PYTHON_VERSION, WASM_BINDGEN_VERSION, Route, Step


def py(*args):
    return [sys.executable, *args]


ROUTE = Route(
    key="host",
    name="Host",
    runs_on=("windows",),
    # Host の test / build の検証で約 30 分。承認済み拡張の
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
        Step("Check architecture", py("tools/check.py", "host", "architecture")),
        # Test Host より先に依存クレートをまとめてビルドする。cold cache でも
        # Test Host の 20 分枠が依存クレートのコンパイルで潰れないようにするため。
        # `cargo test -p host-app --all-targets` が全ターゲットをビルドするため、旧
        # "Build Host" のような独立した build step は不要。Web ページサーバー
        # （snowfairy-web）のビルドと test は web route が持つため、ここではビルドしない。
        Step(
            "Build host bins",
            ["cargo", "build", "--locked", "-p", "host-app", "--bins"],
            timeout_minutes=25,
            paths=(
                "host/", "protocol/", "external-extensions/", "apps/",
                # 依存・feature の変更はどのクレートのビルドにも効くため絞らない。
                "Cargo.toml", "Cargo.lock", ".cargo/",
            ),
        ),
        Step("Test Host", py("tools/check.py", "host", "test"), timeout_minutes=20),
    ),
)
