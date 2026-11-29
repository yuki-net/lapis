"""Format route: 整形チェックを 1 箇所に集約する。

`cargo fmt --all` は OS 非依存なので Linux で 1 回だけ走らせる。
"""

from scripts.ci.model import Route, Step

ROUTE = Route(
    key="format",
    name="Format",
    runs_on=("linux",),
    timeout_minutes=10,
    rust=True,
    rust_components="rustfmt",
    steps=(
        Step("Check workspace formatting", ["cargo", "fmt", "--all", "--", "--check"]),
        Step(
            "Check dev-session formatting",
            ["cargo", "fmt", "--manifest-path", "scripts/dev-session/Cargo.toml", "--", "--check"],
        ),
    ),
)
