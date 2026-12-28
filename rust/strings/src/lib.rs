#![forbid(unsafe_code)]

mod capitals;
mod characters;
mod emoji;
mod keys;
mod percent;

pub use capitals::capitalized;
pub use characters::{character_length, characters, splits_between};
pub use emoji::{emoji_properties, has_emoji_style, is_emoji};
pub use keys::key_order;
pub use percent::percent_encoded;

use std::borrow::Cow;
use std::cmp::Ordering;

const CLASSES: &[[u8; 5]] = include_bytes!("../unicode/classes.bin").as_chunks().0;
const INDEXES: &[[u8; 7]] = include_bytes!("../unicode/indexes.bin").as_chunks().0;
const VALUES: &[[u8; 4]] = include_bytes!("../unicode/values.bin").as_chunks().0;
const PAIRS: &[[u8; 12]] = include_bytes!("../unicode/pairs.bin").as_chunks().0;
const CHANGING: &[[u8; 4]] = include_bytes!("../unicode/changing.bin").as_chunks().0;

static CHANGES: [u64; 1024] = {
    let mut bits = [0; 1024];
    let mut edge = 0;
    while edge < CHANGING.len() {
        let (mut at, end) = (u32::from_le_bytes(CHANGING[edge]), u32::from_le_bytes(CHANGING[edge + 1]));
        while at < end && at < 0x10000 {
            bits[at as usize / 64] |= 1 << (at % 64);
            at += 1;
        }
        edge += 2;
    }
    bits
};

pub fn canonical(text: &str) -> Cow<'_, str> {
    if text.is_ascii() || text.chars().all(stands_alone) { Cow::Borrowed(text) } else { Cow::Owned(composed(text)) }
}

pub fn macos_file_name(text: &str) -> String {
    fn flush(output: &mut String, marks: &mut Vec<(u32, u8)>) {
        marks.sort_by_key(|&(_, class)| class);
        output.extend(marks.drain(..).filter_map(|(scalar, _)| char::from_u32(scalar)));
    }

    let mut output = String::with_capacity(text.len());
    let mut marks = Vec::new();
    let mut append = |scalar, class| {
        if class == 0 {
            if !marks.is_empty() {
                flush(&mut output, &mut marks);
            }
            output.extend(char::from_u32(scalar));
        } else {
            marks.push((scalar, class));
        }
    };
    for c in text.chars() {
        let class = combining_class(c);
        match u32::from(c) {
            0..=127 | 0x2000..=0x2fff | 0xf900..=0xfaff | 0x105c9 | 0x105e4 | 0x2f800..=0x2faff => {
                append(c.into(), class)
            }
            _ => decompose(c, class, &mut append),
        }
    }
    flush(&mut output, &mut marks);
    output
}

#[inline]
pub fn equal(a: &str, b: &str) -> bool {
    if a.as_ptr() == b.as_ptr() {
        return a.len() == b.len();
    }
    equal_contents(a, b)
}

fn equal_contents(a: &str, b: &str) -> bool {
    match difference(a, b) {
        None => a.len() == b.len(),
        Some(place) => !(a.as_bytes()[place] | b.as_bytes()[place]).is_ascii() && composed_order(a, b, place).0.is_eq(),
    }
}

#[inline]
pub fn less(a: &str, b: &str) -> bool {
    precedence(a, b).is_lt()
}

pub fn precedence(a: &str, b: &str) -> Ordering {
    let Some(place) = difference(a, b) else { return a.len().cmp(&b.len()) };
    if let Some(order) = plain_order(a, b, place) {
        return order;
    }
    let (order, is_start) = composed_order(a, b, place);
    if is_start { a.len().cmp(&b.len()) } else { order }
}

pub fn order(a: &str, b: &str) -> Ordering {
    match difference(a, b) {
        None if a.len() == b.len() => Ordering::Equal,
        None => composed_order(a, b, a.len().min(b.len())).0,
        Some(place) => plain_order(a, b, place).unwrap_or_else(|| composed_order(a, b, place).0),
    }
}

#[inline]
fn difference(a: &str, b: &str) -> Option<usize> {
    let length = a.len().min(b.len());
    let (a, b) = (&a.as_bytes()[..length], &b.as_bytes()[..length]);
    if length < 8 {
        if length < 4 {
            return a.iter().zip(b).position(|(a, b)| a != b);
        }
        let word = |text: &[u8; 4]| u32::from_le_bytes(*text);
        let diff = word(a.first_chunk()?) ^ word(b.first_chunk()?);
        if diff != 0 {
            return Some(diff.trailing_zeros() as usize / 8);
        }
        let diff = word(a.last_chunk()?) ^ word(b.last_chunk()?);
        return (diff != 0).then(|| length - 4 + diff.trailing_zeros() as usize / 8);
    }
    let differs = |(a, b): (&[u8; 64], &[u8; 64])| a.iter().zip(b).fold(0, |bits, (a, b)| bits | (a ^ b)) != 0;
    let blocks = a.as_chunks().0.iter().zip(b.as_chunks().0);
    let mut place = { blocks }.position(differs).unwrap_or(length / 64) * 64;
    let word = |text: &[u8], place: usize| text[place..].first_chunk().map(|bytes| u64::from_le_bytes(*bytes));
    while place < length {
        let start = place.min(length - 8);
        let (x, y) = (word(a, start)?, word(b, start)?);
        if x != y {
            return Some(start + (x ^ y).trailing_zeros() as usize / 8);
        }
        place = start + 8;
    }
    None
}

#[inline]
fn plain_order(a: &str, b: &str, place: usize) -> Option<Ordering> {
    let (x, y) = (a.as_bytes(), b.as_bytes());
    let (left, right) = (x[place], y[place]);
    if !(left | right).is_ascii() {
        return None;
    }
    let simple = |bytes: &[u8]| bytes.get(place + 1).is_none_or(|&next| next < 0xcc);
    (simple(x) && simple(y)).then(|| left.cmp(&right))
}

fn composed_order<'a>(mut a: &'a str, mut b: &'a str, mut place: usize) -> (Ordering, bool) {
    let is_apart = |c: Option<char>| c.is_none_or(stands_alone);
    let mut composers = None;
    loop {
        while !a.is_char_boundary(place) {
            place -= 1;
        }
        let (mut x, mut y) = (a[place..].chars(), b[place..].chars());
        let (c, d) = (x.next(), y.next());
        if !is_apart(c) || !is_apart(d) {
            place = a[..place].char_indices().rfind(|&(_, c)| stands_alone(c)).map_or(0, |(place, _)| place);
        } else if c.is_none() || d.is_none() || is_apart(x.next()) && is_apart(y.next()) {
            return (c.cmp(&d), c.is_none() || d.is_none());
        }
        (a, b) = (&a[place..], &b[place..]);
        if let Some((x, after_x)) = joined(a)
            && let Some((y, after_y)) = joined(b)
        {
            if x != y {
                return (x.cmp(&y), false);
            }
            (a, b) = (&a[after_x..], &b[after_y..]);
        } else if let Some(answer) = pieces_order(&mut a, &mut b, composers.get_or_insert_default()) {
            return answer;
        }
        place = match difference(a, b) {
            None if a.len() == b.len() => return (Ordering::Equal, false),
            None => a.len().min(b.len()),
            Some(place) => place,
        };
    }
}

fn pieces_order<'a>(a: &mut &'a str, b: &mut &'a str, [x, y]: &mut [Composer; 2]) -> Option<(Ordering, bool)> {
    x.text.clear();
    y.text.clear();
    x.compose_piece(a);
    y.compose_piece(b);
    let mut same = 0;
    loop {
        let length = x.text.len().min(y.text.len());
        let (p, q) = (&x.text.as_bytes()[same..length], &y.text.as_bytes()[same..length]);
        if p != q {
            return Some((p.cmp(q), false));
        }
        same = length;
        let order = x.text.len().cmp(&y.text.len());
        let (composer, rest) = match order {
            Ordering::Equal => return None,
            Ordering::Less => (&mut *x, &mut *a),
            Ordering::Greater => (&mut *y, &mut *b),
        };
        if rest.is_empty() {
            return Some((order, true));
        }
        composer.add_piece(rest);
    }
}

pub fn stands_alone(c: char) -> bool {
    match u32::from(c) {
        ..0x300 => true,
        c @ ..0x10000 => CHANGES[c as usize / 64] >> (c % 64) & 1 == 0,
        c => CHANGING.partition_point(|&edge| u32::from_le_bytes(edge) <= c).is_multiple_of(2),
    }
}

fn joined(text: &str) -> Option<(char, usize)> {
    let mut letters = text.char_indices();
    let mut whole = letters.next().map(|(_, c)| c).filter(|&c| stands_alone(c))?;
    for (place, c) in letters {
        if stands_alone(c) {
            return Some((whole, place));
        }
        let Some(next) = compose(whole.into(), c.into()).and_then(char::from_u32) else { return swapped(text) };
        whole = next;
    }
    Some((whole, text.len()))
}

fn swapped(text: &str) -> Option<(char, usize)> {
    let mut letters = text.chars();
    let (letter, first, second) = (letters.next()?, letters.next()?, letters.next()?);
    let (class, next) = (combining_class(first), combining_class(second));
    if class == next || class == 0 || next == 0 || letters.clone().next().is_some_and(|c| !stands_alone(c)) {
        return None;
    }
    let whole = compose(compose(letter.into(), second.into())?, first.into())?;
    Some((char::from_u32(whole)?, text.len() - letters.as_str().len()))
}

fn row<const N: usize>(rows: &'static [[u8; N]], scalar: u32) -> Option<&'static [u8; N]> {
    rows.binary_search_by_key(&scalar, |row| u32::from_le_bytes([row[0], row[1], row[2], row[3]]))
        .ok()
        .map(|i| &rows[i])
}

fn combining_class(c: char) -> u8 {
    if stands_alone(c) { 0 } else { row(CLASSES, c.into()).map_or(0, |row| row[4]) }
}

fn decompose(c: char, class: u8, mut append: impl FnMut(u32, u8)) {
    let scalar = u32::from(c);
    if let Some(syllable) = scalar.checked_sub(0xac00).filter(|&syllable| syllable < 11172) {
        append(0x1100 + syllable / 588, 0);
        append(0x1161 + syllable / 28 % 21, 0);
        if syllable % 28 != 0 {
            append(0x11a7 + syllable % 28, 0);
        }
    } else if let Some(row) = row(INDEXES, scalar) {
        let start = usize::from(u16::from_le_bytes([row[4], row[5]]));
        for part in VALUES[start..][..usize::from(row[6])].iter().map(|&value| u32::from_le_bytes(value)) {
            append(part, char::from_u32(part).map_or(0, combining_class));
        }
    } else {
        append(scalar, class);
    }
}

fn compose(first: u32, second: u32) -> Option<u32> {
    match (first, second) {
        (0x1100..0x1113, 0x1161..0x1176) => Some(0xac00 + ((first - 0x1100) * 21 + second - 0x1161) * 28),
        (0xac00..0xd7a4, 0x11a8..0x11c3) if (first - 0xac00).is_multiple_of(28) => Some(first + second - 0x11a7),
        _ => {
            let word = |row: &[u8; 12], i: usize| u32::from_le_bytes([row[i], row[i + 1], row[i + 2], row[i + 3]]);
            let place = PAIRS.binary_search_by_key(&(first, second), |row| (word(row, 0), word(row, 4))).ok()?;
            Some(word(&PAIRS[place], 8))
        }
    }
}

#[derive(Default)]
struct Composer {
    text: String,
    starter: Option<u32>,
    marks: Vec<(u32, u8)>,
    segment: Vec<(u32, u8)>,
}

impl Composer {
    fn push(&mut self, scalar: u32) {
        self.text.extend(char::from_u32(scalar));
    }

    fn add_piece(&mut self, rest: &mut &str) {
        if let Some((whole, end)) = joined(rest) {
            self.text.push(whole);
            *rest = &rest[end..];
        } else {
            self.compose_piece(rest);
        }
    }

    fn compose_piece(&mut self, rest: &mut &str) {
        let end = rest.char_indices().skip(1).find(|&(_, c)| stands_alone(c)).map_or(rest.len(), |(place, _)| place);
        if rest[..end].chars().next_back().is_some_and(stands_alone) {
            self.text.push_str(&rest[..end]);
            *rest = &rest[end..];
            return;
        }
        for c in rest[..end].chars() {
            let class = combining_class(c);
            if class == 0 {
                self.emit();
            }
            decompose(c, class, |part, class| self.segment.push((part, class)));
        }
        self.emit();
        self.flush();
        *rest = &rest[end..];
    }

    fn emit(&mut self) {
        let mut segment = std::mem::take(&mut self.segment);
        segment.sort_by_key(|&(_, class)| class);
        segment.drain(..).for_each(|(scalar, class)| self.add(scalar, class));
        self.segment = segment;
    }

    fn flush(&mut self) {
        if let Some(starter) = self.starter.take() {
            self.push(starter);
        }
        for i in 0..self.marks.len() {
            self.push(self.marks[i].0);
        }
        self.marks.clear();
    }

    fn add(&mut self, scalar: u32, class: u8) {
        let Some(starter) = self.starter else {
            if class == 0 {
                self.starter = Some(scalar)
            } else {
                self.push(scalar)
            }
            return;
        };
        let reachable = self.marks.last().is_none_or(|&(_, last)| last < class);
        if let Some(composed) = reachable.then(|| compose(starter, scalar)).flatten() {
            self.starter = Some(composed);
        } else if class == 0 {
            self.flush();
            self.starter = Some(scalar);
        } else {
            self.marks.push((scalar, class));
        }
    }
}

fn composed(mut text: &str) -> String {
    let mut composer = Composer { text: String::with_capacity(text.len()), ..Composer::default() };
    while let Some(place) = text.char_indices().find(|&(_, c)| !stands_alone(c)).map(|(place, _)| place) {
        let start = text[..place].char_indices().next_back().map_or(0, |(start, _)| start);
        composer.text.push_str(&text[..start]);
        text = &text[start..];
        composer.add_piece(&mut text);
    }
    composer.text.push_str(text);
    composer.text
}
