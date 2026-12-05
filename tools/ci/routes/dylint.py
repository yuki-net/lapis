"""Dylint route: HIR が要る自作 lint を本体 workspace 全体に掛ける。

ルールの実装と UI テストは `tools/lints/dylint`（nightly と rustc-dev が要るため本体から
切り離した独立 workspace）。dylint はライブラリを
ビルドした toolchain でしか check できないので、`rust-toolchain.toml` の channel を
そのまま CI の toolchain にして両者を揃える。

本体 workspace 全体を解析するため、違反はルールを触っていない PR でも本体コードの
変更で出る。どの path で出るか予測できないので、`plan.py` が `format` / `lint` と
同じく Rust の変更で自動的に足す。

違反は既定で warn のままでは exit 0 になり、CI が緑のまま素通りする。
`DYLINT_RUSTFLAGS` で自作ルールだけを error に上げる（rustc 自身の警告を巻き込む
`-D warnings` は使わない）。
"""

import re
import sys
from pathlib import Path

from tools.ci.model import ROOT, Route, Step

# ライブラリ（`tools/lints/dylint`）。cargo dylint には独立 workspace として渡す。
LIBRARY = Path("tools/lints/dylint")

# rustc driver の置き場。既定の `~/.dylint_drivers` は rust-cache に載らないため、
# target/ の内側に置いて route 単位のキャッシュで使い回す（無いと毎回 2 分前後
# ビルドし直す）。dylint はこの directory を自分で作らない。
DRIVER_PATH = "{root}/target/dylint-drivers"

# cargo-dylint / dylint-link の版。ライブラリの `dylint_linting` と揃えないと
# dylint が読み込みを拒否する（`tools/ci/test_routes_dylint.py` が一致を検査する）。
VERSION = "6.4.0"

# CI を落とすルール。`src/<rule>.rs` の file 名（kebab-case）がそのまま lint 名になる
# （`tools/ci/test_routes_dylint.py` が実装との一致を検査する）。
RULES = ("ui-thread-blocking-io", "stale-async-write")


def pinned_toolchain() -> str:
    """dylint 層の toolchain。ライブラリのビルドと check を同じものに揃える。"""
    path = ROOT / LIBRARY / "rust-toolchain.toml"
    match = re.search(r'(?m)^\s*channel\s*=\s*"([^"]+)"', path.read_text(encoding="utf-8"))
    if match is None:
        raise ValueError(f"{path}: channel が無い")
    return match.group(1)


TOOLCHAIN = pinned_toolchain()

ROUTE = Route(
    key="dylint",
    name="Dylint",
    # 解析対象は本体 workspace 全体。Linux は desktop（GPUI）のシステム
    # ライブラリを持たず --workspace の check が通らないため Windows だけ。
    runs_on=("windows",),
    timeout_minutes=45,
    rust=True,
    toolchain=TOOLCHAIN,
    rust_components="llvm-tools, rustc-dev",
    dylint=VERSION,
    cache=True,
    steps=(
        Step(
            "Prepare dylint driver directory",
            # dylint は DYLINT_DRIVER_PATH を自分で作らない。
            [sys.executable, "-c", "import pathlib, sys; pathlib.Path(sys.argv[1]).mkdir(parents=True, exist_ok=True)", DRIVER_PATH],
        ),
        Step(
            "Run dylint",
            [
                "cargo", "dylint",
                # ライブラリは本体 workspace の外にあるので path で渡し、
                # --all で全ルールを読み込んで本体 workspace を解析する。
                "--path", LIBRARY.as_posix(), "--all", "--workspace",
            ],
            env={
                # CI は matrix の toolchain を既定にしてから動くが、手元では
                # 既定が stable のことが多い。どちらでも同じ toolchain で動かす。
                "RUSTUP_TOOLCHAIN": TOOLCHAIN,
                "DYLINT_DRIVER_PATH": DRIVER_PATH,
                "DYLINT_RUSTFLAGS": " ".join(f"-D {rule}" for rule in RULES),
            },
        ),
    ),
)
