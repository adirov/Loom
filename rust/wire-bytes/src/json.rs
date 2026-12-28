use std::borrow::Cow;

const LONGEST_NUMBER: usize = 16_384;
const POWERS: [f64; 23] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16,
    1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Number {
    Int(i64),
    Double(f64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberMode {
    Exact,
    ExactIntegers,
    SafeIntegers,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ValueStart<'a> {
    Null,
    Bool(bool),
    String(Cow<'a, str>),
    Number(Number),
    Array,
    Object,
}

#[derive(Clone, Debug)]
pub struct Scanner<'a> {
    bytes: &'a [u8],
    text: Option<&'a str>,
    cursor: usize,
}

const EACH: u64 = 0x0101_0101_0101_0101;
const PLAIN_BLOCK: usize = 64;

fn first_byte(word: u64) -> usize {
    word.trailing_zeros() as usize / 8
}

fn special_bytes(word: u64) -> u64 {
    let below = |word: u64, limit: u64| word.wrapping_sub(EACH * limit) & !word;
    let quotes = below(word ^ (EACH * u64::from(b'"')), 1);
    let escapes = below(word ^ (EACH * u64::from(b'\\')), 1);
    (below(word, 0x20) | quotes | escapes) & (EACH * 0x80)
}

impl<'a> Scanner<'a> {
    pub fn new(bytes: &'a [u8], skip_bom: bool) -> Self {
        let cursor = if skip_bom && bytes.starts_with(b"\xEF\xBB\xBF") {
            3
        } else {
            0
        };
        Self {
            bytes,
            text: None,
            cursor,
        }
    }

    pub fn from_text(text: &'a str, skip_bom: bool) -> Self {
        Self {
            text: Some(text),
            ..Self::new(text.as_bytes(), skip_bom)
        }
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn byte(&self) -> Option<u8> {
        self.bytes.get(self.cursor).copied()
    }

    pub fn is_at_end(&self) -> bool {
        self.cursor == self.bytes.len()
    }

    #[inline(always)]
    pub fn take(&mut self, expected: u8) -> bool {
        if self.byte() == Some(expected) {
            self.cursor += 1;
            return true;
        }
        false
    }

    #[inline(always)]
    pub fn take_all(&mut self, expected: &[u8]) -> bool {
        let is_next = self.bytes[self.cursor..].starts_with(expected);
        if is_next {
            self.cursor += expected.len();
        }
        is_next
    }

    #[inline(always)]
    pub fn skip_whitespace(&mut self) {
        while let Some(byte) = self.byte()
            && byte <= b' '
        {
            if !matches!(byte, b' ' | b'\n' | b'\r' | b'\t') {
                return;
            }
            self.cursor += 1;
        }
    }

    pub fn take_member_separator(&mut self) -> bool {
        self.skip_whitespace();
        let is_next = self.take(b':');
        if is_next {
            self.skip_whitespace();
        }
        is_next
    }

    #[inline(always)]
    pub fn take_container_end(&mut self, close: u8, allow_trailing_comma: bool) -> Option<bool> {
        self.skip_whitespace();
        let byte = self.byte()?;
        if byte != b',' && byte != close {
            return None;
        }
        self.cursor += 1;
        if byte == close {
            return Some(true);
        }
        self.skip_whitespace();
        if allow_trailing_comma && self.byte() == Some(close) {
            self.cursor += 1;
            return Some(true);
        }
        Some(false)
    }

    #[inline(always)]
    pub fn read_value_start(
        &mut self,
        allow_containers: bool,
        numbers: NumberMode,
        reject_leading_bom: bool,
    ) -> Option<ValueStart<'a>> {
        let byte = self.byte()?;
        match byte {
            b'"' => self.read_string(reject_leading_bom).map(ValueStart::String),
            b'-' | b'0'..=b'9' => self.read_number(numbers).map(ValueStart::Number),
            b'[' | b'{' if allow_containers => {
                self.cursor += 1;
                self.skip_whitespace();
                Some(if byte == b'[' {
                    ValueStart::Array
                } else {
                    ValueStart::Object
                })
            }
            b'n' => self.take_all(b"null").then_some(ValueStart::Null),
            b't' => self.take_all(b"true").then_some(ValueStart::Bool(true)),
            b'f' => self.take_all(b"false").then_some(ValueStart::Bool(false)),
            _ => None,
        }
    }

    #[inline(always)]
    pub fn read_string(&mut self, reject_leading_bom: bool) -> Option<Cow<'a, str>> {
        if !self.take(b'"') {
            return None;
        }
        let start = self.plain_text()?;
        let text = if self.take(b'"') {
            Cow::Borrowed(start)
        } else {
            Cow::Owned(self.escaped_text(start)?)
        };
        (!reject_leading_bom || !text.starts_with('\u{FEFF}')).then_some(text)
    }

    #[inline(always)]
    fn plain_text(&mut self) -> Option<&'a str> {
        let start = self.cursor;
        while let Some(word) = self.next_word() {
            let count = first_byte(special_bytes(word));
            self.cursor += count;
            if count < 8 {
                break;
            }
            if self.cursor - start == PLAIN_BLOCK {
                self.skip_plain_blocks();
            }
        }
        while let Some(byte) = self.byte()
            && !matches!(byte, b'"' | b'\\' | 0..32)
        {
            self.cursor += 1;
        }
        match self.text {
            Some(text) => text.get(start..self.cursor),
            None => std::str::from_utf8(&self.bytes[start..self.cursor]).ok(),
        }
    }

    #[inline(never)]
    fn skip_plain_blocks(&mut self) {
        for block in self.bytes[self.cursor..].as_chunks::<PLAIN_BLOCK>().0 {
            let special = block.iter().fold(false, |found, &byte| {
                found | (byte < 32) | (byte == b'"') | (byte == b'\\')
            });
            if special {
                break;
            }
            self.cursor += block.len();
        }
    }

    fn next_word(&self) -> Option<u64> {
        let word = self.bytes[self.cursor..].first_chunk()?;
        Some(u64::from_le_bytes(*word))
    }

    #[inline(never)]
    fn escaped_text(&mut self, start: &str) -> Option<String> {
        let mut text = String::from(start);
        while !self.take(b'"') {
            if !self.take(b'\\') {
                return None;
            }
            text.push(self.escape()?);
            text.push_str(self.plain_text()?);
        }
        Some(text)
    }

    fn escape(&mut self) -> Option<char> {
        let byte = self.byte()?;
        self.cursor += 1;
        match byte {
            b'"' | b'/' | b'\\' => Some(char::from(byte)),
            b'b' => Some('\u{8}'),
            b'f' => Some('\u{C}'),
            b'n' => Some('\n'),
            b'r' => Some('\r'),
            b't' => Some('\t'),
            b'u' => {
                let first = self.code_unit()?;
                if !(0xD800..0xDC00).contains(&first) {
                    return char::from_u32(first);
                }
                if !self.take_all(b"\\u") {
                    return None;
                }
                let second = self
                    .code_unit()?
                    .checked_sub(0xDC00)
                    .filter(|low| *low < 0x400)?;
                char::from_u32(0x10000 + ((first - 0xD800) << 10) + second)
            }
            _ => None,
        }
    }

    fn code_unit(&mut self) -> Option<u32> {
        let digits = self.bytes[self.cursor..].first_chunk::<4>()?;
        let mut unit = 0;
        for digit in digits {
            unit = unit << 4 | char::from(*digit).to_digit(16)?;
        }
        self.cursor += 4;
        Some(unit)
    }

    #[inline(always)]
    fn digits(&mut self, mut sum: u64) -> (&'a [u8], u64) {
        let rest = &self.bytes[self.cursor..];
        let mut count = 0;
        while let Some(byte @ b'0'..=b'9') = rest.get(count) {
            sum = sum.wrapping_mul(10).wrapping_add(u64::from(byte - b'0'));
            count += 1;
        }
        self.cursor += count;
        (&rest[..count], sum)
    }

    #[inline(always)]
    pub fn read_number(&mut self, mode: NumberMode) -> Option<Number> {
        if self.byte() == Some(b'-') {
            self.cursor += 1;
            return self.read_negative(mode);
        }
        self.read_magnitude(false, mode)
    }

    #[inline(never)]
    fn read_negative(&mut self, mode: NumberMode) -> Option<Number> {
        self.read_magnitude(true, mode)
    }

    #[inline(always)]
    fn read_magnitude(&mut self, is_negative: bool, mode: NumberMode) -> Option<Number> {
        let start = self.cursor - usize::from(is_negative);
        let (whole, magnitude) = self.digits(0);
        if whole.is_empty() || whole.len() > 1 && whole[0] == b'0' {
            return None;
        }
        if whole.len() <= 19
            && !matches!(self.byte(), Some(b'.' | b'e' | b'E'))
            && let Some(integer) = signed(is_negative, magnitude)
        {
            return Some(Number::Int(integer));
        }
        self.finish_number(start, is_negative, whole, magnitude, mode)
    }

    #[inline(never)]
    fn finish_number(
        &mut self,
        start: usize,
        is_negative: bool,
        whole: &[u8],
        magnitude: u64,
        mode: NumberMode,
    ) -> Option<Number> {
        let mut rest = self.clone();
        let (mut fraction, mut mantissa) = (&[][..], magnitude);
        if rest.byte() == Some(b'.') {
            rest.cursor += 1;
            (fraction, mantissa) = rest.digits(magnitude);
            if fraction.is_empty() {
                return None;
            }
        }
        let mut exponent = 0;
        if let Some(b'e' | b'E') = rest.byte() {
            rest.cursor += 1;
            let is_exponent_negative = rest.take(b'-');
            if !is_exponent_negative {
                rest.take(b'+');
            }
            let digits = rest.digits(0).0;
            if digits.is_empty() {
                return None;
            }
            exponent = digits.iter().fold(0, |sum: i64, digit| {
                (sum * 10 + i64::from(digit - b'0')).min(100_000)
            });
            if is_exponent_negative {
                exponent = -exponent;
            }
        }
        self.cursor = rest.cursor;
        let shift = exponent - fraction.len() as i64;
        let power = POWERS.get(shift.unsigned_abs() as usize);
        let scalar = if whole.len() + fraction.len() <= 19
            && mantissa <= 1 << 53
            && let Some(power) = power
        {
            let base = mantissa as f64;
            let scaled = if shift < 0 {
                base / power
            } else {
                base * power
            };
            if is_negative { -scaled } else { scaled }
        } else {
            if self.cursor - start > LONGEST_NUMBER {
                return None;
            }
            let token = std::str::from_utf8(&self.bytes[start..self.cursor]).ok()?;
            token
                .parse::<f64>()
                .ok()
                .filter(|scalar| scalar.is_finite())?
        };
        let integer = match mode {
            NumberMode::Exact => None,
            _ if scalar.trunc() != scalar => None,
            NumberMode::SafeIntegers => (scalar.abs() < 1e16).then_some(scalar as i64),
            NumberMode::ExactIntegers if scalar == 0.0 => Some(0),
            NumberMode::ExactIntegers => exact_integer(is_negative, whole, fraction, shift),
        };
        Some(integer.map_or(Number::Double(scalar), Number::Int))
    }
}

fn exact_integer(is_negative: bool, whole: &[u8], fraction: &[u8], shift: i64) -> Option<i64> {
    let digits = whole.iter().chain(fraction);
    let count = whole.len() + fraction.len();
    let dropped = usize::try_from(-shift.min(0)).ok()?;
    let kept = count.checked_sub(dropped)?;
    if shift > 19 || digits.clone().skip(kept).any(|digit| *digit != b'0') {
        return None;
    }
    let zeros = std::iter::repeat_n(&b'0', shift.max(0) as usize);
    let magnitude = digits
        .take(kept)
        .chain(zeros)
        .try_fold(0u64, |sum, digit| {
            sum.checked_mul(10)?.checked_add(u64::from(digit - b'0'))
        })?;
    signed(is_negative, magnitude)
}

fn signed(is_negative: bool, magnitude: u64) -> Option<i64> {
    if is_negative {
        0i64.checked_sub_unsigned(magnitude)
    } else {
        i64::try_from(magnitude).ok()
    }
}
