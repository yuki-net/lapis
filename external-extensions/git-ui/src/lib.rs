//! Git Feature の画面と表示状態。
//!
//! `client-ui` は従来のモジュールパス `features::git` を保つため
//! この crate を再エクスポートする。

#[cfg(target_family = "wasm")]
extern crate gpui_preview as gpui;

use client_shell::ids as id;
use client_ui_kit::theme;
use ext_git_contract::ChangeKind;
use protocol_types::extension_ui::{
    ActivationCondition, FeatureDescriptor, UiContribution, UiSlot, ViewId,
};

mod branch_picker;
mod changes;
mod state;
mod view;

pub use branch_picker::BranchPicker;
pub use changes::ChangesFeature;
pub use ext_git_state::{ExtensionGit, GitHost, GitSession};
pub use state::{GitEvent, GitFeature, GitInputRequest};

/// 接続から Git Feature の Client 状態を作る。本体は Git の型を持たない。
pub fn session(host: std::sync::Arc<dyn GitHost>) -> GitSession {
    GitSession::new(std::sync::Arc::new(ExtensionGit::new(
        ext_git_state::GIT_EXTENSION_ID,
        host,
    )))
}

pub fn descriptor() -> FeatureDescriptor {
    FeatureDescriptor::bundled(
        id::FEATURE_GIT,
        [
            ActivationCondition::OnView(ViewId::new(id::VIEW_GIT)),
            ActivationCondition::OnView(ViewId::new(id::VIEW_CHANGES)),
        ],
    )
    .contributes(UiContribution::view(
        id::VIEW_GIT,
        UiSlot::ToolDock,
        "view.git",
        "git",
        30,
    ))
    .contributes(UiContribution::view(
        id::VIEW_CHANGES,
        UiSlot::ToolDock,
        "view.changes",
        "git",
        29,
    ))
    .requires("workspace.git")
}

fn change_label(kind: ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Added => "A",
        ChangeKind::Modified => "M",
        ChangeKind::Deleted => "D",
        ChangeKind::Renamed => "R",
        ChangeKind::Untracked => "?",
        ChangeKind::Conflicted => "!",
    }
}

fn change_color(kind: ChangeKind, cx: &gpui::App) -> gpui::Rgba {
    match kind {
        ChangeKind::Added => theme::colors(cx).positive_text,
        ChangeKind::Deleted | ChangeKind::Conflicted => theme::colors(cx).danger_text,
        ChangeKind::Modified | ChangeKind::Renamed => theme::colors(cx).warning_text,
        ChangeKind::Untracked => theme::colors(cx).text_secondary,
    }
}
