#![forbid(unsafe_code)]

mod category;
mod class;
mod exact;
mod pattern;
mod problem;
mod search;
mod sequence;
mod table;

use class::{Spans, after, has_any};
use exact::Exact;
use pattern::{Assertion, Node, Pattern};
use search::{Scratch, Search};
use sequence::{Exhausted, Sequence};
use std::sync::{Arc, Mutex, PoisonError};

pub use problem::problem;

pub const PATTERN_LIMIT: usize = 128;
pub const INPUT_LIMIT: usize = 4096;
pub const WORK_LIMIT: usize = 65536;
pub const MAX_GROUPS: usize = 8;
pub const MAX_MATCHES: usize = 64;

const SLOTS: usize = 64;
const ENOUGH_TEXT: usize = 24;
const UNSET: usize = usize::MAX;

#[derive(Clone, Copy)]
struct Match {
    start: usize,
    end: usize,
    group: (usize, usize),
}

type Finder<'a> = &'a mut dyn FnMut(usize) -> Option<Match>;

fn collect<'a>(text: &'a str, cap: usize, find: Finder) -> Vec<&'a str> {
    let (mut results, mut from) = (Vec::with_capacity(cap.min(16)), 0);
    while from <= text.len() && results.len() < cap {
        let Some(found) = find(from) else { break };
        results.extend(found.part(text));
        from = if found.end > found.start { found.end } else { after(text.as_bytes(), found.start) };
    }
    results
}

impl Match {
    fn part(self, text: &str) -> Option<&str> {
        (self.group.0 != UNSET).then(|| &text[self.group.0..self.group.1])
    }
}

enum Engine {
    Invalid,
    Sequence(Sequence),
    Search(Search),
    Exact(Exact),
}

pub struct Program {
    pattern: Box<str>,
    group: Option<usize>,
    groups: usize,
    expanded: usize,
    needed: Option<Spans>,
    engine: Engine,
}

impl Program {
    pub fn new(pattern: &str, group: Option<i64>) -> Option<Program> {
        let group = group.map(|group| requested(group).ok_or(())).transpose().ok()?;
        let program = (pattern.len() <= PATTERN_LIMIT).then(|| Program::compile(pattern, group))?;
        (!matches!(program.engine, Engine::Invalid)).then_some(program)
    }

    fn compile(pattern: &str, group: Option<usize>) -> Program {
        let mut program =
            Program { pattern: pattern.into(), group, groups: 0, expanded: 0, needed: None, engine: Engine::Invalid };
        if let Some(parsed) = Pattern::parse(pattern) {
            (program.groups, program.expanded) = (parsed.groups, parsed.expanded);
            let has_empty_loop = parsed.tree.has_empty_loop();
            let sequence = if has_empty_loop { None } else { Sequence::new(&parsed, group) };
            program.needed = if sequence.is_none() { parsed.needed() } else { None };
            program.engine = match (sequence, group) {
                (Some(sequence), _) => Engine::Sequence(sequence),
                (None, Some(group)) if has_empty_loop => Engine::Exact(Exact::new(parsed, group)),
                _ => Engine::Search(Search::new(parsed, group.unwrap_or(0))),
            };
        }
        program
    }

    fn reads(&self, text: &str) -> bool {
        !matches!(self.engine, Engine::Invalid)
            && fits(text, &self.pattern)
            && (text.len() + 1) * (self.expanded + 1) <= WORK_LIMIT
    }

    fn lacks(&self, text: &[u8]) -> bool {
        text.len() >= ENOUGH_TEXT && self.needed.is_some_and(|spans| !has_any(text, &spans))
    }

    pub fn matches(&self, text: &str) -> Option<bool> {
        self.reads(text).then(|| self.is_in(text.as_bytes()))
    }

    fn is_in(&self, text: &[u8]) -> bool {
        if self.lacks(text) {
            return false;
        }
        match &self.engine {
            Engine::Sequence(sequence) => match sequence.find(text, 0, &mut WORK_LIMIT.max(text.len() * 8)) {
                Ok(found) => found.is_some(),
                Err(Exhausted) => {
                    Pattern::parse(&self.pattern).is_some_and(|parsed| Search::new(parsed, 0).matches(text))
                }
            },
            Engine::Search(search) => search.matches(text),
            Engine::Exact(exact) => exact.read(text, |find| find(0).is_some()),
            Engine::Invalid => false,
        }
    }

    fn read<T>(&self, text: &[u8], group: usize, read: impl Fn(Finder) -> T) -> Option<T> {
        if self.lacks(text) {
            return Some(read(&mut |_| None));
        }
        let mut is_over = false;
        let mut check = |found: Result<Option<Match>, Exhausted>| {
            is_over |= found.is_err();
            found.ok().flatten()
        };
        let mut scratch = Scratch::default();
        let result = match &self.engine {
            Engine::Invalid => return None,
            Engine::Sequence(sequence) => {
                let mut budget = WORK_LIMIT.max(text.len() * 8);
                read(&mut |from| check(sequence.find(text, from, &mut budget)))
            }
            Engine::Search(search) => read(&mut |from| check(search.within_budget(text, from, &mut scratch))),
            Engine::Exact(exact) => return Some(exact.read(text, read)),
        };
        if !is_over {
            return Some(result);
        }
        if let Engine::Sequence(_) = self.engine {
            is_over = false;
            let search = Search::new(Pattern::parse(&self.pattern)?, group);
            let result = read(&mut |from| {
                search.within_budget(text, from, &mut scratch).unwrap_or_else(|_| {
                    is_over = true;
                    None
                })
            });
            if !is_over {
                return Some(result);
            }
        }
        Some(Exact::new(Pattern::parse(&self.pattern)?, group).read(text, read))
    }

    pub fn extract<'a>(&self, text: &'a str) -> Option<&'a str> {
        let group = self.group.filter(|&group| group <= self.groups && self.reads(text))?;
        self.read(text.as_bytes(), group, |find| find(0)?.part(text))?
    }

    pub fn find_all<'a>(&self, text: &'a str, limit: i64) -> Option<Vec<&'a str>> {
        let cap = limit.clamp(1, MAX_MATCHES as i64) as usize;
        match self.group.filter(|&group| group <= self.groups) {
            _ if !self.reads(text) => None,
            Some(group) => self.read(text.as_bytes(), group, |find| collect(text, cap, find)),
            None => Some(Vec::new()),
        }
    }
}

fn fits(text: &str, pattern: &str) -> bool {
    pattern.len() <= PATTERN_LIMIT && text.len() <= INPUT_LIMIT && (text.len() + 1) * (pattern.len() + 1) <= WORK_LIMIT
}

fn requested(group: i64) -> Option<usize> {
    usize::try_from(group).ok().filter(|&group| group <= MAX_GROUPS)
}

pub fn is_letter(c: char) -> bool {
    category::has(category::LETTER, c as u32)
}

pub fn matches(text: &str, pattern: &str) -> Option<bool> {
    fits(text, pattern).then(|| Program::compile(pattern, None))?.matches(text)
}

pub fn extract<'a>(text: &'a str, pattern: &str, group: i64) -> Option<&'a str> {
    let group = requested(group)?;
    fits(text, pattern).then(|| Program::compile(pattern, Some(group)))?.extract(text)
}

pub fn find_all<'a>(text: &'a str, pattern: &str, limit: i64, group: i64) -> Option<Vec<&'a str>> {
    let group = requested(group)?;
    fits(text, pattern).then(|| Program::compile(pattern, Some(group)))?.find_all(text, limit)
}

pub fn evaluation_cost(input_bytes: usize, pattern: &str) -> usize {
    if input_bytes > INPUT_LIMIT || pattern.len() > PATTERN_LIMIT {
        return 0;
    }
    let counted = if pattern.contains('{') { Pattern::parse(pattern) } else { None };
    let work = (input_bytes + 1) * (counted.map_or(pattern.len(), |parsed| parsed.expanded) + 1);
    if work <= WORK_LIMIT { work } else { 0 }
}

#[derive(Default)]
pub struct Cache {
    programs: Mutex<Vec<Option<Arc<Program>>>>,
}

impl Cache {
    pub fn matches(&self, text: &str, pattern: &str) -> Option<bool> {
        fits(text, pattern).then(|| self.program(pattern, None))?.matches(text)
    }

    pub fn extract<'a>(&self, text: &'a str, pattern: &str, group: i64) -> Option<&'a str> {
        let group = requested(group)?;
        fits(text, pattern).then(|| self.program(pattern, Some(group)))?.extract(text)
    }

    pub fn find_all<'a>(&self, text: &'a str, pattern: &str, limit: i64, group: i64) -> Option<Vec<&'a str>> {
        let group = requested(group)?;
        fits(text, pattern).then(|| self.program(pattern, Some(group)))?.find_all(text, limit)
    }

    fn program(&self, pattern: &str, group: Option<usize>) -> Arc<Program> {
        let hash = hash(pattern, group);
        let kept = {
            let programs = self.programs.lock().unwrap_or_else(PoisonError::into_inner);
            hash.checked_rem(programs.len()).and_then(|slot| programs[slot].clone())
        };
        if let Some(program) = kept.filter(|program| program.group == group && *program.pattern == *pattern) {
            return program;
        }
        let program = Arc::new(Program::compile(pattern, group));
        let mut programs = self.programs.lock().unwrap_or_else(PoisonError::into_inner);
        if programs.is_empty() {
            programs.resize(4, None);
        }
        while programs.len() < SLOTS && programs[hash % programs.len()].is_some() {
            let length = programs.len() * 2;
            for kept in std::mem::replace(&mut *programs, vec![None; length]).into_iter().flatten() {
                let slot = self::hash(&kept.pattern, kept.group) % length;
                programs[slot] = Some(kept);
            }
        }
        let slot = hash % programs.len();
        programs[slot] = Some(program.clone());
        program
    }
}

fn hash(pattern: &str, group: Option<usize>) -> usize {
    let start = group.map_or(0, |group| group as u32 + 1);
    let hash = pattern.bytes().fold(start, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
    (hash >> 16 ^ hash) as usize
}

pub struct Filter {
    search: Search,
    expanded: usize,
}

impl Filter {
    pub fn new(pattern: &str) -> Option<Filter> {
        let mut parsed = Pattern::parse(pattern)?;
        let repeated = Node::Repeat(Box::new(parsed.tree), 0, None);
        parsed.tree = Node::Sequence(vec![Node::Assert(Assertion::Start), repeated, Node::Assert(Assertion::End)]);
        Some(Filter { expanded: parsed.expanded, search: Search::new(parsed, 0) })
    }

    pub fn admits(&self, input_bytes: usize) -> bool {
        input_bytes <= INPUT_LIMIT && (input_bytes + 1) * (self.expanded + 1) <= WORK_LIMIT
    }

    pub fn matches(&self, text: &str) -> bool {
        self.search.matches(text.as_bytes())
    }
}
