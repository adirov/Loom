use crate::letters::Letters;
use crate::unicode;
use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

const TOKEN_CELLS: usize = 40_000;
const LETTER_SPAN: usize = 48;
const LONGEST_STEP: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Word,
    Space,
    Mark,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    pub old: Range<usize>,
    pub new: Range<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    pub old: u32,
    pub new: u32,
    pub count: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pairs {
    runs: Vec<Run>,
}

impl Pairs {
    pub fn runs(&self) -> &[Run] {
        &self.runs
    }

    pub fn get(&self, old: usize) -> Option<usize> {
        let old = u32::try_from(old).ok()?;
        let run = self.runs[..self.runs.partition_point(|run| run.old <= old)].last()?;
        (old - run.old < run.count).then_some((run.new + old - run.old) as usize)
    }

    fn push(&mut self, old: usize, new: usize) {
        let (old, new) = (old as u32, new as u32);
        if let Some(run) = self.runs.last_mut().filter(|run| run.old + run.count > old) {
            run.count -= 1;
            if run.count == 0 {
                self.runs.pop();
            }
        }
        match self.runs.last_mut() {
            Some(run) if run.old + run.count == old && run.new + run.count == new => run.count += 1,
            _ => self.runs.push(Run { old, new, count: 1 }),
        }
    }
}

pub fn kind(letter: char) -> Kind {
    match u32::from(letter) {
        9..=13 | 32 | 0x85 | 0xA0 | 0x1680 | 0x2000..=0x200B | 0x2028..=0x2029 | 0x202F | 0x205F | 0x3000 => {
            Kind::Space
        }
        _ if unicode::is_word(letter) => Kind::Word,
        _ => Kind::Mark,
    }
}

pub fn clusters(text: &[u16], range: Range<usize>) -> Vec<(Range<usize>, Kind)> {
    let mut found = Vec::new();
    each_cluster(&Letters::new(text), range, |range, kind| found.push((range, kind)));
    found
}

fn is_plain(unit: u16) -> bool {
    matches!(unit, 0x00..=0x7E | 0xA0..=0xAC | 0xAE..=0x2FF | 0x370..=0x482 | 0x48A..=0x52F | 0x2010..=0x2027
        | 0x2030..=0x205E | 0x20A0..=0x20BF | 0x2116 | 0x5D0..=0x5EA | 0x620..=0x64A | 0x3001..=0x3029 | 0x3041..=0x3096 | 0x30A1..=0x30FA | 0x4E00..=0x9FFF | 0xAC00..=0xD7A3)
        || unicode::stands_alone(unit.into())
}

fn each_cluster(letters: &Letters, range: Range<usize>, mut found: impl FnMut(Range<usize>, Kind)) {
    let units = letters.units;
    let is_hint = |unit: &u16| matches!(unit, 0xF860..=0xF86B);
    let has_hints = units[range.start.saturating_sub(4)..range.end].iter().any(is_hint);
    let is_edge = |at: usize| {
        (at == 0 || is_plain(units[at - 1]))
            && units.get(at).is_none_or(|&unit| is_plain(unit))
            && !(has_hints && units[at.saturating_sub(4)..at].iter().any(is_hint))
    };
    let kind_of = |part: &Range<usize>| {
        char::decode_utf16(units[part.clone()].iter().copied())
            .next()
            .map_or(Kind::Space, |letter| kind(letter.unwrap_or('\u{FFFD}')))
    };
    let mut at = range.start;
    let mut starts = at < range.end && is_edge(at);
    while at < range.end {
        let mut end = at + 1;
        if starts && is_edge(end) {
            found(at..end, kind_of(&(at..end)));
            at = end;
            continue;
        }
        while end < range.end && !is_edge(end) {
            end += 1;
        }
        let start = at;
        while at < end {
            let letter = letters.at(at);
            let part = letter.start.max(start)..letter.end.min(end);
            found(part.clone(), kind_of(&part));
            at = letter.end;
        }
        at = end;
        starts = is_edge(at);
    }
}

/// The range `NSString.rangeOfComposedCharacterSequence(at:)` gives for the unit at `at`.
pub fn composed_sequence(text: &[u16], at: usize) -> Range<usize> {
    Letters::new(text).at(at)
}

pub fn is_space_unit(text: &[u16], at: usize) -> bool {
    kind_at(&Letters::new(text), at) == Kind::Space
}

fn kind_at(letters: &Letters, at: usize) -> Kind {
    match letters.units[at] {
        unit @ 0..0x80 => kind(char::from(unit as u8)),
        _ => kind(letters.scalar(letters.at(at).start).0),
    }
}

fn shared_prefix(old: &[u16], new: &[u16]) -> usize {
    let same = |(old, new): &(&[u16; 32], &[u16; 32])| old == new;
    let skipped = old.as_chunks().0.iter().zip(new.as_chunks().0).take_while(same).count() * 32;
    skipped + old[skipped..].iter().zip(&new[skipped..]).take_while(|(old, new)| old == new).count()
}

fn shared_suffix(old: &[u16], new: &[u16]) -> usize {
    let same = |(old, new): &(&[u16; 32], &[u16; 32])| old == new;
    let skipped = old.as_rchunks().1.iter().rev().zip(new.as_rchunks().1.iter().rev()).take_while(same).count() * 32;
    let (old, new) = (&old[..old.len() - skipped], &new[..new.len() - skipped]);
    skipped + old.iter().rev().zip(new.iter().rev()).take_while(|(old, new)| old == new).count()
}

pub fn unit_window(old: &[u16], new: &[u16], committed: Option<Range<usize>>) -> Window {
    let shorter = old.len().min(new.len());
    let before = committed.as_ref().map_or(shorter, |r| r.start.min(shorter));
    let prefix = shared_prefix(&old[..before], &new[..before]);
    let after = committed.map_or(shorter, |r| new.len().saturating_sub(r.end)).min(shorter - prefix);
    let suffix = shared_suffix(&old[old.len() - after..], &new[new.len() - after..]);
    Window { old: prefix..old.len() - suffix, new: prefix..new.len() - suffix }
}

pub fn window(old: &[u16], new: &[u16], expand_to_space: bool) -> Window {
    window_of(&Letters::new(old), &Letters::new(new), expand_to_space)
}

fn window_of(a: &Letters, b: &Letters, expand_to_space: bool) -> Window {
    let (old, new) = (a.units, b.units);
    let shorter = old.len().min(new.len());
    let is_word_unit = |unit: u16| u8::try_from(unit).is_ok_and(|unit| unit.is_ascii_alphanumeric());
    let is_break = |old: &[u16], new: &[u16], at: usize, space: usize| {
        at >= 5
            && at + 1 < old.len()
            && (old[space] == 32 || !expand_to_space && !is_word_unit(old[space]))
            && old[at - 5..at + 2].iter().chain(&new[at - 5..at + 2]).all(|unit| (32..=126).contains(unit))
    };
    let units = unit_window(old, new, None);
    let prefix = units.old.start;
    if prefix == old.len() && prefix == new.len() {
        return units;
    }
    let longest = shorter - prefix;
    let suffix = old.len() - units.old.end;
    let starts_at_break = prefix < shorter && {
        let block = prefix / 256 * 256..shorter.min(prefix / 256 * 256 + 256);
        let at = prefix - block.start;
        at > 0 && is_break(&old[block.clone()], &new[block], at, at - 1)
    };
    let ends_at_break = suffix < longest && {
        let skipped = suffix / 256 * 256;
        let count = (longest - skipped).min(256);
        let block = |text: &[u16]| text.len() - skipped - count..text.len() - skipped;
        let at = count - (suffix - skipped);
        at < count && is_break(&old[block(old)], &new[block(new)], at, at)
    };
    let (mut start, mut end_a, mut end_b) = (prefix, old.len() - suffix, new.len() - suffix);
    let cluster = |letters: &Letters, at: usize| {
        let near = &letters.units[at.saturating_sub(4)..letters.units.len().min(at + 2)];
        if near.iter().all(|unit| (32..=126).contains(unit)) { at..at + 1 } else { letters.at(at) }
    };
    while !starts_at_break && start > 0 {
        let mut next = start;
        for letters in [a, b] {
            if start < letters.units.len() {
                next = next.min(cluster(letters, start).start);
            }
            let before = cluster(letters, start - 1);
            if before.end > start {
                next = next.min(before.start);
            }
        }
        if next == start {
            break;
        }
        start = next;
    }
    while !ends_at_break && end_a < old.len() && end_b < new.len() {
        let mut step = 0;
        for (letters, end) in [(a, end_a), (b, end_b)] {
            let after = cluster(letters, end);
            if after.start < end {
                step = step.max(after.end - end);
            }
            if end > start {
                step = step.max(cluster(letters, end - 1).end.saturating_sub(end));
            }
        }
        step = step.min(old.len() - end_a).min(new.len() - end_b);
        if step == 0 {
            break;
        }
        end_a += step;
        end_b += step;
    }
    let belongs = |letters: &Letters, range: Range<usize>| {
        let unit = letters.units[range.start];
        if range.len() == 1 && unit < 0x80 {
            return if expand_to_space { kind(char::from(unit as u8)) != Kind::Space } else { is_word_unit(unit) };
        }
        let kind = kind(letters.scalar(range.start).0);
        if expand_to_space { kind != Kind::Space } else { kind == Kind::Word }
    };
    let belongs_at = |letters: &Letters, at: usize| belongs(letters, cluster(letters, at));
    if !starts_at_break
        && start > 0
        && belongs_at(a, start - 1)
        && [a, b].iter().any(|letters| start < letters.units.len() && belongs_at(letters, start))
    {
        for _ in 0..LONGEST_STEP {
            if start == 0 || !belongs_at(a, start - 1) {
                break;
            }
            start = cluster(a, start - 1).start;
        }
    }
    if !ends_at_break
        && end_a < old.len()
        && end_b < new.len()
        && belongs_at(a, end_a)
        && (end_a > start && belongs_at(a, end_a - 1) || end_b > start && belongs_at(b, end_b - 1))
    {
        for _ in 0..LONGEST_STEP {
            if end_a == old.len() || end_b == new.len() || !belongs_at(a, end_a) {
                break;
            }
            let step = cluster(a, end_a).len().min(old.len() - end_a).min(new.len() - end_b);
            end_a += step;
            end_b += step;
        }
    }
    Window { old: start..end_a, new: start..end_b }
}

fn canonical(text: &[u16]) -> Cow<'_, [u16]> {
    if text.iter().all(|&unit| is_plain(unit) && !matches!(unit, 0x374 | 0x37E | 0x387)) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(loom_strings::canonical(&String::from_utf16_lossy(text)).encode_utf16().collect())
}

fn same(a: &[u16], b: &[u16]) -> bool {
    a == b || canonical(a) == canonical(b)
}

struct Part {
    range: Range<usize>,
    kind: Kind,
}

struct Side<'a> {
    units: &'a [u16],
    parts: Vec<Part>,
    tokens: Vec<Range<usize>>,
}

impl<'a> Side<'a> {
    fn new(letters: &Letters<'a>, range: Range<usize>) -> Self {
        let mut parts: Vec<Part> = Vec::new();
        let mut tokens: Vec<Range<usize>> = Vec::new();
        each_cluster(letters, range, |range, kind| {
            let at = parts.len();
            match tokens.last_mut() {
                Some(token) if kind == Kind::Word && token.end == at && parts[at - 1].kind == Kind::Word => {
                    token.end += 1
                }
                _ if kind != Kind::Space => tokens.push(at..at + 1),
                _ => {}
            }
            parts.push(Part { range, kind });
        });
        Self { units: letters.units, parts, tokens }
    }

    fn text(&self, token: &Range<usize>) -> Cow<'a, [u16]> {
        let parts = &self.parts[token.clone()];
        if parts.windows(2).all(|pair| pair[0].range.end == pair[1].range.start) {
            return Cow::Borrowed(&self.units[parts[0].range.start..parts[parts.len() - 1].range.end]);
        }
        parts.iter().flat_map(|part| &self.units[part.range.clone()]).copied().collect()
    }
}

fn longest_common(x: &[usize], y: &[Option<usize>], numbers: usize) -> impl Iterator<Item = (usize, usize)> {
    let (n, m) = (x.len(), y.len());
    let words = m.div_ceil(64);
    let mut places = vec![0_u64; numbers * words];
    for (j, number) in y.iter().rev().enumerate() {
        if let Some(number) = number {
            places[number * words + j / 64] |= 1 << (j % 64);
        }
    }
    let mut rows = vec![0_u64; (n + 2) * words];
    for i in (0..n).rev() {
        let (row, below) = rows[i * words..].split_at_mut(words);
        let mut carry = 0;
        for ((row, below), equal) in row.iter_mut().zip(below).zip(&places[x[i] * words..]) {
            let (sum, first) = (!*below).overflowing_add(!*below & equal);
            let (sum, second) = sum.overflowing_add(carry);
            carry = u64::from(first | second);
            *row = !(sum | !*below & !equal);
        }
    }
    let length = move |rows: &[u64], i: usize, j: usize| -> u32 {
        let (whole, rest) = ((m - j) / 64, (m - j) % 64);
        let row = &rows[i * words..][..words];
        let last = row.get(whole).map_or(0, |word| (word & ((1 << rest) - 1)).count_ones());
        last + row[..whole].iter().map(|word| word.count_ones()).sum::<u32>()
    };
    let (mut i, mut j) = (0, 0);
    let (mut here, mut below) = (length(&rows, 0, 0), length(&rows, 1, 0));
    let mut found = Vec::new();
    while i < n && j < m {
        if y[j] == Some(x[i]) {
            found.push((i, j));
            (i, j) = (i + 1, j + 1);
            (here, below) = (length(&rows, i, j), length(&rows, i + 1, j));
        } else if here == below {
            i += 1;
            below = length(&rows, i + 1, j);
        } else {
            j += 1;
            let step = |i: usize| (rows[i * words + (m - j) / 64] >> ((m - j) % 64) & 1) as u32;
            (here, below) = (here - step(i), below - step(i + 1));
        }
    }
    found.into_iter()
}

fn matching(a: &[Cow<[u16]>], b: &[Cow<[u16]>]) -> Vec<(usize, usize)> {
    let head = a.iter().zip(b).take_while(|(a, b)| same(a, b)).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(a, b)| same(a, b)).count();
    let mut found: Vec<_> = (0..head).map(|at| (at, at)).collect();
    let (n, m) = (a.len() - head - tail, b.len() - head - tail);
    if n > 0 && m > 0 && (n != 1 || m != 1) && n * m <= TOKEN_CELLS {
        let mut numbers = HashMap::new();
        let x: Vec<usize> = a[head..head + n]
            .iter()
            .map(|text| {
                let next = numbers.len();
                *numbers.entry(canonical(text)).or_insert(next)
            })
            .collect();
        let y: Vec<_> = b[head..head + m].iter().map(|text| numbers.get(&canonical(text)).copied()).collect();
        found.extend(longest_common(&x, &y, numbers.len()).map(|(i, j)| (head + i, head + j)));
    }
    found.extend((0..tail).map(|at| (a.len() - tail + at, b.len() - tail + at)));
    found
}

pub fn pairs_in(old: &[u16], new: &[u16], window: &Window) -> Pairs {
    let mut found = Pairs::default();
    add_changed(&Letters::new(old), &Letters::new(new), window, &mut found);
    found
}

pub fn pairs(old: &[u16], new: &[u16]) -> Pairs {
    let (a, b) = (Letters::new(old), Letters::new(new));
    let window = window_of(&a, &b, false);
    let mut found = Pairs::default();
    add_same(&a, 0..window.old.start, 0, &mut found);
    add_changed(&a, &b, &window, &mut found);
    add_same(&a, window.old.end..old.len(), window.new.end, &mut found);
    found
}

fn add_same(letters: &Letters, range: Range<usize>, new: usize, found: &mut Pairs) {
    let start = range.start;
    each_cluster(letters, range, |range, kind| {
        if kind != Kind::Space {
            found.push(range.start, range.start - start + new);
        }
    });
}

fn add_changed(old: &Letters, new: &Letters, window: &Window, found: &mut Pairs) {
    if window.old.is_empty() || window.new.is_empty() {
        return;
    }
    let (a, b) = (Side::new(old, window.old.clone()), Side::new(new, window.new.clone()));
    let add_token = |found: &mut Pairs, i: usize, j: usize| {
        for (x, y) in a.tokens[i].clone().zip(b.tokens[j].clone()) {
            found.push(a.parts[x].range.start, b.parts[y].range.start);
        }
    };
    let is_same = |(x, y): &(&Range<usize>, &Range<usize>)| same(&a.text(x), &b.text(y));
    let head = a.tokens.iter().zip(&b.tokens).take_while(is_same).count();
    let tail = a.tokens[head..].iter().rev().zip(b.tokens[head..].iter().rev()).take_while(is_same).count();
    let (end_a, end_b) = (a.tokens.len() - tail, b.tokens.len() - tail);
    (0..head).for_each(|at| add_token(found, at, at));
    if head < end_a && head < end_b {
        let texts_a: Vec<_> = a.tokens[head..end_a].iter().map(|token| a.text(token)).collect();
        let texts_b: Vec<_> = b.tokens[head..end_b].iter().map(|token| b.text(token)).collect();
        let (mut i, mut j) = (head, head);
        for (x, y) in matching(&texts_a, &texts_b) {
            add_letters(&a, &b, i..head + x, j..head + y, found);
            add_token(found, head + x, head + y);
            (i, j) = (head + x + 1, head + y + 1);
        }
        add_letters(&a, &b, i..end_a, j..end_b, found);
    }
    (0..tail).for_each(|at| add_token(found, end_a + at, end_b + at));
}

fn add_letters(a: &Side, b: &Side, tokens_a: Range<usize>, tokens_b: Range<usize>, found: &mut Pairs) {
    let parts = |side: &Side, tokens: Range<usize>| -> Vec<usize> {
        side.tokens[tokens].iter().flat_map(Range::clone).take(LETTER_SPAN + 1).collect()
    };
    let (x, y) = (parts(a, tokens_a), parts(b, tokens_b));
    let longest = x.len().max(y.len());
    if longest == 0 || longest > LETTER_SPAN || x.len().min(y.len()) * 2 < longest {
        return;
    }
    let texts_a: Vec<_> = x.iter().map(|&at| a.text(&(at..at + 1))).collect();
    let texts_b: Vec<_> = y.iter().map(|&at| b.text(&(at..at + 1))).collect();
    let matched = matching(&texts_a, &texts_b);
    if matched.len() * 2 >= longest {
        matched.iter().for_each(|&(i, j)| found.push(a.parts[x[i]].range.start, b.parts[y[j]].range.start));
    }
}
