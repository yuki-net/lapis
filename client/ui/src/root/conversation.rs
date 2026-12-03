use super::*;
use crate::commands::UiCommand;
use crate::features::conversation::ConversationEvent;
use gpui::Context;

impl DesktopRoot {
    /// 一覧の会話選択は共通APIへ渡し、作業環境を変える操作だけWindow数で制限する。
    pub(crate) fn handle_conversation_event(
        &mut self,
        event: ConversationEvent,
        cx: &mut Context<Self>,
    ) {
        if let ConversationEvent::Switch(id) = event {
            self.dispatch_workbench_command(UiCommand::SelectConversation(id), cx);
            return;
        }
        if self.group.read(cx).members.len() > 1 || self.group.read(cx).closing {
            self.set_status(
                "別Windowのタブを閉じるか再ドックしてから会話を切り替えてください".into(),
                cx,
            );
            return;
        }
        let view = self.persisted_view(cx);
        self.editor.update(cx, |editor, cx| {
            editor.submit(
                false,
                move |client| {
                    client.persist_view(view)?;
                    match event {
                        ConversationEvent::RegisterProject => {
                            if let Some(path) = client.choose_workspace_path() {
                                client
                                    .conversation
                                    .register_project(&mut client.editor, path)
                                    .map_err(|error| error.to_string())?;
                            }
                            Ok(())
                        }
                        ConversationEvent::RegisterSource(project) => {
                            if let Some(path) = client.choose_workspace_path() {
                                client
                                    .conversation
                                    .register_source(&mut client.editor, &project, path)
                                    .map_err(|error| error.to_string())?;
                            }
                            Ok(())
                        }
                        ConversationEvent::Create {
                            project,
                            primary,
                            sub,
                        } => client
                            .conversation
                            .create_conversation(&mut client.editor, &project, primary, sub)
                            .map(|_| ())
                            .map_err(|error| error.to_string()),
                        ConversationEvent::Source(role) => client
                            .conversation
                            .switch_source(&mut client.editor, role)
                            .map_err(|error| error.to_string()),
                        ConversationEvent::Switch(id) => client
                            .conversation
                            .switch(&id, &mut client.editor)
                            .map(|_| ())
                            .map_err(|error| error.to_string()),
                    }
                },
                cx,
            )
        });
    }

    /// 左の会話一覧・Command・ショートカットが共有する会話選択APIです。
    pub(super) fn select_conversation(
        &mut self,
        id: protocol_types::editor_core::ConversationId,
        cx: &mut Context<Self>,
    ) {
        if self.group.read(cx).closing || self.group.read(cx).synchronization_required {
            self.set_status(
                "終了・再同期処理の完了後に会話を選択してください".into(),
                cx,
            );
            return;
        }
        if self.editor.read(cx).has_pending() {
            self.set_status("処理の完了後に会話を選択してください".into(), cx);
            return;
        }
        if self.conversation.read(cx).context.as_ref() == Some(&id) {
            return;
        }
        if self.group.read(cx).members.len() > 1 || self.group.read(cx).closing {
            self.set_status(
                "別Windowのタブを閉じるか再ドックしてから会話を切り替えてください".into(),
                cx,
            );
            return;
        }
        let view = self.persisted_view(cx);
        self.editor.update(cx, |editor, cx| {
            editor.submit(
                false,
                move |client| {
                    client.persist_view(view)?;
                    client
                        .conversation
                        .switch(&id, &mut client.editor)
                        .map(|_| ())
                        .map_err(|error| error.to_string())
                },
                cx,
            )
        });
    }
}
