use super::{
    Point,
    caret::SyncedText,
    caret_places::CaretPlaces,
    characters::Characters,
    clipboard::Permissions,
    editing::{Answer, Context, Editing, PageMetrics, TextGeometry},
    field::{EditKind, FieldEditor, FieldError, Grapheme},
    field_display::FieldSpot,
    field_spot::contains,
    text_drag::{Landing, TextDrag, dropped, flattened},
    field_drag::FieldDrag,
    input_keys::{System, editor_command, navigation},
    key_entry::Action,
    keyboard::{COMMAND, OPTION, SHIFT},
    pickers::TimeValue,
    search,
};
use crate::{identity::InstanceId, model::Frame};
use std::{borrow::Cow, ops::Range};

pub use super::editing::Caret;

pub struct Segmented {
    pub clusters: fn(&str) -> Vec<usize>,
    pub words: fn(&str) -> Vec<usize>,
}

impl Characters for Segmented {
    fn dictionary_breaks(&self, text: &str) -> Cow<'_, [usize]> {
        Cow::Owned((self.words)(text))
    }

    fn non_ascii(&self, text: &str) -> Option<Cow<'_, [Grapheme]>> {
        let mut at = 0;
        let mut found = Vec::new();
        for end in (self.clusters)(text) {
            if end == at {
                continue;
            }
            let cluster = text.get(at..end)?;
            let first = cluster.chars().next()?;
            found.push(Grapheme {
                bytes: cluster.len(),
                letter: first.is_alphabetic(),
                number: first.is_numeric(),
                decimal: crate::builtins::standard::decimal_digit(first).map(|d| d - b'0'),
                newline: matches!(
                    first,
                    '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
                ),
                whitespace: first.is_whitespace(),
            });
            at = end;
        }
        (at == text.len()).then_some(Cow::Owned(found))
    }
}

#[derive(Default)]
pub struct Row {
    pub units: Range<usize>,
    pub y: f64,
    pub height: f64,
    pub right_to_left: bool,
    pub places: CaretPlaces,
}

#[derive(Default)]
pub struct Rows {
    pub rows: Vec<Row>,
    pub area: Frame,
}

impl Rows {
    pub fn frame(&self, units: Range<usize>, upstream: bool) -> Frame {
        let covered = self.rows.iter().find_map(|row| {
            let (start, end) = (units.start.max(row.units.start), units.end.min(row.units.end));
            let [from, to] = [start, end].map(|unit| row.places.place(unit).map(|place| place.x));
            let (from, to) = (start < end).then_some(from.zip(to))??;
            Some(Frame { x: from.min(to), y: row.y, width: (to - from).abs(), height: row.height })
        });
        let laid = self.rows.last().map_or(0, |row| row.units.end);
        let found = covered.unwrap_or_else(|| self.place(Caret { index: units.start.min(laid), upstream }));
        let area = self.area;
        let across = [found.x, found.x + found.width].map(|x| x.max(area.x).min(area.x + area.width));
        let down = [found.y, found.y + found.height].map(|y| y.max(area.y).min(area.y + area.height));
        Frame { x: across[0], y: down[0], width: across[1] - across[0], height: down[1] - down[0] }
    }

    fn row(&self, at: Caret) -> Option<(usize, &Row)> {
        let found = if at.upstream {
            self.rows.iter().position(|r| r.units.end >= at.index)
        } else {
            self.rows.iter().rposition(|r| r.units.start <= at.index)
        };
        let i = found.unwrap_or_else(|| self.rows.len().saturating_sub(1));
        self.rows.get(i).map(|r| (i, r))
    }

    fn top(&self) -> f64 {
        self.rows.first().map_or(0., |row| row.y)
    }

    fn place(&self, at: Caret) -> Frame {
        let Some((_, row)) = self.row(at) else {
            return Frame { x: 0., y: 0., width: 1., height: 0. };
        };
        let x = row.places.place(at.index).map_or(0., |place| place.x);
        Frame { x, y: row.y, width: 1., height: row.height }
    }

    fn upstream(&self, row: usize, unit: usize) -> bool {
        row + 1 < self.rows.len() && self.rows[row].units.end == unit
    }

    pub fn caret_at(&self, point: Point) -> Option<usize> {
        let row = self.rows.iter().min_by(|a, b| {
            let a = (a.y + a.height / 2. - point.y).abs();
            let b = (b.y + b.height / 2. - point.y).abs();
            a.total_cmp(&b)
        })?;
        let places = row.places.places().iter();
        let nearest = places.min_by(|a, b| (a.x - point.x).abs().total_cmp(&(b.x - point.x).abs()));
        Some(nearest.map_or(row.units.start, |place| place.unit))
    }
}

impl TextGeometry for Rows {
    fn right_to_left(&self, at: usize) -> bool {
        self.row(Caret {
            index: at,
            upstream: false,
        })
        .is_some_and(|(_, r)| r.right_to_left)
    }

    fn visual_step(&self, from: Caret, right: bool) -> Option<Caret> {
        let (i, row) = self.row(from)?;
        let x = row.places.place(from.index)?.x;
        let next = row.places.stop(Some(from.index), x, right)?;
        Some(Caret {
            index: next.unit,
            upstream: self.upstream(i, next.unit),
        })
    }

    fn across_lines(&self, from: Caret, right: bool, text: &str) -> Option<Caret> {
        if self.rows.len() < 2 || !self.rows.iter().any(|row| row.right_to_left) {
            return None;
        }
        let (i, row) = self.row(from)?;
        if !row.units.contains(&from.index) && row.units.end != from.index {
            return None;
        }
        let continues = |i: usize| {
            self.rows
                .get(i + 1)
                .is_some_and(|next| self.rows[i].units.end == next.units.start)
        };
        let edge = |mut i: usize, end: bool| {
            if end {
                while continues(i) {
                    i += 1;
                }
            } else {
                while i > 0 && continues(i - 1) {
                    i -= 1;
                }
            }
            i
        };
        let forward = right != row.right_to_left;
        let next = if forward && continues(i) {
            i + 1
        } else if !forward && i > 0 && continues(i - 1) {
            i - 1
        } else {
            let later = right != crate::builtins::text::starts_right_to_left(text);
            let last = edge(i, later);
            let other = match (later, last) {
                (true, _) => last + 1,
                (false, 0) => return Some(from),
                (false, _) => last - 1,
            };
            let Some(target) = self.rows.get(other) else {
                return Some(from);
            };
            edge(other, right == target.right_to_left)
        };
        let row = &self.rows[next];
        let stops = row.places.stops();
        let entry = if right { stops.first() } else { stops.last() };
        let index = entry.map_or(row.units.start, |place| place.unit);
        Some(Caret {
            index,
            upstream: self.upstream(next, index),
        })
    }

    fn line(&self, at: Caret) -> Range<usize> {
        self.row(at).map_or(0..0, |(_, r)| r.units.clone())
    }

    fn caret(&self, at: Caret) -> Frame {
        let place = self.place(at);
        Frame { y: place.y - self.top(), ..place }
    }

    fn closest(&self, point: Point) -> Caret {
        if self.rows.is_empty() || point.y < 0. {
            return Caret::default();
        }
        let y = point.y + self.top();
        let Some((i, row)) = self.rows.iter().enumerate().find(|(_, r)| y < r.y + r.height) else {
            let index = self.rows.last().map_or(0, |r| r.units.end);
            return Caret { index, upstream: false };
        };
        let nearest = row
            .places
            .places()
            .iter()
            .min_by(|a, b| (a.x - point.x).abs().total_cmp(&(b.x - point.x).abs()));
        let index = nearest.map_or(row.units.start, |p| p.unit);
        Caret {
            index,
            upstream: self.upstream(i, index),
        }
    }

    fn metrics(&self) -> PageMetrics {
        PageMetrics {
            used_height: self.rows.last().map_or(0., |r| r.y + r.height - self.top()),
            visible_height: self.area.height,
            line_height: match self.rows.as_slice() {
                [first, second, ..] => second.y - first.y,
                rows => rows.first().map_or(0., |row| row.height),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Press {
    pub point: Point,
    pub clicks: i64,
    pub extends: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Found {
    Caret,
    All,
    EmptyCell,
}

#[derive(Clone, Copy, Debug)]
pub enum InputTarget<'a> {
    Name(&'a str),
    Mounted(crate::identity::InstanceId),
}

#[derive(Clone, Copy, Debug)]
pub enum Typed<'a> {
    Key {
        code: u16,
        letter: Option<&'a str>,
        flags: u32,
    },
    Text(&'a str),
    Paste(&'a str),
    Marked {
        text: &'a str,
        start: usize,
        end: usize,
    },
    Replace {
        range: [usize; 2],
        text: &'a str,
        marked: Option<[usize; 2]>,
    },
    Select([usize; 2]),
    Unmark,
    Focus(Option<usize>, Option<Press>),
    Find(InputTarget<'a>, Found),
    Drag(Press),
    Caret { offset: usize, clicks: i64 },
    Reach(usize),
    Place { caret: Caret, extends: bool },
    Drop { point: Point, offset: Option<usize>, flags: u32 },
}

impl Typed<'_> {
    pub fn hit(caret: Caret, clicks: i64, extends: bool) -> Self {
        if clicks > 1 {
            Self::Caret {
                offset: caret.index,
                clicks,
            }
        } else if extends && !caret.upstream {
            Self::Reach(caret.index)
        } else {
            Self::Place { caret, extends }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Report<'a> {
    Time(TimeValue),
    Entry(Action<'a>),
    Submit(String),
    Remove,
    Code(String, &'static str),
}

#[derive(Debug, PartialEq)]
pub enum Keeper {
    Slot(u32),
    Name(String),
}

#[derive(Debug, Default, PartialEq)]
pub struct Outcome<'a> {
    pub handled: bool,
    pub copied: Option<String>,
    pub stored: Option<(Keeper, String)>,
    pub returned: bool,
    pub left: bool,
    pub refused: bool,
    pub reports: Vec<(usize, Report<'a>)>,
}

enum HeldText {
    Moving(Box<TextDrag>),
    Cancelled,
}

pub struct Typing {
    pub identity: InstanceId,
    pub editor: FieldEditor,
    pub drag: FieldDrag,
    pub(crate) secret: bool,
    pub(crate) is_search: bool,
    held_text: Option<HeldText>,
    pub synced: SyncedText,
    editing: Editing,
}

impl Typing {
    pub fn new(
        identity: InstanceId,
        text: &str,
        multiline: bool,
        limit: usize,
        system: System,
    ) -> Self {
        Self::field(identity, text, multiline, limit, system, false)
    }

    pub(crate) fn field(identity: InstanceId, text: &str, multiline: bool, limit: usize, system: System, secure: bool) -> Self {
        let mut editing = Editing::default();
        editing.secure = secure;
        editing.windows = system == System::Windows;
        editing.mac = system == System::Mac;
        editing.field = true;
        Self {
            identity,
            editor: FieldEditor::new(text, multiline, limit, 1),
            drag: FieldDrag::default(),
            secret: secure,
            is_search: false,
            held_text: None,
            synced: SyncedText { text: if secure { String::new() } else { text.to_owned() } },
            editing,
        }
    }

    pub fn secure(&self) -> bool {
        self.editing.secure
    }

    pub fn follow(&mut self, rules: &impl Characters, text: &str) -> Result<(), FieldError> {
        if self.secure() {
            if self.editor.edit.text() != text {
                self.editor.edit.reset(text);
                self.editing.reset_selection();
            }
        } else if self.is_search && self.editor.edit.marked().is_none()
            && (self.editor.edit.text() == text || search::query(self.editor.edit.text()) == text)
        {
            search::query(text).clone_into(&mut self.synced.text);
        } else if self.editor.edit.marked().is_none() && self.synced.receive(rules, &mut self.editor, text)? {
            self.editing.reset_selection();
            self.keep_side();
        }
        Ok(())
    }

    pub(crate) fn keep_side(&mut self) {
        self.editor.edit.upstream = self.editing.caret(&self.editor.edit).upstream;
    }

    pub(crate) fn tab_to(&mut self, identity: InstanceId, text: &str, multiline: bool, secure: bool) {
        self.editing.secure = secure;
        self.secret = secure;
        if self.identity != identity {
            self.identity = identity;
            self.editor = FieldEditor::new(text, multiline, 0, 1);
        } else if self.synced.text != text {
            self.editor.edit.reset(text);
        }
        self.drag = FieldDrag::default();
        self.held_text = None;
        if secure { self.synced.text.clear() } else { text.clone_into(&mut self.synced.text) }
        let edit = &mut self.editor.edit;
        edit.select(0, edit.length());
        self.editing.reset_selection();
        self.keep_side();
    }

    pub fn hold_selection(&mut self, press: Press, offset: usize, rows: &Rows) -> bool {
        let edit = &self.editor.edit;
        if press.clicks != 1 || press.extends || self.secret || edit.marked().is_some() || edit.selection().is_empty() {
            return false;
        }
        let Some((line, row)) = rows.rows.iter().enumerate().find(|(_, row)| (row.y..row.y + row.height).contains(&press.point.y)) else { return false };
        let selection = edit.selection();
        let units = selection.start.max(row.units.start)..selection.end.min(row.units.end);
        if units.is_empty() || !contains(rows.frame(units, false), press.point) {
            return false;
        }
        let spot = FieldSpot { offset, line, at_glyph: true };
        self.held_text = Some(HeldText::Moving(Box::new(TextDrag::new(self.identity, spot, press.point, edit))));
        true
    }

    pub fn holds_text(&self) -> bool {
        self.held_text.is_some()
    }

    pub fn lift_text(&mut self, point: Point) -> bool {
        if let Some(HeldText::Moving(drag)) = &mut self.held_text {
            drag.lift(point);
        }
        self.holds_text()
    }

    pub fn active_drag(&self) -> Option<&TextDrag> {
        let HeldText::Moving(drag) = self.held_text.as_ref()? else { return None };
        drag.is_active().then_some(drag)
    }

    pub(crate) fn cancel_text_drag(&mut self) {
        self.drag.release();
        self.held_text = Some(HeldText::Cancelled);
    }

    pub(crate) fn take_drag(&mut self) -> Option<Box<TextDrag>> {
        self.drag.release();
        let HeldText::Moving(drag) = self.held_text.take()? else { return None };
        (!self.secret && drag.is_current(Some((self.identity, &self.editor.edit)))).then_some(drag)
    }

    pub(crate) fn land(&mut self, drag: &mut TextDrag, rules: &impl Characters, point: Point, offset: usize, flags: u32) -> Result<bool, FieldError> {
        if self.secret { return Ok(false) }
        drag.leave(point, flags);
        drag.aim(Landing { field: self.identity, spot: FieldSpot { offset, ..drag.pressed() } });
        if drag.landing().is_none() { return Ok(false) }
        let edit = &mut self.editor.edit;
        let Some(next) = dropped(edit, rules, drag.text(), offset, drag.moved(), self.is_search)? else { return Ok(false) };
        *edit = next;
        Ok(true)
    }

    pub fn release_press(&mut self) {
        self.held_text = None;
        self.drag.release();
    }

    pub fn apply<'t>(
        &mut self,
        rules: &impl Characters,
        rows: &Rows,
        system: System,
        input: Typed<'t>,
    ) -> Result<Outcome<'t>, FieldError> {
        let mut out = Outcome {
            handled: true,
            ..Outcome::default()
        };
        if self.holds_text() && !matches!(input, Typed::Drop { .. }) {
            if matches!(input, Typed::Key { code, .. } if navigation(code) == Some("escape")) {
                self.cancel_text_drag();
                return Ok(out);
            }
            self.release_press();
        }
        let keeps_view = match input {
            Typed::Focus(..) | Typed::Find(..) | Typed::Drag(_) | Typed::Caret { .. } | Typed::Reach(_) | Typed::Place { .. } => true,
            Typed::Key { code, letter, flags } => matches!(editor_command(system, code, letter, flags), None | Some("copy:")),
            Typed::Text(_) | Typed::Paste(_) | Typed::Marked { .. } | Typed::Replace { .. } | Typed::Select(_) | Typed::Unmark | Typed::Drop { .. } => false,
        };
        if !keeps_view {
            self.drag.show_caret();
        }
        let (secure, secret) = (self.secure(), self.secret);
        let (selection, empty) = (self.editor.edit.selection(), self.editor.edit.text().is_empty());
        let accepts = |text: &str| text.is_empty() || !self.is_search || search::accepts(Some(text), selection.clone(), empty);
        let line = |text: &'t str| if self.is_search { flattened(text) } else { Cow::Borrowed(text) };
        let unit = |offset| if secure { self.editor.edit.utf16_for_character(rules, offset) } else { Ok(offset) };
        match input {
            Typed::Marked { .. } | Typed::Replace { marked: Some(_), .. } if secret => {}
            Typed::Text(text) | Typed::Paste(text) | Typed::Replace { text, marked: None, .. } if !accepts(text) => {}
            Typed::Text(text) | Typed::Paste(text) => {
                let text = line(text);
                let pasted = matches!(input, Typed::Paste(_));
                let edit = &mut self.editor.edit;
                if text.is_empty() {
                    edit.cancel();
                } else if pasted {
                    let text = edit.paste_text(rules, &text)?;
                    edit.replace(rules, &text, EditKind::Other)?;
                } else {
                    edit.replace(rules, &text, EditKind::Typing)?;
                }
                self.editing.reset_selection();
            }
            Typed::Marked { text, start, end } => {
                let edit = &mut self.editor.edit;
                if text.is_empty() && !secure && edit.preedit_replaces_selection() {
                    edit.undo();
                } else {
                    edit.mark(text, Some(start..end));
                }
                self.editing.reset_selection();
            }
            Typed::Replace { range: [from, to], text, marked } => {
                let range = Some(unit(from)?..unit(to)?);
                let line = line(text);
                let edit = &mut self.editor.edit;
                match marked {
                    Some([start, end]) => edit.mark_range(range, text, Some(start..end)),
                    None => {
                        edit.replace_range(rules, range, &line, EditKind::Typing)?;
                    }
                }
                self.editing.reset_selection();
            }
            Typed::Select([start, end]) => {
                self.editor.edit.select(unit(start)?, unit(end)?);
                self.editing.reset_selection();
            }
            Typed::Unmark => self.editor.edit.unmark(rules)?,
            Typed::Focus(..) | Typed::Find(..) => {
                self.drag.release();
                self.editor.edit.unmark(rules)?;
            }
            Typed::Place { caret, extends } => {
                let index = unit(caret.index)?;
                let edit = &mut self.editor.edit;
                edit.select(if extends { edit.anchor() } else { index }, index);
                self.editing.set_caret(Caret { index, ..caret });
                self.drag.unit = None;
            }
            Typed::Caret { offset, clicks } => {
                let offset = unit(offset)?;
                let edit = &mut self.editor.edit;
                let range = self.editing.click_range(edit, rules, offset, clicks)?;
                edit.select(range.start, range.end);
                self.editing.reset_selection();
                self.drag.unit = (clicks > 1 && self.drag.is_held()).then_some((clicks, range));
            }
            Typed::Drop { point, offset, flags } => {
                if let Some(mut drag) = self.take_drag() {
                    if !drag.is_active() {
                        let at = drag.pressed().offset;
                        self.editor.edit.select(at, at);
                    } else if let Some(offset) = offset {
                        self.land(&mut drag, rules, point, offset, flags)?;
                    }
                    self.editing.reset_selection();
                }
            }
            Typed::Drag(_) => {}
            Typed::Reach(offset) => {
                let offset = unit(offset)?;
                let edit = &mut self.editor.edit;
                if let Some((clicks, pressed)) = &self.drag.unit {
                    let target = self.editing.click_range(edit, rules, offset, *clicks)?;
                    let end = pressed.end.max(target.end);
                    if target.start < pressed.start {
                        edit.select(end, target.start);
                    } else {
                        edit.select(pressed.start, end);
                    }
                } else {
                    edit.select(edit.anchor(), offset);
                }
                self.editing.reset_selection();
            }
            Typed::Key {
                code,
                letter,
                flags,
            } => {
                let edit = &mut self.editor.edit;
                match navigation(code) {
                    Some("escape") if edit.marked().is_some() => {
                        if !secure && edit.preedit_replaces_selection() {
                            edit.undo();
                        } else {
                            edit.cancel();
                        }
                        self.editing.reset_selection();
                        return Ok(out);
                    }
                    Some("escape") => {
                        out.left = true;
                        return Ok(out);
                    }
                    Some("return") => {
                        edit.unmark(rules)?;
                        if edit.multiline && flags & (SHIFT | OPTION) != 0 && flags & COMMAND == 0 {
                            edit.replace(rules, "\n", EditKind::Typing)?;
                        } else {
                            out.returned = true;
                        }
                        self.editing.reset_selection();
                        return Ok(out);
                    }
                    _ => {}
                }
                let Some(command) = editor_command(system, code, letter, flags) else {
                    out.handled = false;
                    return Ok(out);
                };
                let single = !edit.multiline;
                if command == "insertTab:" {
                    out.handled = false;
                    return Ok(out);
                }
                if single && matches!(command, "moveUp:" | "moveDown:") {
                    edit.unmark(rules)?;
                    let to = if command == "moveUp:" {
                        0
                    } else {
                        edit.length()
                    };
                    edit.select(to, to);
                    self.editing.reset_selection();
                    return Ok(out);
                }
                if matches!(command, "copy:" | "cut:") {
                    edit.unmark(rules)?;
                    if !secret && flags & COMMAND != 0 && !edit.selection().is_empty() {
                        out.copied = Some(edit.selected().to_owned());
                        if command == "cut:" {
                            edit.replace(rules, "", EditKind::Other)?;
                            self.editing.reset_selection();
                        }
                    }
                    return Ok(out);
                }
                let hidden;
                let geometry = if secure {
                    hidden = Rows {
                        rows: vec![Row { units: 0..edit.length(), ..Default::default() }],
                        ..Default::default()
                    };
                    &hidden
                } else {
                    rows
                };
                let context = Context {
                    rules,
                    geometry,
                    permissions: Permissions {
                        editable: true,
                        exports: !secret,
                        imports: true,
                    },
                    session: self.editor.session,
                    revision: 0,
                };
                out.handled = self.editing.perform(edit, &context, command)? != Answer::Pass;
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::{InstanceId, Point, Row, Rows, System, Typed, Typing, COMMAND};
    use crate::controls::characters::AsciiCharacters;
    use crate::controls::caret_places::{CaretPlaces, Letter};
    use crate::model::Frame;
    use std::ops::Range;

    #[test]
    fn a_triple_click_selects_the_whole_field_or_the_paragraph_with_its_line_break() {
        for system in [System::Linux, System::Windows] {
            for (text, multiline, offset, selected) in [
                ("one two, three", false, 5, "one two, three"),
                ("one two\nthree four\nfive six", true, 10, "three four\n"),
                ("one\r\ntwo\r\nthree", true, 8, "two\r\n"),
                ("one\ntwo three", true, 6, "two three"),
            ] {
                let mut field = Typing::new(InstanceId(1), text, multiline, 0, system);
                let mut apply = |input| field.apply(&AsciiCharacters, &Rows::default(), system, input).unwrap();
                apply(Typed::Caret { offset, clicks: 3 });
                let copy = Typed::Key { code: 8, letter: Some("c"), flags: COMMAND };
                assert_eq!(apply(copy).copied.as_deref(), Some(selected));
            }
        }
    }

    #[test]
    fn holding_the_second_press_extends_the_selection_by_word_in_both_directions() {
        for system in [System::Linux, System::Windows] {
            let mut field = Typing::new(InstanceId(1), "one two three four", false, 0, system);
            field.drag.press(None, true, 1.);
            let mut apply = |input| field.apply(&AsciiCharacters, &Rows::default(), system, input).unwrap();
            apply(Typed::Caret { offset: 5, clicks: 2 });
            let copy = Typed::Key { code: 8, letter: Some("c"), flags: COMMAND };
            for (offset, selected) in [(5, "two"), (9, "two three"), (6, "two"), (1, "one two"), (17, "two three four")] {
                apply(Typed::Reach(offset));
                assert_eq!(apply(copy).copied.as_deref(), Some(selected));
            }
            field.drag.release();
            field.apply(&AsciiCharacters, &Rows::default(), system, Typed::Text("X")).unwrap();
            assert_eq!(field.editor.edit.text(), "one X");
        }
    }

    #[test]
    fn dragging_after_an_edit_selects_the_union_of_the_pressed_and_current_words() {
        for system in [System::Linux, System::Windows] {
            for (press, text, reach, expected) in [(3, "X", 4, (7, 0)), (1, "x y", 0, (0, 3))] {
                let mut field = Typing::new(InstanceId(1), "one two", false, 0, system);
                field.drag.press(None, true, 1.);
                for input in [Typed::Caret { offset: press, clicks: 2 }, Typed::Text(text), Typed::Reach(reach)] {
                    field.apply(&AsciiCharacters, &Rows::default(), system, input).unwrap();
                }
                let edit = &field.editor.edit;
                assert_eq!((edit.anchor(), edit.caret()), expected);
            }
        }
    }

    #[test]
    fn holding_the_third_press_extends_the_selection_by_paragraph_in_both_directions() {
        for system in [System::Linux, System::Windows] {
            let mut field = Typing::new(InstanceId(1), "one two\nthree four\nfive six", true, 0, system);
            field.drag.press(None, true, 1.);
            let mut apply = |input| {
                field.apply(&AsciiCharacters, &Rows::default(), system, input).unwrap();
                (field.editor.edit.anchor(), field.editor.edit.caret())
            };
            assert_eq!(apply(Typed::Caret { offset: 10, clicks: 3 }), (8, 19));
            assert_eq!(apply(Typed::Reach(21)), (8, 27));
            assert_eq!(apply(Typed::Reach(2)), (19, 0));
            assert_eq!(apply(Typed::Reach(15)), (8, 19));
            field.drag.release();
            field.apply(&AsciiCharacters, &Rows::default(), system, Typed::Reach(15)).unwrap();
            assert_eq!(field.editor.edit.selection(), 8..15);
        }
    }

    #[test]
    fn a_double_click_copies_the_word_and_a_single_click_clears_it() {
        for system in [System::Linux, System::Windows] {
            let mut field = Typing::new(InstanceId(1), "one two, three", false, 0, system);
            let rows = Rows::default();
            let mut apply = |input| field.apply(&AsciiCharacters, &rows, system, input).unwrap();
            let copy = Typed::Key { code: 8, letter: Some("c"), flags: COMMAND };
            for (offset, expected) in [(2, "one"), (3, " "), (6, "two"), (7, ","), (9, "three")] {
                apply(Typed::Caret { offset, clicks: 2 });
                assert_eq!(apply(copy).copied.as_deref(), Some(expected));
                apply(Typed::Caret { offset, clicks: 1 });
                assert_eq!(apply(copy).copied, None);
            }
        }
    }

    #[test]
    fn copy_and_cut_during_composition_follow_the_swift_recording() {
        let swift = include_str!("../../tests/fixtures/composition-clipboard.txt");
        assert_eq!(swift.lines().filter(|line| !line.is_empty()).count(), 25);
        replay_composition(swift);
    }

    #[test]
    fn single_line_vertical_arrows_during_composition_follow_the_swift_recording() {
        let swift = include_str!("../../tests/fixtures/composition-arrows.txt");
        assert_eq!(swift.lines().filter(|line| !line.is_empty()).count(), 18);
        replay_composition(swift);
    }

    fn replay_composition(swift: &str) {
        use crate::controls::{field::tests::FixtureCharacters, keyboard::{CONTROL, SHIFT}};

        let rows = Rows::default();
        for system in [System::Linux, System::Windows, System::Mac] {
            let flags = if system == System::Mac { COMMAND } else { COMMAND | CONTROL };
            for sequence in swift.trim_end().split("\n\n") {
                let mut field = Typing::new(InstanceId(1), "", false, 0, system);
                for line in sequence.lines() {
                    let (step, expected) = line.split_once(" | ").unwrap();
                    let input = match step.split_whitespace().collect::<Vec<_>>().as_slice() {
                        ["mark", text, start, end] => Typed::Marked {
                            text,
                            start: start.parse().unwrap(),
                            end: end.parse().unwrap(),
                        },
                        ["unmark"] => Typed::Unmark,
                        ["up"] => Typed::Key { code: 126, letter: None, flags: 0 },
                        ["down"] => Typed::Key { code: 125, letter: None, flags: 0 },
                        ["copy"] => Typed::Key { code: 8, letter: Some("c"), flags },
                        ["cut"] => Typed::Key { code: 7, letter: Some("x"), flags },
                        ["type", text] => Typed::Text(text),
                        ["undo"] => Typed::Key { code: 6, letter: Some("z"), flags },
                        ["redo"] => Typed::Key { code: 6, letter: Some("z"), flags: flags | SHIFT },
                        _ => panic!("{step}"),
                    };
                    let result = field.apply(&FixtureCharacters, &rows, system, input).unwrap();
                    assert!(result.handled, "{system:?} {line}");
                    let edit = &field.editor.edit;
                    let copied = result.copied.as_deref().unwrap_or("-");
                    let text = if edit.text().is_empty() { "-" } else { edit.text() };
                    let mark = edit.marked().map_or_else(|| "-".into(), |r| format!("{r:?}"));
                    let actual = format!("{copied} | {text} | {}..{} | {mark} | {} | {}",
                        edit.anchor(), edit.caret(), edit.undo_depth(), edit.can_redo());
                    assert_eq!(actual, expected, "{system:?} {step}");
                }
            }
        }
    }

    #[test]
    fn caret_at_uses_the_nearest_prepared_place() {
        let letters = [Letter { start: 0, end: 1, leading: 0., trailing: 10., rtl: false }];
        let row = |units, y, letters: &[Letter]| Row {
            units,
            y,
            height: 20.,
            right_to_left: false,
            places: CaretPlaces::new(letters, false, false),
        };
        let rows = Rows { rows: vec![row(0..1, 0., &letters), row(2..2, 20., &[])], area: Frame { x: 0., y: 0., width: 100., height: 40. } };
        assert_eq!(rows.caret_at(Point { x: 1., y: 10. }), Some(0));
        assert_eq!(rows.caret_at(Point { x: 9., y: 10. }), Some(1));
        assert_eq!([12., 25., 90.].map(|y| rows.caret_at(Point { x: 9., y })), [Some(1), Some(2), Some(2)]);
    }

    #[test]
    fn reaching_moves_the_end_of_the_selection_and_only_typing_brings_the_caret_back_into_sight() {
        use crate::controls::field_drag::FieldHold;
        for system in [System::Linux, System::Windows] {
            let mut field = Typing::new(InstanceId(1), "one two, three", false, 0, system);
            let held = FieldHold { view: Some([24., 0.]), pressed: Some(3.) };
            let key = |code, letter, flags| Typed::Key { code, letter, flags };
            let mut apply = |input| {
                field.drag.press(held.view, true, 3.);
                let copied = field.apply(&AsciiCharacters, &Rows::default(), system, input).unwrap().copied;
                let edit = &field.editor.edit;
                ((edit.anchor(), edit.caret()), copied, field.drag.hold(), field.drag.is_held())
            };
            assert_eq!(apply(Typed::Caret { offset: 4, clicks: 1 }), ((4, 4), None, held, true));
            for offset in [9, 14, 1, 4, 7] {
                assert_eq!(apply(Typed::Reach(offset)), ((4, offset), None, held, true));
            }
            assert_eq!(apply(key(8, Some("c"), COMMAND)), ((4, 7), Some("two".into()), held, true));
            assert_eq!(apply(Typed::Focus(None, None)), ((4, 7), None, held, false));
            let shown = FieldHold::default();
            assert_eq!(apply(Typed::Marked { text: "x", start: 1, end: 1 }).2, shown);
            assert_eq!(apply(Typed::Unmark).2, shown);
            assert_eq!(apply(Typed::Text("2")).2, shown);
            assert_eq!(apply(Typed::Paste("3")).2, shown);
            assert_eq!(apply(key(123, None, 0)).2, shown);
        }
    }

    fn row(units: Range<usize>, y: f64) -> Row {
        let letters: Vec<_> = units.clone().zip(0..).map(|(start, i)| {
            let leading = f64::from(i) * 10.;
            Letter { start, end: start + 1, leading, trailing: leading + 10., rtl: false }
        }).collect();
        Row { units, y, height: 16., right_to_left: false, places: CaretPlaces::new(&letters, false, false) }
    }

    fn rtl_row(units: Range<usize>, continued: bool) -> Row {
        let letters: Vec<_> = units
            .clone()
            .map(|start| {
                let leading = (units.end - start) as f64 * 10.;
                Letter {
                    start,
                    end: start + 1,
                    leading,
                    trailing: leading - 10.,
                    rtl: true,
                }
            })
            .collect();
        Row {
            units,
            right_to_left: true,
            places: CaretPlaces::new(&letters, true, continued),
            ..Row::default()
        }
    }

    #[test]
    fn arrows_cross_paragraphs_at_the_visual_edge() {
        let rules = super::Segmented { clusters: |s| s.char_indices().map(|(i, c)| i + c.len_utf8()).collect(), words: |_| vec![] };
        for (text, lines, next, back) in [
            (
                "abc\nאבג",
                vec![row(0..3, 0.), rtl_row(4..7, false)],
                124,
                123,
            ),
            (
                "אבג\nabc",
                vec![rtl_row(0..3, false), row(4..7, 16.)],
                123,
                124,
            ),
        ] {
            let rows = Rows {
                rows: lines,
                ..Rows::default()
            };
            for system in [System::Linux, System::Windows] {
                let mut field = Typing::new(InstanceId(1), text, true, 0, system);
                let start = Typed::Caret {
                    offset: 3,
                    clicks: 1,
                };
                field.apply(&rules, &rows, system, start).unwrap();
                let trace = [next, next, next, next, next, back, back, back, back].map(|code| {
                    let key = Typed::Key {
                        code,
                        letter: None,
                        flags: 0,
                    };
                    field.apply(&rules, &rows, system, key).unwrap();
                    field.editor.edit.caret()
                });
                assert_eq!(trace, [7, 6, 5, 4, 4, 5, 6, 7, 3]);
            }
        }
    }

    #[test]
    fn shift_right_enters_a_wrapped_rtl_paragraph_on_its_last_line() {
        let rules = super::Segmented { clusters: |s| s.char_indices().map(|(i, c)| i + c.len_utf8()).collect(), words: |_| vec![] };
        let rows = Rows {
            rows: vec![row(0..3, 0.), rtl_row(4..7, true), rtl_row(7..10, false)],
            ..Rows::default()
        };
        let system = System::Linux;
        let mut field = Typing::new(InstanceId(1), "abc\nאבגדהו", true, 0, system);
        let start = Typed::Caret {
            offset: 3,
            clicks: 1,
        };
        field.apply(&rules, &rows, system, start).unwrap();
        let right = Typed::Key {
            code: 124,
            letter: None,
            flags: super::SHIFT,
        };
        for end in [10, 9, 8, 7, 6, 5, 4, 4] {
            field.apply(&rules, &rows, system, right).unwrap();
            assert_eq!(field.editor.edit.selection(), 3..end);
        }
    }

    #[test]
    fn the_caret_stays_at_the_end_of_a_wrapped_line_and_pages_go_by_whole_lines() {
        let key = |code| Typed::Key { code, letter: None, flags: 0 };
        let (up, down, home, end, left) = (key(116), key(121), key(115), key(119), key(123));
        let area = Frame { x: 0., y: 100., width: 60., height: 47. };
        let rows = (0..8).map(|i| row(i * 5..i * 5 + 5, 100. + i as f64 * 15.)).collect();
        let rows = Rows { rows, area };
        for system in [System::Linux, System::Windows] {
            let mut field = Typing::new(InstanceId(1), &"abcd ".repeat(8), true, 0, system);
            field.apply(&AsciiCharacters, &rows, system, Typed::Caret { offset: 37, clicks: 1 }).unwrap();
            for (input, caret, place) in [
                (end, 40, [50., 205.]),
                (home, 35, [0., 205.]),
                (up, 25, [0., 175.]),
                (end, 30, [50., 175.]),
                (left, 29, [40., 175.]),
                (up, 19, [40., 145.]),
                (up, 9, [40., 115.]),
                (up, 4, [40., 100.]),
                (end, 5, [50., 100.]),
                (down, 15, [50., 130.]),
                (Typed::Text(""), 15, [0., 145.]),
            ] {
                field.apply(&AsciiCharacters, &rows, system, input).unwrap();
                field.keep_side();
                let edit = &field.editor.edit;
                let Frame { x, y, .. } = rows.place(super::Caret { index: edit.caret(), upstream: edit.upstream });
                assert_eq!((edit.caret(), [x, y]), (caret, place), "{system:?} {input:?}");
            }
        }
    }

    #[test]
    fn collapsing_a_vertical_selection_moves_from_the_column_of_its_near_edge() {
        let rows = Rows {
            rows: vec![row(0..6, 0.), row(7..8, 16.), row(9..15, 32.)],
            ..Rows::default()
        };
        for system in [System::Linux, System::Windows] {
            for (start, toward, away, far, expected) in
                [(5, 125, 126, 14, 1), (14, 126, 125, 5, 10)]
            {
                let mut field = Typing::new(InstanceId(1), "abcdef\nx\nabcdef", true, 0, system);
                let key = |code, flags| Typed::Key {
                    code,
                    letter: None,
                    flags,
                };
                let mut apply = |input| {
                    field.apply(&AsciiCharacters, &rows, system, input).unwrap();
                    field.editor.edit.caret()
                };
                apply(Typed::Caret {
                    offset: start,
                    clicks: 1,
                });
                assert_eq!(apply(key(toward, 0)), 8);
                assert_eq!(apply(key(toward, super::SHIFT)), far);
                assert_eq!(apply(key(away, 0)), expected);
                apply(Typed::Text("!"));
                assert_eq!(field.editor.edit.text().find('!'), Some(expected));
            }
        }
    }

    #[test]
    fn the_place_of_text_is_its_line_inside_the_field() {
        let area = Frame { x: 5., y: 4., width: 30., height: 26. };
        let rows = Rows { rows: vec![row(0..5, 0.), row(6..8, 16.)], area };
        for (units, upstream, [x, y, width, height]) in [
            (1..3, false, [10., 4., 20., 12.]),
            (0..1, false, [5., 4., 5., 12.]),
            (3..8, false, [30., 4., 5., 12.]),
            (6..8, false, [5., 16., 15., 14.]),
            (7..7, false, [10., 16., 1., 14.]),
            (9..9, false, [20., 16., 1., 14.]),
            (2..2, true, [20., 4., 1., 12.]),
        ] {
            assert_eq!(rows.frame(units.clone(), upstream), Frame { x, y, width, height }, "{units:?}");
        }
    }

    #[test]
    fn an_input_method_replaces_selects_and_commits_ranges() {
        let mut field = Typing::new(InstanceId(1), "abc", false, 0, System::Linux);
        let rows = Rows::default();
        let undo = Typed::Key { code: 6, letter: Some("z"), flags: COMMAND };
        for (input, text, selection, marked) in [
            (Typed::Replace { range: [1, 2], text: "xy", marked: None }, "axyc", 3..3, None),
            (Typed::Replace { range: [1, 3], text: "nih", marked: Some([1, 3]) }, "anihc", 2..4, Some(1..4)),
            (Typed::Replace { range: [1, 4], text: "n", marked: Some([1, 1]) }, "anc", 2..2, Some(1..2)),
            (Typed::Focus(None, None), "anc", 2..2, None),
            (Typed::Select([0, 2]), "anc", 0..2, None),
            (undo, "axyc", 3..3, None),
        ] {
            field.apply(&AsciiCharacters, &rows, System::Linux, input).unwrap();
            let edit = &field.editor.edit;
            assert_eq!((edit.text(), edit.selection(), edit.marked()), (text, selection, marked), "{input:?}");
        }
    }

    #[test]
    fn dragging_the_selection_moves_the_text_once_and_can_be_undone() {
        use super::Press;
        for system in [System::Linux, System::Windows] {
            let area = Frame { x: 0., y: 0., width: 130., height: 24. };
            let rows = Rows { rows: vec![row(0..10, 0.)], area };
            for (selected, first, to, flags, expected) in [
                ([0, 5], 1, 10, 0, " betaalpha"),
                ([6, 10], 7, 0, 0, "betaalpha "),
                ([0, 5], 1, 8, 0, " bealphata"),
                ([5, 0], 1, 10, COMMAND, "alpha betaalpha"),
            ] {
                let mut field = Typing::new(InstanceId(1), "alpha beta", false, 0, system);
                let start = Point { x: first as f64 * 10., y: 10. };
                let press = Press { point: start, clicks: 1, extends: false };
                let point = Point { x: to as f64 * 10., y: 10. };
                field.apply(&AsciiCharacters, &rows, system, Typed::Select(selected)).unwrap();
                assert!(field.hold_selection(press, first, &rows));
                assert!(field.lift_text(point));
                assert_eq!(field.editor.edit.text(), "alpha beta");
                field.apply(&AsciiCharacters, &rows, system, Typed::Drop { point, offset: Some(to), flags }).unwrap();
                assert_eq!(field.editor.edit.text(), expected);
                assert_eq!(field.editor.edit.undo_depth(), 1);
                field.apply(&AsciiCharacters, &rows, system, Typed::Key { code: 6, letter: Some("z"), flags: COMMAND }).unwrap();
                assert_eq!(field.editor.edit.text(), "alpha beta");
            }
        }
    }

    #[test]
    fn a_field_move_leaves_selection_gestures_and_secret_text_alone() {
        use super::Press;
        for system in [System::Linux, System::Windows] {
            let area = Frame { x: 0., y: 0., width: 130., height: 24. };
            let rows = Rows { rows: vec![row(0..10, 0.)], area };
            let press = Press { point: Point { x: 12., y: 10. }, clicks: 1, extends: false };
            let mut field = Typing::new(InstanceId(1), "alpha beta", false, 0, system);
            let select = Typed::Select([0, 5]);
            let mut secret = Typing::field(InstanceId(2), "alpha beta", false, 0, system, true);
            secret.apply(&AsciiCharacters, &rows, system, select).unwrap();
            assert!(!secret.hold_selection(press, 1, &rows));
            assert!(!field.hold_selection(press, 1, &rows));
            field.apply(&AsciiCharacters, &rows, system, select).unwrap();
            assert!(!field.hold_selection(Press { extends: true, ..press }, 1, &rows));
            assert!(!field.hold_selection(Press { clicks: 2, ..press }, 1, &rows));
            assert!(!field.hold_selection(Press { point: Point { x: 99., y: 10. }, ..press }, 10, &rows));
            assert!(field.hold_selection(press, 1, &rows));
            let point = Point { x: 13., y: 10. };
            assert!(field.lift_text(point));
            field.apply(&AsciiCharacters, &rows, system, Typed::Drop { point, offset: Some(2), flags: 0 }).unwrap();
            assert_eq!(field.editor.edit.selection(), 1..1);
            field.apply(&AsciiCharacters, &rows, system, select).unwrap();
            assert!(field.hold_selection(press, 1, &rows));
            assert!(field.lift_text(Point { x: 99., y: 10. }));
            let escape = Typed::Key { code: 53, letter: None, flags: 0 };
            assert!(!field.apply(&AsciiCharacters, &rows, system, escape).unwrap().left);
            field.apply(&AsciiCharacters, &rows, system, Typed::Drop { point, offset: Some(10), flags: 0 }).unwrap();
            assert!(!field.holds_text());
            assert_eq!(field.editor.edit.selected(), "alpha");
            assert_eq!(field.editor.edit.undo_depth(), 0);
        }
    }

    #[test]
    fn a_private_text_shown_in_clear_is_edited_by_its_letters_and_never_leaves_the_field() {
        use super::{OPTION, Press};
        for system in [System::Linux, System::Windows] {
            let area = Frame { x: 0., y: 0., width: 130., height: 24. };
            let rows = Rows { rows: vec![row(0..10, 0.)], area };
            let press = Press { point: Point { x: 12., y: 10. }, clicks: 1, extends: false };
            let point = Point { x: 99., y: 10. };
            let command = |code, letter| Typed::Key { code, letter: Some(letter), flags: COMMAND };
            let mut field = Typing::new(InstanceId(1), "alpha beta", false, 0, system);
            field.apply(&AsciiCharacters, &rows, system, Typed::Select([0, 5])).unwrap();
            assert!(field.hold_selection(press, 1, &rows) && field.lift_text(point));
            field.secret = true;
            field.apply(&AsciiCharacters, &rows, system, Typed::Drop { point, offset: Some(10), flags: 0 }).unwrap();
            assert!(!field.hold_selection(press, 1, &rows));
            for input in [command(8, "c"), command(7, "x"), Typed::Marked { text: "m", start: 1, end: 1 }, Typed::Replace { range: [0, 1], text: "m", marked: Some([1, 1]) }] {
                let out = field.apply(&AsciiCharacters, &rows, system, input).unwrap();
                assert_eq!((out.handled, out.copied), (true, None), "{input:?}");
            }
            assert_eq!((field.editor.edit.text(), field.editor.edit.selection(), field.editor.edit.marked()), ("alpha beta", 0..5, None));
            for (secure, caret) in [(false, 6), (true, 0)] {
                let mut field = Typing::field(InstanceId(1), "alpha beta", false, 0, system, secure);
                field.secret = true;
                field.apply(&AsciiCharacters, &rows, system, Typed::Key { code: 123, letter: None, flags: OPTION }).unwrap();
                assert_eq!(field.editor.edit.caret(), caret);
            }
            field.secret = false;
            assert_eq!(field.apply(&AsciiCharacters, &rows, system, command(8, "c")).unwrap().copied.as_deref(), Some("alpha"));
        }
    }

    #[test]
    fn cut_resets_saved_vertical_goal_column() {
        let mut field = Typing::new(InstanceId(1), "ab\nabcdef\nmnopqr", true, 0, System::Linux);
        field.editor.edit.select(8, 8);
        let before = Rows {
            rows: vec![row(0..2, 0.), row(3..9, 16.), row(10..16, 32.)],
            area: Frame { x: 0., y: 0., width: 100., height: 48. },
        };
        let up = Typed::Key { code: 126, letter: None, flags: crate::controls::keyboard::SHIFT };
        let cut = Typed::Key { code: 7, letter: Some("x"), flags: COMMAND };
        let down = Typed::Key { code: 125, letter: None, flags: 0 };
        field.apply(&AsciiCharacters, &before, System::Linux, up).unwrap();
        assert_eq!(field.editor.edit.selection(), 2..8);
        let out = field.apply(&AsciiCharacters, &before, System::Linux, cut).unwrap();
        assert_eq!(out.copied.as_deref(), Some("\nabcde"));
        assert_eq!(field.editor.edit.text(), "abf\nmnopqr");
        assert_eq!(field.editor.edit.selection(), 2..2);
        let after = Rows {
            rows: vec![row(0..3, 0.), row(4..10, 16.)],
            area: Frame { x: 0., y: 0., width: 100., height: 32. },
        };
        field.apply(&AsciiCharacters, &after, System::Linux, down).unwrap();
        assert_eq!(field.editor.edit.selection(), 6..6);
    }

}
