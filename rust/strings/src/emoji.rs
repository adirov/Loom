const EMOJI: u8 = 1;
const EMOJI_PRESENTATION: u8 = 2;
const PAGE_COUNT: usize = 26;

struct Tables {
    index: [u8; 0x1100],
    pages: [[u8; 256]; PAGE_COUNT],
}

const fn next_number(bytes: &[u8], mut at: usize) -> (u32, usize) {
    while at < bytes.len() && bytes[at] <= b' ' {
        at += 1;
    }
    let mut value = 0u32;
    while at < bytes.len() && bytes[at].is_ascii_digit() {
        value = value * 10 + (bytes[at] - b'0') as u32;
        at += 1;
    }
    (value, at)
}

const fn build_tables() -> Tables {
    let bytes = include_bytes!("../unicode/emoji-properties.tsv");
    let mut index = [0u8; 0x1100];
    let mut pages = [[0u8; 256]; PAGE_COUNT];
    let mut used = 1usize;
    let mut at = 0;
    while at < bytes.len() {
        while at < bytes.len() && bytes[at] <= b' ' {
            at += 1;
        }
        if at >= bytes.len() {
            break;
        }
        let (start, next) = next_number(bytes, at);
        let (end, next) = next_number(bytes, next);
        let (flags, next) = next_number(bytes, next);
        at = next;
        let mut scalar = start;
        while scalar <= end {
            let page = (scalar >> 8) as usize;
            let slot = if index[page] == 0 {
                assert!(used < PAGE_COUNT);
                index[page] = used as u8;
                used += 1;
                used - 1
            } else {
                index[page] as usize
            };
            pages[slot][(scalar & 0xff) as usize] = flags as u8;
            scalar += 1;
        }
    }
    Tables { index, pages }
}

static TABLES: Tables = build_tables();

#[inline]
pub fn emoji_properties(letter: char) -> u8 {
    let scalar = u32::from(letter) as usize;
    TABLES.pages[usize::from(TABLES.index[scalar >> 8])][scalar & 0xff]
}

pub fn has_emoji_style(character: &str) -> bool {
    let mut letters = character.chars();
    match letters.next() {
        Some('0'..='9' | '#' | '*') => letters.any(|letter| letter == '\u{20e3}'),
        Some(first) => letters.next() == Some('\u{fe0f}') && emoji_properties(first) & EMOJI != 0,
        None => false,
    }
}

pub fn is_emoji(character: &str) -> bool {
    if character.len() < 2 {
        return false;
    }
    let mut letters = character.chars();
    let Some(first) = letters.next() else {
        return false;
    };
    let Some(second) = letters.next() else {
        return !first.is_ascii() && emoji_properties(first) & EMOJI_PRESENTATION != 0;
    };
    let enough = EMOJI | EMOJI_PRESENTATION;
    if (!first.is_ascii() && emoji_properties(first) & enough != 0)
        || (!second.is_ascii() && emoji_properties(second) & enough != 0)
        || letters.clone().any(|letter| !letter.is_ascii() && emoji_properties(letter) & enough != 0)
    {
        return true;
    }
    match first {
        '0'..='9' | '#' | '*' => second == '\u{20e3}' || letters.any(|letter| letter == '\u{20e3}'),
        _ => second == '\u{fe0f}' && emoji_properties(first) & EMOJI != 0,
    }
}
