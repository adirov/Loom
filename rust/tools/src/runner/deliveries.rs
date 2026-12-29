use std::collections::BTreeMap;

pub const LIMIT: usize = 10_000;
pub const EXCEEDED: &str = "mock delivery limit exceeded: more than 10000 replies and timer firings in one advance; advance in smaller steps or slow the every(…) timer";

pub fn select(cursor: &mut usize, count: usize, repeat: bool) -> Option<usize> {
    if *cursor >= count {
        return repeat.then(|| count.checked_sub(1)).flatten();
    }
    let selected = *cursor;
    *cursor += 1;
    Some(selected)
}

pub fn delay(millis: f64) -> Option<f64> {
    (0.0..=3_600_000.).contains(&millis).then_some(millis)
}

pub fn end(time: f64, millis: f64) -> Result<f64, &'static str> {
    if delay(millis).is_none() {
        return Err("advance requires milliseconds between 0 and 3600000");
    }
    Ok(time + millis)
}

pub struct Queue<T> {
    entries: BTreeMap<(u64, u64, u64), T>,
    sequence: u64,
}

impl<T> Default for Queue<T> {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
            sequence: 0,
        }
    }
}

impl<T> Queue<T> {
    pub fn push(&mut self, due: f64, order: u64, value: T) -> u64 {
        self.sequence += 1;
        self.entries
            .insert((due.max(0.).to_bits(), order, self.sequence), value);
        self.sequence
    }
    pub fn due(&self, end: f64) -> Option<(f64, u64)> {
        let (&(due, order, _), _) = self.entries.first_key_value()?;
        let time = f64::from_bits(due);
        (time <= end).then_some((time, order))
    }
    pub fn pop(&mut self) -> Option<(u64, T)> {
        self.entries
            .pop_first()
            .map(|((_, _, id), value)| (id, value))
    }
    pub fn retain(&mut self, keep: impl Fn(&T) -> bool) {
        self.entries.retain(|_, value| keep(value))
    }
    pub fn drain(&mut self) -> Vec<(u64, f64)> {
        let mut times = std::mem::take(&mut self.entries)
            .into_keys()
            .map(|(time, _, id)| (id, f64::from_bits(time)))
            .collect::<Vec<_>>();
        times.sort_unstable_by_key(|(id, _)| std::cmp::Reverse(*id));
        times
    }
    pub fn cancel(&mut self, id: u64) {
        self.entries.retain(|key, _| key.2 != id)
    }
    pub fn count(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_and_live_sequences() {
        let mut at = 0;
        assert_eq!(select(&mut at, 0, true), None);
        assert_eq!(select(&mut at, 2, false), Some(0));
        assert_eq!(select(&mut at, 2, false), Some(1));
        assert_eq!(select(&mut at, 2, false), None);
        assert_eq!(select(&mut at, 2, true), Some(1));
        assert_eq!(select(&mut at, 2, true), Some(1));
        assert_eq!(at, 2);
    }

    #[test]
    fn equal_deadlines_follow_clock_order_then_insertion() {
        let mut queue = Queue::default();
        queue.push(40., 3, "d");
        queue.push(40., 1, "b");
        let cancel = queue.push(10., 3, "never");
        queue.push(30., 7, "a");
        queue.push(40., 1, "c");
        queue.cancel(cancel);
        assert_eq!(queue.due(29.), None);
        assert_eq!(queue.due(30.), Some((30., 7)));
        for expected in ["a", "b", "c", "d"] {
            assert_eq!(queue.pop().unwrap().1, expected);
        }
        assert_eq!(queue.due(40.), None);
        let a = queue.push(20., 0, "a");
        let b = queue.push(5., 0, "b");
        let mut live = queue.drain();
        assert_eq!(live.pop(), Some((a, 20.)));
        assert_eq!(live.pop(), Some((b, 5.)));
        assert_eq!(queue.count(), 0);
        assert!(end(1., f64::NAN).is_err());
        assert!(end(1., 3_600_001.).is_err());
    }
}
