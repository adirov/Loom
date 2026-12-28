use crate::{
    activity, ime,
    ime::ImeCommand,
    keyboard::{Action, Keyboard},
};
use gpui::{FocusId, PlatformInputHandler};
use safer_ffi::prelude::*;
use std::{cell::RefCell, ops::Range};

thread_local! {
    static KEYBOARD: RefCell<Keyboard> = const { RefCell::new(Keyboard::new()) };
}

#[ffi_export]
pub fn loom_host_keyboard(session: u32, waits: bool, asked: bool) {
    KEYBOARD.with_borrow_mut(|keyboard| keyboard.publish(session, waits, asked));
    if asked {
        activity::wake();
    }
}

const MULTILINE: u32 = 1;
const SECURE: u32 = 4;

#[derive(Clone, Default, PartialEq)]
struct Shown {
    text: String,
    selection: Range<usize>,
    marked: Option<Range<usize>>,
}

#[derive(Default)]
pub struct TextInput {
    session: u64,
    last_session: u64,
    focus: Option<FocusId>,
    flags: u32,
    shown: Shown,
    applied: u64,
    acknowledged: u64,
}

pub enum Press {
    Key(&'static str, bool),
    Rest,
}

fn offset(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

fn length(mut characters: impl Iterator<Item = char>, count: usize, code_points: bool) -> usize {
    let mut total = 0;
    let mut left = count;
    while left > 0 {
        let Some(character) = characters.next() else { break };
        total += character.len_utf16();
        left = left.saturating_sub(if code_points { 1 } else { character.len_utf16() });
    }
    total
}

fn read(handler: &mut PlatformInputHandler, range: Range<usize>) -> Option<String> {
    if range.is_empty() { Some(String::new()) } else { handler.text_for_range(range, &mut None) }
}

fn delete(handler: &mut PlatformInputHandler, before: usize, after: usize, code_points: bool) {
    let Some(selection) = handler.selected_text_range(true) else { return };
    let around = handler.marked_text_range().filter(|marked| marked.start <= selection.range.start && selection.range.end <= marked.end).unwrap_or(selection.range);
    let reach = |count: usize| count.saturating_mul(2);
    let after = match read(handler, around.end..around.end.saturating_add(reach(after))) {
        Some(tail) => length(tail.chars(), after, code_points),
        None => after,
    };
    if after > 0 {
        handler.replace_text_in_range(Some(around.end..around.end + after), "");
    }
    let start = around.start.saturating_sub(reach(before));
    let before = match read(handler, start..around.start) {
        Some(head) => length(head.chars().rev(), before, code_points),
        None => before.min(around.start),
    };
    if before > 0 {
        handler.replace_text_in_range(Some(around.start - before..around.start), "");
    }
}

fn compose(handler: &mut PlatformInputHandler, text: &str, cursor: i32) {
    if text.is_empty() {
        if let Some(marked) = handler.marked_text_range() {
            handler.replace_text_in_range(Some(marked), "");
        }
        return;
    }
    let caret = if cursor > 0 { units(text) } else { 0 };
    handler.replace_and_mark_text_in_range(None, text, Some(caret..caret));
}

fn compose_region(handler: &mut PlatformInputHandler, start: i32, end: i32) {
    let [start, end] = [start.min(end), start.max(end)].map(|at| at.max(0) as usize);
    let selection = handler.selected_text_range(true).map(|selection| selection.range);
    let Some(text) = read(handler, start..end).filter(|text| !text.is_empty()) else { return handler.unmark_text() };
    let end = start + units(&text);
    let kept = selection.map(|range| range.start.clamp(start, end) - start..range.end.clamp(start, end) - start);
    handler.replace_and_mark_text_in_range(Some(start..end), &text, kept);
}

fn action(code: u32) -> Option<Press> {
    let key = match code {
        2..=4 | 6 | 100 => ("enter", false),
        5 | 107 => ("tab", false),
        7 | 108 => ("tab", true),
        101 => ("backspace", false),
        102 => ("delete", false),
        103 => ("left", false),
        104 => ("right", false),
        105 => ("home", false),
        106 => ("end", false),
        109 => ("escape", false),
        _ => return None,
    };
    Some(Press::Key(key.0, key.1))
}

impl TextInput {
    pub fn is_active(&self) -> bool {
        self.session != 0
    }

    pub fn commands(&mut self) -> Vec<ImeCommand> {
        ime::drain()
    }

    pub fn needs_key(&mut self, command: &ImeCommand) -> Option<Press> {
        match command {
            ImeCommand::Commit { session, text, seq, .. } if *session == self.session && text == "\n" => {
                self.applied = *seq;
                Some(Press::Key("enter", false))
            }
            ImeCommand::Action { session, action: code, seq, .. } => {
                self.applied = self.applied.max(*seq);
                Some(action(*code).filter(|_| *session == self.session).unwrap_or(Press::Rest))
            }
            ImeCommand::Dismiss { session, seq, .. } => {
                self.applied = self.applied.max(*seq);
                if *session == self.session {
                    activity::show_keyboard(false);
                }
                Some(Press::Rest)
            }
            _ => None,
        }
    }

    pub fn apply(&mut self, command: ImeCommand, handler: &mut PlatformInputHandler) {
        let (session, seq) = match &command {
            ImeCommand::Batch { session, seq, .. }
            | ImeCommand::Compose { session, seq, .. }
            | ImeCommand::Commit { session, seq, .. }
            | ImeCommand::ComposeRegion { session, seq, .. }
            | ImeCommand::FinishCompose { session, seq, .. }
            | ImeCommand::Selection { session, seq, .. }
            | ImeCommand::Replace { session, seq, .. }
            | ImeCommand::Delete { session, seq, .. }
            | ImeCommand::Action { session, seq, .. }
            | ImeCommand::Dismiss { session, seq, .. } => (*session, *seq),
        };
        self.applied = self.applied.max(seq);
        if session != self.session {
            return;
        }
        match command {
            ImeCommand::Compose { text, cursor, .. } => compose(handler, &text, cursor),
            ImeCommand::Commit { text, .. } => handler.replace_text_in_range(None, &text),
            ImeCommand::ComposeRegion { start, end, .. } => compose_region(handler, start, end),
            ImeCommand::FinishCompose { .. } => {
                if handler.marked_text_range().is_some() {
                    handler.unmark_text();
                }
            }
            ImeCommand::Selection { start, end, .. } => {
                let [start, end] = [start.min(end), start.max(end)].map(|at| at.max(0) as usize);
                handler.set_selected_text_range(start..end);
            }
            ImeCommand::Replace { start, end, text, .. } => {
                let [start, end] = [start.min(end), start.max(end)].map(|at| at.max(0) as usize);
                handler.replace_text_in_range(Some(start..end), &text);
            }
            ImeCommand::Delete { before, after, code_points, .. } => delete(handler, before.max(0) as usize, after.max(0) as usize, code_points),
            ImeCommand::Batch { .. } | ImeCommand::Action { .. } | ImeCommand::Dismiss { .. } => {}
        }
    }

    pub fn show_again(&self) {
        if self.is_active() && KEYBOARD.with_borrow(Keyboard::opens_on_touch) {
            activity::show_keyboard(true);
        }
    }

    pub fn follow(&mut self, handler: Option<&mut PlatformInputHandler>) {
        let Some((handler, selection)) = handler.and_then(|handler| handler.selected_text_range(true).map(|selection| (handler, selection))) else {
            return self.end();
        };
        let text = handler.text_for_range(0..usize::MAX, &mut None);
        if text.is_some() && !handler.query_accepts_text_input() {
            return self.end();
        }
        let flags = if text.is_some() { MULTILINE } else { SECURE };
        let next = match text {
            Some(text) => Shown { text, selection: selection.range, marked: handler.marked_text_range() },
            None => Shown::default(),
        };
        let focus = handler.focus_id();
        let is_new = self.session == 0 || self.focus != focus || self.flags != flags;
        match KEYBOARD.with_borrow_mut(|keyboard| keyboard.follow(is_new)) {
            Action::Wait => return self.end(),
            Action::Show => activity::show_keyboard(true),
            Action::Sync => {}
        }
        if is_new {
            self.last_session += 1;
            self.session = self.last_session;
            (self.focus, self.flags) = (focus, flags);
        }
        if is_new || self.shown != next || self.acknowledged != self.applied {
            self.shown = next;
            self.push(is_new);
        }
    }

    fn end(&mut self) {
        if self.session != 0 {
            self.session = 0;
            self.shown = Shown::default();
            self.push(false);
        }
    }

    fn push(&mut self, restart: bool) {
        let marked = self.shown.marked.as_ref().map_or((-1, -1), |marked| (offset(marked.start), offset(marked.end)));
        let selection = (offset(self.shown.selection.start), offset(self.shown.selection.end));
        let text = char_p::new(self.shown.text.replace('\0', "").as_str());
        ime::loom_android_ime_state(self.session, self.flags, 0, text.as_ref(), selection.0, selection.1, marked.0, marked.1, 0, self.applied, restart);
        self.acknowledged = self.applied;
    }
}
