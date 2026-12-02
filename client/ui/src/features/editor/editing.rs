use super::*;

impl Editor {
    /// 他の Session が編集権を持ち、入力を受け付けない状態か。
    pub(crate) fn is_read_only(&self) -> bool {
        self.owner.is_some() && !self.is_owner
    }

    /// 編集権を取得する。他の Session が所有中なら奪う。
    pub(crate) fn claim_lease(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.document_id.clone() else {
            return;
        };
        self.submit(
            false,
            move |client| {
                if !client.editor.select_document_for_operation(&id) {
                    return Err("編集対象の文書は閉じられています".into());
                }
                client
                    .editor
                    .claim_active()
                    .map_err(|error| error.to_string())
            },
            cx,
        );
    }

    pub(crate) fn release_lease(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.document_id.clone() else {
            return;
        };
        self.submit(
            false,
            move |client| {
                if !client.editor.select_document_for_operation(&id) {
                    return Err("編集対象の文書は閉じられています".into());
                }
                client
                    .editor
                    .release_active()
                    .map_err(|error| error.to_string())
            },
            cx,
        );
    }

    /// Optimistically replaces a range of character offsets and queues the shared-document edit.
    ///
    /// Returns false when disabled, without an active document, or for unchanged text.
    /// Invalid ranges propagate document errors; recovery or a missing edit epoch
    /// returns a conflict. Queue rejection restores the prior document and returns
    /// an I/O error. Later worker failures are reported through status and recovery.
    pub(super) fn edit(
        &mut self,
        range: Range<usize>,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Result<bool, DocumentError> {
        if !self.enabled {
            return Ok(false);
        }
        if self.is_read_only() {
            return Ok(false);
        }
        let Some(id) = self.document_id.clone() else {
            return Ok(false);
        };
        if self.recovery {
            return Err(DocumentError::conflict("入力の復旧が必要です"));
        }
        let epoch = self
            .edit_epoch
            .ok_or_else(|| DocumentError::conflict("文書を読み込み中です"))?;
        let previous = self.session.clone();
        let syntax_edit = range.clone();
        let first_line = previous.char_to_position(range.start)?.line as usize;
        let last_line = previous.char_to_position(range.end)?.line as usize;
        let revision = self.session.revision();
        let changed = self.session.replace_char_range(range.clone(), text)?;
        if !changed {
            return Ok(false);
        }
        let text = text.to_owned();
        let admitted = self.submit(
            true,
            move |client| {
                let editor = &mut client.editor;
                client.edit_chain.apply(epoch, || {
                    if !editor.select_document_for_operation(&id) {
                        return Err("編集対象の文書は閉じられています".into());
                    }
                    if editor.active_revision() != revision {
                        return Err(
                            "文書が変更されました。入力を新しい文書へ退避してください".into()
                        );
                    }
                    editor
                        .replace_range(range, &text)
                        .map(|_| ())
                        .map_err(|error| error.to_string())
                })
            },
            cx,
        );
        if !admitted {
            self.session = previous;
            return Err(DocumentError::io("Clientの処理待ちが上限に達しました"));
        }
        {
            let new_end = (last_line + 1)
                .saturating_add(self.session.len_lines())
                .saturating_sub(previous.len_lines());
            self.line_widths.replace(
                first_line..last_line + 1,
                &self.session,
                first_line..new_end,
            );
        }
        if self.syntax_lines.as_mut().is_some_and(|lines| {
            syntax::rebase(lines, &previous, &self.session, syntax_edit).is_none()
        }) {
            self.syntax_lines = None;
        }
        self.schedule_syntax(cx);
        Ok(changed)
    }

    pub(super) fn refresh_syntax(&mut self, cx: &mut Context<Self>) {
        self.syntax_lines = None;
        self.schedule_syntax(cx);
    }

    pub(super) fn schedule_syntax(&mut self, cx: &mut Context<Self>) {
        self.syntax_generation
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.start_syntax(cx);
    }

    pub(super) fn start_syntax(&mut self, cx: &mut Context<Self>) {
        use std::sync::atomic::Ordering;
        if self.syntax_busy {
            return;
        }
        let generation = self.syntax_generation.load(Ordering::Relaxed);
        let latest = self.syntax_generation.clone();
        let document = self.session.clone();
        let id = self.document_id.clone();
        let revision = document.revision();
        self.syntax_busy = true;
        let result = self.syntax_worker.submit(
            cx,
            move |cache| {
                let lines = cache.update(&document, generation, &latest);
                Ok(lines)
            },
            move |editor, result, cx| {
                editor.syntax_busy = false;
                if editor.syntax_generation.load(Ordering::Relaxed) != generation {
                    editor.start_syntax(cx);
                    return;
                }
                if editor.document_id == id && editor.session.revision() == revision {
                    if let Ok(lines) = result {
                        editor.syntax_lines = lines;
                    }
                    cx.notify();
                }
            },
        );
        if result.is_err() {
            self.syntax_busy = false;
        }
    }
}
