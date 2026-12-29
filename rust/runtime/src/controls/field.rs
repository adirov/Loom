use super::characters::{Characters, Clusters};
use std::{borrow::Cow, collections::VecDeque, ops::Range, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKind {
    Typing,
    Deleting,
    Other,
}

impl EditKind {
    pub fn continues(self, prior: Self, end: usize, range: Range<usize>) -> bool {
        self == prior
            && match self {
                Self::Typing => range == (end..end),
                Self::Deleting => range.start == end || range.end == end,
                Self::Other => false,
            }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Snapshot {
    text: Arc<str>,
    anchor: usize,
    caret: usize,
}

impl Snapshot {
    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Grapheme {
    pub bytes: usize,
    pub letter: bool,
    pub number: bool,
    pub decimal: Option<u8>,
    pub newline: bool,
    pub whitespace: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldError {
    CharacterBoundaries,
    InvalidRange,
}

fn count(chars: &impl Characters, text: &str) -> Result<usize, FieldError> {
    Ok(Clusters::new(chars, text)?.count())
}

pub(super) fn position(text: &str, offset: usize) -> (usize, usize) {
    if text.is_ascii() {
        let at = offset.min(text.len());
        return (at, at);
    }
    let mut unit = 0;
    for (byte, ch) in text.char_indices() {
        if unit + ch.len_utf16() > offset {
            return (byte, unit);
        }
        unit += ch.len_utf16();
    }
    (text.len(), unit)
}

pub fn clean(raw: &str, multiline: bool) -> Cow<'_, str> {
    if !raw.chars().any(
        |c| matches!(c, '\0'..='\u{8}'|'\n'..='\u{1f}'|'\u{7f}'|'\u{85}'|'\u{2028}'|'\u{2029}'),
    ) {
        return Cow::Borrowed(raw);
    }
    let mut result = String::with_capacity(raw.len());
    let mut returned = false;
    for c in raw.chars() {
        let line = super::field_label::LINE_BREAKS.contains(&c) && !(c == '\n' && returned);
        returned = c == '\r';
        if line {
            if multiline {
                result.push('\n');
            }
        } else if c == '\t' || c >= ' ' && c != '\u{7f}' {
            result.push(c);
        }
    }
    Cow::Owned(result)
}

#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct TextEdit {
    state: Snapshot,
    pub multiline: bool,
    pub upstream: bool,
    pub limit: usize,
    pub allow: String,
    source: Option<Range<usize>>,
    marked: Option<Range<usize>>,
    origin: Option<Snapshot>,
    group: Option<Snapshot>,
    run: Option<(EditKind, usize)>,
    undo: VecDeque<Snapshot>,
    future: Vec<Snapshot>,
}

impl TextEdit {
    pub const UNDO_LIMIT: usize = 200;

    pub fn new(text: &str, limit: usize, multiline: bool) -> Self {
        let end = text.encode_utf16().count();
        Self {
            state: Snapshot {
                text: text.into(),
                anchor: end,
                caret: end,
            },
            multiline,
            upstream: false,
            limit,
            allow: String::new(),
            source: None,
            marked: None,
            origin: None,
            group: None,
            run: None,
            undo: VecDeque::new(),
            future: Vec::new(),
        }
    }

    pub fn is_deleting(&self) -> bool {
        self.run.is_some_and(|(kind, _)| kind == EditKind::Deleting)
    }

    pub(crate) fn for_display(&self) -> Self {
        Self {
            state: self.state.clone(),
            marked: self.marked.clone(),
            origin: self.origin.clone(),
            upstream: self.upstream,
            ..Self::new("", 0, self.multiline)
        }
    }

    pub(crate) fn masked(&self) -> crate::values::Result<Self> {
        let hide = |state: &Snapshot, marked: Option<&Range<usize>>| {
            let mut end = 0;
            let ends: Vec<_> = loom_strings::characters(&state.text)
                .map(|character| {
                    end += character.encode_utf16().count();
                    end
                })
                .collect();
            let dot = |unit| ends.partition_point(|&end| end <= unit);
            let hidden = Snapshot {
                text: super::field_label::dots(ends.len())?.into(),
                anchor: dot(state.anchor),
                caret: dot(state.caret),
            };
            Ok::<_, crate::values::Error>((hidden, marked.map(|range| dot(range.start)..dot(range.end))))
        };
        let (state, marked) = hide(&self.state, self.marked.as_ref())?;
        let origin = self.origin.as_ref().map(|state| hide(state, None)).transpose()?;
        Ok(Self {
            state,
            marked,
            origin: origin.map(|(state, _)| state),
            ..Self::new("", 0, self.multiline)
        })
    }

    pub(crate) fn unmasked_selection(&self, text: &str) -> (usize, usize) {
        let unit = |dots| loom_strings::characters(text).take(dots).map(|character| character.encode_utf16().count()).sum();
        (unit(self.anchor()), unit(self.caret()))
    }

    pub(crate) fn unmasked(&self, text: &str) -> Self {
        let mut edit = Self::new(text, 0, self.multiline);
        let (anchor, caret) = self.unmasked_selection(text);
        edit.select(anchor, caret);
        edit
    }

    pub(crate) fn stands_as(&self, other: &Self) -> bool {
        self.state == other.state
    }
    pub fn text(&self) -> &str {
        &self.state.text
    }
    pub fn anchor(&self) -> usize {
        self.state.anchor
    }
    pub fn caret(&self) -> usize {
        self.state.caret
    }
    pub fn selection(&self) -> Range<usize> {
        self.state.selection()
    }
    pub fn marked(&self) -> Option<Range<usize>> {
        self.marked.clone()
    }
    pub(super) fn preedit_replaces_selection(&self) -> bool {
        self.origin.as_ref().is_some_and(|old| old.anchor != old.caret && self.source == Some(old.selection()))
    }
    pub fn committed_text(&self) -> &str {
        self.origin.as_ref().map_or(self.text(), |s| &s.text)
    }
    pub fn byte(&self, unit: usize) -> usize {
        position(self.text(), unit).0
    }
    pub fn snapped(&self, unit: usize) -> usize {
        position(self.text(), unit).1
    }
    fn bytes(&self, units: Range<usize>) -> Range<usize> {
        let start = self.byte(units.start);
        start..self.byte(units.end).max(start)
    }

    pub fn selected(&self) -> &str {
        &self.text()[self.bytes(self.selection())]
    }

    pub fn select(&mut self, anchor: usize, caret: usize) {
        self.run = None;
        self.state.anchor = self.snapped(anchor);
        self.state.caret = self.snapped(caret);
    }

    pub fn reset(&mut self, text: &str) {
        if self.text() == text {
            return;
        }
        self.state.text = Arc::from(text);
        self.select(self.anchor(), self.caret());
        self.marked = None;
        self.origin = None;
        self.source = None;
        self.undo.clear();
        self.future.clear();
        if self.group.is_some() {
            self.group = Some(self.state.clone());
        }
    }

    pub fn begin_group(&mut self) {
        self.group = Some(self.origin.as_ref().unwrap_or(&self.state).clone());
    }

    fn pending(&self) -> Option<&Snapshot> {
        self.group
            .as_ref()
            .filter(|s| s.text.as_ref() != self.committed_text())
    }

    pub fn end_group(&mut self) {
        if let Some(old) = self.pending().cloned() {
            self.commit(old);
        }
        self.group = None;
    }

    fn append_undo(&mut self, old: Snapshot) {
        if self.undo.len() == Self::UNDO_LIMIT {
            self.undo.pop_front();
        }
        self.undo.push_back(old);
    }

    fn commit(&mut self, old: Snapshot) {
        self.run = None;
        self.future.clear();
        self.append_undo(old);
    }

    fn record(&mut self, old: Snapshot, kind: EditKind, range: Range<usize>) {
        if self.group.is_some() || self.state.text == old.text {
            return;
        }
        let continues = self.run.is_some_and(|(prior, end)| kind.continues(prior, end, range));
        if !continues {
            self.commit(old);
        }
        self.run = (kind != EditKind::Other).then_some((kind, self.caret()));
    }

    fn finish(&mut self) {
        self.marked = None;
        self.source = None;
        if let Some(old) = self.origin.take() {
            self.record(old, EditKind::Other, 0..0);
        }
    }

    fn splice(&mut self, range: Range<usize>, insert: &str) {
        let range = self.bytes(range);
        if self.text()[range.clone()] == *insert {
            return;
        }
        let mut text = String::with_capacity(self.text().len() - range.len() + insert.len());
        text.push_str(&self.text()[..range.start]);
        text.push_str(insert);
        text.push_str(&self.text()[range.end..]);
        self.state.text = Arc::from(text);
    }

    fn fitted<'a>(
        &self,
        chars: &impl Characters,
        insert: &'a str,
        range: Range<usize>,
    ) -> Result<&'a str, FieldError> {
        if self.limit == 0 || insert.is_empty() {
            return Ok(insert);
        }
        let range = self.bytes(range);
        let head = &self.text()[..range.start];
        let tail = &self.text()[range.end..];
        if self.text().is_ascii()
            && insert.is_ascii()
            && !self.text().contains('\r')
            && !insert.contains('\r')
        {
            let remaining = self.limit.saturating_sub(head.len() + tail.len());
            return Ok(&insert[..remaining.min(insert.len())]);
        }
        if head.encode_utf16().count() + tail.encode_utf16().count() + insert.encode_utf16().count()
            <= self.limit
        {
            return Ok(insert);
        }
        let kept = count(chars, &[head, tail].concat())?;
        let available = self.limit.saturating_sub(kept);
        let allowance = 2 * usize::from(!head.is_empty()) + 2 * usize::from(!tail.is_empty());
        let mut ends = Vec::new();
        let mut end = 0;
        let take = if available >= insert.len() {
            usize::MAX
        } else {
            available.saturating_add(allowance)
        };
        for (cluster, _) in Clusters::new(chars, insert)?.take(take) {
            end += cluster.len();
            ends.push(end);
        }
        let mut joined = String::with_capacity(head.len() + end + tail.len());
        while let Some(end) = ends.pop() {
            joined.clear();
            joined.push_str(head);
            joined.push_str(&insert[..end]);
            joined.push_str(tail);
            if count(chars, &joined)? <= self.limit {
                return Ok(&insert[..end]);
            }
        }
        Ok("")
    }

    pub fn replace(
        &mut self,
        chars: &impl Characters,
        raw: &str,
        kind: EditKind,
    ) -> Result<bool, FieldError> {
        self.replace_range(chars, None, raw, kind)
    }

    fn snap_range(&self, range: Range<usize>) -> Range<usize> {
        let start = self.snapped(range.start);
        start..self.snapped(range.end).max(start)
    }

    pub fn replace_range(
        &mut self,
        chars: &impl Characters,
        range: Option<Range<usize>>,
        raw: &str,
        kind: EditKind,
    ) -> Result<bool, FieldError> {
        let cleaned = clean(raw, self.multiline);
        if !raw.is_empty() && cleaned.is_empty() {
            return Ok(false);
        }
        let mut target = range
            .clone()
            .map(|r| self.snap_range(r))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection());
        let Some(insert) = super::filter::admitted(chars, &self.allow, &cleaned)? else {
            if (range.is_none() || self.marked.as_ref() == Some(&target))
                && let Some(origin) = self.origin.take()
            {
                self.restore(origin);
            }
            return Ok(false);
        };
        if let Some(mark) = self.marked.clone()
            && range
                .as_ref()
                .is_some_and(|r| !r.is_empty() || !insert.is_empty())
            && (target.end <= mark.start || target.start >= mark.end)
        {
            let made = self.fitted(chars, &insert, target.clone())?;
            if !target.is_empty() || !made.is_empty() {
                self.source = None;
            }
            let units = made.encode_utf16().count();
            self.splice(target.clone(), made);
            let moved = |i: usize| {
                if i >= target.end {
                    i - target.len() + units
                } else {
                    i.min(target.start)
                }
            };
            if target.end <= mark.start {
                self.marked = Some(moved(mark.start)..moved(mark.end));
            }
            self.state.anchor = self.snapped(moved(self.anchor()));
            self.state.caret = self.snapped(moved(self.caret()));
            return Ok(true);
        }
        if self.marked.as_ref().is_some_and(|mark| mark != &target) {
            let mut copy = self.clone();
            target = copy.unmark_moving(chars, target)?;
            let result = copy.replace_range(chars, Some(target), raw, kind)?;
            *self = copy;
            return Ok(result);
        }
        let made = self.fitted(chars, &insert, target.clone())?;
        if self.marked.is_none() && made.is_empty() && !insert.is_empty() {
            return Ok(true);
        }
        let old = self.state.clone();
        let far = made.is_empty() && range.is_some() && !target.contains(&self.caret());
        let shifted = if self.caret() >= target.end {
            self.caret() - target.len()
        } else {
            self.caret()
        };
        self.splice(target.clone(), made);
        self.state.caret = self.snapped(if far {
            shifted
        } else {
            target.start + made.encode_utf16().count()
        });
        self.state.anchor = self.caret();
        let range = target;
        if self.marked.is_some() {
            self.finish();
        } else {
            self.record(old, kind, range);
        }
        Ok(true)
    }

    pub fn mark(&mut self, raw: &str, selected: Option<Range<usize>>) {
        self.mark_range(None, raw, selected);
    }

    pub fn mark_range(
        &mut self,
        range: Option<Range<usize>>,
        raw: &str,
        selected: Option<Range<usize>>,
    ) {
        let insert = clean(raw, self.multiline);
        if insert.is_empty() && (!raw.is_empty() || self.marked.is_none()) {
            return;
        }
        let target = range
            .map(|r| self.snap_range(r))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection());
        if self.origin.is_none() {
            self.source = Some(target.clone());
        } else if self.marked.as_ref() != Some(&target) {
            self.source = None;
        }
        self.origin.get_or_insert_with(|| self.state.clone());
        let start = target.start;
        self.splice(target, &insert);
        let end = start + insert.encode_utf16().count();
        self.marked = Some(start..end);
        if let Some(relative) = selected {
            self.state.anchor = self
                .snapped(start.saturating_add(relative.start).min(end))
                .max(start);
            self.state.caret = self
                .snapped(start.saturating_add(relative.end).min(end))
                .max(self.anchor());
        } else {
            self.state.anchor = end;
            self.state.caret = end;
        }
        if insert.is_empty() {
            self.finish();
        }
    }

    pub fn unmark(&mut self, chars: &impl Characters) -> Result<(), FieldError> {
        self.unmark_moving(chars, self.selection()).map(|_| ())
    }

    fn settle(
        &mut self,
        chars: &impl Characters,
        range: Range<usize>,
        composing: bool,
    ) -> Result<Option<Range<usize>>, FieldError> {
        let Some((draft, origin)) = self.marked.clone().zip(self.origin.clone()) else {
            return Ok(Some(range));
        };
        if self.limit == 0 && self.allow.is_empty() {
            return Ok(Some(range));
        }
        let raw = &self.text()[self.bytes(draft.clone())];
        let pattern = if origin.text != self.state.text {
            self.allow.as_str()
        } else {
            ""
        };
        let Some(admitted) = super::filter::admitted(chars, pattern, raw)? else {
            let restored = if composing {
                self.restored_region(chars, &range, &draft, &origin.text)?
            } else {
                None
            };
            self.restore(origin);
            return Ok(restored);
        };
        let made = self.fitted(chars, &admitted, draft.clone())?;
        let size = made.encode_utf16().count();
        if size == draft.len() && (pattern.is_empty() || raw == made) {
            return Ok(Some(range));
        }
        let moved = |i: usize| -> Result<usize, FieldError> {
            if i <= draft.start {
                return Ok(i);
            }
            if i >= draft.end {
                return Ok(i - draft.len() + size);
            }
            let units = i - draft.start;
            if raw.encode_utf16().count() == admitted.encode_utf16().count() {
                return Ok(draft.start + units.min(size));
            }
            let prefix =
                String::from_utf16_lossy(&raw.encode_utf16().take(units).collect::<Vec<_>>());
            let n = count(chars, &prefix)?;
            Ok(draft.start
                + Clusters::new(chars, made)?
                    .take(n)
                    .map(|(s, _)| s.encode_utf16().count())
                    .sum::<usize>())
        };
        let (anchor, caret) = (moved(self.anchor())?, moved(self.caret())?);
        let range = moved(range.start)?..moved(range.end)?;
        let made = made.to_owned();
        self.splice(draft, &made);
        self.state.anchor = anchor;
        self.state.caret = caret;
        Ok(Some(range))
    }

    fn restored_region(
        &self,
        chars: &impl Characters,
        range: &Range<usize>,
        draft: &Range<usize>,
        previous: &str,
    ) -> Result<Option<Range<usize>>, FieldError> {
        let Some(source) = self.source.as_ref().filter(|s| s.start == draft.start) else {
            return Ok(None);
        };
        if range.start < draft.end && range.end > draft.start {
            return Ok(None);
        }
        let adjust = |i: usize| {
            if range.end <= draft.start {
                Some(i)
            } else {
                i.checked_sub(draft.len())?.checked_add(source.len())
            }
        };
        let Some((start, end)) = adjust(range.start).zip(adjust(range.end)) else {
            return Ok(None);
        };
        let (mut a, mut b, mut unit) = (start == 0, end == 0, 0);
        for (s, _) in Clusters::new(chars, previous)? {
            unit += s.encode_utf16().count();
            a |= unit == start;
            b |= unit == end;
        }
        Ok((a && b).then_some(start..end))
    }

    fn unmark_moving(
        &mut self,
        chars: &impl Characters,
        range: Range<usize>,
    ) -> Result<Range<usize>, FieldError> {
        if self.marked.is_none() {
            return Ok(range);
        }
        let next = self.settle(chars, range, false)?;
        self.finish();
        Ok(next.unwrap_or_else(|| self.selection()))
    }

    pub fn compose(
        &mut self,
        chars: &impl Characters,
        range: Range<usize>,
    ) -> Result<(), FieldError> {
        let next = self.snap_range(range);
        if next.is_empty() {
            return self.unmark(chars);
        }
        let keeps = self
            .marked
            .as_ref()
            .is_none_or(|m| next.start <= m.start && next.end >= m.end);
        let range = if keeps {
            next
        } else if let Some(r) = self.settle(chars, next, true)? {
            r
        } else {
            return Ok(());
        };
        if self.origin.is_none() {
            self.origin = Some(self.state.clone());
            self.source = Some(range.clone());
        } else if let Some((draft, source)) = self
            .marked
            .as_ref()
            .zip(self.source.as_ref())
            .filter(|_| keeps)
        {
            self.source = source
                .start
                .checked_sub(draft.start - range.start)
                .zip(source.end.checked_add(range.end - draft.end))
                .map(|(a, b)| a..b);
        } else {
            self.source = None;
        }
        self.marked = Some(range);
        if self.marked.as_ref().is_some_and(|m| m.is_empty()) {
            self.finish();
        }
        Ok(())
    }

    pub fn delete(&mut self, ranges: &[Range<usize>]) {
        let mut sorted: Vec<_> = ranges
            .iter()
            .cloned()
            .map(|r| self.snap_range(r))
            .filter(|r| !r.is_empty())
            .collect();
        sorted.sort_unstable_by_key(|r| r.start);
        let mut merged: Vec<Range<usize>> = Vec::with_capacity(sorted.len());
        for r in sorted {
            if let Some(last) = merged.last_mut().filter(|l| r.start <= l.end) {
                last.end = last.end.max(r.end);
            } else {
                merged.push(r);
            }
        }
        let old = self.state.clone();
        if self
            .marked
            .as_ref()
            .is_some_and(|m| merged.iter().any(|r| r.start < m.start || r.end > m.end))
        {
            self.source = None;
        }
        for r in merged.into_iter().rev() {
            self.splice(r.clone(), "");
            let moved = |i: usize| {
                if i >= r.end {
                    i - r.len()
                } else {
                    i.min(r.start)
                }
            };
            self.state.anchor = self.snapped(moved(self.anchor()));
            self.state.caret = self.snapped(moved(self.caret()));
            self.marked = self.marked.take().map(|m| moved(m.start)..moved(m.end));
        }
        if self.origin.is_none() {
            self.record(old, EditKind::Other, 0..0);
        } else if self.marked.as_ref().is_none_or(|m| m.is_empty()) {
            self.finish();
        }
    }

    pub fn drop_text(
        &mut self,
        chars: &impl Characters,
        text: &str,
        offset: usize,
        source: Option<Range<usize>>,
    ) -> Result<bool, FieldError> {
        if self.marked.is_some() {
            return Ok(false);
        }
        let mut copy = self.clone();
        let mut place = self.grapheme_boundary(chars, self.snapped(offset), false)?;
        if self.group.is_none() {
            copy.begin_group();
        }
        if let Some(source) = source.clone().map(|s| self.snap_range(s)) {
            copy.replace_range(chars, Some(source.clone()), "", EditKind::Other)?;
            if place >= source.end {
                place -= source.len();
            }
        }
        let rest = copy.length();
        let pasted = copy.paste_text(chars, text)?;
        copy.replace_range(chars, Some(place..place), &pasted, EditKind::Other)?;
        let Some(added) = copy.length().checked_sub(rest).filter(|n| *n > 0) else {
            return Ok(false);
        };
        if source.is_some() && copy.length() != self.length() {
            return Ok(false);
        }
        copy.select(place, place + added);
        if self.group.is_none() {
            copy.end_group();
        }
        *self = copy;
        Ok(true)
    }

    pub fn cancel(&mut self) {
        if self.marked.is_some() {
            self.mark("", None);
        }
    }
    pub fn revertible(&self) -> bool {
        self.origin.is_some() || !self.undo.is_empty() || self.pending().is_some()
    }
    pub fn utf16_for_byte(&self, byte: usize) -> usize {
        let text = self.text();
        let mut byte = byte.min(text.len());
        while !text.is_char_boundary(byte) {
            byte -= 1;
        }
        text[..byte].encode_utf16().count()
    }
    pub fn utf16_for_character(
        &self,
        rules: &impl Characters,
        index: usize,
    ) -> Result<usize, FieldError> {
        Ok(Clusters::new(rules, self.text())?
            .take(index)
            .map(|(s, _)| s.encode_utf16().count())
            .sum())
    }
    pub fn character_for_utf16(
        &self,
        rules: &impl Characters,
        unit: usize,
        round_up: bool,
    ) -> Result<usize, FieldError> {
        let mut offset = 0;
        let mut index = 0;
        for (s, _) in Clusters::new(rules, self.text())? {
            if offset == unit {
                break;
            }
            offset += s.encode_utf16().count();
            if offset > unit {
                return Ok(index + usize::from(round_up));
            }
            index += 1;
        }
        Ok(index)
    }
    pub fn undo_depth(&self) -> usize {
        (self.undo.len() + usize::from(self.pending().is_some())).min(Self::UNDO_LIMIT)
    }
    pub fn can_redo(&self) -> bool {
        self.origin.is_none() && !self.future.is_empty() && self.pending().is_none()
    }

    fn restore(&mut self, snapshot: Snapshot) {
        self.state = snapshot;
        self.run = None;
        self.marked = None;
        self.origin = None;
        self.source = None;
    }

    pub fn undo(&mut self) {
        if let Some(original) = self.origin.take() {
            self.restore(original);
            return;
        }
        let old = if let Some(pending) = self.pending().cloned() {
            self.future.clear();
            if self.undo.len() == Self::UNDO_LIMIT {
                self.undo.pop_front();
            }
            pending
        } else if let Some(old) = self.undo.pop_back() {
            old
        } else {
            return;
        };
        self.future.push(self.state.clone());
        self.restore(old);
        if self.group.is_some() {
            self.group = Some(self.state.clone());
        }
    }

    pub fn redo(&mut self) {
        if !self.can_redo() {
            return;
        }
        if let Some(next) = self.future.pop() {
            self.append_undo(self.state.clone());
            self.restore(next);
            if self.group.is_some() {
                self.group = Some(self.state.clone());
            }
        }
    }
}

impl TextEdit {
    pub fn length(&self) -> usize {
        self.text().encode_utf16().count()
    }

    pub fn grapheme_boundary(
        &self,
        rules: &impl Characters,
        offset: usize,
        up: bool,
    ) -> Result<usize, FieldError> {
        if self.text().is_ascii() {
            let bytes = self.text().as_bytes();
            if offset > 0
                && offset < bytes.len()
                && bytes[offset - 1] == b'\r'
                && bytes[offset] == b'\n'
            {
                return Ok(if up { offset + 1 } else { offset - 1 });
            }
            return Ok(offset.min(bytes.len()));
        }
        let mut at = 0;
        for (g, _) in Clusters::new(rules, self.text())? {
            if offset == at {
                return Ok(at);
            }
            let end = at + g.encode_utf16().count();
            if offset < end {
                return Ok(if up { end } else { at });
            }
            at = end;
        }
        Ok(at)
    }

    pub fn before(&self, rules: &impl Characters, offset: usize) -> Result<usize, FieldError> {
        let offset = self.snapped(offset);
        let start = self.grapheme_boundary(rules, offset, false)?;
        if start < offset {
            Ok(start)
        } else {
            self.grapheme_boundary(rules, offset.saturating_sub(1), false)
        }
    }

    pub fn erased_before(
        &self,
        rules: &impl Characters,
        offset: usize,
    ) -> Result<usize, FieldError> {
        let end = self.snapped(offset);
        let start = self.before(rules, end)?;
        let units = &self.text()[self.bytes(start..end)];
        let mut kept = 0;
        for (i, u) in units.encode_utf16().enumerate() {
            if (0x530..0x1950).contains(&u) && !(0x1100..0x1200).contains(&u) || u == 0x200c {
                kept = i;
            }
        }
        Ok(start + kept)
    }

    pub fn after(&self, rules: &impl Characters, offset: usize) -> Result<usize, FieldError> {
        self.grapheme_boundary(rules, self.snapped(offset).saturating_add(1), true)
    }

    pub fn paste_text(&self, rules: &impl Characters, text: &str) -> Result<String, FieldError> {
        if self.multiline {
            return Ok(text.to_owned());
        }
        let mut joined = String::new();
        let mut between = false;
        let mut found = false;
        for (cluster, g) in Clusters::new(rules, text)? {
            if g.newline {
                found = true;
                between = true;
            } else {
                if between && !joined.is_empty() {
                    joined.push(' ');
                }
                between = false;
                joined.push_str(cluster);
            }
        }
        Ok(if found && !joined.is_empty() {
            joined
        } else {
            text.to_owned()
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EditResult {
    pub text_changed: bool,
    pub selection_changed: bool,
    pub marked_changed: bool,
    pub committed: bool,
    pub rejected: bool,
}

impl EditResult {
    pub fn changed(self) -> bool {
        self.text_changed || self.selection_changed || self.marked_changed || self.committed
    }
}

pub enum FieldInput<'a> {
    BeginBatch,
    EndBatch,
    Reset(&'a str),
    Select {
        start: i64,
        end: i64,
    },
    Compose {
        text: &'a str,
        cursor: i64,
    },
    Commit {
        text: &'a str,
        cursor: i64,
    },
    ComposeRegion {
        start: i64,
        end: i64,
    },
    Replace {
        start: i64,
        end: i64,
        text: &'a str,
        cursor: i64,
    },
    DeleteSurrounding {
        before: i64,
        after: i64,
        keeping_composition: bool,
    },
    DeleteCodePoints {
        before: i64,
        after: i64,
    },
    FinishComposition,
    EndSession,
    Undo,
    Redo,
}

pub struct Surrounding<'a> {
    pub text: &'a str,
    pub selection: Range<usize>,
    pub offset: usize,
}

fn reach_points(
    rules: &impl Characters,
    text: &str,
    points: usize,
    backward: bool,
) -> Result<usize, FieldError> {
    if points == 0 || text.is_empty() {
        return Ok(0);
    }
    let mut remaining = if backward {
        text.chars().count().saturating_sub(points)
    } else {
        points
    };
    let mut units = 0;
    for (cluster, _) in Clusters::new(rules, text)? {
        let size = cluster.chars().count();
        if backward && size > remaining || !backward && remaining == 0 {
            break;
        }
        units += cluster.encode_utf16().count();
        remaining = remaining.saturating_sub(size);
    }
    Ok(if backward {
        text.encode_utf16().count() - units
    } else {
        units
    })
}

#[derive(Clone)]
#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
pub struct FieldEditor {
    pub edit: TextEdit,
    pub session: u64,
    pub commit_count: u64,
    menu: Option<Snapshot>,
    batch_depth: usize,
    batch_committed: bool,
}

impl FieldEditor {
    pub fn new(text: &str, multiline: bool, limit: usize, session: u64) -> Self {
        Self {
            edit: TextEdit::new(text, limit, multiline),
            session,
            commit_count: 0,
            menu: None,
            batch_depth: 0,
            batch_committed: false,
        }
    }

    pub fn open_menu(&mut self) {
        self.menu = Some(self.edit.state.clone());
    }

    pub fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    pub fn close_menu(&mut self) {
        self.menu = None;
    }

    pub(super) fn copy_from_menu(&mut self, exports: bool) -> Option<String> {
        let snapshot = self.menu.take()?;
        let range = snapshot.selection();
        if !exports || range.is_empty() {
            return None;
        }
        let start = position(&snapshot.text, range.start).0;
        let end = position(&snapshot.text, range.end).0;
        Some(snapshot.text[start..end].to_owned())
    }

    pub fn begin_session(&mut self, rules: &impl Characters, id: u64) -> Result<(), FieldError> {
        self.edit.unmark(rules)?;
        self.edit.end_group();
        self.menu = None;
        self.session = id;
        self.batch_depth = 0;
        self.batch_committed = false;
        Ok(())
    }

    fn span(
        &self,
        rules: &impl Characters,
        start: i64,
        end: i64,
    ) -> Result<Range<usize>, FieldError> {
        let low = self
            .edit
            .grapheme_boundary(rules, start.min(end).max(0) as usize, false)?;
        let high = if start == end {
            low
        } else {
            self.edit
                .grapheme_boundary(rules, start.max(end).max(0) as usize, true)?
                .max(low)
        };
        Ok(low..high)
    }

    pub fn surrounding<'a>(
        &'a self,
        rules: &impl Characters,
        before: usize,
        after: usize,
    ) -> Result<Surrounding<'a>, FieldError> {
        let selected = self.edit.selection();
        let left = if before == 0 {
            selected.start
        } else {
            self.edit
                .grapheme_boundary(rules, selected.start.saturating_sub(before), true)?
                .min(selected.start)
        };
        let right = if after == 0 {
            selected.end
        } else {
            self.edit
                .grapheme_boundary(rules, selected.end.saturating_add(after), false)?
                .max(selected.end)
        };
        Ok(Surrounding {
            text: &self.edit.text()[self.edit.byte(left)..self.edit.byte(right)],
            selection: selected.start - left..selected.end - left,
            offset: left,
        })
    }
    fn record_commit(&mut self) -> bool {
        if self.batch_depth > 0 {
            self.batch_committed = true;
            false
        } else {
            self.batch_committed = false;
            self.commit_count = self.commit_count.saturating_add(1);
            true
        }
    }

    pub fn event(
        &mut self,
        rules: &impl Characters,
        session: Option<u64>,
        event: FieldInput<'_>,
    ) -> Result<EditResult, FieldError> {
        if session.is_some_and(|id| id == 0 || id != self.session) {
            return Ok(EditResult {
                rejected: true,
                ..Default::default()
            });
        }
        let old = self.edit.state.clone();
        let marked = self.edit.marked();
        let keep_menu = self.menu.is_some()
            && match &event {
                FieldInput::BeginBatch
                | FieldInput::EndBatch
                | FieldInput::FinishComposition
                | FieldInput::ComposeRegion { .. } => true,
                FieldInput::Compose { text, .. } => {
                    let target = marked.clone().unwrap_or_else(|| self.edit.selection());
                    loom_strings::equal(&self.edit.text()[self.edit.bytes(target)], text)
                }
                _ => false,
            };
        let mut committed = false;
        match event {
            FieldInput::BeginBatch => {
                if self.batch_depth == 0 {
                    self.edit.begin_group();
                }
                self.batch_depth = self.batch_depth.saturating_add(1);
            }
            FieldInput::EndBatch if self.batch_depth > 0 => {
                self.batch_depth -= 1;
                if self.batch_depth == 0 {
                    self.edit.end_group();
                    if self.batch_committed && marked.is_none() {
                        committed = self.record_commit();
                    }
                }
            }
            FieldInput::EndBatch => (),
            FieldInput::Reset(text) => {
                self.edit.reset(text);
                if old.text != self.edit.state.text {
                    self.batch_committed = false;
                }
            }
            FieldInput::Select { start, end } => {
                let range = self.span(rules, start, end)?;
                if start > end {
                    self.edit.select(range.end, range.start);
                } else {
                    self.edit.select(range.start, range.end);
                }
            }
            FieldInput::EndSession => {
                let commit = marked.is_some() || self.batch_committed;
                self.begin_session(rules, 0)?;
                if commit {
                    committed = self.record_commit();
                }
            }
            FieldInput::ComposeRegion { start, end } => {
                let range = self.span(rules, start, end)?;
                let before = self.edit.origin.as_ref().unwrap_or(&old).text.clone();
                self.edit.compose(rules, range)?;
                let changed = self.edit.state.text != old.text
                    || (old.anchor, old.caret) != (self.edit.anchor(), self.edit.caret())
                    || marked != self.edit.marked;
                if changed
                    && self.edit.marked.is_none()
                    && (self.batch_committed || self.edit.state.text != before)
                {
                    committed = self.record_commit();
                }
            }
            FieldInput::DeleteSurrounding { before, after, .. }
            | FieldInput::DeleteCodePoints { before, after } => {
                if before < 0 || after < 0 {
                    return Ok(EditResult {
                        rejected: true,
                        ..Default::default()
                    });
                }
                let selection = self.edit.selection();
                let keeping = !matches!(
                    event,
                    FieldInput::DeleteSurrounding {
                        keeping_composition: false,
                        ..
                    }
                );
                let kept = marked
                    .as_ref()
                    .filter(|m| keeping && m.start <= selection.start && m.end >= selection.end)
                    .unwrap_or(&selection);
                let (from, to) = if matches!(event, FieldInput::DeleteCodePoints { .. }) {
                    let left = &self.edit.text()[..self.edit.byte(kept.start)];
                    let right = &self.edit.text()[self.edit.byte(kept.end)..];
                    (
                        kept.start.saturating_sub(reach_points(
                            rules,
                            left,
                            before as usize,
                            true,
                        )?),
                        kept.end
                            .saturating_add(reach_points(rules, right, after as usize, false)?),
                    )
                } else {
                    (
                        self.edit.grapheme_boundary(
                            rules,
                            kept.start.saturating_sub(before as usize),
                            false,
                        )?,
                        self.edit.grapheme_boundary(
                            rules,
                            kept.end.saturating_add(after as usize),
                            true,
                        )?,
                    )
                };
                let ranges = [
                    if before == 0 {
                        kept.start
                    } else {
                        from.min(kept.start)
                    }..kept.start,
                    kept.end..if after == 0 {
                        kept.end
                    } else {
                        to.max(kept.end)
                    },
                ];
                if ranges.iter().any(|r| !r.is_empty()) {
                    self.edit.delete(&ranges);
                    if self.edit.marked.is_none() {
                        committed = self.record_commit();
                    }
                }
            }
            FieldInput::FinishComposition => {
                self.edit.unmark(rules)?;
                if marked.is_some() {
                    committed = self.record_commit();
                }
            }
            FieldInput::Undo => {
                if self.edit.origin.is_some() || self.edit.undo_depth() > 0 {
                    self.edit.undo();
                    committed = self.record_commit();
                }
            }
            FieldInput::Redo => {
                if self.edit.can_redo() {
                    self.edit.redo();
                    committed = self.record_commit();
                }
            }
            FieldInput::Compose { text, cursor }
            | FieldInput::Commit { text, cursor }
            | FieldInput::Replace { text, cursor, .. } => {
                let composing = matches!(event, FieldInput::Compose { .. });
                let value = clean(text, self.edit.multiline);
                if !text.is_empty() && value.is_empty() {
                    return Ok(EditResult::default());
                }
                let explicit = if let FieldInput::Replace { start, end, .. } = event {
                    Some(self.span(rules, start, end)?)
                } else {
                    None
                };
                let before = self.edit.origin.as_ref().unwrap_or(&old).text.clone();
                let saved = (cursor != 1 || explicit.is_some()).then(|| self.edit.clone());
                let applied = (|| {
                    let range = match explicit.as_ref() {
                        Some(range) => self.edit.unmark_moving(rules, range.clone())?,
                        None => marked.clone().unwrap_or_else(|| self.edit.selection()),
                    };
                    let made = if composing {
                        value.as_ref()
                    } else {
                        self.edit.fitted(rules, &value, range.clone())?
                    };
                    let end = range.start + made.encode_utf16().count();
                    if composing && (self.edit.marked.is_some() || !made.is_empty()) {
                        self.edit.mark(made, None);
                    } else if !self.edit.replace_range(
                        rules,
                        explicit.map(|_| range.clone()),
                        made,
                        EditKind::Other,
                    )? {
                        return Ok(());
                    }
                    let at = if cursor == 1 {
                        self.edit.snapped(end)
                    } else if cursor > 0 {
                        self.edit.grapheme_boundary(
                            rules,
                            end.saturating_add((cursor - 1) as usize),
                            true,
                        )?
                    } else {
                        self.edit.grapheme_boundary(
                            rules,
                            range.start.saturating_sub(cursor.unsigned_abs() as usize),
                            false,
                        )?
                    };
                    self.edit.select(at, at);
                    Ok(())
                })();
                if let Err(err) = applied {
                    if let Some(saved) = saved {
                        self.edit = saved;
                    }
                    return Err(err);
                }
                let changed = old.text != self.edit.state.text
                    || (old.anchor, old.caret) != (self.edit.anchor(), self.edit.caret())
                    || marked != self.edit.marked;
                if !composing
                    || changed
                        && self.edit.marked.is_none()
                        && (self.batch_committed || self.edit.state.text != before)
                {
                    committed = self.record_commit();
                }
            }
        }
        if !keep_menu || !loom_strings::equal(&old.text, self.edit.text()) {
            self.menu = None;
        }
        Ok(EditResult {
            text_changed: old.text != self.edit.state.text,
            selection_changed: (old.anchor, old.caret) != (self.edit.anchor(), self.edit.caret()),
            marked_changed: marked != self.edit.marked,
            committed,
            rejected: false,
        })
    }

    pub fn batch<'a>(
        &mut self,
        rules: &impl Characters,
        session: Option<u64>,
        events: impl IntoIterator<Item = FieldInput<'a>>,
        mut emit: impl FnMut(EditResult),
    ) -> Result<(), FieldError> {
        for event in events {
            emit(self.event(rules, session, event)?);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "field_tests.rs"]
pub(crate) mod tests;
