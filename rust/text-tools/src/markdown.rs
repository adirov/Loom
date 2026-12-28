use crate::unicode;
use std::borrow::Cow;
use std::ops::Range;

#[derive(Debug, PartialEq)]
pub struct Markdown<'a> {
    pub text: Cow<'a, str>,
    pub bold: Vec<Range<usize>>,
    pub links: Vec<Link<'a>>,
}

#[derive(Debug, PartialEq)]
pub struct Link<'a> {
    pub range: Range<usize>,
    pub target: Cow<'a, str>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub open: usize,
    pub close: usize,
    pub target: Range<usize>,
    pub end: usize,
}

pub trait Unit: Copy + PartialEq + From<u8> + Into<u32> {}

impl Unit for u8 {}
impl Unit for u16 {}

pub fn needs_parsing(text: &str, bold: bool) -> bool {
    text.as_bytes().contains(&b'[')
        || bold
            && double_stars(text).any(|(before, after)| {
                !before.is_some_and(unicode::joins_letter_after) && !after.is_some_and(unicode::joins_letter_before)
            })
}

#[derive(Clone, Copy, Default)]
pub enum MarkdownSearch {
    #[default]
    Standard,
    Unicode15,
    Unicode16,
    Unicode17,
}

impl MarkdownSearch {
    fn joins(self, letter: char) -> bool {
        let search = match self {
            Self::Standard if cfg!(target_vendor = "apple") => Self::Unicode16,
            Self::Standard => Self::Unicode15,
            other => other,
        };
        match (search, letter as u32) {
            (Self::Unicode15, 0x1171E) => true,
            (
                Self::Unicode15,
                0x897
                | 0xCC0
                | 0xCC7..=0xCC8
                | 0xCCA..=0xCCB
                | 0x1715
                | 0x1734
                | 0x1B3B
                | 0x1B3D
                | 0x1B43..=0x1B44
                | 0x1BAA
                | 0x1BF2..=0x1BF3
                | 0xA953
                | 0xA9C0
                | 0x10D69..=0x10D6D
                | 0x10EFC
                | 0x111C0
                | 0x11235
                | 0x1134D
                | 0x113B8
                | 0x113BB..=0x113C0
                | 0x113C2
                | 0x113C5
                | 0x113C7..=0x113C9
                | 0x113CE..=0x113D0
                | 0x113D2
                | 0x113E1..=0x113E2
                | 0x116B6
                | 0x1193D
                | 0x11F41
                | 0x11F5A
                | 0x1611E..=0x16129
                | 0x1612D..=0x1612F
                | 0x16FF0..=0x16FF1
                | 0x1D166
                | 0x1D16D
                | 0x1E5EE..=0x1E5EF,
            ) => false,
            (
                Self::Unicode15 | Self::Unicode16,
                0x1ACF..=0x1ADD
                | 0x1AE0..=0x1AEB
                | 0x10EFA..=0x10EFB
                | 0x11B60..=0x11B67
                | 0x1E6E3
                | 0x1E6E6
                | 0x1E6EE..=0x1E6EF
                | 0x1E6F5,
            ) => false,
            (Self::Unicode17, 0x11B61 | 0x11B65 | 0x11B67) => false,
            _ => unicode::joins_in_search(letter),
        }
    }
}

pub fn parse(text: &str, bold: bool) -> Markdown<'_> {
    parse_marked(text, bold, MarkdownSearch::Standard)
}

pub fn parse_marked(text: &str, bold: bool, search: MarkdownSearch) -> Markdown<'_> {
    if let Some((body, units)) = single_bold(text, bold, search) {
        return Markdown { text: Cow::Borrowed(body), bold: std::iter::once(0..units).collect(), links: Vec::new() };
    }
    parse_marked_text(text, bold, search)
}

#[inline]
pub fn single_bold(text: &str, bold: bool, search: MarkdownSearch) -> Option<(&str, usize)> {
    if bold && let [b'*', b'*', _, .., b'*', b'*'] = text.as_bytes() {
        single_bold_run(&text[2..text.len() - 2], search)
    } else {
        None
    }
}

#[inline(never)]
pub fn parse_marked_text(text: &str, bold: bool, search: MarkdownSearch) -> Markdown<'_> {
    let mut writer = Writer { finds_bold: bold, search, ..Writer::default() };
    let mut start = 0;
    each_mark(text.as_bytes(), &[], |mark| {
        if writer.links.is_empty() {
            writer.text.reserve(text.len());
        }
        writer.write(&text[start..mark.open]);
        let label = writer.place();
        writer.links.push(Link { range: label..label, target: unescaped(&text[mark.target]) });
        unescape(&text[mark.open + 1..mark.close], |piece, is_escaped| {
            if is_escaped { writer.write_escaped(piece) } else { writer.write(piece) }
        });
        writer.end_link();
        start = mark.end + 1;
    });
    if writer.links.is_empty() {
        let mut stars = double_stars(text);
        if !bold
            || stars.all(|(_, after)| after.is_some_and(|c| search.joins(c)))
            || matches!(search, MarkdownSearch::Standard) && !needs_parsing(text, bold)
        {
            return Markdown { text: Cow::Borrowed(text), bold: Vec::new(), links: Vec::new() };
        }
        writer.text.reserve(text.len());
    }
    writer.write(&text[start..]);
    writer.finish()
}

#[inline(never)]
fn single_bold_run(body: &str, search: MarkdownSearch) -> Option<(&str, usize)> {
    let bytes = body.as_bytes();
    if !bytes[0].is_ascii() {
        let letter = body.chars().next()?;
        if search.joins(letter) || unicode::joins_letter_before(letter) {
            return None;
        }
    }
    let mut non_ascii = 0u8;
    let (chunks, rest) = bytes.as_chunks::<16>();
    for chunk in chunks {
        let mut marker = false;
        let mut hi = 0u8;
        for &b in chunk {
            marker |= (b == b'*') | (b == b'[');
            hi |= b;
        }
        if marker {
            return None;
        }
        non_ascii |= hi;
    }
    for &b in rest {
        if b == b'*' || b == b'[' {
            return None;
        }
        non_ascii |= b;
    }
    let units = if non_ascii >= 0x80 { length(body) } else { body.len() };
    Some((body, units))
}

#[derive(Default)]
struct Writer<'a> {
    text: String,
    units: usize,
    finds_bold: bool,
    search: MarkdownSearch,
    bold_from: Option<usize>,
    bold: Vec<Range<usize>>,
    links: Vec<Link<'a>>,
    stars: usize,
    links_before_stars: usize,
}

impl<'a> Writer<'a> {
    fn place(&self) -> usize {
        self.units + self.stars
    }

    fn end_link(&mut self) {
        let end = self.place();
        if let Some(link) = self.links.last_mut() {
            link.range.end = end;
        }
    }

    fn write(&mut self, piece: &str) {
        if !self.finds_bold {
            return self.append(piece);
        }
        let mut rest = piece;
        while !rest.is_empty() {
            let text = position(rest.as_bytes(), 0, b'*').unwrap_or(rest.len());
            self.write_escaped(&rest[..text]);
            rest = &rest[text..];
            let stars = rest.bytes().take_while(|&byte| byte == b'*').count();
            if self.stars == 0 {
                self.links_before_stars = self.links.len().saturating_sub(1);
            }
            self.stars += stars;
            rest = &rest[stars..];
        }
    }

    fn write_escaped(&mut self, piece: &str) {
        if !piece.is_empty() {
            if self.stars != 0 {
                self.end_stars(piece.chars().next());
            }
            self.append(piece);
        }
    }

    fn append(&mut self, piece: &str) {
        self.text.push_str(piece);
        self.units += if piece.is_ascii() { piece.len() } else { length(piece) };
    }

    fn end_bold(&mut self, start: usize) {
        if self.units > start {
            match self.bold.last_mut() {
                Some(last) if last.end == start => last.end = self.units,
                _ => self.bold.push(start..self.units),
            }
        }
    }

    fn end_stars(&mut self, next: Option<char>) {
        if self.stars == 0 {
            return;
        }
        let joins = self.stars.is_multiple_of(2) && next.is_some_and(|c| self.search.joins(c));
        let markers = self.stars / 2 - usize::from(joins);
        let (first, left) = (self.units, self.stars - markers * 2);
        for link in &mut self.links[self.links_before_stars..] {
            for place in [&mut link.range.start, &mut link.range.end] {
                *place -= place.saturating_sub(first).min(markers * 2);
            }
        }
        self.stars = 0;
        if markers > 0 {
            if let Some(start) = self.bold_from {
                self.end_bold(start);
            }
            let is_bold = self.bold_from.is_some() == markers.is_multiple_of(2);
            self.bold_from = is_bold.then_some(self.units);
        }
        if left != 0 {
            self.text.push_str(&"**"[..left]);
            self.units += left;
        }
    }

    fn finish(mut self) -> Markdown<'a> {
        self.end_stars(None);
        self.links.retain(|link| !link.range.is_empty());
        self.links.dedup_by(|next, last| {
            let joins = last.range.end == next.range.start && last.target == next.target;
            if joins {
                last.range.end = next.range.end;
            }
            joins
        });
        Markdown { text: Cow::Owned(self.text), bold: self.bold, links: self.links }
    }
}

pub fn each_run(text: &str, keep_unmatched_brackets: bool, mut append: impl FnMut(&str, Option<&str>)) {
    let mut start = 0;
    each_mark(text.as_bytes(), &[], |mark| {
        plain_run(&text[start..mark.open], keep_unmatched_brackets, &mut append);
        append(&unescaped(&text[mark.open + 1..mark.close]), Some(&unescaped(&text[mark.target])));
        start = mark.end + 1;
    });
    plain_run(&text[start..], keep_unmatched_brackets, &mut append);
}

fn plain_run(text: &str, keep_brackets: bool, append: &mut impl FnMut(&str, Option<&str>)) {
    let parts = text.split(|letter| letter == '[' && !keep_brackets);
    parts.filter(|part| !part.is_empty()).for_each(|part| append(part, None));
}

pub fn marks<U: Unit>(units: &[U], code: &[Range<usize>]) -> Vec<Mark> {
    let mut found = Vec::new();
    each_mark(units, code, |mark| found.push(mark));
    found
}

pub fn each_mark_with_edges<U: Unit>(units: &[U], code: &[[usize; 2]], found: impl FnMut(Mark)) {
    scan_marks(units, code, found);
}

fn each_mark<U: Unit>(units: &[U], code: &[Range<usize>], found: impl FnMut(Mark)) {
    scan_marks(units, code, found);
}

fn scan_marks<U: Unit, C: CodeSpan>(units: &[U], code: &[C], mut found: impl FnMut(Mark)) {
    let source = Source { units, code };
    let mut parentheses = Parentheses::default();
    let (mut from, mut start) = (0, 0);
    while let Some(close) = pair(units, from, *b"](") {
        from = close + 1;
        if !source.is_plain(close) {
            continue;
        }
        let Some(open) = source.open(start, close) else {
            start = from;
            continue;
        };
        let (target, end) = match source.target_with_title(close + 2) {
            Some((target, end)) if !source.is_code(end) => (target, end),
            _ => {
                let Some(first) = source.first_end(close + 2) else { break };
                let end = parentheses.end(&source, close + 1, first);
                (close + 2..end, end)
            }
        };
        found(Mark { open, close, target, end });
        from = end + 1;
        start = from;
    }
}

trait CodeSpan {
    fn edges(&self) -> [usize; 2];
}

impl CodeSpan for Range<usize> {
    fn edges(&self) -> [usize; 2] {
        [self.start, self.end]
    }
}

impl CodeSpan for [usize; 2] {
    fn edges(&self) -> [usize; 2] {
        *self
    }
}

struct Source<'a, U, C> {
    units: &'a [U],
    code: &'a [C],
}

impl<U: Unit, C: CodeSpan> Source<'_, U, C> {
    fn open(&self, start: usize, close: usize) -> Option<usize> {
        let mut depth = 0;
        for at in (start..close).rev() {
            let unit = self.units[at];
            if unit == b']'.into() && self.is_plain(at) {
                depth += 1;
            } else if unit == b'['.into() && self.is_plain(at) {
                if depth == 0 {
                    return Some(at);
                }
                depth -= 1;
            }
        }
        None
    }

    fn first_end(&self, mut from: usize) -> Option<usize> {
        loop {
            let at = position(self.units, from, b')')?;
            if self.is_plain(at) {
                return Some(at);
            }
            from = at + 1;
        }
    }

    fn is_plain(&self, at: usize) -> bool {
        !self.is_escaped(at) && !self.is_code(at)
    }

    fn is_code(&self, at: usize) -> bool {
        let next = self.code.partition_point(|span| span.edges()[1] <= at);
        self.code.get(next).is_some_and(|span| span.edges()[0] <= at)
    }

    fn is_escaped(&self, at: usize) -> bool {
        self.units[..at].iter().rev().take_while(|&&unit| unit == b'\\'.into()).count() % 2 == 1
    }

    fn after_blanks(&self, at: usize) -> usize {
        let is_blank = |&&unit: &&U| matches!(unit.into(), 32 | 9..=13);
        at + self.units[at..].iter().take_while(is_blank).count()
    }

    fn after_escape(&self, at: usize) -> Option<usize> {
        let next = (self.units[at] == b'\\'.into()).then(|| self.units.get(at + 1)).flatten()?;
        is_punctuation((*next).into()).then_some(at + 2)
    }

    fn target_with_title(&self, start: usize) -> Option<(Range<usize>, usize)> {
        let unit = |at: usize| self.units.get(at).map(|&unit| unit.into());
        let mut at = self.after_blanks(start);
        let bracketed = unit(at)? == 60;
        if bracketed {
            at += 1;
        }
        let first = at;
        let mut depth = 0;
        loop {
            at += self.units[at..].iter().take_while(|&&unit| is_plain_in_target(unit.into())).count();
            let value = unit(at)?;
            if if bracketed { value == 62 } else { value <= 32 } {
                break;
            }
            if let Some(next) = self.after_escape(at) {
                at = next;
                continue;
            }
            match value {
                60 | 10 | 13 if bracketed => return None,
                40 if !bracketed => {
                    depth += 1;
                    if depth > 32 {
                        return None;
                    }
                }
                41 if !bracketed => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                }
                _ => {}
            }
            at += 1;
        }
        if depth > 0 {
            return None;
        }
        let target = first..at;
        if bracketed {
            at += 1;
        }
        let title = self.after_blanks(at);
        let quote = match unit(title)? {
            41 => return Some((target, title)),
            quote @ (34 | 39) if title > at => quote,
            40 if title > at => 41,
            _ => return None,
        };
        at = title + 1;
        while unit(at)? != quote {
            if let Some(next) = self.after_escape(at) {
                at = next;
                continue;
            }
            if quote == 41 && unit(at) == Some(40) {
                return None;
            }
            at += 1;
        }
        let end = self.after_blanks(at + 1);
        (unit(end)? == 41).then_some((target, end))
    }
}

#[derive(Default)]
struct Parentheses {
    pairs: Vec<Range<usize>>,
    opens: Vec<usize>,
    read: usize,
}

impl Parentheses {
    fn end<U: Unit>(&mut self, source: &Source<U, impl CodeSpan>, open: usize, first: usize) -> usize {
        if !source.units[open + 1..first].contains(&b'('.into()) {
            return first;
        }
        if open >= self.read {
            self.pair(source, open);
        }
        self.pairs.binary_search_by_key(&open, |pair| pair.start).map_or(first, |found| self.pairs[found].end)
    }

    fn pair<U: Unit>(&mut self, source: &Source<U, impl CodeSpan>, open: usize) {
        self.pairs.clear();
        self.opens.clear();
        self.read = source.units.len();
        for (at, &unit) in source.units.iter().enumerate().skip(open) {
            match unit.into() {
                9 | 10 | 13 | 32 if !source.is_code(at) => {
                    self.read = at;
                    break;
                }
                40 if source.is_plain(at) => self.opens.push(at),
                41 if source.is_plain(at) => {
                    if let Some(open) = self.opens.pop()
                        && open > 0
                        && source.units[open - 1] == b']'.into()
                    {
                        self.pairs.push(open..at);
                    }
                }
                _ => {}
            }
        }
        self.pairs.sort_unstable_by_key(|pair| pair.start);
    }
}

fn double_stars(text: &str) -> impl Iterator<Item = (Option<char>, Option<char>)> {
    let next = |&star: &usize| pair(text.as_bytes(), star + 1, *b"**");
    std::iter::successors(pair(text.as_bytes(), 0, *b"**"), next)
        .map(|star| (text[..star].chars().next_back(), text[star + 2..].chars().next()))
}

fn unescaped(text: &str) -> Cow<'_, str> {
    if !text.as_bytes().contains(&b'\\') {
        return Cow::Borrowed(text);
    }
    let mut result = String::with_capacity(text.len());
    unescape(text, |piece, _| result.push_str(piece));
    Cow::Owned(result)
}

fn unescape<'a>(text: &'a str, mut append: impl FnMut(&'a str, bool)) {
    let mut start = 0;
    let mut from = 0;
    while let Some(slash) = position(text.as_bytes(), from, b'\\') {
        from = slash + 1;
        if text.as_bytes().get(from).is_some_and(|&next| is_punctuation(next.into())) {
            append(&text[start..slash], false);
            from += 1;
            append(&text[slash + 1..from], true);
            start = from;
        }
    }
    append(&text[start..], false);
}

fn is_plain_in_target(unit: u32) -> bool {
    unit > 41 && unit != 60 && unit != 62 && unit != 92
}

fn is_punctuation(unit: u32) -> bool {
    matches!(unit, 33..=47 | 58..=64 | 91..=96 | 123..=126)
}

fn length(text: &str) -> usize {
    let count =
        |bytes: &[u8]| bytes.iter().map(|&byte| u8::from(byte & 0xC0 != 0x80) + u8::from(byte >= 0xF0)).sum::<u8>();
    let (chunks, rest) = text.as_bytes().as_chunks::<64>();
    chunks.iter().map(|chunk| usize::from(count(chunk))).sum::<usize>() + usize::from(count(rest))
}

fn position<U: Unit>(units: &[U], from: usize, wanted: u8) -> Option<usize> {
    let wanted = wanted.into();
    let units = units.get(from..)?;
    let is_far = |chunk: &&[U; 16]| !chunk.iter().fold(false, |found, &unit| found | (unit == wanted));
    let skipped = units.as_chunks().0.iter().take_while(is_far).count() * 16;
    units[skipped..].iter().position(|&unit| unit == wanted).map(|at| from + skipped + at)
}

fn pair<U: Unit>(units: &[U], from: usize, wanted: [u8; 2]) -> Option<usize> {
    let [first, second] = wanted.map(U::from);
    let seconds = units.get(from + 1..)?;
    let firsts = &units[from..];
    let is_found = |(&unit, &next): (&U, &U)| (unit == first) & (next == second);
    let is_far = |(units, next): &(&[U; 16], &[U; 16])| {
        !units.iter().zip(*next).fold(false, |found, units| found | is_found(units))
    };
    let skipped = firsts.as_chunks().0.iter().zip(seconds.as_chunks().0).take_while(is_far).count() * 16;
    firsts[skipped..].iter().zip(&seconds[skipped..]).position(is_found).map(|at| from + skipped + at)
}

pub struct Template {
    search: MarkdownSearch,
    prefix: String,
    values: Vec<Value>,
    remaining: usize,
}

struct Value {
    marker: String,
    text: String,
}

impl Template {
    const LIMIT: usize = 400_000;

    pub fn new(unique: &str) -> Self {
        Self::with_search(unique, MarkdownSearch::Standard)
    }

    pub fn with_search(unique: &str, search: MarkdownSearch) -> Self {
        Self { search, prefix: format!("LMMDVALUE{unique}"), values: Vec::new(), remaining: Self::LIMIT }
    }

    pub fn insert(&mut self, value: &str) -> String {
        if self.values.len() >= 256 || self.remaining == 0 {
            return String::new();
        }
        let text = prefix(value, self.remaining).into_owned();
        self.remaining -= length(&text);
        let marker = format!("{}N{}END", self.prefix, self.values.len());
        self.values.push(Value { marker: marker.clone(), text });
        marker
    }

    pub fn plain_runs(&self, template: &str, emphasize_links: bool) -> Vec<(String, bool)> {
        self.runs_with_markers(template, true, emphasize_links)
    }

    pub fn runs_with_markers(&self, template: &str, marked: bool, emphasize_links: bool) -> Vec<(String, bool)> {
        let parsed = parse_marked(template, marked, self.search);
        let mut emphasis = parsed.bold;
        if emphasize_links {
            emphasis.extend(parsed.links.into_iter().map(|link| link.range));
            emphasis.sort_by_key(|range| range.start);
        }
        let mut runs = Vec::new();
        let mut remaining = Self::LIMIT;
        let (mut rest, mut cursor) = (&*parsed.text, 0);
        let mut append = |end: usize, bold: bool| {
            if end <= cursor {
                return;
            }
            let (piece, after) = rest.split_at(prefix_length(rest, end - cursor));
            (rest, cursor) = (after, end);
            if remaining > 0 && !piece.is_empty() {
                let text = if piece.contains(&self.prefix) {
                    let text = self.substitute(piece, remaining);
                    match prefix(&text, remaining) {
                        Cow::Borrowed(slice) if slice.len() == text.len() => text,
                        other => other.into_owned(),
                    }
                } else {
                    prefix(piece, remaining).into_owned()
                };
                remaining -= length(&text);
                runs.push((text, bold));
            }
        };
        for range in emphasis {
            append(range.start, false);
            append(range.end, true);
        }
        append(usize::MAX, false);
        runs
    }

    pub fn substituted(&self, text: &str) -> String {
        if text.contains(&self.prefix) { self.substitute(text, Self::LIMIT) } else { text.to_owned() }
    }

    fn single_value(&self, text: &str) -> Option<&str> {
        let digits = text.strip_prefix(&self.prefix)?.strip_prefix('N')?.strip_suffix("END")?;
        let index = digits.parse::<usize>().ok()?;
        let value = self.values.get(index)?;
        (value.marker == text && !value.text.contains(&self.prefix)).then_some(&value.text)
    }

    fn substitute(&self, text: &str, limit: usize) -> String {
        if let Some(value) = self.single_value(text) {
            return prefix(value, limit).into_owned();
        }
        let mut text = text.to_owned();
        let mut units = length(&text);
        for Value { marker, text: value } in &self.values {
            let marker_units = length(marker);
            let (mut end, mut search) = (text.len(), text.len());
            while let Some(start) = text[..search].rfind(marker.as_str()) {
                search = start;
                let after = start + marker.len();
                if text[after..end].chars().next().is_some_and(|c| self.search.joins(c)) {
                    continue;
                }
                let value = prefix(value, (limit + marker_units).saturating_sub(units));
                units = units - marker_units + length(&value);
                text.replace_range(start..after, &value);
                end = start;
            }
        }
        text
    }
}

fn prefix(text: &str, units: usize) -> Cow<'_, str> {
    let end = prefix_length(text, units);
    match text[end..].chars().next() {
        Some(next) if length(&text[..end]) < units && next.len_utf16() > 1 => {
            Cow::Owned(format!("{}\u{FFFD}", &text[..end]))
        }
        _ => Cow::Borrowed(&text[..end]),
    }
}

fn prefix_length(text: &str, units: usize) -> usize {
    if text.len() <= units {
        return text.len();
    }
    let mut read = 0;
    let ends = text.char_indices().find(|(_, letter)| {
        read += letter.len_utf16();
        read > units
    });
    ends.map_or(text.len(), |(end, _)| end)
}
