const EDGES: &[[u8; 4]] = include_bytes!("../unicode/characters.bin").as_chunks().0;

#[derive(Clone, Copy, PartialEq)]
enum Class {
    Other,
    Control,
    Mark,
    Spacing,
    Prepending,
    Picture,
    Consonant,
    RegionalIndicator,
}

static FREQUENT: [Class; 0x3400] = classes(0);
const EMOJI_START: u32 = 0x1f000;
static EMOJI: [Class; 0xb00] = classes(EMOJI_START);

const fn classes<const N: usize>(start: u32) -> [Class; N] {
    let mut classes = [Class::Other; N];
    let mut edge = 0;
    while edge + 1 < EDGES.len() {
        let mut at = (u32::from_le_bytes(EDGES[edge]) >> 3).saturating_sub(start);
        let end = (u32::from_le_bytes(EDGES[edge + 1]) >> 3).saturating_sub(start);
        while at < end && at < N as u32 {
            classes[at as usize] = if let Some(c) = char::from_u32(start + at)
                && is_flag(c)
            {
                Class::RegionalIndicator
            } else {
                Class::of(EDGES[edge])
            };
            at += 1;
        }
        edge += 1;
    }
    classes
}

static PLAIN: [u64; 0x800] = {
    let mut bits = [u64::MAX; 0x800];
    let mut edge = 0;
    while edge + 1 < EDGES.len() {
        if matches!(Class::of(EDGES[edge]), Class::Mark | Class::Spacing | Class::Prepending) {
            bits = without(bits, u32::from_le_bytes(EDGES[edge]) >> 3, u32::from_le_bytes(EDGES[edge + 1]) >> 3);
        }
        edge += 1;
    }
    bits = without(bits, 0xd, 0xe);
    bits = without(bits, 0x1100, 0x1200);
    bits = without(bits, 0xa960, 0xa980);
    bits = without(bits, 0xd7b0, 0xd800);
    without(bits, 0x1f1e6, 0x1f200)
};

const fn without(mut bits: [u64; 0x800], mut at: u32, end: u32) -> [u64; 0x800] {
    while at < end && at < 0x20000 {
        bits[at as usize / 64] &= !(1 << (at % 64));
        at += 1;
    }
    bits
}

static LEADS: [u8; 0x100] = {
    let mut lengths = [0; 0x100];
    let mut lead = 0xc2;
    while lead < 0xf0 {
        let (length, mut place, end) =
            if lead < 0xe0 { (2, lead & 31, (lead & 31) + 1) } else { (3, (lead & 15) * 64, (lead & 15) * 64 + 64) };
        while place < end && PLAIN[place] == u64::MAX {
            place += 1;
        }
        if place == end {
            lengths[lead] = length;
        }
        lead += 1;
    }
    lengths
};

#[inline]
fn plain_length(text: &[u8]) -> usize {
    let holds = |place: usize, last: u8| PLAIN.get(place).is_some_and(|bits| bits >> (last & 63) & 1 != 0);
    let part = |byte: u8| usize::from(byte & 63);
    match *text {
        [lead, ..] if lead.is_ascii() => usize::from(lead != b'\r'),
        [lead, ..] if LEADS[usize::from(lead)] != 0 => usize::from(LEADS[usize::from(lead)]),
        [lead @ 0xc2..=0xdf, last, ..] if holds(part(lead & 31), last) => 2,
        [lead @ 0xe0..=0xef, middle, last, ..] if holds(part(lead & 15) << 6 | part(middle), last) => 3,
        [lead @ 0xf0..=0xff, second, third, last, ..]
            if holds(part(lead & 7) << 12 | part(second) << 6 | part(third), last) =>
        {
            4
        }
        _ => 0,
    }
}

impl Class {
    const fn of(edge: [u8; 4]) -> Self {
        match edge[0] & 7 {
            1 => Self::Control,
            2 => Self::Mark,
            3 => Self::Spacing,
            4 => Self::Prepending,
            5 => Self::Picture,
            6 => Self::Consonant,
            _ => Self::Other,
        }
    }
}

#[inline]
fn class(c: char) -> Class {
    let value = u32::from(c);
    match FREQUENT.get(value as usize) {
        Some(class) => *class,
        None if (EMOJI_START..EMOJI_START + EMOJI.len() as u32).contains(&value) => {
            EMOJI[(value - EMOJI_START) as usize]
        }
        None if matches!(value, 0x3400..0xa66f | 0xac00..0xd7a4) => Class::Other,
        None => {
            let end = (value + 1) << 3;
            let after = EDGES.partition_point(|edge| u32::from_le_bytes(*edge) < end);
            Class::of(EDGES[after - 1])
        }
    }
}

fn joins_syllable(before: char, after: char) -> bool {
    let is_leading = |c| matches!(c, '\u{1100}'..='\u{115f}' | '\u{a960}'..='\u{a97c}');
    let is_vowel = |c| matches!(c, '\u{1160}'..='\u{11a7}' | '\u{d7b0}'..='\u{d7c6}');
    let is_trailing = |c| matches!(c, '\u{11a8}'..='\u{11ff}' | '\u{d7cb}'..='\u{d7fb}');
    let is_whole = |c| matches!(c, '\u{ac00}'..='\u{d7a3}');
    let is_open = |c| is_whole(c) && (u32::from(c) - 0xac00).is_multiple_of(28);
    match after {
        ..'\u{1100}' => false,
        _ if is_leading(after) || is_whole(after) => is_leading(before),
        _ if is_vowel(after) => is_leading(before) || is_vowel(before) || is_open(before),
        _ if is_trailing(after) => is_vowel(before) || is_trailing(before) || is_whole(before),
        _ => false,
    }
}

const fn is_flag(c: char) -> bool {
    matches!(c, '\u{1f1e6}'..='\u{1f1ff}')
}

fn is_linker(c: char) -> bool {
    matches!(c, '\u{94d}' | '\u{9cd}' | '\u{acd}' | '\u{b4d}' | '\u{c4d}' | '\u{d4d}')
}

pub fn splits_between(before: char, after: char) -> bool {
    match (class(before), class(after)) {
        (Class::Control, _) | (_, Class::Control) => before != '\r' || after != '\n',
        (_, Class::Mark | Class::Spacing) | (Class::Prepending, _) => false,
        (_, Class::Picture) => before != '\u{200d}',
        (kind, Class::Consonant) => kind != Class::Mark,
        (_, next) => next != Class::RegionalIndicator && !joins_syllable(before, after),
    }
}

#[inline]
pub fn character_length(text: &str) -> usize {
    let bytes = text.as_bytes();
    let length = plain_length(bytes);
    if length != 0 && (length == bytes.len() || plain_length(&bytes[length..]) != 0) {
        length
    } else {
        long_character_length(text)
    }
}

fn long_character_length(text: &str) -> usize {
    let mut letters = text.char_indices();
    let Some((_, mut before)) = letters.next() else { return 0 };
    let mut kind = class(before);
    let mut has_picture = kind == Class::Picture;
    let mut has_consonant = kind == Class::Consonant;
    let mut is_linked = false;
    let mut is_half_flag = kind == Class::RegionalIndicator;
    for (at, c) in letters {
        let next = class(c);
        let joins = match (kind, next) {
            (Class::Control, _) | (_, Class::Control) => before == '\r' && c == '\n',
            (_, Class::Mark | Class::Spacing) | (Class::Prepending, _) => true,
            (_, Class::Picture) if before == '\u{200d}' => has_picture,
            (_, Class::Consonant) => is_linked,
            (_, Class::RegionalIndicator) => is_half_flag,
            _ => joins_syllable(before, c),
        };
        if !joins {
            return at;
        }
        is_half_flag = next == Class::RegionalIndicator && !is_half_flag;
        has_picture = next == Class::Picture || has_picture && next == Class::Mark && before != '\u{200d}';
        has_consonant = next == Class::Consonant || has_consonant && next == Class::Mark && c != '\u{200c}';
        is_linked = has_consonant && next == Class::Mark && (is_linked || is_linker(c));
        (before, kind) = (c, next);
    }
    text.len()
}

pub fn characters(text: &str) -> impl Iterator<Item = &str> {
    let (mut rest, mut length) = (text, plain_length(text.as_bytes()));
    std::iter::from_fn(move || {
        let mut next = plain_length(&rest.as_bytes()[length..]);
        if length == 0 || next == 0 && length < rest.len() {
            length = long_character_length(rest);
            next = plain_length(&rest.as_bytes()[length..]);
        }
        let (first, after) = rest.split_at(length);
        (rest, length) = (after, next);
        (!first.is_empty()).then_some(first)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_match_the_unicode_table() {
        for c in '\0'..=char::MAX {
            let after = EDGES.partition_point(|edge| u32::from_le_bytes(*edge) >> 3 <= u32::from(c));
            let expected = Class::of(EDGES[after - 1]);
            if is_flag(c) {
                assert!(class(c) == Class::RegionalIndicator && expected == Class::Other, "{c:?}");
            } else {
                assert!(class(c) == expected, "{c:?}");
            }
        }
    }

    #[test]
    fn plain_letters_end_where_the_rules_end_them() {
        for c in '\0'..='\u{20001}' {
            let text = format!("{c}й{c}\u{301}{c}\u{200d}{c}🇷{c}\u{1100}{c}\u{ac01}{c}क{c}");
            let mut rest = &text[..];
            for character in characters(&text) {
                let length = long_character_length(rest);
                assert_eq!((character.len(), character_length(rest)), (length, length), "{text:?}");
                rest = &rest[length..];
            }
            assert!(rest.is_empty());
        }
    }
}
