use crate::lines::LineOffsetIndex;
use crate::range::NsRange;
use crate::typing::Syntax;
use loom_compiler::{SyntaxScan, TokenKind};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Keyword,
    View,
    String,
    Number,
    Comment,
    Symbol,
    EnumCase,
    Binding,
    Interpolation,
    Library,
    Member,
    State,
    Key,
    Literal,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Keyword => "keyword",
            Self::View => "view",
            Self::String => "string",
            Self::Number => "number",
            Self::Comment => "comment",
            Self::Symbol => "symbol",
            Self::EnumCase => "enumCase",
            Self::Binding => "binding",
            Self::Interpolation => "interpolation",
            Self::Library => "library",
            Self::Member => "member",
            Self::State => "state",
            Self::Key => "key",
            Self::Literal => "literal",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodeToken {
    pub kind: Kind,
    pub range: NsRange,
}

impl CodeToken {
    fn moved(self, offset: usize) -> Self {
        Self { kind: self.kind, range: NsRange::new(self.range.location + offset, self.range.length) }
    }
}

const KEYWORDS: [&str; 41] = [
    "import", "state", "let", "var", "func", "return", "component", "shader", "if", "else", "for", "in", "key", "id", "title",
    "content", "true", "false", "nil", "emit", "withAnimation", "animate", "voxels", "pixels", "tilemap", "spritesheet", "type",
    "enum", "slot", "from", "after", "every", "debounce", "throttle", "async", "await", "try", "catch", "exclusive", "meta",
    "requires",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Syn {
    Keyword,
    View,
    Identifier,
    Number,
    String,
    Symbol,
    Comment,
    EnumCase,
    Binding,
    Interpolation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SynToken {
    pub kind: Syn,
    pub range: NsRange,
}

pub struct SynPage {
    pub start: usize,
    pub tokens: Vec<SynToken>,
}

fn is_uppercase(character: &str) -> bool {
    let lower: String = character.chars().flat_map(char::to_lowercase).collect();
    let upper: String = character.chars().flat_map(char::to_uppercase).collect();
    upper == character && lower != character
}

fn syn_tokens(scan: &SyntaxScan) -> Vec<SynToken> {
    let mut out = Vec::new();
    let (mut dot, mut dollar) = (false, false);
    let mut push = |kind: Syn, start: u64, end: u64| {
        out.push(SynToken { kind, range: NsRange::new(start as usize, end.saturating_sub(start) as usize) });
    };
    for token in &scan.tokens {
        let (start, end) = (token.loc.offset, token.end);
        let mut symbol = None;
        match &token.kind {
            TokenKind::Eof => continue,
            TokenKind::Ident(name) => {
                let kind = if dollar {
                    Syn::Binding
                } else if dot {
                    Syn::EnumCase
                } else if KEYWORDS.contains(&name.as_str()) {
                    Syn::Keyword
                } else if loom_strings::characters(name).next().is_some_and(is_uppercase) {
                    Syn::View
                } else {
                    Syn::Identifier
                };
                push(kind, start, end);
            }
            TokenKind::Number(..) => push(Syn::Number, start, end),
            // Swift reads `12px` as the number and an identifier `px`.
            TokenKind::Pixels(_) => {
                push(Syn::Number, start, end - 2);
                push(Syn::Identifier, end - 2, end);
            }
            TokenKind::String(text) => push(if text.contains('\u{1}') { Syn::Interpolation } else { Syn::String }, start, end),
            TokenKind::Symbol(text) => {
                push(Syn::Symbol, start, end);
                symbol = Some(*text);
            }
        }
        dot = symbol == Some(".");
        dollar = symbol == Some("$");
    }
    for &(start, end) in &scan.comments {
        push(Syn::Comment, start, end);
    }
    out.sort_by_key(|token| token.range.location);
    out
}

fn binds(token: Option<&loom_compiler::Token>) -> bool {
    token.is_some_and(|token| matches!(token.kind, TokenKind::Symbol("." | "$")))
}

/// The tokens of Loom source, whole.
fn tokens_of(units: &[u16]) -> Vec<SynToken> {
    syn_tokens(&SyntaxScan::new(&String::from_utf16_lossy(units), false))
}

/// The tokens of Loom source in pages that start where the lexer can start again.
fn token_pages(units: &[u16]) -> (Vec<SynPage>, bool) {
    pages(&String::from_utf16_lossy(units), units.len())
}

pub fn syntax_pages(source: &str, paged: bool) -> (Vec<SynPage>, bool) {
    if paged {
        return pages(source, source.encode_utf16().count());
    }
    let scan = SyntaxScan::new(source, false);
    (vec![SynPage { start: 0, tokens: syn_tokens(&scan) }], scan.is_closed)
}

fn pages(source: &str, length: usize) -> (Vec<SynPage>, bool) {
    let scan = SyntaxScan::new(source, true);
    let mut starts = vec![0usize];
    for &(offset, _) in &scan.restart_points {
        let index = scan.tokens.partition_point(|token| token.loc.offset < offset);
        if (offset as usize) < length && !binds(scan.tokens[..index].last()) {
            starts.push(offset as usize);
        }
    }
    let tokens = syn_tokens(&scan);
    let mut next = 0;
    let pages = starts
        .iter()
        .enumerate()
        .map(|(index, &start)| {
            let end = starts.get(index + 1).copied().unwrap_or(length + 1);
            let mut own = Vec::new();
            while next < tokens.len() && tokens[next].range.location < end {
                let token = tokens[next];
                own.push(SynToken { kind: token.kind, range: NsRange::new(token.range.location - start, token.range.length) });
                next += 1;
            }
            SynPage { start, tokens: own }
        })
        .collect();
    let last = scan.tokens.iter().rev().find(|token| token.kind != TokenKind::Eof);
    (pages, scan.is_closed && !binds(last))
}

/// The tokens of a JSON text: keys, strings, numbers and the literals `true`, `false` and `null`.
pub fn json(units: &[u16]) -> Vec<CodeToken> {
    let mut out = Vec::new();
    let count = units.len();
    let mut i = 0;
    while i < count {
        let c = units[i];
        if c == 34 {
            let mut j = i + 1;
            while j < count && units[j] != 34 && units[j] != 10 {
                j += if units[j] == 92 { 2 } else { 1 };
            }
            let end = if j < count && units[j] == 34 { j + 1 } else { j.min(count) };
            let mut k = end;
            while k < count && (units[k] == 32 || units[k] == 9) {
                k += 1;
            }
            let is_key = k < count && units[k] == 58;
            out.push(CodeToken { kind: if is_key { Kind::Key } else { Kind::String }, range: NsRange::new(i, end - i) });
            i = end;
        } else if c == 45 || (48..=57).contains(&c) {
            let mut j = i + 1;
            while j < count && ((48..=57).contains(&units[j]) || matches!(units[j], 46 | 101 | 69 | 43 | 45)) {
                j += 1;
            }
            out.push(CodeToken { kind: Kind::Number, range: NsRange::new(i, j - i) });
            i = j;
        } else if (97..=122).contains(&c) {
            let mut j = i;
            while j < count && (97..=122).contains(&units[j]) {
                j += 1;
            }
            if matches!(String::from_utf16_lossy(&units[i..j]).as_str(), "true" | "false" | "null") {
                out.push(CodeToken { kind: Kind::Literal, range: NsRange::new(i, j - i) });
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// Whole-text classification, as `CodeTokenPages(text).tokens()` gives it.
pub fn classify(units: &[u16], syntax: Syntax, libraries: &HashSet<String>) -> Vec<CodeToken> {
    CodeTokenPages::new(units, syntax, libraries.clone()).tokens()
}

struct Scan {
    start: usize,
    text: Vec<u16>,
    tokens: Vec<SynToken>,
}

struct Page {
    start: usize,
    tokens: Vec<CodeToken>,
    names: HashSet<String>,
    states: Vec<String>,
}

impl Page {
    fn placed(&self) -> impl Iterator<Item = CodeToken> + '_ {
        self.tokens.iter().map(|token| token.moved(self.start))
    }
}

/// What a replacement changed: the range that was rescanned, its new tokens and the tokens it replaced.
pub struct Change {
    pub range: NsRange,
    pub tokens: Vec<CodeToken>,
    pub replaced: Option<Vec<CodeToken>>,
}

/// The tokens of a text in pages of about 256 units, kept up to date edit by edit.
pub struct CodeTokenPages {
    pub syntax: Syntax,
    pub libraries: HashSet<String>,
    length: usize,
    pages: Vec<Page>,
    states: HashMap<String, i64>,
}

fn is_space(unit: u16) -> bool {
    matches!(unit, 0..=32 | 0x85 | 0xA0 | 0x1680 | 0x180E | 0x2000..=0x200F | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000 | 0xFEFF)
}

fn ends_in_state(units: &[u16], before: usize) -> bool {
    let mut end = before;
    while end > 0 && is_space(units[end - 1]) {
        end -= 1;
    }
    end >= 5 && units[end - 5..end].iter().copied().eq("state".encode_utf16())
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// A combining mark or a format character: the word boundary of ICU looks through them.
fn is_transparent(c: char) -> bool {
    matches!(u32::from(c), 0x300..=0x36F | 0x483..=0x489 | 0x591..=0x5BD | 0x610..=0x61A | 0x64B..=0x65F | 0x900..=0x903 | 0x93A..=0x94F
        | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2064 | 0x20D0..=0x20FF | 0xFE00..=0xFE0F
        | 0xFE20..=0xFE2F | 0xFEFF | 0xAD | 0xE0100..=0xE01EF)
}

fn word_before(chars: &[char], at: usize) -> bool {
    let mut j = at;
    while j > 0 && is_transparent(chars[j - 1]) {
        j -= 1;
    }
    j > 0 && is_word(chars[j - 1])
}

/// `\bstate\s+([A-Za-z_][A-Za-z0-9_]*)` over the text, as the names the match captures.
fn state_names(units: &[u16]) -> Vec<String> {
    let chars: Vec<char> = char::decode_utf16(units.iter().copied()).map(|c| c.unwrap_or('\u{FFFD}')).collect();
    let space = |c: char| matches!(c, '\t' | '\n' | '\u{c}' | '\r') || (c.is_whitespace() && !matches!(c, '\u{b}' | '\u{85}'));
    let mut found = Vec::new();
    let mut i = 0;
    while i + 5 <= chars.len() {
        if chars[i..i + 5] == ['s', 't', 'a', 't', 'e'] && !word_before(&chars, i) {
            let mut j = i + 5;
            while j < chars.len() && space(chars[j]) {
                j += 1;
            }
            if j > i + 5 && j < chars.len() && (chars[j].is_ascii_alphabetic() || chars[j] == '_') {
                let start = j;
                while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
                    j += 1;
                }
                found.push(chars[start..j].iter().collect());
                i = j;
                continue;
            }
        }
        i += 1;
    }
    found
}

fn prefix_end<T>(items: &[T], test: impl Fn(&T) -> bool) -> usize {
    items.partition_point(test)
}

impl CodeTokenPages {
    pub const PAGE_LENGTH: usize = 256;

    pub fn new(text: &[u16], syntax: Syntax, libraries: HashSet<String>) -> Self {
        let mut pages = Self { syntax, libraries, length: 0, pages: Vec::new(), states: HashMap::new() };
        pages.replace(NsRange::default(), text.len(), text);
        pages
    }

    pub fn length(&self) -> usize {
        self.length
    }

    pub fn tokens(&self) -> Vec<CodeToken> {
        self.pages.iter().flat_map(Page::placed).collect()
    }

    pub fn tokens_in(&self, range: std::ops::Range<usize>) -> Vec<CodeToken> {
        let mut found = Vec::new();
        if self.pages.is_empty() {
            return found;
        }
        for page in &self.pages[self.page_index(range.start)..] {
            if page.start >= range.end {
                break;
            }
            let from = prefix_end(&page.tokens, |t| t.range.max() + page.start <= range.start);
            for token in &page.tokens[from..] {
                if token.range.location + page.start >= range.end {
                    break;
                }
                found.push(token.moved(page.start));
            }
        }
        found
    }

    pub fn kind_at(&self, offset: usize) -> Option<Kind> {
        if offset >= self.length || self.pages.is_empty() {
            return None;
        }
        let page = &self.pages[self.page_index(offset)];
        let index = prefix_end(&page.tokens, |t| t.range.max() + page.start <= offset);
        page.tokens.get(index).filter(|t| t.range.location + page.start <= offset).map(|t| t.kind)
    }

    fn page_index(&self, offset: usize) -> usize {
        self.pages.partition_point(|page| page.start <= offset).saturating_sub(1)
    }

    fn end_of(&self, page: usize) -> usize {
        self.pages.get(page + 1).map_or(self.length, |next| next.start)
    }

    pub fn replace(&mut self, old: NsRange, inserted: usize, source: &[u16]) -> Change {
        let delta = inserted as i64 - old.length as i64;
        self.length = (self.length as i64 + delta) as usize;
        if self.syntax == Syntax::Plain {
            return Change { range: NsRange::new(old.location, inserted), tokens: Vec::new(), replaced: Some(Vec::new()) };
        }
        let first = self.page_index(old.location);
        let start = if self.pages.is_empty() { 0 } else { self.pages[first].start };
        let mut last = (first + 1).min(self.pages.len());
        let mut step = 1;
        while last < self.pages.len() && self.pages[last].start < old.max() {
            last += 1;
        }
        let (mut end, mut scans);
        loop {
            end = if last < self.pages.len() { (self.pages[last].start as i64 + delta) as usize } else { self.length };
            let (found, is_closed) = self.scan(&source[start..end], start);
            scans = found;
            if last == self.pages.len() || is_closed {
                break;
            }
            last = (last + step).min(self.pages.len());
            step *= 4;
        }
        let names: Vec<Vec<String>> = scans
            .iter()
            .map(|scan| if self.syntax == Syntax::Loom { state_names(&scan.text) } else { Vec::new() })
            .collect();
        let removed: Vec<String> = self.pages[first..last].iter().flat_map(|page| page.states.iter().cloned()).collect();
        let changed = self.count(names.iter().flatten().cloned(), removed.into_iter());
        let replaced: Vec<CodeToken> = self.pages[first..last].iter().flat_map(Page::placed).collect();
        let added: Vec<Page> = scans.iter().zip(names).map(|(scan, own)| self.page(scan, own)).collect();
        let own = first..first + added.len();
        self.pages.splice(first..last, added);
        if delta != 0 {
            for index in own.end..self.pages.len() {
                self.pages[index].start = (self.pages[index].start as i64 + delta) as usize;
            }
        }
        if changed.is_empty() {
            let tokens = self.pages[own].iter().flat_map(Page::placed).collect();
            return Change { range: NsRange::new(start, end - start), tokens, replaced: Some(replaced) };
        }
        let (mut low, mut high) = (own.start, own.end);
        for index in 0..self.pages.len() {
            if own.contains(&index) || !changed.iter().any(|name| self.pages[index].names.contains(name)) {
                continue;
            }
            let from = self.pages[index].start;
            let part = &source[from..self.end_of(index)];
            let scan = Scan { start: from, text: part.to_vec(), tokens: tokens_of(part) };
            let page = self.page(&scan, self.pages[index].states.clone());
            self.pages[index] = page;
            (low, high) = (low.min(index), high.max(index + 1));
        }
        let range = NsRange::new(self.pages[low].start, self.end_of(high - 1) - self.pages[low].start);
        Change { range, tokens: self.pages[low..high].iter().flat_map(Page::placed).collect(), replaced: None }
    }

    fn count(&mut self, added: impl Iterator<Item = String>, removed: impl Iterator<Item = String>) -> Vec<String> {
        let mut changes: HashMap<String, i64> = HashMap::new();
        for name in added {
            *changes.entry(name).or_default() += 1;
        }
        for name in removed {
            *changes.entry(name).or_default() -= 1;
        }
        let mut changed = Vec::new();
        for (name, change) in changes {
            if change == 0 {
                continue;
            }
            let before = self.states.get(&name).copied().unwrap_or(0);
            let after = before + change;
            if after > 0 {
                self.states.insert(name.clone(), after);
            } else {
                self.states.remove(&name);
            }
            if (before > 0) != (after > 0) {
                changed.push(name);
            }
        }
        changed
    }

    fn scan(&self, units: &[u16], at: usize) -> (Vec<Scan>, bool) {
        if self.syntax == Syntax::Json { scan_json(units, at) } else { scan_loom(units, at) }
    }

    fn page(&self, scan: &Scan, own: Vec<String>) -> Page {
        let text = &scan.text;
        if self.syntax != Syntax::Loom {
            return Page { start: scan.start, tokens: json(text), names: HashSet::new(), states: Vec::new() };
        }
        let mut page = Page { start: scan.start, tokens: Vec::new(), names: HashSet::new(), states: own };
        let unit = |index: usize| text.get(index).copied().unwrap_or(0);
        for token in &scan.tokens {
            let range = token.range;
            let kind = match token.kind {
                Syn::Keyword => Kind::Keyword,
                Syn::View => Kind::View,
                Syn::String => Kind::String,
                Syn::Interpolation => Kind::Interpolation,
                Syn::Number => Kind::Number,
                Syn::Comment => Kind::Comment,
                Syn::Symbol => Kind::Symbol,
                Syn::Binding => Kind::Binding,
                Syn::EnumCase => {
                    let next = unit(range.max());
                    let before = if range.location > 1 { unit(range.location - 2) } else { 0 };
                    let chained = (48..=57).contains(&before) || (65..=90).contains(&before) || (97..=122).contains(&before)
                        || before == 95 || before == 41 || before == 34;
                    if next == 40 || chained { Kind::Member } else { Kind::EnumCase }
                }
                Syn::Identifier => {
                    let name = String::from_utf16_lossy(&text[range.location..range.max()]);
                    let next = unit(range.max());
                    let previous = if range.location > 0 { unit(range.location - 1) } else { 0 };
                    if next == 46 && self.libraries.contains(&name) {
                        Kind::Library
                    } else if previous == 46 {
                        Kind::Member
                    } else {
                        let is_state = self.states.contains_key(&name);
                        page.names.insert(name);
                        if !is_state {
                            continue;
                        }
                        Kind::State
                    }
                }
            };
            page.tokens.push(CodeToken { kind, range });
        }
        page
    }
}

fn scan_json(units: &[u16], at: usize) -> (Vec<Scan>, bool) {
    let is_break = |index: usize| units[index] == 10 && (index == 0 || units[index - 1] != 92);
    let mut scans = Vec::new();
    let mut from = 0;
    for index in 0..units.len() {
        if index + 1 == units.len() || (index + 1 - from >= CodeTokenPages::PAGE_LENGTH && is_break(index)) {
            scans.push(Scan { start: at + from, text: units[from..=index].to_vec(), tokens: Vec::new() });
            from = index + 1;
        }
    }
    if scans.is_empty() {
        scans.push(Scan { start: at, text: Vec::new(), tokens: Vec::new() });
    }
    let closed = !units.is_empty() && is_break(units.len() - 1);
    (scans, closed)
}

fn scan_loom(units: &[u16], at: usize) -> (Vec<Scan>, bool) {
    let (found, is_closed) = token_pages(units);
    let mut pages: Vec<SynPage> = Vec::new();
    for page in found {
        match pages.last_mut() {
            Some(last) if ends_in_state(units, page.start) => {
                let shift = page.start - last.start;
                last.tokens.extend(
                    page.tokens.iter().map(|t| SynToken { kind: t.kind, range: NsRange::new(t.range.location + shift, t.range.length) }),
                );
            }
            _ => pages.push(page),
        }
    }
    let scans = (0..pages.len())
        .map(|index| {
            let end = pages.get(index + 1).map_or(units.len(), |next| next.start);
            Scan { start: at + pages[index].start, text: units[pages[index].start..end].to_vec(), tokens: std::mem::take(&mut pages[index].tokens) }
        })
        .collect();
    let closed = is_closed && !units.is_empty() && units[units.len() - 1] == 10 && !ends_in_state(units, units.len());
    (scans, closed)
}

/// The tokens to repaint after an edit: the range they cover, relative to `range.location`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeRepaint {
    pub range: NsRange,
    pub tokens: Vec<CodeToken>,
}

enum PendingJson {
    None,
    Single { range: NsRange, delta: i64 },
    Multiple,
}

/// Which tokens to repaint after each edit of the text.
pub struct CodeHighlight {
    pending_json: PendingJson,
    json_lines_are_independent: bool,
    pending_edit: Option<NsRange>,
    highlighted: CodeTokenPages,
}

impl Default for CodeHighlight {
    fn default() -> Self {
        Self::new()
    }
}

impl CodeHighlight {
    pub fn new() -> Self {
        Self {
            pending_json: PendingJson::None,
            json_lines_are_independent: true,
            pending_edit: None,
            highlighted: CodeTokenPages::new(&[], Syntax::Plain, HashSet::new()),
        }
    }

    pub fn note_edit(&mut self, range: NsRange, change_in_length: i64, syntax: Syntax) {
        self.pending_edit = Some(match self.pending_edit {
            Some(pending) => {
                let start = pending.location.min(range.location);
                let end = (pending.max() as i64 + change_in_length).max(range.max() as i64) as usize;
                NsRange::new(start, end - start)
            }
            None => range,
        });
        if syntax != Syntax::Json {
            return;
        }
        self.pending_json = match self.pending_json {
            PendingJson::None => PendingJson::Single { range, delta: change_in_length },
            _ => PendingJson::Multiple,
        };
    }

    pub fn discard_edits(&mut self) {
        self.pending_json = PendingJson::None;
        self.pending_edit = None;
    }

    pub fn repaint_all(&mut self, source: &[u16], syntax: Syntax, libraries: &HashSet<String>) -> CodeRepaint {
        self.discard_edits();
        if syntax == Syntax::Json {
            self.json_lines_are_independent = !source.windows(2).any(|pair| pair == [92, 10]);
        }
        let range = NsRange::new(0, source.len());
        if syntax != Syntax::Loom {
            self.highlighted = CodeTokenPages::new(&[], Syntax::Plain, HashSet::new());
            return CodeRepaint { range, tokens: classify(source, syntax, libraries) };
        }
        self.highlighted = CodeTokenPages::new(source, syntax, libraries.clone());
        CodeRepaint { range, tokens: self.highlighted.tokens() }
    }

    pub fn repaint_edit(&mut self, source: &[u16], syntax: Syntax, libraries: &HashSet<String>) -> Option<CodeRepaint> {
        if syntax != Syntax::Loom || self.highlighted.syntax != Syntax::Loom || &self.highlighted.libraries != libraries {
            return None;
        }
        let edited = self.pending_edit?;
        self.pending_edit = None;
        let length = source.len();
        let delta = length as i64 - self.highlighted.length() as i64;
        if edited.max() > length || (edited.length as i64) < delta {
            return None;
        }
        let change = self.highlighted.replace(NsRange::new(edited.location, (edited.length as i64 - delta) as usize), edited.length, source);
        let new = &change.tokens;
        let (mut low, mut high) = (change.range.location, change.range.max());
        let mut kept: &[CodeToken] = new;
        if let Some(old) = &change.replaced {
            let mut prefix = 0;
            while prefix < old.len() && prefix < new.len() && old[prefix] == new[prefix] && new[prefix].range.max() <= edited.location {
                prefix += 1;
            }
            let mut suffix = 0;
            while suffix < old.len() - prefix && suffix < new.len() - prefix {
                let a = old[old.len() - 1 - suffix];
                let b = new[new.len() - 1 - suffix];
                if a.kind != b.kind
                    || a.range.length != b.range.length
                    || a.range.location as i64 + delta != b.range.location as i64
                    || b.range.location < edited.max()
                {
                    break;
                }
                suffix += 1;
            }
            kept = &new[prefix..new.len() - suffix];
            low = edited.location.min(if prefix > 0 { new[prefix - 1].range.max() } else { low });
            high = edited.max().max(if suffix > 0 { new[new.len() - suffix].range.location } else { high });
        }
        Some(CodeRepaint { range: NsRange::new(low, high - low), tokens: kept.iter().map(|t| t.moved(0).shifted_back(low)).collect() })
    }

    pub fn repaint_json_edit(&mut self, source: &[u16], syntax: Syntax, lines: &mut LineOffsetIndex) -> Option<CodeRepaint> {
        let PendingJson::Single { range: edited, delta } = self.pending_json else { return None };
        if syntax != Syntax::Json || !self.json_lines_are_independent {
            return None;
        }
        let length = source.len();
        let old_length = lines.total_length();
        if length as i64 != old_length as i64 + delta || edited.location > old_length || (edited.length as i64) < delta || edited.max() > length {
            return None;
        }
        let old_range = NsRange::new(edited.location, (edited.length as i64 - delta) as usize);
        let line = lines.line(edited.location);
        let start = lines.offset(line);
        let end = if line < lines.line_count() { lines.offset(line + 1) } else { old_length };
        if old_range.max() > end || !(line == lines.line_count() || old_range.max() < end) {
            return None;
        }
        let replacement = &source[edited.location..edited.max()];
        let range = NsRange::new(start, (end as i64 + delta) as usize - start);
        let changed_line = &source[range.location..range.max()];
        if changed_line.windows(2).any(|pair| pair == [92, 10]) || !lines.apply_edit(old_range, replacement, length) {
            return None;
        }
        self.pending_json = PendingJson::None;
        Some(CodeRepaint { range, tokens: json(changed_line) })
    }
}

impl CodeToken {
    fn shifted_back(self, by: usize) -> Self {
        Self { kind: self.kind, range: NsRange::new(self.range.location - by, self.range.length) }
    }
}

/// The ranges of the tokens of Loom source, apart from the plain identifiers, and the ranges of those identifiers.
pub fn syntax_ranges(units: &[u16]) -> (Vec<NsRange>, Vec<NsRange>) {
    let tokens = tokens_of(units);
    let named = |identifier: bool| tokens.iter().filter(|t| (t.kind == Syn::Identifier) == identifier).map(|t| t.range).collect();
    (named(false), named(true))
}
