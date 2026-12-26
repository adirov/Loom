use crate::parse_double;

use crate::CompileError;
use crate::syntax::Location;
use crate::text::{clusters, is_letter, is_number, is_whitespace};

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
    pub interpolations: Vec<Location>,
}

impl Token {
    fn new(kind: TokenKind, loc: Location, end: u64) -> Self {
        Token { kind, loc, end, content_line: 0, interpolations: Vec::new() }
    }
}

pub(crate) const OPEN: &str = "\u{1}";
pub(crate) const CLOSE: &str = "\u{2}";

const SYMBOLS: &[&str] = &[
    "...", "&&", "||", "=>", "==", "!=", "<=", ">=", "+=", "-=", "*=", "??", "?.", "->", "{", "}", "(", ")", "[", "]",
    ",", ":", ".", "=", "+", "-", "*", "/", "%", "<", ">", "!", "?", "$",
];

pub struct Lexer<'a> {
    source: &'a str,
    chars: Vec<(u32, u32)>,
    i: usize,
    pub(crate) line: u32,
    pub(crate) col: u32,
    u16: u64,
    one_line_strings: bool,
}

enum Region {
    Expression(u32),
    QuotedString,
    RawString,
    LineComment,
    BlockComment,
}

impl<'a> Lexer<'a> {
    pub fn new(source: &'a str, offset_base: u64, line: u32) -> Self {
        Lexer { source, chars: clusters(source), i: 0, line, col: 1, u16: offset_base, one_line_strings: false }
    }

    fn at(&self, k: usize) -> &'a str {
        let (s, e) = self.chars[k];
        &self.source[s as usize..e as usize]
    }

    fn is(&self, k: usize, text: &str) -> bool {
        k < self.chars.len() && self.at(k) == text
    }

    fn current(&self) -> &'a str {
        self.at(self.i)
    }

    fn is_newline(text: &str) -> bool {
        text == "\n" || text == "\r\n"
    }

    fn error(&self, message: String, loc: Location) -> CompileError {
        CompileError::new(message, loc.line, loc.column)
    }

    fn is_percent_end(&self, from: usize) -> bool {
        let mut j = from;
        while j < self.chars.len() {
            match self.at(j) {
                " " | "\t" => j += 1,
                ")" | "," | "]" | "}" | ";" | "\n" | "\r\n" => return true,
                "/" if j + 1 < self.chars.len() => {
                    if self.is(j + 1, "/") {
                        return true;
                    }
                    if !self.is(j + 1, "*") {
                        return false;
                    }
                    j += 2;
                    while j + 1 < self.chars.len() && (!self.is(j, "*") || !self.is(j + 1, "/")) {
                        j += 1;
                    }
                    if j + 1 >= self.chars.len() {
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
        let c = self.current();
        self.u16 += c.encode_utf16().count() as u64;
        if Self::is_newline(c) {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        self.i += 1;
    }

    fn is_identifier_start(c: &str) -> bool {
        match c.as_bytes() {
            [b] if b.is_ascii() => matches!(b, b'@'..=b'Z' | b'_' | b'a'..=b'z'),
            _ => is_letter(c),
        }
    }

    fn is_identifier_part(c: &str) -> bool {
        match c.as_bytes() {
            [b] if b.is_ascii() => matches!(b, b'0'..=b'9' | b'@'..=b'Z' | b'_' | b'a'..=b'z'),
            _ => is_letter(c) || is_number(c),
        }
    }

    fn at_raw_quote(&self) -> bool {
        self.is(self.i, "\"") && self.is(self.i + 1, "\"") && self.is(self.i + 2, "\"")
    }

    fn scan_interpolation(&mut self) -> bool {
        let mut regions = vec![Region::Expression(1)];
        while self.i < self.chars.len() {
            let Some(region) = regions.last_mut() else { break };
            let c = self.current();
            let next = (self.i + 1 < self.chars.len()).then(|| self.at(self.i + 1));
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
        let mut produced = Vec::with_capacity(self.chars.len() / 3 + 1);
        loop {
            let token = self.token()?;
            let ended = token.kind == TokenKind::Eof;
            produced.push(token);
            if ended {
                return Ok(produced);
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
        let mut produced = Vec::with_capacity(self.chars.len() / 3 + 1);
        let mut errors = Vec::new();
        loop {
            self.skip_trivia();
            let before = (self.i, self.line, self.col, self.u16);
            match self.token() {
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
                    while quoted && self.i < self.chars.len() && (raw || !Self::is_newline(self.current())) {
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
        self.skip_trivia();
        let loc = Location { line: self.line, column: self.col, offset: self.u16 };
        if self.i >= self.chars.len() {
            return Ok(Token::new(TokenKind::Eof, loc, self.u16));
        }
        let c = self.current();
        if Self::is_identifier_start(c) {
            let mut s = String::new();
            while self.i < self.chars.len() && Self::is_identifier_part(self.current()) {
                s.push_str(self.current());
                self.advance();
            }
            Ok(Token::new(TokenKind::Ident(s), loc, self.u16))
        } else if is_number(c) {
            let mut s = String::new();
            let mut is_int = true;
            while self.i < self.chars.len() {
                let d = self.current();
                let continues = is_number(d)
                    || d == "_"
                    || (d == "." && is_int && self.i + 1 < self.chars.len() && is_number(self.at(self.i + 1)));
                if !continues {
                    break;
                }
                if d == "." {
                    is_int = false;
                }
                if d != "_" {
                    s.push_str(d);
                }
                self.advance();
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
                && !(self.i + 2 < self.chars.len() && Self::is_identifier_part(self.at(self.i + 2)))
            {
                self.advance();
                self.advance();
                return Ok(Token::new(TokenKind::Pixels(v), loc, self.u16));
            }
            Ok(Token::new(TokenKind::Number(v, is_int), loc, self.u16))
        } else if self.at_raw_quote() {
            self.advance();
            self.advance();
            self.advance();
            if self.i < self.chars.len() && Self::is_newline(self.current()) {
                self.advance();
            }
            let content_line = self.line;
            let mut s = String::new();
            loop {
                if self.i >= self.chars.len() {
                    return Err(self.error("unterminated \"\"\" string".into(), loc));
                }
                if self.at_raw_quote() {
                    self.advance();
                    self.advance();
                    self.advance();
                    break;
                }
                let d = self.current();
                s.push_str(if d == OPEN || d == CLOSE { " " } else { d });
                self.advance();
            }
            let mut token = Token::new(TokenKind::String(s), loc, self.u16);
            token.content_line = content_line;
            Ok(token)
        } else if c == "\"" {
            self.advance();
            let mut s = String::new();
            let mut interpolations = Vec::new();
            loop {
                if self.i >= self.chars.len() || (self.one_line_strings && Self::is_newline(self.current())) {
                    return Err(self.error("unterminated string".into(), loc));
                }
                let d = self.current();
                if d == "\"" {
                    self.advance();
                    break;
                }
                if d == "\\" && self.i + 1 < self.chars.len() {
                    let n = self.at(self.i + 1);
                    self.advance();
                    self.advance();
                    match n {
                        "n" => s.push('\n'),
                        "t" => s.push('\t'),
                        "(" => {
                            interpolations.push(Location { line: self.line, column: self.col, offset: self.u16 });
                            let start = self.i;
                            if !self.scan_interpolation() {
                                return Err(self.error("unterminated string".into(), loc));
                            }
                            s.push_str(OPEN);
                            for k in start..self.i {
                                s.push_str(self.at(k));
                            }
                            s.push_str(CLOSE);
                            self.advance();
                        }
                        _ => s.push_str(n),
                    }
                    continue;
                }
                s.push_str(d);
                self.advance();
            }
            let mut token = Token::new(TokenKind::String(s), loc, self.u16);
            token.interpolations = interpolations;
            Ok(token)
        } else {
            let matched = SYMBOLS.iter().copied().find(|symbol| {
                let mut k = self.i;
                symbol.chars().all(|ch| {
                    let mut buffer = [0; 4];
                    let found = self.is(k, ch.encode_utf8(&mut buffer));
                    k += 1;
                    found
                })
            });
            let Some(matched) = matched else {
                return Err(self.error(format!("unexpected character '{c}'"), loc));
            };
            for _ in 0..matched.len() {
                self.advance();
            }
            Ok(Token::new(TokenKind::Symbol(matched), loc, self.u16))
        }
    }

    fn skip_trivia(&mut self) {
        while self.i < self.chars.len() {
            let c = self.current();
            if is_whitespace(c) || c == ";" {
                self.advance();
                continue;
            }
            if c == "/" && self.is(self.i + 1, "/") {
                while self.i < self.chars.len() && !Self::is_newline(self.current()) {
                    self.advance();
                }
                continue;
            }
            if c == "/" && self.is(self.i + 1, "*") {
                self.advance();
                self.advance();
                while self.i + 1 < self.chars.len() && !(self.is(self.i, "*") && self.is(self.i + 1, "/")) {
                    self.advance();
                }
                for _ in self.i..self.chars.len().min(self.i + 2) {
                    self.advance();
                }
                continue;
            }
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn errors_point_at_the_token() {
        let error = Lexer::new("a\n  #", 0, 1).tokens().unwrap_err();
        assert_eq!((error.line, error.column, error.message.as_str()), (2, 3, "unexpected character '#'"));
        let error = Lexer::new("x = \"abc", 0, 1).tokens().unwrap_err();
        assert_eq!((error.line, error.column), (1, 5));
    }
}
