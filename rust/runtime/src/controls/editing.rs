use super::{
    Point,
    characters::{Characters, WordMap},
    clipboard::{Clipboard, ClipboardCall, Command, Permissions},
    field::{EditKind, FieldError, TextEdit},
};
use crate::model::{ActionId, Frame};
use std::ops::Range;

#[derive(Clone, Copy, Debug, Default)]
pub struct FieldActions {
    pub plain: bool,
    pub line_limit: i64,
    pub secure: bool,
    pub secret: bool,
    pub tap: Option<ActionId>,
    pub remove: Option<ActionId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Pass,
    Handled,
    Newline,
    Remove(ActionId),
    SubmitSecret,
    Submit(ActionId),
}

impl FieldActions {
    pub fn takes_lines(self) -> bool {
        self.plain && self.line_limit >= 2 && !self.secure
    }
    pub fn step(self, selector: &str, breaks_line: bool, empty: impl FnOnce() -> bool) -> Step {
        match selector {
            "deleteBackward:" => match self.remove {
                Some(id) if empty() => Step::Remove(id),
                _ => Step::Pass,
            },
            "insertNewline:" if breaks_line && self.takes_lines() => Step::Newline,
            "insertNewline:" if self.secret => Step::SubmitSecret,
            "insertNewline:" => self.tap.map_or(Step::Handled, Step::Submit),
            _ => Step::Pass,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Selection,
    Character,
    Word,
    Line,
    Paragraph,
}

pub fn key_name(selector: &str) -> Option<&'static str> {
    field_key_name(selector)?.to_str().ok()
}

pub fn field_key_name(selector: &str) -> Option<&'static std::ffi::CStr> {
    Some(match selector {
        "moveUp:" => c"up",
        "moveDown:" => c"down",
        "insertTab:" | "insertBacktab:" => c"tab",
        "scrollPageUp:" | "pageUp:" => c"pageUp",
        "scrollPageDown:" | "pageDown:" => c"pageDown",
        "cancelOperation:" => c"escape",
        _ => return None,
    })
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Caret {
    pub index: usize,
    pub upstream: bool,
}

#[derive(Clone, Copy)]
pub struct PageMetrics {
    pub used_height: f64,
    pub visible_height: f64,
    pub line_height: f64,
}

pub trait TextGeometry {
    fn right_to_left(&self, at: usize) -> bool;
    fn visual_step(&self, from: Caret, right: bool) -> Option<Caret>;
    fn across_lines(&self, _from: Caret, _right: bool, _text: &str) -> Option<Caret> {
        None
    }
    fn line(&self, at: Caret) -> Range<usize>;
    fn caret(&self, at: Caret) -> Frame;
    fn closest(&self, point: Point) -> Caret;
    fn metrics(&self) -> PageMetrics;
}

#[derive(Default)]
pub struct Editing {
    pub windows: bool,
    pub mac: bool,
    pub field: bool,
    pub secure: bool,
    pub clipboard: Clipboard,
    words: WordMap,
    upstream: Option<usize>,
    goal: Option<Point>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    Pass,
    Handled,
    Clipboard(ClipboardCall),
}

pub struct Context<'a, C, G> {
    pub rules: &'a C,
    pub geometry: &'a G,
    pub permissions: Permissions,
    pub session: u64,
    pub revision: u64,
}

fn paragraph(text: &str, at: usize) -> (usize, usize, usize) {
    let mut start = 0;
    let mut index = 0;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        let end = index;
        index += ch.len_utf16();
        if matches!(ch, '\n' | '\r' | '\u{2029}') {
            if ch == '\r' && chars.next_if_eq(&'\n').is_some() {
                index += 1;
            }
            if index > at {
                return (start, end.max(at), index);
            }
            start = index;
        }
    }
    (start, index, index)
}

fn lines_per_page(metrics: PageMetrics) -> i64 {
    let lines = (metrics.visible_height / super::swift_max(1., metrics.line_height)).floor();
    if lines.is_finite() && lines < i64::MAX as f64 {
        (lines as i64).max(2) - 1
    } else {
        1
    }
}

impl Editing {
    pub(super) fn click_range(&mut self, edit: &TextEdit, rules: &impl Characters, offset: usize, clicks: i64) -> Result<Range<usize>, FieldError> {
        if clicks < 2 {
            return Ok(offset..offset);
        }
        if clicks == 2 && !self.secure {
            self.words.update_dictionary(rules, edit.text())?;
            return Ok(self.words.dictionary_word(offset));
        }
        if self.secure || !edit.multiline {
            return Ok(0..edit.length());
        }
        let (start, _, end) = paragraph(edit.text(), offset);
        Ok(start..end)
    }

    pub(super) fn set_caret(&mut self, caret: Caret) {
        self.upstream = caret.upstream.then_some(caret.index);
        self.goal = None;
    }

    pub fn reset_selection(&mut self) {
        self.set_caret(Caret::default());
    }

    pub fn caret(&self, edit: &TextEdit) -> Caret {
        Caret {
            index: edit.caret(),
            upstream: self.upstream == Some(edit.caret()),
        }
    }

    fn vertical(
        &mut self,
        edit: &TextEdit,
        geometry: &impl TextGeometry,
        down: bool,
        page: bool,
        extending: bool,
    ) -> Caret {
        let range = edit.selection();
        let origin = if extending || range.is_empty() {
            edit.caret()
        } else if down {
            range.end
        } else {
            range.start
        };
        if self.field && origin != edit.caret() {
            self.goal = None;
        }
        let caret = geometry.caret(Caret {
            index: origin,
            upstream: self.upstream == Some(origin) && edit.caret() == origin,
        });
        let next = if down {
            caret.y + caret.height + 1.
        } else {
            caret.y - 1.
        };
        let mut point = Point {
            x: self.goal.map_or(caret.x, |p| p.x),
            y: next,
        };
        let metrics = geometry.metrics();
        if page && next >= 0. && next < metrics.used_height {
            let distance = lines_per_page(metrics) as f64 * metrics.line_height;
            let start = self
                .goal
                .filter(|p| p.y >= caret.y && p.y < caret.y + caret.height)
                .map_or(caret.y + caret.height * 0.5, |p| p.y);
            point.y = if down {
                (metrics.used_height - 1.).min(next.max(start + distance))
            } else {
                0_f64.max(next.min(start - distance))
            };
        }
        let leaves = !(0. ..metrics.used_height).contains(&next);
        self.goal = (!self.field || !leaves).then_some(point);
        geometry.closest(point)
    }

    fn target(
        &mut self,
        edit: &TextEdit,
        rules: &impl Characters,
        geometry: &impl TextGeometry,
        name: &str,
        extending: bool,
    ) -> Result<Caret, FieldError> {
        let caret = self.caret(edit);
        let at = caret.index;
        let mut target = Caret::default();
        target.index = match name {
            "Up" | "Down" | "pageUp" | "pageDown" => {
                return Ok(self.vertical(
                    edit,
                    geometry,
                    matches!(name, "Down" | "pageDown"),
                    matches!(name, "pageUp" | "pageDown"),
                    extending,
                ));
            }
            "Left" | "Right" | "Forward" | "Backward" => {
                let visual = matches!(name, "Left" | "Right");
                let forward =
                    matches!(name, "Right" | "Forward") ^ (visual && geometry.right_to_left(at));
                let range = edit.selection();
                if !extending && !range.is_empty() {
                    if forward { range.end } else { range.start }
                } else if visual
                    && let Some(step) = geometry
                        .visual_step(caret, name == "Right")
                        .or_else(|| geometry.across_lines(caret, name == "Right", edit.text()))
                {
                    return Ok(step);
                } else if forward {
                    edit.after(rules, at)?
                } else {
                    edit.before(rules, at)?
                }
            }
            "WordLeft" | "WordBackward" if self.secure => 0,
            "WordRight" | "WordForward" if self.secure => edit.length(),
            "WordLeft" | "WordRight" | "WordForward" | "WordBackward" => {
                let visual = matches!(name, "WordLeft" | "WordRight");
                let forward = matches!(name, "WordRight" | "WordForward")
                    ^ (visual && geometry.right_to_left(at));
                self.words.update_dictionary(rules, edit.text())?;
                self.words.dictionary_step(edit, at, forward, self.windows)
            }
            "ToBeginningOfLine" | "ToEndOfLine" | "ToLeftEndOfLine" | "ToRightEndOfLine" => {
                let end = match name {
                    "ToBeginningOfLine" => false,
                    "ToEndOfLine" => true,
                    _ => (name == "ToRightEndOfLine") != geometry.right_to_left(at),
                };
                let range = edit.selection();
                let line = if self.field && !extending && !range.is_empty() {
                    let index = if end { range.end } else { range.start };
                    geometry.line(Caret {
                        index,
                        upstream: caret.upstream && caret.index == index,
                    })
                } else {
                    geometry.line(caret)
                };
                if !end {
                    line.start
                } else if line.is_empty() || line.end > edit.length() {
                    line.end
                } else {
                    let prefix = &edit.text()[..edit.byte(line.end)];
                    if line.len() >= 2 && prefix.ends_with("\r\n") {
                        line.end - 2
                    } else if prefix.ends_with(super::field_label::LINE_BREAKS) {
                        line.end - 1
                    } else {
                        target.upstream = line.end < edit.length();
                        line.end
                    }
                }
            }
            "ToBeginningOfParagraph" => paragraph(edit.text(), at).0,
            "ToEndOfParagraph" => paragraph(edit.text(), at).1,
            "ParagraphBackward" => paragraph(edit.text(), at.saturating_sub(1)).0,
            "ToNextParagraph" => paragraph(edit.text(), at).2,
            "ParagraphForward" => {
                let (_, end, next) = paragraph(edit.text(), at);
                if end > at {
                    end
                } else {
                    paragraph(edit.text(), next).1
                }
            }
            "ToBeginningOfDocument" => 0,
            "ToEndOfDocument" => edit.length(),
            _ => return Err(FieldError::InvalidRange),
        };
        Ok(target)
    }

    pub fn perform<C: Characters, G: TextGeometry>(
        &mut self,
        edit: &mut TextEdit,
        ctx: &Context<'_, C, G>,
        selector: &str,
    ) -> Result<Answer, FieldError> {
        let Some(base) = selector.strip_suffix(':') else {
            return Ok(Answer::Pass);
        };
        let motion = base.strip_suffix("AndModifySelection").unwrap_or(base);
        let extending = motion != base;
        let rules = ctx.rules;
        let permissions = ctx.permissions;
        let movement = motion.strip_prefix("move").unwrap_or(motion);
        if matches!(
            movement,
            "Left"
                | "Right"
                | "Forward"
                | "Backward"
                | "Up"
                | "Down"
                | "pageUp"
                | "pageDown"
                | "WordLeft"
                | "WordRight"
                | "WordForward"
                | "WordBackward"
                | "ToBeginningOfLine"
                | "ToEndOfLine"
                | "ToLeftEndOfLine"
                | "ToRightEndOfLine"
                | "ToBeginningOfParagraph"
                | "ToEndOfParagraph"
                | "ParagraphBackward"
                | "ToNextParagraph"
                | "ParagraphForward"
                | "ToBeginningOfDocument"
                | "ToEndOfDocument"
        ) && (motion.starts_with("move") || motion.starts_with("page"))
        {
            edit.unmark(rules)?;
            let next = self.target(edit, rules, ctx.geometry, movement, extending)?;
            let anchor = if extending { edit.anchor() } else { next.index };
            edit.select(anchor, next.index);
            self.upstream = next.upstream.then_some(edit.caret());
            if !matches!(movement, "Up" | "Down" | "pageUp" | "pageDown") {
                self.goal = None;
            }
            return Ok(Answer::Handled);
        }
        match selector {
            "selectAll:" => {
                edit.unmark(rules)?;
                edit.select(0, edit.length());
            }
            "copy:" | "cut:" | "paste:" | "pasteAsPlainText:" => {
                let command = match selector {
                    "copy:" => Command::Copy,
                    "cut:" => {
                        if !permissions.editable {
                            return Ok(Answer::Pass);
                        }
                        let was_marked = edit.marked().is_some();
                        edit.unmark(rules)?;
                        if edit.selection().is_empty() && was_marked {
                            return Ok(Answer::Handled);
                        }
                        Command::Cut
                    }
                    _ => Command::Paste,
                };
                let call = self.clipboard.request(
                    command,
                    rules,
                    edit,
                    permissions,
                    ctx.session,
                    ctx.revision,
                )?;
                return Ok(call.map_or(Answer::Pass, Answer::Clipboard));
            }
            "undo:" | "redo:" => {
                if !permissions.editable {
                    return Ok(Answer::Pass);
                }
                if !self.field {
                    edit.unmark(rules)?;
                }
                edit.end_group();
                match selector {
                    "undo:" if edit.revertible() => edit.undo(),
                    "redo:" if edit.can_redo() => edit.redo(),
                    _ => return Ok(Answer::Pass),
                }
            }
            "insertNewline:"
            | "insertLineBreak:"
            | "insertParagraphSeparator:"
            | "insertNewlineIgnoringFieldEditor:"
            | "insertTab:"
            | "insertTabIgnoringFieldEditor:" => {
                if !permissions.editable {
                    return Ok(Answer::Pass);
                }
                let tab = matches!(selector, "insertTab:" | "insertTabIgnoringFieldEditor:");
                edit.replace(rules, if tab { "\t" } else { "\n" }, EditKind::Typing)?;
            }
            _ => {
                let (unit, backward) = match selector {
                    "delete:" => (Unit::Selection, false),
                    "deleteBackward:" => (Unit::Character, true),
                    "deleteBackwardByDecomposingPreviousCharacter:" => (Unit::Character, true),
                    "deleteForward:" => (Unit::Character, false),
                    "deleteWordBackward:" => (Unit::Word, true),
                    "deleteWordForward:" => (Unit::Word, false),
                    "deleteToBeginningOfLine:" => (Unit::Line, true),
                    "deleteToEndOfLine:" => (Unit::Line, false),
                    "deleteToBeginningOfParagraph:" => (Unit::Paragraph, true),
                    "deleteToEndOfParagraph:" => (Unit::Paragraph, false),
                    _ => return Ok(Answer::Pass),
                };
                let (kind, unused) = match unit {
                    Unit::Selection => (EditKind::Other, Answer::Pass),
                    _ => (EditKind::Deleting, Answer::Handled),
                };
                if !permissions.editable {
                    return Ok(unused);
                }
                let was_marked = edit.marked().is_some();
                if self.field && was_marked && backward {
                    edit.cancel();
                    self.reset_selection();
                    return Ok(Answer::Handled);
                }
                edit.unmark(rules)?;
                let mut range = edit.selection();
                if range.is_empty() {
                    let (at, secure) = (edit.caret(), self.secure);
                    let mut to = |name| self.target(edit, rules, ctx.geometry, name, false);
                    let edge = match (unit, backward) {
                        (Unit::Selection, _) if was_marked => return Ok(Answer::Handled),
                        (Unit::Selection, _) => return Ok(unused),
                        (Unit::Character, true) if secure => edit.before(rules, at)?,
                        (Unit::Character, true) => edit.erased_before(rules, at)?,
                        (Unit::Character, false) => to("Forward")?.index,
                        (Unit::Word, true) => to("WordBackward")?.index,
                        (Unit::Word, false) => to("WordForward")?.index,
                        (Unit::Line, true) => to("ToBeginningOfLine")?.index,
                        (Unit::Line, false) => to("ToEndOfLine")?.index,
                        (Unit::Paragraph, true) => to("ToBeginningOfParagraph")?.index,
                        (Unit::Paragraph, false) => to("ToEndOfParagraph")?.index,
                    };
                    let edge = if unit == Unit::Word && !self.mac && !secure {
                        self.words.deletion_edge(at, edge)
                    } else {
                        edge
                    };
                    if edge == at {
                        return Ok(Answer::Handled);
                    }
                    range = at.min(edge)..at.max(edge);
                }
                edit.replace_range(rules, Some(range), "", kind)?;
            }
        }
        self.reset_selection();
        Ok(Answer::Handled)
    }
}

#[cfg(test)]
#[path = "editing_tests.rs"]
mod tests;
