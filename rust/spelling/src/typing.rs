use crate::text::Script;

const DOUBLE_QUOTE: u16 = 0x22;
const QUOTE: u16 = 0x27;
const HYPHEN: u16 = 0x2D;
const APOSTROPHE: [u16; 1] = [0x2019];
const DASH: [u16; 1] = [0x2014];
const SINGLE_OPENERS: [u16; 5] = [0x2018, 0x2019, 0x201A, 0x2039, 0x203A];
const OPENERS: [u16; 6] = [0x28, 0x5B, 0x7B, HYPHEN, 0x2013, 0x2014];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuoteMarks<'a> {
    pub open: &'a [u16],
    pub close: &'a [u16],
    pub inner_open: &'a [u16],
    pub inner_close: &'a [u16],
}

impl QuoteMarks<'_> {
    fn nests_doubles(&self) -> bool {
        !SINGLE_OPENERS.iter().any(|mark| self.inner_open == [*mark])
    }

    fn opens_after(&self, letter: u16) -> bool {
        is_space(letter) || OPENERS.contains(&letter) || self.open == [letter] || self.inner_open == [letter]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Substitution<'a> {
    pub is_dash: bool,
    pub location: usize,
    pub length: usize,
    pub replacement: &'a [u16],
}

pub fn dashes(letters: &[u16]) -> Vec<Substitution<'static>> {
    let mut found = Vec::new();
    for (location, part) in letters.windows(4).enumerate() {
        let [before, first, second, after] = [part[0], part[1], part[2], part[3]];
        let stays = [HYPHEN, 0x3C, 0x21].contains(&before) || [HYPHEN, 0x3E].contains(&after) || is_newline(before);
        if first == HYPHEN && second == HYPHEN && !stays && (!is_space(before) || is_space(after)) {
            found.push(Substitution { is_dash: true, location: location + 1, length: 2, replacement: &DASH });
        }
    }
    found
}

pub fn quotes<'a>(letters: &[u16], marks: impl Fn(Option<Script>) -> QuoteMarks<'a>) -> Vec<Substitution<'a>> {
    let mut found = Vec::new();
    if !letters.iter().any(|&letter| letter == DOUBLE_QUOTE || letter == QUOTE) {
        return found;
    }
    let (mut opened, mut script): (Vec<bool>, Option<Script>) = (Vec::new(), None);
    for (at, &letter) in letters.iter().enumerate() {
        script = Script::of(letter).or(script);
        if is_newline(letter) {
            opened.clear();
        }
        let marks = marks(script);
        let inside = at > 0 && letters.get(at + 1).is_some_and(|&next| Script::of(letters[at - 1]).and(Script::of(next)).is_some());
        if letter != DOUBLE_QUOTE && letter != QUOTE {
            let closes = |inner: &bool| [letter] == *if *inner { marks.inner_close } else { marks.close };
            if let Some(place) = opened.iter().rposition(closes) {
                if !inside {
                    opened.truncate(place);
                }
            } else if marks.open == [letter] || marks.inner_open == [letter] {
                opened.push(marks.open != [letter]);
            }
            continue;
        }
        let before = at.checked_sub(1).map(|before| letters[before]);
        let after_digit = before.is_some_and(|before| (0x30..=0x39).contains(&before));
        let mut add = |replacement: &'a [u16]| found.push(Substitution { is_dash: false, location: at, length: 1, replacement });
        let closed = |inner: &bool| if letter == QUOTE { *inner } else { marks.nests_doubles() || !*inner };
        if before.is_none_or(|before| marks.opens_after(before)) {
            let is_inner = letter == QUOTE || marks.nests_doubles() && !opened.is_empty();
            add(if is_inner { marks.inner_open } else { marks.open });
            opened.push(is_inner);
        } else if let Some(place) = opened.iter().rposition(closed).filter(|_| !inside) {
            add(if opened[place] { marks.inner_close } else { marks.close });
            opened.truncate(place);
        } else if letter == QUOTE {
            if !after_digit {
                add(&APOSTROPHE);
            }
        } else if !after_digit && script != Some(Script::Hebrew) {
            add(marks.close);
        }
    }
    found
}

fn is_newline(letter: u16) -> bool {
    matches!(letter, 0x0A | 0x0D | 0x2028 | 0x2029)
}

fn is_space(letter: u16) -> bool {
    char::from_u32(letter.into()).is_some_and(char::is_whitespace)
}
