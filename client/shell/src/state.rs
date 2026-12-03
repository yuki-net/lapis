use client_ui_kit::time::Instant;
use std::time::Duration;

use client_state::DocumentTab;

use crate::extension_ui::FeatureRegistry;
use protocol_types::extension_ui::ZonePosition;

use super::{DockLayout, PanelHost, PanelId, PanelTab, ViewInstanceId};

const PANEL_SPAN_ANIMATION_DURATION: Duration = Duration::from_millis(160);

#[derive(Clone, Debug)]
pub struct PanelSpanTransition {
    from_side: f32,
    from_bottom: f32,
    target_open: bool,
    started_at: Instant,
}

impl PanelSpanTransition {
    pub fn from_visual(
        from_side: f32,
        from_bottom: f32,
        target_open: bool,
        started_at: Instant,
    ) -> Self {
        Self {
            from_side,
            from_bottom,
            target_open,
            started_at,
        }
    }

    fn progress(&self, now: Instant) -> f32 {
        (now.duration_since(self.started_at).as_secs_f32()
            / PANEL_SPAN_ANIMATION_DURATION.as_secs_f32())
        .min(1.0)
    }

    fn ease(progress: f32) -> f32 {
        1.0 - (1.0 - progress).powi(3)
    }

    fn phase_split(&self) -> f32 {
        let (first_distance, second_distance) = if self.target_open {
            (1.0 - self.from_side, 1.0 - self.from_bottom)
        } else {
            (self.from_bottom, self.from_side)
        };
        match (
            first_distance > f32::EPSILON,
            second_distance > f32::EPSILON,
        ) {
            (true, true) => 0.5,
            (true, false) => 1.0,
            (false, true) => 0.0,
            (false, false) => 0.5,
        }
    }

    fn phase_progress(progress: f32, start: f32, end: f32) -> f32 {
        if end <= start {
            return 1.0;
        }
        ((progress - start) / (end - start)).clamp(0.0, 1.0)
    }

    pub fn spans_layout(&self, now: Instant) -> bool {
        let progress = self.progress(now);
        if progress >= 1.0 {
            return self.target_open;
        }

        let split = self.phase_split();
        if self.target_open {
            self.from_bottom > f32::EPSILON || progress >= split
        } else {
            self.from_bottom > f32::EPSILON && progress < split
        }
    }

    pub fn bottom_extent(&self, now: Instant) -> f32 {
        let progress = self.progress(now);
        let split = self.phase_split();
        if self.target_open {
            let phase = Self::ease(Self::phase_progress(progress, split, 1.0));
            self.from_bottom + (1.0 - self.from_bottom) * phase
        } else {
            let phase = Self::ease(Self::phase_progress(progress, 0.0, split));
            self.from_bottom * (1.0 - phase)
        }
    }

    pub fn side_shortening(&self, now: Instant) -> f32 {
        let progress = self.progress(now);
        let split = self.phase_split();
        if self.target_open {
            let phase = Self::ease(Self::phase_progress(progress, 0.0, split));
            self.from_side + (1.0 - self.from_side) * phase
        } else {
            let phase = Self::ease(Self::phase_progress(progress, split, 1.0));
            self.from_side * (1.0 - phase)
        }
    }

    pub fn is_active(&self, now: Instant) -> bool {
        self.progress(now) < 1.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HeaderMenuSection {
    File,
    Edit,
    View,
    Window,
    Help,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickerTarget {
    Panel(PanelId),
    Zone(ZonePosition),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeMode {
    PanelWidth,
    BottomSpan,
    BottomHeight,
    RestoreLeft,
    RestoreRight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeTarget {
    Left,
    Right,
    Bottom,
}

#[derive(Clone, Debug)]
pub(super) struct PanelResize {
    pub(super) boundary: super::dock_geometry::PanelBoundary,
    pub(super) previous: gpui::Point<gpui::Pixels>,
}

#[derive(Clone)]
pub struct ShellState {
    pub focused_panel: Option<PanelId>,
    pub hidden_views: std::collections::HashSet<ViewInstanceId>,
    /// 利用できない拡張の View 種別。Task 単位の非表示とは別に保持する。
    pub hidden_view_types: std::collections::HashSet<protocol_types::extension_ui::ViewId>,
    /// 宣言をまだ受け取れていない View。配置は保持して表示だけを待つ。
    pub unregistered_view_types: std::collections::HashSet<protocol_types::extension_ui::ViewId>,
    pub layout: DockLayout,
    pub bottom_span_left_transition: Option<PanelSpanTransition>,
    pub bottom_span_right_transition: Option<PanelSpanTransition>,
    pub command_palette_open: bool,
    pub show_panel_controls: bool,
    pub tool_picker: Option<PickerTarget>,
    pub tool_picker_anchor: gpui::Point<gpui::Pixels>,
    pub tool_picker_query: String,
    pub tool_picker_selected: usize,
    /// 最後にEditorの正本としたactive document。snapshot更新でToolタブを奪わないために使う。
    active_document: Option<protocol_types::editor_core::DocumentId>,
    pub workspace_menu_open: bool,
    pub settings_menu_open: bool,
    pub header_menu_open: bool,
    pub header_menu_section: Option<HeaderMenuSection>,
    pub resizing: Option<ResizeTarget>,
    pub resize_start_pos: Option<gpui::Point<gpui::Pixels>>,
    pub resize_mode: Option<ResizeMode>,
    pub(super) panel_resize: Option<PanelResize>,
    /// 直近の viewport 幅から決めたレイアウト。Compact では Panel 配置を保存しない。
    pub layout_profile: std::cell::Cell<client_ui_kit::layout_profile::LayoutProfile>,
    /// パネル外バーの利用者配置と表示アニメーション。
    pub chrome: crate::chrome::ChromeState,
    /// 組み込みと稼働中拡張のパネル外宣言。タブ・バーと同じ Window 状態が所有する。
    pub chrome_declarations: crate::chrome::declaration::ChromeRegistry,
}

impl Default for ShellState {
    fn default() -> Self {
        Self {
            focused_panel: None,
            hidden_views: Default::default(),
            hidden_view_types: Default::default(),
            unregistered_view_types: Default::default(),
            layout: DockLayout::default(),
            bottom_span_left_transition: None,
            bottom_span_right_transition: None,
            command_palette_open: false,
            show_panel_controls: true,
            tool_picker: None,
            tool_picker_anchor: gpui::point(gpui::px(120.0), gpui::px(82.0)),
            tool_picker_query: String::new(),
            tool_picker_selected: 0,
            active_document: None,
            workspace_menu_open: false,
            settings_menu_open: false,
            header_menu_open: false,
            header_menu_section: None,
            resizing: None,
            resize_start_pos: None,
            resize_mode: None,
            panel_resize: None,
            layout_profile: std::cell::Cell::new(
                client_ui_kit::layout_profile::LayoutProfile::Wide,
            ),
            chrome: Default::default(),
            chrome_declarations: Default::default(),
        }
    }
}

impl ShellState {
    pub fn view_visible(&self, tab: &PanelTab) -> bool {
        !self.hidden_views.contains(&tab.instance_id())
            && tab.view_id().is_none_or(|view| {
                !self.hidden_view_types.contains(view)
                    && !self.unregistered_view_types.contains(view)
            })
    }

    /// ターミナルタブが実際に画面へ出ているか。自動起動の判定に使う。
    ///
    /// 表示中パネルで選択されているタブだけを見る。同じパネルの別タブを表示している
    /// あいだは、Terminal タブは画面に出ていない。
    #[cfg(test)]
    pub fn terminal_tab_visible(&self) -> bool {
        self.view_visible_in_layout(crate::ids::VIEW_TERMINAL)
    }

    /// 指定 View が表示中パネルで選択されているか。表示中だけ動かす処理の判定に使う。
    pub fn view_visible_in_layout(&self, view: &str) -> bool {
        self.layout.visible_panels().any(|panel| {
            self.visible_active(panel)
                .and_then(PanelTab::view_id)
                .is_some_and(|active| active.as_str() == view)
        })
    }

    pub fn visible_active<'a>(&self, panel: &'a PanelHost) -> Option<&'a PanelTab> {
        panel
            .active
            .as_ref()
            .filter(|tab| self.view_visible(tab))
            .or_else(|| panel.tabs.iter().find(|tab| self.view_visible(tab)))
    }
    /// 消えた追加先へ操作を適用しない。共有Viewは個体を保って移動する。
    pub fn open_panel_tab(&mut self, panel_id: &PanelId, tab: PanelTab) -> bool {
        if self.layout.panel(panel_id).is_none() {
            return false;
        }
        if let Some(source) = self.layout.panel_for_tab(&tab) {
            if self
                .layout
                .drop_tab(
                    &source,
                    &tab,
                    &super::PanelDrop::Into(panel_id.clone()),
                    (0.0, 0.0),
                    Instant::now(),
                )
                .is_err()
            {
                return false;
            }
        } else if !self.layout.insert_tab_in_panel(panel_id, tab, false) {
            return false;
        }
        self.layout.set_panel_open(panel_id, true);
        self.focused_panel = Some(panel_id.clone());
        true
    }

    pub fn bottom_spans_left_layout(&self, now: Instant) -> bool {
        self.bottom_span_left_transition
            .as_ref()
            .map(|transition| transition.spans_layout(now))
            .unwrap_or(self.layout.bottom_span_left)
    }

    pub fn bottom_spans_right_layout(&self, now: Instant) -> bool {
        self.bottom_span_right_transition
            .as_ref()
            .map(|transition| transition.spans_layout(now))
            .unwrap_or(self.layout.bottom_span_right)
    }

    pub fn bottom_left_extent(&self, now: Instant) -> f32 {
        self.bottom_span_left_transition
            .as_ref()
            .map(|transition| transition.bottom_extent(now))
            .unwrap_or(if self.layout.bottom_span_left {
                1.0
            } else {
                0.0
            })
    }

    pub fn bottom_right_extent(&self, now: Instant) -> f32 {
        self.bottom_span_right_transition
            .as_ref()
            .map(|transition| transition.bottom_extent(now))
            .unwrap_or(if self.layout.bottom_span_right {
                1.0
            } else {
                0.0
            })
    }

    pub fn left_side_shortening(&self, now: Instant) -> f32 {
        self.bottom_span_left_transition
            .as_ref()
            .map(|transition| transition.side_shortening(now))
            .unwrap_or(if self.layout.bottom_span_left {
                1.0
            } else {
                0.0
            })
    }

    pub fn right_side_shortening(&self, now: Instant) -> f32 {
        self.bottom_span_right_transition
            .as_ref()
            .map(|transition| transition.side_shortening(now))
            .unwrap_or(if self.layout.bottom_span_right {
                1.0
            } else {
                0.0
            })
    }

    pub fn bottom_span_is_animating(&self, now: Instant) -> bool {
        self.bottom_span_left_transition
            .as_ref()
            .is_some_and(|transition| transition.is_active(now))
            || self
                .bottom_span_right_transition
                .as_ref()
                .is_some_and(|transition| transition.is_active(now))
    }
    pub fn panels(&self) -> Vec<&PanelHost> {
        self.layout.panels()
    }

    pub fn set_tool_picker_query(&mut self, query: impl Into<String>) {
        self.tool_picker_query = query.into();
        self.tool_picker_selected = 0;
    }

    pub fn next_tool_instance(
        &mut self,
        view: &protocol_types::extension_ui::ViewId,
    ) -> Result<ViewInstanceId, getrandom::Error> {
        // 復元・移動・非表示の経路に依存せず、Layout全体の個体IDと照合する。
        loop {
            // Window・非表示Task・再起動をまたぐため、Layout内の連番に依存しない。
            let mut bytes = [0u8; 16];
            getrandom::fill(&mut bytes)?;
            let token = bytes
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            let instance = ViewInstanceId::new(format!("{}:{token}", view.as_str()));
            if !self
                .panels()
                .iter()
                .any(|panel| panel.tabs.iter().any(|tab| tab.instance_id() == instance))
            {
                return Ok(instance);
            }
        }
    }

    pub fn synchronize_documents(&mut self, documents: &[DocumentTab]) {
        let valid = documents
            .iter()
            .map(|document| &document.id)
            .collect::<Vec<_>>();
        let stale = self
            .layout
            .placements()
            .into_iter()
            .filter(|(tab, _)| matches!(tab, PanelTab::Document(id) if !valid.contains(&id)))
            .collect::<Vec<_>>();
        for (tab, panel_id) in stale {
            self.layout.remove_tab(&panel_id, &tab, Instant::now());
        }
        let next_active = documents
            .iter()
            .find(|document| document.active)
            .map(|document| document.id.clone());
        let active_changed = next_active != self.active_document;
        for document in documents {
            let tab = PanelTab::Document(document.id.clone());
            if !self.panels().iter().any(|panel| panel.contains(&tab)) {
                let _ = self.layout.open_tab(ZonePosition::Main, tab.clone());
            }
            if document.active {
                // 同じactive documentのままsnapshotが更新されても、
                // 利用者が選んだToolタブをDocumentタブへ戻さない。
                let tool_active = self
                    .layout
                    .panel_for_tab(&tab)
                    .and_then(|panel_id| self.layout.panel(&panel_id))
                    .is_some_and(|panel| matches!(panel.active, Some(PanelTab::Tool { .. })));
                if active_changed || !tool_active {
                    self.layout.activate_existing_tab(&tab);
                }
            }
        }
        self.active_document = next_active;
    }

    pub fn synchronize_activation(&self, registry: &mut FeatureRegistry) {
        registry.set_visible_views(self.layout.visible_panels().filter_map(|panel| {
            self.visible_active(panel)
                .and_then(PanelTab::view_id)
                .cloned()
        }));
    }
}

#[cfg(test)]
mod tests_actions;
#[cfg(test)]
mod tests_layout;
