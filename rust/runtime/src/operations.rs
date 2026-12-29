use std::cmp::Ordering::{self, Equal, Greater, Less};

use loom_numbers::BinaryOp::{self, *};
use loom_numbers::Number;

use crate::binary::Constants;
use crate::model::Value::{self, *};
use crate::values::{Arena, COLLECTION_LIMIT, Error, Result, Values};

impl Values<'_> {
    pub(crate) fn compare(self, a: Value, b: Value) -> Result<Option<Ordering>> {
        Ok(match (a, b) {
            (Int(x), Int(y)) => Some(x.cmp(&y)),
            (Int(x), Double(y)) => loom_numbers::order(Number::Int(x), Number::Double(y)),
            (Double(x), Int(y)) => loom_numbers::order(Number::Double(x), Number::Int(y)),
            (String(x), String(y)) => {
                let (x, y) = (self.string(x)?, self.string(y)?);
                if x == y {
                    return Ok(Some(Equal));
                }
                Some(if self.arena.forms.is_none() {
                    if loom_strings::equal(x, y) {
                        Equal
                    } else if loom_strings::less(x, y) {
                        Less
                    } else {
                        Greater
                    }
                } else {
                    self.canonical(x)?.cmp(&self.canonical(y)?)
                })
            }
            _ => match (self.double(a), self.double(b)) {
                (Some(x), Some(y)) => loom_numbers::order(Number::Double(x), Number::Double(y)),
                _ => None,
            },
        })
    }

    pub(crate) fn equal(self, a: Value, b: Value) -> Result<bool> {
        if let (String(x), String(y)) = (a, b) {
            return Ok(x == y || self.string(x)? == self.string(y)?);
        }
        self.equivalent(a, b)
    }

    pub(crate) fn equivalent(self, a: Value, b: Value) -> Result<bool> {
        self.equality(a, b, true, &mut (1 << 20), 0)
    }

    fn equality(
        self,
        a: Value,
        b: Value,
        numeric: bool,
        left: &mut usize,
        depth: usize,
    ) -> Result<bool> {
        if depth > 128 || *left == 0 {
            return Err(Error::Limit("comparison"));
        }
        *left -= 1;
        let (xs, ys) = match (a, b) {
            (List(x), List(y)) if x == y => return Ok(true),
            (Record(x), Record(y)) if x == y => return Ok(true),
            (String(x), String(y)) => {
                if x == y {
                    return Ok(true);
                }
                let (xs, ys) = (self.string(x)?, self.string(y)?);
                if xs == ys {
                    return Ok(true);
                }
                if xs.is_ascii() && ys.is_ascii() {
                    return Ok(false);
                }
                return Ok(if self.arena.forms.is_none() {
                    loom_strings::equal(xs, ys)
                } else {
                    self.key(x)? == self.key(y)?
                });
            }
            (Int(i), Double(d)) | (Double(d), Int(i)) if numeric => {
                return Ok(loom_numbers::equal(Number::Int(i), Number::Double(d)));
            }
            (Spans(x), Spans(y)) => {
                let (x, y) = (self.spans(x)?, self.spans(y)?);
                if self.key(x.text)? != self.key(y.text)?
                    || x.runs.len() != y.runs.len()
                    || x.plain != y.plain
                {
                    return Ok(false);
                }
                for (a, b) in x.runs.iter().zip(y.runs) {
                    if let (String(x), String(y)) = (
                        self.lookup(a.attributes, "link")?,
                        self.lookup(b.attributes, "link")?,
                    ) && self.string(x)? != self.string(y)?
                    {
                        return Ok(false);
                    }
                    if (a.location, a.length) != (b.location, b.length)
                        || !self.equality(a.attributes, b.attributes, false, left, depth + 1)?
                    {
                        return Ok(false);
                    }
                }
                return Ok(true);
            }
            (List(x), List(y)) => (self.list(x)?, self.list(y)?),
            (Record(x), Record(y)) => {
                let (kx, xs) = self.record(x)?;
                let (ky, ys) = self.record(y)?;
                if kx.len() != ky.len() {
                    return Ok(false);
                }
                for (&x, &y) in kx.iter().zip(ky) {
                    if self.key(x)? != self.key(y)? {
                        return Ok(false);
                    }
                }
                (xs, ys)
            }
            _ => return Ok(a == b),
        };
        if xs.len() != ys.len() {
            return Ok(false);
        }
        for (&x, &y) in xs.iter().zip(ys) {
            if !self.equality(x, y, false, left, depth + 1)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(crate) fn decides(self, op: u8, v: Value) -> Result<bool> {
        match op {
            11 => Ok(!self.truth(v)?),
            12 => self.truth(v),
            13 => Ok(v != Null),
            _ => Err(Error::InvalidReference),
        }
    }

    pub(crate) fn field_position(
        self,
        keys: &[crate::model::StringId],
        field: &str,
    ) -> Result<Option<usize>> {
        let field = self.canonical(field)?;
        let (mut start, mut end) = (0, keys.len());
        while start < end {
            let mid = start + (end - start) / 2;
            match self.key(keys[mid])?.cmp(&field) {
                Less => start = mid + 1,
                Greater => end = mid,
                Equal => return Ok(Some(mid)),
            }
        }
        Ok(None)
    }

    pub fn lookup(self, base: Value, field: &str) -> Result<Value> {
        Ok(match base {
            Record(id) => {
                let (keys, values) = self.record(id)?;
                self.field_position(keys, field)?
                    .map_or(Null, |i| values[i])
            }
            List(range) => {
                let items = self.list(range)?;
                match field {
                    "count" => Int(items.len() as i64),
                    "first" => items.first().copied().unwrap_or(Null),
                    "last" => items.last().copied().unwrap_or(Null),
                    "isEmpty" => Bool(items.is_empty()),
                    _ => Null,
                }
            }
            String(id) => match field {
                "isEmpty" => Bool(self.string(id)?.is_empty()),
                "count" => Int(character_count(self.string(id)?)?),
                "upper" | "lower" => return Err(Error::Unsupported("text transform")),
                _ => Null,
            },
            _ => Null,
        })
    }
}

#[inline(never)]
fn crlf_pairs(bytes: &[u8]) -> usize {
    bytes.windows(2).filter(|w| *w == b"\r\n").count()
}

pub(crate) fn character_count(text: &str) -> Result<i64> {
    if text.is_ascii() {
        let pairs = text
            .find('\r')
            .map_or(0, |i| crlf_pairs(&text.as_bytes()[i..]));
        return Ok((text.len() - pairs) as i64);
    }
    let count = crate::letters::count(text).ok_or(Error::Unsupported("grapheme boundaries"))?;
    Ok(count as i64)
}

#[inline(never)]
fn join(constants: &Constants<'_>, arena: &mut Arena, a: Value, b: Value) -> Result<Value> {
    arena.written(|arena| {
        arena.write(constants, a)?;
        arena.write(constants, b)
    })
}

pub(crate) fn binary(
    constants: &Constants<'_>,
    arena: &mut Arena,
    op: u8,
    a: Value,
    b: Value,
) -> Result<Value> {
    let code = op;
    let op = *BinaryOp::ALL
        .get(usize::from(code))
        .ok_or(Error::InvalidReference)?;
    match (a, b) {
        (Int(x), Int(y)) => return Ok(loom_numbers::integers(op, x, y).into()),
        (Double(x), Double(y)) => return Ok(loom_numbers::doubles(op, x, y).into()),
        (Int(x), Double(y)) => {
            return Ok(loom_numbers::binary(op, Number::Int(x), Number::Double(y)).into());
        }
        (Double(x), Int(y)) => {
            return Ok(loom_numbers::binary(op, Number::Double(x), Number::Int(y)).into());
        }
        _ => {
            if let (Some(x), Some(y)) = (a.scalar(), b.scalar()) {
                return Ok(loom_numbers::binary(op, x, y).into());
            }
        }
    }
    let values = Values { constants, arena };
    match op {
        Eq => return Ok(Bool(values.equivalent(a, b)?)),
        Ne => return Ok(Bool(!values.equivalent(a, b)?)),
        Lt | Le | Gt | Ge => return Ok(Bool(op.accepts(values.compare(a, b)?))),
        And | Or | Coalesce => return Ok(if values.decides(code, a)? { a } else { b }),
        Add if matches!(a, String(_)) || matches!(b, String(_)) => {
            return join(constants, arena, a, b);
        }
        _ => {}
    }
    if let (List(x), List(y), Add) = (a, b, op) {
        let (x, y) = (values.list(x)?, values.list(y)?);
        if x.len() + y.len() > COLLECTION_LIMIT {
            return Ok(Null);
        }
        return arena.list(&[x, y].concat());
    }
    Ok(loom_numbers::binary(op, values.number(a), values.number(b)).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::StringId;
    use crate::values::STRING_BYTES;

    #[test]
    fn ascii_count_merges_only_adjacent_crlf_pairs() {
        for n in [0, 1, 7, 15, 16, 31, 32, 63, 64, 127] {
            for ending in [
                "", "\r", "\n", "\r\n", "\r\r\n", "\n\r", "\r\n\r\n", "\rX\n",
            ] {
                let text = "a".repeat(n) + ending;
                let expected = text.len() - text.matches("\r\n").count();
                assert_eq!(character_count(&text).unwrap(), expected as i64);
            }
        }
    }

    #[test]
    fn texts_and_lists_count_as_numbers_like_in_swift() {
        let (constants, mut arena) = (Constants::default(), Arena::default());
        let [five, two, half, zero, x, nine, ten] =
            ["5", "2", "2.5", "0", "x", "9", "10"].map(|s| arena.string(s.into()).unwrap());
        let list = arena.list(&[Int(1)]).unwrap();
        for (a, op, b, expected) in [
            (five, Sub, Int(3), Double(2.0)),
            (two, Mul, half, Double(5.0)),
            (Int(1), Div, zero, Null),
            (x, Sub, Int(1), Null),
            (list, Add, Int(1), Null),
            (ten, Gt, Int(9), Bool(true)),
            (nine, Eq, Int(9), Bool(false)),
        ] {
            let answer = binary(&constants, &mut arena, op as u8, a, b).unwrap();
            assert_eq!(answer, expected, "{a:?} {op:?} {b:?}");
        }
        let values = Values {
            constants: &constants,
            arena: &arena,
        };
        for (value, expected) in [
            (five, Number::Double(5.0)),
            (x, Number::Null),
            (list, Number::Null),
        ] {
            assert_eq!(values.number(value), expected);
        }
    }

    #[test]
    fn joined_texts_are_the_texts_of_both_sides() {
        let constants = Constants::default();
        let long = STRING_BYTES - 1;
        let (tail, wide, full) = ("y".repeat(65), "é".repeat(31), "x".repeat(63));
        let whole = "z".repeat(long);
        let texts = ["", "\u{301}", "\r", "\n", "añb", &wide, &full, &tail, &whole];
        let filled = || {
            let mut arena = Arena::default();
            let mut parts = vec![Null, Bool(true), Int(0), Int(i64::MIN), Double(-0.0), Double(0.1), Double(1e300)];
            parts.extend(texts.map(|text| arena.string(text.into()).unwrap()));
            parts.push(arena.list(&[Int(1), Double(0.5), parts[8]]).unwrap());
            (arena, parts)
        };
        let parts = filled().1;
        for &a in &parts {
            for &b in &parts {
                if !matches!(a, String(_)) && !matches!(b, String(_)) {
                    continue;
                }
                let (mut arena, mut plain) = (filled().0, filled().0);
                let values = Values { constants: &constants, arena: &plain };
                let expected = values.text(a).unwrap() + &values.text(b).unwrap();
                let joined = binary(&constants, &mut arena, Add as u8, a, b).unwrap();
                assert_eq!(joined, plain.string(expected).unwrap(), "{a:?} {b:?}");
                assert_eq!(arena.used_bytes(), plain.used_bytes());
                let text = |arena| Values { constants: &constants, arena }.text(joined).unwrap();
                assert_eq!(text(&arena), text(&plain));
            }
        }
        let mut arena = Arena::default();
        for size in [long, long + 1, long + 2] {
            let (x, y) = ("x".repeat(size - 40), "y".repeat(40));
            let [x, y] = [x, y].map(|text| arena.string(text).unwrap());
            let joined = binary(&constants, &mut arena, Add as u8, x, y).unwrap();
            assert_eq!(joined == Null, size > STRING_BYTES);
        }
    }

    #[test]
    fn joined_texts_are_refused_only_past_the_string_limit() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        arena.app = true;
        let (half, one) = ("é".repeat(STRING_BYTES / 4), "e");
        let [half, one, list] = [
            arena.push_text(&half).unwrap(),
            arena.push_text(one).unwrap(),
            arena.list(&[Int(1), Double(0.5), Null]).unwrap(),
        ];
        let mut add = |a, b| {
            let made = binary(&constants, &mut arena, Add as u8, a, b).unwrap();
            let text = Values { constants: &constants, arena: &arena }.text(made).unwrap();
            (made, text)
        };
        let (whole, text) = add(half, half);
        assert_eq!(text.len(), STRING_BYTES);
        assert_eq!(add(whole, one).0, Null);
        assert_eq!(add(one, whole).0, Null);
        assert_eq!(add(whole, Null).1, text);
        assert_eq!(add(Null, whole).1, text);
        assert_eq!(add(one, list).1, "e[1, 0.5, ]");
        assert_eq!(add(Int(-3), one).1, "-3e");
        assert_eq!(add(one, Double(2.0)).1, "e2");
    }

    #[test]
    fn a_text_that_is_not_kept_leaves_nothing_behind() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        arena.app = true;
        let long = arena.push_text(&"z".repeat(STRING_BYTES - 1)).unwrap();
        let short = arena.push_text("four").unwrap();
        let missing = String(StringId(u32::MAX >> 2));
        for (other, made) in [(long, Ok(Null)), (missing, Err(Error::InvalidReference))] {
            assert_eq!(binary(&constants, &mut arena, Add as u8, short, other), made);
            let next = arena.push_text("next").unwrap();
            assert_eq!(Values { constants: &constants, arena: &arena }.text(next).unwrap(), "next");
        }
    }

    #[test]
    fn a_power_with_a_huge_exponent_stays_an_integer() {
        let (constants, mut arena) = (Constants::default(), Arena::default());
        for base in [-1, 0, 1] {
            let arguments = [Int(base), Int(i64::MAX)];
            let power = crate::builtins::call(&constants, &mut arena, 38, &arguments);
            assert_eq!(power, Ok(Int(base)));
        }
    }
}
