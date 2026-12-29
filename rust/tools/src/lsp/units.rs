use loom_compiler::{Lexer, Token, TokenKind};
use std::{borrow::Cow, ops::Range};

pub struct Units(Vec<u16>);

impl Units {
    pub fn new(text: &str) -> Self {
        Self(text.encode_utf16().collect())
    }

    pub fn slice(&self, range: Range<usize>) -> &[u16] {
        &self.0[range]
    }

    pub fn callee_end(&self, mut end: usize, ignored: Option<&[Range<usize>]>) -> usize {
        let opening = end;
        let mut spans = ignored
            .unwrap_or_default()
            .iter()
            .rev()
            .skip_while(|c| c.end > opening)
            .peekable();
        while end > 0 {
            if let Some(span) = spans.next_if(|c| c.end == end && self.is(c.start, '/')) {
                end = span.start
            } else if self.is(end - 1, ' ')
                || ignored.is_some()
                    && char::from_u32(self.0[end - 1].into()).is_some_and(char::is_whitespace)
            {
                end -= 1
            } else {
                break;
            }
        }
        end
    }

    pub fn masked(&self, range: Range<usize>, ignored: &[Range<usize>]) -> Cow<'_, [u16]> {
        let mut code = Cow::Borrowed(&self.0[range.clone()]);
        for span in ignored.iter().rev().take_while(|c| c.end > range.start) {
            let from = span.start.saturating_sub(range.start);
            let to = span.end.min(range.end) - range.start;
            if from < to {
                code.to_mut()[from..to].fill(b' ' as u16)
            }
        }
        code
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is(&self, index: usize, letter: char) -> bool {
        self.0
            .get(index)
            .is_some_and(|&u| u32::from(u) == letter as u32)
    }

    pub fn text(&self, range: Range<usize>) -> String {
        let end = range.end.min(self.0.len());
        String::from_utf16_lossy(&self.0[range.start.min(end)..end])
    }

    pub fn is_name(&self, index: usize) -> bool {
        let unit = self.0[index];
        if let Some(c) = char::from_u32(unit.into()) {
            return is_name(c);
        }
        let start = if unit < 0xdc00 { index } else { index - 1 };
        char::decode_utf16(self.0[start..].iter().copied())
            .next()
            .is_some_and(|c| c.is_ok_and(is_name))
    }

    pub fn name_start(&self, end: usize) -> usize {
        let mut start = end;
        while start > 0 && self.is_name(start - 1) {
            start -= 1
        }
        start
    }

    pub fn name_end(&self, start: usize) -> usize {
        let mut end = start;
        while end < self.len() && self.is_name(end) {
            end += 1
        }
        end
    }

    pub fn word_before(&self, end: usize) -> String {
        self.text(self.name_start(end)..end)
    }

    pub fn line_before(&self, index: usize) -> String {
        let start = self.0[..index]
            .iter()
            .rposition(|&u| u == 10)
            .map_or(0, |at| at + 1);
        self.text(start..index)
    }

    pub fn previous(&self, index: usize) -> Option<char> {
        self.0[..index]
            .iter()
            .rev()
            .map(|&u| char::from_u32(u.into()).unwrap_or(' '))
            .find(|c| !c.is_whitespace())
    }

    pub fn is_escaped(&self, index: usize) -> bool {
        let slashes = self.0[..index].iter().rev().take_while(|&&u| u == 92);
        slashes.count() % 2 == 1
    }

    pub fn chain_before(&self, dot: usize) -> Vec<String> {
        let mut parts = Vec::new();
        let mut end = dot;
        while end > 0 {
            let start = self.name_start(end);
            if start == end {
                break;
            }
            parts.push(self.text(start..end));
            if start == 0 || !self.is(start - 1, '.') {
                break;
            }
            end = start - 1;
        }
        parts.reverse();
        parts
    }
}

pub fn is_name(c: char) -> bool {
    c.is_alphanumeric()
        || c == '_'
        || loom_compiler::is_mark(c) && !matches!(c, '\u{200c}' | '\u{200d}')
}

pub fn is_blank(c: char) -> bool {
    c.is_whitespace() && !matches!(c, '\n'..='\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

pub fn trim(text: &str) -> &str {
    text.trim_matches(is_blank)
}

pub fn length(text: &str) -> usize {
    text.encode_utf16().count()
}

pub trait Tokens {
    fn ident(&self, index: usize) -> Option<&str>;
    fn symbol(&self, index: usize) -> Option<&'static str>;
    fn string(&self, index: usize) -> Option<&str>;
    fn is_symbol(&self, index: usize, symbol: &str) -> bool {
        self.symbol(index) == Some(symbol)
    }
    fn is_ident(&self, index: usize, name: &str) -> bool {
        self.ident(index) == Some(name)
    }
}

impl Tokens for [Token] {
    fn ident(&self, index: usize) -> Option<&str> {
        match &self.get(index)?.kind {
            TokenKind::Ident(name) => Some(name),
            _ => None,
        }
    }

    fn symbol(&self, index: usize) -> Option<&'static str> {
        match self.get(index)?.kind {
            TokenKind::Symbol(symbol) => Some(symbol),
            _ => None,
        }
    }

    fn string(&self, index: usize) -> Option<&str> {
        match &self.get(index)?.kind {
            TokenKind::String(text) => Some(text),
            _ => None,
        }
    }
}

pub fn start(token: &Token) -> usize {
    token.loc.offset as usize
}

pub fn end(token: &Token) -> usize {
    token.end as usize
}

pub fn name_range(token: &Token) -> Range<usize> {
    start(token)..end(token).max(start(token) + 1)
}

pub fn tokens(source: &str) -> Vec<Token> {
    Lexer::new(source, 0, 1)
        .tokens()
        .unwrap_or_else(|_| partial(source))
}

pub fn produced(source: &str) -> Vec<Token> {
    Lexer::new(source, 0, 1).tokens_before_error()
}

pub fn valid(source: &str) -> Vec<Token> {
    let (mut tokens, end) = Lexer::new(source, 0, 1).tokens_without_invalid();
    if let Some(end) = end {
        let mut units = 0;
        let start = source.char_indices().find(|(_, c)| {
            let is_end = units as u64 >= end;
            units += c.len_utf16();
            is_end
        });
        let start = start.map_or(source.len(), |(at, _)| at);
        let line = 1 + source[..start].matches('\n').count() as u32;
        tokens.append(&mut partial_from(&source[start..], end as usize, line))
    }
    tokens
}

pub fn partial(source: &str) -> Vec<Token> {
    partial_from(source, 0, 1)
}

fn partial_from(source: &str, mut offset: usize, first: u32) -> Vec<Token> {
    let mut out = Vec::new();
    for (index, whole) in source.split_inclusive('\n').enumerate() {
        let line = whole.strip_suffix('\n').unwrap_or(whole);
        let line = if line.len() < whole.len() {
            line.strip_suffix('\r').unwrap_or(line)
        } else {
            line
        };
        let mut found = Lexer::new(line, offset as u64, first + index as u32).tokens_before_error();
        if found.last().is_some_and(|t| t.kind == TokenKind::Eof) {
            found.pop();
        }
        out.append(&mut found);
        offset += length(whole);
    }
    out
}
