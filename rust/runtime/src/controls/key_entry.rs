use super::{
    Point,
    characters::{Characters, Clusters},
    field::FieldError,
    input_keys::navigation,
    keyboard::{COMMAND, OPTION, SHIFT},
};
use crate::{
    model::Value,
    session::Input,
    values::{Result as ValueResult, Values},
};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action<'a> {
    Ignored,
    Interpret,
    Pass,
    Submit,
    MoveFocus(bool),
    Command(&'static str, bool),
    Text(&'static str, &'a str),
    Focus(bool),
    Select(usize, usize),
    Pointer {
        kind: &'a str,
        at: Point,
        clicks: i64,
        shift: bool,
        was_focused: bool,
    },
}

impl<'a> Action<'a> {
    pub fn with_record<T>(self, send: impl FnOnce(Input<'_>) -> T) -> Option<T> {
        use Input::*;
        Some(match self {
            Self::Command(name, shift) => send(Record(&[
                ("kind", Text("command")),
                ("name", Text(name)),
                ("shift", Bool(shift)),
            ])),
            Self::Text(kind, text) => send(Record(&[("kind", Text(kind)), ("text", Text(text))])),
            Self::Focus(focused) => send(Record(&[
                ("kind", Text("focus")),
                ("focused", Bool(focused)),
            ])),
            Self::Select(start, end) => send(Record(&[
                ("kind", Text("select")),
                ("start", Int(start as i64)),
                ("end", Int(end as i64)),
            ])),
            Self::Pointer {
                kind,
                at,
                clicks,
                shift,
                was_focused,
            } => send(Record(&[
                ("kind", Text(kind)),
                ("x", Double(at.x)),
                ("y", Double(at.y)),
                ("clicks", Int(clicks)),
                ("shift", Bool(shift)),
                ("wasFocused", Bool(was_focused)),
            ])),
            _ => return None,
        })
    }
}

pub fn binding(name: &str) -> Action<'static> {
    use Action::*;
    let shifted = name.strip_suffix("AndModifySelection:");
    let Some(base) = shifted.or_else(|| name.strip_suffix(':')) else {
        return Ignored;
    };
    let command = |name| Command(name, shifted.is_some());
    match base {
        "insertNewline" | "insertLineBreak" | "insertNewlineIgnoringFieldEditor" => Submit,
        "insertTab" | "insertTabIgnoringFieldEditor" => MoveFocus(true),
        "insertBacktab" => MoveFocus(false),
        "selectAll" => Command("selectAll", false),
        "cancelOperation" => Pass,
        "deleteBackward" | "deleteBackwardByDecomposingPreviousCharacter" => {
            command("deleteBackward")
        }
        "deleteForward" => command("deleteForward"),
        "deleteWordBackward" | "deleteToBeginningOfLine" | "deleteToBeginningOfParagraph" => {
            command("deleteToStart")
        }
        "deleteWordForward" | "deleteToEndOfLine" | "deleteToEndOfParagraph" => {
            command("deleteToEnd")
        }
        "moveLeft" | "moveBackward" => command("left"),
        "moveRight" | "moveForward" => command("right"),
        "moveUp"
        | "moveWordLeft"
        | "moveWordBackward"
        | "moveToBeginningOfLine"
        | "moveToLeftEndOfLine"
        | "moveToBeginningOfParagraph"
        | "moveParagraphBackward"
        | "moveToBeginningOfDocument"
        | "scrollToBeginningOfDocument" => command("home"),
        "moveDown"
        | "moveWordRight"
        | "moveWordForward"
        | "moveToEndOfLine"
        | "moveToRightEndOfLine"
        | "moveToEndOfParagraph"
        | "moveParagraphForward"
        | "moveToEndOfDocument"
        | "scrollToEndOfDocument" => command("end"),
        _ => Ignored,
    }
}

pub fn desktop_key(name: &str, flags: u32) -> Action<'static> {
    use Action::*;
    let (far, shift) = (flags & (OPTION | COMMAND) != 0, flags & SHIFT != 0);
    match name {
        "return" => Submit,
        "escape" => Pass,
        "delete" => Command(if far { "deleteToStart" } else { "deleteBackward" }, false),
        "forwardDelete" => Command(if far { "deleteToEnd" } else { "deleteForward" }, false),
        "left" => Command(if far { "home" } else { "left" }, shift),
        "right" => Command(if far { "end" } else { "right" }, shift),
        "home" | "up" => Command("home", shift),
        "end" | "down" => Command("end", shift),
        "a" => Command("selectAll", false),
        "x" => Command("cut", false),
        _ => Ignored,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub text: bool,
    pub selection: bool,
}
impl Change {
    pub fn post(self, mut notify: impl FnMut(&'static str)) {
        if self.text {
            notify("value")
        }
        if self.text || self.selection {
            notify("selection")
        }
    }
}
pub fn markers(values: Values<'_>, value: Value) -> ValueResult<[i64; 2]> {
    let Value::List(list) = value else {
        return Ok([0; 2]);
    };
    let items = values.list(list)?;
    let Some(first) = items.first().and_then(|&v| values.integer(v)) else {
        return Ok([0; 2]);
    };
    Ok([
        first,
        items
            .get(1)
            .and_then(|&v| values.integer(v))
            .unwrap_or(first),
    ])
}

#[derive(Clone, Copy, Default)]
pub struct Style<'a> {
    pub text: &'a str,
    pub markers: [i64; 2],
    pub label: &'a str,
    pub spoken: &'a str,
    pub locked: bool,
}

#[derive(Default)]
pub struct Entry {
    text: String,
    bounds: Vec<(usize, usize)>,
    selection: Range<usize>,
    label: String,
    spoken: String,
    pub locked: bool,
}

fn replace(current: &mut String, text: &str) {
    if current != text {
        current.clear();
        current.push_str(text)
    }
}

impl Entry {
    pub fn show(
        &mut self,
        rules: &impl Characters,
        style: Style<'_>,
    ) -> Result<Change, FieldError> {
        let text = style.text != self.text;
        if text {
            let clusters = Clusters::new(rules, style.text)?;
            self.bounds.clear();
            if !style.text.is_ascii() || style.text.contains("\r\n") {
                let (mut byte, mut unit) = (0, 0);
                self.bounds.push((0, 0));
                for (s, _) in clusters {
                    byte += s.len();
                    unit += s.encode_utf16().count();
                    self.bounds.push((byte, unit));
                }
            }
            replace(&mut self.text, style.text);
        }
        let count = self.count();
        let [a, b] = style.markers.map(|n| (n.max(0) as usize).min(count));
        let next = a.min(b)..a.max(b);
        let selection = self.selection != next;
        self.selection = next;
        self.locked = style.locked;
        replace(&mut self.label, style.label);
        replace(&mut self.spoken, style.spoken);
        Ok(Change { text, selection })
    }
    pub fn label(&self) -> Option<&str> {
        (!self.label.is_empty()).then_some(&self.label)
    }
    pub fn spoken(&self) -> Option<&str> {
        (!self.spoken.is_empty()).then_some(&self.spoken)
    }
    pub fn selection(&self) -> Range<usize> {
        self.selection.clone()
    }
    fn count(&self) -> usize {
        self.bounds.len().checked_sub(1).unwrap_or(self.text.len())
    }
    fn bound(&self, i: usize) -> (usize, usize) {
        let i = i.min(self.count());
        self.bounds.get(i).copied().unwrap_or((i, i))
    }
    pub fn selected(&self) -> &str {
        &self.text[self.bound(self.selection.start).0..self.bound(self.selection.end).0]
    }
    pub fn units(&self, range: Range<usize>) -> Range<usize> {
        self.bound(range.start).1..self.bound(range.end).1
    }
    pub fn full_range(&self) -> Range<usize> {
        0..self.bound(self.count()).1
    }
    pub fn substring(&self, range: Range<usize>) -> String {
        char::decode_utf16(self.text.encode_utf16().skip(range.start).take(range.len()))
            .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect()
    }
    pub fn character_range(&self, location: i64, length: i64) -> Range<usize> {
        let limit = self.full_range().end;
        let lower = (location.max(0) as usize).min(limit);
        let upper = (location.saturating_add(length).max(0) as usize).clamp(lower, limit);
        if self.bounds.is_empty() {
            return lower..upper;
        }
        let at = |v| self.bounds.binary_search_by_key(&v, |&(_, u)| u);
        let from = at(lower).unwrap_or(0);
        from..at(upper).unwrap_or_else(|_| self.count()).max(from)
    }
    pub fn key(&self, code: u16, shift: bool, busy: bool) -> Action<'static> {
        use Action::*;
        if code == 48 {
            return MoveFocus(!shift);
        }
        if self.locked || busy {
            return Ignored;
        }
        match navigation(code) {
            Some(name @ ("home" | "end")) => Command(name, shift),
            _ => Interpret,
        }
    }
    pub fn action<'a>(&self, action: Action<'a>, busy: bool) -> Action<'a> {
        use Action::*;
        match action {
            MoveFocus(_) | Pass | Focus(_) => action,
            _ if self.locked || busy => Ignored,
            Command("cut", _) if self.selection.is_empty() => Ignored,
            Text("insert", "") => Ignored,
            _ => action,
        }
    }
    pub fn paste<'a>(&self, busy: bool, read: impl FnOnce() -> Option<&'a str>) -> Action<'a> {
        if !self.locked
            && !busy
            && let Some(text) = read()
        {
            return Action::Text("paste", text);
        }
        Action::Ignored
    }
    pub fn select(&self, location: i64, length: i64, busy: bool) -> Action<'static> {
        let r = self.character_range(location, length);
        self.action(Action::Select(r.start, r.end), busy)
    }
    pub fn validates(&self, name: &str, busy: bool, has_text: impl FnOnce() -> bool) -> bool {
        let allowed = !self.locked && !busy;
        match name {
            "copy:" => !self.selection.is_empty(),
            "cut:" => allowed && !self.selection.is_empty(),
            "paste:" => allowed && has_text(),
            "selectAll:" => allowed && !self.text.is_empty(),
            _ => true,
        }
    }
}

#[cfg(test)]
#[path = "key_entry_tests.rs"]
mod tests;

pub fn can_focus(accepts: bool, preview: bool) -> bool {
    accepts && !preview
}

pub fn route(binding: &str, perform: impl FnOnce(&str) -> bool, forward: impl FnOnce()) {
    if !perform(binding) {
        forward()
    }
}

impl Entry {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn copied(&self) -> Option<String> {
        Some(self.selected().to_owned()).filter(|text| !text.is_empty())
    }

    pub fn copy(&self, write: impl FnOnce(&str)) {
        let selected = self.selected();
        if !selected.is_empty() {
            write(selected)
        }
    }
    pub fn cut(&self, busy: bool, write: impl FnOnce(&str), finish: impl FnOnce(Action<'static>)) {
        let command = self.action(Action::Command("cut", false), busy);
        if command != Action::Ignored {
            self.copy(write);
            finish(command);
        }
    }
}
