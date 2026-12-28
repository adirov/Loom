use crate::class::{Class, before, decode, is_word};
use crate::pattern::Assertion;
use crate::search::{Place, Search, Step};

const ENOUGH_TEXT: usize = 2048;
const MOST_STATES: usize = 128;
const MOST_SETS: usize = 3;
const LANES: usize = 4;

const UNKNOWN: u16 = 0;
const FOUND: u16 = 1;
const LOST: u16 = 2;
const FIRST: u16 = 3;

type Outcome<T> = Result<T, Option<bool>>;

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Edge,
    Other,
    Word,
}

struct Table {
    symbols: [u8; 256],
    samples: Vec<u8>,
    sets: Vec<Class>,
    width: usize,
    steps: Vec<Place>,
    states: Vec<(u128, Side)>,
    next: Vec<u16>,
}

#[derive(Default)]
pub(crate) struct Reader {
    read: usize,
    is_off: bool,
    table: Option<Box<Table>>,
}

impl Reader {
    pub(crate) fn matches(&mut self, search: &Search, text: &[u8]) -> Option<bool> {
        self.read = self.read.saturating_add(text.len());
        if self.is_off || self.read < ENOUGH_TEXT {
            return None;
        }
        let table = self.table.get_or_insert_with(|| Box::new(Table::new(search)));
        match table.matches(search, text) {
            Ok(found) | Err(Some(found)) => Some(found),
            Err(None) => {
                (self.is_off, self.table) = (true, None);
                None
            }
        }
    }
}

impl Table {
    fn new(search: &Search) -> Table {
        let mut table = Table {
            symbols: [0; 256],
            samples: Vec::new(),
            sets: search.classes.iter().filter(|class| class.has_set()).cloned().collect(),
            width: 0,
            steps: (0..search.steps.len() as Place)
                .filter(|&place| matches!(search.steps[usize::from(place)], Step::Class(..) | Step::Run(..)))
                .collect(),
            states: Vec::new(),
            next: Vec::new(),
        };
        if table.sets.len() > MOST_SETS || table.steps.len() > u128::BITS as usize {
            return table;
        }
        table.next.resize(usize::from(FIRST), UNKNOWN);
        let sig_len = search.classes.len() + 1;
        let mut kinds: Vec<bool> = Vec::new();
        let mut kind: Vec<bool> = Vec::with_capacity(sig_len);
        let mut count = 0usize;
        for byte in 0..128u8 {
            let is_word = search.has_boundary && is_word(byte);
            kind.clear();
            kind.extend(search.classes.iter().map(|class| class.has(byte)));
            kind.push(is_word);
            let index = kinds
                .chunks_exact(sig_len)
                .position(|other| other == kind.as_slice())
                .unwrap_or(count);
            if index == count {
                kinds.extend_from_slice(&kind);
                table.samples.push(byte);
                count += 1;
            }
            table.symbols[usize::from(byte)] = index as u8;
        }
        table.symbols[128..192].fill(count as u8 + 1);
        table.symbols[192..].fill(count as u8);
        table.width = count + 2.max(1 << table.sets.len().min(MOST_SETS)) + 1;
        table
    }

    fn matches(&mut self, search: &Search, text: &[u8]) -> Outcome<bool> {
        if self.sets.len() > MOST_SETS || self.steps.len() > u128::BITS as usize {
            return Err(None);
        }
        let mut state = self.state((0, Side::Edge))?;
        if !self.sets.is_empty() {
            state = self.run_sets(search, text, state)?;
        } else if text.len() < 256 || search.anchored {
            state = self.run(search, text, state)?;
        } else {
            state = self.run_lanes(search, text, state)?;
        }
        self.step(search, state, self.width - 1).map(|_| false)
    }

    fn step(&mut self, search: &Search, state: u16, symbol: usize) -> Outcome<u16> {
        let mut next = self.next[usize::from(state) + symbol];
        if next == UNKNOWN {
            next = self.fill(search, state, symbol)?;
        }
        if next < FIRST { Err(Some(next == FOUND)) } else { Ok(next) }
    }

    fn run(&mut self, search: &Search, text: &[u8], mut state: u16) -> Outcome<u16> {
        for &byte in text {
            state = self.step(search, state, usize::from(self.symbols[usize::from(byte)]))?;
        }
        Ok(state)
    }

    fn run_sets(&mut self, search: &Search, text: &[u8], mut state: u16) -> Outcome<u16> {
        let mut at = 0;
        while at < text.len() {
            let mut symbol = usize::from(self.symbols[usize::from(text[at])]);
            if text[at] < 128 {
                at += 1;
            } else {
                let (scalar, end) = decode(text, at);
                at = end;
                for (bit, set) in self.sets.iter().enumerate() {
                    symbol += usize::from(set.accepts_wide(scalar)) << bit;
                }
            }
            state = self.step(search, state, symbol)?;
        }
        Ok(state)
    }

    fn run_lanes(&mut self, search: &Search, text: &[u8], state: u16) -> Outcome<u16> {
        let mut first = [state; LANES];
        let from: [usize; LANES] =
            std::array::from_fn(|lane| if lane == 0 { 0 } else { before(text, lane * text.len() / LANES) });
        for lane in 1..LANES {
            let side = if search.has_boundary && is_word(text[from[lane] - 1]) { Side::Word } else { Side::Other };
            first[lane] = self.state((0, side))?;
        }
        let length = (0..LANES).map(|lane| from.get(lane + 1).unwrap_or(&text.len()) - from[lane]).min().unwrap_or(0);
        let parts = from.map(|from| &text[from..from + length]);
        let mut last = first;
        for index in 0..length {
            let entries: [usize; LANES] = std::array::from_fn(|lane| {
                usize::from(last[lane]) + usize::from(self.symbols[usize::from(parts[lane][index])])
            });
            let next = entries.map(|entry| self.next[entry]);
            if next.iter().fold(false, |any, &next| any | (next < FIRST)) {
                for lane in 0..LANES {
                    last[lane] = self.step(search, last[lane], entries[lane] - usize::from(last[lane]))?;
                }
            } else {
                last = next;
            }
        }
        let mut state = last[0];
        for lane in 1..LANES {
            state = self.run(search, &text[from[lane - 1] + length..from[lane]], state)?;
            let (mut fresh, mut bytes) = (first[lane], parts[lane].iter());
            while state != fresh
                && let Some(byte) = bytes.next()
            {
                state = self.run(search, &[*byte], state)?;
                fresh = self.run(search, &[*byte], fresh)?;
            }
            if state == fresh {
                state = last[lane];
            }
        }
        self.run(search, &text[from[LANES - 1] + length..], state)
    }

    fn state(&mut self, state: (u128, Side)) -> Outcome<u16> {
        let index = self.states.iter().position(|other| *other == state).unwrap_or(self.states.len());
        if index == self.states.len() {
            if index == MOST_STATES {
                return Err(None);
            }
            self.states.push(state);
            self.next.resize(self.next.len() + self.width, UNKNOWN);
        }
        Ok((usize::from(FIRST) + index * self.width) as u16)
    }

    fn accepts(&self, class: &Class, symbol: usize) -> bool {
        let wide = self.samples.len();
        match self.samples.get(symbol) {
            Some(&byte) => class.has(byte),
            None if symbol == self.width - 1 => false,
            None => match self.sets.iter().position(|set| set == class) {
                Some(bit) => (symbol - wide) >> bit & 1 != 0,
                None => class.is_wide(),
            },
        }
    }

    fn fill(&mut self, search: &Search, state: u16, symbol: usize) -> Outcome<u16> {
        let (used, left) = self.states[usize::from(state - FIRST) / self.width];
        let right = match self.samples.get(symbol) {
            None if symbol == self.width - 1 => Side::Edge,
            Some(&byte) if search.has_boundary && is_word(byte) => Side::Word,
            _ => Side::Other,
        };
        let next = if self.sets.is_empty() && symbol == self.samples.len() + 1 {
            state
        } else {
            match self.reach(search, used, (left, right), symbol) {
                None => FOUND,
                Some(0) if search.anchored => LOST,
                Some(_) if right == Side::Edge => LOST,
                Some(used) => self.state((used, right))?,
            }
        };
        self.next[usize::from(state) + symbol] = next;
        Ok(next)
    }

    fn reach(&self, search: &Search, used: u128, (left, right): (Side, Side), symbol: usize) -> Option<u128> {
        let mut stack: Vec<Place> = Vec::new();
        if !search.anchored || left == Side::Edge {
            stack.push(search.start);
        }
        for (_, &place) in self.steps.iter().enumerate().filter(|(index, _)| used >> index & 1 != 0) {
            stack.push(if let Step::Class(_, next) = search.steps[usize::from(place)] { next } else { place });
        }
        let (mut seen, mut reached) = (vec![false; search.steps.len()], 0);
        while let Some(place) = stack.pop() {
            if std::mem::replace(&mut seen[usize::from(place)], true) {
                continue;
            }
            let class = match search.steps[usize::from(place)] {
                Step::Accept => return None,
                Step::Save(_, next) => {
                    stack.push(next);
                    continue;
                }
                Step::Split(_, a, b) => {
                    stack.extend([a, b]);
                    continue;
                }
                Step::Assert(test, next) => {
                    let holds = match test {
                        Assertion::Start => left == Side::Edge,
                        Assertion::End => right == Side::Edge,
                        Assertion::Boundary => (left == Side::Word) != (right == Side::Word),
                        Assertion::Interior => (left == Side::Word) == (right == Side::Word),
                    };
                    if holds {
                        stack.push(next);
                    }
                    continue;
                }
                Step::Class(class, _) => class,
                Step::Run(_, class, next, _) => {
                    stack.push(next);
                    class
                }
            };
            if self.accepts(&search.classes[usize::from(class)], symbol)
                && let Some(index) = self.steps.iter().position(|&step| step == place)
            {
                reached |= 1 << index;
            }
        }
        Some(reached)
    }
}
