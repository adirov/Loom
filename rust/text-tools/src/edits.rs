use std::ops::Range;

#[derive(Clone, Copy, Debug)]
pub struct TextMark<'a> {
    pub offset: i64,
    pub length: i64,
    pub replacement: Option<&'a str>,
}

pub struct TextEdits {
    pub units: Vec<u16>,
    pub ranges: Vec<Option<Range<usize>>>,
}

fn utf16_source(text: &str) -> Vec<u16> {
    if text.is_ascii() {
        return text.bytes().map(u16::from).collect();
    }
    fn append(units: &mut Vec<u16>, c: char) {
        if c.len_utf16() == 1 {
            units.push(c as u16);
        } else {
            units.extend_from_slice(c.encode_utf16(&mut [0; 2]));
        }
    }
    let mut chars = text.chars();
    let Some(first) = chars.next() else { return Vec::new() };
    let capacity = first.len_utf16() + chars.as_str().encode_utf16().size_hint().0;
    let mut units = Vec::with_capacity(capacity.max(4));
    append(&mut units, first);
    for c in chars {
        append(&mut units, c);
    }
    units
}

fn boundary(units: &[u16], index: usize) -> usize {
    if units.get(index).is_some_and(|unit| (0xdc00..=0xdfff).contains(unit)) { index - 1 } else { index }
}

fn mapped_range(units: &[u16], mark: &TextMark<'_>) -> Option<Range<usize>> {
    let offset = usize::try_from(mark.offset).ok()?;
    if offset > units.len() || mark.length < 0 {
        return None;
    }
    let length = mark.length.min((units.len() - offset) as i64) as usize;
    let range = boundary(units, offset)..boundary(units, offset + length);
    (!range.is_empty() || (mark.length == 0 && mark.replacement.is_some())).then_some(range)
}

fn remap(offset: usize, upper: bool, changes: &[(Range<usize>, Range<usize>)]) -> usize {
    let i = changes.partition_point(|(old, _)| old.end < offset || old.end == offset && !(upper && old.is_empty()));
    if let Some((old, new)) = changes.get(i)
        && offset > old.start
    {
        return if upper { new.end } else { new.start };
    }
    if i == 0 {
        offset
    } else {
        let (old, new) = &changes[i - 1];
        new.end + (offset - old.end)
    }
}

impl TextEdits {
    pub const MAX_BYTES: usize = 1 << 20;
    pub const MAX_MARKS: usize = 100_000;

    pub fn new(text: &str, marks: &[TextMark<'_>]) -> Option<Self> {
        if text.len() > Self::MAX_BYTES || marks.len() > Self::MAX_MARKS {
            return None;
        }
        let source = utf16_source(text);
        let mut ranges = Vec::with_capacity(marks.len());
        let mut edits = Vec::new();
        for (index, mark) in marks.iter().enumerate() {
            let range = mapped_range(&source, mark);
            if let (Some(from), Some(replacement)) = (&range, mark.replacement) {
                edits.push((from.clone(), index, replacement));
            }
            ranges.push(range);
        }
        if edits.is_empty() {
            return Some(Self { units: source, ranges });
        }
        edits.sort_unstable_by_key(|(from, i, _)| (from.start, !from.is_empty(), *i));
        let mut units = Vec::with_capacity(source.len());
        let mut changes = Vec::with_capacity(edits.len());
        let mut cursor = 0;
        let mut bytes = text.len();
        for (from, index, replacement) in edits {
            if from.start < cursor {
                ranges[index] = None;
                continue;
            }
            units.extend_from_slice(&source[cursor..from.start]);
            if replacement.len() > Self::MAX_BYTES.checked_sub(units.len())? {
                return None;
            }
            for scalar in char::decode_utf16(source[from.clone()].iter().copied()) {
                bytes -= scalar.ok()?.len_utf8();
            }
            bytes += replacement.len();
            let start = units.len();
            units.extend(replacement.encode_utf16());
            let dest = start..units.len();
            ranges[index] = (!dest.is_empty()).then_some(dest.clone());
            cursor = from.end;
            changes.push((from, dest));
        }
        if bytes > Self::MAX_BYTES {
            return None;
        }
        units.extend_from_slice(&source[cursor..]);
        for (range, mark) in ranges.iter_mut().zip(marks) {
            if mark.replacement.is_none()
                && let Some(old) = range
            {
                let start = remap(old.start, false, &changes);
                let end = remap(old.end, true, &changes);
                *range = (start < end).then_some(start..end);
            }
        }
        Some(Self { units, ranges })
    }

    pub fn text(&self) -> String {
        String::from_utf16_lossy(&self.units)
    }
}
