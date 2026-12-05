"""変更 path から実行すべき route を決める。

ルーティングは「route 同士の関係」なので、route ごとの定義
（`tools/ci/routes/`）ではなく 1 箇所にまとめる。1 つの path が
複数の route を要求する（例: `host/` 配下は rust_core / host / desktop）
ため、`PATH_RULES` は パターン群 → route 集合 の表として持つ。

判定は次に一致した規則を採用する（上から順に見て、そこで打ち切る）。
そのため狭い規則を先に並べる。どの規則にも当たらない path は、安全側に
倒して全 route を実行する。
"""

import subprocess

from tools.ci.model import ROOT
from tools.ci.routes import ORDER, ROUTES

# どの規則にも当たらない変更で走らせる route の集合。
ALL_JOBS = frozenset(ROUTES)

# path パターン → 実行すべき route の集合。優先度順（狭いパターンを先に）。
PATH_RULES = [
    (["tools/stop_dev_host.ps1", "tools/test_dev_commands.py", "tools/test_dev_session.py",
      "tools/dev-session/", ".run/"], {"repository", "dev_commands"}),
    # CI の定義そのものと、CI を動かすスクリプト。どの route が壊れたか
    # 分からないので全 route を回す。
    (["tools/check.py", "tools/test_check.py", "tools/ci/", ".github/workflows/"],
     set(ALL_JOBS)),
    # Desktop 関連。
    # client/state と client/ui は Web の wasm ビルド（apps/web-wasm）でも
    # コンパイルされる。clients/state と clients/ui は移設前の path で、削除差分として
    # 現れるため同じ面へ割り当てる。
    (["clients/state/"], {"desktop", "rust_core", "web"}),
    (["apps/persistence/"], {"desktop", "rust_core"}),
    (["apps/launcher/"], {"desktop", "rust_core"}),
    # 実 git 拡張を使う worktree 統合テスト（#446 part 3）。desktop route と
    # extensions route の両方で実行する（fixture が無い環境では実 git を実行しない）。
    (["apps/desktop/tests/git_extension_worktrees.rs"], {"desktop", "extensions"}),
    # Dioxus.toml の application.name / bundle.short_description は dx（Hot Reload）が
    # 独立に読む。表示名との一致は app-identity の test が検査するため、Dioxus.toml
    # だけの変更でも rust_core を起こす。apps/desktop/ の汎用規則より先に置く。
    (["apps/desktop/Dioxus.toml"], {"desktop", "rust_core"}),
    # app-identity の test は Cargo manifest と Web の表示名の直書きも include して
    # 検査する。単独の変更でも rust_core を起こさないと、改名の drift が CI 緑のまま残る。
    (["apps/desktop/Cargo.toml"], {"desktop", "rust_core"}),
    (["apps/web/index.html"], {"web", "rust_core"}),
    (["apps/desktop/"], {"desktop"}),
    (["clients/ui/"], {"desktop", "web"}),
    # Terminal の client 側 crate は client/terminal-state/ と client/terminal-ui/ に平坦化した。
    # wasm でもビルドされるため web 面も検証する。
    (["client/terminal-state/", "client/terminal-ui/"], {"rust_core", "host", "desktop", "web"}),
    # protocol から移した Client 共通の通信実装。Host の remote/web からも参照する。
    (["client/core/"], {"rust_core", "host", "desktop", "web"}),
    (["client/state/"], {"desktop", "rust_core", "web"}),
    # devtools は debug の client-ui 内の module（wasm ではビルドしない）。
    (["client/ui/src/devtools/"], {"desktop"}),
    (["client/ui/"], {"desktop", "web"}),
    (["client/"], {"rust_core", "desktop", "web"}),
    (["vendor/gpui/"], {"desktop"}),
    (["tools/patches/gpui-"], {"desktop"}),

    # Host 関連。
    # 領域の README はコード変更ではないため repository だけで検証する
    # （未分類のままだと全 job が走る）。
    (["host/README.md"], {"repository"}),
    # Desktop が直接利用する公開境界は両 surface を検証する。
    (["host/app/Cargo.toml"], {"host", "desktop", "rust_core"}),
    (["host/app/src/lib.rs", "host/app/src/client.rs", "host/app/src/profile.rs"],
     {"host", "desktop"}),
    # git 拡張の e2e（#446 part 3）。host route と extensions route の両方で実行する。
    (["host/app/tests/git_extension_e2e.rs"], {"host", "extensions"}),
    (["host/app/"], {"host"}),

    # Backend 共通（Host 以外）。
    (["host/extensions-entry/"], {"rust_core", "host", "desktop"}),
    (["host/runtime/"], {"rust_core", "host", "desktop"}),
    # 拡張の native 実行と PTY は extensions route が持つため、その実装を
    # 含む adapter だけを先に拾う。
    (["host/extension-runtime/", "host/local-process/"],
     {"rust_core", "host", "desktop", "extensions"}),
    (["host/local-terminal/"], {"rust_core", "host", "desktop"}),
    (["host/platform/"], {"rust_core", "host", "desktop"}),
    (["host/web/"], {"rust_core", "host", "desktop", "web"}),
    # バンドル拡張の同梱 package 宣言（#462 で host/bundled/ へ集約）。stage/package の
    # 検証に加え、Client の表示・設定宣言を読む test があるため広く検証する。
    (["host/bundled/"], {"repository", "rust_core", "host", "desktop", "web", "extensions"}),
    # 上記より狭い規則に当たらない Host 配下（削除された crate の path を
    # 含む）。未分類のままにすると全 job が走るため、Host の面へ割り当てる。
    (["host/"], {"rust_core", "host", "desktop"}),

    # Protocol / Client transport。
    # 領域の README はコード変更ではないため repository だけで検証する。
    (["protocol/README.md", "protocol/extension-api/README.md"], {"repository"}),
    # native ABI の crate 本体は wasm ではビルドしない。WIT を含む領域全体は
    # extensions / web の検証も必要なので、狭い規則を先に置く。
    (["protocol/extension-api/src/", "protocol/extension-api/Cargo.toml"],
     {"rust_core", "host", "desktop", "extensions"}),
    (["protocol/extension-api/"], {"rust_core", "host", "desktop", "web", "extensions"}),
    (["protocol/types/"], {"rust_core", "host", "desktop", "web"}),
    (["protocol/terminal-renderer/"], {"rust_core", "host", "desktop", "web"}),
    (["protocol/wire/"], {"rust_core", "host", "desktop", "web"}),
    # 移設前の path は削除差分として現れるため、全 route を起こさず元の面へ割り当てる。
    (["contracts/extension-api/native/"], {"rust_core", "host", "desktop"}),
    (["contracts/"], {"rust_core", "host", "desktop", "web"}),
    (["clients/transport/"], {"rust_core", "host", "desktop", "web"}),

    # Extensions。
    # Terminal 拡張の契約は protocol/types/terminal、client 側 crate は
    # client/terminal-state/ と client/terminal-ui/、Host 側実装は
    # host/local-terminal/ へ移した（#459-#461）。
    # 同梱 package 宣言は host/bundled/ へ移した（#462）。それぞれの新 path の規則に当たる。
    # Git の Host 実装は adapter（infrastructure）として external-extensions 配下へ
    # 移した。契約と異なり Client の wasm ではビルドせず、#446 part 2 で
    # Host 側の依存もなくなったため host / desktop は起こさない。
    # 実 git を使う統合検証は extensions route 側へ移す（part 3）。
    (["external-extensions/git-adapter/"],
     {"rust_core", "extensions"}),
    # git 拡張の native package（実行コード・package 宣言・ビルド定義、#446 part 3）。
    # native image のビルドと e2e は extensions route が持つ。
    (["external-extensions/git-native/", "external-extensions/git-native/native-build.json"],
     {"repository", "rust_core", "extensions"}),
    # 拡張の例は rust_core がビルドし、extensions route が native / PTY を
    # 実行する。fixture 自体は repository の検査対象でもある。外部拡張の
    # 実体と同じ領域に置き、generic の external-extensions/ より先に評価する。
    (["external-extensions/examples/"], {"repository", "rust_core", "extensions"}),
    # 領域の README はコード変更ではないため repository だけで検証する。
    (["external-extensions/README.md", "external-extensions/git.md"], {"repository"}),
    # 未登録の拡張・宣言・アセットも Client へ影響し得るため、既知の Host
    # 専用箇所以外は広く検証する。native / PTY は extensions route も見る。
    (["external-extensions/"], {"repository", "rust_core", "host", "desktop", "web", "extensions"}),

    # 移設前の path は削除差分として現れるため、同じ面へ割り当てる（#500）。
    # 全 route を起こすと削除だけの差分で CI が過剰になる。
    (["extensions/git/adapter/"], {"rust_core", "extensions"}),
    (["extensions/git/native/", "extensions/git/native-build.json"],
     {"repository", "rust_core", "extensions"}),
    (["extensions/"], {"repository", "rust_core", "host", "desktop", "web", "extensions"}),
    (["examples/"], {"repository", "rust_core", "extensions"}),

    # Web。
    # 移設前の path は削除差分として現れるため、全 job を起こさず Web の検証へ割り当てる。
    (["clients/web/"], {"web"}),
    # main.ts と prototype.rs の表示名は app-identity の一致 test が読む。
    # Dioxus.toml と同じく、変更時は Web に加えて rust_core も起こす。
    (["apps/web/src/main.ts", "apps/web-wasm/src/prototype.rs"], {"web", "rust_core"}),
    (["apps/web/"], {"web"}),

    # 運用ツール（tools/）。狭い規則を汎用の tools/ より先に置く。
    # package 生成と Host の読み込みを同じ fixture で検証する。
    (["tools/extensions/"], {"repository", "rust_core", "host", "extensions"}),
    # launcher は tools/release/trusted-keys.json を build 時に埋め込む。
    (["tools/release/trusted-keys.json"], {"repository", "desktop"}),
    (["tools/release/"], {"repository"}),
    # lint 基盤。カタログ・fixture・baseline の検査は repository が持つ。
    # dylint のルール実装を変えたときは、本体 workspace に当てて違反の増減が
    # 起きないことも確かめる必要がある（その解析は dylint route だけが持つ）。
    (["tools/lints/"], {"repository", "dylint"}),
    (["tools/"], {"repository"}),

    # Cargo 設定。
    (["Cargo.toml"], {"repository", "rust_core", "host", "desktop", "web"}),
    (["Cargo.lock"], {"repository", "rust_core", "host", "desktop", "web"}),
    ([".cargo/"], {"repository", "rust_core", "host", "desktop", "dev_commands"}),

    # サイト。サイトごとに route を分け、触っていないサイトは走らせない。
    (["sites/docs/"], {"sites_docs"}),
    (["sites/"], {"sites_docs"}),

    # ドキュメント。
    (["docs/"], {"repository"}),
    # エージェント向けスキルは手順書なので、Python・構成の検査だけを行う。
    ([".agents/"], {"repository"}),
    (["assets/locales/"], {"repository", "rust_core", "desktop"}),
]


def matches(path: str, pattern: str) -> bool:
    """path が規則のパターンに当たるか。"""
    return path == pattern or (pattern.endswith(("/", "-")) and path.startswith(pattern))


def jobs_for_paths(paths: list[str]) -> set[str]:
    """変更された path から実行すべき route のセットを返す。"""
    if not paths:
        return set()

    jobs: set[str] = set()
    for path in paths:
        for patterns, route_set in PATH_RULES:
            if any(matches(path, pattern) for pattern in patterns):
                jobs.update(route_set)
                break
        else:
            # 未知の path は安全側に倒して全 route を実行。
            return set(ALL_JOBS)
    return jobs


def _git(*args: str) -> str | None:
    """git を実行して標準出力を返す。失敗したら None。"""
    try:
        return subprocess.check_output(
            ["git", *args],
            cwd=ROOT,
            text=True,
            encoding="utf-8",
            # git の改行警告などを判定結果に混ぜない。
            stderr=subprocess.DEVNULL,
        )
    except (subprocess.CalledProcessError, FileNotFoundError):
        return None


def _lines(output: str) -> list[str]:
    return [line for line in output.strip().splitlines() if line]


def pr_paths(base_ref: str) -> list[str] | None:
    """PR が base から持ち込む変更。

    `A...B`（three-dot）は merge-base からの差分になる。base 側にしか無い
    コミットを「削除」と誤認しないため、PR の差分はこちらで見る。base が
    HEAD の祖先なら結果は `A..B` と同じ。解決できなければ None。
    """
    output = _git("diff", "--no-renames", "--name-only", "--relative", f"{base_ref}...HEAD")
    return None if output is None else _lines(output)


def worktree_paths() -> list[str] | None:
    """まだコミットしていない変更（staged + unstaged + untracked）。

    `git diff HEAD` は untracked を含まないので、`ls-files --others` で足す。
    新規ディレクトリを足したときに route を取りこぼさないため。
    """
    tracked = _git("diff", "--no-renames", "--name-only", "--relative", "HEAD")
    untracked = _git("ls-files", "--others", "--exclude-standard")
    if tracked is None or untracked is None:
        return None
    return sorted(set(_lines(tracked)) | set(_lines(untracked)))


def changed_paths(base_ref: str = "origin/develop", include_worktree: bool = True) -> list[str] | None:
    """変更された path のリストを返す。

    - `include_worktree=True`: PR の差分と、まだコミットしていない変更の和。
      手元では「PR 全体＋いま触っている所」、CI では作業ツリーが clean なので
      PR の差分だけになる。
    - base が解決できない場合（浅い clone、CI 外など）は None を返し、
      呼び出し側が「全 route を実行」に倒せるようにする。
    """
    committed = pr_paths(base_ref)
    if committed is None:
        return None
    if not include_worktree:
        return committed
    pending = worktree_paths()
    if pending is None:
        return committed
    return sorted(set(committed) | set(pending))
