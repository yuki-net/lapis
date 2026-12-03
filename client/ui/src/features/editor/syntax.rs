use std::{
    ops::Range,
    path::Path,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicU64, Ordering},
    },
};

use protocol_types::document::Document;
use syntect::{
    easy::ScopeRangeIterator,
    parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet},
};

// 純Rustの正規表現実装。文法の展開・初期化は解析worker上で一度だけ行う。
static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);
const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_LINES: usize = 50_000;
const MAX_LINE_BYTES: usize = 16 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Span {
    pub(super) range: Range<usize>,
    pub(super) scopes: Vec<Scope>,
}

pub(super) type Lines = Vec<Arc<Vec<Span>>>;

/// 解析待ちの表示色を編集後のUTF-8範囲へ移す。解析状態そのものは変更しない。
/// 挿入文字は隣接スコープを仮に引き継ぎ、変更外の行は同じArcを保持する。
pub(super) fn rebase(
    lines: &mut Lines,
    before: &Document,
    after: &Document,
    edited: Range<usize>,
) -> Option<()> {
    if lines.len() != before.len_lines() {
        return None;
    }
    // CR / LFの結合・分離が前後の行境界にも影響する。
    let first = (before.char_to_position(edited.start).ok()?.line as usize).saturating_sub(1);
    let last =
        (before.char_to_position(edited.end).ok()?.line as usize + 1).min(before.len_lines() - 1);
    let start_char = before
        .position_to_char(protocol_types::document::Position::new(first as u32, 0))
        .ok()?;
    let base = before.char_to_byte(start_char).ok()?;
    let cut = before.char_to_byte(edited.start).ok()? - base
        ..before.char_to_byte(edited.end).ok()? - base;
    let inserted = after
        .len_bytes()
        .checked_sub(before.len_bytes() - cut.len())?;
    let mut old = Vec::new();
    let mut offset = 0;
    for (index, spans) in lines.iter().enumerate().take(last + 1).skip(first) {
        for span in spans.iter() {
            old.push(Span {
                range: offset + span.range.start..offset + span.range.end,
                scopes: span.scopes.clone(),
            });
        }
        offset += before.line(index)?.len();
    }
    let inherited = old
        .iter()
        .find(|s| s.range.start < cut.start && cut.start <= s.range.end)
        .or_else(|| old.first())
        .map(|s| s.scopes.clone())
        .unwrap_or_default();
    let mut rebased = Vec::new();
    for span in &old {
        push_span(
            &mut rebased,
            span.range.start..span.range.end.min(cut.start),
            &span.scopes,
        );
    }
    push_span(&mut rebased, cut.start..cut.start + inserted, &inherited);
    for span in &old {
        let start = span.range.start.max(cut.end);
        if start < span.range.end {
            push_span(
                &mut rebased,
                start - cut.end + cut.start + inserted
                    ..span.range.end - cut.end + cut.start + inserted,
                &span.scopes,
            );
        }
    }
    let new_end = (last + 1)
        .checked_add(after.len_lines())?
        .checked_sub(before.len_lines())?;
    let mut replacement = Vec::new();
    let mut byte = 0;
    let mut span_index = 0;
    for index in first..new_end {
        let raw = after.line(index)?;
        let end = byte + raw.len();
        let mut spans = Vec::new();
        while span_index < rebased.len() && rebased[span_index].range.start < end {
            let span = &rebased[span_index];
            let start = span.range.start.max(byte) - byte;
            let stop = span.range.end.min(end) - byte;
            if !raw.is_char_boundary(start) || !raw.is_char_boundary(stop) {
                return None;
            }
            push_span(&mut spans, start..stop, &span.scopes);
            if span.range.end > end {
                break;
            }
            span_index += 1;
        }
        if spans.iter().map(|s| s.range.len()).sum::<usize>() != raw.len() {
            return None;
        }
        replacement.push(Arc::new(spans));
        byte = end;
    }
    lines.splice(first..last + 1, replacement);
    Some(())
}

fn push_span(spans: &mut Vec<Span>, range: Range<usize>, scopes: &[Scope]) {
    if range.start >= range.end {
        return;
    }
    if let Some(last) = spans.last_mut()
        && last.range.end == range.start
        && last.scopes == scopes
    {
        last.range.end = range.end;
    } else {
        spans.push(Span {
            range,
            scopes: scopes.to_vec(),
        });
    }
}

struct ParsedLine {
    text: String,
    parser: ParseState,
    stack: ScopeStack,
    spans: Arc<Vec<Span>>,
}

#[derive(Default)]
pub(super) struct SyntaxCache {
    syntax: Option<String>,
    lines: Vec<ParsedLine>,
    pub(super) parsed: usize,
}

fn detect(path: Option<&Path>, first: &str) -> &'static SyntaxReference {
    path.and_then(|p| p.file_name())
        .and_then(|name| name.to_str())
        .and_then(|name| {
            SYNTAXES.find_syntax_by_extension(name).or_else(|| {
                Path::new(name)
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .and_then(|ext| SYNTAXES.find_syntax_by_extension(ext))
            })
        })
        .or_else(|| SYNTAXES.find_syntax_by_first_line(first))
        .unwrap_or_else(|| SYNTAXES.find_syntax_plain_text())
}

impl SyntaxCache {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    /// 変更行から再開し、同じ接尾部とparser/scope状態に収束したら残りを再利用する。
    /// 中断時は完成済みの行だけ残し、解析失敗時は単色へ戻す。
    pub(super) fn update(
        &mut self,
        document: &Document,
        generation: u64,
        latest: &AtomicU64,
    ) -> Option<Lines> {
        self.parsed = 0;
        if document.len_bytes() > MAX_BYTES || document.len_lines() > MAX_LINES {
            self.clear();
            return None;
        }
        let result = self.parse(document, generation, latest);
        if result.is_none() && latest.load(Ordering::Relaxed) == generation {
            self.clear();
        }
        result
    }

    fn parse(&mut self, document: &Document, generation: u64, latest: &AtomicU64) -> Option<Lines> {
        let syntax = detect(document.path(), &document.line(0).unwrap_or_default());
        if self.syntax.as_deref() != Some(&syntax.name) {
            self.clear();
            self.syntax = Some(syntax.name.clone());
        }
        let len = document.len_lines();
        let mut prefix = 0;
        while prefix < len.min(self.lines.len()) {
            if latest.load(Ordering::Relaxed) != generation {
                return None;
            }
            if document.line(prefix).as_deref() != Some(&self.lines[prefix].text) {
                break;
            }
            prefix += 1;
        }
        let mut suffix = 0;
        while suffix < (len - prefix).min(self.lines.len() - prefix) {
            if latest.load(Ordering::Relaxed) != generation {
                return None;
            }
            if document.line(len - suffix - 1).as_deref()
                != Some(&self.lines[self.lines.len() - suffix - 1].text)
            {
                break;
            }
            suffix += 1;
        }
        let mut parser = if prefix == 0 {
            ParseState::new(syntax)
        } else {
            self.lines[prefix - 1].parser.clone()
        };
        let mut stack = if prefix == 0 {
            ScopeStack::new()
        } else {
            self.lines[prefix - 1].stack.clone()
        };
        let old_len = self.lines.len();
        let mut tail = self.lines.split_off(prefix);
        for index in prefix..len {
            if latest.load(Ordering::Relaxed) != generation {
                return None;
            }
            let text = document.line(index)?;
            // 長行を飛ばしてparser状態を推測しない。文書全体を単色へ戻す。
            if text.len() > MAX_LINE_BYTES {
                return None;
            }
            let ops = parser.parse_line(&text, &SYNTAXES).ok()?;
            self.parsed += 1;
            let mut spans = Vec::new();
            for (range, op) in ScopeRangeIterator::new(&ops, &text) {
                stack.apply(op).ok()?;
                if !range.is_empty() {
                    if !text.is_char_boundary(range.start) || !text.is_char_boundary(range.end) {
                        return None;
                    }
                    spans.push(Span {
                        range,
                        scopes: stack.as_slice().to_vec(),
                    });
                }
            }
            self.lines.push(ParsedLine {
                text,
                parser: parser.clone(),
                stack: stack.clone(),
                spans: Arc::new(spans),
            });
            if index >= len - suffix {
                let old_index = old_len - (len - index) - prefix;
                if parser == tail[old_index].parser && stack == tail[old_index].stack {
                    self.lines.extend(tail.drain(old_index + 1..));
                    break;
                }
            }
        }
        Some(self.lines.iter().map(|line| line.spans.clone()).collect())
    }
}

#[cfg(test)]
mod tests;
