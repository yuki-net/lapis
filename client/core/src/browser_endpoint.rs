//! ブラウザーが Host の WebSocket へ直接接続する。
//!
//! 接続先はページの invite fragment から組み立てる。ページサーバーへ問い合わせない。
//! 型の正本は `wire` に置き、ここではブラウザー向けの再公開だけを行う。

pub use protocol_wire::WebEndpoint;
