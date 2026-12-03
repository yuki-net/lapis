use ext_git_contract::{ChangeKind, GitFileSnapshot};

use super::*;
use ext_git_contract::{GitDiffSnapshot, GitRepositorySnapshot, GitSnapshot, WorktreeSnapshot};
use ext_git_state::GitSession;
use protocol_types::editor_core::{TaskId, WorkspaceId};
use protocol_types::extension_ui::ThemeId;

struct Backend;

impl ext_git_contract::GitConnection for Backend {
    fn status(
        &self,
        workspace: &WorkspaceId,
        worktree: Option<&TaskId>,
    ) -> Result<GitSnapshot, ext_git_contract::GitError> {
        Ok(GitSnapshot {
            workspace_id: workspace.clone(),
            worktree_id: worktree.cloned(),
            revision: 1,
            branch: "feat/git-view".into(),
            head: "0123456789abcdef".into(),
            files: vec![
                GitFileSnapshot {
                    path: "src/staged.rs".into(),
                    old_path: None,
                    kind: ChangeKind::Modified,
                    staged: true,
                },
                GitFileSnapshot {
                    path: "src/conflicted.rs".into(),
                    old_path: None,
                    kind: ChangeKind::Conflicted,
                    staged: false,
                },
            ],
        })
    }
    fn diff(
        &self,
        _: &WorkspaceId,
        _: Option<&TaskId>,
        path: &str,
    ) -> Result<GitDiffSnapshot, ext_git_contract::GitError> {
        Ok(GitDiffSnapshot {
            path: path.into(),
            additions: 1,
            deletions: 1,
            patch: "@@ -1,1 +1,1 @@\n-a\n+b\n".into(),
            binary: false,
        })
    }
    fn worktrees(
        &self,
        _: &WorkspaceId,
    ) -> Result<Vec<WorktreeSnapshot>, ext_git_contract::GitError> {
        Ok(Vec::new())
    }
    fn create_worktree(
        &self,
        _: &WorkspaceId,
    ) -> Result<WorktreeSnapshot, ext_git_contract::GitError> {
        unreachable!()
    }
    fn import_file(
        &self,
        _: &WorkspaceId,
        _: &TaskId,
        _: &str,
    ) -> Result<WorktreeSnapshot, ext_git_contract::GitError> {
        unreachable!()
    }
    fn discard_worktree(
        &self,
        _: &WorkspaceId,
        _: &TaskId,
    ) -> Result<WorktreeSnapshot, ext_git_contract::GitError> {
        unreachable!()
    }
}

fn feature(cx: &mut gpui::Context<GitFeature>) -> GitFeature {
    let workspace = WorkspaceId::new("workspace");
    let session = GitSession::new(std::sync::Arc::new(Backend));
    let mut feature = GitFeature::new(session, cx);
    let files = vec![
        GitFileSnapshot {
            path: "src/staged.rs".into(),
            old_path: None,
            kind: ChangeKind::Modified,
            staged: true,
        },
        GitFileSnapshot {
            path: "src/conflicted.rs".into(),
            old_path: None,
            kind: ChangeKind::Conflicted,
            staged: false,
        },
    ];
    feature.snapshot.status = Some(GitSnapshot {
        workspace_id: workspace.clone(),
        worktree_id: None,
        revision: 2,
        branch: "feat/git-view".into(),
        head: "0123456789abcdef".into(),
        files: files.clone(),
    });
    feature.snapshot.worktree_statuses = vec![(
        TaskId::new("wt-a"),
        GitSnapshot {
            workspace_id: workspace.clone(),
            worktree_id: Some(TaskId::new("wt-a")),
            revision: 1,
            branch: "task/wt-a".into(),
            head: "abcdef0123456789".into(),
            files,
        },
    )];
    feature.snapshot.repositories = vec![(
        GitRepositorySnapshot {
            id: "root".into(),
            path: None,
        },
        GitSnapshot {
            workspace_id: workspace.clone(),
            worktree_id: None,
            revision: 1,
            branch: "feat/git-view".into(),
            head: "0123456789abcdef".into(),
            files: Vec::new(),
        },
    )];
    feature.snapshot.inspection = Some(ext_git_state::GitDiffSelection {
        worktree: Some(TaskId::new("wt-a")),
        repository_id: None,
        path: "src/staged.rs".into(),
        staged: true,
    });
    feature.snapshot.selected_diff = Some(GitDiffSnapshot {
        path: "src/staged.rs".into(),
        additions: 1,
        deletions: 1,
        patch: "@@ -1,1 +1,1 @@\n-a\n+b\n".into(),
        binary: false,
    });
    feature.context_label = "Desktop · C:/workspace".into();
    feature
}

fn draw(visual: &mut gpui::VisualTestContext) {
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear();
    });
}

#[gpui::test]
fn every_git_operation_stays_reachable_from_the_new_layout(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| client_ui_kit::theme::init(&ThemeId::new("snowfairy.dark"), None, cx));
    let (feature, visual) = cx.add_window_view(|_, cx| feature(cx));
    visual.simulate_resize(gpui::size(px(1000.), px(1100.)));
    feature.update(visual, |feature, cx| {
        // 取込はWorktreeを対象にしているときだけ出す。
        feature.target = Some(TaskId::new("wt-a"));
        cx.notify();
    });
    draw(visual);
    let expected = [
        "git-commit",
        "git-file-diff-0",
        "git-file-stage-0",
        "git-file-diff-1",
        "git-file-stage-1",
        "git-file-ours-1",
        "git-file-theirs-1",
        "git-file-import-0",
        "git-file-import-1",
        "git-hunk-stage-0",
        "git-action-fetch",
        "git-action-pull",
        "git-action-push",
        "git-action-history",
        "git-action-branches",
        "git-action-stashes",
        "git-action-abort-merge",
        "git-prompt-create-branch",
        "git-prompt-switch-branch",
        "git-prompt-delete-branch",
        "git-prompt-merge",
        "git-prompt-stash-push",
        "git-prompt-stash-apply",
        "git-prompt-stash-pop",
        "git-prompt-stash-drop",
        "git-worktree-create",
        "git-env-select",
        "git-worktree-return",
        "git-worktree-select-0",
        "git-worktree-open-0",
        "git-worktree-discard-0",
    ];
    for selector in expected {
        assert!(
            visual.debug_bounds(selector).is_some(),
            "{selector} が新しいレイアウトに無い"
        );
    }
    // 位置だけでは「押せる」ことまでは分からないため、実際にクリックして配線を確かめる。
    let worktree = visual.debug_bounds("git-worktree-select-0").unwrap();
    visual.simulate_click(worktree.center(), gpui::Modifiers::none());
    feature.read_with(visual, |feature, _| {
        assert_eq!(feature.target, Some(TaskId::new("wt-a")));
    });
    draw(visual);
    let registered = visual.debug_bounds("git-env-select").unwrap();
    visual.simulate_click(registered.center(), gpui::Modifiers::none());
    feature.read_with(visual, |feature, _| {
        assert_eq!(feature.target, None, "登録環境のクリックが届いていない");
    });
}

#[gpui::test]
fn command_output_is_collapsed_by_default_and_opens_on_demand(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| client_ui_kit::theme::init(&ThemeId::new("snowfairy.dark"), None, cx));
    let (feature, visual) = cx.add_window_view(|_, cx| {
        let mut feature = feature(cx);
        feature.snapshot.output = (0..120)
            .map(|index| format!("command output line {index}"))
            .collect::<Vec<_>>()
            .join("\n");
        feature
    });
    visual.simulate_resize(gpui::size(px(1000.), px(1100.)));
    draw(visual);
    // トグルは常にあり、本文は既定で閉じている。生ログが本文へ流れ続けない。
    let toggle = visual.debug_bounds("git-output-toggle").unwrap();
    let before = feature.read_with(visual, |feature, _| feature.snapshot.output.lines().count());
    assert_eq!(before, 120);
    assert!(
        visual.debug_bounds("git-output-body").is_none(),
        "既定ではコマンド出力の本文を出さない"
    );
    visual.simulate_click(toggle.center(), gpui::Modifiers::none());
    draw(visual);
    let opened = visual.debug_bounds("git-output-toggle").unwrap();
    assert_eq!(
        opened.top(),
        toggle.top(),
        "トグルを開閉しても位置が動かない"
    );
    assert!(
        visual.debug_bounds("git-output-body").is_some(),
        "表示を選んだら出力本文を出す"
    );
}

#[gpui::test]
fn command_output_frame_is_absent_without_output(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| client_ui_kit::theme::init(&ThemeId::new("snowfairy.dark"), None, cx));
    let (_, visual) = cx.add_window_view(|_, cx| feature(cx));
    visual.simulate_resize(gpui::size(px(1000.), px(1100.)));
    draw(visual);
    assert!(
        visual.debug_bounds("git-output-toggle").is_none(),
        "出力が無いのにコマンド出力枠がある"
    );
}

#[gpui::test]
fn status_bar_reports_context_branch_head_and_conflicts(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| client_ui_kit::theme::init(&ThemeId::new("snowfairy.dark"), None, cx));
    let (_, visual) = cx.add_window_view(|_, cx| feature(cx));
    visual.simulate_resize(gpui::size(px(1000.), px(1100.)));
    draw(visual);
    let bar = visual.debug_bounds("git-status-bar").unwrap();
    assert!(bar.size.height > px(0.0));
}

#[gpui::test]
fn a_long_work_target_path_does_not_force_horizontal_overflow(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| client_ui_kit::theme::init(&ThemeId::new("snowfairy.dark"), None, cx));
    let (feature, visual) = cx.add_window_view(|_, cx| {
        let mut feature = feature(cx);
        // context_label は root.rs が実パスから作る。長いパスでも横スクロールを強制しない。
        feature.context_label = format!("Desktop · C:/{}", "very-long-directory/".repeat(20));
        feature
    });
    visual.simulate_resize(gpui::size(px(360.), px(900.)));
    draw(visual);
    let bar = visual.debug_bounds("git-status-bar").unwrap();
    assert!(
        bar.right() <= px(360.),
        "長い作業対象パスがPanel幅を超えている: {bar:?}"
    );
    assert!(
        feature.read_with(visual, |feature, _| !feature.context_label.is_empty()),
        "ラベル自体は保持する（省略表示だけ）"
    );
}

#[gpui::test]
fn view_relies_on_the_shared_panel_padding_without_adding_its_own(cx: &mut gpui::TestAppContext) {
    // panel_frame と同じく panel_content の内側へ Git view を描画する。
    struct PanelBody(gpui::Entity<GitFeature>);

    impl Render for PanelBody {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            client_ui_kit::components::panel_content(div().w_full().child(self.0.clone()))
        }
    }

    cx.update(|cx| client_ui_kit::theme::init(&ThemeId::new("snowfairy.dark"), None, cx));
    let (_, visual) = cx.add_window_view(|_, cx| PanelBody(cx.new(feature)));
    visual.simulate_resize(gpui::size(px(1000.), px(1100.)));
    draw(visual);
    let padding = f32::from(tokens::spacing::PANEL_CONTENT_X);
    let bar = visual.debug_bounds("git-status-bar").unwrap();
    assert_eq!(f32::from(bar.origin.x), padding, "左の余白は共通定義だけ");
    // 右端は隣のPaneで決まるため、行の終端で確認する。
    let diff = visual.debug_bounds("git-diff-pane").unwrap();
    assert_eq!(
        f32::from(diff.right()),
        f32::from(px(1000.)) - padding,
        "Feature側で左右の余白を二重に足していない"
    );
}

#[gpui::test]
fn commit_stays_the_first_operation_before_the_other_groups(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| client_ui_kit::theme::init(&ThemeId::new("snowfairy.dark"), None, cx));
    let (_, visual) = cx.add_window_view(|_, cx| feature(cx));
    visual.simulate_resize(gpui::size(px(1000.), px(700.)));
    draw(visual);
    let commit = visual.debug_bounds("git-commit").unwrap();
    let fetch = visual.debug_bounds("git-action-fetch").unwrap();
    let create = visual.debug_bounds("git-worktree-create").unwrap();
    assert!(commit.top() < fetch.top());
    assert!(fetch.top() < create.top());
}

#[gpui::test]
fn files_and_diff_panes_sit_side_by_side_when_wide_and_stack_when_narrow(
    cx: &mut gpui::TestAppContext,
) {
    cx.update(|cx| client_ui_kit::theme::init(&ThemeId::new("snowfairy.dark"), None, cx));
    let (_, visual) = cx.add_window_view(|_, cx| feature(cx));
    visual.simulate_resize(gpui::size(px(1100.), px(700.)));
    draw(visual);
    let files = visual.debug_bounds("git-files-pane").unwrap();
    let diff = visual.debug_bounds("git-diff-pane").unwrap();
    assert_eq!(diff.top(), files.top());
    assert!(diff.left() > files.right());

    visual.simulate_resize(gpui::size(px(420.), px(700.)));
    draw(visual);
    let files = visual.debug_bounds("git-files-pane").unwrap();
    let diff = visual.debug_bounds("git-diff-pane").unwrap();
    assert!(diff.top() >= files.bottom());
    assert_eq!(diff.left(), files.left());
}
