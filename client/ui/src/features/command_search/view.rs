use std::ops::Range;

use crate::time::{Duration, Instant};

use gpui::{
    App, Bounds, Context, CursorStyle, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, GlobalElementId, LayoutId, Modifiers, MouseButton,
    MouseDownEvent, PaintQuad, Pixels, Point, ShapedLine, Style, TextRun, UTF16Selection,
    UnderlineStyle, Window, actions, div, fill, point, prelude::*, px, relative, size,
};

use crate::{
    components::{Icon, IconName, ScrollAxis, ScrollState, scroll_viewport},
    features::command_search::{CommandSearchProvider, SearchItem, SearchProvider},
};
use client_ui_kit::theme;
use protocol_types::extension_ui::CommandId;

actions!(
    quick_search,
    [
        SearchBackspace,
        SearchDelete,
        SearchLeft,
        SearchRight,
        SearchSelectAll,
        SearchHome,
        SearchEnd,
        SearchPrevious,
        SearchNext,
        SearchConfirm,
        SearchDismiss,
    ]
);

const DOUBLE_SHIFT_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Debug, Default)]
pub(crate) struct DoubleShiftDetector {
    shift_down: bool,
    first_press: Option<Instant>,
}

impl DoubleShiftDetector {
    pub(crate) fn modifiers_changed(&mut self, modifiers: Modifiers, now: Instant) -> bool {
        let only_shift = modifiers.shift
            && !modifiers.control
            && !modifiers.alt
            && !modifiers.platform
            && !modifiers.function;
        let rising_edge = only_shift && !self.shift_down;
        self.shift_down = modifiers.shift;
        if !rising_edge {
            return false;
        }

        if let Some(first_press) = self.first_press
            && now.saturating_duration_since(first_press) <= DOUBLE_SHIFT_INTERVAL
        {
            self.first_press = None;
            return true;
        }
        self.first_press = Some(now);
        false
    }

    pub(crate) fn normal_key_pressed(&mut self) {
        self.first_press = None;
    }

    pub(crate) fn reset(&mut self) {
        self.shift_down = false;
        self.first_press = None;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum QuickSearchEvent {
    Execute(CommandId),
    SubmitPath(String),
    SubmitText(String),
    Dismiss,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QuickInputMode {
    Path,
    Text,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SearchCategory {
    #[default]
    All,
    Actions,
    Files,
    Symbols,
    Text,
}

impl SearchCategory {
    const ALL: [Self; 5] = [
        Self::All,
        Self::Actions,
        Self::Files,
        Self::Symbols,
        Self::Text,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::All => "quick-search.all",
            Self::Actions => "quick-search.actions",
            Self::Files => "quick-search.files",
            Self::Symbols => "quick-search.symbols",
            Self::Text => "quick-search.text",
        }
    }
    fn available(self) -> bool {
        matches!(self, Self::All | Self::Actions)
    }
}

type QuickSearchEventHandler = dyn Fn(QuickSearchEvent, &mut Window, &mut Context<QuickSearch>);

pub(crate) struct QuickSearch {
    focus_handle: FocusHandle,
    universal: bool,
    category: SearchCategory,
    locale: client_ui_kit::localization::Localizer,
    query: String,
    path_title: Option<String>,
    input_mode: Option<QuickInputMode>,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    provider: CommandSearchProvider,
    matches: Vec<SearchItem>,
    selected_index: usize,
    on_event: Box<QuickSearchEventHandler>,
    results_scroll: ScrollState,
}

mod input_handler;
mod quick_search;
mod render;
#[cfg(test)]
mod tests;
mod text_element;

fn byte_offset_from_utf16(text: &str, target: usize) -> usize {
    let mut utf8 = 0;
    let mut utf16 = 0;
    for ch in text.chars() {
        if utf16 >= target {
            break;
        }
        utf8 += ch.len_utf8();
        utf16 += ch.len_utf16();
    }
    utf8
}

fn previous_selection(current: usize, len: usize) -> Option<usize> {
    (len > 0).then(|| current.checked_sub(1).unwrap_or(len - 1))
}

fn next_selection(current: usize, len: usize) -> Option<usize> {
    (len > 0).then(|| (current + 1) % len)
}

fn selected_command(matches: &[SearchItem], selected_index: usize) -> Option<CommandId> {
    matches.get(selected_index).map(|item| item.command.clone())
}

fn clamp_query_range(query: &str, range: Range<usize>) -> Range<usize> {
    let len = query.len();
    let mut start = range.start.min(len);
    let mut end = range.end.min(len).max(start);
    while start > 0 && !query.is_char_boundary(start) {
        start -= 1;
    }
    while end < len && !query.is_char_boundary(end) {
        end += 1;
    }
    start..end
}
