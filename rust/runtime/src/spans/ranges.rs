use crate::binary::Constants;
use crate::model::Value::{self, Bool, Null, String};
use crate::span_storage::SpanRun;
use crate::values::{Arena, Error, Result, Values};
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Attribute {
    Link,
    Emoji,
    Image,
    Quote,
    Spoiler,
}
pub(crate) struct Region {
    pub(crate) units: Range<u32>,
    pub(crate) value: Value,
}

#[derive(Default, Copy, Clone)]
#[repr(C)]
pub struct SpanPart {
    pub start: isize,
    pub length: isize,
}

impl SpanPart {
    pub fn clipped(self, location: isize, length: isize) -> Self {
        let lo = self.start.max(location);
        let hi = self.start.saturating_add(self.length).min(location.saturating_add(length));
        if location < 0 || self.start < 0 || hi <= lo {
            return Self::default();
        }
        Self { start: lo - self.start, length: hi - lo }
    }

    pub fn action(self, end: isize, limit: isize) -> u8 {
        if limit >= 0 && (self.start < 0 || self.length <= 0 || self.length > limit - self.start) {
            return 0;
        }
        if end == self.start { 2 } else { 1 }
    }
}

pub(crate) fn regions(v: Values<'_>, id: u32, attr: Attribute) -> Result<Vec<Region>> {
    let p = v.spans(id)?;
    let name = match attr {
        Attribute::Link => "link",
        Attribute::Emoji => "emoji",
        Attribute::Image => "image",
        Attribute::Quote => "quote",
        Attribute::Spoiler => "spoiler",
    };
    let mut result: Vec<Region> = Vec::new();
    for run in p.runs {
        let val = v.lookup(run.attributes, name)?;
        if val == Null || attr == Attribute::Spoiler && val != Bool(true) {
            continue;
        }
        let end = run
            .location
            .checked_add(run.length)
            .ok_or(Error::InvalidReference)?;
        let part = SpanPart { start: run.location as isize, length: run.length as isize };
        if let Some(last) = result.last_mut().filter(|r| part.action(r.units.end as isize, -1) == 2) {
            let merge = match (attr, last.value, val) {
                (Attribute::Link, String(a), String(b)) => v.string(a)? == v.string(b)?,
                (Attribute::Quote, a, b) => v.equal(a, b)?,
                (Attribute::Spoiler, _, _) => true,
                _ => false,
            };
            if merge {
                last.units.end = end;
                continue;
            }
        }
        result.push(Region {
            units: run.location..end,
            value: val,
        });
    }
    Ok(result)
}

pub(crate) fn slice(
    c: &Constants<'_>,
    a: &mut Arena,
    id: u32,
    start: i64,
    length: i64,
    enclosing: Option<Range<u32>>,
) -> Result<Value> {
    let (Ok(start), Ok(length)) = (u32::try_from(start), u32::try_from(length)) else {
        return Ok(Null);
    };
    let Some(end) = start.checked_add(length) else {
        return Ok(Null);
    };
    if length == 0 {
        return Ok(Null);
    }
    let v = Values {
        constants: c,
        arena: a,
    };
    let p = v.spans(id)?;
    let source = v.string(p.text)?;
    let (first, last) = if source.is_ascii() {
        let (i, j) = (start as usize, end as usize);
        if j > source.len() {
            return Ok(Null);
        }
        (i, j)
    } else {
        let max = super::super::text::utf16_count(source) as u32;
        if end > max {
            return Ok(Null);
        }
        if start == 0 && end == max {
            return Ok(Value::Spans(id));
        }
        if let Some(enclosing) = enclosing {
            if enclosing.start > start || enclosing.end < end || enclosing.end > max {
                return Err(Error::InvalidReference);
            }
            if enclosing != (start..end) {
                return Ok(Null);
            }
            let (mut units, mut first, mut last) = (0u32, None, None);
            for (i, ch) in source.char_indices() {
                if units == start {
                    first = Some(i);
                }
                if units == end {
                    last = Some(i);
                    break;
                }
                units += ch.len_utf16() as u32;
            }
            (
                first.ok_or(Error::InvalidReference)?,
                last.or((units == end).then_some(source.len()))
                    .ok_or(Error::InvalidReference)?,
            )
        } else {
            let (mut byte_pos, mut utf16_pos, mut first, mut last) = (0usize, 0u32, None, None);
            for cluster in loom_strings::characters(source) {
                if utf16_pos == start {
                    first = Some(byte_pos);
                }
                byte_pos += cluster.len();
                utf16_pos += super::super::text::utf16_count(cluster) as u32;
                if utf16_pos == end {
                    last = Some(byte_pos);
                    break;
                }
            }
            match (first, last) {
                (Some(first), Some(last)) => (first, last),
                _ => return Ok(Null),
            }
        }
    };
    if first == 0 && last == source.len() {
        return Ok(Value::Spans(id));
    }
    let clip = SpanPart { start: start as isize, length: length as isize };
    let runs: Vec<_> = p
        .runs
        .iter()
        .filter_map(|&run| {
            let piece = clip.clipped(run.location as isize, run.length as isize);
            (piece.length != 0).then(|| SpanRun {
                location: piece.start as u32,
                length: piece.length as u32,
                ..run
            })
        })
        .collect();
    let plain =
        p.plain || runs.len() == 1 && runs[0].attributes == Null && runs[0].length == length;
    let String(text) = a.string(source[first..last].to_owned())? else {
        return Err(Error::InvalidReference);
    };
    a.store_spans(c, text, if plain { &[] } else { &runs }, plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_spans(c: &Constants<'_>, a: &mut Arena, text: &str, runs: &[(u32, u32, Value)]) -> u32 {
        let String(text_id) = a.string(text.to_owned()).unwrap() else {
            panic!();
        };
        let span_runs: Vec<SpanRun> = runs
            .iter()
            .map(|&(location, length, attributes)| SpanRun {
                location,
                length,
                attributes,
                attribute_bytes: 0,
            })
            .collect();
        let Value::Spans(id) = a
            .store_spans(c, text_id, &span_runs, span_runs.is_empty())
            .unwrap()
        else {
            panic!();
        };
        id
    }

    fn utf16_bounds(s: &str) -> Vec<u32> {
        let mut acc = 0u32;
        loom_strings::characters(s)
            .map(|cluster| {
                acc += super::super::super::text::utf16_count(cluster) as u32;
                acc
            })
            .collect()
    }

    #[test]
    fn native_slice_handles_grapheme_boundaries_and_shifts_runs() {
        let c = Constants::default();
        let mut a = Arena::default();
        let String(bold_key) = a.string("bold".to_owned()).unwrap() else {
            panic!();
        };
        let bold = a.record(&c, &[bold_key], &[Bool(true)]).unwrap();
        let String(link_key) = a.string("link".to_owned()).unwrap() else {
            panic!();
        };
        let link = a.string("https://example.com".to_owned()).unwrap();
        let link_attr = a.record(&c, &[link_key], &[link]).unwrap();

        let text = "Пe\u{0301}🙂\r\n🇺🇸👨‍👩‍👧👍🏽\u{1100}\u{1161}\u{11A8}я";
        let id = make_spans(&c, &mut a, text, &[(0, 7, bold), (7, 16, link_attr)]);

        let cases: &[(i64, i64, &str, &[(u32, u32, Value)])] = &[
            (0, 1, "П", &[(0, 1, bold)]),
            (1, 2, "e\u{0301}", &[(0, 2, bold)]),
            (3, 2, "🙂", &[(0, 2, bold)]),
            (5, 2, "\r\n", &[(0, 2, bold)]),
            (7, 4, "🇺🇸", &[(0, 4, link_attr)]),
            (11, 8, "👨‍👩‍👧", &[(0, 8, link_attr)]),
            (19, 4, "👍🏽", &[(0, 4, link_attr)]),
            (23, 3, "\u{1100}\u{1161}\u{11A8}", &[]),
            (26, 1, "я", &[]),
            (3, 8, "🙂\r\n🇺🇸", &[(0, 4, bold), (4, 4, link_attr)]),
            (
                1,
                18,
                "e\u{0301}🙂\r\n🇺🇸👨‍👩‍👧",
                &[(0, 6, bold), (6, 12, link_attr)],
            ),
        ];
        for &(start, length, expected_text, expected_runs) in cases {
            let Value::Spans(sliced) = slice(&c, &mut a, id, start, length, None).unwrap() else {
                panic!("expected Spans for {start}..+{length}");
            };
            let v = Values {
                constants: &c,
                arena: &a,
            };
            let sp = v.spans(sliced).unwrap();
            assert_eq!(v.string(sp.text).unwrap(), expected_text);
            let actual_runs: Vec<_> = sp
                .runs
                .iter()
                .map(|r| (r.location, r.length, r.attributes))
                .collect();
            assert_eq!(actual_runs.as_slice(), expected_runs);
        }

        assert_eq!(slice(&c, &mut a, id, 0, 27, None).unwrap(), Value::Spans(id));
        assert_eq!(slice(&c, &mut a, id, 0, 0, None).unwrap(), Null);
        assert_eq!(slice(&c, &mut a, id, -1, 2, None).unwrap(), Null);
        assert_eq!(slice(&c, &mut a, id, 26, 2, None).unwrap(), Null);
    }

    #[test]
    fn native_slice_returns_null_when_splitting_grapheme_clusters() {
        let c = Constants::default();
        let mut a = Arena::default();

        let text = "Пe\u{0301}🙂\r\n🇺🇸👨‍👩‍👧👍🏽\u{1100}\u{1161}\u{11A8}я";
        let id = make_spans(&c, &mut a, text, &[]);

        let bad_ranges: &[(i64, i64)] = &[
            (1, 1),  // splits e + U+0301
            (2, 1),  // starts inside combining mark
            (3, 1),  // splits surrogate pair 🙂
            (4, 1),  // starts at low surrogate of 🙂
            (5, 1),  // splits \r\n
            (6, 1),  // starts at \n of \r\n
            (7, 2),  // splits flag 🇺🇸 between regional indicators
            (8, 2),  // starts inside first RI surrogate
            (9, 2),  // starts at second RI
            (11, 2), // splits ZWJ family
            (13, 3), // inside ZWJ sequence
            (19, 2), // splits 👍 + skin tone
            (21, 2), // starts at skin tone modifier
            (23, 1), // splits Hangul Jamo LVT
            (24, 1), // inside Hangul Jamo LVT
            (0, 2),  // ends inside e\u{0301}
            (0, 4),  // ends inside 🙂
            (0, 6),  // ends inside \r\n
            (0, 9),  // ends inside 🇺🇸
        ];
        for &(start, length) in bad_ranges {
            assert_eq!(
                slice(&c, &mut a, id, start, length, None).unwrap(),
                Null,
                "expected Null for ({start}, {length})"
            );
        }
    }

    #[test]
    fn enclosing_branch_is_preserved() {
        let c = Constants::default();
        let mut a = Arena::default();
        let id = make_spans(&c, &mut a, "é🙂", &[]);

        let Value::Spans(sliced) = slice(&c, &mut a, id, 0, 1, Some(0..1)).unwrap() else {
            panic!("expected Spans");
        };
        let v = Values {
            constants: &c,
            arena: &a,
        };
        assert_eq!(v.string(v.spans(sliced).unwrap().text).unwrap(), "é");
        assert_eq!(slice(&c, &mut a, id, 0, 2, Some(0..3)).unwrap(), Null);
        assert_eq!(
            slice(&c, &mut a, id, 0, 1, Some(0..4)),
            Err(Error::InvalidReference)
        );
        assert_eq!(
            slice(&c, &mut a, id, 0, 2, Some(0..2)),
            Err(Error::InvalidReference)
        );
    }

    #[test]
    fn grapheme_bounds_match_reference_table() {
        let cases: &[(&str, &[u32])] = &[
            ("a🙂b", &[1, 3, 4]),
            ("e\u{0301}x", &[2, 3]),
            ("a\u{0301}\u{0327}z", &[3, 4]),
            ("a\r\nb", &[1, 3, 4]),
            ("a\rb", &[1, 2, 3]),
            ("a\nb", &[1, 2, 3]),
            ("Привет", &[1, 2, 3, 4, 5, 6]),
            ("и\u{0306}й", &[2, 3]),
            ("🇺🇸", &[4]),
            ("🇺🇸🇷🇺", &[4, 8]),
            ("🇺🇸🇷", &[4, 6]),
            ("👍🏽!", &[4, 5]),
            ("👨‍👩‍👧", &[8]),
            ("👩‍💻", &[5]),
            ("🏳️‍🌈", &[6]),
            ("👨‍❤️‍👨", &[8]),
            ("\u{1100}\u{1161}\u{11A8}", &[3]),
            ("\u{AC00}\u{11A8}", &[2]),
            ("\u{1100}\u{AC00}", &[2]),
            ("\u{1100}\u{1100}\u{1161}", &[3]),
            ("\u{1100}\u{1161}", &[2]),
            ("क्ष", &[3]),
            ("क्‍ष", &[4]),
            ("\u{0600}a", &[2]),
            ("1️⃣", &[3]),
            ("❤️", &[2]),
        ];
        for &(s, expected) in cases {
            assert_eq!(utf16_bounds(s).as_slice(), expected, "mismatch for {s:?}");
        }
    }
}
