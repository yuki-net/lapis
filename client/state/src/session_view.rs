//! Workspace の view state（開いているタブとアクティブ文書）の Session 共有を、
//! 受信と UI が読む watch に分離して扱う。
//!
//! 正本は Host にあり、購読した Client は snapshot の後に最新の view 全体を受け取る。
//! 差分やマージは行わず、Host が受理した値だけを watch へ載せる。event は接続中の
//! 全 Session に配られるため、購読していない間と、権限で内容が伏せられた event は
//! 適用しない。
//!
//! 受信手段は platform で異なる（Desktop は背景 thread、Web は非同期の event pump）。
//! 適用可否と通知順の判断はここで共有し、受信だけを各 platform が持つ。

mod cursor;
mod replica;
mod session;
mod sync;
mod watch;

pub use cursor::SessionViewCursor;
pub use replica::SessionViewReplica;
#[allow(unused_imports)] // wasm32 の本体では native 専用 session を crate 外へ公開しない
pub use session::SessionViewSession;
#[allow(unused_imports)]
pub use sync::SessionViewSync;
pub use watch::SessionViewWatch;

#[cfg(test)]
mod replica_tests;

#[cfg(test)]
mod tests {
    include!("session_view_tests.rs");
}
