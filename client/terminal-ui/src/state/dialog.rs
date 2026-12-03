//! Terminal の確認ダイアログ。PanelUi 共通ダイアログへ移行した終了確認を持つ。

use client_ui_kit::components::PanelDialog;
use gpui::{AppContext, Context};
use protocol_types::extension_ui::{DialogOutcome, DialogRequest, DialogResult, DialogTone};

use super::TerminalFeature;

impl TerminalFeature {
    pub(crate) fn confirm_terminate(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.active_id() else {
            return;
        };
        let request = DialogRequest::new(
            self.terminate_dialog_id(&id),
            "Terminalを終了しますか？",
            "終了",
        )
        .message(format!(
            "{} のshellとCLIを終了します。他のClientもこのTerminalを使用できなくなります。",
            id.as_str()
        ))
        .cancel("戻る")
        .tone(DialogTone::Warning);
        if request.validate_ui().is_err() {
            return;
        }
        let dialog = cx.new(|cx| PanelDialog::new(request, cx));
        let subscription = cx.subscribe(&dialog, |this, _, result: &DialogResult, cx| {
            this.finish_dialog(result, cx)
        });
        self.dialog = Some(dialog);
        self.dialog_subscription = Some(subscription);
        self.dialog_terminal = Some(id);
        cx.notify();
    }

    fn finish_dialog(&mut self, result: &DialogResult, cx: &mut Context<Self>) {
        let terminal = self.dialog_terminal.clone();
        self.dialog = None;
        self.dialog_subscription = None;
        if let Some(id) = terminal
            && result.request_id == self.terminate_dialog_id(&id)
            && matches!(result.outcome, DialogOutcome::Confirmed(_))
        {
            self.operate(move |session| session.terminate(&id), cx);
        }
        cx.notify();
    }
}
