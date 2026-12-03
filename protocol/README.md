# Protocol

Client と Host の双方が利用する型・操作契約を置く領域です。通信の実装や OS 固有処理は置きません。

- `types/`（crate `protocol-types`）：通信・画面・OS に依存しない値、ドメイン規則、抽象 Port をまとめる。内部は `app_identity` / `document` / `workspace` / `workbench` / `settings` / `terminal` などのモジュールで分割する。状態の所有者や実行ロジックをここに増やさない。Terminal の値・wire DTO と `TerminalBackend` port は `protocol_types::terminal` が正本で持つ。拡張の UI 宣言の型は `protocol_types::extension_ui` が正本で、GPUI の View 生成や配置の解決は持たない。
- `terminal-renderer/`（crate `protocol-terminal-renderer`）：Host と Client が共有する画面モデル。PTY bytes を画面へ反映するネイティブエンジンと、wasm でもビルドできる portable エンジンを cfg で分ける。vt100 / wezterm への依存を共通型へ持ち込まないため、`protocol-types` とは別 crate に残す。
- `wire/`（crate `protocol-wire`）：Request・Response・Event、Revision、Capability 等の公開契約と、接続識別子・host 接続情報などの transport 固有 DTO をまとめる。内部の OS パスや UI 状態をそのまま公開しない。JSON 表現は `wire/tests/wire_fixtures.rs` で固定する。
- `extension-api/`（native ABI の crate は `protocol-extension-api`）：拡張ホストと拡張が共有する ABI と WIT の契約。実装を持たない公開契約なので protocol に残す。配置の最終判断は外部拡張整理 Issue（#500）に委ね、ここでは移動しない。

具体実装は原則 Host または Client 側で持ち、共通コードへ GPUI・外部プロセス・ネイティブダイアログの依存を持ち込まないでください。双方が参照する画面モデルは、値の crate に実装を混ぜず、独立した crate に閉じます。拡張として自己完結させる機能の契約は `external-extensions/<機能>-contract/` に置きます。Client 共通の非同期要求・応答照合と接続世代は `client/core`（crate `client-core`）が持ちます。

配置と依存方向は [責務と依存方向](../docs/specs/architecture.md) を参照してください。
