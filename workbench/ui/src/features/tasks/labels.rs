//! Task の表示文言。
//!
//! `protocol/types/task` は wire 値だけを持ち、画面に出す文言は UI が決める。

use task::{ExecutionStatus, TaskEvent, TaskMode};

pub fn status_label(status: ExecutionStatus) -> &'static str {
    match status {
        ExecutionStatus::Queued => "待機中",
        ExecutionStatus::Running => "実行中",
        ExecutionStatus::WaitingForInput => "入力待ち",
        ExecutionStatus::WaitingForApproval => "承認待ち",
        ExecutionStatus::Succeeded => "成功",
        ExecutionStatus::Failed => "失敗",
        ExecutionStatus::Cancelled => "取消済み",
    }
}

pub fn mode_label(mode: TaskMode) -> &'static str {
    match mode {
        TaskMode::Default => "Default",
        TaskMode::Plan => "Plan",
    }
}

pub fn event_text(event: &TaskEvent) -> String {
    match event {
        TaskEvent::StatusChanged { status } => format!("状態: {}", status_label(*status)),
        TaskEvent::MessageDelta { text }
        | TaskEvent::ReasoningDelta { text }
        | TaskEvent::CommandOutput { text } => text.clone(),
        TaskEvent::CommandCompleted { command, success } => format!(
            "{}: {command}",
            if *success {
                "コマンド完了"
            } else {
                "コマンド失敗"
            }
        ),
        TaskEvent::FileChanged { path } => format!("ファイル変更: {path}"),
        TaskEvent::InputRequested { prompt, .. } => format!("入力が必要です: {prompt}"),
        TaskEvent::ApprovalRequested { summary, .. } => format!("承認が必要です: {summary}"),
        TaskEvent::Warning { message } => format!("警告: {message}"),
        TaskEvent::Error { message } => format!("エラー: {message}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_and_mode_labels_are_stable() {
        assert_eq!(status_label(ExecutionStatus::Queued), "待機中");
        assert_eq!(status_label(ExecutionStatus::Cancelled), "取消済み");
        assert_eq!(mode_label(TaskMode::Default), "Default");
        assert_eq!(mode_label(TaskMode::Plan), "Plan");
    }

    #[test]
    fn event_text_keeps_the_existing_format() {
        assert_eq!(
            event_text(&TaskEvent::StatusChanged {
                status: ExecutionStatus::Running
            }),
            "状態: 実行中"
        );
        assert_eq!(
            event_text(&TaskEvent::MessageDelta {
                text: "pong".to_owned()
            }),
            "pong"
        );
        assert_eq!(
            event_text(&TaskEvent::CommandCompleted {
                command: "cargo test".to_owned(),
                success: false,
            }),
            "コマンド失敗: cargo test"
        );
        assert_eq!(
            event_text(&TaskEvent::FileChanged {
                path: "src/main.rs".to_owned()
            }),
            "ファイル変更: src/main.rs"
        );
    }
}
