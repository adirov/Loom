use crate::range::NsRange;
use crate::text::{has_prefix, string};
use std::collections::{BTreeMap, BTreeSet};

/// A diagnostic of the compiler, as the editor receives it. A `line` of 0 has no place in the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub line: usize,
    pub column: usize,
    pub message: String,
    pub is_error: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeDiagnosticMark {
    pub line: usize,
    pub column: usize,
    pub range: NsRange,
    pub message: String,
    pub is_error: bool,
    pub has_quick_fix: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodeDiagnosticMarks {
    marks: Vec<CodeDiagnosticMark>,
    lines: BTreeMap<usize, bool>,
}

impl CodeDiagnosticMarks {
    pub fn new(diagnostics: &[Diagnostic], source: &str) -> Self {
        let located: Vec<&Diagnostic> = diagnostics.iter().filter(|diagnostic| diagnostic.line > 0).collect();
        let ranges = diagnostic_ranges(source, &located.iter().map(|diagnostic| (diagnostic.line, diagnostic.column.max(1))).collect::<Vec<_>>());
        let mut marks = Self::default();
        for (diagnostic, range) in located.into_iter().zip(ranges) {
            marks.marks.push(CodeDiagnosticMark {
                line: diagnostic.line,
                column: diagnostic.column,
                range,
                message: diagnostic.message.clone(),
                is_error: diagnostic.is_error,
                has_quick_fix: false,
            });
            let entry = marks.lines.entry(diagnostic.line).or_insert(false);
            *entry = *entry || diagnostic.is_error;
        }
        marks
    }

    pub fn marks(&self) -> &[CodeDiagnosticMark] {
        &self.marks
    }

    /// The worst severity of each line: true for an error.
    pub fn lines(&self) -> &BTreeMap<usize, bool> {
        &self.lines
    }

    pub fn error_line(&self) -> Option<usize> {
        self.marks.iter().find(|mark| mark.is_error).map(|mark| mark.line)
    }
}

fn pieces(character: &str) -> usize {
    let mut letters = character.chars();
    match letters.next() {
        Some('"' | ')') if letters.as_str().len() > 0 => 1 + loom_strings::characters(letters.as_str()).count(),
        _ => 1,
    }
}

fn is_identifier_part(character: &str) -> bool {
    let mut letters = character.chars();
    match (letters.next(), letters.next()) {
        (Some(letter), None) if letter.is_ascii() => letter.is_ascii_alphanumeric() || letter == '_' || letter == '@',
        (Some('\r'), Some('\n')) => false,
        (Some(letter), _) => !letter.is_ascii() && (letter.is_alphabetic() || letter.is_numeric()),
        _ => false,
    }
}

fn diagnostic_range(suffix: &str, start_offset: usize, column: usize) -> NsRange {
    let mut offset = start_offset;
    let mut current = 1;
    let mut at = 0;
    let mut characters = loom_strings::characters(suffix).peekable();
    while let Some(&character) = characters.peek() {
        if current >= column || character == "\n" || character == "\r\n" {
            break;
        }
        offset += character.encode_utf16().count();
        current += pieces(character);
        at += character.len();
        characters.next();
    }
    let Some(character) = characters.next() else { return NsRange::new(offset, 1) };
    if character == "\n" || character == "\r\n" {
        return NsRange::new(offset, 1);
    }
    let length = if is_identifier_part(character) {
        loom_strings::characters(&suffix[at..]).take_while(|&letter| is_identifier_part(letter)).map(|letter| letter.encode_utf16().count()).sum()
    } else {
        character.encode_utf16().count()
    };
    NsRange::new(offset, length)
}

/// The range of the code a diagnostic points at: the word at its column, or one character.
fn diagnostic_ranges(source: &str, locations: &[(usize, usize)]) -> Vec<NsRange> {
    let mut starts = vec![(0usize, 0usize)];
    let mut text_length = None;
    locations
        .iter()
        .map(|&(line, column)| {
            if line == 0 {
                return NsRange::new(0, 0);
            }
            while starts.len() < line && text_length.is_none() {
                let (index, offset) = starts[starts.len() - 1];
                match source.as_bytes()[index..].iter().position(|&byte| byte == 10) {
                    Some(newline) => {
                        let next = index + newline + 1;
                        starts.push((next, offset + source[index..next].encode_utf16().count()));
                    }
                    None => text_length = Some(offset + source[index..].encode_utf16().count()),
                }
            }
            let Some(&(index, offset)) = starts.get(line - 1) else {
                return NsRange::new(text_length.unwrap(), 1);
            };
            diagnostic_range(&source[index..], offset, column)
        })
        .collect()
}

pub struct CodeLineChanges;

impl CodeLineChanges {
    /// The lines (counted from 1) of the new text between the common first lines and the common last lines.
    pub fn lines(old: &str, new: &str) -> BTreeSet<usize> {
        let before: Vec<&str> = old.split('\n').collect();
        let after: Vec<&str> = new.split('\n').collect();
        let same = |a: &str, b: &str| a == b || loom_strings::equal(a, b);
        let mut prefix = 0;
        while prefix < before.len() && prefix < after.len() && same(before[prefix], after[prefix]) {
            prefix += 1;
        }
        if prefix >= before.len() && prefix >= after.len() {
            return BTreeSet::new();
        }
        let mut suffix = 0;
        while suffix < before.len() - prefix
            && suffix < after.len() - prefix
            && same(before[before.len() - 1 - suffix], after[after.len() - 1 - suffix])
        {
            suffix += 1;
        }
        let first = (prefix + 1).min(after.len());
        let last = first.max(after.len() - suffix);
        (first..=last).collect()
    }
}

/// Completion of the keys of a JSON text inside a string.
pub struct CodeJsonCompletion;

impl CodeJsonCompletion {
    /// The range of the text typed in the string at the cursor, and the items whose label starts with it.
    pub fn complete<T: Clone>(text: &str, cursor: i64, items: &[T], label: impl Fn(&T) -> &str) -> (NsRange, Vec<T>) {
        let Ok(cursor) = usize::try_from(cursor) else { return (NsRange::new(0, 0), Vec::new()) };
        let mut units = Vec::new();
        if let Some(prefix) = text.as_bytes().get(..cursor).filter(|bytes| bytes.is_ascii()) {
            let from = prefix.iter().rposition(|&b| matches!(b, b'\r' | b'\n')).map_or(0, |i| i + 1);
            units.extend(prefix[from..].iter().copied().map(u16::from));
        } else {
            let mut end = 0;
            for unit in text.encode_utf16().take(cursor) {
                end += 1;
                if matches!(unit, 10 | 13) {
                    units.clear();
                } else {
                    units.push(unit);
                }
            }
            if end < cursor {
                return (NsRange::new(end, 0), Vec::new());
            }
        }
        let mut i = 0;
        let mut start: Option<usize> = None;
        while i < units.len() {
            let unit = units[i];
            i += 1;
            if unit == 34 {
                start = if start.is_none() { Some(i) } else { None };
            } else if unit == 92 && start.is_some() {
                i += 1;
            }
        }
        let Some(start) = start else { return (NsRange::new(cursor, 0), Vec::new()) };
        let range = NsRange::new(cursor - units.len() + start, units.len() - start);
        let prefix = lowercased(&string(&units[start..]));
        let kept = if prefix.is_empty() {
            items.to_vec()
        } else {
            items.iter().filter(|item| has_prefix(&lowercased(label(item)), &prefix)).cloned().collect()
        };
        (range, kept)
    }
}

/// `String.lowercased()`: every scalar on its own, without the context of a final sigma.
fn lowercased(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}
