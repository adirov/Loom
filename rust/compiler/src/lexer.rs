use crate::parse_double;

use crate::CompileError;
use crate::syntax::Location;
use crate::text::{first_column, is_letter, is_number, is_whitespace};

#[derive(Clone, Debug, PartialEq)]
pub enum TokenKind {
    Ident(String),
    Number(f64, bool),
    Pixels(f64),
    String(String),
    Symbol(&'static str),
    Eof,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub kind: TokenKind,
    pub loc: Location,
    pub end: u64,
    pub content_line: u32,
    pub integer_magnitude: Option<std::num::NonZeroU64>,
    pub interpolations: Vec<Location>,
}

impl Token {
    fn new(kind: TokenKind, loc: Location, end: u64) -> Self {
        Token { kind, loc, end, content_line: 0, integer_magnitude: None, interpolations: Vec::new() }
    }
}

pub(crate) const OPEN: &str = "\u{1}";
pub(crate) const CLOSE: &str = "\u{2}";

const IDENTIFIER: u8 = 1;
const DIGIT: u8 = 2;
const BLANK: u8 = 4;
const QUOTED: u8 = 8;
const RAW: u8 = 16;
const REMARK: u8 = 32;
const SPACING: u8 = 64;
const CLASSES: [u8; 256] = {
    let mut classes = [0; 256];
    let mut b = 0;
    while b < 128 {
        let c = b as u8;
        classes[b] = match c {
            b'\n' | b'\r' => 0,
            b'"' => REMARK,
            b'\\' => RAW | REMARK,
            b'*' => QUOTED | RAW,
            1 | 2 => QUOTED | REMARK,
            _ => QUOTED | RAW | REMARK,
        };
        if c.is_ascii_alphanumeric() || c == b'_' || c == b'@' {
            classes[b] |= IDENTIFIER;
        }
        if c.is_ascii_digit() {
            classes[b] |= DIGIT;
        }
        if matches!(c, b' ' | b'\t' | b';') {
            classes[b] |= BLANK;
        }
        if matches!(c, b'\n' | b'\r' | 11 | 12 | b'/') {
            classes[b] |= SPACING;
        }
        b += 1;
    }
    classes
};

pub struct Lexer<'a> {
    source: &'a str,
    i: usize,
    pub(crate) line: u32,
    pub(crate) col: u32,
    u16: u64,
    one_line_strings: bool,
    pub(crate) unclosed_comment: Option<Location>,
    spanning_strings: Vec<Location>,
    pub(crate) warnings: Vec<CompileError>,
    pub(crate) collect_warnings: bool,
    restart_points: Option<Vec<(u64, u32)>>,
    last_restart: Option<u64>,
}

struct Comment {
    start: usize,
    start_utf16: u64,
    end: usize,
    end_utf16: u64,
    multiline: bool,
}

enum Region {
    Expression(u32),
    QuotedString,
    RawString,
    LineComment,
    BlockComment,
}

pub(crate) fn is_identifier_part(c: &str) -> bool {
    match c.as_bytes() {
        [b] if b.is_ascii() => matches!(b, b'0'..=b'9' | b'@'..=b'Z' | b'_' | b'a'..=b'z'),
        _ => is_letter(c) || is_number(c),
    }
}

impl<'a> Lexer<'a> {
    pub fn new(source: &'a str, offset_base: u64, line: u32) -> Self {
        Lexer {
            source,
            i: 0,
            line,
            col: 1,
            u16: offset_base,
            one_line_strings: false,
            unclosed_comment: None,
            spanning_strings: Vec::new(),
            warnings: Vec::new(),
            collect_warnings: false,
            restart_points: None,
            last_restart: if offset_base > 0 { Some(offset_base) } else { None },
        }
    }

    fn at(&self, k: usize) -> &'a str {
        let bytes = self.source.as_bytes();
        if bytes[k].is_ascii() && bytes[k] != b'\r' && bytes.get(k + 1).is_none_or(u8::is_ascii) {
            return &self.source[k..k + 1];
        }
        first_column(&self.source[k..])
    }

    fn is(&self, k: usize, text: &str) -> bool {
        self.source.as_bytes().get(k) == text.as_bytes().first() && self.at(k) == text
    }

    fn ended(&self) -> bool {
        self.i >= self.source.len()
    }

    fn current(&self) -> &'a str {
        self.at(self.i)
    }

    pub(crate) fn is_newline(text: &str) -> bool {
        text == "\n" || text == "\r\n"
    }

    fn error(&self, message: String, loc: Location) -> CompileError {
        CompileError::new(message, loc.line, loc.column)
    }

    fn is_percent_end(&self, from: usize) -> bool {
        let count = self.source.len();
        let mut j = from;
        while j < count {
            match self.at(j) {
                ")" | "," | "]" | "}" | ":" | "\n" | "\r\n" => return true,
                c if loom_strings::equal(c, ";") => return true,
                c if is_whitespace(c) => j += c.len(),
                "/" if j + 1 < count => {
                    if self.is(j + 1, "/") {
                        return true;
                    }
                    if !self.is(j + 1, "*") {
                        return false;
                    }
                    j += 2;
                    while j < count && !(self.is(j, "*") && self.is(j + 1, "/")) {
                        j += self.at(j).len();
                    }
                    if j >= count {
                        return false;
                    }
                    j += 2;
                }
                _ => return false,
            }
        }
        true
    }

    fn advance(&mut self) {
        self.step(self.current());
    }

    fn step(&mut self, c: &str) {
        self.i += c.len();
        self.u16 += if c.len() == 1 { 1 } else { c.encode_utf16().count() as u64 };
        if Self::is_newline(c) {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
    }

    fn run(&mut self, class: u8) -> &'a str {
        let rest = &self.source.as_bytes()[self.i..];
        let mut count = rest.iter().position(|&b| CLASSES[usize::from(b)] & class == 0).unwrap_or(rest.len());
        if count > 0 && rest.get(count).is_some_and(|b| !b.is_ascii()) {
            count -= 1;
        }
        let text = &self.source[self.i..self.i + count];
        self.i += count;
        self.u16 += count as u64;
        self.col += count as u32;
        text
    }

    fn is_identifier_start(c: &str) -> bool {
        match c.as_bytes() {
            [b] if b.is_ascii() => matches!(b, b'@'..=b'Z' | b'_' | b'a'..=b'z'),
            _ => is_letter(c),
        }
    }

    fn at_raw_quote(&self) -> bool {
        self.source.as_bytes()[self.i..].starts_with(b"\"\"\"")
    }

    fn skip_identifier(&mut self) {
        loop {
            self.run(IDENTIFIER);
            match self.source.as_bytes().get(self.i) {
                Some(&b) if !b.is_ascii() || CLASSES[usize::from(b)] & IDENTIFIER != 0 => {}
                _ => return,
            }
            let c = self.current();
            if !is_identifier_part(c) {
                return;
            }
            self.step(c);
        }
    }

    fn scan_interpolation(&mut self) -> bool {
        let mut regions = vec![Region::Expression(1)];
        while !self.ended() {
            let Some(region) = regions.last_mut() else { break };
            let c = self.current();
            let after = self.i + c.len();
            let next = (after < self.source.len()).then(|| self.at(after));
            match region {
                Region::Expression(depth) => match c {
                    "(" => *depth += 1,
                    ")" if *depth > 1 => *depth -= 1,
                    ")" => {
                        regions.pop();
                        if regions.is_empty() {
                            return true;
                        }
                    }
                    "\"" if self.at_raw_quote() => {
                        regions.push(Region::RawString);
                        self.advance();
                        self.advance();
                    }
                    "\"" => regions.push(Region::QuotedString),
                    "/" if next == Some("/") => {
                        regions.push(Region::LineComment);
                        self.advance();
                    }
                    "/" if next == Some("*") => {
                        regions.push(Region::BlockComment);
                        self.advance();
                    }
                    _ => {}
                },
                Region::QuotedString => {
                    if c == "\\"
                        && let Some(next) = next
                    {
                        if next == "(" {
                            regions.push(Region::Expression(1));
                        }
                        self.advance();
                    } else if c == "\"" {
                        regions.pop();
                    }
                }
                Region::RawString => {
                    if self.at_raw_quote() {
                        regions.pop();
                        self.advance();
                        self.advance();
                    }
                }
                Region::LineComment => {
                    if Self::is_newline(c) {
                        regions.pop();
                    }
                }
                Region::BlockComment => {
                    if c == "*" && next == Some("/") {
                        regions.pop();
                        self.advance();
                    }
                }
            }
            self.advance();
        }
        false
    }

    pub fn tokens(&mut self) -> Result<Vec<Token>, CompileError> {
        self.read_tokens(false)
    }

    pub(crate) fn read_tokens(&mut self, document: bool) -> Result<Vec<Token>, CompileError> {
        let mut produced = Vec::with_capacity(self.source.len() / 3 + 1);
        loop {
            let token = match self.token() {
                Ok(token) => token,
                Err(error) if document && !self.spanning_strings.is_empty() => {
                    let end = Location { line: self.line, column: self.col, offset: self.u16 };
                    produced.push(Token::new(TokenKind::Eof, end, end.offset));
                    let mut parser = crate::Parser::new(produced, false);
                    if let Err(failure) = parser.file(false)
                        && !parser.found_unclosed_brace
                        && (failure.line, failure.column) < (end.line, end.column)
                    {
                        if let Some(at) = self
                            .spanning_strings
                            .iter()
                            .rev()
                            .find(|l| (l.line, l.column) <= (failure.line, failure.column))
                        {
                            return Err(self.error("unterminated string".into(), *at));
                        }
                        return Err(failure);
                    }
                    return Err(error);
                }
                Err(error) => return Err(error),
            };
            let ended = matches!(token.kind, TokenKind::Eof);
            produced.push(token);
            if ended {
                return Ok(produced);
            }
        }
    }

    pub fn tokens_before_error(&mut self) -> Vec<Token> {
        let mut produced = Vec::new();
        while let Ok(token) = self.token() {
            let ended = token.kind == TokenKind::Eof;
            produced.push(token);
            if ended {
                break;
            }
        }
        produced
    }

    pub fn tokens_without_invalid(&mut self) -> (Vec<Token>, Option<u64>) {
        let mut comment_end = 0;
        let mut produced = Vec::new();
        while let Ok((_, token)) = self.next_valid::<true>(|comment| comment_end = comment.end_utf16) {
            let done = token.kind == TokenKind::Eof;
            produced.push(token);
            if done {
                return (produced, None);
            }
        }
        let token_end = produced.last().map_or(0, |t| t.end);
        (produced, Some(comment_end.max(token_end)))
    }

    fn next_valid<const KEEP_TEXT: bool>(&mut self, mut comment: impl FnMut(Comment)) -> Result<(usize, Token), usize> {
        loop {
            let c = self.skip_trivia(&mut comment);
            let start = self.i;
            match self.read_token::<KEEP_TEXT>(c) {
                Ok(token) => return Ok((start, token)),
                Err(_) if c == "\"" => return Err(start),
                Err(_) if self.i == start => self.step(c),
                Err(_) => {}
            }
        }
    }

    pub fn tokens_and_errors(&mut self) -> (Vec<Token>, Vec<CompileError>) {
        let start = (self.i, self.line, self.col, self.u16);
        if let Ok(tokens) = self.tokens() {
            return (tokens, Vec::new());
        }
        (self.i, self.line, self.col, self.u16) = start;
        self.one_line_strings = true;
        let mut produced = Vec::with_capacity(self.source.len() / 3 + 1);
        let mut errors = Vec::new();
        loop {
            let c = self.skip_trivia(|_| {});
            let before = (self.i, self.line, self.col, self.u16);
            match self.read_token::<true>(c) {
                Ok(token) => {
                    let ended = token.kind == TokenKind::Eof;
                    produced.push(token);
                    if ended {
                        return (produced, errors);
                    }
                }
                Err(error) => {
                    errors.push(error);
                    (self.i, self.line, self.col, self.u16) = before;
                    let loc = Location { line: self.line, column: self.col, offset: self.u16 };
                    let raw = self.at_raw_quote();
                    let quoted = self.is(self.i, "\"");
                    self.advance();
                    while quoted && !self.ended() && (raw || !Self::is_newline(self.current())) {
                        self.advance();
                    }
                    if quoted {
                        produced.push(Token::new(TokenKind::String(String::new()), loc, self.u16));
                    }
                }
            }
        }
    }

    fn token(&mut self) -> Result<Token, CompileError> {
        let c = self.skip_trivia(|_| {});
        self.read_token::<true>(c)
    }

    fn read_token<const KEEP_TEXT: bool>(&mut self, c: &str) -> Result<Token, CompileError> {
        let loc = Location { line: self.line, column: self.col, offset: self.u16 };
        if self.ended() {
            return Ok(Token::new(TokenKind::Eof, loc, self.u16));
        }
        if Self::is_identifier_start(c) {
            let start = self.i;
            self.skip_identifier();
            let name = if KEEP_TEXT { &self.source[start..self.i] } else { "" };
            Ok(Token::new(TokenKind::Ident(name.to_owned()), loc, self.u16))
        } else if is_number(c) {
            let mut s = String::new();
            let mut is_int = true;
            loop {
                s.push_str(self.run(DIGIT));
                if self.ended() {
                    break;
                }
                let d = self.current();
                let point = d == "." && is_int && self.i + 1 < self.source.len() && is_number(self.at(self.i + 1));
                if !point && d != "_" && !is_number(d) {
                    break;
                }
                is_int &= !point;
                if d != "_" {
                    s.push_str(d);
                }
                self.step(d);
            }
            let Some(v) = parse_double(&s) else {
                return Err(self.error(format!("bad number {s}"), loc));
            };
            if self.is(self.i, "%") && self.is_percent_end(self.i + 1) {
                self.advance();
                s.push('%');
                return Ok(Token::new(TokenKind::String(s), loc, self.u16));
            }
            if self.is(self.i, "p")
                && self.is(self.i + 1, "x")
                && !(self.i + 2 < self.source.len() && is_identifier_part(self.at(self.i + 2)))
            {
                self.advance();
                self.advance();
                return Ok(Token::new(TokenKind::Pixels(v), loc, self.u16));
            }
            let mut number = Token::new(TokenKind::Number(v, is_int), loc, self.u16);
            if is_int && v >= 9e15 {
                number.integer_magnitude = s.parse().ok();
            }
            Ok(number)
        } else if self.at_raw_quote() {
            self.advance();
            self.advance();
            self.advance();
            if !self.ended() && Self::is_newline(self.current()) {
                self.advance();
            }
            let content_line = self.line;
            let mut s = String::new();
            loop {
                let run = self.run(RAW);
                if KEEP_TEXT {
                    s.push_str(run);
                }
                if self.ended() {
                    return Err(self.error("unterminated \"\"\" string".into(), loc));
                }
                if self.at_raw_quote() {
                    self.advance();
                    self.advance();
                    self.advance();
                    break;
                }
                let d = self.current();
                if KEEP_TEXT {
                    s.push_str(if d == OPEN || d == CLOSE { " " } else { d });
                }
                self.step(d);
            }
            let mut token = Token::new(TokenKind::String(s), loc, self.u16);
            token.content_line = content_line;
            Ok(token)
        } else if c == "\"" {
            self.advance();
            let mut s = String::new();
            let mut interpolations = Vec::new();
            loop {
                let run = self.run(QUOTED);
                if KEEP_TEXT {
                    s.push_str(run);
                }
                if self.ended() || (self.one_line_strings && Self::is_newline(self.current())) {
                    return Err(self.error("unterminated string".into(), loc));
                }
                let d = self.current();
                if d == "\"" {
                    self.advance();
                    break;
                }
                if d == "\\" && self.i + 1 < self.source.len() {
                    let n = self.at(self.i + 1);
                    let escape = (self.line, self.col);
                    self.advance();
                    self.advance();
                    match n {
                        _ if !KEEP_TEXT && n != "(" => {}
                        "n" => s.push('\n'),
                        "t" => s.push('\t'),
                        "(" => {
                            if KEEP_TEXT {
                                interpolations.push(Location { line: self.line, column: self.col, offset: self.u16 });
                            }
                            let start = self.i;
                            if !self.scan_interpolation() {
                                return Err(self.error("unterminated string".into(), loc));
                            }
                            if KEEP_TEXT {
                                s.push_str(OPEN);
                                s.push_str(&self.source[start..self.i]);
                                s.push_str(CLOSE);
                            }
                            self.advance();
                        }
                        _ => {
                            if self.collect_warnings && n.len() == 1 && n.as_bytes()[0].is_ascii_alphanumeric() {
                                let code = n.as_bytes()[0];
                                self.warnings.push(CompileError::new(format!("\\{n} is not a string escape: the backslash is dropped and the text keeps \"{n}\". For a regular expression write \\\\{n}; for a character by its code use fromCodepoints([{code}])"),escape.0,escape.1));
                            }
                            s.push_str(n);
                        }
                    }
                    continue;
                }
                if KEEP_TEXT {
                    if Self::is_newline(d) && self.spanning_strings.last().is_none_or(|l| l.offset != loc.offset) {
                        self.spanning_strings.push(loc);
                    }
                    s.push_str(d);
                }
                self.step(d);
            }
            let mut token = Token::new(TokenKind::String(s), loc, self.u16);
            token.interpolations = interpolations;
            Ok(token)
        } else {
            let matched = match c {
                "." if self.is(self.i + 1, ".") && self.is(self.i + 2, ".") => "...",
                "&" if self.is(self.i + 1, "&") => "&&",
                "|" if self.is(self.i + 1, "|") => "||",
                "=" if self.is(self.i + 1, ">") => "=>",
                "=" if self.is(self.i + 1, "=") => "==",
                "!" if self.is(self.i + 1, "=") => "!=",
                "<" if self.is(self.i + 1, "=") => "<=",
                ">" if self.is(self.i + 1, "=") => ">=",
                "+" if self.is(self.i + 1, "=") => "+=",
                "-" if self.is(self.i + 1, "=") => "-=",
                "*" if self.is(self.i + 1, "=") => "*=",
                "?" if self.is(self.i + 1, "?") => "??",
                "?" if self.is(self.i + 1, ".") => "?.",
                "-" if self.is(self.i + 1, ">") => "->",
                "{" => "{",
                "}" => "}",
                "(" => "(",
                ")" => ")",
                "[" => "[",
                "]" => "]",
                "," => ",",
                ":" => ":",
                "." => ".",
                "=" => "=",
                "+" => "+",
                "-" => "-",
                "*" => "*",
                "/" => "/",
                "%" => "%",
                "<" => "<",
                ">" => ">",
                "!" => "!",
                "?" => "?",
                "$" => "$",
                _ if !KEEP_TEXT => return Err(self.error(String::new(), loc)),
                _ => return Err(self.error(format!("unexpected character '{c}'"), loc)),
            };
            self.i += matched.len();
            self.u16 += matched.len() as u64;
            self.col += matched.len() as u32;
            Ok(Token::new(TokenKind::Symbol(matched), loc, self.u16))
        }
    }

    pub(crate) fn formatting_tokens(mut self, mut visit: impl FnMut(usize, &TokenKind)) -> Vec<(usize, usize, bool)> {
        let mut spans = Vec::new();
        let mut offset = loop {
            let token = self.next_valid::<false>(|comment| {
                if comment.multiline {
                    spans.push((comment.start, comment.end, true));
                }
            });
            match token {
                Ok((start, token)) => {
                    if token.loc.line != self.line && matches!(token.kind, TokenKind::String(_)) {
                        spans.push((start, self.i, false));
                    }
                    visit(start, &token.kind);
                    if token.kind == TokenKind::Eof {
                        return spans;
                    }
                }
                Err(start) => break start,
            }
        };
        for raw in self.source[offset..].split_inclusive('\n') {
            let body = raw.strip_suffix("\r\n").or_else(|| raw.strip_suffix('\n')).unwrap_or(raw);
            let mut part = Lexer::new(body, 0, 1);
            loop {
                let c = part.skip_trivia(|_| {});
                let at = offset + part.i;
                let Ok(token) = part.read_token::<false>(c) else { break };
                if token.kind == TokenKind::Eof {
                    break;
                }
                visit(at, &token.kind);
            }
            offset += raw.len();
        }
        spans
    }

    fn skip_trivia(&mut self, mut comment: impl FnMut(Comment)) -> &'a str {
        loop {
            let Some(&b) = self.source.as_bytes().get(self.i) else { return "" };
            let class = CLASSES[usize::from(b)];
            if class & BLANK != 0 && !self.run(BLANK).is_empty() {
                continue;
            }
            let c = self.current();
            if b.is_ascii() && class & (SPACING | BLANK) == 0 {
                return c;
            }
            if is_whitespace(c) || loom_strings::equal(c, ";") {
                self.step(c);
                if Self::is_newline(c) {
                    self.note_restart();
                }
                continue;
            }
            let start = self.i;
            let start_utf16 = self.u16;
            if c == "/" && self.is(self.i + 1, "/") {
                self.skip_line();
                comment(Comment { start, start_utf16, end: self.i, end_utf16: self.u16, multiline: false });
                continue;
            }
            if c == "/" && self.is(self.i + 1, "*") {
                let opening = Location { line: self.line, column: self.col, offset: self.u16 };
                self.advance();
                self.advance();
                loop {
                    self.run(REMARK);
                    if self.ended() {
                        self.unclosed_comment = Some(opening);
                        break;
                    }
                    if self.is(self.i, "*") && self.is(self.i + 1, "/") {
                        self.advance();
                        self.advance();
                        break;
                    }
                    self.advance();
                }
                comment(Comment { start, start_utf16, end: self.i, end_utf16: self.u16, multiline: opening.line != self.line });
                continue;
            }
            return c;
        }
    }

    /// A line break between two tokens where the lexer can start again, at least 256 units after the last one.
    fn note_restart(&mut self) {
        let Some(points) = &mut self.restart_points else { return };
        if self.last_restart.is_none_or(|last| self.u16 - last >= 256) {
            points.push((self.u16, self.line));
            self.last_restart = Some(self.u16);
        }
    }

    fn skip_line(&mut self) {
        let rest = &self.source[self.i..];
        let line = rest.find('\n').map_or(rest, |end| rest[..end].strip_suffix('\r').unwrap_or(&rest[..end]));
        if line.is_ascii() {
            self.i += line.len();
            self.u16 += line.len() as u64;
            self.col += line.len() as u32;
            return;
        }
        let end = self.i + line.len();
        while self.i < end {
            self.advance();
        }
    }
}

/// Everything the editor's highlighter needs from one lexing of a document.
pub struct SyntaxScan {
    pub tokens: Vec<Token>,
    /// The start and the end of each comment, in UTF-16 units.
    pub comments: Vec<(u64, u64)>,
    /// The offset and line of each place where the lexer can start again.
    pub restart_points: Vec<(u64, u32)>,
    pub is_closed: bool,
}

impl SyntaxScan {
    pub fn edited(
        source: &str,
        previous: Option<(&str, &[Token], &[(u64, u32)])>,
    ) -> Option<(Vec<Token>, Vec<(u64, u32)>)> {
        let mut start = 0;
        let mut line = 1;
        let mut offset = 0;
        let mut points = Vec::new();
        let mut tokens = Vec::new();
        if let Some((old, prior, restarts)) = previous.filter(|p| !p.2.is_empty()) {
            let common = old
                .bytes()
                .zip(source.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            let mut prefix = common;
            while !source.is_char_boundary(prefix) {
                prefix -= 1;
            }
            let units = source[..prefix].encode_utf16().count() as u64;
            let n = restarts.partition_point(|p| p.0 <= units);
            if n > 0 {
                (offset, line) = restarts[n - 1];
                let mut consumed = 0;
                start = source
                    .char_indices()
                    .find_map(|(i, c)| {
                        if consumed == offset {
                            return Some(i);
                        }
                        consumed += c.len_utf16() as u64;
                        None
                    })
                    .unwrap_or(source.len());
                let count = prior.partition_point(|t| t.loc.offset < offset);
                tokens.extend_from_slice(&prior[..count]);
                points.extend_from_slice(&restarts[..n]);
            }
        }
        let mut lexer = Lexer::new(&source[start..], offset, line);
        lexer.last_restart = points.last().map(|p| p.0);
        lexer.restart_points = Some(points);
        let mut tail = lexer.tokens().ok()?;
        if tokens.is_empty() {
            tokens = tail;
        } else {
            tokens.append(&mut tail);
        }
        let points = if lexer.unclosed_comment.is_some() {
            Vec::new()
        } else {
            lexer.restart_points?
        };
        Some((tokens, points))
    }

    pub(crate) fn strict(source: &str, points: bool) -> (Self, Vec<Location>, Option<CompileError>) {
        let mut lexer = Lexer::new(source, 0, 1);
        lexer.restart_points = points.then(Vec::new);
        let mut comments = Vec::new();
        let mut tokens = Vec::new();
        let failure = loop {
            let c = lexer.skip_trivia(|comment| comments.push((comment.start_utf16, comment.end_utf16)));
            let token = match lexer.read_token::<true>(c) {
                Ok(t) => t,
                Err(e) => break Some(e),
            };
            let done = token.kind == TokenKind::Eof;
            tokens.push(token);
            if done {
                break None;
            }
        };
        let is_closed = lexer.unclosed_comment.is_none();
        let restart_points = lexer.restart_points.unwrap_or_default();
        (Self { tokens, comments, restart_points, is_closed }, lexer.spanning_strings, failure)
    }

    /// The tokens of a document that may be broken: invalid characters are skipped, and after an unterminated
    /// string the rest is lexed line by line.
    pub fn new(source: &str, record_restart_points: bool) -> Self {
        let mut lexer = Lexer::new(source, 0, 1);
        lexer.restart_points = record_restart_points.then(Vec::new);
        let mut comments: Vec<(u64, u64)> = Vec::new();
        let mut tokens = Vec::new();
        let mut broken = None;
        loop {
            match lexer.next_valid::<true>(|comment| comments.push((comment.start_utf16, comment.end_utf16))) {
                Ok((_, token)) => {
                    let done = token.kind == TokenKind::Eof;
                    tokens.push(token);
                    if done {
                        break;
                    }
                }
                Err(_) => {
                    let token_end = tokens.last().map_or(0, |t| t.end);
                    broken = Some(comments.last().map_or(0, |c| c.1).max(token_end));
                    break;
                }
            }
        }
        let mut is_closed = broken.is_none();
        if let Some(end) = broken {
            let mut units = 0;
            let start = source
                .char_indices()
                .find(|(_, c)| {
                    let reached = units as u64 >= end;
                    units += c.len_utf16();
                    reached
                })
                .map_or(source.len(), |(at, _)| at);
            let mut line = 1 + source[..start].matches('\n').count() as u32;
            let mut offset = end;
            for whole in source[start..].split_inclusive('\n') {
                let body = whole.strip_suffix('\n').unwrap_or(whole);
                let body = if body.len() < whole.len() { body.strip_suffix('\r').unwrap_or(body) } else { body };
                let mut part = Lexer::new(body, offset, line);
                loop {
                    let c = part.skip_trivia(|comment| comments.push((comment.start_utf16, comment.end_utf16)));
                    match part.read_token::<true>(c) {
                        Ok(token) if token.kind != TokenKind::Eof => tokens.push(token),
                        _ => break,
                    }
                }
                offset += whole.encode_utf16().count() as u64;
                line += 1;
            }
        }
        let mut restart_points = lexer.restart_points.take().unwrap_or_default();
        if let Some(open) = lexer.unclosed_comment {
            is_closed = false;
            restart_points = Vec::new();
            if record_restart_points {
                let lead_end = source
                    .char_indices()
                    .scan(0u64, |units, (at, c)| {
                        let here = *units;
                        *units += c.len_utf16() as u64;
                        Some((here, at))
                    })
                    .find(|&(units, _)| units >= open.offset)
                    .map_or(source.len(), |(_, at)| at);
                let mut lead = Lexer::new(&source[..lead_end], 0, 1);
                lead.restart_points = Some(Vec::new());
                let _ = lead.tokens_without_invalid();
                restart_points = lead.restart_points.take().unwrap_or_default();
            }
        }
        Self { tokens, comments, restart_points, is_closed }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::source_columns;

    fn kinds(source: &str) -> Vec<TokenKind> {
        Lexer::new(source, 0, 1).tokens().unwrap().into_iter().map(|t| t.kind).collect()
    }

    #[test]
    fn symbols_take_the_longest_listed_form() {
        use TokenKind::*;
        assert_eq!(
            kinds("a??.b ?. -> ... .5"),
            [
                Ident("a".into()),
                Symbol("??"),
                Symbol("."),
                Ident("b".into()),
                Symbol("?."),
                Symbol("->"),
                Symbol("..."),
                Symbol("."),
                Number(5.0, true),
                Eof
            ]
        );
    }

    #[test]
    fn numbers_and_percentages() {
        use TokenKind::*;
        assert_eq!(
            kinds("1_000 2.5 3.x"),
            [Number(1000.0, true), Number(2.5, false), Number(3.0, true), Symbol("."), Ident("x".into()), Eof]
        );
        assert_eq!(
            kinds("50%, 5 % 2"),
            [String("50%".into()), Symbol(","), Number(5.0, true), Symbol("%"), Number(2.0, true), Eof]
        );
        assert_eq!(kinds("(50%)")[1], String("50%".into()));
        assert_eq!(kinds("50% /* c */)")[0], String("50%".into()));
        assert_eq!(kinds("50%\u{37e}x"), [String("50%".into()), Ident("x".into()), Eof]);
        assert_eq!(kinds("50%x")[1], Symbol("%"));
    }

    #[test]
    fn an_unfinished_comment_goes_to_the_end() {
        use TokenKind::*;
        for source in ["a /* b", "a /* b *", "a /*", "a /* }", "a /* e\u{301}", "a /* b */", "a /**/", "a /*/"] {
            assert_eq!(kinds(source), [Ident("a".into()), Eof], "{source}");
        }
        assert_eq!(kinds("/* b */ a"), [Ident("a".into()), Eof]);
    }

    #[test]
    fn strings_keep_interpolated_code() {
        let tokens = Lexer::new("  \"a\\(f(\"x)\") + 1)b\\n\"", 0, 1).tokens().unwrap();
        assert_eq!(tokens[0].kind, TokenKind::String("a\u{1}f(\"x)\") + 1\u{2}b\n".into()));
        assert_eq!(tokens[0].interpolations, [Location { line: 1, column: 7, offset: 6 }]);
        let raw = Lexer::new("x = \"\"\"\nline \u{1}\n\"\"\"", 0, 1).tokens().unwrap();
        assert_eq!(raw[2].kind, TokenKind::String("line  \n".into()));
        assert_eq!(raw[2].content_line, 2);
    }

    #[test]
    fn positions_count_clusters_and_utf16() {
        let tokens = Lexer::new("\"e\u{301}😀\" x\r\n  y", 0, 1).tokens().unwrap();
        assert_eq!(tokens[1].loc, Location { line: 1, column: 6, offset: 7 });
        assert_eq!(tokens[2].loc, Location { line: 2, column: 3, offset: 12 });
    }

    #[test]
    fn random_sources_keep_every_position() {
        const PARTS: [&str; 40] = [
            "a",
            "_b1",
            "Text",
            "@x",
            "\u{e9}t\u{e9}",
            "e\u{301}",
            "a\u{200d}b",
            "\u{1f469}\u{200d}\u{1f467}",
            "\u{1f1e6}\u{1f1e7}",
            "\u{1f1e6}",
            "12",
            "1_000",
            "2.5",
            "3.x",
            "50%",
            "7px",
            "7pxs",
            "\u{663}",
            " ",
            "  ",
            ";",
            "\t",
            "\n",
            "\r\n",
            "\r",
            "\r\r\n",
            "\u{a0}",
            "// c\n",
            "// \u{e9}\r\n",
            "/* c */",
            "/* \u{e9}\n*/",
            "/",
            "*",
            "\"s\"",
            "\"\u{e9}\\n\\(a + \"b\")\"",
            "\"\"\"r\n\u{1}\"\"\"",
            "\"",
            "\\",
            "(",
            ")",
        ];
        let mut state = 11u64;
        let mut next = |limit: usize| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (state >> 33) as usize % limit
        };
        let (mut read, mut refused) = (0, 0);
        for _ in 0..6000 {
            let source: String = (0..next(14)).map(|_| PARTS[next(PARTS.len())]).collect();
            let mut places = std::collections::BTreeMap::new();
            let mut at = Location { line: 1, column: 1, offset: 0 };
            for (start, end) in source_columns(&source) {
                places.insert(at.offset, (at, start as usize));
                let text = &source[start as usize..end as usize];
                at.offset += text.encode_utf16().count() as u64;
                at.column += 1;
                if text == "\n" || text == "\r\n" {
                    (at.line, at.column) = (at.line + 1, 1);
                }
            }
            places.insert(at.offset, (at, source.len()));
            let (tokens, errors) = Lexer::new(&source, 0, 1).tokens_and_errors();
            for token in &tokens {
                let (place, start) = places[&token.loc.offset];
                assert_eq!(token.loc, place, "{source:?}");
                let text = &source[start..places[&token.end].1];
                match &token.kind {
                    TokenKind::Ident(name) => assert_eq!(name, text, "{source:?}"),
                    TokenKind::Symbol(symbol) => assert_eq!(*symbol, text, "{source:?}"),
                    TokenKind::Eof => assert_eq!((place, text), (at, ""), "{source:?}"),
                    _ => assert!(!text.is_empty(), "{source:?}"),
                }
            }
            for error in &errors {
                assert!(places.values().any(|(p, _)| (p.line, p.column) == (error.line, error.column)), "{source:?}");
            }
            if errors.is_empty() { read += 1 } else { refused += 1 }
        }
        assert!(read > 1000 && refused > 1000, "{read} {refused}");
    }

    #[test]
    fn mistakes_are_stepped_over() {
        use TokenKind::*;
        let (tokens, errors) = Lexer::new("a # b \"c\nd \"e\"", 0, 1).tokens_and_errors();
        let kinds: Vec<TokenKind> = tokens.into_iter().map(|t| t.kind).collect();
        assert_eq!(
            kinds,
            [Ident("a".into()), Ident("b".into()), String("".into()), Ident("d".into()), String("e".into()), Eof]
        );
        assert_eq!(errors.iter().map(|e| (e.line, e.column)).collect::<Vec<_>>(), [(1, 3), (1, 7)]);
    }

    #[test]
    fn invalid_characters_are_left_out_until_a_string_stays_open() {
        use TokenKind::*;
        let kinds = |source| {
            let (tokens, end) = Lexer::new(source, 0, 1).tokens_without_invalid();
            (tokens.into_iter().map(|t| t.kind).collect::<Vec<_>>(), end)
        };
        assert_eq!(kinds("a # b"), (vec![Ident("a".into()), Ident("b".into()), Eof], None));
        assert_eq!(kinds("a /* c */ \"b\nd"), (vec![Ident("a".into())], Some(9)));
    }

    #[test]
    fn formatting_recovery_starts_after_the_last_comment_in_utf16_units() {
        for s in ["🍐x /* 👩‍💻 */", "x // 🍐", "x /*\n π */ /*😀*/"] {
            let source = format!("{s}\r\n # ² \"open");
            let (tokens, end) = Lexer::new(&source, 17, 4).tokens_without_invalid();
            assert_eq!(tokens.len(), 1, "{source:?}");
            assert_eq!(end, Some(17 + s.encode_utf16().count() as u64), "{source:?}");
        }
    }

    #[test]
    fn errors_point_at_the_token() {
        let error = Lexer::new("a\n  #", 0, 1).tokens().unwrap_err();
        assert_eq!((error.line, error.column, error.message.as_str()), (2, 3, "unexpected character '#'"));
        let error = Lexer::new("x = \"abc", 0, 1).tokens().unwrap_err();
        assert_eq!((error.line, error.column), (1, 5));
    }
}
