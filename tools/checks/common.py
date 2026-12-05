"""検査で共有する path の扱いと Rust ソースの読み取り。"""

from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[2]


def crate_directory(manifest, root):
    """crate のディレクトリ（root からの相対 posix path）。"""
    return Path(manifest).resolve().parent.relative_to(root.resolve()).as_posix()


def crate_location(relative):
    """`<領域>/<フォルダ名>` を返す。領域直下 1 階層でない crate は `(None, None)`。"""
    parts = relative.split("/")
    return (parts[0], parts[1]) if len(parts) == 2 else (None, None)


def strip_rust_comments(text):
    """Rust の行コメントとブロックコメントを消したテキストを返す。文字列リテラルは残す。"""
    text = re.sub(r'/\*[\s\S]*?\*/', '', text)
    text = re.sub(r'//[^\n]*', '', text)
    return text
