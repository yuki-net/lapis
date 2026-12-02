"""Web route: Web クライアントのビルドと接続処理テスト。

npm は OS で実行ファイル名が違う（`npm` / `npm.cmd`）ため `{npm}` を使う。
"""

from tools.ci.model import NODE_VERSION, WASM_BINDGEN_VERSION, Route, Step

ROUTE = Route(
    key="web",
    name="Web",
    runs_on=("linux", "windows"),
    timeout_minutes=20,
    node=NODE_VERSION,
    node_cache="npm",
    node_cache_path="apps/web/package-lock.json",
    rust=True,
    rust_targets="wasm32-unknown-unknown",
    wasm_bindgen=WASM_BINDGEN_VERSION,
    working_directory="apps/web",
    steps=(
        Step("Install dependencies", ["{npm}", "ci"]),
        Step("Build Web", ["{npm}", "run", "build"]),
        Step("Test Web connection handling", ["{npm}", "test"]),
        # ページサーバー（snowfairy-web）は Host が管理しなくなったため、
        # web route でビルドと単体 test を行う。
        Step(
            "Test Web page server",
            ["cargo", "test", "--locked", "-p", "snowfairy-web"],
            paths=("host/transport/snowfairy-web/", "protocol/", "Cargo.toml", "Cargo.lock"),
        ),
    ),
)
