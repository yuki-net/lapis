use super::*;

impl Editor {
    pub(super) fn content_width(&self) -> f32 {
        (self.line_widths.max() + 80.0).max(600.0)
    }

    pub(crate) fn activate(&mut self, id: DocumentId, cx: &mut Context<Self>) {
        let submitted = self.submit(
            false,
            move |client| {
                client.editor.activate_document(&id);
                Ok(())
            },
            cx,
        );
        // 選択を受け付けたときだけ、共有の active の保留を捨てる。復旧待ちなどで
        // 受け付けられなかった場合は選択自体が起きないため、共有の active を
        // 残しておかないと、復旧後の snapshot でも反映されなくなる。
        if submitted {
            self.shared_active.explicit_selection();
        }
    }

    pub(crate) fn selected_text(&self) -> Option<String> {
        (!self.selected_range.is_empty())
            .then(|| self.session.slice_chars(self.selected_range.clone()).ok())
            .flatten()
    }

    pub(super) fn line_start_char(&self, line: usize) -> Result<usize, DocumentError> {
        self.session
            .position_to_char(protocol_types::document::Position {
                line: line as u32,
                utf16_column: 0,
            })
    }

    pub(crate) fn cursor_line_column(&self) -> (usize, usize) {
        self.session
            .char_to_position(self.cursor_offset())
            .map(|position| {
                (
                    position.line as usize + 1,
                    position.utf16_column as usize + 1,
                )
            })
            .unwrap_or((1, 1))
    }

    pub(crate) fn recover_draft(&mut self, cx: &mut Context<Self>) {
        let text = self.session.content_for_save();
        self.recovering = true;
        if !self.submit(
            false,
            move |client| {
                client
                    .editor
                    .recover_draft(&text)
                    .map_err(|error| error.to_string())?;
                client.edit_chain.restart();
                Ok(())
            },
            cx,
        ) {
            self.recovering = false;
            self.recovery = true;
        }
    }
    pub(crate) fn document(&self) -> &Document {
        &self.session
    }

    /// Returns a tab's ID, character selection, cursor offset, and logical-pixel scroll offsets.
    /// Uses live state for the active tab, cached state otherwise, or none if no selection is cached.
    pub(crate) fn tab_view(
        &self,
        id: &DocumentId,
    ) -> Option<(DocumentId, Range<usize>, usize, f32, f32)> {
        if self.document_id.as_ref() == Some(id) {
            return self.view_state();
        }
        let (range, reversed) = self.views.get(id)?;
        let offset = self.scroll_positions.get(id).copied().unwrap_or_default();
        Some((
            id.clone(),
            range.clone(),
            if *reversed { range.start } else { range.end },
            offset.x.into(),
            offset.y.into(),
        ))
    }

    /// Caches a transferred tab's character selection, cursor direction, and logical-pixel scroll offsets.
    /// The cached view takes effect when that tab is selected.
    pub(crate) fn seed_view(&mut self, view: (DocumentId, Range<usize>, usize, f32, f32)) {
        let (id, selection, cursor, x, y) = view;
        self.views
            .insert(id.clone(), (selection.clone(), cursor == selection.start));
        self.scroll_positions.insert(id, gpui::point(px(x), px(y)));
    }

    /// Selects an incoming document from the group snapshot, restoring its cached view state.
    pub(crate) fn select_transferred(
        &mut self,
        snapshot: &ClientSnapshot,
        id: DocumentId,
        cx: &mut Context<Self>,
    ) {
        // 転送されたタブの選択は明示的な選択として扱う。
        self.shared_active.explicit_selection();
        let mut snapshot = self.local_snapshot(snapshot);
        snapshot.active = Some(id);
        self.accept_snapshot(&snapshot, false, cx);
        cx.notify();
    }
    pub(crate) fn has_pending(&self) -> bool {
        self.in_flight > 0 || self.recovery
    }
    /// Reports outstanding worker requests, excluding draft recovery without a request.
    pub(crate) fn has_in_flight(&self) -> bool {
        self.in_flight > 0
    }
    pub(crate) fn needs_recovery(&self) -> bool {
        self.recovery
    }
    pub(crate) fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.enabled = enabled;
        cx.notify();
    }
    pub(crate) fn view_state(&self) -> Option<(DocumentId, Range<usize>, usize, f32, f32)> {
        let offset = self.editor_scroll.handle().offset();
        self.document_id.clone().map(|id| {
            (
                id,
                self.selected_range.clone(),
                self.cursor_offset(),
                f32::from(offset.x),
                f32::from(offset.y),
            )
        })
    }
    pub(crate) fn document_id(&self) -> Option<DocumentId> {
        self.document_id.clone()
    }
}
