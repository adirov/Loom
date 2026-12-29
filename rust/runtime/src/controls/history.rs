use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Editing,
    Undoing,
    Redoing,
}
pub const LIMIT: usize = 100;

pub struct Change<T> {
    pub editor: Option<u64>,
    pub value: T,
}

struct Steps<T> {
    counts: VecDeque<usize>,
    actions: VecDeque<Change<T>>,
}

impl<T> Default for Steps<T> {
    fn default() -> Self {
        Self {
            counts: VecDeque::new(),
            actions: VecDeque::new(),
        }
    }
}

impl<T> Steps<T> {
    fn clear(&mut self) {
        self.counts.clear();
        self.actions.clear()
    }
    fn push(&mut self, open: &mut Vec<Change<T>>) {
        self.counts.push_back(open.len());
        self.actions.extend(open.drain(..));
    }
    fn remove(&mut self, editor: u64) {
        let mut actions = self.actions.iter();
        self.counts.retain_mut(|n| {
            *n = actions
                .by_ref()
                .take(*n)
                .filter(|item| item.editor != Some(editor))
                .count();
            *n != 0
        });
        self.actions.retain(|item| item.editor != Some(editor));
    }
    fn pop(&mut self, into: &mut Vec<Change<T>>) {
        if let Some(n) = self.counts.pop_back() {
            into.extend(self.actions.drain(self.actions.len() - n..));
        }
    }
}

pub struct History<T> {
    past: Steps<T>,
    future: Steps<T>,
    open: Vec<Change<T>>,
    active: Vec<Change<T>>,
    phase: Phase,
    grouping: usize,
}
impl<T> Default for History<T> {
    fn default() -> Self {
        Self {
            past: Steps::default(),
            future: Steps::default(),
            open: Vec::new(),
            active: Vec::new(),
            phase: Phase::Editing,
            grouping: 0,
        }
    }
}
impl<T> History<T> {
    pub fn phase(&self) -> Phase {
        self.phase
    }
    pub fn level(&self) -> usize {
        self.grouping
    }
    pub fn can_undo(&self, allowed: bool, pending: bool) -> bool {
        allowed && (pending || !self.past.counts.is_empty())
    }
    pub fn can_redo(&self, allowed: bool) -> bool {
        allowed && !self.future.counts.is_empty()
    }
    pub fn begin(&mut self) {
        self.grouping += 1
    }
    pub fn end(&mut self) {
        if self.grouping == 0 {
            return;
        }
        self.grouping -= 1;
        if self.grouping == 0 {
            self.close()
        }
    }
    pub fn add(&mut self, editor: Option<u64>, value: T) {
        self.open.push(Change { editor, value });
        if self.phase == Phase::Editing {
            self.future.clear()
        }
        if self.grouping == 0 {
            self.close()
        }
    }
    fn close(&mut self) {
        if self.open.is_empty() {
            return;
        }
        if self.phase == Phase::Undoing {
            self.future.push(&mut self.open)
        } else {
            self.past.push(&mut self.open);
            if self.past.counts.len() > LIMIT
                && let Some(n) = self.past.counts.pop_front()
            {
                self.past.actions.drain(..n);
            }
        }
    }
    pub fn remove(&mut self, editor: u64) {
        self.open.retain(|c| c.editor != Some(editor));
        self.past.remove(editor);
        self.future.remove(editor);
    }
    pub fn clear(&mut self) {
        self.open.clear();
        self.past.clear();
        self.future.clear()
    }
    pub fn start(&mut self, next: Phase) -> bool {
        if self.phase != Phase::Editing || next == Phase::Editing {
            return false;
        }
        self.phase = next;
        self.begin();
        if next == Phase::Undoing {
            self.past.pop(&mut self.active)
        } else {
            self.future.pop(&mut self.active)
        }
        true
    }
    pub fn next_action(&mut self) -> Option<Change<T>> {
        if let Some(item) = self.active.pop() {
            return Some(item);
        }
        if self.phase != Phase::Editing {
            self.end();
            self.phase = Phase::Editing;
        }
        None
    }
    pub fn apply(
        &mut self,
        next: Phase,
        allowed: bool,
        close_pending: impl FnOnce(&mut Self),
        mut run: impl FnMut(&mut Self, Change<T>),
    ) -> bool {
        if !allowed || self.phase != Phase::Editing || next == Phase::Editing {
            return false;
        }
        close_pending(self);
        if !self.start(next) {
            return false;
        }
        while let Some(item) = self.next_action() {
            run(self, item)
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limited_steps() {
        let mut history = History::default();
        for i in 0..LIMIT + 5 {
            history.add(Some(0), i)
        }
        let mut value = 0;
        while history.can_undo(true, false) {
            history.apply(Phase::Undoing, true, |_| {}, |_, item| value = item.value);
        }
        assert_eq!(value, 5);
    }
    #[test]
    fn history_can_be_locked_and_reports_applied_steps() {
        let mut h = History::default();
        assert!(h.can_undo(true, true));
        assert!(!h.apply(Phase::Undoing, false, |_| panic!(), |_, _| panic!()));
        assert!(h.apply(
            Phase::Undoing,
            true,
            |h| h.add(None, 1),
            |h, item| {
                assert_eq!(item.value, 1);
                h.add(None, 2);
                assert!(!h.apply(Phase::Redoing, true, |_| panic!(), |_, _| panic!()));
            }
        ));
        assert!(h.can_redo(true));
        assert!(!h.can_redo(false));
        assert!(h.apply(Phase::Redoing, true, |_| {}, |_, v| assert_eq!(v.value, 2)));
    }
    #[test]
    fn groups_preserve_hosted_and_other_editors() {
        let mut h = History::default();
        h.begin();
        h.add(Some(0), 1);
        h.add(Some(1), 2);
        h.begin();
        h.add(None, 3);
        h.end();
        h.end();
        h.remove(0);
        let mut log = Vec::new();
        h.apply(
            Phase::Undoing,
            true,
            |_| {},
            |h, item| {
                log.push(item.value);
                h.add(item.editor, item.value);
            },
        );
        assert_eq!(log, [3, 2]);
        assert!(h.can_redo(true));
        h.add(None, 1);
        assert!(!h.can_redo(true));
    }
}
