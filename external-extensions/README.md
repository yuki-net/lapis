# External extensions

製品本体のコードと分離した**外部拡張**の実装・サンプルを置く領域です。Host / protocol の本体はこの領域へ依存せず、拡張の内部実装を所有しません。Desktop / Web の Composition Root は、導入する拡張の Client 実装（Git の `ui/` / `state/`）を組み立てるために参照する場合があります。トップレベルで本体（`apps/`、`workbench/`、`host/`、`protocol/`）と外部拡張の境界が分かるようにするため、`external-extensions/` という名前で独立させています（#500）。

## 何を置くか

- `git/`: Git の切り離し可能な native 拡張（package id `lapis.git`）。`contract/` は Git 固有の値・port、`adapter/` は git CLI 実装、`native/` は native ABI v1 の実行コードと package 宣言、`ui/` / `state/` は Client 実装を持つ。
- `language-ja/`: 日本語翻訳の拡張宣言（リリース時に同梱 package として扱う）。
- `examples/`: 外部拡張のサンプル（`external-extension/`、`native-extension/`、`pty-extension/`）。それぞれ独立した Cargo workspace。`native-extension/` だけは公開 native ABI の crate `protocol/extension-api/native` を参照し、他の本体 crate には依存しない。

`host/bundled/` は Host と一緒にコンパイルされる bundled 拡張の宣言であり、この領域の切り離し可能な拡張とは区別します。

## 公開契約の置き場所

拡張ホストと拡張が共有する公開契約は、この領域ではなく `protocol/` に置きます。

- WIT と native ABI v1: `protocol/extension-api/`
- UI 宣言契約: `protocol/types/src/extension_ui/`

本体の Host / Client が契約を参照するため、契約を `external-extensions/` の下へ移すと本体から外部拡張領域への依存が生まれ、境界が逆転します。契約は 1 箇所を正本とし、拡張のサンプルは `wit/deps/` に写したコピーが現在の公開契約と一致することを test で確認します。

## package の検証

外部拡張の package 検証は `tools/extensions/` が行います。宣言の source 根は `external-extensions/` と `host/bundled/` です。

```sh
python -m tools.extensions.check
python -m tools.extensions.stage external-extensions host/bundled <output>
```

## 検証

- `cargo test -p git-ui -p git-state -p git-extension-native -p local-git`
- `cargo check -p web --target wasm32-unknown-unknown`
- `python tools/check_architecture.py`
- 実 git と native / PTY の統合検証は CI の extensions route が持つ。
