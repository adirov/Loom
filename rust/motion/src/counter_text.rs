const DIGITS: &[u32] = &[
    0x30, 0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66,
    0xde6, 0xe50, 0xed0, 0xf20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946, 0x19d0, 0x1a80, 0x1a90,
    0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0, 0xa9f0, 0xaa50, 0xabf0, 0xff10,
    0x104a0, 0x10d30, 0x11066, 0x110f0, 0x11136, 0x111d0, 0x112f0, 0x11450, 0x114d0, 0x11650,
    0x116c0, 0x11730, 0x118e0, 0x11950, 0x11c50, 0x11d50, 0x11da0, 0x11f50, 0x16a60, 0x16ac0,
    0x16b50, 0x1d7ce, 0x1d7d8, 0x1d7e2, 0x1d7ec, 0x1d7f6, 0x1e140, 0x1e2f0, 0x1e4f0, 0x1e950,
    0x1fbf0,
];

pub fn digit(c: char) -> Option<u32> {
    let code = u32::from(c);
    let zero = DIGITS[..DIGITS.partition_point(|&zero| zero <= code)].last()?;
    Some(code - zero).filter(|&value| value < 10)
}

pub fn is_format(c: char) -> bool {
    matches!(
        u32::from(c),
        0xad | 0x600..=0x605
            | 0x61c
            | 0x6dd
            | 0x70f
            | 0x890..=0x891
            | 0x8e2
            | 0x180e
            | 0x200b..=0x200f
            | 0x202a..=0x202e
            | 0x2060..=0x2064
            | 0x2066..=0x206f
            | 0xfeff
            | 0xfff9..=0xfffb
            | 0x110bd
            | 0x110cd
            | 0x13430..=0x1343f
            | 0x1bca0..=0x1bca3
            | 0x1d173..=0x1d17a
            | 0xe0001
            | 0xe0020..=0xe007f
    )
}

fn is_currency(c: char) -> bool {
    matches!(
        u32::from(c),
        0x24 | 0xa2..=0xa5
            | 0x58f
            | 0x60b
            | 0x7fe..=0x7ff
            | 0x9f2..=0x9f3
            | 0x9fb
            | 0xaf1
            | 0xbf9
            | 0xe3f
            | 0x17db
            | 0x20a0..=0x20cf
            | 0xa838
            | 0xfdfc
            | 0xfe69
            | 0xff04
            | 0xffe0..=0xffe1
            | 0xffe5..=0xffe6
            | 0x11fdd..=0x11fe0
            | 0x1e2ff
            | 0x1ecb0
    )
}

fn only(text: &str) -> Option<char> {
    let mut chars = text.chars();
    chars.next().filter(|_| chars.next().is_none())
}

fn decimal(text: &str) -> Option<u32> {
    only(text).and_then(digit)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CounterSegment {
    pub text: String,
    pub numeric: bool,
    pub separator: bool,
}

impl CounterSegment {
    pub fn new(text: &str, numeric: bool) -> Self {
        Self {
            text: text.to_owned(),
            numeric,
            separator: !numeric && text == "\u{66b}",
        }
    }

    fn literal(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            numeric: false,
            separator: false,
        }
    }
}

pub fn segments(text: &str, count: &str, breaks: &[usize]) -> Vec<CounterSegment> {
    let whole = |at: usize| at == 0 || at == text.len() || breaks.binary_search(&at).is_ok();
    let found = if count.is_empty() {
        None
    } else {
        text.match_indices(count)
            .map(|(start, _)| start..start + count.len())
            .find(|range| whole(range.start) && whole(range.end))
    };
    let Some(range) = found else {
        return Some(CounterSegment::literal(text))
            .filter(|segment| !segment.text.is_empty())
            .into_iter()
            .collect();
    };
    let mut out = Vec::new();
    if range.start > 0 {
        out.push(CounterSegment::literal(&text[..range.start]));
    }
    let first = out.len();
    let mut digits = false;
    let mut start = range.start;
    let ends = breaks
        .iter()
        .copied()
        .filter(|&at| at > range.start && at < range.end)
        .chain([range.end]);
    for end in ends {
        let Some(piece) = text.get(start..end) else {
            continue;
        };
        start = end;
        let numeric = decimal(piece).is_some();
        if numeric && !digits {
            digits = true;
            if out.len() > first {
                let point = out.len() - 1;
                if matches!(out[point].text.as_str(), "." | ",")
                    && (point == first || starts_fraction(&out[point - 1].text))
                {
                    out[point].separator = true;
                }
            }
        }
        out.push(CounterSegment::new(piece, numeric));
    }
    if range.end < text.len() {
        out.push(CounterSegment::literal(&text[range.end..]));
    }
    out
}

fn starts_fraction(text: &str) -> bool {
    text.chars()
        .next()
        .is_some_and(|c| c.is_whitespace() || is_currency(c) || matches!(c, '+' | '-' | '\u{2212}'))
}

pub fn numeric_value(segments: &[CounterSegment]) -> i64 {
    number(segments).0
}

pub fn is_nondecreasing(old: &[CounterSegment], new: &[CounterSegment]) -> bool {
    let (a, b) = (number(old), number(new));
    let (thousands_a, thousands_b) = (thousands(old), thousands(new));
    if a.1 == b.1 && thousands_a == thousands_b {
        return b.0 >= a.0;
    }
    let sign = |value: i64| value.signum();
    if sign(a.0) != sign(b.0) {
        return b.0 >= a.0;
    }
    let larger = |x: (i64, i32), y: (i64, i32)| {
        let shift = x.1 - y.1;
        let raised = |value: i64, by: i32| {
            10_u128
                .checked_pow(by.max(0) as u32)
                .and_then(|scale| scale.checked_mul(u128::from(value.unsigned_abs())))
                .unwrap_or(u128::MAX)
        };
        raised(x.0, shift) >= raised(y.0, -shift)
    };
    let a = (a.0, thousands_a * 3 - a.1);
    let b = (b.0, thousands_b * 3 - b.1);
    if a.0 < 0 { larger(a, b) } else { larger(b, a) }
}

fn thousands(segments: &[CounterSegment]) -> i32 {
    let Some(last) = segments.iter().rposition(|s| s.numeric) else {
        return 0;
    };
    let mut tail = segments[last + 1..].iter().flat_map(|s| s.text.chars());
    let unit = tail.next();
    if tail.next().is_some_and(char::is_alphanumeric) {
        return 0;
    }
    match unit {
        Some('K') => 1,
        Some('M') => 2,
        Some('B') => 3,
        Some('T') => 4,
        _ => 0,
    }
}

fn number(segments: &[CounterSegment]) -> (i64, i32) {
    let (mut value, mut remaining) = (0_i64, 18);
    let (mut fractional, mut places) = (false, 0);
    let point = decimal_point(segments);
    for (index, segment) in segments.iter().enumerate() {
        if !segment.numeric {
            fractional |= segment.separator || Some(index) == point;
            continue;
        }
        let Some(digit) = decimal(&segment.text) else {
            return (0, 0);
        };
        value = value * 10 + i64::from(digit);
        places += i32::from(fractional);
        remaining -= 1;
        if remaining == 0 {
            break;
        }
    }
    let first = segments
        .iter()
        .position(|s| s.numeric)
        .unwrap_or(segments.len());
    let mut prefix: String = segments[..first].iter().map(|s| s.text.as_str()).collect();
    if segments[..first].last().is_some_and(|s| s.separator) {
        prefix.pop();
    }
    let lead: Vec<char> = prefix.chars().rev().collect();
    let minus = |c: char| matches!(c, '-' | '\u{2212}');
    let symbol = lead
        .iter()
        .take_while(|&&c| !minus(c) && is_currency_part(c))
        .count();
    if !lead.get(symbol).is_some_and(|&c| minus(c))
        || symbol > 0 && lead[symbol - 1].is_whitespace()
        || lead.get(symbol + 1).is_some_and(|c| c.is_alphanumeric())
    {
        return (value, places);
    }
    (-value, places)
}

fn is_currency_part(c: char) -> bool {
    is_currency(c)
        || c.is_alphabetic()
        || c.is_whitespace()
        || matches!(c, '.' | '%' | '\u{66a}')
        || is_format(c)
}

fn is_grouped(segments: &[CounterSegment], point: usize) -> bool {
    point >= 5
        && segments[point - 3..point].iter().all(|s| s.numeric)
        && segments[point - 5].numeric
        && segments[point - 4].text != segments[point].text
        && matches!(
            segments[point - 4].text.as_str(),
            "." | "," | " " | "\u{a0}" | "\u{202f}" | "\u{2009}" | "'" | "\u{2019}"
        )
}

fn decimal_point(segments: &[CounterSegment]) -> Option<usize> {
    let separates = |&i: &usize| {
        matches!(segments[i].text.as_str(), "." | ",")
            && segments[i - 1].numeric
            && segments[i + 1].numeric
    };
    let inner = 1..segments.len().saturating_sub(1).max(1);
    let last = inner.clone().rev().find(|i| separates(i))?;
    let alike = inner
        .filter(|i| separates(i) && segments[*i].text == segments[last].text)
        .count();
    if alike != 1 {
        return None;
    }
    let places = segments[last + 1..]
        .iter()
        .take_while(|s| s.numeric)
        .count();
    let zero =
        decimal(&segments[last - 1].text) == Some(0) && (last < 2 || !segments[last - 2].numeric);
    (places != 3 || zero || is_grouped(segments, last)).then_some(last)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CounterMatch {
    source: Vec<Option<(usize, bool)>>,
    pub removed: Vec<usize>,
}

impl CounterMatch {
    pub fn new<T: PartialEq>(old: &[T], new: &[T]) -> Self {
        let (o, n) = (old.len(), new.len());
        let least = o.min(n);
        let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        let suffix = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take(least - prefix)
            .take_while(|(a, b)| a == b)
            .count();
        let mut hit = vec![false; o];
        let source = (0..n)
            .map(|j| {
                let ends = j < prefix || j >= n - suffix;
                let i = if j < prefix {
                    j
                } else {
                    (j + o).checked_sub(n)?
                };
                if i >= o || !ends && i < prefix {
                    return None;
                }
                hit[i] = true;
                Some((i, old[i] == new[j]))
            })
            .collect();
        let removed = (0..o).filter(|&i| !hit[i]).collect();
        Self { source, removed }
    }

    pub fn kept(&self, j: usize) -> Option<usize> {
        self.source[j].filter(|&(_, same)| same).map(|(i, _)| i)
    }

    pub fn replaced(&self, j: usize) -> Option<usize> {
        self.source[j].filter(|&(_, same)| !same).map(|(i, _)| i)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn split(text: &str, count: &str) -> Vec<CounterSegment> {
        let mut breaks = Vec::new();
        let mut joined = false;
        let mut last = ' ';
        for (at, c) in text.char_indices() {
            let extends = matches!(c, '\u{200d}' | '\u{fe0f}' | '\u{20e3}') || last == '\r' && c == '\n';
            if at > 0 && !extends && !joined {
                breaks.push(at);
            }
            joined = c == '\u{200d}';
            last = c;
        }
        segments(text, count, &breaks)
    }

    fn texts(segments: &[CounterSegment]) -> Vec<&str> {
        segments.iter().map(|s| s.text.as_str()).collect()
    }

    fn grows(old: &str, new: &str) -> bool {
        is_nondecreasing(&split(old, old), &split(new, new))
    }

    fn ordered(pairs: &[(&str, &str)]) {
        for (smaller, larger) in pairs {
            assert!(grows(smaller, larger), "{smaller} -> {larger}");
            assert!(!grows(larger, smaller), "{larger} -> {smaller}");
        }
    }

    #[test]
    fn segments_and_direction_follow_the_count() {
        let part = split("12 participants", "12");
        assert_eq!(texts(&part), ["1", "2", " participants"]);
        assert_eq!(part.iter().map(|s| s.numeric).collect::<Vec<_>>(), [true, true, false]);
        assert_eq!(texts(&split("1.2K", "1234")), ["1.2K"]);
        assert_eq!(numeric_value(&split("1:05", "1:05")), 105);
        assert_eq!(numeric_value(&split("\u{2212}3 km", "3")), -3);
        assert_eq!(numeric_value(&split("COVID-19", "19")), 19);
    }

    #[test]
    fn a_count_that_ends_in_nul_leaves_the_text_whole() {
        assert_eq!(texts(&split("5 й", "й\0")), ["5 й"]);
        assert_eq!(texts(&split("5 й\0!", "й\0")), ["5 ", "й", "\0", "!"]);
    }

    #[test]
    fn a_count_inside_a_character_leaves_that_character_whole() {
        assert_eq!(
            texts(&split("👨\u{200D}👩\u{200D}👧 👩", "👩")),
            ["👨\u{200D}👩\u{200D}👧 ", "👩"]
        );
        assert_eq!(texts(&split("a\r\nb", "\n")), ["a\r\nb"]);
    }

    #[test]
    fn direction_compares_decimal_values() {
        ordered(&[
            ("9.5", "10"),
            ("$9.99", "$10.5"),
            ("1.25K", "2K"),
            ("0.125", "0.5"),
            ("9,5", "10"),
            ("999", "1.000"),
            ("999.5", "1,000"),
        ]);
    }

    #[test]
    fn a_minus_before_a_currency_symbol_makes_the_amount_negative() {
        ordered(&[
            ("-$6", "-$5"),
            ("\u{2212}€12", "\u{2212}€11"),
            ("Balance -$7", "Balance $1"),
            ("-R$\u{A0}6,00", "-R$\u{A0}5,00"),
            ("-R$ 6,00", "-R$ 5,00"),
            ("-\u{20AA} 6.00", "-\u{20AA} 5.00"),
            ("-HK$6.00", "-HK$5.00"),
            ("-kr 6,00", "-kr 5,00"),
            ("-CHF 6.00", "-CHF 5.00"),
            ("-CA$6.00", "-CA$5.00"),
            ("\u{2212}Rs. 6", "\u{2212}Rs. 5"),
            ("-%6", "-%5"),
            ("\u{200E}-\u{200E}6", "\u{200E}-\u{200E}5"),
            ("Balance: -R$ 6", "Balance: -R$ 5"),
            ("-$6.00", "-$5.00"),
        ]);
        for (text, count) in [
            ("COVID-19", "19"),
            ("Wi-Fi 6", "6"),
            ("Unread - 5", "5"),
            ("Mon - Fri 5", "5"),
            ("pre-tax R$ 5", "5"),
            ("R$ 5", "5"),
        ] {
            let value = count.parse().unwrap();
            assert_eq!(numeric_value(&split(text, count)), value, "{text}");
            assert_eq!(numeric_value(&split(text, text)), value, "{text}");
        }
    }

    #[test]
    fn a_third_decimal_after_a_grouped_number_is_still_a_decimal() {
        ordered(&[
            ("1,234.567", "1,234.6"),
            ("1.234,567", "1.234,6"),
            ("1\u{A0}234,567", "1\u{A0}234,6"),
            ("1\u{202F}234,567", "1\u{202F}235"),
            ("1'234.567", "1'234.6"),
            ("12,34,567.125", "12,34,567.5"),
            ("1,234.567", "1,235"),
            ("$1,234.567", "$1,234.6"),
            ("1,234", "1,234.567"),
            ("999", "1.000"),
            ("1,234", "1,235"),
            ("1.234.567", "1.234.568"),
        ]);
    }

    #[test]
    fn direction_follows_the_unit_of_a_compact_count() {
        ordered(&[
            ("999", "1K"),
            ("999.9K", "1M"),
            ("999,9K", "1M"),
            ("9999", "10.0K"),
            ("999.9M", "1B"),
            ("999B", "1.1T"),
            ("1.5K", "1M"),
            ("\u{2212}1M", "\u{2212}999K"),
        ]);
        let (old, new) = (split("999 views", "999"), split("1K views", "1K"));
        assert!(is_nondecreasing(&old, &new));
        assert!(!is_nondecreasing(&new, &old));
    }

    #[test]
    fn localized_digits_count_and_symbols_do_not() {
        for low in ["\u{661}\u{662}", "\u{6f1}\u{6f2}", "\u{ff11}\u{ff12}"] {
            let count = split(&format!("Items: {low}!"), low);
            assert_eq!(
                count.iter().map(|s| s.numeric).collect::<Vec<_>>(),
                [false, true, true, false]
            );
            assert_eq!(numeric_value(&count), 12);
        }
        let mixed = "\u{2212}\u{967},2\u{663}";
        assert_eq!(numeric_value(&split(mixed, mixed)), -123);
        let long = "\u{660}".repeat(17) + "42";
        assert_eq!(numeric_value(&split(&long, &long)), 4);
        let symbols = "\u{b2}\u{2460}1\u{fe0f}\u{20e3}";
        assert!(!split(symbols, symbols).iter().any(|s| s.numeric));
    }

    #[test]
    fn a_match_keeps_the_ends_and_pairs_the_rest_from_the_right() {
        let grow = CounterMatch::new(&["9", "9"], &["1", "0", "0"]);
        assert_eq!([0, 1, 2].map(|j| grow.replaced(j)), [None, Some(0), Some(1)]);
        assert_eq!([0, 1, 2].map(|j| grow.kept(j)), [None; 3]);
        let shrink = CounterMatch::new(&["1", ",", "0", "0", "0"], &["9", "9", "9"]);
        assert_eq!([0, 1, 2].map(|j| shrink.replaced(j)), [Some(2), Some(3), Some(4)]);
        assert_eq!(shrink.removed, [0, 1]);
        let shorter = CounterMatch::new(&["1", "2", "3"], &["1", "3"]);
        assert_eq!([0, 1].map(|j| shorter.kept(j)), [Some(0), Some(2)]);
    }
}
