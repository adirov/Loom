use crate::binary::Constants;
use crate::model::{StringId, Value};
use crate::span_storage::SpanRun;
use crate::values::{Arena, COLLECTION_LIMIT, Error, Result, Values};
use std::ops::Range;

const BOLD: u8 = 1;
const ITALIC: u8 = 2;
const STRIKE: u8 = 4;
const SPOILER: u8 = 8;
const CODE: u8 = 16;

struct Code {
    range: Range<usize>,
    content: Range<usize>,
}

fn run_end(s: &[u16], start: usize) -> usize {
    let mut i = start + 1;
    while i < s.len() && s[i] == s[start] {
        i += 1;
    }
    i
}

fn codes(s: &[u16]) -> Vec<Code> {
    let mut ticks = Vec::new();
    let mut i = 0;
    let mut longest = 0;
    while i < s.len() {
        if s[i] != 96 {
            i += 1;
            continue;
        }
        let end = run_end(s, i);
        longest = longest.max(end - i);
        ticks.push(i..end);
        i = end;
    }
    if ticks.len() < 2 {
        return Vec::new();
    }
    let mut next = vec![ticks.len(); longest + 1];
    let mut closers = vec![ticks.len(); ticks.len()];
    for (i, range) in ticks.iter().enumerate().rev() {
        let escapes = s[..range.start]
            .iter()
            .rev()
            .take_while(|&&c| c == 92)
            .count();
        closers[i] = next[range.len() - (escapes & 1)];
        next[range.len()] = i;
    }
    let mut out = Vec::new();
    let blank = |&n: &u16| n == 32 || n == 10;
    let mut i = 0;
    while i < ticks.len() {
        let j = closers[i];
        if j >= ticks.len() {
            i += 1;
            continue;
        }
        let mut content = ticks[i].end..ticks[j].start;
        let range = (content.start - ticks[j].len())..ticks[j].end;
        if blank(&s[content.start])
            && blank(&s[content.end - 1])
            && !s[content.clone()].iter().all(blank)
        {
            content.start += 1;
            content.end -= 1;
        }
        out.push(Code { range, content });
        i = j + 1;
    }
    out
}

struct Source<'a> {
    s: &'a [u16],
    code: Vec<Code>,
    links: Vec<loom_text_tools::Mark>,
}

#[derive(Clone, Copy)]
struct Stars {
    start: usize,
    length: usize,
    left: usize,
    closed: usize,
    closes: bool,
}

impl Source<'_> {
    fn code_at(&self, i: usize) -> Option<&Code> {
        self.code
            .binary_search_by_key(&i, |r| r.range.start)
            .ok()
            .map(|k| &self.code[k])
    }

    fn link_at(&self, i: usize) -> Option<&loom_text_tools::Mark> {
        self.links
            .binary_search_by_key(&i, |r| r.open)
            .ok()
            .map(|k| &self.links[k])
    }

    fn skipped(&self, i: usize) -> Option<usize> {
        match self.s[i] {
            92 => Some(i + 2),
            96 => self.code_at(i).map(|r| r.range.end),
            91 => self.link_at(i).map(|l| l.end + 1),
            _ => None,
        }
    }

    fn closes(&self, mark: u16, longest: usize, mut i: usize, budget: &mut usize) -> bool {
        while *budget > 0 && i + 1 < self.s.len() {
            *budget -= 1;
            if let Some(end) = self.skipped(i) {
                i = end;
                continue;
            }
            if self.s[i] != mark {
                i += 1;
                continue;
            }
            let end = run_end(self.s, i);
            if (2..=longest).contains(&(end - i)) {
                return true;
            }
            i = end;
        }
        false
    }

    fn stars(&self) -> Vec<i8> {
        let s = self.s;
        if !s.contains(&42) {
            return Vec::new();
        }
        let mut marks = vec![0i8; s.len()];
        let mut openers = Vec::<Stars>::new();
        let mut searched = [0; 6];
        let keycap = |i: usize| {
            s.get(i + 1) == Some(&0x20e3)
                || s.get(i + 1) == Some(&0xfe0f) && s.get(i + 2) == Some(&0x20e3)
        };
        let space = |i: usize| {
            s.get(i)
                .is_none_or(|&unit| char::from_u32(unit.into()).is_some_and(char::is_whitespace))
        };
        let word = |i: usize| {
            s.get(i)
                .and_then(|&n| char::from_u32(n.into()))
                .is_some_and(char::is_alphanumeric)
        };
        let mut i = 0;
        while i < s.len() {
            if let Some(end) = self.skipped(i) {
                i = end;
                continue;
            }
            if s[i] != 42 || keycap(i) {
                i += 1;
                continue;
            }
            let start = i;
            while i < s.len() && s[i] == 42 && !keycap(i) {
                i += 1;
            }
            let prev = start.wrapping_sub(1);
            let opens = !space(i) && !(matches!(s[i], 41 | 93 | 125) && word(prev));
            let closes = !space(prev) && !(matches!(s[prev], 40 | 91 | 123) && word(i));
            let length = i - start;
            let mut r = Stars {
                start,
                length,
                left: length,
                closed: 0,
                closes,
            };
            let kind = length % 3 + 3 * usize::from(opens);
            while closes && r.left > 0 {
                let depth = openers.iter().rposition(|o| {
                    o.start < searched[kind]
                        || !(o.closes || opens)
                        || length.is_multiple_of(3)
                        || !(o.length + length).is_multiple_of(3)
                });
                let Some(depth) = depth.filter(|&d| openers[d].start >= searched[kind]) else {
                    searched[kind] = start;
                    break;
                };
                let opener = &mut openers[depth];
                let width = 2.min(opener.left).min(r.left);
                opener.left -= width;
                marks[opener.start + opener.closed + opener.left] = width as i8;
                marks[start + r.closed] = -(width as i8);
                r.left -= width;
                r.closed += width;
                let keep = usize::from(opener.left > 0);
                openers.truncate(depth + keep);
            }
            if opens && r.left > 0 {
                openers.push(r);
            }
        }
        marks
    }
}

#[derive(Clone, Copy)]
struct Part {
    location: u32,
    style: u8,
    link: Option<u32>,
}

#[derive(Default)]
struct Output {
    units: Vec<u16>,
    parts: Vec<Part>,
    links: Vec<String>,
}

fn punctuation(n: u16) -> bool {
    n <= 127 && (n as u8).is_ascii_punctuation()
}

fn target(s: &[u16]) -> Result<String> {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i] == 92 && s.get(i + 1).is_some_and(|&u| punctuation(u)) {
            i += 1;
        }
        out.push(s[i]);
        i += 1;
    }
    String::from_utf16(&out).map_err(|_| Error::InvalidReference)
}

impl Output {
    fn read(units: &[u16]) -> Result<Self> {
        let mut output = Self { units: Vec::with_capacity(units.len()), ..Self::default() };
        output.parse(units, 0, None, 0)?;
        Ok(output)
    }

    fn emit(&mut self, s: &[u16], style: u8, link: Option<u32>) -> Result<()> {
        if s.is_empty() {
            return Ok(());
        }
        let location = self.units.len() as u32;
        self.units.extend_from_slice(s);
        if let Some(last) = self.parts.last()
            && last.style == style
            && (last.link == link
                || matches!((last.link,link),(Some(a),Some(b)) if self.links[a as usize]==self.links[b as usize]))
        {
            return Ok(());
        }
        if self.parts.len() >= COLLECTION_LIMIT {
            return Err(Error::Limit("rich markdown runs"));
        }
        self.parts.push(Part {
            location,
            style,
            link,
        });
        Ok(())
    }

    fn parse(&mut self, s: &[u16], outer: u8, link: Option<u32>, depth: usize) -> Result<()> {
        if depth > 32 {
            return Err(Error::Limit("rich markdown depth"));
        }
        let code = if s.contains(&96) {
            codes(s)
        } else {
            Vec::new()
        };
        let links = if s.contains(&91) {
            let ranges: Vec<_> = code.iter().map(|span| span.range.clone()).collect();
            loom_text_tools::marks(s, &ranges)
        } else {
            Vec::new()
        };
        let source = Source { s, code, links };
        let marks = source.stars();
        let mut search = s.len().min(1 << 20) * 8;
        let (mut bold, mut italic) = (0i32, 0i32);
        let mut flags = 0;
        let mut i = 0;
        while i < s.len() {
            let style = outer
                | flags
                | if bold > 0 { BOLD } else { 0 }
                | if italic > 0 { ITALIC } else { 0 };
            let c = s[i];
            if c == 92
                && i + 1 < s.len()
                && if link.is_some() {
                    punctuation(s[i + 1])
                } else {
                    matches!(s[i + 1], 42 | 126 | 96 | 91 | 93 | 92 | 95 | 124)
                }
            {
                self.emit(&s[i + 1..i + 2], style, link)?;
                i += 2;
            } else if c == 96
                && let Some(span) = source.code_at(i)
            {
                self.emit(&s[span.content.clone()], style | CODE, link)?;
                i = span.range.end;
            } else if c == 42 {
                let mark = i32::from(marks[i]);
                match mark.abs() {
                    2 => bold += mark.signum(),
                    1 => italic += mark,
                    _ => self.emit(&s[i..i + 1], style, link)?,
                }
                i += mark.unsigned_abs().max(1) as usize;
            } else if matches!(c, 124 | 126) && s.get(i + 1) == Some(&c) {
                let end = run_end(s, i);
                let (flag, longest) = if c == 124 { (SPOILER, 3) } else { (STRIKE, 2) };
                if end - i > longest {
                    self.emit(&s[i..end], style, link)?;
                    i = end;
                    continue;
                }
                if flags & flag != 0 || source.closes(c, longest, i + 2, &mut search) {
                    flags ^= flag;
                } else {
                    self.emit(&s[i..i + 2], style, link)?;
                }
                i += 2;
            } else if c == 91
                && let Some(mark) = source.link_at(i)
            {
                let label = &s[i + 1..mark.close];
                let id = if let Some(link) = link {
                    link
                } else {
                    let index = self.links.len() as u32;
                    self.links.push(target(&s[mark.target.clone()])?);
                    index
                };
                self.parse(label, style, Some(id), depth + 1)?;
                i = mark.end + 1;
            } else {
                let start = i;
                i += 1;
                while i < s.len()
                    && !matches!(s[i], 42 | 126 | 96 | 91 | 92)
                    && !(s[i] == 124 && s.get(i + 1) == Some(&124))
                {
                    i += 1;
                }
                self.emit(&s[start..i], style, link)?;
            }
        }
        Ok(())
    }
}

pub fn inline_style(style: u8) -> (bool, bool, bool, bool, bool) {
    (style & BOLD != 0, style & ITALIC != 0, style & STRIKE != 0, style & SPOILER != 0, style & CODE != 0)
}

pub fn rich_markdown(text: &str) -> Result<RichMarkdown> {
    if text.len() > crate::values::STRING_BYTES {
        return Err(Error::Limit("rich markdown text"));
    }
    let parsed = Output::read(&text.encode_utf16().collect::<Vec<_>>())?;
    let text = String::from_utf16(&parsed.units).map_err(|_| Error::InvalidReference)?;
    Ok(RichMarkdown { text, links: parsed.links, parts: parsed.parts, units: parsed.units.len() as u32 })
}

pub struct RichMarkdown {
    pub text: String,
    pub links: Vec<String>,
    parts: Vec<Part>,
    units: u32,
}

impl RichMarkdown {
    pub fn runs(&self) -> impl ExactSizeIterator<Item = (Range<u32>, u8, Option<u32>)> {
        self.parts.iter().enumerate().map(|(i, part)| {
            let end = self.parts.get(i + 1).map_or(self.units, |next| next.location);
            (part.location..end, part.style, part.link)
        })
    }
}

pub(crate) fn has_marker(text: &str) -> bool {
    marked_bytes(text.as_bytes())
}

pub fn marker(byte: u8) -> bool {
    (byte == 42) | (byte == 126) | (byte == 91) | (byte == 96) | (byte == 92) | (byte == 124)
}

fn marked_bytes(text: &[u8]) -> bool {
    let (chunks, tail) = text.as_chunks::<32>();
    chunks.iter().any(|chunk| {
        chunk.iter().fold(0u8, |mask, &byte| mask | u8::from(marker(byte))) != 0
    }) || tail.iter().any(|&b| marker(b))
}

pub(crate) fn parse(c: &Constants<'_>, a: &mut Arena, id: StringId) -> Result<Value> {
    let text = Values {
        constants: c,
        arena: a,
    }
    .string(id)?;
    if !has_marker(text) {
        return a.store_spans(c, id, &[], true);
    }
    let units: Vec<_> = text.encode_utf16().collect();
    let output = Output::read(&units)?;
    let text = if units == output.units {
        id
    } else {
        let result = String::from_utf16(&output.units).map_err(|_| Error::InvalidReference)?;
        let Value::String(text) = a.string(result)? else {
            return Err(Error::Limit("rich markdown text"));
        };
        text
    };
    if output.parts.is_empty()
        || output.parts.len() == 1 && output.parts[0].style == 0 && output.parts[0].link.is_none()
    {
        return a.store_spans(c, text, &[], true);
    }
    let mut runs = Vec::with_capacity(output.parts.len());
    let mut bold = Value::Null;
    let mut background = Value::Null;
    let mut fields = Vec::with_capacity(8);
    let mut previous: Option<&str> = None;
    let mut styles = [Value::Null; 64];
    let mut target = Value::Null;
    for (i, part) in output.parts.iter().enumerate() {
        let end = output
            .parts
            .get(i + 1)
            .map_or(output.units.len() as u32, |r| r.location);
        let link = part.link.map(|index| output.links[index as usize].as_str());
        if let Some(name) = link
            && previous != link
        {
            target = a.push_text(name)?;
            previous = link;
            styles[32..].fill(Value::Null);
        }
        let slot = part.style as usize + if link.is_some() { 32 } else { 0 };
        if slot != 0 && styles[slot] == Value::Null {
            let on = |mask| part.style & mask != 0;
            fields.clear();
            if on(CODE) {
                if background == Value::Null {
                    background = a.push_text("secondary@0.12")?;
                }
                fields.extend([("background", background), ("code", Value::Bool(true))]);
            }
            if on(ITALIC) {
                fields.push(("italic", Value::Bool(true)));
            }
            if link.is_some() {
                fields.push(("link", target));
            }
            if on(CODE) {
                fields.push(("mono", Value::Bool(true)));
            }
            if on(SPOILER) {
                fields.push(("spoiler", Value::Bool(true)));
            }
            if on(STRIKE) {
                fields.push(("strike", Value::Bool(true)));
            }
            if on(BOLD) {
                if bold == Value::Null {
                    bold = a.push_text("bold")?;
                }
                fields.push(("weight", bold));
            }
            styles[slot] = crate::builtins::locale::record(c, a, &fields)?;
        }
        let attributes = styles[slot];
        let attribute_bytes = link.map_or(0, |s| s.len() as u32);
        runs.push(SpanRun {
            location: part.location,
            length: end - part.location,
            attributes,
            attribute_bytes,
        });
    }
    a.store_spans(c, text, &runs, false)
}
