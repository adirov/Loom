use crate::range::NsRange;
use crate::scan;
use crate::text::{character_at, find, has_prefix, has_suffix, is_blank, is_blank_or_newline, is_newline, line_range, string, trim, units};

/// A change of the text and the selection a typing rule asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodeEdit {
    pub text: Option<String>,
    pub range: Option<NsRange>,
    pub selection: Option<NsRange>,
}

impl CodeEdit {
    fn text(text: impl Into<String>) -> Self {
        Self { text: Some(text.into()), ..Self::default() }
    }

    fn selection(selection: NsRange) -> Self {
        Self { selection: Some(selection), ..Self::default() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Syntax {
    Loom,
    Json,
    Plain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BracketSearch {
    Start,
    Asks { index: usize, at: usize, depth: usize },
    Found(usize, usize),
    Missing,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Context {
    Code,
    Quoted,
    Literal,
}

pub struct CodeTyping<'a> {
    units: &'a [u16],
    syntax: Syntax,
}

fn pair_of(opener: char) -> Option<char> {
    match opener {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        _ => None,
    }
}

fn bracket(unit: u16) -> Option<(u16, u16, bool)> {
    match unit {
        40 => Some((40, 41, true)),
        91 => Some((91, 93, true)),
        123 => Some((123, 125, true)),
        41 => Some((41, 40, false)),
        93 => Some((93, 91, false)),
        125 => Some((125, 123, false)),
        _ => None,
    }
}

fn is_closer(letter: char) -> bool {
    matches!(letter, ')' | ']' | '}')
}

fn single(typed: &str) -> Option<char> {
    let mut letters = typed.chars();
    match (letters.next(), letters.next()) {
        (Some(letter), None) => Some(letter),
        _ => None,
    }
}

impl<'a> CodeTyping<'a> {
    pub const INDENT_WIDTH: usize = 4;
    pub const BRACKET_SCAN_LIMIT: usize = 4096;

    pub fn new(units: &'a [u16], syntax: Syntax) -> Self {
        Self { units, syntax }
    }

    fn character(&self, index: Option<usize>) -> Option<char> {
        index.and_then(|index| character_at(self.units, index))
    }

    /// What typing one character (one grapheme) at the caret does.
    pub fn insertion(&self, typed: &str, caret: usize) -> CodeEdit {
        let letter = single(typed);
        let next = self.character(Some(caret));
        let closer = letter.is_some_and(is_closer);
        let same = next.is_some() && next == letter;
        let free_after = next.is_none_or(|next| next.is_whitespace() || is_closer(next) || next == ',' || next == '.');
        let is_quote = letter == Some('"');
        let opens = letter.and_then(pair_of);
        let needs_context = (closer && self.syntax != Syntax::Plain && (same || self.character(caret.checked_sub(1)) == Some(' ')))
            || (is_quote && (same || free_after))
            || (opens.is_some() && free_after);
        let context = if needs_context { self.context(caret) } else { Context::Code };
        let inside = NsRange::new(caret + 1, 0);
        if same && ((closer && context == Context::Code) || (is_quote && context == Context::Quoted)) {
            return CodeEdit::selection(inside);
        }
        if context != Context::Code {
            return CodeEdit::text(typed);
        }
        if let Some(close) = opens
            && free_after
        {
            return CodeEdit { text: Some(format!("{typed}{close}")), selection: Some(inside), range: None };
        }
        if is_quote && free_after {
            return CodeEdit { text: Some("\"\"".into()), selection: Some(inside), range: None };
        }
        if closer {
            let start = line_range(self.units, NsRange::new(caret, 0)).location;
            let head = NsRange::new(start, caret.saturating_sub(start));
            if head.length > 0 && self.units[head.location..head.max()].iter().all(|&unit| unit == 32) {
                let spaces = " ".repeat(head.length.saturating_sub(Self::INDENT_WIDTH));
                return CodeEdit { text: Some(format!("{spaces}{typed}")), range: Some(head), selection: None };
            }
        }
        CodeEdit::text(typed)
    }

    /// The two characters of an empty pair the caret sits in.
    pub fn empty_pair(&self, caret: usize) -> Option<NsRange> {
        let before = self.character(caret.checked_sub(1))?;
        let after = self.character(Some(caret))?;
        let pairs = pair_of(before) == Some(after) || (before == '"' && after == '"');
        let doubled = self.syntax != Syntax::Loom || before != '"' || self.character(Some(caret + 1)) != Some('"');
        (pairs && doubled && (self.syntax == Syntax::Plain || self.context(caret - 1) == Context::Code))
            .then(|| NsRange::new(caret - 1, 2))
    }

    pub fn newline(&self, caret: usize) -> CodeEdit {
        let units = self.units;
        let range = line_range(units, NsRange::new(caret, 0));
        let end = range.max();
        let boundary = if end > 0 && units[end - 1] == 10 { end } else { range.location };
        let newline = if boundary >= 2 && units[boundary - 2] == 13 && units[boundary - 1] == 10 { "\r\n" } else { "\n" };
        let line = string(&units[range.location..caret.max(range.location)]);
        let indent: String = loom_strings::characters(&line).take_while(|&letter| letter == " " || letter == "\t").collect();
        let last = loom_strings::characters(trim(&line, is_blank)).last();
        let opens = last.is_some_and(|last| single(last).and_then(pair_of).is_some())
            && (self.syntax == Syntax::Plain || self.context(caret) == Context::Code);
        if !opens {
            return CodeEdit::text(format!("{newline}{indent}"));
        }
        let inner = format!("{newline}{indent}{}", " ".repeat(Self::INDENT_WIDTH));
        match self.character(Some(caret)) {
            Some(next) if is_closer(next) => CodeEdit {
                selection: Some(NsRange::new(caret + inner.encode_utf16().count(), 0)),
                text: Some(format!("{inner}{newline}{indent}")),
                range: None,
            },
            _ => CodeEdit::text(inner),
        }
    }

    pub fn comment_toggle(&self, selection: NsRange) -> CodeEdit {
        let range = line_range(self.units, selection);
        let block = string(&self.units[range.location..range.max()]);
        let mut lines: Vec<(&str, &str)> = Vec::new();
        let mut start = 0;
        for (at, letter) in loom_strings::characters(&block).scan(0, |at, letter| {
            let place = *at;
            *at += letter.len();
            Some((place, letter))
        }) {
            if is_newline(letter) {
                lines.push((&block[start..at], &block[at..at + letter.len()]));
                start = at + letter.len();
            }
        }
        if start < block.len() {
            lines.push((&block[start..], ""));
        }
        let filled: Vec<&str> = lines.iter().map(|line| line.0).filter(|line| !trim(line, is_blank).is_empty()).collect();
        let commented = !filled.is_empty() && filled.iter().all(|line| has_prefix(trim(line, is_blank), "//"));
        let indent = filled.iter().map(|line| loom_strings::characters(line).take_while(|&letter| letter == " ").count()).min().unwrap_or(0);
        let mut replaced = String::new();
        for (line, ending) in lines {
            if trim(line, is_blank).is_empty() {
                replaced += line;
            } else if let Some((before, after)) = if commented { split_marker(line) } else { None } {
                replaced += before;
                replaced += after.strip_prefix(' ').filter(|_| first_is_space(after)).unwrap_or(after);
            } else {
                let at = loom_strings::characters(line).take(indent).map(str::len).sum();
                replaced += &line[..at];
                replaced += "// ";
                replaced += &line[at..];
            }
            replaced += ending;
        }
        let length = replaced.encode_utf16().count();
        CodeEdit { text: Some(replaced), range: Some(range), selection: Some(NsRange::new(range.location, length)) }
    }

    /// Whether the source already imports the library. The selected text counts as a blank.
    pub fn imports(&self, library: &str, replacing: NsRange) -> bool {
        if self.syntax == Syntax::Loom {
            let mut remaining = self.units.to_vec();
            if replacing.length > 0 {
                let end = replacing.max().min(remaining.len());
                remaining.splice(replacing.location.min(end)..end, [32]);
            }
            return scan::imports(library, &string(&remaining));
        }
        let wanted = format!("import {library}");
        let source = string(self.units);
        let mut line_start = 0;
        let mut found = false;
        let mut check = |line: &str| found |= trim(line, is_blank) == wanted;
        for (at, letter) in loom_strings::characters(&source).scan(0, |at, letter| {
            let place = *at;
            *at += letter.len();
            Some((place, letter))
        }) {
            if is_newline(letter) {
                check(&source[line_start..at]);
                line_start = at + letter.len();
            }
        }
        check(&source[line_start..]);
        found
    }

    pub fn library_import(&self, library: &str, preserving: NsRange) -> CodeEdit {
        let units = self.units;
        let mut position = 0;
        let mut insertion = 0;
        let mut separator = "\n".to_string();
        let mut needs_leading = false;
        while position < units.len() {
            let range = line_range(units, NsRange::new(position, 0));
            let line = string(&units[range.location..range.max()]);
            let ending = loom_strings::characters(&line).last().filter(|&last| is_newline(last)).map(str::to_string);
            let content = trim(&line, is_blank_or_newline);
            if let Some(ending) = &ending {
                separator = ending.clone();
            }
            if preserving.length > 0 && range.max() > preserving.location {
                break;
            }
            if has_prefix(content, "import ") || has_prefix(content, "import\t") {
                insertion = range.max();
                needs_leading = ending.is_none();
            } else if !content.is_empty() && !has_prefix(content, "//") {
                break;
            }
            position = range.max();
        }
        let declaration;
        if self.imports(library, preserving) {
            if self.syntax != Syntax::Loom || !needs_leading || insertion != preserving.location {
                return CodeEdit::default();
            }
            declaration = separator;
        } else {
            if self.syntax == Syntax::Loom && !needs_leading && self.context(insertion) != Context::Code {
                insertion = 0;
            }
            declaration = format!("{}import {library}{separator}", if needs_leading { separator.as_str() } else { "" });
        }
        let mut caret = preserving;
        if insertion <= caret.location {
            caret.location += declaration.encode_utf16().count();
        }
        CodeEdit { text: Some(declaration), range: Some(NsRange::new(insertion, 0)), selection: Some(caret) }
    }

    /// Where the caret goes in an inserted snippet, if there is a place to fill in.
    pub fn caret_in_inserted(snippet: &str) -> Option<usize> {
        let text = units(snippet);
        let open_paren = find(&text, &[40], 0);
        let open_quote = find(&text, &[34, 34], 0);
        if let Some(quote) = open_quote
            && open_paren.is_none_or(|paren| quote < paren + 2)
        {
            return Some(quote + 1);
        }
        if let Some(paren) = open_paren
            && has_suffix(snippet, ")")
        {
            return Some(find(&text, &[58, 32], paren).map_or(paren + 1, |argument| argument + 2));
        }
        find(&text, &[123, 32, 32, 125], 0).map(|brace| brace + 2)
    }

    /// The two places of the brackets that go together, looked up for the characters next to the caret.
    pub fn matching_brackets(&self, caret: usize, is_ignored: impl Fn(usize) -> bool) -> Option<(usize, usize)> {
        let mut search = self.brackets(caret, BracketSearch::Start, false);
        while let BracketSearch::Asks { at, .. } = search {
            search = self.brackets(caret, search, is_ignored(at));
        }
        if let BracketSearch::Found(open, close) = search { Some((open, close)) } else { None }
    }

    pub fn brackets(&self, caret: usize, search: BracketSearch, is_ignored: bool) -> BracketSearch {
        let BracketSearch::Asks { index, at, depth } = search else {
            return if search == BracketSearch::Start { self.anchor(caret.saturating_sub(1), caret) } else { search };
        };
        let Some((unit, partner, forward)) = self.units.get(index).and_then(|&unit| bracket(unit)) else {
            return BracketSearch::Missing;
        };
        if at >= self.units.len() || index.abs_diff(at) > Self::BRACKET_SCAN_LIMIT
            || depth > index.abs_diff(at) || (forward && at < index) || (!forward && at > index)
            || (self.units[at] != unit && self.units[at] != partner)
        {
            return BracketSearch::Missing;
        }
        let depth = match (is_ignored, self.units.get(at)) {
            (true, _) if depth == 0 => return self.anchor(index + 1, caret),
            (true, _) => depth,
            (false, Some(&current)) if current == unit => depth + 1,
            (false, _) if depth <= 1 => return BracketSearch::Found(index.min(at), index.max(at)),
            (false, _) => depth - 1,
        };
        let is_wanted = |other: &usize| self.units[*other] == unit || self.units[*other] == partner;
        let next = if forward {
            (at + 1..self.units.len().min(index + Self::BRACKET_SCAN_LIMIT + 1)).find(is_wanted)
        } else {
            (index.saturating_sub(Self::BRACKET_SCAN_LIMIT)..at).rfind(is_wanted)
        };
        next.map_or_else(|| self.anchor(index + 1, caret), |at| BracketSearch::Asks { index, at, depth })
    }

    fn anchor(&self, from: usize, caret: usize) -> BracketSearch {
        if self.units.len() <= 1 {
            return BracketSearch::Missing;
        }
        (from..=caret)
            .find(|&index| self.units.get(index).is_some_and(|&unit| bracket(unit).is_some()))
            .map_or(BracketSearch::Missing, |index| BracketSearch::Asks { index, at: index, depth: 0 })
    }

    fn context(&self, offset: usize) -> Context {
        if self.syntax == Syntax::Plain {
            return if scan::is_in_string(self.units, offset) { Context::Quoted } else { Context::Code };
        }
        let json = self.syntax == Syntax::Json;
        let length = self.units.len();
        if offset == 0 || offset > length {
            return Context::Code;
        }
        let bytes = string(&self.units[..offset]).into_bytes();
        let mut quoted = false;
        let mut interpolations: Vec<i32> = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            let byte = bytes[i];
            i += 1;
            if quoted {
                if byte == 92 {
                    if i >= bytes.len() {
                        return Context::Literal;
                    }
                    if !json && bytes[i] == 40 {
                        interpolations.push(1);
                        quoted = false;
                    }
                    i += 1;
                } else if byte == 34 || (json && (byte == 10 || byte == 13)) {
                    quoted = false;
                }
                continue;
            }
            match byte {
                34 => {
                    if !json && i + 1 < bytes.len() && bytes[i] == 34 && bytes[i + 1] == 34 {
                        i += 2;
                        while i + 2 < bytes.len() && !(bytes[i] == 34 && bytes[i + 1] == 34 && bytes[i + 2] == 34) {
                            i += 1;
                        }
                        if i + 2 >= bytes.len() {
                            let preceding = bytes[i.min(bytes.len())..].iter().rev().take_while(|&&byte| byte == 34).count();
                            let start = offset.saturating_sub(preceding);
                            if start + 3 <= length && self.units[start..start + 3] == [34, 34, 34] {
                                return Context::Quoted;
                            }
                            return Context::Literal;
                        }
                        i += 3;
                    } else {
                        quoted = true;
                    }
                }
                47 if !json && i < bytes.len() => {
                    if bytes[i] == 47 {
                        while i < bytes.len() && bytes[i] != 10 {
                            i += 1;
                        }
                        if i >= bytes.len() {
                            return Context::Literal;
                        }
                        i += 1;
                    } else if bytes[i] == 42 {
                        i += 1;
                        while i + 1 < bytes.len() && !(bytes[i] == 42 && bytes[i + 1] == 47) {
                            i += 1;
                        }
                        if i + 1 >= bytes.len() {
                            return Context::Literal;
                        }
                        i += 2;
                    }
                }
                40 if !interpolations.is_empty() => *interpolations.last_mut().unwrap_or(&mut 0) += 1,
                41 if !interpolations.is_empty() => {
                    let last = interpolations.len() - 1;
                    interpolations[last] -= 1;
                    if interpolations[last] == 0 {
                        interpolations.pop();
                        quoted = true;
                    }
                }
                _ => {}
            }
        }
        if quoted { Context::Quoted } else { Context::Code }
    }
}

/// The text before and after the first `//` of a line.
fn split_marker(line: &str) -> Option<(&str, &str)> {
    let mut at = 0;
    let mut previous: Option<usize> = None;
    for letter in loom_strings::characters(line) {
        if letter == "/" {
            if let Some(first) = previous {
                return Some((&line[..first], &line[at + 1..]));
            }
            previous = Some(at);
        } else {
            previous = None;
        }
        at += letter.len();
    }
    None
}

fn first_is_space(text: &str) -> bool {
    loom_strings::characters(text).next() == Some(" ")
}
