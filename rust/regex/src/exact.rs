use crate::class::{Class, after};
use crate::pattern::{Assertion, Node, Pattern};
use crate::search::{Cost, literal_prefix};
use crate::{Finder, MAX_GROUPS, Match, UNSET};
use std::collections::HashSet;
use std::hash::{BuildHasherDefault, Hasher};

#[derive(Clone, Copy)]
enum Step {
    Accept,
    Class(usize, usize),
    Assert(Assertion, usize),
    Save(usize, usize),
    Split(usize, usize),
    Loop(usize, usize, u32),
    Enter(usize, u32),
}

pub(crate) struct Exact {
    steps: Vec<Step>,
    classes: Vec<Class>,
    start: usize,
    loops: u32,
    first_slot: usize,
    cost: Cost,
    has_empty_loop: bool,
    prefix: Vec<u8>,
    anchored: bool,
    can_be_empty: bool,
    has_boundary: bool,
    starts: Vec<usize>,
    can_skip: bool,
}

type Slots = [usize; 4];

#[derive(Clone, Copy)]
struct Thread {
    place: usize,
    slots: Slots,
}

const BITSET_LIMIT: usize = 1 << 20;
const EMPTY: u16 = u16::MAX;
const SLOT_JOB: u64 = 1 << 63;

#[derive(Default)]
struct Threads {
    current: Vec<Thread>,
    next: Vec<Thread>,
    stack: Vec<Thread>,
    seen: Vec<usize>,
    bits: Vec<u64>,
    small_jobs: Vec<u64>,
    jobs: Vec<Job>,
    round: usize,
    work: usize,
}

enum Job {
    Go(u16, u16, u64),
    Slot(u8, u16),
}

#[derive(Default)]
struct Mix(u64);

impl Hasher for Mix {
    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 32
    }

    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|&byte| self.write_u64(byte.into()));
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = (self.0 ^ value).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29);
    }

    fn write_u32(&mut self, value: u32) {
        self.write_u64(value.into());
    }
}

type Seen = HashSet<(u64, u32), BuildHasherDefault<Mix>>;

impl Exact {
    pub(crate) fn new(pattern: Pattern, group: usize) -> Exact {
        let mut prefix = Vec::new();
        literal_prefix(&pattern.tree, &pattern.classes, &mut prefix);
        let mut exact = Exact {
            steps: vec![Step::Accept, Step::Save(1, 0)],
            start: 0,
            loops: 0,
            first_slot: group * 2,
            cost: Cost::new(&pattern.tree),
            has_empty_loop: pattern.tree.has_empty_loop(),
            prefix,
            anchored: true,
            can_be_empty: false,
            has_boundary: false,
            starts: Vec::new(),
            can_skip: false,
            classes: pattern.classes,
        };
        let body = exact.compile(&pattern.tree, 1);
        exact.start = exact.push(Step::Save(0, body));
        exact.has_boundary =
            exact.steps.iter().any(|step| matches!(step, Step::Assert(Assertion::Boundary | Assertion::Interior, _)));
        exact.survey(exact.start, false, &mut vec![0; exact.steps.len()]);
        let starts = exact.starts.iter().fold([0; 4], |all, &index| {
            let more = exact.classes[index].starts();
            [0, 1, 2, 3].map(|word| all[word] | more[word])
        });
        exact.can_skip = !exact.can_be_empty && starts != [!0; 4];
        exact
    }

    fn survey(&mut self, place: usize, is_anchored: bool, seen: &mut [u8]) {
        let mark = if is_anchored { 1 } else { 3 };
        if seen[place] & mark == mark {
            return;
        }
        seen[place] |= mark;
        match self.steps[place] {
            Step::Accept => (self.can_be_empty, self.anchored) = (true, self.anchored && is_anchored),
            Step::Class(index, _) => {
                self.starts.push(index);
                self.anchored &= is_anchored;
            }
            Step::Assert(test, next) => {
                self.anchored &= is_anchored || test == Assertion::Start;
                self.survey(next, is_anchored || test == Assertion::Start, seen);
            }
            Step::Save(_, next) | Step::Enter(next, _) => self.survey(next, is_anchored, seen),
            Step::Split(a, b) | Step::Loop(a, b, _) => {
                self.survey(a, is_anchored, seen);
                self.survey(b, is_anchored, seen);
            }
        }
    }

    fn push(&mut self, step: Step) -> usize {
        self.steps.push(step);
        self.steps.len() - 1
    }

    fn compile(&mut self, node: &Node, next: usize) -> usize {
        match node {
            Node::Class(index) => self.push(Step::Class(*index, next)),
            Node::Assert(test) => self.push(Step::Assert(*test, next)),
            Node::Sequence(nodes) => nodes.iter().rev().fold(next, |next, node| self.compile(node, next)),
            Node::Either(nodes) => {
                let mut nodes = nodes.iter().rev();
                let last = nodes.next().map_or(next, |node| self.compile(node, next));
                nodes.fold(last, |tail, node| {
                    let branch = self.compile(node, next);
                    self.push(Step::Split(branch, tail))
                })
            }
            Node::Group(index, body) if *index <= MAX_GROUPS => {
                let end = self.push(Step::Save(index * 2 + 1, next));
                let body = self.compile(body, end);
                self.push(Step::Save(index * 2, body))
            }
            Node::Group(_, body) => self.compile(body, next),
            Node::Repeat(body, least, Some(most)) => {
                let optional = (*least..*most).fold(next, |tail, _| {
                    let branch = self.compile(body, tail);
                    self.push(Step::Split(branch, next))
                });
                (0..*least).fold(optional, |tail, _| self.compile(body, tail))
            }
            Node::Repeat(body, least, None) => {
                let (place, index) = (self.push(Step::Accept), self.loops);
                self.loops += 1;
                let branch = self.compile(body, place);
                self.steps[place] = Step::Loop(branch, next, index);
                let tail = match least {
                    0 => return place,
                    _ if body.can_be_empty() => self.push(Step::Enter(branch, index)),
                    _ => branch,
                };
                (1..*least).fold(tail, |tail, _| self.compile(body, tail))
            }
        }
    }

    fn slot(&self, slot: usize) -> Option<usize> {
        match slot {
            0 | 1 => Some(slot),
            _ => slot.checked_sub(self.first_slot).filter(|&index| index < 2).map(|index| index + 2),
        }
    }

    pub(crate) fn read<T>(&self, text: &[u8], read: impl Fn(Finder) -> T) -> T {
        let seen = if self.has_empty_loop { Vec::new() } else { vec![0; self.steps.len()] };
        let mut threads = Threads { seen, work: self.cost.budget(text), ..Threads::default() };
        read(&mut |from| self.find(text, from, &mut threads))
    }

    fn find(&self, text: &[u8], from: usize, threads: &mut Threads) -> Option<Match> {
        if threads.work == 0 {
            return None;
        }
        let slots = if self.has_empty_loop {
            self.evaluate(text, from, threads)
        } else {
            self.search(text, from, threads)
        }?;
        let group = if self.first_slot == 0 { (slots[0], slots[1]) } else { (slots[2], slots[3]) };
        Some(Match { start: slots[0], end: slots[1], group })
    }

    fn evaluate(&self, text: &[u8], from: usize, threads: &mut Threads) -> Option<Slots> {
        let bits = (self.loops <= 16)
            .then(|| (text.len() - from + 1).checked_mul(self.steps.len())?.checked_shl(self.loops))
            .flatten();
        if let Some(bits) = bits.filter(|&bits| bits <= BITSET_LIMIT) {
            self.evaluate_bits(text, from, bits, threads)
        } else {
            self.evaluate_map(text, from, threads)
        }
    }

    fn evaluate_bits(&self, text: &[u8], from: usize, bits: usize, threads: &mut Threads) -> Option<Slots> {
        let needed = bits.div_ceil(64);
        threads.bits.clear();
        threads.bits.resize(needed, 0);
        let words = threads.bits.as_mut_slice();
        let jobs = &mut threads.small_jobs;
        let work = &mut threads.work;
        jobs.clear();
        let steps = self.steps.len();
        let loops = self.loops;
        let mut start = from;
        while start <= text.len() {
            let (mut place, mut at, mut active, mut slots) = (self.start, start, 0u64, [EMPTY; 4]);
            loop {
                let index = (((at - from) * steps + place) << loops) | active as usize;
                let word = &mut words[index >> 6];
                let mask = 1u64 << (index & 63);
                let next = if *word & mask != 0 {
                    None
                } else if *work == 0 {
                    return None;
                } else {
                    *word |= mask;
                    *work -= 1;
                    match self.steps[place] {
                        Step::Accept => {
                            return Some(slots.map(|slot| if slot == EMPTY { UNSET } else { usize::from(slot) }));
                        }
                        Step::Class(index, next) => self.classes[index].step(text, at).map(|end| (next, end, 0)),
                        Step::Assert(test, next) => test.holds(text, at).then_some((next, at, active)),
                        Step::Save(slot, next) => {
                            if let Some(slot) = self.slot(slot) {
                                let old = std::mem::replace(&mut slots[slot], at as u16);
                                jobs.push(SLOT_JOB | (slot as u64) << 16 | u64::from(old));
                            }
                            Some((next, at, active))
                        }
                        Step::Split(first, second) => {
                            jobs.push(second as u64 | (at as u64) << 16 | active << 32);
                            Some((first, at, active))
                        }
                        Step::Loop(_, second, index) if active >> index & 1 != 0 => Some((second, at, active)),
                        Step::Loop(first, second, index) => {
                            jobs.push(second as u64 | (at as u64) << 16 | active << 32);
                            Some((first, at, active | 1 << index))
                        }
                        Step::Enter(branch, index) => Some((branch, at, active | 1 << index)),
                    }
                };
                if let Some(next) = next {
                    (place, at, active) = next;
                    continue;
                }
                let retry = loop {
                    match jobs.pop() {
                        Some(job) if job & SLOT_JOB != 0 => {
                            slots[((job >> 16) & 3) as usize] = job as u16;
                        }
                        Some(job) => {
                            break Some(((job & 0xffff) as usize, ((job >> 16) & 0xffff) as usize, job >> 32));
                        }
                        None => break None,
                    }
                };
                match retry {
                    Some(next) => (place, at, active) = next,
                    None => break,
                }
            }
            start = after(text, start);
        }
        None
    }

    fn evaluate_map(&self, text: &[u8], from: usize, threads: &mut Threads) -> Option<Slots> {
        let mut seen = Seen::default();
        let jobs = &mut threads.jobs;
        let work = &mut threads.work;
        jobs.clear();
        let mut start = from;
        while start <= text.len() {
            let (mut place, mut at, mut active, mut slots) = (self.start, start, 0u64, [EMPTY; 4]);
            loop {
                let next = if !seen.insert((active, (place << 16 | at) as u32)) {
                    None
                } else if *work == 0 {
                    return None;
                } else {
                    *work -= 1;
                    match self.steps[place] {
                        Step::Accept => {
                            return Some(slots.map(|slot| if slot == EMPTY { UNSET } else { usize::from(slot) }));
                        }
                        Step::Class(index, next) => self.classes[index].step(text, at).map(|end| (next, end, 0)),
                        Step::Assert(test, next) => test.holds(text, at).then_some((next, at, active)),
                        Step::Save(slot, next) => {
                            if let Some(slot) = self.slot(slot) {
                                jobs.push(Job::Slot(slot as u8, std::mem::replace(&mut slots[slot], at as u16)));
                            }
                            Some((next, at, active))
                        }
                        Step::Split(first, second) => {
                            jobs.push(Job::Go(second as u16, at as u16, active));
                            Some((first, at, active))
                        }
                        Step::Loop(_, second, index) if active >> index & 1 != 0 => Some((second, at, active)),
                        Step::Loop(first, second, index) => {
                            jobs.push(Job::Go(second as u16, at as u16, active));
                            Some((first, at, active | 1 << index))
                        }
                        Step::Enter(branch, index) => Some((branch, at, active | 1 << index)),
                    }
                };
                if let Some(next) = next {
                    (place, at, active) = next;
                    continue;
                }
                let retry = loop {
                    match jobs.pop() {
                        Some(Job::Slot(slot, old)) => slots[usize::from(slot)] = old,
                        Some(Job::Go(place, at, active)) => break Some((usize::from(place), usize::from(at), active)),
                        None => break None,
                    }
                };
                match retry {
                    Some(next) => (place, at, active) = next,
                    None => break,
                }
            }
            start = after(text, start);
        }
        None
    }

    fn next_start(&self, text: &[u8], from: usize) -> Option<usize> {
        if !self.prefix.is_empty() && !self.can_be_empty {
            return text
                .get(from..)?
                .windows(self.prefix.len())
                .position(|part| part == self.prefix)
                .map(|index| from + index);
        }
        if !self.can_skip {
            return Some(from);
        }
        let mut at = from;
        while at < text.len() {
            if self.starts.iter().any(|&index| self.classes[index].step(text, at).is_some()) {
                return Some(at);
            }
            at = after(text, at);
        }
        None
    }

    fn search(&self, text: &[u8], from: usize, threads: &mut Threads) -> Option<Slots> {
        let (mut best, mut at) = (None, from);
        threads.current.clear();
        while at <= text.len() && threads.work > 0 {
            if best.is_none() && threads.current.is_empty() {
                if at > 0 && self.anchored {
                    break;
                }
                let Some(start) = self.next_start(text, at) else { break };
                at = start;
            }
            threads.round += 1;
            for thread in &threads.current {
                threads.seen[thread.place] = threads.round;
            }
            if best.is_none() {
                std::mem::swap(&mut threads.current, &mut threads.next);
                self.add(Thread { place: self.start, slots: [UNSET; 4] }, text, at, threads);
                std::mem::swap(&mut threads.current, &mut threads.next);
            }
            if threads.current.is_empty() {
                if at == text.len() {
                    break;
                }
                at = if self.has_boundary { after(text, at) } else { text.len() };
                continue;
            }
            threads.next.clear();
            threads.round += 1;
            for index in 0..threads.current.len() {
                if threads.work == 0 {
                    break;
                }
                let thread = threads.current[index];
                match self.steps[thread.place] {
                    Step::Accept => {
                        best = Some(thread.slots);
                        break;
                    }
                    Step::Class(class, next) => {
                        if let Some(end) = self.classes[class].step(text, at) {
                            self.add(Thread { place: next, ..thread }, text, end, threads);
                        }
                    }
                    _ => {}
                }
            }
            std::mem::swap(&mut threads.current, &mut threads.next);
            if threads.current.is_empty() && best.is_some() {
                break;
            }
            at = after(text, at);
        }
        best.filter(|_| threads.work > 0)
    }

    fn add(&self, thread: Thread, text: &[u8], at: usize, threads: &mut Threads) {
        threads.stack.clear();
        threads.stack.push(thread);
        while let Some(mut thread) = threads.stack.pop() {
            threads.work = threads.work.saturating_sub(1);
            if threads.work == 0 {
                return;
            }
            if std::mem::replace(&mut threads.seen[thread.place], threads.round) == threads.round {
                continue;
            }
            match self.steps[thread.place] {
                Step::Accept | Step::Class(..) => threads.next.push(thread),
                Step::Split(first, second) | Step::Loop(first, second, _) => {
                    threads.stack.push(Thread { place: second, ..thread });
                    threads.stack.push(Thread { place: first, ..thread });
                }
                Step::Enter(next, _) => threads.stack.push(Thread { place: next, ..thread }),
                Step::Assert(test, next) => {
                    if test.holds(text, at) {
                        threads.stack.push(Thread { place: next, ..thread });
                    }
                }
                Step::Save(slot, next) => {
                    if let Some(slot) = self.slot(slot) {
                        thread.slots[slot] = at;
                    }
                    threads.stack.push(Thread { place: next, ..thread });
                }
            }
        }
    }
}
