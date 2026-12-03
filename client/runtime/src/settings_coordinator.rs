use std::collections::VecDeque;

use client_state::{ResolvedSettings, SettingsSession, SettingsWatch};
use gpui::{App, AppContext, Context, Entity, Global};
use protocol_types::settings::{SettingKey, SettingValue, SettingsError, SettingsScope};

use crate::{client_adapter::ClientWorker, settings_sources::SettingsSources};
use client_ui_kit::theme;
use protocol_types::extension_ui::ThemeId;

const CAPACITY: usize = 64;

/// 1つのユーザー操作としてまとめて保存する設定変更。
#[derive(Clone, Debug)]
pub struct Change {
    /// `None` は保存値を消して既定値へ戻す。
    values: Vec<(SettingKey, Option<SettingValue>)>,
}

impl Change {
    pub fn set(key: SettingKey, value: SettingValue) -> Self {
        Self {
            values: vec![(key, Some(value))],
        }
    }

    pub fn clear(key: SettingKey) -> Self {
        Self {
            values: vec![(key, None)],
        }
    }

    /// 複数項目を 1 回の保存にまとめる。`None` は既定値へ戻す。
    pub fn update(values: Vec<(SettingKey, Option<SettingValue>)>) -> Self {
        Self { values }
    }

    /// 表示だけ先に反映し、保存が終われば共有 state の値に置き換わる。
    fn apply(&self, values: &mut ResolvedSettings) {
        for (key, value) in &self.values {
            match value {
                Some(value) => values.overlay(SettingsScope::User, *key, value.clone()),
                None => values.clear_overlay(*key),
            }
        }
    }

    fn save(&self, session: &SettingsSession) -> Result<(), SettingsError> {
        session.update(&self.values)
    }
}

struct SettingsGlobal(Entity<SettingsCoordinator>);
impl Global for SettingsGlobal {}

pub struct SettingsCoordinator {
    worker: ClientWorker<SettingsSession>,
    /// 保存済みの実効値。購読で更新される。
    confirmed: ResolvedSettings,
    watch: SettingsWatch,
    pending: VecDeque<Change>,
    active: bool,
    quit_when_idle: bool,
    shutting_down: bool,
    pub values: ResolvedSettings,
    pub message: String,
}

impl SettingsCoordinator {
    pub fn init(session: SettingsSession, cx: &mut App) {
        // 供給元の置き場を設定画面より先に用意する。
        SettingsSources::init(cx);
        let values = session.settings();
        let watch = session.subscribe();
        let entity = cx.new(|cx: &mut Context<Self>| {
            cx.on_app_quit(|this, _| this.wait_for_shutdown_saves())
                .detach();
            Self {
                worker: ClientWorker::new(session),
                confirmed: values.clone(),
                watch,
                pending: VecDeque::new(),
                active: false,
                quit_when_idle: false,
                shutting_down: false,
                values,
                message: String::new(),
            }
        });
        cx.set_global(SettingsGlobal(entity));
    }

    #[cfg(any(test, feature = "testing"))]
    pub fn test_is_idle(&self) -> bool {
        self.pending.is_empty()
    }

    pub fn shared(cx: &App) -> Entity<Self> {
        cx.global::<SettingsGlobal>().0.clone()
    }

    /// 設定が未初期化の環境（テストなど）では `None`。
    pub fn try_shared(cx: &App) -> Option<Entity<Self>> {
        cx.try_global::<SettingsGlobal>()
            .map(|global| global.0.clone())
    }

    #[cfg(any(not(target_family = "wasm"), test))]
    pub fn quit_after_pending(&mut self, cx: &mut Context<Self>) {
        self.quit_when_idle = true;
        self.finish_quit(cx);
    }

    fn wait_for_shutdown_saves(&mut self) -> impl std::future::Future<Output = ()> + use<> {
        let pending = !self.shutting_down && !self.pending.is_empty();
        self.shutting_down = true;
        self.quit_when_idle = false;
        // 先頭は既にworkerへ渡されている。残りはforeground taskを介さず引き継ぐ。
        let remaining: Vec<_> = self
            .pending
            .iter()
            .skip(usize::from(self.active))
            .cloned()
            .collect();
        let worker = self.worker.clone();
        let receiver = pending.then(|| {
            worker.request(move |session| {
                let mut failure = None;
                for change in remaining {
                    if let Err(error) = change.save(session) {
                        failure = Some(error.to_string());
                    }
                }
                failure.map_or(Ok(()), Err)
            })
        });
        async move {
            let _worker = worker;
            let Some(receiver) = receiver else { return };
            loop {
                match receiver.try_recv() {
                    Ok(Ok(())) | Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                    Ok(Err(error)) => {
                        eprintln!("終了時の設定保存に失敗しました: {error}");
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        client_ui_kit::timer::Timer::after(std::time::Duration::from_millis(5))
                            .await;
                    }
                }
            }
        }
    }

    fn finish_quit(&mut self, cx: &mut Context<Self>) {
        if self.quit_when_idle && self.pending.is_empty() {
            self.quit_when_idle = false;
            if cx.windows().is_empty() {
                cx.quit();
            }
        }
    }

    pub fn change(&mut self, change: Change, cx: &mut Context<Self>) {
        if self.shutting_down {
            return;
        }
        if self.pending.len() >= CAPACITY {
            self.message = "設定の処理待ちが上限に達しました".into();
            cx.notify();
            return;
        }
        self.pending.push_back(change);
        if !self.active && !self.start_next(cx) {
            return;
        }
        self.message.clear();
        self.publish(cx);
    }

    fn start_next(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(change) = self.pending.front().cloned() else {
            self.active = false;
            return true;
        };
        let admitted = self.worker.submit(
            cx,
            move |session| {
                let result = change.save(session).map_err(|error| error.to_string());
                Ok((result, session.settings()))
            },
            |this, result, cx| {
                this.pending.pop_front();
                match result {
                    Ok((outcome, values)) => {
                        this.confirmed = values;
                        this.message = outcome.err().unwrap_or_default();
                    }
                    Err(error) => this.message = error,
                }
                this.active = false;
                if !this.shutting_down {
                    this.start_next(cx);
                }
                this.publish(cx);
            },
        );
        match admitted {
            Ok(()) => {
                self.active = true;
                true
            }
            Err(error) => {
                self.message = error;
                self.pending.clear();
                self.active = false;
                self.publish(cx);
                false
            }
        }
    }

    pub fn clear(&mut self, key: SettingKey, cx: &mut Context<Self>) {
        self.change(Change::clear(key), cx)
    }

    fn publish(&mut self, cx: &mut Context<Self>) {
        // coordinator を経由しない保存（別 Session）も購読から取り込む。
        while let Ok(snapshot) = self.watch.try_recv() {
            self.confirmed = snapshot;
        }
        self.values = self.confirmed.clone();
        for change in &self.pending {
            change.apply(&mut self.values);
        }
        theme::set_active(&ThemeId::new(self.values.theme().to_owned()), cx);
        theme::syntax::set_active(self.values.syntax_theme(), cx);
        cx.refresh_windows();
        cx.notify();
        self.finish_quit(cx);
    }
}

#[cfg(test)]
mod tests;
