//! 切り離し可能な拡張が Host に resource の作業ディレクトリを解決させる汎用契約。
//!
//! Host は拡張の DTO を写さない。拡張は resource ID を受け取り、repository root・
//! 実 path・破棄状態だけを返す。path の妥当性（Workspace 配下か、実在するか、
//! 破棄済みでないか）は Host が確認する。

use serde::{Deserialize, Serialize};

/// package が `requires` に宣言すると、Host はこの契約の操作を呼べる。
pub const CONTRACT: &str = "snowfairy.extension.paths";
pub const VERSION: &str = "1.0.0";
/// 解決を要求する操作名。Host が dispatch し、拡張が実装する。
pub const RESOLVE_OPERATION: &str = "host.path.v1.resolve";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolveRequest {
    /// 解決したい resource。worktree など、拡張が path を持つ単位。
    pub resource_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolveResponse {
    /// resource が属する repository の root。Workspace root と一致することを Host が確認する。
    pub repository_root: String,
    /// resource の作業ディレクトリ。Host が canonicalize して使う。
    pub path: String,
    /// 破棄済みなら path を返さない。
    pub discarded: bool,
}
