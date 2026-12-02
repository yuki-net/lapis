//! Local Host の Git adapter。

mod atomic;
mod backend;
mod git_action;
mod git_watch;
mod support;

use support::*;

#[cfg(test)]
mod tests;

pub use backend::LocalGitBackend;
