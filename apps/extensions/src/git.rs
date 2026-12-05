//! Git 拡張の Client 実装の組み立て。
//!
//! 拡張は Feature の宣言・画面・購読だけを本体へ渡す。Worktree の操作対象切替や
//! 追加入力は本体の操作として要求する。

use std::sync::Arc;

use client_shell::ids as id;
use client_state::{ExtensionDispatch, WorktreeEnvironments};
use client_ui::composition::{ClientExtension, ExtensionActions, ExtensionInput, ExtensionViews};
use ext_git_ui::{BranchPicker, ChangesFeature, GitEvent, GitFeature};
use gpui::{App, AppContext, Entity, Subscription, Window};
use protocol_types::editor_core::WorkspaceId;
use protocol_types::extension_ui::{FeatureDescriptor, ViewId};

/// Git 拡張の Client 実装を作る。Window ごとに 1 度呼ぶ。
pub fn git(dispatch: Arc<dyn ExtensionDispatch>) -> Box<dyn ClientExtension> {
    let session = ext_git_ui::session(dispatch);
    let worktrees = session.worktree_environments();
    Box::new(GitExtension {
        session: Some(session),
        feature: None,
        events: None,
        worktrees,
    })
}

struct GitExtension {
    /// `build` が 1 度だけ取り出す。Worktree の port は構築時に確定する。
    session: Option<ext_git_ui::GitSession>,
    feature: Option<Entity<GitFeature>>,
    /// Feature の event を本体の操作へ写す購読の保持者。
    events: Option<Entity<GitEvents>>,
    worktrees: Arc<dyn WorktreeEnvironments>,
}

struct GitEvents {
    _subscription: Subscription,
}

impl ClientExtension for GitExtension {
    fn descriptor(&self) -> FeatureDescriptor {
        ext_git_ui::descriptor()
    }

    fn build(
        &mut self,
        actions: Arc<dyn ExtensionActions>,
        window: &mut Window,
        cx: &mut App,
    ) -> ExtensionViews {
        let session = self
            .session
            .take()
            .expect("ClientExtension::build は Window ごとに 1 度だけ呼ぶ");
        let feature = cx.new(|cx| GitFeature::new(session, cx));
        let changes = cx.new(|cx| ChangesFeature::new(feature.clone(), cx));
        let picker = cx.new(|cx| BranchPicker::new(feature.clone(), window, cx));
        self.events = Some(cx.new(|cx| GitEvents::new(feature.clone(), actions, window, cx)));
        self.feature = Some(feature.clone());
        ExtensionViews {
            views: vec![
                (ViewId::new(id::VIEW_GIT), feature.into()),
                (ViewId::new(id::VIEW_CHANGES), changes.into()),
            ],
            picker: Some(picker.into()),
        }
    }

    fn set_workspace(&mut self, workspace: Option<WorkspaceId>, label: String, cx: &mut App) {
        let Some(feature) = self.feature.clone() else {
            return;
        };
        feature.update(cx, |git, cx| {
            git.set_workspace(workspace, cx);
            git.set_context_label(label);
        });
    }

    fn worktree_environments(&self) -> Option<Arc<dyn WorktreeEnvironments>> {
        Some(self.worktrees.clone())
    }
}

impl GitEvents {
    fn new(
        feature: Entity<GitFeature>,
        actions: Arc<dyn ExtensionActions>,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> Self {
        let feature_to_subscribe = feature.clone();
        let subscription =
            cx.subscribe_in(
                &feature_to_subscribe,
                window,
                move |_, _, event: &GitEvent, window, cx| match event {
                    GitEvent::DiscardWorktree {
                        workspace,
                        worktree,
                    } => actions.discard_worktree(workspace, worktree, window, cx),
                    GitEvent::OpenWorktree {
                        workspace,
                        worktree,
                    } => actions.open_worktree(workspace, worktree.as_ref(), window, cx),
                    GitEvent::Input(request) => {
                        let request = request.clone();
                        let title = request.title().to_owned();
                        let feature = feature.clone();
                        actions.request_input(
                            ExtensionInput::new(title, move |text, window, cx| {
                                let _ = feature.update(cx, |git, cx| {
                                    git.complete_input(request.clone(), text.to_owned(), window, cx)
                                });
                            }),
                            window,
                            cx,
                        );
                    }
                },
            );
        Self {
            _subscription: subscription,
        }
    }
}
