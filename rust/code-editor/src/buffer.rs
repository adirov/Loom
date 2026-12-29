use crate::lines::LineOffsetIndex;
use crate::range::NsRange;
use crate::text::{CR, character_at, composed, string, units};
use crate::typing::{BracketSearch, CodeEdit, CodeTyping, Syntax};
use std::ops::Range;

/// What one run of edits did to the text: the place, the units removed and the units inserted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodeChange {
    pub location: usize,
    pub removed: usize,
    pub inserted: usize,
}

impl CodeChange {
    pub fn join(&mut self, next: CodeChange) {
        let start = self.location.min(next.location);
        let end = (self.location + self.inserted).max(next.location + next.removed);
        *self = CodeChange {
            location: start,
            removed: end - start - self.inserted + self.removed,
            inserted: end - start - next.removed + next.inserted,
        };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    WordLeft,
    WordRight,
    LineStart,
    LineEnd,
    Start,
    End,
}

#[derive(Clone, Debug)]
struct Step {
    location: usize,
    removed: Vec<u16>,
    inserted: Vec<u16>,
    before: NsRange,
    after: NsRange,
    is_typed: bool,
}

impl Step {
    fn written(&self) -> NsRange {
        NsRange::new(self.location, self.inserted.len())
    }
}

#[derive(Clone, Debug)]
pub struct CodeBuffer {
    pub syntax: Syntax,
    text: Vec<u16>,
    selection: NsRange,
    lines: LineOffsetIndex,
    anchor: usize,
    done: Vec<Step>,
    undone: Vec<Step>,
    change: Option<CodeChange>,
    characters: Vec<usize>,
}

fn is_word(unit: u16) -> bool {
    if unit == 95 {
        return true;
    }
    char::from_u32(unit.into()).is_none_or(|letter| letter.is_alphabetic() || letter.is_numeric())
}

fn is_lead(unit: u16) -> bool {
    unit & 0xFC00 == 0xD800
}

fn is_trail(unit: u16) -> bool {
    unit & 0xFC00 == 0xDC00
}

fn count_characters(segment: &[u16]) -> usize {
    if segment.iter().all(|&unit| unit < 128) {
        return segment.len() - segment.windows(2).filter(|pair| *pair == [CR, 10]).count();
    }
    loom_strings::characters(&string(segment)).count()
}

impl Default for CodeBuffer {
    fn default() -> Self {
        Self::new("", Syntax::Loom)
    }
}

impl CodeBuffer {
    pub const UNDO_LIMIT: usize = 1000;

    pub fn new(text: &str, syntax: Syntax) -> Self {
        let mut buffer = Self {
            syntax,
            text: Vec::new(),
            selection: NsRange::default(),
            lines: LineOffsetIndex::default(),
            anchor: 0,
            done: Vec::new(),
            undone: Vec::new(),
            change: None,
            characters: vec![0],
        };
        buffer.reset(text);
        buffer
    }

    pub fn text(&self) -> String {
        string(&self.text)
    }

    pub fn units(&self) -> &[u16] {
        &self.text
    }

    pub fn selection(&self) -> NsRange {
        self.selection
    }

    pub fn lines(&self) -> &LineOffsetIndex {
        &self.lines
    }

    pub fn length(&self) -> usize {
        self.lines.total_length()
    }

    pub fn head(&self) -> usize {
        if self.selection.location == self.anchor { self.selection.max() } else { self.selection.location }
    }

    pub fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    pub fn selected_text(&self) -> String {
        let end = self.selection.max().min(self.text.len());
        string(&self.text[self.selection.location.min(end)..end])
    }

    /// The selection counted in characters (grapheme clusters) of the whole text.
    pub fn selected_characters(&self) -> Range<usize> {
        let low = self.selection.location;
        let high = self.selection.max();
        let total = self.characters[self.lines.line_count()];
        let (from, to) = if low == high {
            let found = self.characters_before(low);
            (found.unwrap_or(0), found.unwrap_or(total))
        } else {
            let low_line = self.lines.line(low);
            let high_line = self.lines.line(high);
            if low_line == high_line {
                let (from, to) = self.characters_before_pair(low_line, low, high);
                (from.unwrap_or(0), to.unwrap_or(total))
            } else {
                (self.characters_before(low).unwrap_or(0), self.characters_before(high).unwrap_or(total))
            }
        };
        from..from.max(to)
    }

    fn characters_before_pair(&self, line: usize, low: usize, high: usize) -> (Option<usize>, Option<usize>) {
        let start = self.lines.offset(line);
        let low = low.min(self.text.len());
        let high = high.min(self.text.len());
        let end = if line < self.lines.line_count() { self.lines.offset(line + 1) } else { self.text.len() };
        let whole = string(&self.text[start..end]);
        let base = self.characters[line - 1];
        let mut reached = start;
        let mut count = 0;
        let mut first = (reached == low).then_some(base);
        let mut second = (reached == high).then_some(base);
        for letter in loom_strings::characters(&whole) {
            if reached >= high {
                break;
            }
            reached += letter.encode_utf16().count();
            count += 1;
            if first.is_none() && reached == low {
                first = Some(base + count);
            }
            if second.is_none() && reached == high {
                second = Some(base + count);
            }
        }
        (first, second)
    }

    /// The characters before an offset, or none when the offset is inside a character.
    fn characters_before(&self, offset: usize) -> Option<usize> {
        let line = self.lines.line(offset);
        let start = self.lines.offset(line);
        let offset = offset.min(self.text.len());
        let end = if line < self.lines.line_count() { self.lines.offset(line + 1) } else { self.text.len() };
        let whole = string(&self.text[start..end]);
        let mut reached = start;
        let mut count = 0;
        for letter in loom_strings::characters(&whole) {
            if reached >= offset {
                break;
            }
            reached += letter.encode_utf16().count();
            count += 1;
        }
        (reached == offset).then(|| self.characters[line - 1] + count)
    }

    pub fn reset(&mut self, text: &str) {
        self.text = units(text);
        self.lines.rebuild(&self.text);
        self.characters = vec![0];
        self.count(0..self.lines.line_count(), 0..0);
        self.done.clear();
        self.undone.clear();
        self.change = None;
        self.select(NsRange::new(0, 0));
    }

    pub fn select(&mut self, range: NsRange) {
        let start = self.boundary(range.location, false);
        let end = self.boundary(range.max(), true);
        self.selection = NsRange::new(start, end.saturating_sub(start));
        self.anchor = start;
        self.end_typing();
    }

    pub fn move_head(&mut self, offset: usize, extending: bool) {
        let head = self.boundary(offset, false);
        let start = if extending { self.anchor } else { head };
        self.anchor = start;
        self.selection = NsRange::new(start.min(head), start.abs_diff(head));
        self.end_typing();
    }

    pub fn move_caret(&mut self, movement: Move, extending: bool) {
        if !extending && self.selection.length > 0 && matches!(movement, Move::Left | Move::Right) {
            let to = if movement == Move::Left { self.selection.location } else { self.selection.max() };
            return self.move_head(to, false);
        }
        let to = self.destination(movement);
        self.move_head(to, extending);
    }

    pub fn destination(&self, movement: Move) -> usize {
        let head = self.head();
        match movement {
            Move::Left => self.step(head, false),
            Move::Right => self.step(head, true),
            Move::WordLeft => self.word(head, false),
            Move::WordRight => self.word(head, true),
            Move::LineStart => self.line_start(head),
            Move::LineEnd => self.content_of_line(head).end,
            Move::Start => 0,
            Move::End => self.length(),
        }
    }

    pub fn content_of_line(&self, offset: usize) -> Range<usize> {
        let line = self.lines.line(offset);
        let start = self.lines.offset(line);
        if line >= self.lines.line_count() {
            return start..self.length();
        }
        let end = self.lines.offset(line + 1) - 1;
        start..if end > start && self.text[end - 1] == CR { end - 1 } else { end }
    }

    /// The range a click selects: a word on the second click and a line on the third.
    pub fn unit(&self, clicks: usize, offset: usize) -> NsRange {
        let length = self.length();
        if clicks >= 3 {
            let line = self.lines.line(offset);
            let start = self.lines.offset(line);
            let end = if line < self.lines.line_count() { self.lines.offset(line + 1) } else { length };
            return NsRange::new(start, end - start);
        }
        if clicks != 2 || length == 0 {
            return NsRange::new(offset, 0);
        }
        let at = offset.min(length - 1);
        if !is_word(self.text[at]) {
            let range = composed(&self.text, at);
            return NsRange::new(range.start, range.len());
        }
        let (mut start, mut end) = (at, at + 1);
        while start > 0 && is_word(self.text[start - 1]) {
            start -= 1;
        }
        while end < length && is_word(self.text[end]) {
            end += 1;
        }
        NsRange::new(start, end - start)
    }

    /// Types one character, or a text that is not a single character.
    pub fn type_text(&mut self, typed: &str) {
        let single = !typed.is_empty() && loom_strings::character_length(typed) == typed.len();
        if !single || self.selection.length != 0 {
            return self.replace(self.selection, &units(typed), None, true);
        }
        if crate::text::is_newline(typed) {
            return self.newline();
        }
        let edit = CodeTyping::new(&self.text, self.syntax).insertion(typed, self.selection.location);
        let plain = edit.range.is_none() && edit.selection.is_none();
        self.apply(edit, plain);
    }

    pub fn newline(&mut self) {
        let edit = CodeTyping::new(&self.text, self.syntax).newline(self.selection.location);
        self.apply(CodeEdit { text: edit.text, range: Some(self.selection), selection: edit.selection }, false);
    }

    pub fn indent(&mut self) {
        self.insert(&" ".repeat(CodeTyping::INDENT_WIDTH), None);
    }

    pub fn insert(&mut self, text: &str, replacing: Option<NsRange>) {
        self.replace(replacing.unwrap_or(self.selection), &units(text), None, false);
    }

    pub fn toggle_comment(&mut self) {
        let edit = CodeTyping::new(&self.text, self.syntax).comment_toggle(self.selection);
        self.apply(edit, false);
    }

    pub fn insert_snippet(&mut self, snippet: &str, replacing: Option<NsRange>) {
        let range = replacing.unwrap_or(self.selection);
        let caret = CodeTyping::caret_in_inserted(snippet).map(|at| NsRange::new(range.location + at, 0));
        self.replace(range, &units(snippet), caret, false);
    }

    pub fn import_library(&mut self, library: &str) {
        let edit = CodeTyping::new(&self.text, self.syntax).library_import(library, self.selection);
        self.apply(edit, false);
    }

    pub fn delete(&mut self, movement: Move) {
        if self.selection.length > 0 {
            return self.replace(self.selection, &[], None, false);
        }
        let head = self.head();
        if movement == Move::Left
            && let Some(pair) = CodeTyping::new(&self.text, self.syntax).empty_pair(head)
        {
            return self.replace(pair, &[], None, false);
        }
        let place = self.destination(movement);
        let target = self.boundary(place, place > head);
        if target == head {
            return;
        }
        self.replace(NsRange::new(head.min(target), head.abs_diff(target)), &[], None, false);
    }

    pub fn undo(&mut self) {
        let Some(step) = self.done.pop() else { return };
        self.write(&step.removed, step.written());
        self.select(step.before);
        self.undone.push(step);
    }

    pub fn redo(&mut self) {
        let Some(step) = self.undone.pop() else { return };
        self.write(&step.inserted, NsRange::new(step.location, step.removed.len()));
        self.select(step.after);
        self.done.push(step);
    }

    pub fn matching_brackets(&self, is_ignored: impl Fn(usize) -> bool) -> Option<(usize, usize)> {
        if self.selection.length != 0 {
            return None;
        }
        CodeTyping::new(&self.text, self.syntax).matching_brackets(self.head(), is_ignored)
    }

    pub fn brackets(&self, search: BracketSearch, is_ignored: bool) -> BracketSearch {
        if self.selection.length != 0 {
            return BracketSearch::Missing;
        }
        CodeTyping::new(&self.text, self.syntax).brackets(self.head(), search, is_ignored)
    }

    pub fn take_change(&mut self) -> Option<CodeChange> {
        self.change.take()
    }

    fn apply(&mut self, edit: CodeEdit, typed: bool) {
        if let Some(text) = edit.text {
            let range = edit.range.unwrap_or(self.selection);
            self.replace(range, &units(&text), edit.selection, typed);
        } else if let Some(selection) = edit.selection {
            self.select(selection);
        }
    }

    fn replace(&mut self, range: NsRange, inserted: &[u16], next: Option<NsRange>, typed: bool) {
        let length = self.length();
        let last = range.location.min(length);
        let start = if self.splits_pair(last) { last - 1 } else { last };
        let end = last + range.length.min(length - last);
        let range = NsRange::new(start, (if self.splits_pair(end) { end + 1 } else { end }) - start);
        if range.length == 0 && inserted.is_empty() {
            if let Some(next) = next {
                self.select(next);
            }
            return;
        }
        let removed = self.text[range.location..range.max()].to_vec();
        let before = self.selection;
        self.write(inserted, range);
        let after = next.unwrap_or_else(|| NsRange::new(self.boundary(start + inserted.len(), true), 0));
        let merges = typed
            && removed.is_empty()
            && self.done.last().is_some_and(|last| last.is_typed && last.written().max() == start);
        if merges {
            if let Some(last) = self.done.last_mut() {
                last.inserted.extend_from_slice(inserted);
                last.after = after;
            }
            (self.selection, self.anchor) = (after, after.location);
        } else {
            self.select(after);
            self.done.push(Step {
                location: start,
                removed,
                inserted: inserted.to_vec(),
                before,
                after: self.selection,
                is_typed: typed,
            });
            if self.done.len() > Self::UNDO_LIMIT {
                self.done.remove(0);
            }
        }
        self.undone.clear();
    }

    fn write(&mut self, inserted: &[u16], range: NsRange) {
        if self.text[range.location..range.max()] == *inserted {
            return;
        }
        self.text.splice(range.location..range.max(), inserted.iter().copied());
        let next = CodeChange { location: range.location, removed: range.length, inserted: inserted.len() };
        let line_count = self.lines.line_count();
        self.lines.replace(range, inserted);
        let first = self.lines.line(next.location) - 1;
        let last = self.lines.line(next.location + next.inserted);
        let old_last = (last + line_count).saturating_sub(self.lines.line_count());
        self.count(first..last, first..old_last);
        match &mut self.change {
            Some(change) => change.join(next),
            None => self.change = Some(next),
        }
    }

    fn count(&mut self, changed: Range<usize>, old: Range<usize>) {
        let mut total = self.characters[old.start];
        let mut added = Vec::with_capacity(changed.len());
        let mut offset = self.lines.offset(changed.start + 1);
        for line in changed.clone() {
            let next = if line + 1 < self.lines.line_count() { self.lines.offset(line + 2) } else { self.length() };
            total += count_characters(&self.text[offset..next]);
            added.push(total);
            offset = next;
        }
        let moved = total as i64 - self.characters[old.end] as i64;
        self.characters.splice(old.start + 1..old.end + 1, added);
        if moved == 0 {
            return;
        }
        for line in changed.end + 1..self.characters.len() {
            self.characters[line] = (self.characters[line] as i64 + moved) as usize;
        }
    }

    fn end_typing(&mut self) {
        if let Some(last) = self.done.last_mut() {
            last.is_typed = false;
        }
    }

    fn line_start(&self, offset: usize) -> usize {
        let line = self.content_of_line(offset);
        let indent = line.clone().find(|&at| ![32, 9].contains(&self.text[at])).unwrap_or(line.end);
        if offset == indent { line.start } else { indent }
    }

    fn boundary(&self, offset: usize, forward: bool) -> usize {
        if offset == 0 {
            return 0;
        }
        if offset >= self.length() {
            return self.length();
        }
        let character = self.character(offset);
        if character.location == offset {
            offset
        } else if forward {
            character.max()
        } else {
            character.location
        }
    }

    fn splits_pair(&self, offset: usize) -> bool {
        offset > 0 && offset < self.length() && is_trail(self.text[offset]) && is_lead(self.text[offset - 1])
    }

    fn character(&self, offset: usize) -> NsRange {
        let splits = |at: usize| {
            character_at(&self.text, at - 1)
                .zip(character_at(&self.text, at))
                .is_some_and(|(before, after)| loom_strings::splits_between(before, after))
        };
        let mut start = offset;
        while start > 0 && !splits(start) {
            start -= 1;
        }
        let mut end = offset + 1;
        while end < self.length() && !splits(end) {
            end += 1;
        }
        if end == start + 1 {
            return NsRange::new(start, 1);
        }
        for character in loom_strings::characters(&string(&self.text[start..end])) {
            let length = character.encode_utf16().count();
            if offset < start + length {
                return NsRange::new(start, length);
            }
            start += length;
        }
        NsRange::new(end, 0)
    }

    fn step(&self, offset: usize, forward: bool) -> usize {
        if forward {
            return if offset < self.length() { self.character(offset).max() } else { self.length() };
        }
        if offset > 0 { self.character(offset - 1).location } else { 0 }
    }

    fn word(&self, offset: usize, forward: bool) -> usize {
        let mut at = offset;
        if forward {
            while at < self.length() && !is_word(self.text[at]) {
                at += 1;
            }
            while at < self.length() && is_word(self.text[at]) {
                at += 1;
            }
        } else {
            while at > 0 && !is_word(self.text[at - 1]) {
                at -= 1;
            }
            while at > 0 && is_word(self.text[at - 1]) {
                at -= 1;
            }
        }
        at
    }
}
