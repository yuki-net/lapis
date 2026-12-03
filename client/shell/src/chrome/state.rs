//! パネル外バーの実行時状態。
//!
//! 宣言（[`super::declaration`]）と利用者配置（`ChromeLayout`）を受け取り、
//! アニメーション中の高さとアンマウント可否を決める。配置データ自体は
//! 保存対象で、この型は端末の一時状態を持つ。

use std::time::Duration;

use client_ui_kit::time::Instant;
use client_ui_kit::tokens;
use protocol_types::extension_ui::ChromeLayout;

mod slots;

pub use slots::ChromeSlot;

const BAR_ANIMATION_DURATION: Duration = Duration::from_millis(160);
const CONTROLS_ANIMATION_DURATION: Duration = Duration::from_millis(140);

#[derive(Clone, Copy, Debug)]
struct Transition {
    from: f32,
    to: f32,
    started: Instant,
    duration: Duration,
}

impl Transition {
    fn new(from: f32, to: f32, duration: Duration) -> Self {
        Self {
            from,
            to,
            started: Instant::now(),
            duration,
        }
    }

    fn progress(&self, now: Instant) -> f32 {
        if self.duration.is_zero() {
            return 1.0;
        }
        (now.saturating_duration_since(self.started).as_secs_f32() / self.duration.as_secs_f32())
            .clamp(0.0, 1.0)
    }

    fn value(&self, now: Instant) -> f32 {
        let progress = self.progress(now);
        let eased = 1.0 - (1.0 - progress).powi(3);
        self.from + (self.to - self.from) * eased
    }

    fn active(&self, now: Instant) -> bool {
        self.progress(now) < 1.0
    }
}

#[derive(Clone, Debug, Default)]
pub struct ChromeState {
    layout: ChromeLayout,
    top: Option<Transition>,
    bottom: Option<Transition>,
    controls_revealed: bool,
    controls: Option<Transition>,
}

impl ChromeState {
    pub fn layout(&self) -> &ChromeLayout {
        &self.layout
    }

    /// 復元時はアニメーションを伴わずに配置を置き換える。
    pub fn restore_layout(&mut self, layout: ChromeLayout) {
        self.layout = layout.normalized();
        self.top = None;
        self.bottom = None;
        self.controls_revealed = self.layout.top_bar;
        self.controls = None;
    }

    pub fn toggle_top_bar(&mut self) -> bool {
        let now = Instant::now();
        let full = Self::full_top_height();
        let from = self.top_height(now);
        let open = self.layout.toggle_top_bar();
        self.top = Some(Transition::new(
            from,
            if open { full } else { 0.0 },
            BAR_ANIMATION_DURATION,
        ));
        let controls_from = self.controls_opacity(now, true);
        self.controls_revealed = open;
        self.controls = Some(Transition::new(
            controls_from,
            if open { 1.0 } else { 0.0 },
            CONTROLS_ANIMATION_DURATION,
        ));
        open
    }

    pub fn toggle_bottom_bar(&mut self) -> bool {
        let now = Instant::now();
        let full = self.layout.bottom_bar_height;
        let from = self.bottom_height(now);
        let open = self.layout.toggle_bottom_bar();
        self.bottom = Some(Transition::new(
            from,
            if open { full } else { 0.0 },
            BAR_ANIMATION_DURATION,
        ));
        open
    }

    pub fn set_bottom_bar_height(&mut self, height: f32) {
        self.layout.bottom_bar_height = height.clamp(
            ChromeLayout::MIN_BOTTOM_BAR_HEIGHT,
            ChromeLayout::MAX_BOTTOM_BAR_HEIGHT,
        );
    }

    pub fn set_controls_hovered(&mut self, hovered: bool) {
        if hovered == self.controls_revealed {
            return;
        }
        let now = Instant::now();
        let from = self.controls_opacity(now, false);
        self.controls_revealed = hovered;
        self.controls = Some(Transition::new(
            from,
            if hovered { 1.0 } else { 0.0 },
            CONTROLS_ANIMATION_DURATION,
        ));
    }

    pub fn top_bar_visible(&self) -> bool {
        self.layout.top_bar
    }

    pub fn bottom_bar_visible(&self) -> bool {
        self.layout.bottom_bar
    }

    pub fn top_height(&self, now: Instant) -> f32 {
        self.top
            .map_or_else(
                || {
                    if self.layout.top_bar {
                        Self::full_top_height()
                    } else {
                        0.0
                    }
                },
                |transition| transition.value(now),
            )
            .clamp(0.0, Self::full_top_height())
    }

    pub fn bottom_height(&self, now: Instant) -> f32 {
        self.bottom
            .map_or_else(
                || {
                    if self.layout.bottom_bar {
                        self.layout.bottom_bar_height
                    } else {
                        0.0
                    }
                },
                |transition| transition.value(now),
            )
            .clamp(
                0.0,
                self.layout
                    .bottom_bar_height
                    .max(ChromeLayout::MIN_BOTTOM_BAR_HEIGHT),
            )
    }

    /// 上バーの描画を続けるか。閉じるアニメーション中は true のまま保持する。
    pub fn top_mounted(&self, now: Instant) -> bool {
        self.layout.top_bar
            || self
                .top
                .is_some_and(|transition| transition.active(now) || transition.to > 0.0)
    }

    pub fn bottom_mounted(&self, now: Instant) -> bool {
        self.layout.bottom_bar
            || self
                .bottom
                .is_some_and(|transition| transition.active(now) || transition.to > 0.0)
    }

    /// 上バー高さに合わせたワークスペース上端。全バー OFF で 0 になる。
    pub fn frame_top(&self, now: Instant) -> f32 {
        let full = Self::full_top_height();
        if full <= f32::EPSILON {
            return 0.0;
        }
        let ratio = self.top_height(now) / full;
        Self::full_frame_top() * ratio
    }

    /// 外側余白を残す係数。左右下バーは Zone の表示係数も含める。
    pub fn bar_factor(&self, now: Instant) -> f32 {
        let top = self.top_height(now) / Self::full_top_height().max(f32::EPSILON);
        let bottom = self.bottom_height(now) / self.layout.bottom_bar_height.max(f32::EPSILON);
        top.max(bottom).clamp(0.0, 1.0)
    }

    /// Dock へ渡す現在値。上端はバー高さに比例して移動し、全バー OFF で余白 0 になる。
    pub fn metrics(
        &self,
        now: Instant,
        layout: &crate::DockLayout,
    ) -> crate::dock_geometry::ChromeMetrics {
        let zone_factor = [
            protocol_types::extension_ui::ZonePosition::Left,
            protocol_types::extension_ui::ZonePosition::Right,
            protocol_types::extension_ui::ZonePosition::Bottom,
        ]
        .into_iter()
        .map(|position| layout.zone(position).visual_factor(now))
        .fold(0.0, f32::max);
        let padding_factor = self.bar_factor(now).max(zone_factor);
        crate::dock_geometry::ChromeMetrics {
            frame_top: self.frame_top(now),
            top_height: self.top_height(now),
            footer_height: self.bottom_height(now),
            padding: f32::from(tokens::spacing::GAP) * padding_factor.clamp(0.0, 1.0),
        }
    }

    pub fn controls_opacity(&self, now: Instant, top_visible: bool) -> f32 {
        if top_visible {
            return 1.0;
        }
        let target = if self.controls_revealed { 1.0 } else { 0.0 };
        self.controls
            .map_or(target, |transition| transition.value(now))
            .clamp(0.0, 1.0)
    }

    pub fn controls_mounted(&self, now: Instant, top_visible: bool) -> bool {
        top_visible
            || self.controls_revealed
            || self
                .controls
                .is_some_and(|transition| transition.active(now) || transition.to > 0.0)
    }

    /// 完了した遷移を落とし、次回描画で要素をアンマウントできるようにする。
    pub fn finish(&mut self, now: Instant) {
        if self.top.is_some_and(|transition| !transition.active(now)) {
            self.top = None;
        }
        if self
            .bottom
            .is_some_and(|transition| !transition.active(now))
        {
            self.bottom = None;
        }
        if self
            .controls
            .is_some_and(|transition| !transition.active(now))
        {
            self.controls = None;
        }
    }

    pub fn animating(&self, now: Instant) -> bool {
        self.top.is_some_and(|transition| transition.active(now))
            || self.bottom.is_some_and(|transition| transition.active(now))
            || self
                .controls
                .is_some_and(|transition| transition.active(now))
    }

    pub fn full_top_height() -> f32 {
        f32::from(tokens::size::TITLE_BAR_HEIGHT)
    }

    pub fn full_frame_top() -> f32 {
        (Self::full_top_height() + f32::from(tokens::size::HEADER_BUTTON)) / 2.0
            + f32::from(tokens::spacing::XS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn hiding_top_bar_keeps_it_mounted_until_the_animation_finishes() {
        let mut chrome = ChromeState::default();
        let start = Instant::now();
        assert!(!chrome.toggle_top_bar());
        assert!(chrome.top_mounted(start));
        assert!(chrome.top_height(start) > 0.0);
        let done = start + BAR_ANIMATION_DURATION + Duration::from_millis(1);
        chrome.finish(done);
        assert!(!chrome.top_mounted(done));
        assert_eq!(chrome.top_height(done), 0.0);
        assert_eq!(chrome.frame_top(done), 0.0);
    }

    #[test]
    fn all_bars_off_removes_outer_padding_factor() {
        let mut chrome = ChromeState::default();
        chrome.toggle_top_bar();
        chrome.toggle_bottom_bar();
        let done = Instant::now()
            + BAR_ANIMATION_DURATION
            + BAR_ANIMATION_DURATION
            + Duration::from_millis(1);
        chrome.finish(done);
        assert_eq!(chrome.bar_factor(done), 0.0);
    }

    #[test]
    fn window_controls_fade_in_only_while_the_top_bar_is_hidden() {
        let mut chrome = ChromeState::default();
        let now = Instant::now();
        assert_eq!(chrome.controls_opacity(now, true), 1.0);
        assert_eq!(chrome.controls_opacity(now, false), 0.0);
        chrome.set_controls_hovered(true);
        assert!(chrome.controls_mounted(now, false));
        let shown = now + CONTROLS_ANIMATION_DURATION + Duration::from_millis(1);
        chrome.finish(shown);
        assert!(chrome.controls_mounted(shown, false));
        assert_eq!(chrome.controls_opacity(shown, false), 1.0);
        chrome.set_controls_hovered(false);
        let hidden = shown + CONTROLS_ANIMATION_DURATION + Duration::from_millis(1);
        chrome.finish(hidden);
        assert!(!chrome.controls_mounted(hidden, false));
        assert_eq!(chrome.controls_opacity(hidden, false), 0.0);
    }

    #[test]
    fn bottom_bar_height_is_clamped() {
        let mut chrome = ChromeState::default();
        chrome.set_bottom_bar_height(1.0);
        assert_eq!(
            chrome.layout().bottom_bar_height,
            ChromeLayout::MIN_BOTTOM_BAR_HEIGHT
        );
        chrome.set_bottom_bar_height(10_000.0);
        assert_eq!(
            chrome.layout().bottom_bar_height,
            ChromeLayout::MAX_BOTTOM_BAR_HEIGHT
        );
    }
}
