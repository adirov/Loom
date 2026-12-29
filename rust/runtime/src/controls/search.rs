use super::Point;
use crate::model::Frame;
use std::ops::Range;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Search {
    pub focused: bool,
    pub text: bool,
    pub tokens: bool,
    pub loading: bool,
    pub clear_hidden: bool,
    pub bare: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cancellation {
    Clear,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Release {
    Ignore,
    Cancel,
    Focus,
    Refocus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snapshot<'a> {
    pub focused: bool,
    pub query: &'a str,
    pub responder: bool,
}

pub fn query(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || c == '\u{200b}')
}

pub fn single_line(text: &str) -> &str {
    text.trim_matches(['\n', '\r'])
}

pub struct Replacement {
    pub at_start: bool,
    pub blank: bool,
    pub newline: bool,
    pub empty: bool,
}

impl Replacement {
    pub fn new(replacement: Option<&str>, range: Range<usize>, empty: bool) -> Self {
        Self {
            at_start: range == (0..0),
            blank: replacement.is_some_and(|s| query(s).is_empty()),
            newline: replacement.is_some_and(|s| {
                !s.is_empty()
                    && s.chars().all(|c| matches!(c, '\n'..='\r' | '\u{85}' | '\u{2028}' | '\u{2029}'))
            }),
            empty,
        }
    }

    pub fn accepted(self) -> bool {
        !self.newline && !(self.empty && self.at_start && self.blank)
    }
}

pub fn accepts(replacement: Option<&str>, range: Range<usize>, empty: bool) -> bool {
    Replacement::new(replacement, range, empty).accepted()
}

#[derive(Default, Debug)]
pub struct Binding {
    pub text: String,
}

impl Binding {
    pub fn edited(&mut self, text: &str) -> bool {
        if self.text == text {
            return false;
        }
        self.text.clear();
        self.text.push_str(text);
        true
    }

    pub fn received(
        &mut self,
        text: &str,
        field_text: &str,
        focused: bool,
        responder: bool,
    ) -> (bool, bool) {
        if !self.edited(text) {
            return (false, false);
        }
        Self::changes(query(field_text) == text, text.is_empty(), focused, responder)
    }

    pub fn changes(matches: bool, empty: bool, focused: bool, responder: bool) -> (bool, bool) {
        (!matches, empty && !responder && focused)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct CaretMove {
    pub selection: Range<usize>,
    pub anchor: Option<usize>,
    pub head: usize,
}

impl CaretMove {
    pub fn step(command: &str) -> Option<(bool, bool)> {
        match command {
            "moveLeft:" => Some((false, false)),
            "moveRight:" => Some((true, false)),
            "moveLeftAndModifySelection:" => Some((false, true)),
            "moveRightAndModifySelection:" => Some((true, true)),
            _ => None,
        }
    }

    pub fn new(
        selection: Range<usize>,
        anchor: Option<usize>,
        forward: bool,
        extending: bool,
        neighbor: impl FnOnce(usize) -> Option<usize>,
    ) -> Self {
        let fixed = anchor.unwrap_or(if forward {
            selection.start
        } else {
            selection.end
        });
        let moving = if fixed == selection.start {
            selection.end
        } else {
            selection.start
        };
        let head = if !extending && !selection.is_empty() {
            if forward {
                selection.end
            } else {
                selection.start
            }
        } else {
            neighbor(moving).unwrap_or(moving)
        };
        Self {
            head,
            anchor: extending.then_some(fixed),
            selection: if extending {
                fixed.min(head)..fixed.max(head)
            } else {
                head..head
            },
        }
    }
}

fn contains(f: Frame, p: Point) -> bool {
    p.x >= f.x && p.y >= f.y && p.x < f.x + f.width && p.y < f.y + f.height
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum EditorAction {
    Ignore,
    Activate,
    Refocus,
    Clear,
    Dismiss,
    Detach,
}

impl Search {
    pub fn editor_action(self, event: &str, responder: bool) -> EditorAction {
        use EditorAction::*;
        match event {
            "pointer" | "became" if !self.focused => Activate,
            "pointer" if !responder => Refocus,
            "editingBegan" | "accessibility" => Activate,
            "resigned" if self.focused && self.empty() => Dismiss,
            "editingEnded" if self.empty() => Dismiss,
            "windowDetached" if self.empty() => Detach,
            "cancel" if self.cancellation() == Cancellation::Clear => Clear,
            "cancel" => Dismiss,
            _ => Ignore,
        }
    }


    pub fn empty(self) -> bool {
        !self.text && !self.tokens
    }
    pub fn shows_text(self) -> bool {
        self.focused || self.text
    }
    pub fn spinner(self) -> bool {
        self.loading && self.focused && !self.bare
    }
    pub fn clear(self) -> bool {
        self.shows_text() && !self.spinner() && !self.clear_hidden
    }
    pub fn cancellation(self) -> Cancellation {
        if self.text {
            Cancellation::Clear
        } else {
            Cancellation::Close
        }
    }

    pub fn reported(self, text: &str, responder: bool) -> Snapshot<'_> {
        Snapshot {
            focused: self.focused,
            query: if self.focused { query(text) } else { "" },
            responder,
        }
    }

    pub fn presses_clear(self, point: Point, layout: Layout, scale: f64) -> bool {
        self.clear() && contains(layout.clear_zone(scale), point)
    }

    pub fn release(
        self,
        point: Point,
        pressed_clear: bool,
        responder: bool,
        layout: Layout,
        scale: f64,
    ) -> Release {
        if !contains(frame(0., 0., layout.size.x, layout.size.y), point) {
            Release::Ignore
        } else if self.spinner() && contains(layout.spinner(), point)
            || pressed_clear && contains(layout.clear_zone(scale), point)
        {
            Release::Cancel
        } else if !self.focused {
            Release::Focus
        } else if responder {
            Release::Ignore
        } else {
            Release::Refocus
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Layout {
    pub size: Point,
    pub placeholder_size: Point,
    pub image_size: Point,
    pub clear_size: Point,
    pub tokens_width: f64,
    pub left: bool,
    pub bare_insets: Option<(f64, f64)>,
}

fn frame(x: f64, y: f64, width: f64, height: f64) -> Frame {
    Frame {
        x,
        y,
        width,
        height,
    }
}

impl Layout {
    pub fn inset(self) -> f64 {
        25. + self.tokens_width
    }
    pub fn holder(self) -> Frame {
        let width = self.placeholder_size.x + self.inset();
        frame(
            if self.left {
                10.
            } else {
                ((self.size.x - width) / 2.).round()
            },
            ((self.size.y - 21.) / 2.).round(),
            width,
            21.,
        )
    }
    pub fn icon(self) -> Frame {
        let size = self.image_size;
        frame(
            ((20. - size.x) / 2.).round(),
            ((20. - size.y) / 2.).round(),
            size.x,
            size.y,
        )
    }
    pub fn placeholder(self) -> Frame {
        let size = self.placeholder_size;
        frame(
            self.inset(),
            ((21. - size.y) / 2.).round() - 1.,
            size.x,
            size.y,
        )
    }
    pub fn input(self) -> Frame {
        let h = self.holder();
        if let Some((left, right)) = self.bare_insets {
            frame(
                left - 2.,
                h.y + 2.,
                (self.size.x - left - right + 2.).max(0.),
                h.height,
            )
        } else {
            frame(
                h.x + self.inset() - 2.,
                h.y + 2.,
                self.size.x - 30. - self.clear_size.x * 2. - 5.,
                h.height,
            )
        }
    }
    pub fn label_area(self, hint: bool, rtl: bool) -> (Frame, crate::layout::style::Align) {
        use crate::layout::style::Align;
        let (mut area, align) = if hint {
            let inset = self.inset();
            (
                frame(
                    inset + 2.,
                    0.,
                    (self.size.x - inset - 4.).max(0.),
                    self.size.y,
                ),
                Align::Center,
            )
        } else {
            let input = self.input();
            (
                frame(input.x + 5., 0., (input.width - 10.).max(0.), self.size.y),
                Align::Start,
            )
        };
        if rtl {
            area.x = self.size.x - area.x - area.width;
        }
        (area, align)
    }

    pub fn spinner(self) -> Frame {
        frame(
            self.size.x - 10. - 18. + 2.,
            ((self.size.y - 18.) / 2.).round(),
            18.,
            18.,
        )
    }
    pub fn clear(self, scale: f64) -> Frame {
        let size = self.clear_size;
        frame(
            self.size.x - 10. - size.x,
            ((self.size.y - size.y) / 2. * scale).round() / scale,
            size.x,
            size.y,
        )
    }
    pub fn clear_zone(self, scale: f64) -> Frame {
        if let Some((_, right)) = self.bare_insets {
            return frame(self.size.x - right, 0., right, self.size.y);
        }
        let f = self.clear(scale);
        frame(f.x - 4., f.y - 4., f.width + 8., f.height + 8.)
    }
}

#[cfg(test)]
#[path = "search_tests.rs"]
mod tests;
