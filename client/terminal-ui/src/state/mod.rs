mod actions;
mod appearance;
mod dialog;
mod input;
mod operations;
mod presentation;
mod requests;
mod sessions;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use client_state::ResolvedSettings;
use client_terminal_state::{RestoredTerminal, TerminalSession};
use protocol_types::editor_core::ConversationId;
use protocol_types::terminal::{TerminalError, TerminalInput};

use appearance::{terminal_caret, terminal_font_family, terminal_number, terminal_profile};
use requests::{AutoStart, TerminalRequests};
use sessions::{PollProjection, TerminalSessions};

/// Terminal Resourceの変化。Shellは受信してタブをResource参照へ更新する。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalFeatureEvent {
    /// 新しい Terminal を開始した。
    Started(protocol_types::terminal::TerminalId),
    /// 新しいタブを開く操作。タブは Shell が1つ増やす。
    NewTabRequested,
}

/// 非表示タブで変更通知を何回に1回 poll するか。100ms 通知でおよそ 2Hz になる。
const HIDDEN_POLL_INTERVAL: u32 = 5;

/// 非表示タブの poll 間引き。
///
/// 時間ではなく通知回数だけを数える。Host は Terminal が動いている間 100ms ごとに
/// 通知するため、回数で間引けば時計に依存せず決定的に検証できる。
#[derive(Default)]
pub(super) struct HiddenPollThrottle {
    skipped: u32,
}

impl HiddenPollThrottle {
    /// 通知 1 回を受け取り、poll すべきかを返す。表示中は常に poll する。
    pub(super) fn admit(&mut self, visible: bool) -> bool {
        if visible {
            self.skipped = 0;
            return true;
        }
        self.skipped = self.skipped.wrapping_add(1);
        if self.skipped < HIDDEN_POLL_INTERVAL {
            return false;
        }
        self.skipped = 0;
        true
    }

    /// 表示に戻ったときに数え直す。次の通知は必ず poll する。
    pub(super) fn reset(&mut self) {
        self.skipped = 0;
    }
}

pub struct TerminalFeature {
    worker: client_runtime::client_adapter::ClientWorker<TerminalSessions>,
    live_sessions: Arc<AtomicBool>,
    extension_settings: Option<client_state::ExtensionContributionSession>,
    pub(super) terminals: Vec<protocol_types::terminal::TerminalSnapshot>,
    /// 各 Terminal の操作権。表示に使う。
    pub(super) owners: HashMap<String, Option<String>>,
    /// この Client 自身の caller id。owner と比較して非 owner かを判定する。
    pub(super) caller_id: Option<String>,
    /// 表示文言の解決に使うロケール。設定の locale 変更で切り替える。
    pub(super) locale: client_ui_kit::localization::Localizer,
    /// `terminals` に適用した最後の版。古い結果で上書きしないために使う。
    projected: u64,
    pub(super) discovered: Vec<protocol_types::terminal::TerminalSnapshot>,
    pub(super) selected: Option<protocol_types::terminal::TerminalId>,
    selected_by_context:
        HashMap<(Option<PathBuf>, ConversationId), protocol_types::terminal::TerminalId>,
    bound_resource: Option<protocol_types::terminal::TerminalId>,
    pub(super) focus: gpui::FocusHandle,
    pub(super) marked: String,
    /// 端末ごとの送信待ち入力。Text のバッチ化と入力順序を担う。
    pub(super) inputs: Vec<(
        protocol_types::terminal::TerminalId,
        super::input::TerminalInputQueue,
    )>,
    input_sequence: u64,
    input_flush_scheduled: bool,
    /// 失敗後に再同期付きの再送を 1 回だけ行うための印。
    input_recovery: bool,
    resyncing_inputs: bool,
    /// 再同期を開始したコンテキスト世代。切り替え後の古い結果を捨てるために使う。
    input_epoch: u64,
    /// 入力失敗で表示中のエラー。次の入力成功時に同じ端末の同じ message だけを消す。
    input_error: Option<(protocol_types::terminal::TerminalId, String)>,
    /// 右クリック／セッション一覧ボタンで開くメニューのアンカー。None のときは閉じている。
    pub(super) context_menu: Option<()>,
    pub(super) context_anchor: Option<gpui::Point<gpui::Pixels>>,
    /// 表示中の共通ダイアログと、その結果の購読。
    pub(super) dialog: Option<gpui::Entity<client_ui_kit::components::PanelDialog>>,
    pub(super) dialog_subscription: Option<gpui::Subscription>,
    /// ダイアログの対象 Terminal。結果の照合に使う。
    pub(super) dialog_terminal: Option<protocol_types::terminal::TerminalId>,
    /// 描画に使うフォント設定。設定 UI から変更できるようにする。
    pub(super) font_family: gpui::SharedString,
    pub(super) font_size: f32,
    pub(super) line_height_percent: u8,
    pub(super) caret_shape: protocol_types::settings::TerminalCaretShape,
    /// Host が許可する Terminal profile。既定プロファイルの解決と例外操作に使う。
    pub(super) profiles: protocol_types::terminal::TerminalProfiles,
    /// 設定画面へ公開する profile 一覧。設定の供給元と共有する。
    pub(super) profiles_catalog: std::rc::Rc<std::cell::RefCell<super::TerminalProfileCatalog>>,
    /// 設定で選ばれた既定 profile ID。`None` は Host の既定に従う。
    pub(super) default_profile: Option<protocol_types::terminal::TerminalProfileId>,
    /// ターミナルタブを初めて開いたときの自動起動状態。
    auto_start: AutoStart,
    /// タブ表示後に自動起動を要求されたか。
    pub(super) pending_auto_start: bool,
    /// ターミナルタブが画面に出ているか。表示の切り替えだけでは終了しない。
    tab_visible: bool,
    /// 非表示タブの poll 間引き。通知回数だけを数える。
    hidden_poll: HiddenPollThrottle,
    /// 投影を適用した回数。変化のない poll が投影しないことを検証する。
    #[cfg(test)]
    pub(super) projections: usize,
    /// Host の profile 一覧を読み終えたか。読み終えるまで既定 profile は決めない。
    profiles_loaded: bool,
    /// 非同期 backend が一時的に一覧を返せなかった場合、次の変更通知で再取得する。
    profiles_retry: bool,
    pub(super) last_metrics: Option<super::view::TerminalMetrics>,
    /// 直近の描画で求めた表示領域の列数・行数。初回起動をこのサイズで行う。
    pub(super) pending_size: Option<(u16, u16)>,
    pub(super) last_size: Option<(protocol_types::terminal::TerminalId, (u16, u16))>,
    /// 行の内容から shaped line を引き当てるキャッシュ。フォント変更時に捨てる。
    pub(super) line_cache: super::canvas::TerminalLineCache,
    /// 出力の notify を frame 単位に集約するための印。render の冒頭で戻す。
    pub(super) pending_output_render: bool,
    /// Terminal出力の表示状態。
    /// None = 未処理（output変更を検知していない）
    /// Some(None) = scroll pending（outputは変更済みだがscroll-followが未完了）
    /// Some(Some((id, revision))) = 完了（scroll-followが成功した）
    pub(super) visible_output: Option<Option<(protocol_types::terminal::TerminalId, u64)>>,
    pub(super) root: Option<std::path::PathBuf>,
    conversation: ConversationId,
    requests: TerminalRequests,
    pub(super) message: String,
    message_from_poll: bool,
    pub(super) scroll: client_ui_kit::components::ScrollState,
}

impl gpui::EventEmitter<TerminalFeatureEvent> for TerminalFeature {}
impl TerminalFeature {
    /// より新しい版だけを画面へ適用する。古い action / poll の結果で上書きしない。
    /// 端末一覧と操作権を同じ版で投影する。古い版なら両方とも捨てる。
    fn apply_projection(
        &mut self,
        version: u64,
        terminals: Vec<protocol_types::terminal::TerminalSnapshot>,
        owners: HashMap<String, Option<String>>,
    ) {
        if version < self.projected {
            return;
        }
        #[cfg(test)]
        {
            self.projections += 1;
        }
        self.projected = version;
        self.terminals = terminals;
        self.owners = owners;
    }
    pub fn summaries(&self) -> Vec<protocol_types::terminal::TerminalSnapshot> {
        self.terminals.clone()
    }
    pub(crate) fn persistence_summaries(&self) -> Vec<RestoredTerminal> {
        self.terminals
            .iter()
            .map(|terminal| RestoredTerminal {
                id: Some(terminal.id.clone()),
                cwd: terminal.cwd.clone(),
                status: terminal.status,
                columns: terminal.screen.size.columns,
                rows: terminal.screen.size.rows,
            })
            .collect()
    }
    pub(crate) fn persistence_owner(&self) -> Option<ConversationId> {
        (self.requests.pending_actions == 0 && !self.requests.context_unavailable)
            .then(|| self.conversation.clone())
    }
    /// テスト用: 指定 Task と root に一致し、参照先が実在する場合だけ保存先を返す。
    #[cfg(test)]
    pub(crate) fn persistence_owner_for(
        &self,
        task: &ConversationId,
        root: Option<&std::path::Path>,
    ) -> Option<ConversationId> {
        self.persistence_owner().filter(|owner| {
            owner == task
                && self.root.as_deref() == root
                && self
                    .bound_resource
                    .as_ref()
                    .is_none_or(|id| self.terminals.iter().any(|terminal| &terminal.id == id))
        })
    }

    /// タブの参照先 Resource を固定する。復元時と開始時に使う。
    #[cfg(test)]
    pub(crate) fn bind_resource(&mut self, resource: Option<protocol_types::terminal::TerminalId>) {
        self.bound_resource = resource;
    }

    /// タブの参照先が無くなったとき、固定参照とそれに基づく自動起動の判断を捨てる。
    ///
    /// 固定参照が残っていると `ensure_auto_start` が「既存 Terminal への再アタッチ」と
    /// みなして起動を拒否するため、参照先が無いと確定した時点で解除する。
    /// 参照が元から無い場合は状態を変えない。
    #[cfg(test)]
    pub(crate) fn release_resource(&mut self) {
        if self.bound_resource.take().is_some() {
            // 参照先を前提にした判定を取り消し、表示中のタブで改めて判定できるようにする。
            self.auto_start = AutoStart::Idle;
            self.pending_auto_start = self.tab_visible;
        }
    }

    /// タブが参照するHost Terminalへ接続する。見つからない場合も新しいshellは開始しない。
    pub(crate) fn show_resource(
        &mut self,
        resource: protocol_types::terminal::TerminalId,
        cx: &mut gpui::Context<Self>,
    ) {
        if self.bound_resource.as_ref() == Some(&resource) {
            return;
        }
        self.bound_resource = Some(resource.clone());
        // 起動直後の `Started` は同じ Terminal を参照する。既に手元にあるなら
        // 再アタッチせず、そのまま表示対象へ切り替える。
        if self
            .terminals
            .iter()
            .any(|terminal| terminal.id == resource)
        {
            self.selected = Some(resource);
            cx.notify();
            return;
        }
        self.attach(resource, cx);
    }
    /// タブ1つ分の実体を作る。
    ///
    /// タブは1セッションを持つ。Host の変更通知は機能側の Lifecycle が1本だけ
    /// 購読して全タブへ配るため、ここでは購読しない。
    pub(crate) fn new(
        session: TerminalSession,
        root: Option<PathBuf>,
        conversation: ConversationId,
        settings_catalog: std::rc::Rc<std::cell::RefCell<super::TerminalProfileCatalog>>,
        extension_settings: Option<client_state::ExtensionContributionSession>,
        cx: &mut gpui::Context<Self>,
    ) -> Self {
        let terminals = session.terminals().to_vec();
        let coordinator = client_runtime::settings_coordinator::SettingsCoordinator::try_shared(cx);
        let values = extension_settings
            .as_ref()
            .and_then(|session| session.resolved())
            .or_else(|| {
                coordinator
                    .as_ref()
                    .map(|coordinator| coordinator.read(cx).values.clone())
            });
        let font_family: gpui::SharedString = values
            .as_ref()
            .and_then(terminal_font_family)
            .unwrap_or_else(|| super::default_font_family().to_owned())
            .into();
        let font_size = values
            .as_ref()
            .and_then(|values| {
                terminal_number(
                    values,
                    "font-size",
                    client_state::ResolvedSettings::terminal_font_size,
                )
            })
            .unwrap_or_else(super::default_font_size) as f32;
        let line_height_percent = values
            .as_ref()
            .and_then(|values| {
                terminal_number(
                    values,
                    "line-height-percent",
                    client_state::ResolvedSettings::terminal_line_height_percent,
                )
            })
            .unwrap_or_else(super::default_line_height_percent);
        let caret_shape = values.as_ref().and_then(terminal_caret).unwrap_or_default();
        let default_profile = values
            .as_ref()
            .and_then(terminal_profile)
            .map(protocol_types::terminal::TerminalProfileId::new);
        // 操作権の owner と比較するため、この接続自身の caller id を覚える。
        let caller_id = session.backend().caller_id();
        let mut locale = client_ui_kit::localization::Localizer::bundled();
        if let Some(values) = values.as_ref() {
            locale.set_active(&values.locale());
        }
        let sessions = TerminalSessions::new(session, root.clone(), conversation.clone());
        let live_sessions = Arc::clone(&sessions.live_sessions);
        let mut feature = Self {
            worker: client_runtime::client_adapter::ClientWorker::new(sessions),
            live_sessions,
            extension_settings,
            terminals,
            owners: HashMap::new(),
            caller_id,
            locale,
            projected: 0,
            discovered: Vec::new(),
            selected: None,
            selected_by_context: HashMap::new(),
            bound_resource: None,
            focus: cx.focus_handle(),
            marked: String::new(),
            inputs: Vec::new(),
            input_sequence: 0,
            input_flush_scheduled: false,
            input_recovery: false,
            resyncing_inputs: false,
            input_epoch: 0,
            input_error: None,
            context_menu: None,
            context_anchor: None,
            dialog: None,
            dialog_subscription: None,
            dialog_terminal: None,
            font_family,
            font_size,
            line_height_percent,
            caret_shape,
            profiles: protocol_types::terminal::TerminalProfiles::default(),
            profiles_catalog: settings_catalog,
            default_profile,
            auto_start: AutoStart::Idle,
            pending_auto_start: false,
            tab_visible: false,
            hidden_poll: HiddenPollThrottle::default(),
            #[cfg(test)]
            projections: 0,
            profiles_loaded: false,
            profiles_retry: false,
            last_metrics: None,
            pending_size: None,
            last_size: None,
            line_cache: Default::default(),
            pending_output_render: false,
            visible_output: None, // None = 未処理
            root,
            conversation,
            requests: TerminalRequests::default(),
            message: String::new(),
            message_from_poll: false,
            scroll: client_ui_kit::components::ScrollState::new(),
        };
        if let Some(coordinator) = coordinator {
            cx.observe(&coordinator, |feature, coordinator, cx| {
                let values = feature
                    .extension_settings
                    .as_ref()
                    .and_then(|session| session.resolved())
                    .unwrap_or_else(|| coordinator.read(cx).values.clone());
                feature.apply_terminal_appearance(&values, cx);
            })
            .detach();
        }
        feature.load_profiles(cx);
        feature
    }

    /// テスト用: profile の供給元を共有しない実体を作る。
    #[cfg(test)]
    pub(crate) fn test_new(
        session: TerminalSession,
        root: Option<PathBuf>,
        conversation: ConversationId,
        cx: &mut gpui::Context<Self>,
    ) -> Self {
        Self::new(
            session,
            root,
            conversation,
            std::rc::Rc::new(std::cell::RefCell::new(
                super::TerminalProfileCatalog::default(),
            )),
            None,
            cx,
        )
    }

    /// Host が許可する profile を worker 経由で取得する。UI thread を止めない。
    fn load_profiles(&mut self, cx: &mut gpui::Context<Self>) {
        self.profiles_loaded = false;
        let Some(root) = self.root.clone() else {
            self.profiles = protocol_types::terminal::TerminalProfiles::default();
            self.profiles_retry = false;
            super::publish_profile_catalog(&self.profiles, &self.profiles_catalog, cx);
            self.profiles_loaded = true;
            return;
        };
        let load_root = root.clone();
        let _ = self.worker.submit(
            cx,
            move |sessions| Ok(sessions.session.profiles(&load_root)),
            move |feature, result, cx| {
                if feature.root.as_deref() != Some(root.as_path()) {
                    return;
                }
                match result {
                    Ok(Ok(profiles)) => {
                        feature.profiles = profiles;
                        feature.profiles_retry = false;
                        feature.profiles_loaded = true;
                    }
                    Ok(Err(_)) | Err(_) => {
                        feature.profiles = protocol_types::terminal::TerminalProfiles::default();
                        feature.profiles_retry = true;
                        feature.profiles_loaded = false;
                    }
                }
                super::publish_profile_catalog(&feature.profiles, &feature.profiles_catalog, cx);
                // profile が揃ってから既定 profile を解決する。
                feature.ensure_auto_start(cx);
                cx.notify();
            },
        );
    }

    pub(super) fn active_id(&self) -> Option<protocol_types::terminal::TerminalId> {
        if let Some(id) = &self.bound_resource {
            return self
                .terminals
                .iter()
                .find(|terminal| &terminal.id == id)
                .map(|terminal| terminal.id.clone());
        }
        self.selected
            .as_ref()
            .filter(|id| self.terminals.iter().any(|terminal| terminal.id == **id))
            .cloned()
            .or_else(|| self.terminals.last().map(|terminal| terminal.id.clone()))
    }

    pub(super) fn active_screen(&self) -> Option<&protocol_types::terminal::TerminalScreen> {
        let active = self.active_id()?;
        self.terminals
            .iter()
            .find(|terminal| terminal.id == active)
            .map(|terminal| &terminal.screen)
    }

    /// ローカライズされた文言を解決する。
    pub(super) fn t(&self, key: &str) -> String {
        self.locale
            .resolve(&client_ui_kit::localization::MessageId::new(key))
    }

    /// アクティブな Terminal の操作権を持つ別の Client。自分が owner なら `None`。
    pub(super) fn foreign_owner(&self) -> Option<String> {
        let id = self.active_id()?;
        let owner = self.owners.get(id.as_str()).cloned().flatten()?;
        (self.caller_id.as_deref() != Some(owner.as_str())).then_some(owner)
    }

    /// 非 owner 時にヘッダへ出す案内。(本文, 補足, 取り戻すボタンの文言)。
    pub(super) fn owner_notice(&self) -> Option<(String, String, String)> {
        let owner = self.foreign_owner()?;
        Some((
            self.t("terminal.owner.notice").replace("{owner}", &owner),
            self.t("terminal.owner.paused"),
            self.t("terminal.owner.takeover"),
        ))
    }
}
