use super::*;

impl QuickSearch {
    pub(crate) fn set_locale_packs(
        &mut self,
        packs: &[protocol_types::localization::LocalePack],
        locale: &protocol_types::localization::LocaleId,
        cx: &mut Context<Self>,
    ) {
        let _ = self.locale.replace_external(packs);
        let _ = self.locale.set_active(locale);
        cx.notify();
    }
    pub(crate) fn new(
        cx: &mut Context<Self>,
        on_event: impl Fn(QuickSearchEvent, &mut Window, &mut Context<QuickSearch>) + 'static,
    ) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            universal: false,
            category: SearchCategory::All,
            locale: client_ui_kit::localization::Localizer::bundled(),
            query: String::new(),
            path_title: None,
            input_mode: None,
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
            provider: CommandSearchProvider::default(),
            matches: Vec::new(),
            selected_index: 0,
            on_event: Box::new(on_event),
            results_scroll: ScrollState::new(),
        }
    }

    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    pub(crate) fn open(&mut self, provider: CommandSearchProvider, cx: &mut Context<Self>) {
        self.path_title = None;
        self.input_mode = None;
        self.provider = provider;
        self.query.clear();
        self.selected_range = 0..0;
        self.selection_reversed = false;
        self.marked_range = None;
        self.refresh_matches();
        cx.notify();
    }

    pub(crate) fn open_universal(
        &mut self,
        provider: CommandSearchProvider,
        locale: &protocol_types::localization::LocaleId,
        cx: &mut Context<Self>,
    ) {
        self.universal = true;
        self.category = SearchCategory::All;
        self.selected_index = 0;
        self.open(provider, cx);
        self.locale.set_active(locale);
    }

    pub(super) fn t(&self, key: &str) -> String {
        self.locale
            .resolve(&protocol_types::localization::MessageId::new(key))
    }

    pub(super) fn select_category(&mut self, category: SearchCategory, cx: &mut Context<Self>) {
        self.category = category;
        self.selected_index = 0;
        self.refresh_matches();
        cx.notify();
    }

    pub(crate) fn open_path(&mut self, title: &str, suggested: &str, cx: &mut Context<Self>) {
        self.path_title = Some(title.to_owned());
        self.input_mode = Some(QuickInputMode::Path);
        self.query = suggested.to_owned();
        self.selected_range = 0..self.query.len();
        self.selection_reversed = false;
        self.marked_range = None;
        self.refresh_matches();
        cx.notify();
    }

    pub(crate) fn open_input(&mut self, title: &str, suggested: &str, cx: &mut Context<Self>) {
        self.path_title = Some(title.to_owned());
        self.input_mode = Some(QuickInputMode::Text);
        self.query = suggested.to_owned();
        self.selected_range = 0..self.query.len();
        self.selection_reversed = false;
        self.marked_range = None;
        self.refresh_matches();
        cx.notify();
    }

    pub(super) fn refresh_matches(&mut self) {
        self.matches =
            if self.path_title.is_some() || (self.universal && !self.category.available()) {
                Vec::new()
            } else {
                self.provider.search(&self.query)
            };
        self.selected_index = self
            .selected_index
            .min(self.matches.len().saturating_sub(1));
    }

    pub(super) fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    pub(super) fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        cx.notify();
    }

    pub(super) fn previous_boundary(&self, offset: usize) -> usize {
        self.query[..offset]
            .char_indices()
            .next_back()
            .map(|(index, _)| index)
            .unwrap_or(0)
    }

    pub(super) fn next_boundary(&self, offset: usize) -> usize {
        self.query[offset..]
            .char_indices()
            .nth(1)
            .map(|(index, _)| offset + index)
            .unwrap_or(self.query.len())
    }

    pub(super) fn offset_from_utf16(&self, target: usize) -> usize {
        byte_offset_from_utf16(&self.query, target)
    }

    pub(super) fn offset_to_utf16(&self, target: usize) -> usize {
        self.query[..target].encode_utf16().count()
    }

    pub(super) fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }

    pub(super) fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    pub(super) fn clamp_range(&self, range: Range<usize>) -> Range<usize> {
        clamp_query_range(&self.query, range)
    }

    pub(super) fn backspace(
        &mut self,
        _: &SearchBackspace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_range.is_empty() {
            let cursor = self.cursor_offset();
            self.selected_range = self.previous_boundary(cursor)..cursor;
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    pub(super) fn delete(&mut self, _: &SearchDelete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let cursor = self.cursor_offset();
            self.selected_range = cursor..self.next_boundary(cursor);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    pub(super) fn left(&mut self, _: &SearchLeft, _: &mut Window, cx: &mut Context<Self>) {
        let offset = if self.selected_range.is_empty() {
            self.previous_boundary(self.cursor_offset())
        } else {
            self.selected_range.start
        };
        self.move_to(offset, cx);
    }

    pub(super) fn right(&mut self, _: &SearchRight, _: &mut Window, cx: &mut Context<Self>) {
        let offset = if self.selected_range.is_empty() {
            self.next_boundary(self.cursor_offset())
        } else {
            self.selected_range.end
        };
        self.move_to(offset, cx);
    }

    pub(super) fn select_all(
        &mut self,
        _: &SearchSelectAll,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_range = 0..self.query.len();
        self.selection_reversed = false;
        cx.notify();
    }

    pub(super) fn home(&mut self, _: &SearchHome, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }

    pub(super) fn end(&mut self, _: &SearchEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.query.len(), cx);
    }

    pub(super) fn previous(&mut self, _: &SearchPrevious, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = previous_selection(self.selected_index, self.matches.len()) {
            self.selected_index = index;
            cx.notify();
        }
    }

    pub(super) fn next(&mut self, _: &SearchNext, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = next_selection(self.selected_index, self.matches.len()) {
            self.selected_index = index;
            cx.notify();
        }
    }

    pub(super) fn confirm(
        &mut self,
        _: &SearchConfirm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.input_mode {
            Some(QuickInputMode::Path) => {
                (self.on_event)(QuickSearchEvent::SubmitPath(self.query.clone()), window, cx);
                return;
            }
            Some(QuickInputMode::Text) => {
                (self.on_event)(QuickSearchEvent::SubmitText(self.query.clone()), window, cx);
                return;
            }
            None => {}
        }
        if let Some(command) = selected_command(&self.matches, self.selected_index) {
            (self.on_event)(QuickSearchEvent::Execute(command), window, cx);
        }
    }

    pub(super) fn dismiss(
        &mut self,
        _: &SearchDismiss,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        (self.on_event)(QuickSearchEvent::Dismiss, window, cx);
    }

    pub(super) fn execute_index(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(item) = self.matches.get(index) {
            (self.on_event)(QuickSearchEvent::Execute(item.command.clone()), window, cx);
        }
    }

    pub(super) fn mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        crate::gpui_compat::focus(window, &self.focus_handle, cx);
        let index = self.index_for_mouse_position(event.position);
        self.move_to(index, cx);
    }

    pub(super) fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        let (Some(bounds), Some(line)) = (&self.last_bounds, &self.last_layout) else {
            return self.query.len();
        };
        if position.x <= bounds.left() {
            return 0;
        }
        if position.x >= bounds.right() {
            return self.query.len();
        }
        line.closest_index_for_x(position.x - bounds.left())
    }
}
