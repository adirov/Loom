use crate::{keep, with};
use loom_runtime::controls::{
    field::EditKind,
    history::{History, Phase},
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

pub fn owner() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

pub fn continues(kind: u8, prior: u8, end: isize, start: usize, length: usize, empty: bool) -> bool {
    let decode = |key| match key {
        1 => EditKind::Typing,
        2 => EditKind::Deleting,
        _ => EditKind::Other,
    };
    let kind = decode(kind);
    end >= 0
        && (empty || kind != EditKind::Deleting)
        && kind.continues(decode(prior), end as usize, start..start.saturating_add(length))
}

struct Callback {
    id: u64,
    discarded: Arc<Mutex<Vec<u64>>>,
}

impl Drop for Callback {
    fn drop(&mut self) {
        if self.id != 0
            && let Ok(mut queue) = self.discarded.lock()
        {
            queue.push(self.id)
        }
    }
}

#[derive(Default)]
pub struct Stack {
    history: History<Callback>,
    discarded: Arc<Mutex<Vec<u64>>>,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct State {
    action: u64,
    pub discarded: u64,
    level: usize,
    applying: bool,
    undo: bool,
    redo: bool,
}

pub fn new() -> u64 {
    keep(|_| 0, || Some(Mutex::new(Stack::default()))).id
}

pub fn update(id: u64, change: impl FnOnce(&mut Stack) -> u64) -> State {
    with(id, |stack: &Mutex<Stack>| {
        let mut stack = stack.lock().ok()?;
        let action = change(&mut stack);
        Some(State {
            action,
            discarded: stack.discarded.lock().ok()?.pop().unwrap_or_default(),
            level: stack.history.level(),
            applying: stack.history.phase() != Phase::Editing,
            undo: stack.history.can_undo(true, false),
            redo: stack.history.can_redo(true),
        })
    })
    .flatten()
    .unwrap_or_default()
}

impl Stack {
    pub fn group(&mut self, begin: bool) -> u64 {
        if begin {
            self.history.begin()
        } else {
            self.history.end()
        }
        0
    }

    pub fn add(&mut self, owner: u64, id: u64) -> u64 {
        let callback = Callback {
            id,
            discarded: self.discarded.clone(),
        };
        self.history.add((owner != 0).then_some(owner), callback);
        0
    }

    pub fn remove(&mut self, owner: u64) -> u64 {
        if owner == 0 {
            self.history.clear()
        } else {
            self.history.remove(owner)
        }
        0
    }

    pub fn start(&mut self, undo: bool) -> u64 {
        let phase = if undo { Phase::Undoing } else { Phase::Redoing };
        if self.history.start(phase) {
            self.next()
        } else {
            0
        }
    }

    pub fn next(&mut self) -> u64 {
        self.history
            .next_action()
            .map_or(0, |mut change| std::mem::take(&mut change.value.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_runtime::controls::history::LIMIT;

    #[test]
    fn host_callbacks_can_add_inverse_steps() {
        let id = new();
        let first = owner();
        let second = owner();
        assert_ne!(first, second);
        update(id, |s| s.group(true));
        update(id, |s| s.add(first, 1));
        update(id, |s| s.add(second, 2));
        update(id, |s| s.add(0, 3));
        assert!(update(id, |s| s.group(false)).undo);
        assert_eq!(update(id, |s| s.remove(first)).discarded, 1);
        let step = update(id, |s| s.start(true));
        assert!(step.applying);
        assert_eq!((step.action, step.level), (3, 1));
        assert_eq!(update(id, |s| s.start(false)).action, 0);
        update(id, |s| s.add(0, 4));
        assert_eq!(update(id, Stack::next).action, 2);
        update(id, |s| s.add(second, 5));
        let done = update(id, Stack::next);
        assert!(done.redo && !done.undo && !done.applying);
        assert_eq!(update(id, |s| s.start(false)).action, 5);
        assert_eq!(update(id, Stack::next).action, 4);
        assert_eq!(update(id, Stack::next).action, 0);
        assert!(crate::free(id));
    }

    #[test]
    fn expired_callbacks_are_returned_once() {
        let id = new();
        for n in 1..=LIMIT {
            assert_eq!(update(id, |s| s.add(0, n as u64)).discarded, 0);
        }
        assert_eq!(update(id, |s| s.add(0, 101)).discarded, 1);
        assert_eq!(update(id, |s| s.start(true)).action, 101);
        update(id, |s| s.add(0, 102));
        assert!(update(id, Stack::next).redo);
        assert_eq!(update(id, |s| s.add(0, 103)).discarded, 102);
        let mut removed = vec![update(id, |s| s.remove(0)).discarded];
        loop {
            let n = update(id, |_| 0).discarded;
            if n == 0 {
                break;
            }
            removed.push(n);
        }
        removed.sort_unstable();
        assert_eq!(removed, (2..=100).chain([103]).collect::<Vec<_>>());
        assert!(crate::free(id));
    }
}
