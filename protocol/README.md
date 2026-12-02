# Protocol

Client と Host の双方が利用する型・操作契約を置く領域です。

- `types/`：通信・画面・OS に依存しない値、ドメイン規則、抽象 Port。状態の所有者や実行ロジックをここに増やさない。Terminal の値・wire DTO と `TerminalBackend` port は `protocol/types/terminal` が正本で持つ。Host と Client が同じ画面モデルを参照する必要がある場合だけ、値の crate と分けた実装 crate を置く（Terminal は `protocol/types/terminal-renderer`）。拡張の UI 宣言の型は `protocol/types/extension-ui` が正本で、GPUI の View 生成や配置の解決は持たない。
- `wire/client-api/`：Request・Response・Event、Revision、Capability 等の公開契約。内部の OS パスや UI 状態をそのまま公開しない。wire DTO の正本は Rust 側で、JSON 表現は `wire/client-api/tests/wire_fixtures.rs` で固定する。
- `wire/dto/`：Transport 固有の wire DTO。domain / protocol の公開契約をそのまま通信形式にしない。
- `extension-api/`：拡張ホストと拡張が共有する ABI と WIT の契約。
- `wire-client/`：Client 共通の非同期要求・応答照合と接続世代。

具体実装は原則 Host または Client 側で持ち、共通コードへ GPUI・外部プロセス・ネイティブダイアログの依存を持ち込まないでください。双方が参照する画面モデルは、値の crate に実装を混ぜず、独立した crate に閉じます。拡張として自己完結させる機能の契約は `external-extensions/<機能>/contract/` に置きます。

配置と依存方向は [責務と依存方向](../docs/specs/architecture.md) を参照してください。
