use crate::buffer::{CodeBuffer, CodeChange};
use crate::range::NsRange;
use crate::text::{composed, units};

#[derive(Clone, Debug, PartialEq, Eq)]
struct PreparedQuery {
    wanted: String,
    inside: bool,
    multiline: bool,
}

impl PreparedQuery {
    fn new(query: &str) -> Self {
        let query_units = units(query);
        Self {
            wanted: key(&query_units),
            inside: match query_units.as_slice() {
                &[lead @ 0xD800..=0xDBFF, trail, ..] => composed(&[97, lead, trail], 1).start == 0,
                &[first, ..] => composed(&[97, first], 1).start == 0,
                [] => false,
            },
            multiline: query_units.contains(&10),
        }
    }
}

/// The places of a search text in a buffer, found without regard to case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeMatches {
    query: String,
    prepared: PreparedQuery,
    ranges: Vec<NsRange>,
}

/// The few letters whose case folding is not their lower case.
fn push_folded(out: &mut String, letter: char) {
    let folded: &'static str = match letter {
        'ß' => "ss",
        'ς' => "σ",
        'ſ' => "s",
        'ŉ' => "\u{2bc}n",
        '\u{fb00}' => "ff",
        '\u{fb01}' => "fi",
        '\u{fb02}' => "fl",
        '\u{fb03}' => "ffi",
        '\u{fb04}' => "ffl",
        '\u{fb05}' | '\u{fb06}' => "st",
        _ => "",
    };
    if folded.is_empty() {
        out.push(letter);
    } else {
        out.push_str(folded);
    }
}

/// A composed character sequence without case, in one canonical form, so that `é` and `e` with an accent are one.
fn key(units: &[u16]) -> String {
    let mut folded = String::with_capacity(units.len());
    for letter in char::decode_utf16(units.iter().copied()) {
        for lower in letter.unwrap_or('\u{FFFD}').to_lowercase() {
            push_folded(&mut folded, lower);
        }
    }
    loom_strings::canonical(&folded).into_owned()
}

impl CodeMatches {
    pub const LIMIT: usize = 5000;

    pub fn new(query: &str, buffer: &CodeBuffer) -> Self {
        let prepared = PreparedQuery::new(query);
        let ranges = Self::find(&prepared, buffer.units(), 0, buffer.length());
        Self { query: query.to_string(), prepared, ranges }
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn ranges(&self) -> &[NsRange] {
        &self.ranges
    }

    /// Searches only the lines a change touched, and moves the matches after it.
    pub fn replace(&mut self, change: CodeChange, buffer: &CodeBuffer) {
        if self.ranges.len() >= Self::LIMIT || self.prepared.multiline {
            self.ranges = Self::find(&self.prepared, buffer.units(), 0, buffer.length());
            return;
        }
        let lines = buffer.lines();
        let last = lines.line(change.location + change.inserted);
        let delta = change.inserted as i64 - change.removed as i64;
        let start = lines.offset(lines.line(change.location));
        let end = if last < lines.line_count() { lines.offset(last + 1) } else { buffer.length() };
        let first = self.ranges.partition_point(|range| range.location < start);
        let next = self.ranges.partition_point(|range| (range.location as i64) < end as i64 - delta);
        let found = Self::find(&self.prepared, buffer.units(), start, end);
        let count = found.len();
        self.ranges.splice(first..next.max(first), found);
        if delta != 0 {
            for range in &mut self.ranges[first + count..] {
                range.location = (range.location as i64 + delta) as usize;
            }
        }
        self.ranges.truncate(Self::LIMIT);
    }

    fn find(prepared: &PreparedQuery, text: &[u16], from: usize, to: usize) -> Vec<NsRange> {
        let mut found = Vec::new();
        let mut start = from;
        while !prepared.wanted.is_empty() && found.len() < Self::LIMIT {
            let Some(range) = search(text, &prepared.wanted, prepared.inside, start, to) else { break };
            found.push(range);
            start = range.max();
        }
        found
    }
}

/// The first place at or after `from` where the composed character sequences of the text hold `wanted`. A search that
/// begins with a mark may begin inside a character, after its base letter.
fn search(text: &[u16], wanted: &str, inside: bool, from: usize, to: usize) -> Option<NsRange> {
    let first = wanted.as_bytes()[0];
    (from..to).find_map(|at| {
        let is_plain = text[at] < 128 && at + 1 < to && text[at + 1] < 0x300;
        if is_plain && first < 128 && (text[at] as u8).to_ascii_lowercase() != first {
            return None;
        }
        if text[at] != 10
            && (at == from || text[at - 1] < 0x300)
            && let Some(found) = plain_match(&text[at..to], wanted.as_bytes())
        {
            return found.then(|| NsRange::new(at, wanted.len()));
        }
        let range = composed(&text[..to], at);
        if range.start < at && !inside && at > from {
            return None;
        }
        matches_at(text, wanted, at, to).map(|stop| NsRange::new(at, stop - at))
    })
}

fn plain_match(text: &[u16], wanted: &[u8]) -> Option<bool> {
    let next = text.get(wanted.len()).copied().unwrap_or(0);
    if next >= 0x300 {
        return None;
    }
    for (index, &letter) in wanted.iter().enumerate() {
        let Some(&unit) = text.get(index) else { return None };
        if unit >= 128 || letter >= 128 || unit == 13 {
            return None;
        }
        if (unit as u8).to_ascii_lowercase() != letter {
            return text.get(index + 1).is_some_and(|&next| next < 0x300).then_some(false);
        }
    }
    Some(true)
}

fn matches_at(text: &[u16], wanted: &str, at: usize, to: usize) -> Option<usize> {
    let mut index = at;
    let mut seen = String::new();
    while index < to {
        let end = composed(&text[..to], index).end.max(index + 1).min(to);
        if let Some(joiner) = text[index..end].iter().position(|&unit| unit == 0x200D).filter(|&place| place > 0) {
            if format!("{seen}{}", key(&text[index..index + joiner])) == wanted {
                return Some(index + joiner);
            }
        }
        seen.push_str(&key(&text[index..end]));
        if seen == wanted {
            return Some(end);
        }
        if !wanted.starts_with(&seen) {
            return None;
        }
        index = end;
    }
    None
}
